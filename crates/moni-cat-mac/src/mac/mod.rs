//! 窗口、鼠标、菜单栏和主循环。
//!
//! 光标、Control 键和左键状态靠轮询；按键和滚轮用 `NSEvent` 的全局监听，只登记鼠标事件。
//! 苹果只对键盘类事件要求辅助功能授权，这里不读键盘；动物园只问系统一共敲了几下，见 `zoo`。

mod ai;
mod arena;
mod card;
mod face;
mod menu;
mod notice;
mod overlay;
mod room;
mod selftest;
mod voice;
mod words;
mod zoo;

use std::cell::{Cell, RefCell};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSButton, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventPhase, NSEventType, NSMenu, NSMenuDelegate,
    NSMenuItem, NSScreen, NSTextField, NSWindow, NSWindowDelegate,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{
    NSDate, NSLocale, NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes,
    NSTimer,
};
use objc2_quartz_core::CADisplayLink;

use moni_core::ai::{
    Explained, LONGEST_QUESTION, MODELS, Provider, STYLES, Settings, Talk, Turn, Who, is_model_list,
};
use moni_core::brain::{Frame, Reaction};
use moni_core::cards::{self, Card, Pace, Picked, Pile, Refused, Reminder, Speech, Study};
use moni_core::follow::monitor_at;
use moni_core::prefs::Prefs;
use moni_core::skin::Skin;
use moni_core::sound::{Auto, Cue};
use moni_core::swipe::Swipe;
use moni_core::system::Reader;
use moni_core::text::{self, Lang, text};
use moni_core::trick::Trick;
use moni_core::update::{Notice, Updates};
use moni_core::vitals::Reading;

use self::ai::{AiWindow, Job, Line};
use self::card::{CardWindow, Downloads, Online};
use self::face::Hand;
use self::menu::Menu;
use self::notice::NoticeWindow;
use self::overlay::Overlay;
use self::selftest::SelfTest;
use self::voice::{Said, Voice};
use self::words::Words;
pub use self::zoo::Options as ZooOptions;
use self::zoo::{Around, Zoo, options};
use crate::menu::Action;
use crate::mouse::{Counts, Event, Wheel};
use crate::pet::{Battle, Input, Pet};
use crate::screen::{AppKitRect, Flip, Screen};

/// 看不见的时候放慢；也给刷新回调兜底，它停了画面还会以这个速度走。
const SLOW: Duration = Duration::from_millis(250);
const SCREENS_EVERY: Duration = Duration::from_millis(250);
/// 多久读一次处理器、内存和电量。
const READING_EVERY: Duration = Duration::from_secs(1);
/// 发布里给这个平台下载的文件。
const RELEASE_FILE: &str = "moni-cat-macos-arm64.zip";
const LOCK_NAME: &str = "MoniCat.Window.v1.lock";

thread_local! {
    /// 回调都在主线程上，从这里找到程序状态。它一直留到进程结束。
    static APP: Cell<Option<&'static RefCell<App>>> = const { Cell::new(None) };
    static SELF_TEST: Cell<bool> = const { Cell::new(false) };
    /// 启动时的角色。
    static SKIN: Cell<Skin> = const { Cell::new(Skin::Cat) };
    /// 上次的设置，启动时交给 `App`。
    static PREFS: RefCell<Prefs> = RefCell::default();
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

    unsafe impl NSWindowDelegate for Delegate {
        /// 卡片上的字用自己的编辑框，右键菜单里才能多一项。
        #[unsafe(method_id(windowWillReturnFieldEditor:toObject:))]
        fn field_editor(
            &self,
            _: &NSWindow,
            client: Option<&AnyObject>,
        ) -> Option<Retained<AnyObject>> {
            // 打字的那格用系统自己的。
            client
                .and_then(|c| c.downcast_ref::<NSTextField>())
                .filter(|label| !label.isEditable())
                .map(|_| Words::editor(self.mtm()).into())
        }
    }

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _: &NSNotification) {
            let app = Box::leak(Box::new(RefCell::new(App::new(self.mtm(), self))));
            APP.set(Some(app));
            with_app(|app| app.zoo.resume(app.pet.screens()));
            with_app(App::tick);
        }

        /// 退出、注销、关机都会来：和动物园里的人说一声再走。
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _: &NSNotification) {
            with_app(|app| app.zoo.close());
        }
    }

    unsafe impl NSMenuDelegate for Delegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, _: &NSMenu) {
            with_app(|app| {
                app.pet.options.zoo = app.zoo.menu();
                // 进了或出了房间，项目不一样。
                if app.menu.in_room() != app.pet.options.zoo.is_some() {
                    app.menu
                        .rebuild(self.mtm(), self, app.pet.options.zoo.is_some());
                }
                app.menu.refresh(&app.pet.options);
            });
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
                Some(Action::Exit) => {
                    with_app(App::keep_prompt);
                    NSApplication::sharedApplication(self.mtm()).terminate(None);
                }
                Some(Action::Lang(lang)) => {
                    text::set_lang(lang);
                    with_app(|app| {
                        app.pet.act(Action::Lang(lang));
                        app.remember(Action::Lang(lang));
                        app.menu.rebuild(self.mtm(), self, app.zoo.menu().is_some());
                        app.menu.refresh(&app.pet.options);
                        app.redraw_card();
                    });
                }
                Some(Action::Skin(skin)) => {
                    with_app(|app| {
                        app.pet.act(Action::Skin(skin));
                        app.remember(Action::Skin(skin));
                        app.menu.set_skin(self.mtm(), skin);
                    });
                }
                Some(Action::Zoo(act)) => {
                    with_app(|app| {
                        app.zoo.act(act);
                        app.wake_in(Duration::ZERO);
                    });
                }
                Some(action) => {
                    with_app(|app| {
                        app.pet.act(action);
                        app.remember(action);
                        app.learn(action);
                    });
                }
                None => {}
            }
        }

        #[unsafe(method(cardSkip:))]
        fn card_skip(&self, _: Option<&AnyObject>) {
            with_app(|app| app.answer(false));
        }

        #[unsafe(method(cardKeep:))]
        fn card_keep(&self, _: Option<&AnyObject>) {
            with_app(|app| app.answer(true));
        }

        #[unsafe(method(cardLink:))]
        fn card_link(&self, link: &NSButton) {
            // 先放开程序状态再打开浏览器。
            let now = with_app(|app| {
                app.pet.brain.react(Reaction::Look);
                app.study.as_ref()?.current().cloned()
            })
            .flatten();
            if let (Some((speech, card)), Ok(index)) = (now, usize::try_from(link.tag())) {
                card::look_up(speech, &card, index);
            }
        }

        #[unsafe(method(cardStyle:))]
        fn card_style(&self, _: Option<&AnyObject>) {
            with_app(|app| {
                // 选好了就收起来，标题上看得到选了哪种。
                if let Some(ai) = &mut app.ai {
                    ai.settings.folded = true;
                }
                app.choose_style(app.card.style());
            });
        }

        #[unsafe(method(cardExplain:))]
        fn card_explain(&self, _: Option<&AnyObject>) {
            with_app(App::explain);
        }

        #[unsafe(method(cardTimes:))]
        fn card_times(&self, _: Option<&AnyObject>) {
            with_app(App::cycle_times);
        }

        #[unsafe(method(cardAuto:))]
        fn card_auto(&self, _: Option<&AnyObject>) {
            with_app(|app| {
                app.auto.toggle();
                if let Some(study) = &mut app.study {
                    study.keep_going();
                }
            });
        }

        #[unsafe(method(cardFold:))]
        fn card_fold(&self, _: Option<&AnyObject>) {
            with_app(App::fold);
        }

        #[unsafe(method(cardSettings:))]
        fn card_settings(&self, _: Option<&AnyObject>) {
            with_app(App::open_ai);
        }

        #[unsafe(method(cardPick:))]
        fn card_pick(&self, _: Option<&AnyObject>) {
            with_app(App::pick);
        }

        #[unsafe(method(cardAsk:))]
        fn card_ask(&self, _: Option<&AnyObject>) {
            with_app(App::follow_up);
        }

        #[unsafe(method(aiProvider:))]
        fn ai_provider(&self, _: Option<&AnyObject>) {
            with_app(App::choose_model);
        }

        #[unsafe(method(aiModel:))]
        fn ai_model(&self, _: Option<&AnyObject>) {
            with_app(App::choose_model);
        }

        #[unsafe(method(aiStyle:))]
        fn ai_style(&self, _: Option<&AnyObject>) {
            with_app(|app| app.choose_style(app.ai_window.style()));
        }

        #[unsafe(method(aiPage:))]
        fn ai_page(&self, _: Option<&AnyObject>) {
            let url = with_app(|app| Some(app.ai.as_ref()?.settings.provider.key_page())).flatten();
            if let Some(url) = url {
                ai::browse(url);
            }
        }

        #[unsafe(method(aiTest:))]
        fn ai_test(&self, _: Option<&AnyObject>) {
            with_app(App::test_key);
        }

        #[unsafe(method(aiForget:))]
        fn ai_forget(&self, _: Option<&AnyObject>) {
            with_app(App::forget_key);
        }

        #[unsafe(method(zooJoin:))]
        fn zoo_join(&self, _: Option<&AnyObject>) {
            with_app(|app| app.zoo.press_join());
        }

        #[unsafe(method(updateLater:))]
        fn update_later(&self, _: Option<&AnyObject>) {
            with_app(|app| app.notice.close());
        }

        #[unsafe(method(updateGet:))]
        fn update_get(&self, _: Option<&AnyObject>) {
            // 先放开程序状态再打开浏览器。
            let new = with_app(|app| {
                let new = app.notice.notice().and_then(Notice::offer);
                app.notice.close();
                new
            })
            .flatten();
            if let Some(new) = new {
                ai::browse(&new.page());
            }
        }

        #[unsafe(method(cardSpeak:))]
        fn card_speak(&self, _: Option<&AnyObject>) {
            with_app(|app| {
                if app.auto.can_stop() {
                    app.voice.hush();
                    app.auto.stop();
                } else {
                    app.speak();
                }
            });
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
    prefs: Prefs,
    flip: Flip,
    cat: Overlay,
    smear: Overlay,
    menu: Menu,
    menu_open: bool,
    card: CardWindow,
    /// 单词本；打不开时为空。
    study: Option<Study>,
    downloads: Downloads,
    /// AI 的设置和对话；打不开时为空。
    ai: Option<Ai>,
    ai_window: AiWindow,
    updates: Updates,
    notice: NoticeWindow,
    zoo: Zoo,
    line: Line,
    voice: Voice,
    auto: Auto,
    /// 刚才念的，要再念几遍时用。
    saying: Option<(Speech, Card)>,
    swipe: Swipe,
    /// 单词那块离开了原位。
    sliding: bool,
    /// 单词卡从什么时候起没开着；开着时为空。
    reminder: Reminder,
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
        let prefs = PREFS.take();
        pet.restore(&prefs);
        pet.options.skin = SKIN.get();
        // 自检要它追着光标跑。
        pet.options.follow |= test.is_some();
        let study = open_study();
        let voices = study
            .as_ref()
            .filter(|_| test.is_none())
            .map(|s| s.folder().join("voices"));
        if let Some(study) = &study {
            pet.options.deck = study.deck();
            pet.options.pace = study.pace();
            pet.options.review = study.review();
        }
        Self {
            mtm,
            pet,
            prefs,
            flip,
            cat,
            smear: Overlay::create(mtm),
            menu: Menu::install(mtm, delegate, SKIN.get()),
            menu_open: false,
            card: CardWindow::create(mtm, delegate),
            downloads: Downloads::default(),
            ai: study.as_ref().and_then(|s| Ai::open(s.folder())),
            ai_window: AiWindow::create(mtm, delegate),
            updates: Updates::new(
                RELEASE_FILE,
                card::download,
                study.as_ref().map(|s| s.folder().join("update.txt")),
            ),
            notice: NoticeWindow::create(mtm, delegate),
            zoo: Zoo::new(mtm, delegate.retain(), test.is_some()),
            line: Line::default(),
            voice: Voice::new(voices),
            auto: Auto::new(study.as_ref().map_or(1, Study::times)),
            saying: None,
            swipe: Swipe::default(),
            sliding: false,
            study,
            reminder: Reminder::default(),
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

    /// 记住菜单里选的，下次打开还是一样。单词卡的几项由 `Study` 自己存。
    fn remember(&mut self, action: Action) {
        let saved = self.prefs.change(|p| match action {
            Action::Follow(on) => p.follow = on,
            Action::Reset => p.follow = false,
            Action::Skin(skin) => p.skin = skin,
            Action::Size(v) => p.size = v,
            Action::Speed(v) => p.speed = v,
            Action::Play(on) => p.play = on,
            Action::Mood(on) => p.mood = on,
            Action::Lang(lang) => p.lang = Some(lang),
            _ => {}
        });
        if let Err(err) = saved {
            eprintln!("{}: {err}", text().book_failed);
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
        self.receive_downloads();
        self.receive_answers();
        if !self.ai_window.is_open() {
            self.keep_prompt();
        }
        self.pop_card(now, &input);
        self.look_for_update(now, &input);
        self.swipe_on(dt);
        self.auto_play(dt, now);
        self.card.float_pick(input.left_down, &self.auto);
        self.pet.follower.avoid = self.card.zone(self.flip);
        let frame = self.pet.think(dt, &input, self.zoo.is_fighting());
        let battle = self.zoo_on(dt, &input, frame);
        self.pet.pose(dt, &input, battle);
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
            let wait = self.pet.wait(input.cursor).filter(|_| !self.sliding);
            match self.zoo.pace() {
                Some(pace) => wait.and_then(|wait| Some(wait.min(pace?))),
                None => wait,
            }
        } else if self.zoo.is_visible() {
            // 猫正好被别的窗口整个挡住，屏幕刷新的回调会停。
            Some(Duration::from_millis(16))
        } else {
            Some(SLOW)
        };
        self.link.setPaused(wait.is_some());
        self.wake_in(wait.unwrap_or(SLOW));
    }

    /// 动物园走一帧。看不见的时候（锁屏、熄屏）整个不显示，也打不到。
    fn zoo_on(&mut self, dt: f64, input: &Input, frame: Frame) -> Option<Battle> {
        let hidden = !self.cat.is_visible() && !self.zoo.is_visible();
        let f = &self.pet.follower;
        let t = &input.touch;
        let around = Around {
            dt,
            cursor: input.cursor,
            touched: t.left > 0 || t.right > 0 || t.wheel != 0.0,
            away: hidden || self.pet.is_held() || input.menu_open,
            hidden,
            at: f.center,
            frame,
            left: !f.face_right,
            lift: self.pet.lift(),
            skin: self.pet.options.skin,
        };
        self.zoo.tick(&around, self.pet.screens(), self.flip)
    }

    /// 每帧叫一次：查有没有新版本，有就说一声。自检不连网。
    fn look_for_update(&mut self, now: Instant, input: &Input) {
        if self.test.is_some() {
            return;
        }
        let busy = input.menu_open
            || input.left_down
            || !self.cat.is_visible()
            || self.card.is_open()
            || self.ai_window.is_open()
            || self.zoo.is_fighting();
        if let Some(notice) = self.updates.update(now, busy) {
            self.tell(notice);
        }
    }

    /// 在角色旁边说有没有新版本。
    fn tell(&mut self, notice: Notice) {
        let f = &self.pet.follower;
        let monitors: Vec<_> = self.pet.screens().iter().map(|s| s.monitor).collect();
        if let Some(monitor) = monitor_at(&monitors, f.center) {
            self.notice
                .show(notice, self.flip, f.center, f.size_dip, monitor.work);
        }
    }

    /// 菜单里和单词卡有关的几项。
    fn learn(&mut self, action: Action) {
        if action == Action::Voices {
            ai::browse(VOICE_SETTINGS);
            return;
        }
        if action == Action::Update {
            let notice = self.updates.ask();
            self.tell(notice);
            return;
        }
        if action == Action::AiSettings {
            self.open_ai();
            return;
        }
        if !matches!(
            action,
            Action::Draw | Action::Book | Action::Deck(_) | Action::Pace(_) | Action::Review(_)
        ) {
            return;
        }
        // 上次没打开的话再试一次，也许已经修好了。
        if self.study.is_none() {
            self.study = open_study();
            self.ai = self.study.as_ref().and_then(|s| Ai::open(s.folder()));
        }
        let Some(study) = &mut self.study else {
            return;
        };
        let t = text();
        match action {
            Action::Draw => study.start(Pile::Deck),
            Action::Book => study.start(Pile::Book),
            Action::Deck(deck) => {
                if let Err(err) = study.set_deck(deck) {
                    eprintln!("{}: {err}", t.book_failed);
                }
                study.start(Pile::Deck);
            }
            Action::Pace(pace) => {
                if let Err(err) = study.set_pace(pace) {
                    eprintln!("{}: {err}", t.book_failed);
                }
                if pace == Pace::Off {
                    if study.pile() == Pile::Deck {
                        self.card.close();
                    }
                    return;
                }
                // 马上来一张，之后再照这个节奏。
                study.start(Pile::Deck);
            }
            Action::Review(pace) => {
                if let Err(err) = study.set_review(pace) {
                    eprintln!("{}: {err}", t.book_failed);
                }
                if pace == Pace::Off {
                    // 自己在翻单词本的话不关。
                    if study.pile() == Pile::Book && !study.goes_on() {
                        self.card.close();
                    }
                    return;
                }
                // 马上复习一张，之后再照这个节奏。
                study.remind();
            }
            _ => return,
        }
        // 用到哪个词库才去下载哪个。
        let deck = study.deck();
        if study.pile() == Pile::Deck && study.is_stale(deck) && self.test.is_none() {
            self.downloads.start(Online::Deck(deck));
        }
        if let Some(ai) = &mut self.ai {
            ai.leave();
            self.card.show_ai(&ai.settings);
        }
        self.voice.hush();
        self.auto.restart();
        self.card.show(study, "");
        let f = &self.pet.follower;
        let monitors: Vec<_> = self.pet.screens().iter().map(|s| s.monitor).collect();
        if let Some(monitor) = monitor_at(&monitors, f.center) {
            let opening = !self.card.is_open();
            self.card
                .open(self.flip, f.center, f.size_dip, monitor.work);
            if opening {
                self.pet.brain.react(Reaction::Greet);
            }
            // 还没滑过的用户，晃一下告诉他。
            let teach = |s: &Study| s.current().is_some() && !s.has_swiped();
            if opening && self.study.as_ref().is_some_and(teach) {
                self.swipe.nudge();
            }
        }
    }

    /// 卡片上的保存和不要。
    fn answer(&mut self, keep: bool) {
        let Some(study) = &mut self.study else {
            return;
        };
        let saving = keep && study.pile() == Pile::Deck;
        match study.answer(keep) {
            Ok(()) => {
                self.voice.hush();
                self.auto.restart();
                if saving {
                    self.pet.brain.react(Reaction::Keep);
                } else if !keep {
                    self.pet.brain.react(if study.pile() == Pile::Book {
                        Reaction::Farewell
                    } else {
                        Reaction::Drop
                    });
                }
                if let Some(ai) = &mut self.ai {
                    ai.leave();
                }
                // 跳出来的只看一张，集中学习和翻单词本时才接着下一张。
                if !study.goes_on() {
                    self.card.close();
                } else {
                    self.card.show(study, "");
                }
            }
            Err(err) => {
                eprintln!("{}: {err}", text().book_failed);
                self.card.tell(text().book_failed);
            }
        }
        self.wake_in(Duration::ZERO);
    }

    /// 把圈选的字放进单词本，卡片和对话都留在原处。
    fn pick(&mut self) {
        let t = text();
        let Some((all, from, to)) = self.card.selection() else {
            self.card.tell(t.pick_nothing);
            return;
        };
        let Some(study) = &mut self.study else {
            return;
        };
        let note = match study.pick(&all, from, to) {
            Ok(Ok(Picked::Added(word))) => {
                self.pet.brain.eat();
                self.card.deselect();
                format!("{}{word}", t.picked)
            }
            Ok(Ok(Picked::Already(word))) => {
                self.card.deselect();
                format!("{}{word}", t.picked_already)
            }
            Ok(Err(Refused::Nothing)) => t.pick_nothing.to_owned(),
            Ok(Err(Refused::TooLong)) => t.pick_long.to_owned(),
            Err(err) => {
                eprintln!("{}: {err}", t.book_failed);
                t.book_failed.to_owned()
            }
        };
        self.card.tell(&note);
    }

    /// 按了播放：圈了字就只念圈的部分，没圈就念整张卡，念选好的次数。
    fn speak(&mut self) {
        let part = self.card.selection().map(|(all, from, to)| {
            let units: Vec<u16> = all.encode_utf16().collect();
            String::from_utf16_lossy(units.get(from..to).unwrap_or_default())
        });
        if let Some(part) = part {
            let current = self.study.as_ref().and_then(Study::current);
            let Some((speech, words)) = cards::to_speak(&part, current) else {
                self.card.tell(text().pick_nothing);
                return;
            };
            let said = self.voice.speak(speech, &words);
            self.auto.play();
            self.saying = Some((speech, words));
            self.heard(said);
            return;
        }
        self.auto.play();
        self.speak_card();
    }

    /// 念整张卡一遍。
    fn speak_card(&mut self) {
        self.saying = self.study.as_ref().and_then(Study::current).cloned();
        self.speak_again();
    }

    /// 把刚才念的再念一遍。
    fn speak_again(&mut self) {
        if let Some((speech, card)) = &self.saying {
            let said = self.voice.speak(*speech, card);
            self.heard(said);
        }
    }

    fn cycle_times(&mut self) {
        let times = self.auto.cycle_times();
        if let Some(study) = &mut self.study
            && let Err(err) = study.set_times(times)
        {
            eprintln!("{}: {err}", text().book_failed);
        }
    }

    /// 手在卡片上滑：单词马上跟着走，不等下一帧。
    fn swiped(&mut self, hand: Hand) {
        match hand {
            Hand::Press(mouse) => {
                // 点一下空白处，放开圈着的字。
                if mouse {
                    self.card.deselect();
                }
                if self.study.as_ref().and_then(Study::current).is_some() {
                    self.swipe.press();
                }
            }
            Hand::Pull(dx, dy) => self.swipe.pull(dx, dy),
            Hand::Release => self.swipe.release(),
            Hand::Cancel => self.swipe.cancel(),
        }
        self.slide_card();
        self.wake_in(Duration::ZERO);
    }

    /// 推进滑动；飞出去了就当按了那边的按钮。单词本里往哪边滑都是下一张，免得手滑把存的词弄丢。
    fn swipe_on(&mut self, dt: f64) {
        if !self.card.is_open() {
            self.swipe = Swipe::default();
        }
        if let Some(right) = self.swipe.update(dt) {
            if let Some(study) = &mut self.study
                && let Err(err) = study.note_swiped()
            {
                eprintln!("{}: {err}", text().book_failed);
            }
            self.answer(right || self.is_book());
        }
        self.slide_card();
    }

    fn is_book(&self) -> bool {
        self.study.as_ref().is_some_and(|s| s.pile() == Pile::Book)
    }

    /// 照滑动的样子摆好单词那块；没在滑就放回原位。
    fn slide_card(&mut self) {
        if !self.swipe.is_moving() {
            if std::mem::take(&mut self.sliding) {
                self.card.slide(0.0, 0.0, "");
            }
            return;
        }
        let looking = !std::mem::replace(&mut self.sliding, true);
        if looking && self.swipe.is_dragged() {
            self.card.deselect();
        }
        let t = text();
        if looking && self.swipe.is_dragged() {
            self.pet.brain.react(Reaction::Look);
        }
        let lean = self.swipe.lean();
        let once = self.study.as_ref().is_some_and(|s| !s.goes_on());
        let stamp = match (self.is_book(), lean > 0.0) {
            (true, _) if once => format!("✓ {}", t.card_done),
            (true, _) => format!("→ {}", t.card_next),
            (false, true) => format!("♥ {}", t.card_keep),
            (false, false) => format!("✕ {}", t.card_skip),
        };
        self.card.slide(self.swipe.x(), lean, &stamp);
    }

    /// 是谁念的，写在卡片上。
    fn heard(&mut self, said: Option<Said>) {
        match said {
            Some(Said::Person) => self.card.tell(text().recorded),
            Some(Said::Nobody) => {
                self.card.tell(text().no_voice);
                self.auto.stop();
            }
            Some(Said::System) | None => {}
        }
    }

    /// 自动播放：念够次数就翻下一张。用户在圈字或和 AI 说话时停着等。
    fn auto_play(&mut self, dt: f64, now: Instant) {
        let said = self.voice.update(dt, now);
        self.heard(said);
        if !self.card.is_open() {
            self.auto.stop();
            self.pet.brain.accompany(None);
            return;
        }
        let book = |s: &Study| s.pile() == Pile::Book && s.current().is_some();
        if !self.study.as_ref().is_some_and(book) {
            self.auto.turn_off();
        }
        let held = self.card.is_chatting() || self.card.selection().is_some() || self.sliding;
        match self.auto.update(dt, self.voice.is_busy(), held) {
            Some(Cue::Play) => self.speak_card(),
            Some(Cue::Again) => self.speak_again(),
            Some(Cue::Next) => self.answer(true),
            None => {}
        }
        self.card.show_auto(&self.auto, held);
        // 等 AI 时看书，念的时候戴着耳机听。
        let thinking = self.ai.as_ref().is_some_and(|ai| ai.waiting.is_some());
        let listening = self.voice.is_busy() || self.auto.is_playing() && !held;
        self.pet.brain.accompany(if thinking {
            Some(Trick::Read)
        } else if listening {
            Some(Trick::Music)
        } else {
            None
        });
    }

    /// 换了界面语言，卡片上的字也跟着换。
    fn redraw_card(&mut self) {
        self.notice.refresh();
        if self.ai_window.is_open()
            && let Some(ai) = &self.ai
        {
            self.ai_window.show(&ai.settings, &ai.models, "");
        }
        if let Some(ai) = &mut self.ai {
            ai.leave();
            self.card.show_ai(&ai.settings);
        }
        if let Some(study) = &self.study
            && self.card.is_open()
        {
            self.card.show(study, "");
        }
    }

    /// 到时间就跳出一张。正在忙别的（菜单开着、按着鼠标、锁屏）就等空下来。
    fn pop_card(&mut self, now: Instant, input: &Input) {
        let Some(study) = &self.study else {
            return;
        };
        if self.card.is_open() {
            self.reminder.showing(study.pile());
            return;
        }
        let due = self.reminder.due(study);
        let review = study.review();
        // 刚关上：声音也停掉。
        if self.reminder.resting(now) {
            self.voice.hush();
        }
        // 打着的时候也不跳出来。
        let busy =
            input.menu_open || input.left_down || !self.cat.is_visible() || self.zoo.is_fighting();
        if busy {
            return;
        }
        match due {
            Some(Pile::Deck) => self.learn(Action::Draw),
            // 节奏没变，只是照它来一张。
            Some(Pile::Book) => self.learn(Action::Review(review)),
            None => {}
        }
    }

    fn receive_downloads(&mut self) {
        let done = match self.downloads.finished() {
            Some((Online::Deck(deck), cards)) => match &mut self.study {
                Some(study) => study.update_deck(deck, &cards).map(|_| ()),
                None => Ok(()),
            },
            Some((Online::Models, list)) => match &mut self.ai {
                Some(ai) if is_model_list(&list) => {
                    let saved = cards::write(&ai.models_file, &list);
                    ai.models = list;
                    saved
                }
                _ => Ok(()),
            },
            None => Ok(()),
        };
        if let Err(err) = done {
            eprintln!("{}: {err}", text().book_failed);
        }
    }

    fn open_ai(&mut self) {
        let Some(ai) = &self.ai else {
            return;
        };
        if cards::is_old(&ai.models_file) && self.test.is_none() {
            self.downloads.start(Online::Models);
        }
        self.ai_window.show(&ai.settings, &ai.models, "");
        self.ai_window.open();
    }

    /// 设置窗口里换了服务或模型。
    fn choose_model(&mut self) {
        self.keep_prompt();
        let Some(ai) = &mut self.ai else {
            return;
        };
        let (provider, model) = self.ai_window.picked();
        let provider = Provider::ALL[provider.min(1)];
        if provider != ai.settings.provider {
            ai.settings.provider = provider;
            // 免得把一家的 token 贴给另一家。
            self.ai_window.clear_key();
            self.card.show_ai(&ai.settings);
        } else if let Some(m) = provider.models(&ai.models).get(model) {
            ai.settings.models[provider as usize].clone_from(&m.id);
        }
        ai.save();
        self.ai_window.show(&ai.settings, &ai.models, "");
    }

    /// 展开或收起卡片最下面的讲解方式，下次还是这样。
    fn fold(&mut self) {
        if let Some(ai) = &mut self.ai {
            ai.settings.folded = !ai.settings.folded;
            ai.save();
            self.card.show_ai(&ai.settings);
        }
    }

    fn choose_style(&mut self, style: usize) {
        self.keep_prompt();
        let Some(ai) = &mut self.ai else {
            return;
        };
        ai.settings.style = style.min(STYLES);
        ai.save();
        self.card.show_ai(&ai.settings);
        self.ai_window.show(&ai.settings, &ai.models, "");
        self.card.tell(if ai.settings.searches() {
            text().ai_search_note
        } else {
            ""
        });
        // 自己写的还是空的，先去写。
        if ai.settings.style == STYLES && ai.settings.custom.is_empty() {
            self.ai_window.open();
        }
    }

    /// 记下用户自己写的讲法。
    fn keep_prompt(&mut self) {
        let Some(ai) = &mut self.ai else {
            return;
        };
        if ai.settings.style != STYLES {
            return;
        }
        let Some(written) = self.ai_window.take_edit() else {
            return;
        };
        if written != ai.settings.custom {
            ai.settings.custom = written;
            ai.save();
        }
    }

    /// 试一下贴上来的 token，能用就存进钥匙圈。没贴新的就试已经存着的。
    fn test_key(&mut self) {
        let Some(ai) = &mut self.ai else {
            return;
        };
        let key = self.ai_window.key();
        if key.is_empty() && !ai.settings.is_bound() {
            self.ai_window.tell(text().ai_unbound);
            return;
        }
        let Some(model) = ai.settings.model(&ai.models) else {
            return;
        };
        let provider = ai.settings.provider;
        let id = self.line.ask(Job {
            provider,
            model,
            system: "Reply with the single word OK.".to_owned(),
            turns: vec![Turn {
                who: Who::User,
                text: "OK?".to_owned(),
            }],
            new_key: (!key.is_empty()).then_some(key),
            search: false,
        });
        ai.testing = Some((id, provider));
        self.ai_window.can_test(false);
        self.ai_window.tell(text().ai_testing);
    }

    fn forget_key(&mut self) {
        self.keep_prompt();
        if let Some(ai) = &mut self.ai {
            ai::forget(ai.settings.provider);
            ai.settings.bound[ai.settings.provider as usize] = false;
            ai.save();
            self.card.show_ai(&ai.settings);
            self.ai_window.show(&ai.settings, &ai.models, "");
        }
    }

    /// 卡片上的“AI 详细说明”。解释过的直接拿出来，不再花钱。
    fn explain(&mut self) {
        self.keep_prompt();
        if !self.ai.as_ref().is_some_and(|ai| ai.settings.is_bound()) {
            self.open_ai();
            return;
        }
        let current = self.study.as_ref().and_then(Study::current);
        let (Some(ai), Some((speech, card))) = (&mut self.ai, current) else {
            return;
        };
        let Some(model) = ai.settings.model(&ai.models) else {
            return;
        };
        let system = ai.settings.system(text::lang());
        let key = Explained::key(&model, &system, *speech, card);
        ai.leave();
        ai.talk = Talk::about(*speech, card);
        if let Some(known) = ai.explained.get(&key).map(str::to_owned) {
            ai.talk.add(Who::Ai, &known);
            self.pet.brain.react(Reaction::Eureka);
        } else {
            let id = self.line.ask(Job {
                provider: ai.settings.provider,
                model: model.clone(),
                system: system.clone(),
                turns: ai.talk.outgoing(),
                new_key: None,
                search: ai.settings.searches(),
            });
            ai.waiting = Some(id);
            // 新闻每天不一样，搜来的内容也不该一直存着。
            if !ai.settings.searches() {
                ai.explaining.push((id, key));
            }
        }
        ai.system = system;
        ai.model = model;
        ai.asked = ai.settings.provider;
        ai.searching = ai.settings.searches();
        self.show_talk("");
    }

    /// 在解释下面接着问。
    fn follow_up(&mut self) {
        let Some(ai) = &mut self.ai else {
            return;
        };
        let question = self.card.question();
        if question.is_empty() || ai.waiting.is_some() {
            return;
        }
        if question.chars().count() > LONGEST_QUESTION {
            self.show_talk(text().ai_long);
            return;
        }
        ai.talk.add(Who::User, &question);
        // 整段对话用同一家、同一种讲法，中途改设置不影响它。
        ai.waiting = Some(self.line.ask(Job {
            provider: ai.asked,
            model: ai.model.clone(),
            system: ai.system.clone(),
            turns: ai.talk.outgoing(),
            new_key: None,
            search: ai.searching,
        }));
        self.card.set_question("");
        self.show_talk("");
    }

    fn show_talk(&self, note: &str) {
        if let Some(ai) = &self.ai {
            let t = text();
            let busy = ai.waiting.is_some();
            let last = if busy { t.ai_thinking } else { note };
            let (talk, links) = ai.talk.shown(t);
            self.card.chat(&talk, &links, last, busy);
        }
    }

    fn receive_answers(&mut self) {
        let Some((id, answer)) = self.line.answered() else {
            return;
        };
        // 重画设置窗口前先收下正在写的讲法。
        self.keep_prompt();
        let t = text();
        let Some(ai) = &mut self.ai else {
            return;
        };
        if let Some((_, provider)) = ai.testing.take_if(|x| x.0 == id) {
            self.ai_window.can_test(true);
            let note = match &answer {
                Ok(_) => {
                    ai.settings.bound[provider as usize] = true;
                    ai.save();
                    self.card.show_ai(&ai.settings);
                    self.ai_window.clear_key();
                    String::new()
                }
                Err(why) => why.message(t),
            };
            // 测试时换到另一家去看了，就别把结果写在那边。
            if provider == ai.settings.provider {
                self.ai_window.show(&ai.settings, &ai.models, &note);
            }
            return;
        }
        // 卡片已经换掉也把解释留着，钱都花了。
        let key = ai.explaining.iter().position(|x| x.0 == id);
        if let Some((_, key)) = key.map(|i| ai.explaining.swap_remove(i))
            && let Ok((words, _)) = &answer
            && let Err(err) = ai.explained.keep(key, words)
        {
            eprintln!("{}: {err}", t.book_failed);
        }
        if ai.waiting.take_if(|x| *x == id).is_none() {
            return;
        }
        let note = match answer {
            Ok((words, links)) => {
                ai.talk.add(Who::Ai, &words);
                ai.talk.cite(links);
                self.pet.brain.react(Reaction::Eureka);
                String::new()
            }
            Err(why) => {
                self.pet.brain.react(Reaction::Fail);
                // 问题放回输入框，改一改或直接再发。
                if let Some(question) = ai.talk.take_back() {
                    self.card.set_question(&question);
                }
                why.message(t)
            }
        };
        self.show_talk(&note);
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
        let flags = NSEvent::modifierFlags_class();
        Input {
            cursor: self.cursor(),
            control: flags.contains(NSEventModifierFlags::Control),
            option: flags.contains(NSEventModifierFlags::Option),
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
                    Ok(()) => {
                        self.cat.set_opacity(self.pet.opacity());
                        self.cat.show(None);
                    }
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
        // 应战时不能拎着自己的猫躲；按住 Control 点它照 Mac 的习惯开菜单。
        NSEventType::LeftMouseDown if with_app(|app| app.zoo.is_fighting()).unwrap_or_default() => {
            open_menu();
        }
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
        NSEventType::RightMouseDown => open_menu(),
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

fn open_menu() {
    // 菜单关上才返回，所以先放开程序状态。
    let root = with_app(|app| app.menu.root());
    if let Some(root) = root {
        menu::pop_up(&root);
    }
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

/// 系统设置里“朗读内容”那一页，在那里下载声音。
const VOICE_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.Accessibility-Settings.extension?SpokenContent";

/// AI 解释用到的设置，以及现在这张卡的对话。
struct Ai {
    settings: Settings,
    explained: Explained,
    /// 模型表，以及它下载后存在哪里。
    models: String,
    models_file: PathBuf,
    talk: Talk,
    /// 这段对话开始时用的是哪一家、哪个模型和什么规则。
    asked: Provider,
    searching: bool,
    model: String,
    system: String,
    /// 对话正在等哪个回答。
    waiting: Option<u64>,
    /// 哪几个提问是单词的第一次解释，回来要存下。
    explaining: Vec<(u64, String)>,
    testing: Option<(u64, Provider)>,
}

impl Ai {
    fn open(dir: &Path) -> Option<Self> {
        let opened = Settings::open(dir.join("ai.json"))
            .and_then(|s| Ok((s, Explained::open(dir.join("explained.json"))?)));
        let (settings, explained) = opened
            .inspect_err(|err| eprintln!("{}: {err}", text().book_failed))
            .ok()?;
        let models_file = dir.join("decks").join("models.tsv");
        let models = std::fs::read_to_string(&models_file)
            .ok()
            .filter(|list| is_model_list(list));
        Some(Self {
            asked: settings.provider,
            searching: false,
            settings,
            explained,
            models: models.unwrap_or_else(|| MODELS.to_owned()),
            models_file,
            talk: Talk::default(),
            model: String::new(),
            system: String::new(),
            waiting: None,
            explaining: Vec::new(),
            testing: None,
        })
    }

    /// 换卡片了，不再等这段对话。
    fn leave(&mut self) {
        self.talk = Talk::default();
        self.waiting = None;
    }

    fn save(&self) {
        if let Err(err) = self.settings.save() {
            eprintln!("{}: {err}", text().book_failed);
        }
    }
}

/// 用户的单词本和设置放在哪里。多开时各放各的。
fn folder() -> Option<PathBuf> {
    let name = match &options().profile {
        Some(p) => format!("MoniCat-{p}"),
        None => "MoniCat".to_owned(),
    };
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join("Library/Application Support").join(name))
}

/// 上次在菜单里选的。
pub fn saved_prefs() -> Prefs {
    folder().map_or_else(Prefs::default, |dir| Prefs::open(dir.join("settings.json")))
}

/// 打开用户的单词本。自检用临时目录，不碰真的那本。
fn open_study() -> Option<Study> {
    let dir = if SELF_TEST.get() {
        std::env::temp_dir().join(format!("MoniCat-self-test-{}", std::process::id()))
    } else {
        folder()?
    };
    match Study::open(dir, seed()) {
        Ok(study) => Some(study),
        Err(err) => {
            eprintln!("{}: {err}", text().book_failed);
            None
        }
    }
}

/// 只用来错开眨眼的时间和洗牌。
fn seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos())
}

/// 锁住临时目录里的一个空文件；已经有一只在跑时返回 `None`。
fn single_instance() -> Result<Option<File>, String> {
    let name = match &options().profile {
        Some(p) => format!("{p}.{LOCK_NAME}"),
        None => LOCK_NAME.to_owned(),
    };
    let path = std::env::temp_dir().join(name);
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
pub fn run(self_test: bool, skin: Skin, prefs: Prefs) -> Result<(), String> {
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
    PREFS.set(prefs);
    let app = NSApplication::sharedApplication(mtm);
    // 不占程序坞，也不会变成当前程序。
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    menu::install_shortcuts(mtm, &app);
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

    /// 真的去 GitHub 查一次：`cargo test -- --ignored`。
    #[test]
    #[ignore = "需要网络"]
    fn github_answers_with_a_release_for_us() {
        let mut updates = Updates::new(RELEASE_FILE, card::download, None);
        updates.ask();
        let start = Instant::now();
        let answer = loop {
            if let Some(notice) = updates.update(Instant::now(), false) {
                break notice;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "太久了");
            std::thread::sleep(Duration::from_millis(20));
        };
        println!("{answer:?}");
        assert_ne!(answer, Notice::Failed);
    }
}
