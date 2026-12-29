//! 鼠标互动：拍爪、转圈、绕晕、摸猫、蓄力扑，以及跑动中的飞扑、滑铲、滚球、急刹和绊倒。
//!
//! 纯计算。坐着和跑着时，同一个操作反应不同；跑着的那套只换样子和快慢，仍然跑向光标。

use crate::brain::{Dir, Frame, View};

/// 素材里猫坐着的高度，爪尖坐标按它换算。
const SOURCE_HEIGHT: f64 = 300.0;

/// 光标离猫身多近才理会（DIP）。
const NEAR_DIP: f64 = 95.0;
const WHEEL_NEAR_DIP: f64 = 200.0;

const PAT_RAISE: f64 = 0.05;
const PAT_HIT: f64 = 0.20;
const PAT_END: f64 = 0.32;
const PAT_REACH: f64 = 78.0;
/// 4 秒内点这么多下就累趴。
const COMBO: usize = 12;
const COMBO_SEC: f64 = 4.0;
const TIRED_SEC: f64 = 1.9;

/// 绕几圈会晕（有持续衰减，实际要绕三圈多）。
const CIRCLES: f64 = 2.6;
/// 滚轮带着转多少度会晕，以及两次滚晕至少隔多久。
const SPIN_DIZZY_DEG: f64 = 1440.0;
const SPIN_DIZZY_GAP: f64 = 15.0;
const DEG_PER_NOTCH: f64 = 45.0;
const SPIN_MAX: f64 = 1400.0;
const DIZZY_SEC: f64 = 2.6;

/// 按住多久算“按住不放”，期间光标最多移动多少。
const HOLD_SEC: f64 = 0.45;
const HOLD_RUN_SEC: f64 = 0.30;
const HOLD_SLOP: f64 = 12.0;

const POUNCE_SEC: f64 = 0.30;
const POUNCE_REACH: f64 = 90.0;
const PIN_SEC: f64 = 0.55;
const LEAP_SEC: f64 = 0.42;
const SLIDE_SEC: f64 = 0.50;
const SKID_SEC: f64 = 0.45;
/// 绊一下、飞出去、贴地滑、晕着，各到第几秒为止。
const TRIP: [f64; 4] = [0.16, 0.38, 0.95, 3.2];

/// 这一帧收到的鼠标操作。
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    pub left: u32,
    pub right: u32,
    /// 滚了几格，往上为正。
    pub wheel: f64,
    /// 左键正按着。
    pub pressing: bool,
}

/// 这一帧的情形，长度都是 DIP。
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// 光标相对猫身中心。
    pub cursor: (f64, f64),
    /// 光标到猫身边缘。
    pub gap: f64,
    /// 光标这一帧移动了多少。
    pub cursor_step: (f64, f64),
    /// 猫正在追光标，以及跑多快（每秒）。
    pub chasing: bool,
    pub speed: f64,
    pub size: f64,
    pub face_right: bool,
    /// 坐着没别的事，可以陪玩。
    pub idle: bool,
    /// 菜单开着、被拎着、按着 Ctrl 或关掉互动时为假。
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Paw {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Move {
    None,
    /// 伸爪拍光标；第二项是往哪边拍（侧面、下、上）。
    Pat(Paw, Dir),
    /// 连点太多，累趴。
    Tired,
    Spin,
    Dizzy,
    Pet,
    Belly,
    Stalk,
    Pounce,
    /// 扑中了，两爪按住。
    Pin,
    Leap,
    Slide,
    Roll,
    Skid,
    Trip,
}

pub struct Play {
    pub now: Move,
    t: f64,
    clock: f64,

    circle: Circle,
    stroke: Stroke,
    press: f64,
    press_moved: f64,
    clicks: Vec<f64>,

    /// 爪子落在光标上需要的位移，平滑过渡。
    pub offset: (f64, f64),
    pat_right: bool,

    angle: f64,
    target: f64,
    spun: f64,
    last_wheel: f64,
    last_spin_dizzy: f64,

    /// 急刹、绊倒时还在往前滑的初速度。
    momentum: f64,
    rolled: f64,
}

impl Default for Play {
    fn default() -> Self {
        Self {
            now: Move::None,
            t: 0.0,
            clock: 0.0,
            circle: Circle::default(),
            stroke: Stroke::default(),
            press: 0.0,
            press_moved: 0.0,
            clicks: Vec::new(),
            offset: (0.0, 0.0),
            pat_right: true,
            angle: 0.0,
            target: 0.0,
            spun: 0.0,
            last_wheel: -100.0,
            last_spin_dizzy: -100.0,
            momentum: 0.0,
            rolled: 0.0,
        }
    }
}

impl Play {
    fn go(&mut self, next: Move) {
        self.now = next;
        self.t = 0.0;
    }

    pub fn update(&mut self, dt: f64, touch: &Touch, s: &Scene) {
        self.clock += dt;
        self.t += dt;
        self.circle.update(dt, s.cursor_step);
        self.stroke.update(dt, s.cursor_step, s.gap <= 0.0);
        self.spun *= (-dt / 5.0).exp();
        self.track_press(dt, touch, s);

        if !s.enabled {
            self.go(Move::None);
            self.circle = Circle::default();
        } else {
            self.count_clicks(touch);
            if touch.wheel != 0.0 {
                self.last_wheel = self.clock;
            }
            self.start(touch, s);
            self.carry_on(dt, touch, s);
        }

        let want = self.wanted_offset(s);
        let k = 1.0 - (-dt / 0.028).exp();
        self.offset.0 += (want.0 - self.offset.0) * k;
        self.offset.1 += (want.1 - self.offset.1) * k;
        if want == (0.0, 0.0) && self.offset.0.hypot(self.offset.1) < 0.3 {
            self.offset = want;
        }
    }

    fn track_press(&mut self, dt: f64, touch: &Touch, s: &Scene) {
        if touch.pressing {
            self.press += dt;
            self.press_moved += s.cursor_step.0.hypot(s.cursor_step.1);
        } else {
            self.press = 0.0;
            self.press_moved = 0.0;
        }
    }

    fn holding(&self, secs: f64) -> bool {
        self.press >= secs && self.press_moved <= HOLD_SLOP
    }

    fn count_clicks(&mut self, touch: &Touch) {
        for _ in 0..touch.left + touch.right {
            self.clicks.push(self.clock);
        }
        let since = self.clock - COMBO_SEC;
        self.clicks.retain(|&at| at >= since);
    }

    /// 看要不要开始新的反应。
    fn start(&mut self, touch: &Touch, s: &Scene) {
        let free = matches!(
            self.now,
            Move::None | Move::Pat(..) | Move::Spin | Move::Pin
        );

        if self.circle.turns.abs() >= CIRCLES {
            let sober = !matches!(self.now, Move::Dizzy | Move::Trip | Move::Tired);
            if sober && (s.chasing || s.idle) {
                self.circle = Circle::default();
                self.momentum = s.speed;
                self.go(if s.chasing { Move::Trip } else { Move::Dizzy });
                return;
            }
        }

        if s.chasing {
            if !matches!(self.now, Move::None | Move::Roll) {
                return;
            }
            if touch.wheel != 0.0 && self.now != Move::Roll {
                self.rolled = 0.0;
                self.go(Move::Roll);
            } else if touch.left > 0 {
                self.go(Move::Leap);
            } else if touch.right > 0 {
                self.go(Move::Slide);
            } else if self.holding(HOLD_RUN_SEC) {
                self.momentum = s.speed;
                self.go(Move::Skid);
            }
            return;
        }

        if !s.idle || !free {
            return;
        }
        if touch.wheel != 0.0 && s.gap <= WHEEL_NEAR_DIP && self.now != Move::Spin {
            self.angle = start_angle(s);
            self.target = self.angle;
            self.go(Move::Spin);
        }
        if s.gap > NEAR_DIP {
            return;
        }
        if touch.left + touch.right > 0 {
            if self.clicks.len() >= COMBO {
                self.clicks.clear();
                self.go(Move::Tired);
                return;
            }
            let paw = if touch.left > 0 {
                Paw::Left
            } else {
                Paw::Right
            };
            let again = matches!(self.now, Move::Pat(..));
            self.go(Move::Pat(paw, pat_direction(s.cursor)));
            self.pat_right = if s.cursor.0.abs() > 4.0 {
                s.cursor.0 > 0.0
            } else {
                s.face_right
            };
            if again {
                // 连点时省掉抬爪，直接落下去。
                self.t = PAT_RAISE * 0.6;
            }
        } else if self.holding(HOLD_SEC) {
            self.pat_right = s.cursor.0 > 0.0;
            self.go(Move::Stalk);
        } else if self.stroke.is_petting() && self.now == Move::None {
            self.go(Move::Pet);
        }
    }

    /// 正在做的动作往下走。
    fn carry_on(&mut self, dt: f64, touch: &Touch, s: &Scene) {
        let t = self.t;
        match self.now {
            Move::None => {}
            Move::Pat(..) if t >= PAT_END => self.go(Move::None),
            Move::Tired if t >= TIRED_SEC => self.go(Move::None),
            Move::Spin => self.spin(dt, touch),
            Move::Dizzy if t >= DIZZY_SEC => self.go(Move::None),
            Move::Pet if self.stroke.quiet > 0.9 => self.go(Move::None),
            Move::Pet if t >= 5.0 => self.go(Move::Belly),
            Move::Belly if self.stroke.quiet > 1.6 => self.go(Move::None),
            Move::Stalk if self.press_moved > HOLD_SLOP => self.go(Move::None),
            Move::Stalk if !touch.pressing => self.go(Move::Pounce),
            Move::Pounce if t >= POUNCE_SEC => self.go(Move::Pin),
            Move::Pin if t >= PIN_SEC => self.go(Move::None),
            // 跑着的几招：做完接着跑；已经到了就在原地收尾。
            Move::Leap if t >= LEAP_SEC => {
                self.go(if s.chasing { Move::None } else { Move::Pin });
            }
            Move::Slide if t >= SLIDE_SEC => self.go(Move::None),
            Move::Roll => {
                self.rolled += s.speed * dt;
                let rest = if s.chasing { 0.7 } else { 0.15 };
                if self.clock - self.last_wheel > rest && t > 0.3 {
                    self.go(Move::None);
                }
            }
            Move::Skid if t >= SKID_SEC => {
                self.pat_right = s.cursor.0 > 0.0;
                self.go(if touch.pressing {
                    Move::Stalk
                } else {
                    Move::None
                });
            }
            Move::Trip if t >= TRIP[3] => self.go(Move::None),
            _ => {}
        }
    }

    fn spin(&mut self, dt: f64, touch: &Touch) {
        self.target += touch.wheel * DEG_PER_NOTCH;
        if self.clock - self.last_wheel > 0.35 {
            // 停手后转回最近的正面。
            self.target = (self.target / 360.0).round() * 360.0;
        }
        let step = (self.target - self.angle) * (1.0 - (-dt / 0.09).exp());
        let step = step.clamp(-SPIN_MAX * dt, SPIN_MAX * dt);
        self.angle += step;
        self.spun += step.abs();
        if self.spun >= SPIN_DIZZY_DEG && self.clock - self.last_spin_dizzy > SPIN_DIZZY_GAP {
            self.last_spin_dizzy = self.clock;
            self.spun = 0.0;
            self.go(Move::Dizzy);
        } else if (self.target - self.angle).abs() < 4.0 && self.clock - self.last_wheel > 0.35 {
            self.go(Move::None);
        }
    }

    fn wanted_offset(&self, s: &Scene) -> (f64, f64) {
        let reach = |tip: (f64, f64), most: f64| {
            let to = (s.cursor.0 - tip.0, s.cursor.1 - tip.1);
            let k = (most / to.0.hypot(to.1).max(1e-6)).min(1.0);
            (to.0 * k, to.1 * k)
        };
        match self.now {
            Move::Pat(..) if self.t < PAT_HIT => self
                .paw_tip(s.size)
                .map_or((0.0, 0.0), |tip| reach(tip, PAT_REACH)),
            Move::Pounce | Move::Pin if self.pinned_from_stalk() => self
                .paw_tip(s.size)
                .map_or((0.0, 0.0), |tip| reach(tip, POUNCE_REACH)),
            Move::Dizzy => ((self.t * 5.0).sin() * 2.5, 0.0),
            _ => (0.0, 0.0),
        }
    }

    /// 从蓄力扑过来的才需要够到光标；跑着飞扑落地时猫已经在光标旁边。
    fn pinned_from_stalk(&self) -> bool {
        self.now == Move::Pounce || self.offset.0.hypot(self.offset.1) > 4.0
    }

    /// 出击的爪尖相对猫身中心的位置（DIP）。数值来自 build.py 的量测。
    pub fn paw_tip(&self, size: f64) -> Option<(f64, f64)> {
        let (x, y) = match self.now {
            Move::Pat(paw, dir) => match dir {
                Dir::Side => {
                    let x_y = if self.near_paw(paw) {
                        (140.0, -34.0)
                    } else {
                        (211.0, -158.0)
                    };
                    (if self.pat_right { x_y.0 } else { -x_y.0 }, x_y.1)
                }
                // 正对着人时，猫的左爪在画面右边。
                Dir::Down => (if paw == Paw::Left { 20.0 } else { -22.0 }, -3.0),
                Dir::Up => (if paw == Paw::Left { 102.0 } else { -103.0 }, -248.0),
            },
            Move::Pounce | Move::Pin => (if self.pat_right { 118.0 } else { -118.0 }, -18.0),
            _ => return None,
        };
        let k = size / SOURCE_HEIGHT;
        // 素材坐标从脚底量，换成从身体中心量。
        Some((x * k, y * k + size * 0.5))
    }

    /// 侧面时离人近的那只爪：朝右是右爪，朝左是左爪。
    fn near_paw(&self, paw: Paw) -> bool {
        (paw == Paw::Right) == self.pat_right
    }

    /// 爪子正按在光标上。
    pub fn is_hitting(&self) -> bool {
        matches!(self.now, Move::Pat(..)) && (PAT_RAISE + 0.09..PAT_HIT).contains(&self.t)
    }

    pub fn is_active(&self) -> bool {
        self.now != Move::None || self.offset != (0.0, 0.0)
    }

    /// 做这些动作时猫自己不往光标跑。
    pub fn holds_cat(&self) -> bool {
        !matches!(self.now, Move::None | Move::Leap | Move::Slide | Move::Roll)
    }

    /// 跑动倍率。
    pub fn boost(&self) -> f64 {
        match self.now {
            Move::Leap => 1.6,
            Move::Slide => 1.5,
            Move::Roll => 1.2,
            _ => 1.0,
        }
    }

    /// 急刹和绊倒时靠惯性还在滑的速度（DIP/秒）。
    pub fn coast(&self) -> f64 {
        let left = match self.now {
            Move::Skid => 1.0 - self.t / SKID_SEC,
            Move::Trip if self.t < TRIP[1] => 0.8,
            Move::Trip => 0.8 * (1.0 - (self.t - TRIP[1]) / (TRIP[2] - TRIP[1])),
            _ => 0.0,
        };
        self.momentum * left.max(0.0)
    }

    pub fn lift(&self) -> f64 {
        let arc = |len: f64, high: f64| {
            let v = (self.t / len).clamp(0.0, 1.0);
            4.0 * v * (1.0 - v) * high
        };
        match self.now {
            Move::Pounce => arc(POUNCE_SEC, 0.22),
            Move::Leap => arc(LEAP_SEC, 0.30),
            Move::Trip if self.t < TRIP[1] => arc(TRIP[1], 0.12),
            _ => 0.0,
        }
    }

    /// 摸着的时候呼噜呼噜地抖。
    pub fn purr(&self) -> f64 {
        match self.now {
            Move::Pet | Move::Belly => 0.008 * (self.clock * 70.0).sin(),
            _ => 0.0,
        }
    }

    /// 头顶转圈的星星：相位（圈数）。
    pub fn stars(&self) -> Option<f64> {
        let on = match self.now {
            Move::Dizzy => true,
            Move::Trip => self.t >= TRIP[2],
            _ => false,
        };
        on.then_some(self.clock * 0.7)
    }

    /// 画面直接切，不做过渡：转圈、滚动和连拍要跟手。
    pub fn is_snappy(&self) -> bool {
        matches!(self.now, Move::Pat(..) | Move::Spin | Move::Roll)
    }

    /// 要显示的画面，以及朝向（不指定就按猫原来的朝向）。
    pub fn frame(&self) -> Option<(Frame, Option<bool>)> {
        let t = self.t;
        let swap = |secs: f64| ((t / secs) as u32 % 2) as u8;
        let facing = Some(self.pat_right);
        Some(match self.now {
            Move::None => return None,
            Move::Pat(paw, dir) => {
                let hit = u8::from(t >= PAT_RAISE);
                match dir {
                    Dir::Side => {
                        let base = if self.near_paw(paw) { 0 } else { 2 };
                        (Frame::PatSide(base + hit), facing)
                    }
                    Dir::Down => (
                        Frame::PatDown(if paw == Paw::Left { 2 } else { 0 } + hit),
                        None,
                    ),
                    Dir::Up => (
                        Frame::PatUp(if paw == Paw::Left { 2 } else { 0 } + hit),
                        None,
                    ),
                }
            }
            Move::Tired => (Frame::Drowsy, None),
            Move::Spin => turned(self.angle),
            Move::Dizzy => (Frame::Dizzy, None),
            Move::Pet => (Frame::Pet(swap(0.5)), None),
            Move::Belly => (Frame::Belly(swap(0.45)), None),
            Move::Stalk => (Frame::Hunt(swap(0.2)), facing),
            Move::Pounce => (Frame::Hunt(2), facing),
            Move::Leap => (Frame::Hunt(2), None),
            Move::Pin => (
                Frame::Hunt(3),
                if self.pinned_from_stalk() {
                    facing
                } else {
                    None
                },
            ),
            Move::Slide => (Frame::Dash(if t < SLIDE_SEC * 0.55 { 2 } else { 3 }), None),
            Move::Roll => {
                // 球的周长约是猫身高的 2.4 倍，一圈 8 张。
                let turn = self.rolled / (80.0 * 2.4 / 8.0);
                (Frame::Ball((turn as u32 % 8) as u8), None)
            }
            Move::Skid => (Frame::Dash(u8::from(t >= 0.18)), None),
            Move::Trip => {
                let stage = TRIP.iter().position(|&end| t < end).unwrap_or(3);
                (Frame::Trip(stage as u8), None)
            }
        })
    }
}

/// 光标在哪个方向，就往哪边拍。
fn pat_direction((dx, dy): (f64, f64)) -> Dir {
    if dx.abs() > dy.abs() * 0.9 {
        Dir::Side
    } else if dy > 0.0 {
        Dir::Down
    } else {
        Dir::Up
    }
}

/// 开始转圈时从现在的朝向接上。
fn start_angle(s: &Scene) -> f64 {
    let side = s.cursor.0.abs() / s.cursor.0.hypot(s.cursor.1).max(1.0);
    let a = if s.gap <= 0.0 || side < 0.45 {
        0.0
    } else if side < 0.93 {
        45.0
    } else {
        90.0
    };
    if s.face_right { a } else { -a }
}

/// 转到某个角度时的画面：0 是正面，90 是朝右，180 是背面。
fn turned(angle: f64) -> (Frame, Option<bool>) {
    match (angle / 45.0).round().rem_euclid(8.0) as u32 {
        0 => (Frame::Sit(View::Front), None),
        1 => (Frame::Sit(View::Quarter), Some(true)),
        2 => (Frame::Sit(View::Side), Some(true)),
        3 => (Frame::BackQuarter, Some(true)),
        4 => (Frame::Back, None),
        5 => (Frame::BackQuarter, Some(false)),
        6 => (Frame::Sit(View::Side), Some(false)),
        _ => (Frame::Sit(View::Quarter), Some(false)),
    }
}

/// 数光标绕了几圈：把每小段移动方向的转角累加起来，和绕的中心、大小无关。
#[derive(Clone, Copy, Debug, Default)]
struct Circle {
    /// 绕了几圈，正负表示方向。
    turns: f64,
    pending: (f64, f64),
    last: Option<(f64, f64)>,
    still: f64,
}

impl Circle {
    fn update(&mut self, dt: f64, step: (f64, f64)) {
        self.turns *= (-dt / 4.0).exp();
        self.still = if step == (0.0, 0.0) {
            self.still + dt
        } else {
            0.0
        };
        if self.still > 0.4 {
            *self = Self {
                still: self.still,
                ..Self::default()
            };
            return;
        }
        self.pending.0 += step.0;
        self.pending.1 += step.1;
        // 攒够一小段再算方向，手抖和整数坐标的锯齿不会算进去。
        if self.pending.0.hypot(self.pending.1) < 6.0 {
            return;
        }
        let now = std::mem::take(&mut self.pending);
        if let Some(old) = self.last.replace(now) {
            let turn = (old.0 * now.1 - old.1 * now.0).atan2(old.0 * now.0 + old.1 * now.1);
            if turn.abs() > 2.2 {
                // 掉头不是绕圈。
                self.turns = 0.0;
            } else {
                // 方向的小抖动正负相消，不用另外处理。
                self.turns += turn / std::f64::consts::TAU;
            }
        }
    }
}

/// 光标在猫身上来回摸。
#[derive(Clone, Copy, Debug)]
struct Stroke {
    path: f64,
    swings: f64,
    way: f64,
    run: f64,
    /// 多久没摸了。
    quiet: f64,
}

impl Default for Stroke {
    fn default() -> Self {
        Self {
            path: 0.0,
            swings: 0.0,
            way: 0.0,
            run: 0.0,
            quiet: 100.0,
        }
    }
}

impl Stroke {
    fn update(&mut self, dt: f64, step: (f64, f64), on_cat: bool) {
        let dist = step.0.hypot(step.1);
        // 飞快划过不算摸。
        if on_cat && dist > 0.0 && dist < 1500.0 * dt.max(1e-4) {
            self.quiet = 0.0;
            self.path += dist;
            let along = if step.0.abs() >= step.1.abs() {
                step.0
            } else {
                step.1
            };
            if along * self.way < 0.0 {
                self.run += along.abs();
                if self.run > 6.0 {
                    self.swings += 1.0;
                    self.way = along.signum();
                    self.run = 0.0;
                }
            } else {
                self.way = along.signum();
                self.run = 0.0;
            }
        } else {
            self.quiet += dt;
        }
        if self.quiet > 0.6 {
            let quiet = self.quiet;
            *self = Self {
                quiet,
                ..Self::default()
            };
        }
    }

    fn is_petting(&self) -> bool {
        self.path > 90.0 && self.swings >= 3.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 120.0;

    fn beside() -> Scene {
        Scene {
            cursor: (75.0, 5.0),
            gap: 35.0,
            size: 80.0,
            face_right: true,
            idle: true,
            enabled: true,
            ..Default::default()
        }
    }

    fn running() -> Scene {
        Scene {
            cursor: (400.0, 0.0),
            gap: 360.0,
            chasing: true,
            speed: 800.0,
            idle: false,
            ..beside()
        }
    }

    fn click(left: bool) -> Touch {
        Touch {
            left: u32::from(left),
            right: u32::from(!left),
            ..Default::default()
        }
    }

    fn run(p: &mut Play, secs: f64, touch: Touch, s: Scene) -> Vec<Move> {
        let mut seen = vec![p.now];
        for _ in 0..(secs / DT).round() as u32 {
            p.update(DT, &touch, &s);
            if seen.last() != Some(&p.now) {
                seen.push(p.now);
            }
        }
        seen
    }

    fn rest(p: &mut Play, secs: f64, s: Scene) -> Vec<Move> {
        run(p, secs, Touch::default(), s)
    }

    #[test]
    fn the_paw_lands_on_the_cursor_from_every_side_and_the_cat_goes_back() {
        for cursor in [
            (78.0, 8.0),
            (-78.0, -12.0),
            (6.0, 80.0),
            (-10.0, -82.0),
            (60.0, 60.0),
        ] {
            for left in [true, false] {
                let s = Scene {
                    cursor,
                    face_right: cursor.0 > 0.0,
                    ..beside()
                };
                let mut p = Play::default();
                p.update(DT, &click(left), &s);
                let mut best = f64::INFINITY;
                for _ in 0..80 {
                    p.update(DT, &Touch::default(), &s);
                    if p.is_hitting() {
                        let tip = p.paw_tip(80.0).unwrap();
                        let at = (tip.0 + p.offset.0, tip.1 + p.offset.1);
                        best = best.min((at.0 - cursor.0).hypot(at.1 - cursor.1));
                    }
                }
                assert!(best < 3.0, "{cursor:?} left={left}: {best:.1}");
                assert!(!p.is_active(), "{cursor:?}");
            }
        }
    }

    #[test]
    fn left_and_right_buttons_use_different_paws() {
        for cursor in [(78.0, 0.0), (-78.0, 0.0), (0.0, 80.0), (0.0, -80.0)] {
            let s = Scene {
                cursor,
                face_right: cursor.0 >= 0.0,
                ..beside()
            };
            let paw = |left| {
                let mut p = Play::default();
                p.update(DT, &click(left), &s);
                rest(&mut p, 0.1, s);
                p.frame().unwrap()
            };
            assert_ne!(paw(true), paw(false), "{cursor:?}");
        }
        // 朝右和朝左时，左爪一个在远处、一个在近处。
        let side = |x: f64| {
            let s = Scene {
                cursor: (x, 0.0),
                face_right: x > 0.0,
                ..beside()
            };
            let mut p = Play::default();
            p.update(DT, &click(true), &s);
            rest(&mut p, 0.1, s);
            p.frame().unwrap().0
        };
        assert_eq!(
            (side(78.0), side(-78.0)),
            (Frame::PatSide(3), Frame::PatSide(1))
        );
    }

    #[test]
    fn a_far_cursor_or_a_sleeping_cat_gets_no_pat() {
        for s in [
            Scene {
                gap: 200.0,
                ..beside()
            },
            Scene {
                idle: false,
                ..beside()
            },
            Scene {
                enabled: false,
                ..beside()
            },
        ] {
            let mut p = Play::default();
            p.update(DT, &click(true), &s);
            assert_eq!(p.now, Move::None);
        }
    }

    #[test]
    fn frantic_clicking_wears_it_out() {
        let mut p = Play::default();
        let mut tired = false;
        for i in 0..14 {
            p.update(DT, &click(i % 2 == 0), &beside());
            rest(&mut p, 0.15, beside());
            tired |= p.now == Move::Tired;
        }
        assert!(tired);
        rest(&mut p, 3.0, beside());
        assert_eq!(p.now, Move::None);
    }

    fn circle(p: &mut Play, turns: f64, radius: f64, per_sec: f64, s: Scene) -> Option<f64> {
        let mut old = (radius, 0.0);
        let n = (turns / per_sec / DT) as u32;
        for i in 1..=n {
            let a = f64::from(i) * DT * per_sec * std::f64::consts::TAU;
            // 屏幕坐标是整数。
            let at = ((radius * a.cos()).round(), (radius * a.sin()).round());
            let step = (at.0 - old.0, at.1 - old.1);
            old = at;
            p.update(
                DT,
                &Touch::default(),
                &Scene {
                    cursor_step: step,
                    ..s
                },
            );
            if matches!(p.now, Move::Dizzy | Move::Trip) {
                return Some(f64::from(i) * DT * per_sec);
            }
        }
        None
    }

    #[test]
    fn circling_a_few_times_makes_it_dizzy_with_stars() {
        for radius in [20.0, 60.0, 200.0] {
            for per_sec in [1.2, 2.5, -2.0] {
                let mut p = Play::default();
                let at = circle(&mut p, 8.0, radius, f64::abs(per_sec), beside());
                let at = at.unwrap_or_else(|| panic!("{radius} {per_sec} 没晕"));
                assert!((2.5..5.5).contains(&at), "{radius} {per_sec}: {at:.1} 圈");
                assert!(p.stars().is_some());
                rest(&mut p, 4.0, beside());
                assert!(!p.is_active());
            }
        }
    }

    #[test]
    fn ordinary_moves_are_not_circles() {
        // 一圈、来回晃、画 8 字、慢慢绕，都不算。
        assert!(circle(&mut Play::default(), 1.5, 80.0, 1.5, beside()).is_none());
        assert!(circle(&mut Play::default(), 4.0, 80.0, 0.4, beside()).is_none());
        for shape in [0, 1] {
            let mut p = Play::default();
            let mut old = (0.0, 0.0);
            for i in 0..1200 {
                let a = f64::from(i) * DT * 9.0;
                let at = if shape == 0 {
                    ((a.sin() * 150.0).round(), (a * 0.3).round())
                } else {
                    ((a.sin() * 100.0).round(), ((2.0 * a).sin() * 60.0).round())
                };
                let step = (at.0 - old.0, at.1 - old.1);
                old = at;
                p.update(
                    DT,
                    &Touch::default(),
                    &Scene {
                        cursor_step: step,
                        ..beside()
                    },
                );
                assert_eq!(p.now, Move::None, "形状 {shape}");
            }
        }
    }

    #[test]
    fn the_wheel_turns_it_both_ways_and_it_ends_facing_front() {
        for dir in [1.0, -1.0] {
            let mut p = Play::default();
            let mut frames = Vec::new();
            for i in 0..240 {
                let wheel = if i % 12 == 0 && i < 100 { dir } else { 0.0 };
                p.update(
                    DT,
                    &Touch {
                        wheel,
                        ..Default::default()
                    },
                    &beside(),
                );
                if let Some(f) = p.frame()
                    && frames.last() != Some(&f)
                {
                    frames.push(f);
                }
            }
            assert!(frames.contains(&(Frame::Back, None)), "{frames:?}");
            let first = frames
                .iter()
                .position(|f| f.0 == Frame::BackQuarter)
                .unwrap();
            assert_eq!(frames[first].1, Some(dir > 0.0));
            assert_eq!(p.now, Move::None);
            assert_eq!(frames.last().unwrap().0, Frame::Sit(View::Front));
        }
    }

    #[test]
    fn too_much_wheel_makes_it_dizzy_but_not_again_right_away() {
        let mut p = Play::default();
        let mut times = 0;
        let mut was = Move::None;
        for i in 0..(12.0 / DT) as u32 {
            let wheel = if i % 5 == 0 { 1.0 } else { 0.0 };
            p.update(
                DT,
                &Touch {
                    wheel,
                    ..Default::default()
                },
                &beside(),
            );
            times += u32::from(p.now == Move::Dizzy && was != Move::Dizzy);
            was = p.now;
        }
        assert_eq!(times, 1);
    }

    #[test]
    fn stroking_it_makes_it_happy_then_it_rolls_over() {
        let mut p = Play::default();
        let mut seen = vec![];
        for i in 0..(8.0 / DT) as u32 {
            let step = if (i / 30) % 2 == 0 { 2.0 } else { -2.0 };
            let s = Scene {
                cursor: (0.0, 0.0),
                gap: 0.0,
                cursor_step: (step, 0.0),
                ..beside()
            };
            p.update(DT, &Touch::default(), &s);
            if seen.last() != Some(&p.now) {
                seen.push(p.now);
            }
        }
        assert_eq!(seen, [Move::None, Move::Pet, Move::Belly]);
        rest(&mut p, 2.5, beside());
        assert_eq!(p.now, Move::None);

        // 光标只是路过猫身，不算摸。
        let mut p = Play::default();
        for _ in 0..40 {
            let s = Scene {
                cursor: (0.0, 0.0),
                gap: 0.0,
                cursor_step: (2.0, 0.0),
                ..beside()
            };
            p.update(DT, &Touch::default(), &s);
        }
        assert_eq!(p.now, Move::None);
    }

    #[test]
    fn holding_still_winds_up_and_releasing_pounces_but_dragging_does_not() {
        let press = Touch {
            pressing: true,
            ..Default::default()
        };
        let mut p = Play::default();
        assert!(run(&mut p, 1.0, press, beside()).contains(&Move::Stalk));
        let seen = rest(&mut p, 1.5, beside());
        assert_eq!(seen, [Move::Stalk, Move::Pounce, Move::Pin, Move::None]);
        assert!(!p.is_active());

        // 按住拖动（选文字、拖窗口）不触发。
        let mut p = Play::default();
        let drag = Scene {
            cursor_step: (1.0, 0.0),
            ..beside()
        };
        assert!(!run(&mut p, 2.0, press, drag).contains(&Move::Stalk));
    }

    #[test]
    fn while_running_the_same_input_gives_a_different_trick() {
        let once = |touch: Touch| {
            let mut p = Play::default();
            p.update(DT, &touch, &running());
            let first = p.now;
            assert!(!p.holds_cat(), "{first:?} 不该停下");
            assert!(p.boost() > 1.0);
            rest(&mut p, 2.0, running());
            assert_eq!(p.now, Move::None, "{first:?} 之后要接着跑");
            first
        };
        assert_eq!(once(click(true)), Move::Leap);
        assert_eq!(once(click(false)), Move::Slide);
        assert_eq!(
            once(Touch {
                wheel: 1.0,
                ..Default::default()
            }),
            Move::Roll
        );

        let mut p = Play::default();
        let press = Touch {
            pressing: true,
            ..Default::default()
        };
        let seen = run(&mut p, 1.5, press, running());
        assert_eq!(seen[..3], [Move::None, Move::Skid, Move::Stalk]);

        let mut p = Play::default();
        circle(&mut p, 8.0, 150.0, 2.0, running()).unwrap();
        assert_eq!(p.now, Move::Trip);
        assert!(p.coast() > 0.0 && p.holds_cat());
        rest(&mut p, 1.2, running());
        assert_eq!(p.coast(), 0.0);
        assert!(p.stars().is_some());
        rest(&mut p, 2.5, running());
        assert_eq!(p.now, Move::None);
    }

    #[test]
    fn a_leap_that_arrives_ends_pinned_beside_the_cursor() {
        let mut p = Play::default();
        p.update(DT, &click(true), &running());
        rest(&mut p, 0.2, running());
        let seen = rest(&mut p, 1.5, beside());
        assert_eq!(seen, [Move::Leap, Move::Pin, Move::None]);
    }

    #[test]
    fn turning_it_off_stops_everything_at_once() {
        let mut p = Play::default();
        p.update(DT, &click(true), &beside());
        p.update(
            DT,
            &click(true),
            &Scene {
                enabled: false,
                ..beside()
            },
        );
        assert_eq!(p.now, Move::None);
        assert!(p.frame().is_none());
    }
}
