//! 窗口、输入和主循环。
//!
//! 不装任何钩子：光标用 `GetCursorPos` 轮询，按键只读 Ctrl 和鼠标左键的当前状态。

use std::cell::RefCell;
use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LBUTTON,
    VK_MENU, VK_RBUTTON, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE, GWLP_USERDATA,
    GetClassNameW, GetCursorPos, GetDesktopWindow, GetForegroundWindow, GetShellWindow,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, IDC_ARROW, IsWindowVisible, LoadCursorW,
    MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    QS_ALLINPUT, RegisterClassW, SM_SWAPBUTTON, SW_HIDE, SW_SHOWNOACTIVATE, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_QUIT, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::cardtest::CardTest;
use crate::layered::LayeredSurface;
use crate::learn::Desk;
use crate::menu::{Act as ZooAct, ContextMenuPopup, MenuAction, MenuState, SIZES, SPEEDS};
use crate::mouse;
use crate::notice::NoticeWindow;
use crate::panel::Do;
use crate::selftest::{SelfTest, Suite};
use crate::trail::Trail;
use crate::tray::TrayIcon;
use crate::typing::Typing;
use crate::zoo::{Around, Battle, Zoo, options};
use crate::zoo_window::copied;
use crate::{WM_APP_MENU_ACTION, WM_APP_TRAY_ICON};
use moni_core::anime::Anime;
use moni_core::brain::{Act, Brain, Frame, SCOOT_DIP, Senses, View};
use moni_core::cards::Study;
use moni_core::follow::{Follower, Monitor, clamp_to_desktop, monitor_at};
use moni_core::geometry::{RectI32, scale_dip};
use moni_core::manners::{Manners, Signs};
use moni_core::play::{Move, Play, Scene, Touch};
use moni_core::prefs::Prefs;
use moni_core::skin::Skin;
use moni_core::sprite::{Canvas, Pose};
use moni_core::stage::{Shot, Stage};
use moni_core::system::Reader;
use moni_core::text::{self, text};
use moni_core::update::Updates;
use moni_core::vitals::{Reading, Relief, Vitals};

const CLASS_NAME: PCWSTR = w!("MoniCat.Window.v1");
const MUTEX_NAME: PCWSTR = w!("Local\\MoniCat.Window.v1");

const IDLE_WAIT_MS: u32 = 33;
/// 光标在猫附近时要更快发现 Ctrl，免得点下去还没切过来。
const NEAR_WAIT_MS: u32 = 10;
const ENV_POLL: Duration = Duration::from_millis(250);

/// 多久读一次处理器、内存和电量。
const READING_EVERY: Duration = Duration::from_secs(1);

const DRAG_START_DIP: i32 = 4;
const PERCH_MARGIN_DIP: i32 = 24;
const PERCH_SNAP_DIP: i32 = 56;

/// 自检时把“等多久犯困”缩短到这个比例。
const SELF_TEST_PACE: f64 = 0.12;

#[derive(Clone, Copy, Debug)]
enum Gesture {
    None,
    /// 按下但还没移动够 4 DIP。`grab` 是猫身中心减光标，按 DIP。
    Pressed {
        start: (i32, i32),
        grab: (f64, f64),
    },
    Dragging {
        grab: (f64, f64),
    },
}

pub struct App {
    pub hwnd: HWND,
    pub follower: Follower,
    pub monitors: Vec<Monitor>,
    pub follow_on: bool,
    skin: Skin,
    speed: u32,
    gesture: Gesture,
    canvas: Canvas,
    surface: LayeredSurface,
    drawn: Option<Pose>,
    pub origin: (i32, i32),
    shown: bool,
    pub pass_through: bool,
    fullscreen: bool,
    pub brain: Brain,
    pub stage: Stage,
    pub trail: Trail,
    pub play: Play,
    play_on: bool,
    mood_on: bool,
    prefs: Prefs,
    system: Reader,
    pub reading: Reading,
    /// 自检时真实读到的数值。
    pub real_reading: Reading,
    pub vitals: Vitals,
    last_reading: Instant,
    /// 不挡字。
    pub manners: Manners,
    typing: Typing,
    /// 最近一次跑动的方向（单位向量），急刹和绊倒时沿它滑。
    run_dir: (f64, f64),
    last_cursor: Option<(i32, i32)>,
    last_tick: Instant,
    last_env: Instant,
    menu: ContextMenuPopup,
    tray: Option<TrayIcon>,
    taskbar_created: u32,
    pub quit: bool,
    /// 单词卡。
    pub desk: Desk,
    /// 动物园。
    pub zoo: Zoo,
    /// 应战时自己的猫照对局的样子画。
    battle: Option<Battle>,
    pub updates: Updates,
    pub notice: NoticeWindow,
    /// 单词卡的自检。
    card_test: Option<CardTest>,
    pub self_test: Option<SelfTest>,
}

/// 一次轮询读到的输入。
pub struct Input {
    pub cursor: (i32, i32),
    pub ctrl: bool,
    pub left_down: bool,
    /// 按键和滚轮，不管点在哪里。
    pub touch: Touch,
    /// 键盘按下、抬起了几次，不知道是哪个键。
    pub keys: u32,
    /// 光标是不是在文字上，光标藏起来时为空。
    pub on_text: Option<bool>,
}

impl App {
    fn new(
        hwnd: HWND,
        instance: HINSTANCE,
        self_test: Option<Suite>,
        skin: Skin,
        prefs: Prefs,
    ) -> Result<Self, String> {
        // 菜单里没有的大小和速度不要。
        let preset = Prefs::default();
        let size = if SIZES.iter().any(|s| s.0 == prefs.size) {
            prefs.size
        } else {
            preset.size
        };
        let speed = if SPEEDS.contains(&prefs.speed) {
            prefs.speed
        } else {
            preset.speed
        };
        let monitors = list_monitors();
        let start = perch(&monitors, size);
        let tray = TrayIcon::install(hwnd, skin).ok();
        let now = Instant::now();
        let desk = Desk::new(self_test.is_some())?;
        Ok(Self {
            hwnd,
            follower: Follower::new(start, f64::from(size), f64::from(speed), &monitors),
            updates: desk.updates(),
            desk,
            zoo: Zoo::new(instance, self_test.is_some()),
            battle: None,
            notice: NoticeWindow::create()?,
            card_test: (self_test == Some(Suite::Cards)).then(CardTest::default),
            self_test: self_test.map(|suite| SelfTest::new(suite, &monitors)),
            monitors,
            // 自检要它追着光标跑。
            follow_on: prefs.follow || self_test.is_some(),
            skin,
            speed,
            gesture: Gesture::None,
            canvas: Canvas::default(),
            surface: LayeredSurface::new(),
            drawn: None,
            origin: (0, 0),
            shown: false,
            pass_through: true,
            fullscreen: false,
            brain: Brain::new(
                seed(),
                if self_test.is_some() {
                    SELF_TEST_PACE
                } else {
                    1.0
                },
            ),
            stage: Stage::new(Shot::new(Frame::Sit(View::Quarter), true)),
            trail: Trail::create(instance)?,
            play: Play::default(),
            play_on: prefs.play,
            mood_on: prefs.mood,
            prefs,
            system: Reader::default(),
            reading: Reading::default(),
            real_reading: Reading::default(),
            vitals: Vitals::new(if self_test.is_some() {
                SELF_TEST_PACE
            } else {
                1.0
            }),
            last_reading: now,
            manners: Manners::default(),
            typing: Typing::new(),
            run_dir: (0.0, 0.0),
            last_cursor: None,
            last_tick: now,
            last_env: now,
            menu: ContextMenuPopup::create(hwnd)?,
            taskbar_created: tray.as_ref().map_or(0, TrayIcon::taskbar_created_message),
            tray,
            quit: false,
        })
    }

    fn read_input(&mut self) -> Option<Input> {
        if let Some(test) = &self.self_test {
            return Some(test.input(self.canvas_center()));
        }
        Some(Input {
            cursor: cursor_pos()?,
            ctrl: key_down(VK_CONTROL),
            left_down: left_button_down(),
            touch: mouse::take(),
            keys: self.typing.keys(),
            on_text: self.typing.on_text(),
        })
    }

    /// 猫身中心的屏幕坐标。
    pub fn canvas_center(&self) -> (i32, i32) {
        (
            self.follower.center.0.round() as i32,
            self.follower.center.1.round() as i32,
        )
    }

    /// 推进一帧，返回下一次应该等多久；`None` 表示正在动，跟着屏幕刷新走。
    fn tick(&mut self) -> Option<u32> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;

        if now.duration_since(self.last_env) >= ENV_POLL {
            self.last_env = now;
            self.fullscreen =
                self.self_test.is_none() && foreground_is_fullscreen(self.hwnd, self.menu.hwnd());
        }
        if self.fullscreen {
            self.hide();
            self.battle = self.zoo_on(dt, None);
            self.study_on(dt, false, true);
            self.look_for_update(now, true);
            // 卡片还开着就照常走，滑动和念单词不会变慢。
            return Some(if self.desk.card.is_open() {
                IDLE_WAIT_MS
            } else {
                ENV_POLL.as_millis() as u32
            });
        }
        // 锁屏、UAC 桌面上读不到光标，保持原样。
        let Some(input) = self.read_input() else {
            self.battle = self.zoo_on(dt, None);
            return Some(ENV_POLL.as_millis() as u32);
        };

        let busy = self.menu.is_visible() || self.is_held();
        // 打着的时候不跳出单词卡，也不提醒更新。
        let fighting = self.zoo.is_fighting();
        self.study_on(dt, input.left_down, busy || fighting);
        self.look_for_update(now, busy || input.left_down || fighting);

        let before = self.follower.center;
        let active = self.is_held();
        if self.self_test.is_some() && input.left_down && !active {
            self.press(input.cursor);
        } else if active && !input.left_down {
            // 正常由 WM_LBUTTONUP 结束；消息丢了也不能一直拖着猫。
            self.update_gesture(input.cursor);
            self.release(false);
            let _ = unsafe { ReleaseCapture() };
        }
        self.update_gesture(input.cursor);
        self.give_way(dt, &input);
        let placed = self.follower.center;
        self.follower.can_turn = !self.brain.keeps_facing();
        let busy = self.is_held() || self.menu.is_visible();
        let was = self.brain.act;
        if self.self_test.as_mut().is_some_and(SelfTest::wants_scoot) {
            self.brain.scoot(true);
        }
        if self.self_test.as_mut().is_some_and(SelfTest::wants_show) {
            self.brain.show_all();
        }
        if let Some(what) = self.self_test.as_mut().and_then(SelfTest::wants_groom) {
            self.brain.groom(what, Act::Sit);
        }
        let played = self.play.now;
        self.play
            .update(dt, &input.touch, &self.scene(&input, busy));
        if self.play.now == Move::None {
            match played {
                Move::Pin | Move::Pet => self.brain.lick_lips(),
                Move::Belly => self.brain.blush(),
                _ => {}
            }
        }
        self.read_system(now);
        let relief = self.vitals.update(dt, &self.reading);
        self.follower.boost = self.play.boost() * self.vitals.mood().speed();
        if self.zoo.is_fighting() {
            // 应战时归对局管。
        } else if self.play.holds_cat() {
            self.coast(dt);
        } else if self.follow_on && !busy && !self.brain.blocks_chase() && !self.manners.is_hidden()
        {
            self.follower.step(dt, input.cursor, &self.monitors);
            let (dx, dy) = (
                self.follower.center.0 - placed.0,
                self.follower.center.1 - placed.1,
            );
            if dx.hypot(dy) > 0.01 {
                self.run_dir = (dx / dx.hypot(dy), dy / dx.hypot(dy));
            }
        } else if !self.follow_on && !busy {
            self.follower.face(dt, input.cursor);
        }
        self.brain.set_skin(self.skin);
        self.brain
            .update(dt, &self.senses(input.cursor, before, placed, relief));
        self.last_cursor = Some(input.cursor);
        self.scoot(was, input.cursor);
        let (mut frame, facing) = self.play.frame().unwrap_or((self.brain.frame(), None));
        let mut right = facing.unwrap_or(self.follower.face_right);
        let mut snap = self.play.is_snappy();
        self.battle = self.zoo_on(dt, Some((&input, frame)));
        if let Some(b) = self.battle {
            self.follower.place(b.at, &self.monitors);
            self.follower.face_right = b.right;
            (frame, right, snap) = (b.frame, b.right, b.snap);
        }
        self.stage.update(
            dt,
            Shot::new(frame, right),
            self.seen_from_eyes(input.cursor),
            snap,
        );
        self.present();

        let over_cat = self.canvas.hit(
            input.cursor.0 - self.origin.0,
            input.cursor.1 - self.origin.1,
        );
        // 隐去的时候看不见它，不能把点击接走。
        let mut ready = !self.manners.is_hidden() && (!self.follow_on || input.ctrl);
        if self.battle.is_some() {
            // 应战时点得穿，只有按住 Ctrl 才能点到它开菜单；加上 Alt 就是发射。
            ready = input.ctrl && !key_down(VK_MENU);
        }
        let catch = self.is_held() || (over_cat && ready);
        self.set_pass_through(!catch);
        let fading = self.trail.tick();

        if self.brain.is_lively()
            || self.stage.is_busy()
            || self.play.is_active()
            || self.manners.is_fading()
            || fading
            || self.follower.chasing
            || self.is_held()
            || self.desk.is_moving()
        {
            return None;
        }
        let pace = match self.zoo.pace() {
            Some(None) => return None,
            Some(Some(ms)) => ms,
            None => u32::MAX,
        };
        let side = self.canvas.side as i32;
        let near = RectI32::new(
            self.origin.0,
            self.origin.1,
            self.origin.0 + side,
            self.origin.1 + side,
        )
        .contains(input.cursor.0, input.cursor.1);
        Some(if near { NEAR_WAIT_MS } else { IDLE_WAIT_MS }.min(pace))
    }

    /// 不挡字：打字时隐去并停在原地，光标在文字上时离远一点并变淡。
    fn give_way(&mut self, dt: f64, input: &Input) {
        let was_hidden = self.manners.is_hidden();
        let scale = self.follower.scale;
        let t = &input.touch;
        let signs = Signs {
            keys: input.keys,
            ctrl: input.ctrl,
            on_text: input.on_text,
            cursor: (
                f64::from(input.cursor.0) / scale,
                f64::from(input.cursor.1) / scale,
            ),
            touched: t.left > 0 || t.right > 0 || t.wheel != 0.0,
            grabbed: self.is_held() || self.menu.is_visible() || !self.pass_through,
            enabled: self.follow_on,
        };
        self.manners.update(dt, &signs);
        self.follower.extra_gap = self.manners.extra_gap();
        if self.manners.is_hidden() && !was_hidden {
            self.follower.place(self.follower.center, &self.monitors);
            self.trail.hide();
        }
    }

    /// 蹭屁股和回眸前走开几步：开始时选好方向，蹭的时候带着猫往前挪并留下印子。
    fn scoot(&mut self, was: Act, cursor: (i32, i32)) {
        let act = self.brain.act;
        if act != was && matches!(act, Act::Squat | Act::Anime(Anime::Glance)) {
            self.follower.face_right = self.scoot_direction(cursor);
        }
        let dir = if self.follower.face_right { 1.0 } else { -1.0 };
        let scale = self.follower.scale;
        if act == Act::Scoot && was != Act::Scoot {
            let size = self.follower.size_px();
            let (x, y) = self.follower.center;
            self.trail
                .begin((x - dir * size * 0.24, y + size * 0.49), dir, scale);
        }
        if self.brain.push > 0.0 {
            let from = self.follower.center;
            let want = (from.0 + dir * self.brain.push * scale, from.1);
            let to = clamp_to_desktop(want, self.follower.size_dip, &self.monitors);
            self.follower.place(to, &self.monitors);
            let moved = (to.0 - from.0).abs() / scale;
            if act == Act::Scoot
                && !self.manners.is_hidden()
                && let Err(err) = self.trail.push(moved, self.hwnd)
            {
                eprintln!("{}: {err}", text().smear_failed);
            }
        }
    }

    /// 往哪边蹭：离光标远的那边；那边地方不够就换另一边。真为向右。
    fn scoot_direction(&self, cursor: (i32, i32)) -> bool {
        let (x, y) = self.follower.center;
        let away = f64::from(cursor.0) <= x;
        let dir = if away { 1.0 } else { -1.0 };
        let end = x + dir * SCOOT_DIP * self.follower.scale;
        let got = clamp_to_desktop((end, y), self.follower.size_dip, &self.monitors);
        if (got.0 - end).abs() < 1.0 {
            away
        } else {
            !away
        }
    }

    /// 动物园走一帧。没有输入是全屏或者锁屏：整个不显示，也打不到。
    fn zoo_on(&mut self, dt: f64, seen: Option<(&Input, Frame)>) -> Option<Battle> {
        let f = &self.follower;
        let cursor = match seen {
            Some((input, _)) => input.cursor,
            None => self.last_cursor.unwrap_or(self.canvas_center()),
        };
        let input = seen.map(|(input, _)| input);
        let touched = |i: &Input| i.touch.left > 0 || i.touch.right > 0 || i.touch.wheel != 0.0;
        let around = Around {
            dt,
            cursor,
            ctrl: input.is_some_and(|i| i.ctrl),
            alt: input.is_some() && self.self_test.is_none() && key_down(VK_MENU),
            keys: input.map_or(0, |i| i.keys),
            touched: input.is_some_and(touched),
            away: input.is_none() || self.is_held() || self.menu.is_visible(),
            hidden: input.is_none(),
            at: f.center,
            frame: seen.map_or(Frame::default(), |(_, frame)| frame),
            left: !f.face_right,
            lift: self.brain.lift() + self.play.lift(),
            skin: self.skin,
        };
        self.zoo.tick(&around, &self.monitors, self.hwnd)
    }

    fn scene(&self, input: &Input, busy: bool) -> Scene {
        let f = &self.follower;
        let at = (f64::from(input.cursor.0), f64::from(input.cursor.1));
        let last = self.last_cursor.unwrap_or(input.cursor);
        Scene {
            cursor: ((at.0 - f.center.0) / f.scale, (at.1 - f.center.1) / f.scale),
            gap: f.gap_dip(at),
            cursor_step: (
                f64::from(input.cursor.0 - last.0) / f.scale,
                f64::from(input.cursor.1 - last.1) / f.scale,
            ),
            chasing: f.chasing && self.follow_on,
            speed: f.speed,
            size: f.size_dip,
            face_right: f.face_right,
            idle: self.brain.can_play(),
            enabled: self.play_on && !busy && !input.ctrl && !self.zoo.is_fighting(),
        }
    }

    fn read_system(&mut self, now: Instant) {
        if let Some(test) = &self.self_test
            && let Some(reading) = test.reading()
        {
            self.reading = reading;
        } else if self.mood_on && now.duration_since(self.last_reading) >= READING_EVERY {
            self.last_reading = now;
            self.reading = self.system.read();
            if self.self_test.is_some() {
                // 自检的其他项目不受这台电脑忙不忙影响，只留着报告用。
                self.real_reading = self.reading;
                self.reading = Reading::default();
            }
        }
    }

    /// 急刹、绊倒时不再追，但会沿原来的方向滑一段。
    fn coast(&mut self, dt: f64) {
        let speed = self.play.coast();
        if speed > 0.0 {
            let far = speed * dt * self.follower.scale;
            let c = self.follower.center;
            let want = (c.0 + self.run_dir.0 * far, c.1 + self.run_dir.1 * far);
            let to = clamp_to_desktop(want, self.follower.size_dip, &self.monitors);
            self.follower.slide_to(to, &self.monitors);
        }
    }

    /// 光标相对猫眼睛的位置（DIP）。眼睛比身体中心高一点。
    fn seen_from_eyes(&self, cursor: (i32, i32)) -> (f64, f64) {
        let f = &self.follower;
        (
            (f64::from(cursor.0) - f.center.0) / f.scale,
            (f64::from(cursor.1) - f.center.1) / f.scale + f.size_dip * 0.07,
        )
    }

    /// `before` 是这一帧开始时猫的位置，`placed` 是拖动之后、追赶之前的位置。
    fn senses(
        &self,
        cursor: (i32, i32),
        before: (f64, f64),
        placed: (f64, f64),
        relief: Option<Relief>,
    ) -> Senses {
        let f = &self.follower;
        let at = (f64::from(cursor.0), f64::from(cursor.1));
        let last = self.last_cursor.unwrap_or(cursor);
        let moved = f64::from(cursor.0 - last.0).hypot(f64::from(cursor.1 - last.1));
        Senses {
            cursor: ((at.0 - f.center.0) / f.scale, (at.1 - f.center.1) / f.scale),
            gap: f.gap_dip(at),
            cursor_moved: moved / f.scale,
            follow_on: self.follow_on,
            playing: self.play.now != Move::None,
            mood: self.vitals.mood(),
            relief,
            chasing: f.chasing && !self.menu.is_visible(),
            step: (
                (f.center.0 - placed.0) / f.scale,
                (f.center.1 - placed.1) / f.scale,
            ),
            held: matches!(self.gesture, Gesture::Dragging { .. }),
            held_dx: (placed.0 - before.0) / f.scale,
        }
    }

    fn update_gesture(&mut self, cursor: (i32, i32)) {
        if let Gesture::Pressed { start, grab } = self.gesture {
            let limit = f64::from(DRAG_START_DIP) * self.follower.scale;
            let moved = f64::from(cursor.0 - start.0).hypot(f64::from(cursor.1 - start.1));
            if moved >= limit {
                self.gesture = Gesture::Dragging { grab };
            }
        }
        if let Gesture::Dragging { grab } = self.gesture {
            let at = (f64::from(cursor.0), f64::from(cursor.1));
            let scale = monitor_at(&self.monitors, at).map_or(1.0, |m| m.scale());
            let want = (at.0 + grab.0 * scale, at.1 + grab.1 * scale);
            let center = clamp_to_desktop(want, self.follower.size_dip, &self.monitors);
            self.follower.place(center, &self.monitors);
        }
    }

    pub fn is_held(&self) -> bool {
        !matches!(self.gesture, Gesture::None)
    }

    pub fn press(&mut self, cursor: (i32, i32)) {
        self.menu.hide();
        let s = self.follower.scale;
        self.gesture = Gesture::Pressed {
            start: cursor,
            grab: (
                (self.follower.center.0 - f64::from(cursor.0)) / s,
                (self.follower.center.1 - f64::from(cursor.1)) / s,
            ),
        };
    }

    pub fn release(&mut self, cancelled: bool) {
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::Pressed { .. } if !cancelled => self.brain.click(),
            Gesture::Dragging { .. } if !self.follow_on => self.snap_to_taskbar(),
            _ => {}
        }
    }

    /// 自由放置时，松手离任务栏够近就落到任务栏上。
    fn snap_to_taskbar(&mut self) {
        let Some(m) = monitor_at(&self.monitors, self.follower.center) else {
            return;
        };
        let floor = f64::from(m.work.bottom) - self.follower.size_px() * 0.5;
        if floor - self.follower.center.1 <= f64::from(scale_dip(PERCH_SNAP_DIP, m.dpi)) {
            self.follower
                .place((self.follower.center.0, floor), &self.monitors);
        }
    }

    fn present(&mut self) {
        // 应战时大家一样大，菜单里的大小只管平时。
        let pose = match &self.battle {
            Some(b) => Pose::new(self.skin, b.size_px, &self.stage, 0.0, 0.0, None),
            None => Pose::new(
                self.skin,
                self.follower.size_px().round() as u32,
                &self.stage,
                self.brain.lift() + self.play.lift(),
                self.brain.breath() + self.play.purr(),
                self.play.stars(),
            ),
        };
        let anchor = Canvas::body_center(pose.size_px);
        // 拍爪和扑的时候整只猫探过去一点，让爪子正好落在光标上。
        let (f, mut reach) = (&self.follower, self.play.offset);
        if self.battle.is_some() {
            reach = (0.0, 0.0);
        }
        let center = (
            (f.center.0 + reach.0 * f.scale).round() as i32,
            (f.center.1 + reach.1 * f.scale).round() as i32,
        );
        let origin = (center.0 - anchor.0, center.1 - anchor.1);

        let opacity = self.battle.map_or(self.manners.opacity(), |b| b.opacity);
        let opacity = (opacity * 255.0).round() as u8;
        let dimmed = std::mem::replace(&mut self.surface.opacity, opacity) != opacity;
        let result = if self.drawn != Some(pose) {
            self.canvas.draw(pose).and_then(|()| {
                self.drawn = Some(pose);
                self.surface.present(
                    self.hwnd,
                    origin,
                    (self.canvas.side, self.canvas.side),
                    &self.canvas.bgra,
                )
            })
        } else if origin != self.origin || dimmed {
            self.surface.commit_position(self.hwnd, origin)
        } else {
            Ok(())
        };
        if let Err(err) = result {
            // 下一帧整张重画。
            self.drawn = None;
            eprintln!("{}: {err}", text().window_failed);
            return;
        }
        self.origin = origin;
        if !self.shown && !options().quiet {
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
            self.shown = true;
        }
    }

    fn hide(&mut self) {
        if self.shown {
            self.menu.hide();
            self.trail.hide();
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.shown = false;
        }
    }

    fn set_pass_through(&mut self, on: bool) {
        if self.pass_through != on {
            unsafe { SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex_style(on).0 as isize) };
            self.pass_through = on;
        }
    }

    fn show_menu(&self) {
        if let Some(at) = cursor_pos() {
            self.menu.show_at(
                at,
                MenuState {
                    follow: self.follow_on,
                    skin: self.skin,
                    size: self.follower.size_dip as u32,
                    speed: self.speed,
                    play: self.play_on,
                    mood: self.mood_on,
                    zoo: self.zoo.menu(),
                    lang: text::lang(),
                    deck: self
                        .desk
                        .study
                        .as_ref()
                        .map(Study::deck)
                        .unwrap_or_default(),
                    pace: self
                        .desk
                        .study
                        .as_ref()
                        .map(Study::pace)
                        .unwrap_or_default(),
                    review: self
                        .desk
                        .study
                        .as_ref()
                        .map(Study::review)
                        .unwrap_or_default(),
                },
            );
        }
    }

    /// 记住菜单里选的，下次打开还是一样。单词卡的几项由 `Study` 自己存。
    fn remember(&mut self, action: MenuAction) {
        let saved = self.prefs.change(|p| match action {
            MenuAction::Follow(on) => p.follow = on,
            MenuAction::ResetToTaskbar => p.follow = false,
            MenuAction::Skin(skin) => p.skin = skin,
            MenuAction::Size(v) => p.size = v,
            MenuAction::Speed(v) => p.speed = v,
            MenuAction::Play(on) => p.play = on,
            MenuAction::Mood(on) => p.mood = on,
            MenuAction::Lang(lang) => p.lang = Some(lang),
            _ => {}
        });
        if let Err(err) = saved {
            eprintln!("{}: {err}", text().book_failed);
        }
    }

    fn handle_menu(&mut self, action: MenuAction) {
        self.remember(action);
        match action {
            MenuAction::Follow(on) => {
                self.follow_on = on;
                self.follower.place(self.follower.center, &self.monitors);
            }
            MenuAction::Skin(skin) => {
                self.skin = skin;
                if let Some(tray) = &mut self.tray {
                    tray.set_skin(skin);
                }
            }
            MenuAction::Size(v) if SIZES.iter().any(|s| s.0 == v) => {
                // 脚底不动，往上长。
                let feet = self.follower.center.1 + self.follower.size_px() * 0.5;
                self.follower.size_dip = f64::from(v);
                let y = feet - self.follower.size_px() * 0.5;
                self.settle((self.follower.center.0, y));
            }
            MenuAction::Speed(v) if SPEEDS.contains(&v) => {
                self.speed = v;
                self.follower.max_speed = f64::from(v);
            }
            MenuAction::Size(_) | MenuAction::Speed(_) => {}
            MenuAction::Play(on) => self.play_on = on,
            MenuAction::Mood(on) => {
                self.mood_on = on;
                if !on {
                    self.reading = Reading::default();
                    self.vitals = Vitals::new(1.0);
                }
            }
            MenuAction::Lang(lang) => {
                text::set_lang(lang);
                if let Some(tray) = &self.tray {
                    tray.update_tip();
                }
                let title = wide_z(text().app_name);
                let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(title.as_ptr())) };
                self.desk.redraw();
            }
            MenuAction::Draw
            | MenuAction::Book
            | MenuAction::Pace(_)
            | MenuAction::Review(_)
            | MenuAction::Deck(_)
            | MenuAction::AiSettings
            | MenuAction::Voices => self.learn(action),
            MenuAction::Zoo(act) => {
                let copied = (act == ZooAct::Join).then(|| copied(self.hwnd)).flatten();
                let monitor = monitor_at(&self.monitors, self.follower.center);
                self.zoo.act(act, monitor, copied);
            }
            MenuAction::Update => {
                let notice = self.updates.ask();
                self.tell(notice);
            }
            MenuAction::Scoot => self.brain.scoot(true),
            MenuAction::Show => self.brain.show_all(),
            MenuAction::Trick => self.brain.perform(),
            MenuAction::ResetToTaskbar => {
                // 跟随开着的话，放过去马上又会跑回来。
                self.follow_on = false;
                let at = perch(&self.monitors, self.follower.size_dip as u32);
                self.follower.place(at, &self.monitors);
            }
            MenuAction::Exit => self.quit = true,
        }
    }

    fn settle(&mut self, center: (f64, f64)) {
        let c = clamp_to_desktop(center, self.follower.size_dip, &self.monitors);
        self.follower.place(c, &self.monitors);
    }

    /// 屏幕增减、换分辨率、改缩放后重新取屏幕信息，猫留在可见范围内。
    fn refresh_monitors(&mut self) {
        let monitors = list_monitors();
        if !monitors.is_empty() && monitors != self.monitors {
            self.monitors = monitors;
            self.settle(self.follower.center);
        }
    }

    fn close(&mut self) {
        self.zoo.close();
        // 托盘图标要在窗口销毁前删掉，否则会残留。
        if let Some(mut tray) = self.tray.take() {
            tray.remove();
        }
        self.menu.destroy();
    }
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 只用来错开眨眼的时间和洗牌。
pub fn seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos())
}

fn ex_style(pass_through: bool) -> WINDOW_EX_STYLE {
    let base = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    if pass_through {
        base | WS_EX_TRANSPARENT
    } else {
        base
    }
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
    state < 0
}

/// 主按键是否按着；用户交换了左右键时读右键。
fn left_button_down() -> bool {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    key_down(if swapped { VK_RBUTTON } else { VK_LBUTTON })
}

fn cursor_pos() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok().map(|()| (pt.x, pt.y))
}

/// 主屏右下角、站在任务栏上的位置。
fn perch(monitors: &[Monitor], size_dip: u32) -> (f64, f64) {
    monitor_at(monitors, (0.0, 0.0)).map_or((200.0, 200.0), |m| {
        let half = f64::from(size_dip) * m.scale() * 0.5;
        (
            f64::from(m.work.right - scale_dip(PERCH_MARGIN_DIP, m.dpi)) - half,
            f64::from(m.work.bottom) - half,
        )
    })
}

fn list_monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        out: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(out.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let (mut dx, mut dy) = (96, 96);
            let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            let rect = |r: RECT| RectI32::new(r.left, r.top, r.right, r.bottom);
            out.push(Monitor {
                bounds: rect(info.rcMonitor),
                work: rect(info.rcWork),
                dpi: dx,
            });
        }
        BOOL(1)
    }
    let mut out: Vec<Monitor> = Vec::new();
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut out as isize)) };
    out
}

/// 前台是不是全屏的游戏或视频。
fn foreground_is_fullscreen(pet: HWND, menu: HWND) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid()
        || fg == pet
        || fg == menu
        || fg == unsafe { GetDesktopWindow() }
        || fg == unsafe { GetShellWindow() }
        || !unsafe { IsWindowVisible(fg) }.as_bool()
    {
        return false;
    }
    let mut class = [0u16; 64];
    let len = unsafe { GetClassNameW(fg, &mut class) }.max(0) as usize;
    if matches!(
        String::from_utf16_lossy(&class[..len]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut win = RECT::default();
    let monitor = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool()
        || unsafe { GetWindowRect(fg, &mut win) }.is_err()
    {
        return false;
    }
    let m = info.rcMonitor;
    win.left <= m.left && win.top <= m.top && win.right >= m.right && win.bottom >= m.bottom
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<App>;
    let default = || unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    // 主循环正借用着状态时，系统可能同步发来窗口消息，这些交给默认处理即可。
    let Some(cell) = (unsafe { ptr.as_ref() }) else {
        return default();
    };
    let Ok(mut app) = cell.try_borrow_mut() else {
        return if msg == WM_MOUSEACTIVATE {
            LRESULT(MA_NOACTIVATE as isize)
        } else {
            default()
        };
    };

    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        // 自检只认脚本输入，用户这时点到猫不能影响结果。
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP if app.self_test.is_some() => {}
        // 应战时不能拎着自己的猫躲。
        WM_LBUTTONDOWN if app.zoo.is_fighting() => {}
        WM_LBUTTONDOWN => {
            if let Some(at) = cursor_pos() {
                app.press(at);
                drop(app);
                unsafe { SetCapture(hwnd) };
            }
        }
        WM_LBUTTONUP => {
            app.release(false);
            drop(app);
            let _ = unsafe { ReleaseCapture() };
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => app.release(true),
        WM_RBUTTONUP => app.show_menu(),
        WM_APP_TRAY_ICON => {
            if matches!(
                (lp.0 & 0xFFFF) as u32,
                WM_RBUTTONUP | WM_CONTEXTMENU | WM_LBUTTONUP
            ) {
                app.show_menu();
            }
        }
        WM_APP_MENU_ACTION => {
            if let Some(action) = MenuAction::from_wparam(wp.0) {
                app.handle_menu(action);
            }
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => app.refresh_monitors(),
        WM_CLOSE => app.quit = true,
        WM_ENDSESSION if wp.0 != 0 => app.quit = true,
        _ if msg == app.taskbar_created && msg != 0 => {
            if let Some(tray) = app.tray.as_mut() {
                tray.reinstall_after_explorer_restart();
            }
        }
        _ => {
            drop(app);
            return default();
        }
    }
    LRESULT(0)
}

struct SingleInstance(HANDLE);

impl SingleInstance {
    fn acquire() -> Result<Option<Self>, String> {
        // 多开测试时各用各的名字。
        let other = options()
            .profile
            .as_ref()
            .map(|p| wide_z(&format!("Local\\MoniCat.Window.v1.{p}")));
        let name = other.as_ref().map_or(MUTEX_NAME, |n| PCWSTR(n.as_ptr()));
        let handle =
            unsafe { CreateMutexW(None, false, name) }.map_err(|e| format!("CreateMutexW: {e}"))?;
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let guard = Self(handle);
        Ok((!exists).then_some(guard))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 运行到退出。自检模式返回是否全部通过。
pub fn run(self_test: Option<Suite>, skin: Skin, prefs: Prefs) -> Result<bool, String> {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let Some(_instance) = SingleInstance::acquire()? else {
        eprintln!("{}", text().already_running);
        return Ok(self_test.is_none());
    };

    let module = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let instance = HINSTANCE(module.0);
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("RegisterClassW 失败".to_owned());
    }
    let title = wide_z(text().app_name);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style(true),
            CLASS_NAME,
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))?;

    let app = Box::new(RefCell::new(App::new(
        hwnd, instance, self_test, skin, prefs,
    )?));
    {
        let mut app = app.borrow_mut();
        let monitors = app.monitors.clone();
        app.zoo.resume(&monitors);
    }
    if let Err(err) = mouse::listen(hwnd, instance) {
        // 收不到按键和滚轮，其他功能照常。
        eprintln!("{}: {err}", text().mouse_off);
    }
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, &raw const *app as isize) };

    let passed = main_loop(&app);

    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
    app.borrow_mut().close();
    let _ = unsafe { DestroyWindow(hwnd) };
    Ok(passed)
}

fn main_loop(app: &RefCell<App>) -> bool {
    loop {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return true;
            }
            if msg.message == WM_KEYDOWN {
                let key = msg.wParam.0;
                let enter = key == usize::from(VK_RETURN.0);
                if (enter || key == usize::from(VK_ESCAPE.0))
                    && app.borrow_mut().zoo.takes_key(msg.hwnd, enter)
                {
                    continue;
                }
            }
            let mut pressed = Vec::new();
            if app.borrow().desk.takes_key(&msg, &mut pressed) {
                for what in pressed {
                    app.borrow_mut().press_button(what, what == Do::Test);
                }
                continue;
            }
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }

        let started = Instant::now();
        let wait = {
            let mut app = app.borrow_mut();
            if app.quit {
                return true;
            }
            let wait = app.tick();
            if let Some(mut test) = app.card_test.take() {
                if let Some(passed) = test.observe(&mut app) {
                    return passed;
                }
                app.card_test = Some(test);
            }
            if let Some(mut test) = app.self_test.take() {
                let done = test.observe(&app);
                if done {
                    return test.report();
                }
                app.self_test = Some(test);
                // 自检按刷新率采样，方便统计帧间隔。
                None
            } else {
                wait
            }
        };

        match wait {
            Some(ms) => {
                unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            }
            None => {
                // 等下一次合成；远程桌面等场合它会立刻返回，补一个短睡眠避免空转。
                let ok = unsafe { DwmFlush() }.is_ok();
                if !ok || started.elapsed() < Duration::from_millis(3) {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}
