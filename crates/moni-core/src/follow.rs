//! 跟随算法：纯计算，不碰 Win32。
//!
//! 坐标是虚拟桌面的物理像素（浮点累计），距离和速度按 DIP。

use crate::geometry::RectI32;

/// 猫身边缘离光标多近就停下。
pub const STOP_GAP_DIP: f64 = 40.0;
/// 猫身边缘离光标多远才起追。
pub const START_GAP_DIP: f64 = 80.0;
/// 起追条件要持续多久。
const START_HOLD_SEC: f64 = 0.1;
/// 光标平滑的时间常数，用来滤掉来回晃动。
const CURSOR_SMOOTH_SEC: f64 = 0.15;
const SPEED_GAIN: f64 = 4.0;
const MIN_SPEED: f64 = 80.0;
const ACCEL: f64 = 3600.0;
/// 水平偏出多少、持续多久才转身。
const FLIP_DIP: f64 = 24.0;
const FLIP_HOLD_SEC: f64 = 0.15;
/// 被屏幕边缘挡住多久就放弃，光标再移动多少才重新尝试。
const STALL_SEC: f64 = 0.15;
const STALL_RETRY_DIP: f64 = 8.0;
/// 离卡片至少多远，以及卡片打开在身上时走开的速度。
const ZONE_GAP_DIP: f64 = 4.0;
const LEAVE_SPEED: f64 = 900.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Monitor {
    pub bounds: RectI32,
    pub work: RectI32,
    pub dpi: u32,
}

impl Monitor {
    pub fn scale(&self) -> f64 {
        f64::from(self.dpi.max(48)) / 96.0
    }
}

/// 点所在的屏幕；不在任何屏幕内时取最近的。
pub fn monitor_at(monitors: &[Monitor], p: (f64, f64)) -> Option<Monitor> {
    let dist = |m: &Monitor| {
        let b = m.bounds;
        // 右、下边界不属于本屏幕，减一像素避免两屏交界处算成同距离。
        let dx = (f64::from(b.left) - p.0)
            .max(p.0 - f64::from(b.right) + 1.0)
            .max(0.0);
        let dy = (f64::from(b.top) - p.1)
            .max(p.1 - f64::from(b.bottom) + 1.0)
            .max(0.0);
        dx * dx + dy * dy
    };
    monitors
        .iter()
        .find(|m| contains(m.bounds, p))
        .or_else(|| monitors.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))))
        .copied()
}

fn contains(r: RectI32, p: (f64, f64)) -> bool {
    p.0 >= f64::from(r.left)
        && p.0 < f64::from(r.right)
        && p.1 >= f64::from(r.top)
        && p.1 < f64::from(r.bottom)
}

/// 把猫身限制在桌面内。旁边接着另一块屏幕的那一侧不限制，否则永远过不了屏。
pub fn clamp_to_desktop(center: (f64, f64), size_dip: f64, monitors: &[Monitor]) -> (f64, f64) {
    let Some(m) = monitor_at(monitors, center) else {
        return center;
    };
    let half = size_dip * m.scale() * 0.5;
    let (b, w) = (m.bounds, m.work);
    let probe_x = center.0.clamp(f64::from(b.left), f64::from(b.right) - 1.0);
    let probe_y = center.1.clamp(f64::from(b.top), f64::from(b.bottom) - 1.0);
    let open = |x: f64, y: f64| monitors.iter().any(|o| contains(o.bounds, (x, y)));

    let axis = |v: f64, lo: f64, hi: f64, lo_open: bool, hi_open: bool| {
        let lo = if lo_open {
            f64::NEG_INFINITY
        } else {
            lo + half
        };
        let hi = if hi_open { f64::INFINITY } else { hi - half };
        if lo > hi {
            (lo + hi) * 0.5
        } else {
            v.clamp(lo, hi)
        }
    };
    (
        axis(
            center.0,
            f64::from(w.left),
            f64::from(w.right),
            open(f64::from(b.left) - 1.0, probe_y),
            open(f64::from(b.right), probe_y),
        ),
        axis(
            center.1,
            f64::from(w.top),
            f64::from(w.bottom),
            open(probe_x, f64::from(b.top) - 1.0),
            open(probe_x, f64::from(b.bottom)),
        ),
    )
}

/// 角色不能进去的地方：左、上、右、下，桌面像素。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Zone {
    /// 四边各放大一截。
    fn grown(self, by: f64) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    pub fn has(self, p: (f64, f64)) -> bool {
        p.0 > self.left && p.0 < self.right && p.1 > self.top && p.1 < self.bottom
    }

    /// 从 `a` 直走到 `b` 会不会穿过去。只擦着边不算。
    fn blocks(self, a: (f64, f64), b: (f64, f64)) -> bool {
        let (mut from, mut to) = (0.0_f64, 1.0_f64);
        for (p, q, lo, hi) in [
            (a.0, b.0, self.left, self.right),
            (a.1, b.1, self.top, self.bottom),
        ] {
            let d = q - p;
            if d.abs() < 1e-9 {
                if p <= lo || p >= hi {
                    return false;
                }
                continue;
            }
            let (s, e) = ((lo - p) / d, (hi - p) / d);
            from = from.max(s.min(e));
            to = to.min(s.max(e));
        }
        from + 1e-9 < to
    }

    fn corners(self) -> [(f64, f64); 4] {
        [
            (self.left, self.top),
            (self.right, self.top),
            (self.right, self.bottom),
            (self.left, self.bottom),
        ]
    }
}

fn apart(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[derive(Clone, Debug)]
pub struct Follower {
    /// 猫身中心。以中心为准，跨到不同缩放的屏幕时不会在边界上来回跳。
    pub center: (f64, f64),
    /// 猫身高度，宽度相同。
    pub size_dip: f64,
    pub max_speed: f64,
    /// 当前所在屏幕的缩放。
    pub scale: f64,
    pub chasing: bool,
    pub speed: f64,
    pub face_right: bool,
    /// 飞扑、滑铲时临时提速的倍数。
    pub boost: f64,
    /// 比平时多离开光标多远（DIP），光标在文字上时用。
    pub extra_gap: f64,
    /// 趴着睡着时不跟着光标左右翻身。
    pub can_turn: bool,
    /// 打开着的单词卡。不进去，要过去就绕路。
    pub avoid: Option<Zone>,
    smooth: Option<(f64, f64)>,
    hold_sec: f64,
    flip_sec: f64,
    stall_sec: f64,
    stalled_at: Option<(f64, f64)>,
}

impl Follower {
    pub fn new(center: (f64, f64), size_dip: f64, max_speed: f64, monitors: &[Monitor]) -> Self {
        Self {
            center,
            size_dip,
            max_speed,
            scale: monitor_at(monitors, center).map_or(1.0, |m| m.scale()),
            chasing: false,
            speed: 0.0,
            face_right: true,
            boost: 1.0,
            extra_gap: 0.0,
            can_turn: true,
            avoid: None,
            smooth: None,
            hold_sec: 0.0,
            flip_sec: 0.0,
            stall_sec: 0.0,
            stalled_at: None,
        }
    }

    pub fn size_px(&self) -> f64 {
        self.size_dip * self.scale
    }

    /// 点到猫身方框边缘的距离；点在方框内为 0。
    pub fn gap_dip(&self, p: (f64, f64)) -> f64 {
        let half = self.size_px() * 0.5;
        let dx = ((p.0 - self.center.0).abs() - half).max(0.0);
        let dy = ((p.1 - self.center.1).abs() - half).max(0.0);
        dx.hypot(dy) / self.scale
    }

    /// 直接放到某处（拖动、重置），并停止追赶。
    pub fn place(&mut self, center: (f64, f64), monitors: &[Monitor]) {
        self.center = center;
        if let Some(m) = monitor_at(monitors, center) {
            self.scale = m.scale();
        }
        self.halt();
        self.smooth = None;
        self.stalled_at = None;
    }

    /// 靠惯性滑到某处：不取消追赶，但停下后要重新起步。
    pub fn slide_to(&mut self, center: (f64, f64), monitors: &[Monitor]) {
        self.center = center;
        if let Some(m) = monitor_at(monitors, center) {
            self.scale = m.scale();
        }
        self.speed = 0.0;
    }

    /// 身体中心不能进的范围：禁区加上半个身体，再留一点空。
    fn keep_out(&self) -> Option<Zone> {
        Some(
            self.avoid?
                .grown(self.size_px() * 0.5 + ZONE_GAP_DIP * self.scale),
        )
    }

    /// 有没有站在禁区里。
    pub fn is_trespassing(&self) -> bool {
        self.keep_out().is_some_and(|z| z.has(self.center))
    }

    /// 离 `p` 最近、在桌面内又不在禁区里的位置。四面都没地方就留在原处。
    pub fn allowed(&self, p: (f64, f64), monitors: &[Monitor]) -> (f64, f64) {
        let p = clamp_to_desktop(p, self.size_dip, monitors);
        let Some(z) = self.keep_out().filter(|z| z.has(p)) else {
            return p;
        };
        [(z.left, p.1), (z.right, p.1), (p.0, z.top), (p.0, z.bottom)]
            .into_iter()
            .filter(|q| apart(clamp_to_desktop(*q, self.size_dip, monitors), *q) < 0.5)
            .min_by(|a, b| apart(*a, p).total_cmp(&apart(*b, p)))
            .unwrap_or(p)
    }

    /// 卡片打开在身上时让开，走着出去，不瞬移。
    pub fn leave_zone(&mut self, dt: f64, monitors: &[Monitor]) {
        if !self.is_trespassing() {
            return;
        }
        let to = self.allowed(self.center, monitors);
        let far = apart(to, self.center);
        let step = LEAVE_SPEED * self.scale * dt.clamp(0.0, 0.1);
        let k = if far > step { step / far } else { 1.0 };
        let c = self.center;
        self.slide_to((c.0 + (to.0 - c.0) * k, c.1 + (to.1 - c.1) * k), monitors);
    }

    /// 去 `target` 先往哪走：直走会穿过禁区就先去最顺路的那个角。绕不过去为空。
    fn way(&self, target: (f64, f64), monitors: &[Monitor]) -> Option<(f64, f64)> {
        let Some(zone) = self.keep_out() else {
            return Some(target);
        };
        if !zone.blocks(self.center, target) {
            return Some(target);
        }
        // 光标贴着卡片时，身体到不了它那里，但走近一点就够。
        let goal = self.allowed(target, monitors);
        if !zone.blocks(self.center, goal) {
            return Some(goal);
        }
        let corners = zone.grown(0.5).corners();
        let fits = |c: (f64, f64)| apart(clamp_to_desktop(c, self.size_dip, monitors), c) < 0.5;
        // 从一个角到目标有多远；看不到就再绕一个角。
        let rest = |i: usize| {
            if !zone.blocks(corners[i], goal) {
                return apart(corners[i], goal);
            }
            [(i + 1) % 4, (i + 3) % 4]
                .into_iter()
                .filter(|n| fits(corners[*n]) && !zone.blocks(corners[*n], goal))
                .map(|n| apart(corners[i], corners[n]) + apart(corners[n], goal))
                .fold(f64::INFINITY, f64::min)
        };
        (0..4)
            .filter(|i| {
                let c = corners[*i];
                apart(self.center, c) > 0.1 && fits(c) && !zone.blocks(self.center, c)
            })
            .map(|i| (apart(self.center, corners[i]) + rest(i), corners[i]))
            .filter(|(far, _)| far.is_finite())
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, c)| c)
    }

    fn halt(&mut self) {
        self.chasing = false;
        self.speed = 0.0;
        self.hold_sec = 0.0;
        self.stall_sec = 0.0;
    }

    /// 推进一步。
    pub fn step(&mut self, dt: f64, cursor: (i32, i32), monitors: &[Monitor]) {
        let dt = dt.clamp(0.0, 0.1);
        let raw = (f64::from(cursor.0), f64::from(cursor.1));
        let k = 1.0 - (-dt / CURSOR_SMOOTH_SEC).exp();
        let old = self.smooth.unwrap_or(raw);
        let target = (old.0 + (raw.0 - old.0) * k, old.1 + (raw.1 - old.1) * k);
        self.smooth = Some(target);

        self.update_facing(dt, target);

        // 光标在卡片上是在用卡片，别凑过去。
        if self.is_trespassing() || self.avoid.is_some_and(|z| z.has(raw)) {
            self.halt();
            return;
        }

        let gap = self.gap_dip(target);
        if !self.chasing {
            if let Some(at) = self.stalled_at {
                if (raw.0 - at.0).hypot(raw.1 - at.1) / self.scale < STALL_RETRY_DIP {
                    return;
                }
                self.stalled_at = None;
            }
            self.hold_sec = if gap > START_GAP_DIP + self.extra_gap {
                self.hold_sec + dt
            } else {
                0.0
            };
            if self.hold_sec < START_HOLD_SEC {
                return;
            }
            self.chasing = true;
            self.stall_sec = 0.0;
        }

        let remaining = gap - STOP_GAP_DIP - self.extra_gap;
        if remaining <= 0.5 {
            self.halt();
            return;
        }

        let boost = self.boost;
        let wanted = (remaining * SPEED_GAIN * boost).clamp(MIN_SPEED, self.max_speed * boost);
        self.speed = (self.speed + ACCEL * boost * dt).min(wanted);
        let step = (self.speed * dt).min(remaining) * self.scale;
        let to = self.way(target, monitors).unwrap_or(self.center);
        let moved = if to == target {
            self.advance(to, step, monitors)
        } else {
            // 绕路时走到拐角为止，不冲过头。
            self.advance(to, step.min(apart(to, self.center)), monitors)
        };

        if moved < step * 0.05 {
            self.stall_sec += dt;
            if self.stall_sec >= STALL_SEC {
                self.halt();
                self.stalled_at = Some(raw);
            }
        } else {
            self.stall_sec = 0.0;
        }
    }

    /// 朝目标走 `step` 像素；一个方向被挡住时沿边缘滑过去。返回实际位移。
    fn advance(&mut self, target: (f64, f64), step: f64, monitors: &[Monitor]) -> f64 {
        let (dx, dy) = (target.0 - self.center.0, target.1 - self.center.1);
        let len = dx.hypot(dy);
        if len < 1e-6 || step <= 0.0 {
            return 0.0;
        }
        let want = (
            self.center.0 + dx / len * step,
            self.center.1 + dy / len * step,
        );
        let mut got = clamp_to_desktop(want, self.size_dip, monitors);
        let blocked_x = (got.0 - want.0).abs() > 0.01;
        let blocked_y = (got.1 - want.1).abs() > 0.01;
        if blocked_x && !blocked_y {
            let y = self.center.1 + dy.signum() * dy.abs().min(step);
            got = clamp_to_desktop((got.0, y), self.size_dip, monitors);
        } else if blocked_y && !blocked_x {
            let x = self.center.0 + dx.signum() * dx.abs().min(step);
            got = clamp_to_desktop((x, got.1), self.size_dip, monitors);
        }

        // 限制单步位移：进入更矮的屏幕时会被往里推一截，分几帧走完，不瞬移。
        let (mx, my) = (got.0 - self.center.0, got.1 - self.center.1);
        let dist = mx.hypot(my);
        let ratio = if dist > step { step / dist } else { 1.0 };
        let next = (self.center.0 + mx * ratio, self.center.1 + my * ratio);
        // 沿屏幕边滑的时候也不能滑进禁区。
        if self.keep_out().is_some_and(|z| z.has(next)) {
            return 0.0;
        }
        self.center = next;
        if let Some(m) = monitor_at(monitors, self.center) {
            self.scale = m.scale();
        }
        dist * ratio
    }

    /// 不追的时候（自由放置）也朝着光标。
    pub fn face(&mut self, dt: f64, cursor: (i32, i32)) {
        self.update_facing(dt, (f64::from(cursor.0), f64::from(cursor.1)));
    }

    fn update_facing(&mut self, dt: f64, target: (f64, f64)) {
        if !self.can_turn {
            self.flip_sec = 0.0;
            return;
        }
        let dx = (target.0 - self.center.0) / self.scale;
        if dx.abs() > FLIP_DIP && (dx > 0.0) != self.face_right {
            self.flip_sec += dt;
            if self.flip_sec >= FLIP_HOLD_SEC {
                self.face_right = dx > 0.0;
                self.flip_sec = 0.0;
            }
        } else {
            self.flip_sec = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn mon(l: i32, t: i32, r: i32, b: i32, dpi: u32) -> Monitor {
        Monitor {
            bounds: RectI32::new(l, t, r, b),
            work: RectI32::new(l, t, r, b - 48),
            dpi,
        }
    }

    /// 跑 `secs` 秒，返回起追时刻、最后一次停下的时刻、起追次数、转身次数。
    fn run(
        f: &mut Follower,
        mons: &[Monitor],
        secs: f64,
        cursor: impl Fn(f64) -> (i32, i32),
    ) -> (Option<f64>, Option<f64>, u32, u32) {
        let (mut first, mut stop, mut starts, mut flips) = (None, None, 0, 0);
        for i in 0..(secs / DT) as u32 {
            let t = f64::from(i) * DT;
            let (was, face) = (f.chasing, f.face_right);
            f.step(DT, cursor(t), mons);
            if f.chasing && !was {
                starts += 1;
                first = first.or(Some(t));
            }
            if !f.chasing && was {
                stop = Some(t);
            }
            flips += u32::from(face != f.face_right);
        }
        (first, stop, starts, flips)
    }

    #[test]
    fn crosses_a_wide_screen_quickly_and_stops_beside_the_cursor() {
        for dpi in [96, 144] {
            let mons = [mon(0, 0, 3840, 2160, dpi)];
            let s = f64::from(dpi) / 96.0;
            let mut f = Follower::new((100.0 * s, 700.0 * s), 80.0, 900.0, &mons);
            let to = ((1880.0 * s) as i32, (700.0 * s) as i32);
            let (first, stop, starts, _) = run(&mut f, &mons, 5.0, |_| to);
            assert!(first.unwrap() < 0.2);
            assert!(stop.unwrap() < 3.0, "dpi {dpi}: {stop:?}");
            assert_eq!(starts, 1);
            let gap = f.gap_dip((f64::from(to.0), f64::from(to.1)));
            assert!((gap - STOP_GAP_DIP).abs() < 1.0, "dpi {dpi}: {gap}");
        }
    }

    #[test]
    fn keeps_farther_away_on_text_and_comes_back_afterwards() {
        let mons = [mon(0, 0, 3840, 2160, 144)];
        let mut f = Follower::new((300.0, 700.0), 80.0, 900.0, &mons);
        let gap = |f: &Follower| f.gap_dip((2000.0, 700.0));
        f.extra_gap = 80.0;
        run(&mut f, &mons, 5.0, |_| (2000, 700));
        assert!((gap(&f) - STOP_GAP_DIP - 80.0).abs() < 1.0, "{}", gap(&f));
        f.extra_gap = 0.0;
        run(&mut f, &mons, 5.0, |_| (2000, 700));
        assert!((gap(&f) - STOP_GAP_DIP).abs() < 1.0, "{}", gap(&f));
    }

    #[test]
    fn starts_while_the_cursor_is_still_moving() {
        let mons = [mon(0, 0, 3840, 2160, 96)];
        let mut f = Follower::new((200.0, 600.0), 80.0, 900.0, &mons);
        let (first, stop, _, _) = run(&mut f, &mons, 6.0, |t| {
            (340 + (400.0 * t.min(3.0)) as i32, 600)
        });
        assert!(first.unwrap() < 0.5);
        assert!(stop.unwrap() < 4.2);
    }

    #[test]
    fn shaking_the_cursor_neither_starts_nor_flips_the_cat() {
        let mons = [mon(0, 0, 3840, 2160, 96)];
        for (amp, hz) in [(30.0, 5.0), (200.0, 3.0)] {
            let mut f = Follower::new((1900.0, 1000.0), 80.0, 900.0, &mons);
            let (_, _, starts, _) = run(&mut f, &mons, 5.0, |t| {
                (
                    1900 + (amp * (std::f64::consts::TAU * hz * t).sin()) as i32,
                    1000,
                )
            });
            assert_eq!(starts, 0, "amp {amp} hz {hz}");
        }
        let mut f = Follower::new((1900.0, 1000.0), 80.0, 900.0, &mons);
        let (_, _, _, flips) = run(&mut f, &mons, 5.0, |t| {
            (
                1900 + (15.0 * (std::f64::consts::TAU * t).sin()) as i32,
                1000,
            )
        });
        assert_eq!(flips, 0);
    }

    #[test]
    fn reaches_a_second_screen_with_different_scale_and_negative_coordinates() {
        let mons = [mon(0, 0, 2560, 1440, 144), mon(-1920, 200, 0, 1280, 96)];
        let mut f = Follower::new((2000.0, 900.0), 80.0, 900.0, &mons);
        run(&mut f, &mons, 6.0, |_| (-1500, 700));
        assert!(f.center.0 < 0.0 && !f.chasing);
        assert_eq!(f.scale, 1.0);
        assert!(!f.face_right);

        run(&mut f, &mons, 6.0, |_| (2000, 400));
        assert!(f.center.0 > 1000.0 && !f.chasing);
        assert_eq!(f.scale, 1.5);
        assert!(f.face_right);
    }

    #[test]
    fn slides_around_the_step_between_screens_of_different_height() {
        // 左屏高、右屏矮，直线会撞进右屏下方的空白区。
        let mons = [mon(0, 0, 1920, 2160, 96), mon(1920, 0, 3840, 1080, 96)];
        let mut f = Follower::new((1800.0, 2000.0), 80.0, 900.0, &mons);
        run(&mut f, &mons, 8.0, |_| (2400, 1070));
        assert!(!f.chasing);
        assert!(
            f.gap_dip((2400.0, 1070.0)) < START_GAP_DIP,
            "{:?}",
            f.center
        );
    }

    #[test]
    fn never_jumps_more_than_one_step_per_frame() {
        let mons = [mon(0, 0, 1920, 2160, 96), mon(1920, 0, 3840, 1080, 144)];
        let mut f = Follower::new((300.0, 1900.0), 80.0, 900.0, &mons);
        for _ in 0..480 {
            let before = f.center;
            f.step(DT, (3600, 900), &mons);
            let d = (f.center.0 - before.0).hypot(f.center.1 - before.1);
            assert!(d <= 900.0 * 1.5 * DT + 0.01, "{d}");
        }
    }

    #[test]
    fn stops_running_when_the_cursor_is_out_of_reach() {
        // 工作区比屏幕小很多（例如很高的任务栏），猫够不到光标。
        let mut m = mon(0, 0, 1920, 1080, 96);
        m.work.bottom = 900;
        let mut f = Follower::new((900.0, 600.0), 80.0, 900.0, &[m]);
        let (_, _, starts, _) = run(&mut f, &[m], 6.0, |_| (900, 1079));
        assert!(!f.chasing);
        assert_eq!(starts, 1);
    }

    #[test]
    fn body_stays_inside_the_outer_edges() {
        let mons = [mon(0, 0, 1920, 1080, 96)];
        for corner in [(0, 0), (1919, 0), (0, 1079), (1919, 1079)] {
            let mut f = Follower::new((960.0, 500.0), 80.0, 900.0, &mons);
            run(&mut f, &mons, 4.0, |_| corner);
            assert!(f.center.0 >= 40.0 && f.center.0 <= 1880.0);
            assert!(f.center.1 >= 40.0 && f.center.1 <= 992.0);
            assert!(!f.chasing);
        }
    }

    fn desk() -> [Monitor; 1] {
        [Monitor {
            bounds: RectI32::new(0, 0, 1440, 900),
            work: RectI32::new(0, 25, 1440, 850),
            dpi: 96,
        }]
    }

    fn card(left: f64, top: f64) -> Zone {
        Zone {
            left,
            top,
            right: left + 340.0,
            bottom: top + 352.0,
        }
    }

    /// 从各个方向追到卡片另一边：全程不碰卡片，最后都追得到。
    #[test]
    fn the_card_is_walked_around_and_never_entered() {
        let desk = desk();
        let zone = card(550.0, 250.0);
        let around = [
            (300, 420),
            (1150, 420),
            (720, 100),
            (720, 780),
            (350, 120),
            (1100, 760),
            (560, 790),
        ];
        for from in around {
            for to in around {
                let start = (f64::from(from.0), f64::from(from.1));
                let mut f = Follower::new(start, 96.0, 900.0, &desk);
                f.avoid = Some(zone);
                for _ in 0..60 * 8 {
                    f.step(1.0 / 60.0, to, &desk);
                    assert!(!f.is_trespassing(), "{from:?} → {to:?} 在 {:?}", f.center);
                }
                let gap = f.gap_dip((f64::from(to.0), f64::from(to.1)));
                assert!(gap <= START_GAP_DIP, "{from:?} → {to:?} 停在 {gap} 外");
            }
        }
    }

    #[test]
    fn a_card_opened_on_the_pet_makes_it_step_aside() {
        let desk = desk();
        // 贴着屏幕左上角的卡片：左边和上面都没地方，只能往右或往下。
        for zone in [card(550.0, 250.0), card(0.0, 25.0), card(1100.0, 498.0)] {
            let middle = (zone.left + 170.0, zone.top + 176.0);
            let mut f = Follower::new(middle, 96.0, 900.0, &desk);
            f.avoid = Some(zone);
            for _ in 0..90 {
                let before = f.center;
                f.leave_zone(1.0 / 60.0, &desk);
                assert!(apart(before, f.center) < 20.0, "不瞬移");
            }
            assert!(!f.is_trespassing(), "{zone:?} {:?}", f.center);
            let c = clamp_to_desktop(f.center, 96.0, &desk);
            assert!(apart(c, f.center) < 0.5, "没跑出屏幕");
        }
    }

    #[test]
    fn the_pet_stays_put_while_the_card_is_being_used() {
        let desk = desk();
        let mut f = Follower::new((200.0, 400.0), 96.0, 900.0, &desk);
        f.avoid = Some(card(550.0, 250.0));
        for _ in 0..240 {
            f.step(1.0 / 60.0, (700, 400), &desk);
        }
        assert_eq!(f.center, (200.0, 400.0));
        // 卡片关了照常追。
        f.avoid = None;
        for _ in 0..240 {
            f.step(1.0 / 60.0, (700, 400), &desk);
        }
        assert!(f.center.0 > 500.0);
    }
}
