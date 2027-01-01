//! 动物园的小窗口：还没进房间时填房间码和名字，进了以后看成员和战绩。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSColor, NSFont, NSLineBreakMode, NSPanel, NSPasteboard,
    NSPasteboardTypeString, NSStatusWindowLevel, NSTextAlignment, NSTextField, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use moni_core::text::{Text, text};
use moni_core::zoo::level::title;
use moni_core::zoo::words::fill;
use moni_net::hub::{Board, Why};

use super::Delegate;
use super::ai::{at, push};

const WIDTH: f64 = 420.0;
const MARGIN: f64 = 20.0;
const INNER: f64 = WIDTH - MARGIN * 2.0;
/// 文字框从哪里开始。
const FIELD: f64 = 86.0;

/// 房间里的一个人现在怎么样。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reach {
    Linked,
    Unreachable,
    Offline,
}

#[derive(Clone, Debug, Default)]
pub struct RoomView {
    pub name: String,
    /// 名字、级别、连没连上。自己不在里面。
    pub others: Vec<(String, u32, Option<Reach>)>,
    pub board: Option<Board>,
    /// 要说的一句话，比如连不上服务器。
    pub note: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Tone {
    Main,
    Quiet,
    Accent,
    Good,
    Bad,
}

/// 窗口里的一段字。`y` 从上往下数。
#[derive(Clone, Debug, PartialEq)]
struct Line {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    text: String,
    size: f64,
    tone: Tone,
    bold: bool,
    right: bool,
    wrap: bool,
}

impl Line {
    fn new((x, y, width, height): (f64, f64, f64, f64), text: &str, size: f64, tone: Tone) -> Self {
        Self {
            x,
            y,
            width,
            height,
            text: text.to_owned(),
            size,
            tone,
            bold: false,
            right: false,
            wrap: false,
        }
    }
}

/// 加入窗口里除了文字框和按钮以外的字，以及各样东西的位置（从上往下数）。
const JOIN_HIGH: f64 = 314.0;
const CODE_TOP: f64 = 18.0;
const NAME_TOP: f64 = 54.0;
const GO_TOP: f64 = 110.0;

fn join_lines(note: &str, t: &Text) -> Vec<Line> {
    let z = &t.zoo;
    let wrap = |l: Line| Line { wrap: true, ..l };
    vec![
        Line::new(
            (MARGIN, CODE_TOP + 3.0, 82.0, 18.0),
            z.code,
            13.0,
            Tone::Main,
        ),
        Line::new(
            (MARGIN, NAME_TOP + 3.0, 82.0, 18.0),
            z.name,
            13.0,
            Tone::Main,
        ),
        Line::new(
            (MARGIN + FIELD, NAME_TOP + 28.0, INNER - FIELD, 16.0),
            z.name_hint,
            11.0,
            Tone::Quiet,
        ),
        wrap(Line::new(
            (MARGIN, 150.0, INNER, 40.0),
            note,
            13.0,
            Tone::Bad,
        )),
        wrap(Line::new(
            (MARGIN, 196.0, INNER, 104.0),
            z.about,
            12.0,
            Tone::Quiet,
        )),
    ]
}

fn room_lines(v: &RoomView, t: &Text) -> (Vec<Line>, f64) {
    let z = &t.zoo;
    let mut out = Vec::new();
    let mut y = 14.0;
    let line = |out: &mut Vec<Line>, y: &mut f64, text: &str, size, tone| {
        out.push(Line::new((MARGIN, *y, INNER, 20.0), text, size, tone));
        *y += 24.0;
    };
    if !v.note.is_empty() {
        let note = Line::new((MARGIN, y, INNER, 36.0), &v.note, 13.0, Tone::Bad);
        out.push(Line { wrap: true, ..note });
        y += 40.0;
    }
    if let Some(b) = &v.board {
        let level = fill(
            z.level,
            &[("n", &b.level.lv.to_string()), ("a", title(b.level.lv, t))],
        );
        let need = if b.level.need > 0 {
            format!("{level}　{} / {}", b.level.xp, b.level.need)
        } else {
            level
        };
        line(&mut out, &mut y, &need, 15.0, Tone::Accent);
        let today = [
            ("a", &*b.today.xp.to_string()),
            ("b", &*b.today.cap.to_string()),
        ];
        line(&mut out, &mut y, &fill(z.today, &today), 12.0, Tone::Quiet);
        let mine = b.pets.iter().find(|p| p.no == b.me);
        if let Some(p) = mine.filter(|p| p.games > 0) {
            let all = [("a", &*p.games.to_string()), ("b", &*p.wins.to_string())];
            let text = format!(
                "{}　{} {}　{} {}",
                fill(z.history, &all),
                z.kos,
                p.ko,
                z.out,
                p.out
            );
            line(&mut out, &mut y, &text, 13.0, Tone::Main);
            if let Some(n) = p.nemesis {
                let who = name_of(b, n.no, t);
                let text = fill(z.nemesis, &[("a", &who), ("n", &n.n.to_string())]);
                line(&mut out, &mut y, &text, 13.0, Tone::Main);
            }
        }
        for (label, week) in [(z.this_week, Some(&b.week)), (z.last_week, b.weeks.first())] {
            let Some(week) = week.filter(|w| !w.medals.is_empty()) else {
                continue;
            };
            y += 4.0;
            let head = Line::new((MARGIN, y, INNER, 18.0), label, 13.0, Tone::Main);
            out.push(Line { bold: true, ..head });
            y += 22.0;
            let mut shown = 0;
            for m in &week.medals {
                let Some(k) = KEYS.iter().position(|k| *k == m.key) else {
                    continue;
                };
                let x = MARGIN + f64::from(shown % 2) * (INNER / 2.0);
                let row = y + f64::from(shown / 2) * 20.0;
                let text = format!("{}　{} {}", z.medals[k], name_of(b, m.no, t), m.value);
                let place = (x, row, INNER / 2.0 - 6.0, 18.0);
                out.push(Line::new(place, &text, 12.0, Tone::Main));
                shown += 1;
            }
            y += f64::from((shown + 1) / 2) * 20.0;
        }
        if mine.is_none_or(|p| p.games == 0) {
            line(&mut out, &mut y, z.nothing_yet, 13.0, Tone::Quiet);
        }
    }
    y += 10.0;
    members(&mut out, &mut y, v, t);
    (out, y + 12.0)
}

/// 房间里的别人。人多时两个一行、不写级别，小屏幕也放得下。
fn members(out: &mut Vec<Line>, y: &mut f64, v: &RoomView, t: &Text) {
    // 两栏之间。再宽的话，8 个汉字的名字就放不下了。
    const GAP: f64 = 8.0;
    let z = &t.zoo;
    let others = &v.others[..v.others.len().min(19)];
    let columns = if others.len() > 8 { 2 } else { 1 };
    let wide = (INNER - GAP * (columns - 1) as f64) / columns as f64;
    for (i, (name, level, reach)) in others.iter().enumerate() {
        let (word, tone) = match reach {
            Some(Reach::Linked) => (z.linked, Tone::Good),
            Some(Reach::Unreachable) => (z.unlinked, Tone::Bad),
            Some(Reach::Offline) => (z.offline, Tone::Quiet),
            None => ("…", Tone::Quiet),
        };
        let x = MARGIN + (i % columns) as f64 * (wide + GAP);
        let row = *y + (i / columns) as f64 * 22.0;
        let name_wide = if columns == 1 { 146.0 } else { wide - 78.0 };
        out.push(Line::new((x, row, name_wide, 18.0), name, 13.0, Tone::Main));
        if columns == 1 {
            let who = fill(
                z.level,
                &[("n", &level.to_string()), ("a", title(*level, t))],
            );
            out.push(Line::new(
                (x + 150.0, row, 146.0, 18.0),
                &who,
                12.0,
                Tone::Quiet,
            ));
        }
        let state = Line::new((x + wide - 78.0, row, 78.0, 18.0), word, 12.0, tone);
        out.push(Line {
            right: true,
            ..state
        });
    }
    *y += others.len().div_ceil(columns) as f64 * 22.0;
}

/// 榜上奖牌的名字，次序同 `Words::medals`。
const KEYS: [&str; 6] = ["ko", "shot", "ram", "assist", "best", "taken"];

fn name_of(b: &Board, no: u32, t: &Text) -> String {
    match b.pets.iter().find(|p| p.no == no) {
        Some(p) if !p.left => p.name.clone(),
        _ => t.zoo.gone.to_owned(),
    }
}

/// 出错时说什么。
pub fn explain(why: Why, t: &Text) -> &'static str {
    let z = &t.zoo;
    match why {
        Why::BadCode => z.bad_code,
        Why::OldCode => z.old_code,
        Why::Full => z.full,
        Why::Kicked | Why::Forgotten => z.kicked,
        Why::Closed => z.closed,
        Why::BadName => z.bad_name,
        Why::Clock => z.clock,
        Why::Busy => z.busy,
        Why::Network => z.network,
        Why::Refused | Why::Strange => z.update,
    }
}

pub struct RoomWindow {
    mtm: MainThreadMarker,
    panel: Retained<NSPanel>,
    /// 填房间码和名字的那几样，进了房间就藏起来。
    code: Retained<NSTextField>,
    name: Retained<NSTextField>,
    go: Retained<NSButton>,
    labels: Vec<Retained<NSTextField>>,
    shown: Vec<Line>,
    note: String,
    busy: bool,
    /// 在房间里时看到的；没进房间时为空。
    room: Option<RoomView>,
}

impl RoomWindow {
    pub fn create(mtm: MainThreadMarker, delegate: &Delegate) -> Self {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(WIDTH, JOIN_HIGH)),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: 窗口由 `Retained` 管着，关闭时不能再多释放一次。
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setLevel(NSStatusWindowLevel + 1);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let view = NSView::new(mtm);
        let field = |top: f64| {
            let made = NSTextField::textFieldWithString(&NSString::new(), mtm);
            made.setFrame(at(
                MARGIN + FIELD,
                JOIN_HIGH - top - 24.0,
                INNER - FIELD,
                24.0,
            ));
            // SAFETY: `Delegate` 实现了 `zooJoin:`，而且和程序活得一样久。
            unsafe {
                made.setTarget(Some(AsRef::<AnyObject>::as_ref(delegate)));
                made.setAction(Some(sel!(zooJoin:)));
            }
            // 只有按回车才加入，点到别处不算。
            if let Some(cell) = made.cell() {
                cell.setSendsActionOnEndEditing(false);
            }
            view.addSubview(&made);
            made
        };
        let (code, name) = (field(CODE_TOP), field(NAME_TOP));
        let go = push(
            mtm,
            delegate,
            at(MARGIN - 4.0, JOIN_HIGH - GO_TOP - 32.0, INNER + 8.0, 32.0),
            sel!(zooJoin:),
        );
        view.addSubview(&go);
        panel.setContentView(Some(&view));
        // 按 Tab 在两个框之间走。
        // SAFETY: 两个框和窗口活得一样久。
        unsafe {
            code.setNextKeyView(Some(&name));
            name.setNextKeyView(Some(&code));
        }
        Self {
            mtm,
            panel,
            code,
            name,
            go,
            labels: Vec::new(),
            shown: Vec::new(),
            note: String::new(),
            busy: false,
            room: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.panel.isVisible()
    }

    pub fn is_room(&self) -> bool {
        self.room.is_some()
    }

    pub fn close(&self) {
        self.panel.orderOut(None);
    }

    fn open(&mut self) {
        self.refresh();
        if !self.is_open() {
            self.panel.center();
            self.panel.orderFrontRegardless();
        }
    }

    /// `typing` 为真时马上就能打字：是用户自己点开的。
    pub fn open_join(&mut self, code: &str, name: &str, note: &str, typing: bool) {
        self.room = None;
        note.clone_into(&mut self.note);
        self.busy = false;
        self.code.setStringValue(&NSString::from_str(code));
        self.name.setStringValue(&NSString::from_str(name));
        self.open();
        if typing {
            self.panel.makeKeyWindow();
            // 还缺哪一格就先填哪一格。
            let first = if code.is_empty() {
                &self.code
            } else {
                &self.name
            };
            self.panel.makeFirstResponder(Some(first));
        }
    }

    pub fn open_room(&mut self, v: RoomView) {
        self.room = Some(v);
        self.open();
    }

    pub fn show_room(&mut self, v: RoomView) {
        self.room = Some(v);
    }

    /// 填好的房间码和名字。
    pub fn typed(&self) -> (String, String) {
        // 正在打的字也要算进去。
        (
            self.code.stringValue().to_string(),
            self.name.stringValue().to_string(),
        )
    }

    pub fn join_state(&mut self, note: &str, busy: bool) {
        note.clone_into(&mut self.note);
        self.busy = busy;
    }

    /// 照现在的内容摆好，没变的不动。
    pub fn refresh(&mut self) {
        let t = text();
        let (lines, high, title) = match &self.room {
            Some(v) => {
                let (lines, high) = room_lines(v, t);
                (lines, high, format!("{} · {}", t.zoo.zoo, v.name))
            }
            None => (
                join_lines(&self.note, t),
                JOIN_HIGH,
                t.zoo.join_title.to_owned(),
            ),
        };
        self.panel.setTitle(&NSString::from_str(&title));
        let joining = self.room.is_none();
        for field in [&self.code, &self.name] {
            field.setHidden(!joining);
            field.setEnabled(!self.busy);
        }
        self.go.setHidden(!joining);
        self.go.setEnabled(!self.busy);
        let go = if self.busy { t.zoo.joining } else { t.zoo.go };
        self.go.setTitle(&NSString::from_str(go));
        if lines == self.shown {
            return;
        }
        self.resize(high);
        for label in self.labels.drain(..) {
            label.removeFromSuperview();
        }
        if let Some(view) = self.panel.contentView() {
            self.labels = lines.iter().map(|l| label(self.mtm, l, high)).collect();
            for label in &self.labels {
                view.addSubview(label);
            }
        }
        self.shown = lines;
    }

    /// 变高变矮时上边留在原处。
    fn resize(&self, high: f64) {
        let old = self.panel.frame();
        self.panel.setContentSize(CGSize::new(WIDTH, high));
        let new = self.panel.frame();
        let top = old.origin.y + old.size.height;
        self.panel
            .setFrameOrigin(CGPoint::new(new.origin.x, top - new.size.height));
    }
}

fn label(mtm: MainThreadMarker, l: &Line, high: f64) -> Retained<NSTextField> {
    let words = NSString::from_str(&l.text);
    let made = if l.wrap {
        NSTextField::wrappingLabelWithString(&words, mtm)
    } else {
        let made = NSTextField::labelWithString(&words, mtm);
        made.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        made
    };
    made.setFrame(at(l.x, high - l.y - l.height, l.width, l.height));
    made.setFont(Some(&font(l)));
    let color = match l.tone {
        Tone::Main => NSColor::labelColor(),
        Tone::Quiet => NSColor::secondaryLabelColor(),
        Tone::Accent => NSColor::controlAccentColor(),
        Tone::Good => NSColor::systemGreenColor(),
        Tone::Bad => NSColor::systemRedColor(),
    };
    made.setTextColor(Some(&color));
    if l.right {
        made.setAlignment(NSTextAlignment::Right);
    }
    made
}

fn font(l: &Line) -> Retained<NSFont> {
    if l.bold {
        NSFont::boldSystemFontOfSize(l.size)
    } else {
        NSFont::systemFontOfSize(l.size)
    }
}

/// 剪贴板里的文字。只在用户点了「加入房间」时才读，找里面的房间码。
pub fn copied() -> Option<String> {
    // SAFETY: 系统常量。
    let kind = unsafe { NSPasteboardTypeString };
    NSPasteboard::generalPasteboard()
        .stringForType(kind)
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use objc2_app_kit::{
        NSFontAttributeName, NSStringDrawing as _, NSStringDrawingOptions,
        NSStringNSExtendedStringDrawing as _,
    };
    use objc2_foundation::NSDictionary;

    use super::*;
    use moni_core::text::Lang;
    use moni_net::hub::{Level, Medal, Nemesis, Pet, Today, Week};

    fn apart(lines: &[Line], high: f64) {
        for (i, a) in lines.iter().enumerate() {
            assert!(
                a.x >= MARGIN && a.x + a.width <= WIDTH - MARGIN + 0.1,
                "{a:?}"
            );
            assert!(a.y + a.height <= high, "{a:?}");
            for b in &lines[i + 1..] {
                let clear = a.x + a.width <= b.x
                    || b.x + b.width <= a.x
                    || a.y + a.height <= b.y
                    || b.y + b.height <= a.y;
                assert!(clear, "{a:?} {b:?}");
            }
        }
    }

    /// 用系统字体真的排一遍，返回要多宽多高。标签左右各有 2 点空白。
    fn measure(l: &Line) -> (f64, f64) {
        let words = NSString::from_str(&l.text);
        let font = font(l);
        // SAFETY: 字体那一项放的是 NSFont。
        let size = unsafe {
            let style = NSDictionary::from_slices::<NSString>(
                &[NSFontAttributeName],
                &[AsRef::<AnyObject>::as_ref(&*font)],
            );
            if l.wrap {
                let room = CGSize::new(l.width - 4.0, 1000.0);
                let how = NSStringDrawingOptions::UsesLineFragmentOrigin;
                words
                    .boundingRectWithSize_options_attributes_context(room, how, Some(&style), None)
                    .size
            } else {
                words.sizeWithAttributes(Some(&style))
            }
        };
        (size.width + 4.0, size.height)
    }

    fn view() -> RoomView {
        let week = Week {
            from: 0,
            medals: KEYS
                .iter()
                .map(|k| Medal {
                    key: (*k).to_owned(),
                    no: 1,
                    value: 9,
                })
                .collect(),
        };
        let pet = Pet {
            no: 1,
            name: "阿明".into(),
            games: 3,
            nemesis: Some(Nemesis { no: 7, n: 2 }),
            ..Pet::default()
        };
        RoomView {
            name: "研发部".into(),
            others: vec![("一二三四五六七八".into(), 30, Some(Reach::Unreachable)); 19],
            board: Some(Board {
                me: 1,
                level: Level {
                    lv: 4,
                    xp: 20,
                    need: 220,
                },
                today: Today { xp: 30, cap: 400 },
                week: week.clone(),
                weeks: vec![week],
                pets: vec![pet],
            }),
            note: "连不上".into(),
        }
    }

    #[test]
    fn nothing_overlaps_even_with_a_full_room() {
        let mut v = view();
        for lang in Lang::ALL {
            let t = lang.text();
            for n in [19, 8] {
                v.others.resize(19, v.others[0].clone());
                v.others.truncate(n);
                let (lines, high) = room_lines(&v, t);
                apart(&lines, high);
                // 13 寸的笔记本也要整个看得到。
                assert!(high <= 660.0, "{high}");
            }
            let lines = join_lines("x", t);
            apart(&lines, JOIN_HIGH);
            // 字不压着文字框和按钮。
            for l in &lines {
                let over = |top: f64, high: f64, left: f64| {
                    l.y < top + high && top < l.y + l.height && l.x + l.width > left
                };
                assert!(!over(CODE_TOP, 24.0, MARGIN + FIELD), "{l:?}");
                assert!(!over(NAME_TOP, 24.0, MARGIN + FIELD), "{l:?}");
                assert!(!over(GO_TOP, 32.0, MARGIN), "{l:?}");
            }
        }
        // 走了的人还在记录里，名字不显示。
        let board = v.board.as_ref().unwrap();
        assert_eq!(name_of(board, 7, Lang::Zh.text()), "已退出");
    }

    /// 三种语言里，说明不会被切掉，一行的也放得下。
    #[test]
    fn every_sentence_fits_its_place() {
        let why = [
            Why::BadCode,
            Why::OldCode,
            Why::Full,
            Why::Kicked,
            Why::Closed,
            Why::BadName,
            Why::Clock,
            Why::Busy,
            Why::Network,
            Why::Strange,
        ];
        let mut small = view();
        small.others.truncate(8);
        for lang in Lang::ALL {
            let t = lang.text();
            let mut lines: Vec<Line> = why
                .iter()
                .flat_map(|w| join_lines(explain(*w, t), t))
                .collect();
            for reach in [
                Some(Reach::Linked),
                Some(Reach::Offline),
                Some(Reach::Unreachable),
            ] {
                for v in [view(), small.clone()] {
                    let mut v = v;
                    v.note = t.zoo.network.to_owned();
                    for o in &mut v.others {
                        o.2 = reach;
                    }
                    lines.extend(room_lines(&v, t).0);
                }
            }
            for l in lines {
                let (w, h) = measure(&l);
                assert!(
                    w <= l.width + 0.5 && h <= l.height + 0.5,
                    "{l:?} 要 {w:.0}×{h:.0}"
                );
            }
        }
    }
}
