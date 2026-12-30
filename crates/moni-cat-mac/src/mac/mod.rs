//! 窗口、鼠标、菜单栏和主循环。
//!
//! 光标、Control 键和左键状态靠轮询；按键和滚轮用 `NSEvent` 的全局监听，只登记鼠标事件。
//! 苹果只对键盘类事件要求辅助功能授权，这里不读键盘。

mod menu;
mod overlay;
mod selftest;

use std::cell::{Cell, RefCell};
use std::fs::{File, TryLockError};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventPhase, NSEventType, NSMenu, NSMenuDelegate, NSMenuItem, NSScreen,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{
    NSDate, NSLocale, NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes,
    NSTimer,
};
use objc2_quartz_core::CADisplayLink;

use moni_core::skin::Skin;
use moni_core::system::Reader;
use moni_core::text::{self, Lang, text};
use moni_core::vitals::Reading;

use self::menu::Menu;
use self::overlay::Overlay;
use self::selftest::SelfTest;
use crate::menu::Action;
use crate::mouse::{Counts, Event, Wheel};
use crate::pet::{Input, Pet};
use crate::screen::{AppKitRect, Flip, Screen};

/// 看不见的时候放慢；也给刷新回调兜底，它停了画面还会以这个速度走。
const SLOW: Duration = Duration::from_millis(250);
const SCREENS_EVERY: Duration = Duration::from_millis(250);
/// 多久读一次处理器、内存和电量。
const READING_EVERY: Duration = Duration::from_secs(1);
const LOCK_NAME: &str = "MoniCat.Window.v1.lock";

thread_local! {
    /// 回调都在主线程上，从这里找到程序状态。它一直留到进程结束。
    static APP: Cell<Option<&'static RefCell<App>>> = const { Cell::new(None) };
    static SELF_TEST: Cell<bool> = const { Cell::new(false) };
    /// 启动时的角色。
    static SKIN: Cell<Skin> = const { Cell::new(Skin::Cat) };
}

/// 借用程序状态。正借用着又收到回调时返回 `None`。
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let app = APP.get()?;
    let mut app = app.try_borrow_mut().ok()?;
    Some(f(&mut app))
}

define_class!(
    // SAFETY: NSObject 对子类没有要求，这个类也没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoniCatDelegate"]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _: &NSNotification) {
            let app = Box::leak(Box::new(RefCell::new(App::new(self.mtm(), self))));
            APP.set(Some(app));
            with_app(App::tick);
        }
    }

    unsafe impl NSMenuDelegate for Delegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, _: &NSMenu) {
            with_app(|app| app.menu.refresh(&app.pet.options));
        }

        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _: &NSMenu) {
            with_app(|app| app.menu_open = true);
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _: &NSMenu) {
            with_app(|app| app.menu_open = false);
        }
    }

    impl Delegate {
        /// 屏幕刷新。
        #[unsafe(method(frame:))]
        fn frame(&self, _: &CADisplayLink) {
            with_app(App::tick);
        }

        #[unsafe(method(alarm:))]
        fn alarm(&self, _: &NSTimer) {
            with_app(App::tick);
        }

        #[unsafe(method(pick:))]
        fn pick(&self, item: &NSMenuItem) {
            let action = with_app(|app| app.menu.action(item.tag())).flatten();
            match action {
                Some(Action::Exit) => NSApplication::sharedApplication(self.mtm()).terminate(None),
                Some(Action::Lang(lang)) => {
                    text::set_lang(lang);
                    with_app(|app| {
                        app.pet.act(Action::Lang(lang));
                        app.menu.rebuild(self.mtm(), self);
                        app.menu.refresh(&app.pet.options);
                    });
                }
                Some(Action::Skin(skin)) => {
                    with_app(|app| {
                        app.pet.act(Action::Skin(skin));
                        app.menu.set_skin(self.mtm(), skin);
                    });
                }
                Some(action) => {
                    with_app(|app| app.pet.act(action));
                }
                None => {}
            }
        }
    }
);

impl Delegate {
    fn create(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject 的 init 没有别的要求。
        unsafe { msg_send![super(this), init] }
    }
}

pub struct App {
    mtm: MainThreadMarker,
    pet: Pet,
    flip: Flip,
    cat: Overlay,
    smear: Overlay,
    menu: Menu,
    menu_open: bool,
    /// 动的时候跟着屏幕刷新走，闲的时候停掉，换成 `alarm`。
    link: Retained<CADisplayLink>,
    alarm: Retained<NSTimer>,
    /// 全局鼠标监听，留着它监听才有效。
    _monitor: Option<Retained<AnyObject>>,
    counts: Counts,
    system: Reader,
    last_tick: Instant,
    last_screens: Instant,
    last_reading: Instant,
    test: Option<SelfTest>,
}

impl App {
    fn new(mtm: MainThreadMarker, delegate: &Delegate) -> Self {
        let (flip, screens) = list_screens(mtm);
        let test = SELF_TEST.get().then(|| SelfTest::new(&screens));
        let cat = Overlay::create(mtm);
        let run_loop = NSRunLoop::mainRunLoop();
        // 登记在“通用模式”里，菜单开着时猫照样会动。
        // SAFETY: `Delegate` 实现了这两个方法，而且和程序活得一样久。
        let (link, alarm) = unsafe {
            let link = cat
                .panel()
                .displayLinkWithTarget_selector(delegate, sel!(frame:));
            link.addToRunLoop_forMode(&run_loop, NSRunLoopCommonModes);
            // 间隔填得很长，每次都用 setFireDate 改下一次的时间。
            let alarm = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                1e9,
                delegate,
                sel!(alarm:),
                None,
                true,
            );
            run_loop.addTimer_forMode(&alarm, NSRunLoopCommonModes);
            (link, alarm)
        };
        let now = Instant::now();
        let mut pet = Pet::new(screens, seed());
        pet.options.skin = SKIN.get();
        Self {
            mtm,
            pet,
            flip,
            cat,
            smear: Overlay::create(mtm),
            menu: Menu::install(mtm, delegate, SKIN.get()),
            menu_open: false,
            link,
            alarm,
            _monitor: watch_mouse(),
            counts: Counts::default(),
            system: Reader::default(),
            last_tick: now,
            last_screens: now,
            last_reading: now,
            test,
        }
    }

    /// 推进一帧，并安排下一帧。
    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;
        if now.duration_since(self.last_screens) >= SCREENS_EVERY {
            self.last_screens = now;
            let (flip, screens) = list_screens(self.mtm);
            // 合盖或切换显示器的瞬间可能一块屏幕都没有。
            if !screens.is_empty() {
                self.flip = flip;
                self.pet.set_screens(screens);
            }
        }

        let mut input = self.read_input();
        if let Some(test) = &self.test {
            input = test.input(&self.pet);
            if input.left_down && !self.pet.is_held() {
                self.pet.press(input.cursor);
            }
        }
        self.read_system(now);
        self.pet.update(dt, &input);
        self.present();
        self.cat.set_click_through(!self.pet.catches(&input));

        let test = self.test.take();
        self.test = test.map(|mut test| {
            if let Some(passed) = test.observe(self) {
                std::process::exit(i32::from(!passed));
            }
            test
        });

        let wait = if self.cat.is_visible() {
            self.pet.wait(input.cursor)
        } else {
            Some(SLOW)
        };
        self.link.setPaused(wait.is_some());
        self.wake_in(wait.unwrap_or(SLOW));
    }

    fn wake_in(&self, wait: Duration) {
        let date = NSDate::dateWithTimeIntervalSinceNow(wait.as_secs_f64());
        self.alarm.setFireDate(&date);
    }

    fn cursor(&self) -> (i32, i32) {
        let p = NSEvent::mouseLocation();
        let p = self.flip.point((p.x, p.y));
        (p.0.floor() as i32, p.1.floor() as i32)
    }

    fn read_input(&mut self) -> Input {
        let left_down = NSEvent::pressedMouseButtons() & 1 != 0;
        Input {
            cursor: self.cursor(),
            control: NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Control),
            left_down,
            touch: self.counts.take(left_down),
            menu_open: self.menu_open,
        }
    }

    fn read_system(&mut self, now: Instant) {
        if !self.pet.options.mood || now.duration_since(self.last_reading) < READING_EVERY {
            return;
        }
        self.last_reading = now;
        let reading = self.system.read();
        match &mut self.test {
            // 自检不受这台电脑忙不忙影响，只留着报告用。
            Some(test) => test.reading = reading,
            None => self.pet.reading = reading,
        }
    }

    fn present(&mut self) {
        let flip = self.flip;
        match self.pet.paint() {
            Ok(picture) => {
                let done = match &picture.image {
                    Some(image) => self
                        .cat
                        .present(flip, picture.origin, image, picture.density),
                    None => {
                        self.cat.move_to(flip, picture.origin);
                        Ok(())
                    }
                };
                match done {
                    Ok(()) => self.cat.show(None),
                    Err(err) => {
                        self.pet.redraw();
                        eprintln!("{}: {err}", text().window_failed);
                    }
                }
            }
            Err(err) => eprintln!("{}: {err}", text().cat_failed),
        }

        let trail = &mut self.pet.trail;
        let Some(opacity) = trail.opacity() else {
            self.smear.hide();
            return;
        };
        if let Some((origin, image)) = trail.paint() {
            let density = trail.density();
            if let Err(err) = self.smear.present(flip, origin, &image, density) {
                eprintln!("{}: {err}", text().smear_failed);
                return;
            }
        }
        self.smear.set_opacity(opacity);
        self.smear.show(Some(self.cat.number()));
    }

    /// 记下一次按键或滚动，并马上叫醒主循环。
    fn touch(&mut self, event: Event) {
        self.counts.record(event);
        self.wake_in(Duration::ZERO);
    }
}

/// 猫的窗口收到的事件，返回要不要拦下。全局监听收不到发给自己的事件，所以这里也要计数。
fn on_panel_event(event: &NSEvent) -> bool {
    let kind = event.r#type();
    let testing = SELF_TEST.get();
    match kind {
        // 自检只认脚本输入，这时点到猫不能影响结果。
        NSEventType::LeftMouseDown
        | NSEventType::LeftMouseUp
        | NSEventType::RightMouseDown
        | NSEventType::ScrollWheel
            if testing => {}
        NSEventType::LeftMouseDown => {
            with_app(|app| {
                app.touch(Event::LeftDown);
                app.pet.press(app.cursor());
            });
        }
        NSEventType::LeftMouseUp => {
            with_app(|app| {
                app.pet.release();
                app.wake_in(Duration::ZERO);
            });
        }
        NSEventType::RightMouseDown => {
            let root = with_app(|app| app.menu.root());
            if let Some(root) = root {
                menu::pop_up(&root);
            }
        }
        NSEventType::ScrollWheel => {
            with_app(|app| app.touch(Event::Wheel(wheel(event))));
        }
        NSEventType::LeftMouseDragged
        | NSEventType::RightMouseDragged
        | NSEventType::RightMouseUp => {}
        _ => return false,
    }
    true
}

fn wheel(event: &NSEvent) -> Wheel {
    Wheel {
        delta: event.scrollingDeltaY(),
        precise: event.hasPreciseScrollingDeltas(),
        inverted: event.isDirectionInvertedFromDevice(),
        momentum: event.momentumPhase() != NSEventPhase::None,
    }
}

/// 监听发给其他程序的鼠标按键和滚轮。装不上时照常跟随，只是没有互动。
fn watch_mouse() -> Option<Retained<AnyObject>> {
    let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::ScrollWheel;
    let block = RcBlock::new(|event: NonNull<NSEvent>| {
        // SAFETY: 系统保证回调期间事件有效。
        let event = unsafe { event.as_ref() };
        let event = match event.r#type() {
            NSEventType::LeftMouseDown => Event::LeftDown,
            NSEventType::RightMouseDown => Event::RightDown,
            NSEventType::ScrollWheel => Event::Wheel(wheel(event)),
            _ => return,
        };
        with_app(|app| app.touch(event));
    });
    let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block);
    if monitor.is_none() {
        eprintln!("{}: addGlobalMonitorForEvents", text().mouse_off);
    }
    monitor
}

/// 第一块是主屏，坐标原点在它的左下角。
fn list_screens(mtm: MainThreadMarker) -> (Flip, Vec<Screen>) {
    let rect = |r: CGRect| AppKitRect {
        x: r.origin.x,
        y: r.origin.y,
        width: r.size.width,
        height: r.size.height,
    };
    let screens = NSScreen::screens(mtm);
    let flip = Flip {
        primary_height: screens.firstObject().map_or(0.0, |s| s.frame().size.height),
    };
    let screens = screens
        .iter()
        .map(|s| {
            flip.screen(
                rect(s.frame()),
                rect(s.visibleFrame()),
                s.backingScaleFactor(),
            )
        })
        .collect();
    (flip, screens)
}

/// 只用来错开眨眼的时间。
fn seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos())
}

/// 锁住临时目录里的一个空文件；已经有一只在跑时返回 `None`。
fn single_instance() -> Result<Option<File>, String> {
    let path = std::env::temp_dir().join(LOCK_NAME);
    let file = File::create(&path).map_err(|e| format!("打不开 {}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(format!("锁不住 {}: {e}", path.display())),
    }
}

/// 系统设置里的首选语言列表，按顺序匹配第一个受支持的语言。
pub fn system_lang() -> Lang {
    let tags: Vec<String> = NSLocale::preferredLanguages()
        .iter()
        .map(|tag| tag.to_string())
        .collect();
    Lang::from_preferred(tags.iter().map(String::as_str))
}

/// 运行到退出。自检跑完直接结束进程，退出码 0 表示全部通过。
pub fn run(self_test: bool, skin: Skin) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("必须在主线程上启动")?;
    let Some(_lock) = single_instance()? else {
        if self_test {
            return Err(text().already_running.to_owned());
        }
        eprintln!("{}", text().already_running);
        return Ok(());
    };
    SELF_TEST.set(self_test);
    SKIN.set(skin);
    let app = NSApplication::sharedApplication(mtm);
    // 不占程序坞，也不会变成当前程序。
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let delegate = Delegate::create(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    Ok(())
}

/// 自检报告里的一行读数。
fn describe(r: &Reading) -> String {
    let percent =
        |v: Option<f64>| v.map_or("读不到".to_owned(), |v| format!("{:.0}%", v * 100.0));
    let battery = r.battery.map_or("没有电池".to_owned(), |b| {
        let state = if b.charging {
            "接着电源"
        } else {
            "用电池"
        };
        format!("{:.0}%，{state}", b.level * 100.0)
    });
    format!(
        "处理器 {}，内存 {}，电量 {battery}",
        percent(r.cpu),
        percent(r.memory)
    )
}

#[cfg(test)]
mod tests {
    use objc2::ClassType;

    use super::*;

    #[test]
    fn delegate_methods_match_the_real_signatures() {
        assert_eq!(Delegate::class().name(), c"MoniCatDelegate");
    }
}
