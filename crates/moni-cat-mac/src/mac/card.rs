//! 单词卡的窗口、发音，以及在后台下载词库。抽哪张、存到哪里见 `moni_core::cards`。

use std::sync::mpsc::{Receiver, Sender, channel};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSButton, NSColor, NSControlSize, NSEvent,
    NSEventModifierFlags, NSEventType, NSFont, NSFontWeightMedium, NSFontWeightRegular,
    NSLinkAttributeName, NSPanel, NSPasteboard, NSPasteboardTypeString, NSPopUpButton,
    NSScrollView, NSStatusWindowLevel, NSTextAlignment, NSTextField, NSTextInputClient, NSTextView,
    NSView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSData, NSRange, NSString, NSURL};

use moni_core::ai::{Settings, models_url};
use moni_core::cards::{Card, DICTIONARIES, Deck, Pile, Speech, Study};
use moni_core::follow::Zone;
use moni_core::geometry::RectI32;
use moni_core::sound::{Auto, times_label};
use moni_core::text::{Text, text};

use super::Delegate;
use super::ai::{at, browse, chosen, dress, fill, popup, push, styles, text_view};
use super::face::{Face, Tap};
use super::words::{Line, Words};
use crate::screen::Flip;

const WIDTH: f64 = 340.0;
const HEIGHT: f64 = 296.0;
/// 单词两边的按钮多宽。
const SIDE: f64 = 52.0;
/// 单词能占多宽，两边留给按钮。
const WORD: f64 = WIDTH - 2.0 * (MARGIN + SIDE);
/// 单词那块从多高开始，下面是按钮。
const SHEET: f64 = 100.0;
/// 下面和 AI 对话的部分，打开时才有。
const CHAT: f64 = 300.0;
/// 最下面的“AI 讲解方式”：收起时只有标题，展开时多一块。
const TITLE: f64 = 34.0;
const MODE: f64 = 66.0;
/// 圈字时浮出的按钮多大。
const PICK: (f64, f64) = (140.0, 28.0);
/// 左右留白，以及卡片离角色多远。
const MARGIN: f64 = 20.0;
/// 词库文件再大也不会超过这个数，超过就是下错了。
const LARGEST: usize = 8 << 20;

pub struct CardWindow {
    panel: Retained<NSPanel>,
    /// 卡片本身，对话打开时往上让。
    face: Retained<NSView>,
    /// 写着单词的那块，左右滑的是它，按钮和窗口都不动。
    sheet: Retained<Face>,
    chat: Retained<NSView>,
    /// 最下面一栏的标题，点它展开或收起 `mode`。
    fold: Retained<NSButton>,
    mode: Retained<NSView>,
    mode_hint: Retained<NSTextField>,
    settings: Retained<NSButton>,
    talk: Retained<NSScrollView>,
    question: Retained<NSTextField>,
    send: Retained<NSButton>,
    style: Retained<NSPopUpButton>,
    explain: Retained<NSButton>,
    /// 圈了字才浮在旁边的“加入单词本”。
    pick: Retained<NSButton>,
    /// 垫在它下面，不透出后面的字。
    plate: Retained<NSTextField>,
    auto: Retained<NSButton>,
    word: Retained<Line>,
    reading: Retained<Line>,
    example: Retained<Line>,
    /// 最下面一行小字：出错、没有语音。
    note: Retained<Line>,
    /// 线上字典的超链接。
    links: [Retained<NSButton>; DICTIONARIES],
    /// 左右滑是什么意思。
    hint: Retained<Line>,
    skip: Retained<NSButton>,
    keep: Retained<NSButton>,
    speak: Retained<NSButton>,
    times: Retained<NSButton>,
    /// 滑的时候盖上的大字：保存或者不要。
    stamp: Retained<NSTextField>,
}

impl CardWindow {
    pub fn create(mtm: MainThreadMarker, delegate: &Delegate) -> Self {
        let size = CGSize::new(WIDTH, HEIGHT + TITLE);
        // 点按钮时不会抢走正在用的程序的焦点。
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            CGRect::new(CGPoint::new(0.0, 0.0), size),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: 窗口由 `Retained` 管着，关闭时不能再多释放一次。
        unsafe { panel.setReleasedWhenClosed(false) };
        // 面板默认在程序不活动时藏起来，而这个程序从不活动。
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        // 只有标题栏能挪窗口，卡片上的拖动是滑卡片。
        panel.setMovableByWindowBackground(false);
        // 比角色高一层，角色跳起来也挡不到卡片。
        panel.setLevel(NSStatusWindowLevel + 1);
        // 别的程序全屏时也看得到。
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        // 按钮也能拖着滑，这样整张正面都是滑的范围。
        let tap = |rect: CGRect, action: Sel| {
            let made = Tap::create(delegate, action);
            made.setFrame(rect);
            made.into_super()
        };
        let view = Face::create(mtm);
        let sheet = Face::create(mtm);
        sheet.setFrame(at(0.0, SHEET, WIDTH, HEIGHT - SHEET));
        view.addSubview(&sheet);
        let label = |y: f64, height: f64, lines: isize, color: &NSColor| {
            let made = Line::create();
            made.setFrame(CGRect::new(
                CGPoint::new(MARGIN, y),
                CGSize::new(WIDTH - MARGIN * 2.0, height),
            ));
            made.setAlignment(NSTextAlignment::Center);
            made.setMaximumNumberOfLines(lines);
            // 可以选取、复制；右键还有系统自带的查询。
            made.setSelectable(true);
            made.setTextColor(Some(color));
            sheet.addSubview(&made);
            made
        };
        let word = label(212.0 - SHEET, 48.0, 1, &NSColor::labelColor());
        word.setFrame(at(MARGIN + SIDE - 2.0, 212.0 - SHEET, WORD + 4.0, 48.0));
        let reading = label(188.0 - SHEET, 22.0, 1, &NSColor::secondaryLabelColor());
        let example = label(126.0 - SHEET, 56.0, 2, &NSColor::labelColor());
        let note = label(102.0 - SHEET, 16.0, 1, &NSColor::secondaryLabelColor());
        note.setSelectable(false);
        note.setFont(Some(&NSFont::systemFontOfSize(11.0)));

        let inner = WIDTH - MARGIN * 2.0;
        // 暗示往哪边滑的小字，也能点。
        let side = |x: f64, align: NSTextAlignment, color: &NSColor, action: Sel| {
            let made = tap(at(x, 74.0, 90.0, 24.0), action);
            made.setBordered(false);
            made.setAlignment(align);
            made.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
            made.setContentTintColor(Some(color));
            view.addSubview(&made);
            made
        };
        let red = NSColor::systemRedColor();
        let green = NSColor::systemGreenColor();
        let skip = side(MARGIN, NSTextAlignment::Left, &red, sel!(cardSkip:));
        let right = WIDTH - MARGIN - 90.0;
        let keep = side(right, NSTextAlignment::Right, &green, sel!(cardKeep:));
        let hint = Line::create();
        hint.setSelectable(false);
        hint.setFrame(at(MARGIN + 60.0, 79.0, inner - 120.0, 16.0));
        hint.setAlignment(NSTextAlignment::Center);
        hint.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        hint.setTextColor(Some(&NSColor::secondaryLabelColor()));
        view.addSubview(&hint);
        // 单词左边是念几遍，右边是播放，跟着单词一起滑。
        let beside = |x: f64, action: Sel| {
            let made = tap(at(x, 224.0 - SHEET, SIDE, 28.0), action);
            sheet.addSubview(&made);
            made
        };
        let times = beside(MARGIN - 6.0, sel!(cardTimes:));
        let speak = beside(WIDTH - MARGIN + 6.0 - SIDE, sel!(cardSpeak:));
        let wide = (WIDTH - MARGIN * 2.0) / DICTIONARIES as f64;
        // 字典链接紧挨在 AI 按钮上面。
        let links = std::array::from_fn(|i| {
            let made = tap(
                at(MARGIN + i as f64 * wide, 50.0, wide, 20.0),
                sel!(cardLink:),
            );
            made.setTag(i as isize);
            made.setBordered(false);
            made.setContentTintColor(Some(&NSColor::linkColor()));
            made.setFont(Some(&NSFont::systemFontOfSize(12.0)));
            view.addSubview(&made);
            made
        });
        // 右上角的自动播放，翻单词本时才有。
        let auto = push(
            mtm,
            delegate,
            at(WIDTH - 150.0, HEIGHT - 30.0, 140.0, 22.0),
            sel!(cardAuto:),
        );
        auto.setBordered(false);
        auto.setAlignment(NSTextAlignment::Right);
        auto.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        view.addSubview(&auto);
        let explain = tap(
            at(MARGIN, 12.0, WIDTH - MARGIN * 2.0, 32.0),
            sel!(cardExplain:),
        );
        explain.setControlSize(NSControlSize::Large);
        explain.setBezelColor(Some(&NSColor::controlAccentColor()));
        view.addSubview(&explain);
        let pick = push(mtm, delegate, at(0.0, 0.0, PICK.0, PICK.1), sel!(cardPick:));
        pick.setHidden(true);

        let chat = NSView::new(mtm);
        chat.setFrame(at(0.0, 0.0, WIDTH, CHAT));
        chat.setHidden(true);
        let talk = dress(
            Words::scrollable(),
            at(MARGIN, 52.0, WIDTH - MARGIN * 2.0, CHAT - 56.0),
        );
        if let Some(view) = text_view(&talk) {
            view.setEditable(false);
        }
        let question = NSTextField::textFieldWithString(&NSString::new(), mtm);
        question.setFrame(at(MARGIN, 17.0, WIDTH - MARGIN * 2.0 - 84.0, 24.0));
        // SAFETY: 同上。
        unsafe {
            question.setTarget(Some(AsRef::<AnyObject>::as_ref(delegate)));
            question.setAction(Some(sel!(cardAsk:)));
        }
        // 只有按回车才发送，点到别处不算。
        if let Some(cell) = question.cell() {
            cell.setSendsActionOnEndEditing(false);
        }
        let send = push(
            mtm,
            delegate,
            at(WIDTH - MARGIN - 78.0, 15.0, 80.0, 28.0),
            sel!(cardAsk:),
        );
        chat.addSubview(&talk);
        chat.addSubview(&question);
        chat.addSubview(&send);

        let fold = push(
            mtm,
            delegate,
            at(MARGIN, 6.0, WIDTH - MARGIN * 2.0, 22.0),
            sel!(cardFold:),
        );
        fold.setBordered(false);
        fold.setAlignment(NSTextAlignment::Left);
        fold.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
        fold.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        let mode = NSView::new(mtm);
        mode.setFrame(at(0.0, 0.0, WIDTH, MODE));
        mode.setHidden(true);
        let mode_hint = NSTextField::labelWithString(&NSString::new(), mtm);
        mode_hint.setFrame(at(MARGIN, 46.0, WIDTH - MARGIN * 2.0, 16.0));
        mode_hint.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        mode_hint.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let style = popup(
            mtm,
            delegate,
            at(MARGIN, 13.0, 176.0, 28.0),
            sel!(cardStyle:),
        );
        let settings = push(
            mtm,
            delegate,
            at(WIDTH - MARGIN - 114.0, 13.0, 116.0, 28.0),
            sel!(cardSettings:),
        );
        mode.addSubview(&mode_hint);
        mode.addSubview(&style);
        mode.addSubview(&settings);

        let stamp = NSTextField::labelWithString(&NSString::new(), mtm);
        stamp.setAlignment(NSTextAlignment::Center);
        stamp.setFont(Some(&NSFont::boldSystemFontOfSize(22.0)));
        stamp.setDrawsBackground(true);
        stamp.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        stamp.setFrame(at(MARGIN, HEIGHT - 34.0, inner, 30.0));
        stamp.setHidden(true);
        view.addSubview(&stamp);

        let face = view.into_super();
        face.setFrame(at(0.0, TITLE, WIDTH, HEIGHT));
        let whole = NSView::new(mtm);
        whole.addSubview(&face);
        whole.addSubview(&chat);
        whole.addSubview(&fold);
        whole.addSubview(&mode);
        // 浮在最上面。
        let plate = NSTextField::labelWithString(&NSString::new(), mtm);
        plate.setFrame(at(0.0, 0.0, PICK.0, PICK.1));
        plate.setDrawsBackground(true);
        plate.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        plate.setHidden(true);
        whole.addSubview(&plate);
        whole.addSubview(&pick);
        panel.setContentView(Some(&whole));
        panel.setDelegate(Some(ProtocolObject::from_ref(delegate)));
        Self {
            panel,
            face,
            sheet,
            chat,
            fold,
            mode,
            mode_hint,
            settings,
            talk,
            question,
            send,
            style,
            explain,
            pick,
            plate,
            auto,
            word,
            reading,
            example,
            note,
            links,
            hint,
            skip,
            keep,
            speak,
            times,
            stamp,
        }
    }

    pub fn is_open(&self) -> bool {
        self.panel.isVisible()
    }

    pub fn number(&self) -> isize {
        self.panel.windowNumber()
    }

    pub fn close(&self) {
        self.panel.orderOut(None);
    }

    /// 打开在角色头顶，放不下就挪进屏幕；已经开着就留在原地。
    pub fn open(&self, flip: Flip, pet: (f64, f64), size: f64, work: RectI32) {
        if self.is_open() {
            return;
        }
        let frame = self.panel.frame().size;
        let origin = place(pet, size, (frame.width, frame.height), work);
        let r = flip.to_appkit(origin, (frame.width, frame.height));
        self.panel.setFrameOrigin(CGPoint::new(r.x, r.y));
        self.panel.orderFrontRegardless();
    }

    /// 从上到下排好：卡片、对话、讲解方式。上边留在原处，窗口往下长；下面不够就整个往上挪。
    fn arrange(&self, chat: bool, mode: bool) {
        let mode_high = if mode { MODE } else { 0.0 };
        let foot = TITLE + mode_high;
        let chat_high = if chat { CHAT } else { 0.0 };
        self.mode.setHidden(!mode);
        self.fold
            .setFrameOrigin(CGPoint::new(MARGIN, mode_high + 6.0));
        self.chat.setHidden(!chat);
        self.chat.setFrameOrigin(CGPoint::new(0.0, foot));
        self.face
            .setFrameOrigin(CGPoint::new(0.0, foot + chat_high));
        let high = self
            .panel
            .contentView()
            .map_or(0.0, |v| v.frame().size.height);
        let change = HEIGHT + chat_high + foot - high;
        if change.abs() < 0.5 {
            return;
        }
        let mut frame = self.panel.frame();
        frame.size.height += change;
        frame.origin.y -= change;
        if let Some(screen) = self.panel.screen() {
            frame.origin.y = frame.origin.y.max(screen.visibleFrame().origin.y);
        }
        self.panel.setFrame_display(frame, true);
    }

    /// 照 AI 的设置写好按钮和最下面那一栏。
    pub fn show_ai(&self, s: &Settings) {
        let t = text();
        let first = if s.is_bound() { "" } else { t.ai_bind_first };
        let title = format!("✨ {}{first}", t.ai_explain);
        self.explain.setTitle(&NSString::from_str(&title));
        let names = styles(t);
        let mark = if s.folded { "▸" } else { "▾" };
        let name = names.get(s.style).map_or("", String::as_str);
        let title = format!("{mark} {}：{name}", t.ai_mode);
        self.fold.setTitle(&NSString::from_str(&title));
        self.mode_hint
            .setStringValue(&NSString::from_str(t.ai_mode_hint));
        self.settings
            .setTitle(&NSString::from_str(&format!("{}…", t.ai_settings)));
        fill(&self.style, names, s.style);
        self.arrange(self.is_chatting(), !s.folded);
    }

    /// 选中的讲法。
    pub fn style(&self) -> usize {
        chosen(&self.style)
    }

    /// 打开对话并写上内容，最后一行是正在想或者出错的原因。
    pub fn chat(&self, talk: &str, links: &[(usize, usize, String)], last: &str, busy: bool) {
        self.arrange(true, !self.mode.isHidden());
        let gap = if talk.is_empty() || last.is_empty() {
            ""
        } else {
            "\n\n"
        };
        if let Some(view) = text_view(&self.talk) {
            let text = NSString::from_str(&format!("{talk}{gap}{last}"));
            view.setString(&text);
            view.setTextColor(Some(&NSColor::labelColor()));
            for (from, to, url) in links {
                // SAFETY: 主线程上用；链接的值就该是 NSURL，范围在刚写上的文字里。
                unsafe {
                    if let (Some(store), Some(url)) = (
                        view.textStorage(),
                        NSURL::URLWithString(&NSString::from_str(url)),
                    ) {
                        store.addAttribute_value_range(
                            NSLinkAttributeName,
                            &url,
                            NSRange::new(*from, to - from),
                        );
                    }
                }
            }
            // 追问时翻到最新的；第一次的解释从头看。
            let end = if talk.contains(moni_core::text::text().ai_you) || talk.is_empty() {
                text.length()
            } else {
                0
            };
            view.scrollRangeToVisible(NSRange::new(end, 0));
        }
        self.send.setEnabled(!busy);
        self.explain.setEnabled(!busy);
    }

    /// 自动播放的按钮。开着时写明每张几遍、正在第几遍；`held` 是暂停着。
    pub fn show_auto(&self, auto: &Auto, held: bool) {
        let t = text();
        let (title, color) = if auto.is_on() {
            let mark = if held { "⏸" } else { "⟳" };
            (
                format!("{mark} {} ×{}", t.auto_on, times_label(auto.times())),
                NSColor::controlAccentColor(),
            )
        } else {
            (t.auto_off.to_owned(), NSColor::secondaryLabelColor())
        };
        let title = NSString::from_str(&title);
        // 每帧都会叫，没变就不重画。
        if self.auto.title() != title {
            self.auto.setTitle(&title);
            self.auto.setContentTintColor(Some(&color));
        }
    }

    /// 下面的对话开着。
    pub fn is_chatting(&self) -> bool {
        !self.chat.isHidden()
    }

    /// 卡片占着哪一块，角色不能进来。
    pub fn zone(&self, flip: Flip) -> Option<Zone> {
        self.is_open().then(|| {
            let f = self.panel.frame();
            let (left, bottom) = flip.point((f.origin.x, f.origin.y));
            Zone {
                left,
                top: bottom - f.size.height,
                right: left + f.size.width,
                bottom,
            }
        })
    }

    /// 正在圈字的地方，打字的那格不算。
    fn selecting(&self) -> Option<Retained<NSTextView>> {
        let view = self.panel.firstResponder()?.downcast::<NSTextView>().ok()?;
        (!view.isDescendantOf(&self.question)).then_some(view)
    }

    /// 圈了字就在旁边浮出按钮，没圈就收起来。每帧叫一次；还按着鼠标圈的时候先不出来。
    pub fn float_pick(&self, dragging: bool, auto: &Auto) {
        let spot = self.selection_box();
        if spot.is_none() || !dragging {
            self.pick.setHidden(spot.is_none());
            self.plate.setHidden(spot.is_none());
            self.name_speak(spot.is_some(), auto);
        }
        let Some(r) = spot.filter(|_| !dragging) else {
            return;
        };
        let whole = self.panel.contentView().map_or(r, |v| v.frame()).size;
        let wide = PICK.0;
        let x = (r.origin.x + (r.size.width - wide) * 0.5).clamp(4.0, whole.width - wide - 4.0);
        let above = r.origin.y + r.size.height + 2.0;
        // 上面放不下就放下面，不盖住圈的字。
        let y = if above + PICK.1 <= whole.height {
            above
        } else {
            r.origin.y - PICK.1 - 2.0
        };
        self.plate.setFrameOrigin(CGPoint::new(x, y));
        self.pick.setFrameOrigin(CGPoint::new(x, y));
    }

    /// 单词两边的按钮：左边是念几遍，正在念时写第几遍；右边是播放，能叫停时变成停止。
    fn name_speak(&self, selected: bool, auto: &Auto) {
        let t = text();
        let all = times_label(auto.times());
        let times = match auto.round() {
            Some(n) => format!("{n}/{all}"),
            None => format!("×{all}"),
        };
        let (mark, tip) = if auto.can_stop() {
            ("■", t.card_stop)
        } else if selected {
            ("▶", t.play_selected)
        } else {
            ("▶", t.card_speak)
        };
        for (button, title, tip) in [
            (&self.times, times.as_str(), t.play_times),
            (&self.speak, mark, tip),
        ] {
            let title = NSString::from_str(title);
            // 每帧都会叫，没变就不重画。
            if button.title() != title {
                button.setTitle(&title);
            }
            let tip = NSString::from_str(tip);
            if button.toolTip().as_deref() != Some(&*tip) {
                button.setToolTip(Some(&tip));
            }
        }
    }

    /// 圈的字在窗口里的位置；没圈，或者滚出去看不到了为空。
    fn selection_box(&self) -> Option<CGRect> {
        let view = self.selecting()?;
        let range = view.selectedRange();
        if range.length == 0 || !self.is_open() {
            return None;
        }
        // SAFETY: 第二个参数可以为空。
        let on_screen =
            unsafe { view.firstRectForCharacterRange_actualRange(range, std::ptr::null_mut()) };
        let r = self.panel.convertRectFromScreen(on_screen);
        let seen = view.convertRect_toView(view.visibleRect(), None);
        let inside = r.origin.y + r.size.height > seen.origin.y
            && r.origin.y < seen.origin.y + seen.size.height;
        inside.then_some(r)
    }

    /// 加入以后放开圈的字。
    pub fn deselect(&self) {
        self.panel.makeFirstResponder(None);
    }

    /// 自检用：在单词上点右键，菜单第一项是不是“加入单词本”。
    pub fn right_click_offers(&self) -> bool {
        let r = self.word.convertRect_toView(self.word.bounds(), None);
        let middle = CGPoint::new(
            r.origin.x + r.size.width * 0.5,
            r.origin.y + r.size.height * 0.5,
        );
        let nothing: Option<&AnyObject> = None;
        // SAFETY: 参数类型和系统的声明一致，图形环境可以为空。
        let event: Option<Retained<NSEvent>> = unsafe {
            msg_send![
                NSEvent::class(),
                mouseEventWithType: NSEventType::RightMouseDown,
                location: middle,
                modifierFlags: NSEventModifierFlags::empty(),
                timestamp: 0.0_f64,
                windowNumber: self.number(),
                context: nothing,
                eventNumber: 0_isize,
                clickCount: 1_isize,
                pressure: 1.0_f32,
            ]
        };
        let hit = self.panel.contentView().and_then(|v| v.hitTest(middle));
        let menu = event.zip(hit).and_then(|(e, v)| v.menuForEvent(&e));
        let answers = text_view(&self.talk).is_some_and(|v| v.downcast::<Words>().is_ok());
        answers
            && menu
                .and_then(|m| m.itemAtIndex(0))
                .is_some_and(|i| i.action() == Some(sel!(cardPick:)))
    }

    /// 圈选的地方的全文，以及圈了哪一段。卡片上的字和下面的解释都算。
    pub fn selection(&self) -> Option<(String, usize, usize)> {
        let view = self.selecting()?;
        let range = view.selectedRange();
        let end = range.location.checked_add(range.length)?;
        (range.length > 0).then(|| (view.string().to_string(), range.location, end))
    }

    /// 自检用：像用户那样圈选卡片上的单词。
    pub fn select_word(&self) -> bool {
        // SAFETY: 没有别的要求。
        unsafe { self.word.selectText(None) };
        self.selection().is_some()
    }

    pub fn question(&self) -> String {
        self.question.stringValue().to_string().trim().to_owned()
    }

    pub fn set_question(&self, text: &str) {
        self.question.setStringValue(&NSString::from_str(text));
    }

    /// 卡片正面除了能圈的字，是不是按哪里都能滑。
    pub fn can_swipe_all_over(&self) -> bool {
        let Some(whole) = self.panel.contentView() else {
            return false;
        };
        let base = self.face.frame().origin.y;
        // 单词本的自动播放和窗口边缘不算。
        let mut spots = (1..)
            .map(|i| f64::from(i) * 4.0)
            .take_while(|y| *y < HEIGHT - 32.0);
        spots.all(|y| {
            (4..WIDTH as i32 - 4).step_by(4).all(|x| {
                let hit = whole.hitTest(CGPoint::new(f64::from(x), base + y));
                hit.is_some_and(|v| {
                    [Face::class(), Tap::class(), Line::class(), Words::class()]
                        .iter()
                        .any(|c| v.isKindOfClass(c))
                })
            })
        })
    }

    /// 像真的鼠标那样点一下次数按钮，下一轮才会收到。
    pub fn click_times(&self, mtm: MainThreadMarker) {
        let size = self.times.bounds().size;
        let middle = CGPoint::new(size.width * 0.5, size.height * 0.5);
        let spot = self.times.convertPoint_toView(middle, None);
        for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, spot, NSEventModifierFlags::empty(), 0.0, self.panel.windowNumber(), None, 0, 1, 1.0,
            );
            if let Some(event) = event {
                NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
            }
        }
    }

    /// 单词那块滑开了多远。
    pub fn slid(&self) -> f64 {
        self.sheet.frame().origin.x
    }

    /// 把单词那块滑到 `x`，盖上 `stamp`，往右是绿的，往左是红的，越远越清楚。窗口不动。
    pub fn slide(&self, x: f64, lean: f64, stamp: &str) {
        self.sheet.setFrameOrigin(CGPoint::new(x, SHEET));
        self.stamp.setHidden(lean == 0.0);
        if lean != 0.0 {
            let color = if lean > 0.0 {
                NSColor::systemGreenColor()
            } else {
                NSColor::systemRedColor()
            };
            self.stamp.setStringValue(&NSString::from_str(stamp));
            // 只让字变淡，底色一直盖住后面。
            let color = color.colorWithAlphaComponent(lean.abs());
            self.stamp.setTextColor(Some(&color));
        }
    }

    /// 画出正在看的那张；`note` 是下面那行小字。
    pub fn show(&self, study: &Study, note: &str) {
        let t = text();
        // 上一张还选着字的话先放开。
        self.panel.makeFirstResponder(None);
        self.arrange(false, !self.mode.isHidden());
        self.set_question("");
        self.question
            .setPlaceholderString(Some(&NSString::from_str(t.ai_hint)));
        self.send.setTitle(&NSString::from_str(t.ai_ask));
        self.explain.setEnabled(study.current().is_some());
        self.pick
            .setTitle(&NSString::from_str(&format!("＋ {}", t.pick_word)));
        let book = study.pile() == Pile::Book;
        self.auto.setHidden(!book || study.current().is_none());
        let title = if book {
            format!("{} · {}", t.word_book, study.saved())
        } else {
            t.deck_names[Deck::ALL
                .iter()
                .position(|d| *d == study.deck())
                .unwrap_or_default()]
            .to_owned()
        };
        self.panel.setTitle(&NSString::from_str(&title));
        let (skip, keep) = if book {
            (t.card_remove, t.card_next)
        } else {
            (t.card_skip, t.card_keep)
        };
        // 箭头提示往哪边滑；单词本里往哪边滑都是下一张。
        let titles = if book {
            [format!("✕ {skip}"), String::new()]
        } else {
            [format!("← {skip}"), format!("{keep} →")]
        };
        let [skip, keep] = titles;
        self.speak.setEnabled(study.current().is_some());
        for (button, title) in [(&self.skip, skip), (&self.keep, keep)] {
            button.setTitle(&NSString::from_str(&title));
            button.setEnabled(study.current().is_some());
        }
        self.keep.setHidden(book);
        self.hint.setStringValue(&NSString::from_str(if book {
            t.swipe_next
        } else {
            t.swipe_hint
        }));
        self.hint.setHidden(study.current().is_none());
        for link in &self.links {
            link.setHidden(study.current().is_none());
        }
        match study.current() {
            Some((speech, card)) => self.fill(t, *speech, card),
            None => {
                let empty = if book { t.book_empty } else { t.deck_done };
                self.write(&self.word, "", &font(None, 30.0, false));
                self.write(&self.reading, "", &font(None, 15.0, false));
                self.write(&self.example, empty, &font(None, 15.0, false));
            }
        }
        self.tell(note);
    }

    fn fill(&self, t: &Text, speech: Speech, card: &Card) {
        let count = card.word.chars().count();
        // 字多就缩小，长单词也放得进一行。
        let fits = match speech {
            Speech::Ja => WORD / count.max(1) as f64,
            Speech::En => WORD / (count.max(1) as f64 * 0.62),
        };
        let ja = Some(speech);
        self.write(&self.word, &card.word, &font(ja, fits.min(34.0), true));
        self.write(&self.reading, &card.reading, &font(ja, 15.0, false));
        let example = if card.example.is_empty() {
            t.no_example
        } else {
            &card.example
        };
        self.write(&self.example, example, &font(ja, 16.0, false));
        for (link, (name, url)) in self.links.iter().zip(card.dictionaries(speech)) {
            link.setTitle(&NSString::from_str(&format!("{name} ↗")));
            link.setToolTip(Some(&NSString::from_str(&url)));
        }
    }

    fn write(&self, label: &NSTextField, text: &str, font: &NSFont) {
        label.setFont(Some(font));
        label.setStringValue(&NSString::from_str(text));
    }

    pub fn tell(&self, note: &str) {
        self.note.setStringValue(&NSString::from_str(note));
    }
}

/// 卡片左上角：角色头顶正中，上面放不下就放旁边，不出屏幕。
fn place(pet: (f64, f64), size: f64, card: (f64, f64), work: RectI32) -> (f64, f64) {
    let gap = 12.0;
    let (left, top) = (f64::from(work.left), f64::from(work.top));
    let (right, bottom) = (f64::from(work.right), f64::from(work.bottom));
    let above = pet.1 - size * 0.5 - gap - card.1;
    let (x, y) = if above >= top {
        (pet.0 - card.0 * 0.5, above)
    } else {
        let beside = pet.0 + size * 0.5 + gap;
        let x = if beside + card.0 <= right {
            beside
        } else {
            pet.0 - size * 0.5 - gap - card.0
        };
        (x, pet.1 - card.1 * 0.5)
    };
    (
        x.min(right - card.0).max(left),
        y.min(bottom - card.1).max(top),
    )
}

/// 日语指定日文字体：系统语言是中文时，同一个汉字默认会画成中文字形。
fn font(speech: Option<Speech>, size: f64, bold: bool) -> Retained<NSFont> {
    let japanese = || {
        let name = if bold {
            "HiraginoSans-W6"
        } else {
            "HiraginoSans-W3"
        };
        NSFont::fontWithName_size(&NSString::from_str(name), size)
    };
    (speech == Some(Speech::Ja))
        .then(japanese)
        .flatten()
        .unwrap_or_else(|| {
            // SAFETY: 系统常量。
            let weight = unsafe {
                if bold {
                    NSFontWeightMedium
                } else {
                    NSFontWeightRegular
                }
            };
            NSFont::systemFontOfSize_weight(size, weight)
        })
}

/// 用默认浏览器打开第几个字典。
pub fn look_up(speech: Speech, card: &Card, index: usize) {
    if let Some((_, url)) = card.dictionaries(speech).get(index) {
        browse(url);
    }
}

/// 剪贴板里的文字。只在用户点了“加入复制的单词”时才读。
pub fn copied() -> Option<String> {
    // SAFETY: 系统常量。
    let kind = unsafe { NSPasteboardTypeString };
    let text = NSPasteboard::generalPasteboard().stringForType(kind)?;
    Some(text.to_string())
}

/// 会从线上更新的东西。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Online {
    Deck(Deck),
    /// AI 的模型表。
    Models,
}

/// 在后台下载词库，下好了在主循环里收。
pub struct Downloads {
    send: Sender<(Online, Option<String>)>,
    receive: Receiver<(Online, Option<String>)>,
    /// 这次运行已经试过的，失败了也不反复打扰网络。
    tried: Vec<Online>,
}

impl Default for Downloads {
    fn default() -> Self {
        let (send, receive) = channel();
        Self {
            send,
            receive,
            tried: Vec::new(),
        }
    }
}

impl Downloads {
    pub fn start(&mut self, what: Online) {
        if self.tried.contains(&what) {
            return;
        }
        self.tried.push(what);
        let send = self.send.clone();
        std::thread::spawn(move || {
            // 程序正在退出时没人收，不要紧。
            let url = match what {
                Online::Deck(deck) => deck.url(),
                Online::Models => models_url(),
            };
            let _ = send.send((what, fetch(&url)));
        });
    }

    pub fn finished(&self) -> Option<(Online, String)> {
        self.receive
            .try_iter()
            .find_map(|(what, text)| Some((what, text?)))
    }
}

fn fetch(url: &str) -> Option<String> {
    String::from_utf8(download(url)?).ok()
}

/// 下载一个文件，在后台线程用。
pub fn download(url: &str) -> Option<Vec<u8>> {
    autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str(url))?;
        let data = NSData::dataWithContentsOfURL(&url)?;
        (data.len() <= LARGEST).then(|| data.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_stays_on_screen_and_off_the_pet() {
        let work = RectI32::new(0, 25, 1440, 850);
        let card = (340.0, 260.0);
        for pet in [
            (700.0, 600.0),
            (10.0, 810.0),
            (1430.0, 810.0),
            (700.0, 60.0),
            (1430.0, 60.0),
            (5.0, 30.0),
        ] {
            let (x, y) = place(pet, 80.0, card, work);
            assert!(x >= 0.0 && x + card.0 <= 1440.0, "{pet:?} {x}");
            assert!(y >= 25.0 && y + card.1 <= 850.0, "{pet:?} {y}");
            let apart = x >= pet.0 + 40.0
                || x + card.0 <= pet.0 - 40.0
                || y >= pet.1 + 40.0
                || y + card.1 <= pet.1 - 40.0;
            assert!(apart, "{pet:?} 被卡片盖住");
        }
    }

    #[test]
    fn decks_can_be_read_from_a_url() {
        let path = std::env::temp_dir().join(format!("moni-fetch-{}.tsv", std::process::id()));
        std::fs::write(&path, "word\n猫\n").unwrap();
        let text = fetch(&format!("file://{}", path.display()));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(text.as_deref(), Some("word\n猫\n"));
        assert_eq!(fetch("file:///没有这个文件"), None);
    }
}
