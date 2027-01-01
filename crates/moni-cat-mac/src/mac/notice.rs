//! 检查更新的小窗口：有新版本时在角色旁边说一声，不抢焦点。

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSPanel, NSStatusWindowLevel, NSTextField, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use moni_core::geometry::RectI32;
use moni_core::text::text;
use moni_core::update::Notice;

use super::Delegate;
use super::ai::{at, push};
use super::card::place;
use crate::screen::Flip;

const WIDTH: f64 = 330.0;
const MARGIN: f64 = 16.0;
const INNER: f64 = WIDTH - MARGIN * 2.0;
/// 按钮那一排多高。
const FOOT: f64 = 46.0;

pub struct NoticeWindow {
    panel: Retained<NSPanel>,
    words: Retained<NSTextField>,
    later: Retained<NSButton>,
    get: Retained<NSButton>,
    notice: Option<Notice>,
}

impl NoticeWindow {
    pub fn create(mtm: MainThreadMarker, delegate: &Delegate) -> Self {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(WIDTH, 100.0)),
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
        let words = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
        view.addSubview(&words);
        let half = INNER / 2.0;
        let later = push(
            mtm,
            delegate,
            at(MARGIN - 4.0, 10.0, half, 28.0),
            sel!(updateLater:),
        );
        let get = push(
            mtm,
            delegate,
            at(MARGIN + half + 4.0, 10.0, half, 28.0),
            sel!(updateGet:),
        );
        // 最显眼的那个。
        get.setKeyEquivalent(&NSString::from_str("\r"));
        view.addSubview(&later);
        view.addSubview(&get);
        panel.setContentView(Some(&view));
        Self {
            panel,
            words,
            later,
            get,
            notice: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.panel.isVisible()
    }

    /// 正在说的事；关着时为空。
    pub fn notice(&self) -> Option<Notice> {
        self.notice.filter(|_| self.is_open())
    }

    /// 自检用：字和按钮都在窗口里，没有叠在一起。
    pub fn fits(&self) -> bool {
        let (words, get) = (self.words.frame(), self.get.frame());
        let high = self
            .panel
            .contentView()
            .map_or(0.0, |v| v.frame().size.height);
        words.size.height > 30.0
            && words.origin.y >= get.origin.y + get.size.height
            && words.origin.y + words.size.height < high
    }

    pub fn close(&self) {
        self.panel.orderOut(None);
    }

    /// 说这件事。已经开着就留在原地，只换内容。
    pub fn show(&mut self, notice: Notice, flip: Flip, pet: (f64, f64), size: f64, work: RectI32) {
        self.notice = Some(notice);
        self.refresh();
        if self.is_open() {
            return;
        }
        let frame = self.panel.frame().size;
        let origin = place(pet, size, (frame.width, frame.height), work);
        let r = flip.to_appkit(origin, (frame.width, frame.height));
        self.panel.setFrameOrigin(CGPoint::new(r.x, r.y));
        self.panel.orderFrontRegardless();
    }

    /// 照现在的语言写好，窗口跟着字的多少变高，上边留在原处。
    pub fn refresh(&self) {
        let Some(notice) = self.notice else {
            return;
        };
        let t = text();
        self.panel.setTitle(&NSString::from_str(t.update_check));
        self.later.setTitle(&NSString::from_str(t.update_later));
        self.get.setTitle(&NSString::from_str(t.update_get));
        let offers = notice.offer().is_some();
        self.later.setHidden(!offers);
        self.get.setHidden(!offers);
        self.words
            .setStringValue(&NSString::from_str(&notice.message(t)));
        let room = CGSize::new(INNER, 1000.0);
        let high = self.words.sizeThatFits(room).height.ceil();
        let foot = if offers { FOOT } else { MARGIN };
        self.words.setFrame(at(MARGIN, foot, INNER, high));
        let old = self.panel.frame();
        self.panel
            .setContentSize(CGSize::new(WIDTH, foot + high + 14.0));
        let new = self.panel.frame();
        let top = old.origin.y + old.size.height;
        self.panel
            .setFrameOrigin(CGPoint::new(new.origin.x, top - new.size.height));
    }
}
