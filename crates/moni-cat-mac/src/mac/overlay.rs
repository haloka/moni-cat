//! 透明、置顶、不抢焦点的窗口，只显示一张图。

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSStatusWindowLevel, NSView,
    NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowOcclusionState,
    NSWindowOrderingMode, NSWindowSharingType, NSWindowStyleMask,
};
use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_quartz_core::{CALayer, CATransaction};

use crate::screen::{Flip, Image};

define_class!(
    // SAFETY: NSPanel 对子类没有额外要求，这个类也没有实现 Drop。
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoniCatPanel"]
    struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }

        /// 画布四周是透明的，猫贴着屏幕边时窗口会伸到外面，不让系统推回来。
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain(&self, frame: CGRect, _screen: Option<&NSScreen>) -> CGRect {
            frame
        }

        /// 在 AppKit 分派之前拦下鼠标事件：按住 Control 的左键会被它当成右键。
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if !super::on_panel_event(event) {
                let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            }
        }
    }
);

impl Panel {
    fn create(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0));
        unsafe {
            msg_send![
                super(this),
                initWithContentRect: rect,
                styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        }
    }
}

pub struct Overlay {
    panel: Retained<Panel>,
    layer: Retained<CALayer>,
    /// 上一次要求的位置（AppKit 坐标）。
    asked: Option<(f64, f64)>,
    click_through: bool,
    shown: bool,
}

impl Overlay {
    /// 新窗口是点得穿的，第一次 `show` 之后才出现。
    pub fn create(mtm: MainThreadMarker) -> Self {
        let panel = Panel::create(mtm);
        // SAFETY: 窗口由 `Retained` 管着，关闭时不能再多释放一次。
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setIgnoresMouseEvents(true);
        // 面板默认在程序不活动时藏起来，而这个程序从不活动。
        panel.setHidesOnDeactivate(false);
        panel.setCanHide(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setLevel(NSStatusWindowLevel);
        // 所有桌面空间都有它；别的程序全屏时也跟过去，站在最上面。
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );

        // 先给图层再打开图层支持，这样图层归我们管，AppKit 不会重画它。
        let view = NSView::new(mtm);
        let layer = CALayer::new();
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        panel.setContentView(Some(&view));
        Self {
            panel,
            layer,
            asked: None,
            click_through: true,
            shown: false,
        }
    }

    pub fn panel(&self) -> &NSPanel {
        &self.panel
    }

    pub fn layer(&self) -> &CALayer {
        &self.layer
    }

    /// 放到猫下面几层，仍在一般窗口上面。层不同，系统就一直照这个次序排。
    pub fn lower(&self, levels: isize) {
        self.panel.setLevel(NSStatusWindowLevel - levels);
    }

    /// 请系统别把它投屏、截图。新版 macOS 的有些截屏方式不理会这个。
    pub fn keep_private(&self) {
        self.panel.setSharingType(NSWindowSharingType::None);
    }

    /// 摆在这里、这么大，里面的图由别处画。
    pub fn place(&mut self, flip: Flip, origin: (f64, f64), size: (f64, f64)) {
        let r = flip.to_appkit(origin, size);
        let size = CGSize::new(r.width, r.height);
        self.panel
            .setFrame_display(CGRect::new(CGPoint::new(r.x, r.y), size), false);
        self.layer
            .setFrame(CGRect::new(CGPoint::new(0.0, 0.0), size));
        self.asked = Some((r.x, r.y));
    }

    pub fn number(&self) -> isize {
        self.panel.windowNumber()
    }

    /// 在屏幕上看得见。锁屏、熄屏时为假。
    pub fn is_visible(&self) -> bool {
        self.panel
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible)
    }

    /// 换上一张图，`origin` 是左上角。
    pub fn present(
        &mut self,
        flip: Flip,
        origin: (f64, f64),
        image: &Image,
        density: f64,
    ) -> Result<(), String> {
        let contents = cg_image(image, CGImageAlphaInfo::PremultipliedFirst)?;
        let r = flip.to_appkit(origin, image.points(density));
        let size = CGSize::new(r.width, r.height);
        // 图层换内容默认会淡入淡出，关掉。
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.panel
            .setFrame_display(CGRect::new(CGPoint::new(r.x, r.y), size), false);
        self.layer
            .setFrame(CGRect::new(CGPoint::new(0.0, 0.0), size));
        // SAFETY: `contents` 接受 CGImage。
        unsafe { self.layer.setContents(Some(contents.as_ref())) };
        CATransaction::commit();
        self.asked = Some((r.x, r.y));
        Ok(())
    }

    /// 只挪位置，大小不变。已经在那里就不打扰系统；系统自己挪动过窗口时会挪回来。
    pub fn move_to(&mut self, flip: Flip, origin: (f64, f64)) {
        let now = self.panel.frame();
        let r = flip.to_appkit(origin, (now.size.width, now.size.height));
        let asked = self.asked.replace((r.x, r.y)) == Some((r.x, r.y));
        let near = (now.origin.x - r.x).abs() < 1.0 && (now.origin.y - r.y).abs() < 1.0;
        if !(asked && near) {
            self.panel.setFrameOrigin(CGPoint::new(r.x, r.y));
        }
    }

    /// 显示出来但不激活程序；`below` 是要垫在哪个窗口下面。
    pub fn show(&mut self, below: Option<isize>) {
        if !self.shown {
            self.shown = true;
            match below {
                Some(number) => self
                    .panel
                    .orderWindow_relativeTo(NSWindowOrderingMode::Below, number),
                None => self.panel.orderFrontRegardless(),
            }
        }
    }

    pub fn hide(&mut self) {
        if self.shown {
            self.shown = false;
            self.panel.orderOut(None);
        }
    }

    pub fn set_opacity(&self, opacity: f64) {
        self.panel.setAlphaValue(opacity);
    }

    pub fn set_click_through(&mut self, on: bool) {
        if self.click_through != on {
            self.click_through = on;
            self.panel.setIgnoresMouseEvents(on);
        }
    }

    pub fn is_click_through(&self) -> bool {
        self.click_through
    }
}

/// `alpha` 说明颜色有没有预乘。内存里是 B、G、R、A，按小端 32 位数看就是 ARGB。
pub fn cg_image(image: &Image, alpha: CGImageAlphaInfo) -> Result<CFRetained<CGImage>, String> {
    let (w, h) = (image.width as usize, image.height as usize);
    if image.bgra.len() != w * h * 4 {
        return Err("图的大小和像素数对不上".to_owned());
    }
    let data = CFData::from_bytes(&image.bgra);
    let provider = CGDataProvider::with_cf_data(Some(&data)).ok_or("CGDataProvider 失败")?;
    // SAFETY: 系统常量；`decode` 允许为空。
    let made = unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).ok_or("CGColorSpace 失败")?;
        CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            Some(&space),
            CGBitmapInfo(alpha.0 | CGImageByteOrderInfo::Order32Little.0),
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    };
    made.ok_or_else(|| "CGImage 失败".to_owned())
}

#[cfg(test)]
mod tests {
    use objc2::ClassType;

    use super::*;

    /// 注册类时 objc2 会拿系统里的原方法核对参数和返回类型，写错了在这里就会崩。
    #[test]
    fn panel_overrides_match_the_real_signatures() {
        assert_eq!(Panel::class().name(), c"MoniCatPanel");
    }

    #[test]
    fn the_system_accepts_our_pixels() {
        let image = Image {
            width: 6,
            height: 4,
            bgra: vec![0; 6 * 4 * 4],
        };
        let made = cg_image(&image, CGImageAlphaInfo::PremultipliedFirst).unwrap();
        assert_eq!(
            (CGImage::width(Some(&made)), CGImage::height(Some(&made))),
            (6, 4)
        );
        let short = Image {
            bgra: vec![0; 8],
            ..image
        };
        assert!(cg_image(&short, CGImageAlphaInfo::First).is_err());
    }
}
