//! 能圈字的文字框：右键菜单多了“加入单词本”和“播放”。
//!
//! 卡片上的几行字共用它当编辑框，AI 的解释也显示在它里面。

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSEvent, NSMenu, NSMenuItem, NSScrollView, NSSelectionGranularity, NSTextField,
    NSTextInputClient, NSTextView, NSView,
};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSRange, NSString, ns_string};

use moni_core::text::text;

/// 菜单里最多写出几个字。
const SHOWN: usize = 14;

define_class!(
    // SAFETY: NSTextView 对子类没有额外要求，这个类也没有实现 Drop。
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoniCatWords"]
    pub struct Words;

    impl Words {
        /// 在没圈的字上点右键，先圈好那个词。
        #[unsafe(method_id(menuForEvent:))]
        fn menu(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.select_under(event);
            let menu: Option<Retained<NSMenu>> =
                unsafe { msg_send![super(self), menuForEvent: event] };
            let menu = menu.unwrap_or_else(|| NSMenu::new(self.mtm()));
            if let Some(word) = selected(self) {
                self.offer(&menu, &word);
            }
            Some(menu)
        }
    }
);

define_class!(
    // SAFETY: NSTextField 对子类没有额外要求，这个类也没有实现 Drop。
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoniCatLine"]
    pub struct Line;

    impl Line {
        /// 只有写着字的地方才接鼠标，两边的空白留给滑卡片。
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, point: CGPoint) -> Option<Retained<NSView>> {
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            hit.filter(|_| self.currentEditor().is_some() || self.is_on_text(point.x))
        }

        /// 没圈过字的标签系统不给菜单：先圈好鼠标下的词，再用编辑框的菜单。
        #[unsafe(method_id(menuForEvent:))]
        fn menu(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.word_menu(event)
        }
    }
);

impl Line {
    /// 字是居中的，`x` 按上一层的坐标。
    fn is_on_text(&self, x: f64) -> bool {
        let frame = self.frame();
        let wide = self
            .cell()
            .map_or(0.0, |c| c.cellSizeForBounds(self.bounds()).width);
        let middle = frame.origin.x + frame.size.width * 0.5;
        self.isSelectable() && (x - middle).abs() <= wide * 0.5 + 4.0
    }

    fn word_menu(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
        if !self.isSelectable() {
            return None;
        }
        if self.currentEditor().is_none() {
            // SAFETY: 没有别的要求。
            unsafe { self.selectText(None) };
        }
        let editor = self.currentEditor()?.downcast::<Words>().ok()?;
        editor.setSelectedRange(NSRange::new(0, 0));
        editor.menuForEvent(event)
    }

    /// 会换行、能圈选的一段字。
    pub fn create() -> Retained<Self> {
        // SAFETY: 继承来的类方法，建立的是这个子类。
        unsafe { msg_send![Self::class(), wrappingLabelWithString: ns_string!("")] }
    }
}

impl Words {
    /// 给卡片上的几行字共用的编辑框。
    pub fn editor(mtm: MainThreadMarker) -> Retained<Self> {
        thread_local! {
            static EDITOR: OnceCell<Retained<Words>> = const { OnceCell::new() };
        }
        EDITOR.with(|e| {
            e.get_or_init(|| {
                // SAFETY: 和 NSTextView 一样用 `init` 建立。
                let made: Retained<Self> = unsafe { msg_send![Self::alloc(mtm), init] };
                made.setFieldEditor(true);
                made
            })
            .clone()
        })
    }

    /// 能滚动的一整块。
    pub fn scrollable() -> Retained<NSScrollView> {
        // SAFETY: 继承来的类方法，建立的是这个子类。
        unsafe { msg_send![Self::class(), scrollableTextView] }
    }

    /// 还没圈字时，圈好鼠标正下方的那个词。系统自己圈的话，点在最后一个字的右半边会落空。
    fn select_under(&self, event: &NSEvent) {
        let Some(window) = self.window().filter(|_| self.selectedRange().length == 0) else {
            return;
        };
        let point = window.convertPointToScreen(event.locationInWindow());
        let index = self.characterIndexForPoint(point);
        if index >= self.string().length() {
            return;
        }
        let one = NSRange::new(index, 1);
        // SAFETY: 第二个参数可以为空。
        let r = unsafe { self.firstRectForCharacterRange_actualRange(one, std::ptr::null_mut()) };
        let inside = |v: f64, from: f64, size: f64| v >= from && v <= from + size;
        // 点在空白处时系统给的是最近的字，那不算。
        if inside(point.x, r.origin.x, r.size.width) && inside(point.y, r.origin.y, r.size.height) {
            let word = self.selectionRangeForProposedRange_granularity(
                one,
                NSSelectionGranularity::SelectByWord,
            );
            self.setSelectedRange(word);
        }
    }

    fn offer(&self, menu: &NSMenu, word: &str) {
        // 卡片窗口的代理就是处理按钮的那个对象。
        let Some(target) = self.window().and_then(|w| w.delegate()) else {
            return;
        };
        let mut short: String = word.chars().take(SHOWN).collect();
        if short.len() < word.len() {
            short.push('…');
        }
        let t = text();
        let items = [
            (t.pick_word, sel!(cardPick:)),
            (t.card_speak, sel!(cardListen:)),
        ];
        for (i, (name, action)) in items.into_iter().enumerate() {
            let title = format!("{name}「{short}」");
            // SAFETY: 代理实现了这两个方法，而且和程序活得一样久。
            let item = unsafe {
                let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.mtm()),
                    &NSString::from_str(&title),
                    Some(action),
                    ns_string!(""),
                );
                item.setTarget(Some(AsRef::<AnyObject>::as_ref(&*target)));
                item
            };
            menu.insertItem_atIndex(&item, i as isize);
        }
        menu.insertItem_atIndex(&NSMenuItem::separatorItem(self.mtm()), 2);
    }
}

/// 圈着的字，没有就是空。
fn selected(view: &NSTextView) -> Option<String> {
    let range = view.selectedRange();
    (range.length > 0).then(|| {
        let all: Vec<u16> = view.string().to_string().encode_utf16().collect();
        let end = (range.location + range.length).min(all.len());
        let part = all.get(range.location..end).unwrap_or_default();
        String::from_utf16_lossy(part).trim().to_owned()
    })
}
