//! 卡片正面：在空白处或按钮上按住拖，或者用触控板两指左右滑。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSButton, NSEvent, NSEventPhase, NSView};
use objc2_foundation::ns_string;

use super::with_app;

/// 手指或鼠标做了什么。
#[derive(Clone, Copy, Debug)]
pub enum Hand {
    /// 真为鼠标按下。
    Press(bool),
    Pull(f64, f64),
    Release,
    Cancel,
}

define_class!(
    // SAFETY: NSView 对子类没有额外要求，这个类也没有实现 Drop。
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoniCatFace"]
    pub struct Face;

    impl Face {
        /// 拖这里是滑卡片，不是挪窗口；挪窗口用标题栏。
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, _: &NSEvent) {
            with_app(|app| app.swiped(Hand::Press(true)));
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            with_app(|app| app.swiped(Hand::Pull(event.deltaX(), event.deltaY())));
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, _: &NSEvent) {
            with_app(|app| app.swiped(Hand::Release));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll(&self, event: &NSEvent) {
            let phase = event.phase();
            // 卡片跟着手指走，不管系统设的是哪种滚动方向。
            let sign = if event.isDirectionInvertedFromDevice() {
                1.0
            } else {
                -1.0
            };
            with_app(|app| {
                if phase.contains(NSEventPhase::Began) {
                    app.swiped(Hand::Press(false));
                }
                // 没有阶段的是普通滚轮和松手后的惯性，不算。
                if phase.intersects(NSEventPhase::Began | NSEventPhase::Changed) {
                    app.swiped(Hand::Pull(
                        event.scrollingDeltaX() * sign,
                        event.scrollingDeltaY() * sign,
                    ));
                }
                if phase.contains(NSEventPhase::Ended) {
                    app.swiped(Hand::Release);
                } else if phase.contains(NSEventPhase::Cancelled) {
                    app.swiped(Hand::Cancel);
                }
            });
        }
    }
);

define_class!(
    // SAFETY: NSButton 对子类没有额外要求，这个类也没有实现 Drop。
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoniCatTap"]
    pub struct Tap;

    /// 卡片上的按钮：点一下照常，按住横着拖就是滑卡片。
    impl Tap {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, _: &NSEvent) {
            self.highlight(self.isEnabled());
            // 圈着的字留着，播放要念它。
            with_app(|app| app.swiped(Hand::Press(false)));
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            let sliding = with_app(|app| {
                app.swiped(Hand::Pull(event.deltaX(), event.deltaY()));
                app.swipe.is_dragged()
            });
            self.highlight(self.isEnabled() && sliding != Some(true) && self.is_under(event));
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            self.highlight(false);
            let slid = with_app(|app| {
                let slid = app.swipe.is_dragged();
                app.swiped(Hand::Release);
                slid
            });
            // 先放开程序状态再执行按钮的动作。
            if slid == Some(false) && self.isEnabled() && self.is_under(event) {
                // SAFETY: 目标和动作是建立按钮时配好的。
                unsafe { self.sendAction_to(self.action(), self.target().as_deref()) };
            }
        }
    }
);

impl Tap {
    pub fn create(target: &AnyObject, action: Sel) -> Retained<Self> {
        // SAFETY: 继承来的类方法，建立的是这个子类；调用的地方保证目标有这个动作。
        unsafe {
            msg_send![
                Self::class(),
                buttonWithTitle: ns_string!(""),
                target: target,
                action: action
            ]
        }
    }

    fn is_under(&self, event: &NSEvent) -> bool {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let size = self.bounds().size;
        (0.0..=size.width).contains(&p.x) && (0.0..=size.height).contains(&p.y)
    }
}

impl Face {
    pub fn create(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: 和 NSView 一样用 `init` 建立。
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}
