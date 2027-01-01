//! 自检：用脚本代替真实光标，在真实桌面窗口上走一遍跟随和点穿，不移动用户的鼠标。

use std::cell::Cell;
use std::collections::BTreeSet;
use std::time::Instant;

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, WindowFromPoint,
};

use crate::app::{App, Input};
use crate::mouse;
use moni_core::anime::Anime;
use moni_core::brain::Dir;
use moni_core::brain::{Act, Groom};
use moni_core::follow::{Monitor, START_GAP_DIP, STOP_GAP_DIP, monitor_at};
use moni_core::play::Paw;
use moni_core::play::{Move, Touch};
use moni_core::vitals::Reading;

/// 跑哪一组。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Suite {
    /// 跟随、点穿、作息和蹭屁股。
    Basic,
    /// 鼠标互动。
    Play,
    /// 随电脑状态变的表情。
    Mood,
    /// 单词卡，项目在 `cardtest` 里。
    Cards,
}

/// 互动项目里模拟的操作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Do {
    Left,
    Right,
    Wheel,
    Circle,
    Stroke,
    Hold,
}

#[derive(Clone, Copy, Debug)]
enum Goal {
    /// 假装电脑先处于第一种状态、再处于第二种，猫应依次做出这些动作。
    Mood(Reading, Reading, &'static [Act]),
    /// 光标停在猫旁边做某个操作，猫应依次做出这些反应。
    Beside(Do, &'static [Move]),
    /// 光标停在远处，猫跑过去的路上做某个操作；之后仍应跑到光标旁。
    OnTheWay(Do, (i32, i32), &'static [Move]),
    /// 光标停在某点，猫应跑到旁边停下。
    Reach((i32, i32)),
    /// 光标停在某点的文字上，猫应停得远一些并变淡。
    OnText((i32, i32)),
    /// 敲几下键，猫应隐去；光标一动又回来。
    Typing,
    /// 光标压在猫身上，不按 Ctrl：鼠标应落到下面的窗口。
    PassThrough,
    /// 光标压在猫身上并按住 Ctrl：猫应接住鼠标。
    Catch,
    /// 按住 Ctrl 把猫拖开再松手：猫应跟着手走，松手后留在原地。
    Drag,
    /// 按住 Ctrl 点一下：跳起来，落地后开心。
    Click,
    /// 拎着来回晃再松手：晕，然后生气。
    Shake,
    /// 光标停在旁边不动：依次犯困到睡着。
    Sleep,
    /// 把八个动漫镜头演一遍。
    Show,
    /// 舔毛或挠背，做完坐好。
    Groom(Groom),
    /// 蹭屁股：猫往前挪，留下点得穿的印子，最后印子消失。
    Scoot,
}

const DRAG_BY: (i32, i32) = (220, 120);
const DRAG_SEC: f64 = 0.8;
const SHAKE_SEC: f64 = 1.8;
/// 敲键那一项从第几秒开始动光标。
const TYPING_SEC: f64 = 1.6;

pub struct SelfTest {
    goals: Vec<(String, Goal, f64)>,
    index: usize,
    since: Instant,
    last_frame: Option<Instant>,
    frame_ms: Vec<f64>,
    /// 猫窗口有没有当过前台窗口（抢焦点）。
    stole_focus: bool,
    arrived: Option<f64>,
    /// 当前这一项开始时猫的位置。
    start: (i32, i32),
    /// 当前这一项里出现过的动作，以及全程画过的帧。
    acts: Vec<Act>,
    frames: BTreeSet<usize>,
    /// 已经让它去蹭了；印子出现过；印子挡过点击；猫离起点最远多少像素。
    asked: bool,
    /// 互动：做到第几下了；这一项里出现过的反应；爪尖离光标最近多少像素。
    done: Cell<u32>,
    moves: Vec<Move>,
    paw_miss: f64,
    stars: bool,
    /// 这台电脑真实读到的状态。
    reading_seen: Reading,
    /// 敲键之后、动光标之前，猫最淡到多少。
    faintest: f64,
    smeared: bool,
    blocked: bool,
    farthest: i32,
    lines: Vec<String>,
    failed: bool,
}

impl SelfTest {
    pub fn new(suite: Suite, monitors: &[Monitor]) -> Self {
        let mut goals = Vec::new();
        let primary = monitor_at(monitors, (0.0, 0.0));
        let at = |m: &Monitor, fx: f64, fy: f64| {
            let b = m.bounds;
            (
                b.left + (f64::from(b.right - b.left) * fx) as i32,
                b.top + (f64::from(b.bottom - b.top) * fy) as i32,
            )
        };
        if suite == Suite::Cards {
            // 猫待在原地就好，时间留够，结果由 `cardtest` 说了算。
            goals.push(("单词卡".to_owned(), Goal::PassThrough, 600.0));
        } else if suite == Suite::Play
            && let Some(m) = &primary
        {
            use Move::*;
            let mut add = |name: &str, goal, limit| goals.push((name.to_owned(), goal, limit));
            add("主屏中间", Goal::Reach(at(m, 0.4, 0.5)), 5.0);
            add(
                "左键拍",
                Goal::Beside(Do::Left, &[Pat(Paw::Left, Dir::Side)]),
                1.4,
            );
            add(
                "右键拍",
                Goal::Beside(Do::Right, &[Pat(Paw::Right, Dir::Side)]),
                1.4,
            );
            add("滚轮转圈", Goal::Beside(Do::Wheel, &[Spin]), 2.8);
            add(
                "按住再松开",
                Goal::Beside(Do::Hold, &[Stalk, Pounce, Pin]),
                2.8,
            );
            add("绕圈", Goal::Beside(Do::Circle, &[Dizzy]), 5.2);
            add("来回摸", Goal::Beside(Do::Stroke, &[Pet, Belly]), 9.0);
            let (left, right) = (at(m, 0.12, 0.5), at(m, 0.85, 0.5));
            add("跑动中左键", Goal::OnTheWay(Do::Left, right, &[Leap]), 6.0);
            add("跑动中右键", Goal::OnTheWay(Do::Right, left, &[Slide]), 6.0);
            add("跑动中滚轮", Goal::OnTheWay(Do::Wheel, right, &[Roll]), 6.0);
            add(
                "跑动中按住",
                Goal::OnTheWay(Do::Hold, left, &[Skid, Stalk]),
                8.0,
            );
            add(
                "跑动中绕圈",
                Goal::OnTheWay(Do::Circle, right, &[Trip]),
                9.0,
            );
        } else if suite == Suite::Mood
            && let Some(m) = &primary
        {
            use moni_core::vitals::{Battery, Mood, Relief};
            let mut add = |name: &str, goal, limit| goals.push((name.to_owned(), goal, limit));
            let none = Reading::default();
            let cpu = |v| Reading {
                cpu: Some(v),
                ..none
            };
            let power = |charging| Reading {
                battery: Some(Battery {
                    level: 0.1,
                    charging,
                }),
                ..none
            };
            let memory = |v| Reading {
                memory: Some(v),
                ..none
            };
            add("主屏中间", Goal::Reach(at(m, 0.4, 0.5)), 5.0);
            let hot = &[Act::Mood(Mood::Hot), Act::Relief(Relief::Cooled)];
            add("演一遍表情", Goal::Show, 24.5);
            add("处理器满载", Goal::Mood(cpu(1.0), cpu(0.1), hot), 9.0);
            add(
                "内存快满",
                Goal::Mood(memory(0.97), memory(0.5), &[Act::Mood(Mood::Full)]),
                9.0,
            );
            let weak = &[Act::Mood(Mood::Weak), Act::Relief(Relief::Charged)];
            add(
                "没电再充电",
                Goal::Mood(power(false), power(true), weak),
                8.0,
            );
        } else if let Some(m) = &primary {
            goals.push(("主屏左上".to_owned(), Goal::Reach(at(m, 0.1, 0.15)), 5.0));
            goals.push(("不按 Ctrl 点穿".to_owned(), Goal::PassThrough, 0.4));
            goals.push(("按住 Ctrl 接住".to_owned(), Goal::Catch, 0.25));
            goals.push(("按住 Ctrl 拖动".to_owned(), Goal::Drag, DRAG_SEC + 0.8));
            goals.push(("点一下".to_owned(), Goal::Click, 1.4));
            goals.push(("来回晃".to_owned(), Goal::Shake, SHAKE_SEC + 2.0));
            goals.push(("放着不动".to_owned(), Goal::Sleep, 9.6));
            goals.push((
                "主屏右侧（惊醒后）".to_owned(),
                Goal::Reach(at(m, 0.85, 0.6)),
                5.0,
            ));
            for (name, what) in [
                ("舔爪洗脸", Groom::Paw),
                ("舔腿", Groom::Leg),
                ("挠背", Groom::Scratch),
            ] {
                goals.push((name.to_owned(), Goal::Groom(what), what.secs() + 0.9));
            }
            goals.push(("蹭屁股".to_owned(), Goal::Scoot, 14.0));
            goals.push((
                "主屏最底边".to_owned(),
                Goal::Reach(at(m, 0.5, 0.9999)),
                5.0,
            ));
            goals.push(("正上方".to_owned(), Goal::Reach(at(m, 0.5, 0.06)), 5.0));
            goals.push(("正下方".to_owned(), Goal::Reach(at(m, 0.5, 0.8)), 5.0));
            goals.push(("文字上".to_owned(), Goal::OnText(at(m, 0.3, 0.5)), 5.0));
            goals.push(("离开文字".to_owned(), Goal::Reach(at(m, 0.3, 0.5)), 5.0));
            goals.push(("打字".to_owned(), Goal::Typing, TYPING_SEC + 0.8));
        }
        for (i, m) in monitors.iter().filter(|m| Some(**m) != primary).enumerate() {
            goals.push((format!("副屏 {}", i + 1), Goal::Reach(at(m, 0.5, 0.5)), 8.0));
        }
        if monitors.len() > 1
            && let Some(m) = &primary
        {
            goals.push(("回到主屏".to_owned(), Goal::Reach(at(m, 0.5, 0.5)), 8.0));
        }
        let screens: Vec<String> = monitors
            .iter()
            .map(|m| {
                let b = m.bounds;
                format!(
                    "({},{})-({},{}) {}dpi",
                    b.left, b.top, b.right, b.bottom, m.dpi
                )
            })
            .collect();
        Self {
            goals,
            index: 0,
            since: Instant::now(),
            last_frame: None,
            frame_ms: Vec::new(),
            stole_focus: false,
            arrived: None,
            start: (0, 0),
            acts: Vec::new(),
            frames: BTreeSet::new(),
            asked: false,
            done: Cell::new(0),
            moves: Vec::new(),
            paw_miss: f64::INFINITY,
            stars: false,
            reading_seen: Reading::default(),
            faintest: 1.0,
            smeared: false,
            blocked: false,
            farthest: 0,
            lines: vec![format!("屏幕: {}", screens.join("; "))],
            failed: false,
        }
    }

    pub fn input(&self, cat: (i32, i32)) -> Input {
        let still = |cursor, ctrl| Input {
            cursor,
            ctrl,
            left_down: false,
            touch: Touch::default(),
            keys: 0,
            on_text: Some(false),
        };
        match self.goals.get(self.index).map(|g| g.1) {
            Some(Goal::Reach(p)) => still(p, false),
            Some(Goal::OnText(p)) => Input {
                on_text: Some(true),
                ..still(p, false)
            },
            Some(Goal::Typing) => {
                let t = self.since.elapsed().as_secs_f64();
                let due = ((t / 0.09) as u32).min(6);
                let moved = if t < TYPING_SEC { 0 } else { 20 };
                Input {
                    keys: due - self.done.replace(due).min(due),
                    ..still((self.start.0 + 74 + moved, self.start.1), false)
                }
            }
            Some(Goal::PassThrough) | None => still(cat, false),
            Some(Goal::Catch) => still(cat, true),
            Some(Goal::Mood(..)) => {
                // 光标偶尔动一动，免得它先睡着。
                let nudge = (self.since.elapsed().as_secs_f64() / 0.9) as i32 % 2 * 8;
                still((self.start.0 + 74 + nudge, self.start.1), false)
            }
            Some(Goal::Sleep | Goal::Scoot | Goal::Show | Goal::Groom(_)) => {
                still((self.start.0, self.start.1 + 70), false)
            }
            Some(Goal::Click) => Input {
                left_down: self.since.elapsed().as_secs_f64() < 0.08,
                ..still(self.start, true)
            },
            Some(Goal::Shake) => {
                let t = self.since.elapsed().as_secs_f64();
                let dx = 160.0 * (t * std::f64::consts::TAU * 2.5).sin();
                Input {
                    left_down: t < SHAKE_SEC,
                    ..still((self.start.0 + dx as i32, self.start.1), true)
                }
            }
            Some(Goal::Beside(act, _)) => {
                let spot = (self.start.0 + 78, self.start.1 + 6);
                self.perform(act, spot, 0.5)
            }
            // 绕圈要赶在猫跑到之前绕够，早点开始。
            Some(Goal::OnTheWay(Do::Circle, spot, _)) => self.perform(Do::Circle, spot, 0.05),
            Some(Goal::OnTheWay(act, spot, _)) => self.perform(act, spot, 0.7),
            Some(Goal::Drag) => {
                let k = (self.since.elapsed().as_secs_f64() / DRAG_SEC).min(1.0);
                let along = |from: i32, by: i32| from + (f64::from(by) * k).round() as i32;
                let hand = (
                    along(self.start.0, DRAG_BY.0),
                    along(self.start.1, DRAG_BY.1),
                );
                Input {
                    left_down: k < 1.0,
                    ..still(hand, true)
                }
            }
        }
    }

    /// 从第 `from` 秒开始，在 `spot` 附近做一个操作。
    fn perform(&self, act: Do, spot: (i32, i32), from: f64) -> Input {
        let t = self.since.elapsed().as_secs_f64() - from;
        let mut touch = Touch::default();
        let mut cursor = spot;
        // 到了第几下该做的时候，只报一次。
        let nth = |every: f64, most: u32| {
            let due = if t < 0.0 {
                0
            } else {
                ((t / every) as u32 + 1).min(most)
            };
            due - self.done.replace(due).min(due)
        };
        match act {
            Do::Left => touch.left = nth(1.0, 1),
            Do::Right => touch.right = nth(1.0, 1),
            Do::Wheel => touch.wheel = f64::from(nth(0.12, 9)),
            Do::Hold => {
                touch.pressing = (0.0..0.9).contains(&t);
                touch.left = nth(1.0, 1);
            }
            Do::Circle if (0.0..2.6).contains(&t) => {
                let a = t * std::f64::consts::TAU * 3.0;
                cursor.0 += (a.sin() * 45.0) as i32;
                cursor.1 += (a.cos() * 45.0) as i32 - 45;
            }
            Do::Stroke if (0.0..7.0).contains(&t) => {
                let v = (t * 2.2).fract();
                let swing = if v < 0.5 {
                    v * 4.0 - 1.0
                } else {
                    3.0 - v * 4.0
                };
                cursor = (self.start.0 + (swing * 24.0) as i32, self.start.1 - 12);
            }
            Do::Circle | Do::Stroke => {}
        }
        Input {
            cursor,
            ctrl: false,
            left_down: false,
            touch,
            keys: 0,
            on_text: Some(false),
        }
    }

    /// 这一项要假装的电脑状态。
    pub fn reading(&self) -> Option<Reading> {
        match self.goals.get(self.index) {
            Some((_, Goal::Mood(first, then, _), limit)) => {
                let late = self.since.elapsed().as_secs_f64() > limit * 0.6;
                Some(if late { *then } else { *first })
            }
            _ => None,
        }
    }

    /// 轮到演表情时，让猫演一遍。
    pub fn wants_show(&mut self) -> bool {
        let now = matches!(self.goals.get(self.index), Some((_, Goal::Show, _)));
        now && !std::mem::replace(&mut self.asked, true)
    }

    /// 轮到舔毛、挠背时，让猫做一次。
    pub fn wants_groom(&mut self) -> Option<Groom> {
        match self.goals.get(self.index) {
            // 光标刚跳过来时猫会停下不舔，等它停稳。
            Some((_, Goal::Groom(what), _))
                if !self.asked && self.since.elapsed().as_secs_f64() > 0.3 =>
            {
                self.asked = true;
                Some(*what)
            }
            _ => None,
        }
    }

    /// 轮到蹭屁股这一项时，让猫去蹭一次。
    pub fn wants_scoot(&mut self) -> bool {
        let now = matches!(self.goals.get(self.index), Some((_, Goal::Scoot, _)));
        now && !std::mem::replace(&mut self.asked, true)
    }

    fn check(&mut self, ok: bool, text: String) {
        self.failed |= !ok;
        self.lines
            .push(format!("{} {text}", if ok { "通过" } else { "失败" }));
    }

    /// 这一项里应该依次出现这些动作。
    fn expect(&mut self, name: &str, wanted: &[Act]) {
        let mut rest = self.acts.iter();
        let ok = wanted.iter().all(|w| rest.any(|a| a == w));
        self.check(ok, format!("{name}: 动作 {:?}", self.acts));
    }

    /// 每帧调用一次，全部走完返回 true。
    pub fn observe(&mut self, app: &App) -> bool {
        let now = Instant::now();
        self.stole_focus |= unsafe { GetForegroundWindow() } == app.hwnd;
        if let Some(last) = self.last_frame.replace(now)
            && app.follower.chasing
        {
            self.frame_ms
                .push(now.duration_since(last).as_secs_f64() * 1000.0);
        }
        self.frames.insert(app.brain.frame().index());
        if self.acts.last() != Some(&app.brain.act) {
            self.acts.push(app.brain.act);
        }
        self.reading_seen = app.real_reading;
        if self.moves.last() != Some(&app.play.now) {
            self.moves.push(app.play.now);
        }
        self.stars |= app.play.stars().is_some();
        if app.play.is_hitting()
            && let Some((x, y)) = app.play.paw_tip(app.follower.size_dip)
        {
            let (f, o) = (&app.follower, app.play.offset);
            let at = (
                f.center.0 + (x + o.0) * f.scale,
                f.center.1 + (y + o.1) * f.scale,
            );
            let cursor = (f64::from(self.start.0 + 78), f64::from(self.start.1 + 6));
            self.paw_miss = self.paw_miss.min((at.0 - cursor.0).hypot(at.1 - cursor.1));
        }
        if app.trail.is_visible() {
            self.smeared = true;
            let (x, y) = app.trail.middle();
            self.blocked |= unsafe { WindowFromPoint(POINT { x, y }) } == app.trail.hwnd();
        }
        self.farthest = self
            .farthest
            .max((app.canvas_center().0 - self.start.0).abs());
        let Some((name, goal, limit)) = self.goals.get(self.index).cloned() else {
            return true;
        };
        let t = now.duration_since(self.since).as_secs_f64();
        // 离开文字后猫要过半秒才动身，太早看会以为它已经停好了。
        let settled = t > 0.8 && !app.follower.chasing;
        // 跑动中的互动可能停下来晕一阵，走完时限再看。
        self.faintest = self.faintest.min(app.manners.opacity());
        if matches!(goal, Goal::Reach(_) | Goal::OnText(_)) && settled && self.arrived.is_none() {
            self.arrived = Some(t);
        }
        // 停下后多看 0.3 秒，确认不会反复起停。
        let wiped = matches!(goal, Goal::Scoot) && self.smeared && !app.trail.is_visible();
        let done = t >= limit || wiped || self.arrived.is_some_and(|a| t >= a + 0.3);
        if !done {
            return false;
        }

        match goal {
            Goal::Reach(p) => {
                let gap = app.follower.gap_dip((f64::from(p.0), f64::from(p.1)));
                let mut r = RECT::default();
                let placed = unsafe { GetWindowRect(app.hwnd, &mut r) }.is_ok()
                    && (r.left, r.top) == app.origin;
                let gaze = app.stage.gaze;
                let (cx, cy) = app.follower.center;
                let toward = (f64::from(p.0) - cx) * gaze.0 + (f64::from(p.1) - cy) * gaze.1;
                let ok = !app.follower.chasing
                    && toward > 0.0
                    && gap > STOP_GAP_DIP - 2.0
                    && gap < START_GAP_DIP
                    && placed;
                self.check(
                    ok,
                    format!(
                        "{name}: {} 停下，离光标 {gap:.0} DIP，缩放 {:.2}，窗口位置{}，眼睛{}光标",
                        self.arrived
                            .map_or("没有".to_owned(), |a| format!("{a:.1} 秒")),
                        app.follower.scale,
                        if placed { "一致" } else { "不一致" },
                        if toward > 0.0 { "看着" } else { "没看" },
                    ),
                );
            }
            Goal::OnText(p) => {
                let gap = app.follower.gap_dip((f64::from(p.0), f64::from(p.1)));
                let opacity = app.manners.opacity();
                self.check(
                    !app.follower.chasing && gap > 110.0 && gap < 165.0 && opacity < 0.5,
                    format!(
                        "{name}: 离光标 {gap:.0} DIP，不透明度 {:.0}%",
                        opacity * 100.0
                    ),
                );
            }
            Goal::Typing => {
                let back = app.manners.opacity();
                self.check(
                    self.faintest < 0.1 && back == 1.0 && !app.manners.is_hidden(),
                    format!(
                        "{name}: 敲键后不透明度 {:.0}%，动鼠标后 {:.0}%",
                        self.faintest * 100.0,
                        back * 100.0
                    ),
                );
            }
            Goal::Drag => {
                let c = app.canvas_center();
                let moved = (c.0 - self.start.0, c.1 - self.start.1);
                let off = (moved.0 - DRAG_BY.0).abs().max((moved.1 - DRAG_BY.1).abs());
                self.check(
                    off <= 12 && !app.is_held() && !app.follower.chasing,
                    format!(
                        "{name}: 手移动 {DRAG_BY:?}，猫移动 {moved:?}，{}",
                        if app.is_held() {
                            "松手后还拖着"
                        } else {
                            "松手后留在原地"
                        }
                    ),
                );
            }
            Goal::Beside(act, wanted) | Goal::OnTheWay(act, _, wanted) => {
                let mut rest = self.moves.iter();
                let mut ok = wanted.iter().all(|w| rest.any(|m| m == w));
                let mut notes = String::new();
                if matches!(act, Do::Left | Do::Right) && matches!(goal, Goal::Beside(..)) {
                    ok &= self.paw_miss < 4.0;
                    notes += &format!("，爪尖离光标 {:.1} 像素", self.paw_miss);
                }
                if act == Do::Circle {
                    ok &= self.stars;
                    notes += if self.stars {
                        "，有星星"
                    } else {
                        "，没有星星"
                    };
                }
                if let Goal::OnTheWay(_, spot, _) = goal {
                    let gap = app.follower.gap_dip((f64::from(spot.0), f64::from(spot.1)));
                    ok &= !app.follower.chasing && gap < START_GAP_DIP;
                    notes += &format!("，最后离光标 {gap:.0} DIP");
                }
                self.check(ok, format!("{name}: {:?}{notes}", self.moves));
            }
            Goal::Scoot => {
                self.expect(
                    &name,
                    &[
                        Act::Squat,
                        Act::Scoot,
                        Act::LookBack,
                        Act::Innocent,
                        Act::Run,
                    ],
                );
                self.check(
                    wiped && !self.blocked && self.farthest > 90,
                    format!(
                        "{name}: 往前挪了 {} 像素，印子{}，{}点击",
                        self.farthest,
                        if wiped {
                            "出现后自己消失"
                        } else {
                            "没有按时消失"
                        },
                        if self.blocked { "挡了" } else { "不挡" },
                    ),
                );
            }
            Goal::Show => self.expect(&name, &Anime::ALL.map(Act::Anime)),
            Goal::Mood(_, _, wanted) => self.expect(&name, wanted),
            Goal::Groom(_) => self.expect(&name, &[Act::Groom, Act::Sit]),
            Goal::Click => self.expect(&name, &[Act::Jump, Act::Happy]),
            Goal::Shake => self.expect(&name, &[Act::Held, Act::Dizzy, Act::Grumpy]),
            Goal::Sleep => self.expect(
                &name,
                &[Act::Sleepy, Act::Yawn, Act::Loaf, Act::Drowsy, Act::Sleep],
            ),
            Goal::PassThrough | Goal::Catch => {
                let c = app.canvas_center();
                let under = unsafe { WindowFromPoint(POINT { x: c.0, y: c.1 }) };
                let want_cat = matches!(goal, Goal::Catch);
                self.check(
                    (under == app.hwnd) == want_cat && app.pass_through != want_cat,
                    format!(
                        "{name}: 该处的窗口{}猫",
                        if under == app.hwnd { "是" } else { "不是" }
                    ),
                );
            }
        }
        if name.contains("惊醒") {
            self.expect(&name, &[Act::Anime(Anime::Puff), Act::Run]);
        }
        self.index += 1;
        self.acts.clear();
        self.moves.clear();
        self.asked = false;
        self.done.set(0);
        self.paw_miss = f64::INFINITY;
        self.stars = false;
        self.faintest = 1.0;
        self.since = now;
        self.start = app.canvas_center();
        self.farthest = 0;
        self.arrived = None;
        false
    }

    pub fn report(mut self) -> bool {
        let text = if self.stole_focus {
            "抢过焦点"
        } else {
            "全程没有抢焦点"
        };
        self.check(!self.stole_focus, text.to_owned());
        // 发一个不移动的鼠标事件，确认收得到原始输入；光标不会动。
        let before = mouse::events();
        send_still_mouse_event();
        std::thread::sleep(std::time::Duration::from_millis(150));
        let heard = mouse::events() > before;
        self.check(
            heard,
            format!("系统鼠标输入: {}", if heard { "收得到" } else { "收不到" }),
        );
        let r = self.reading_seen;
        let percent =
            |v: Option<f64>| v.map_or("读不到".to_owned(), |v| format!("{:.0}%", v * 100.0));
        let battery = r.battery.map_or("没有电池".to_owned(), |b| {
            format!("电量 {:.0}%", b.level * 100.0)
        });
        self.lines.push(format!(
            "这台电脑: 处理器 {}，内存 {}，{battery}",
            percent(r.cpu),
            percent(r.memory)
        ));
        self.lines
            .push(format!("画过 {} / 130 种画面", self.frames.len()));
        let mut f = std::mem::take(&mut self.frame_ms);
        f.sort_by(f64::total_cmp);
        if !f.is_empty() {
            let at = |q: f64| f[((f.len() - 1) as f64 * q) as usize];
            self.lines.push(format!(
                "跑动帧间隔: 中位 {:.1} ms，95% {:.1} ms，最大 {:.1} ms（{} 帧）",
                at(0.5),
                at(0.95),
                at(1.0),
                f.len()
            ));
        }
        for line in &self.lines {
            println!("{line}");
        }
        !self.failed
    }
}

fn send_still_mouse_event() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
    };
    let event = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: MOUSEEVENTF_MOVE,
                ..Default::default()
            },
        },
    };
    unsafe { SendInput(&[event], size_of::<INPUT>() as i32) };
}
