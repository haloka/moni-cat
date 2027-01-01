//! 场地、招式和数值。距离都按同一块 1600×900 的场地算。

use std::f64::consts::{PI, TAU};

pub const FIELD_W: f64 = 1600.0;
pub const FIELD_H: f64 = 900.0;
/// 身体半径。
pub const BODY: f64 = 34.0;

pub const MAX_MP: f64 = 100.0;
/// 多久没挨打才开始回血，每秒回多少。
pub const CALM_SEC: f64 = 6.0;
pub const HP_REGEN: f64 = 5.0;
/// 多久没动、没挨打就算休战，打不到。
pub const REST_SEC: f64 = 8.0;
/// 晕倒回来以后多久打不到，剩几成血，至少多少蓝。
pub const SAFE_SEC: f64 = 3.0;
pub const BACK_HP: f64 = 0.6;
pub const BACK_MP: f64 = 50.0;

/// 朝对方冲到多快才算撞人；同一对隔多久才能再算一次。
pub const RAM_MIN: f64 = 350.0;
pub const RAM_GAP_SEC: f64 = 1.2;
const RAM_LOW: f64 = 5.0;
const RAM_HIGH: f64 = 12.0;
/// 撞中别人回多少蓝。
pub const RAM_MP: f64 = 10.0;
/// 再慢就只是挨着，不弹开。
pub const BUMP_MIN: f64 = 120.0;

pub const SPEED: f64 = 900.0;
pub const ACCEL: f64 = 3600.0;
/// 离光标多远停下。
pub const STOP: f64 = 74.0;
/// 按住这么久才停下瞄准；两次发射至少隔这么久。
pub const SLOW_SEC: f64 = 0.2;
pub const TAP_GAP_SEC: f64 = 0.25;
/// 按住多久是大招。
pub const RING_HOLD_SEC: f64 = 1.0;

pub const MAX_BULLETS: usize = 300;

pub const FISH_FIRST_SEC: f64 = 6.0;
pub const FISH_EVERY_SEC: f64 = 12.0;
/// 没人吃的小鱼干留多久；这样场上最多两条，不用互相商量。
pub const FISH_STAY_SEC: f64 = 24.0;
pub const FISH_HP: f64 = 20.0;
pub const FISH_REACH: f64 = BODY + 22.0;
/// 对倒下的那只打掉这么多血，才算助攻。
pub const ASSIST: u32 = 20;

/// 房间参数，建房间的人定，全房间一样。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rules {
    /// 伤害，百分比。
    pub dmg: u16,
    pub hp: u16,
    pub mp_regen: u16,
    /// 晕倒几秒。
    pub ko: u16,
    pub ring_mp: u16,
    pub ring_n: u16,
    /// 一局几秒。
    pub secs: u16,
    pub shoot: bool,
    pub ring: bool,
    pub fish: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            dmg: 100,
            hp: 100,
            mp_regen: 8,
            ko: 5,
            ring_mp: 80,
            ring_n: 24,
            secs: 180,
            shoot: true,
            ring: true,
            fish: true,
        }
    }
}

impl Rules {
    /// 每一项都在 `zoo-protocol.md` 写的范围里。别人发来的规则先过这一关。
    pub fn is_fair(&self) -> bool {
        (50..=200).contains(&self.dmg)
            && (50..=300).contains(&self.hp)
            && (3..=20).contains(&self.mp_regen)
            && (2..=10).contains(&self.ko)
            && (40..=100).contains(&self.ring_mp)
            && (12..=36).contains(&self.ring_n)
            && self.ring_n.is_multiple_of(2)
            && (60..=600).contains(&self.secs)
    }

    /// 算上伤害倍数，四舍五入，至少 1。
    pub fn damage(&self, base: f64) -> u16 {
        (base * f64::from(self.dmg) / 100.0).round().max(1.0) as u16
    }

    /// 按住这么久、有这么多蓝，放得出哪一招。
    pub fn shot(&self, held: f64, mp: f64) -> Option<Shot> {
        [Shot::Ring, Shot::Fan].into_iter().find(|s| match s {
            Shot::Ring => self.ring && self.shoot && held >= RING_HOLD_SEC && mp >= self.cost(*s),
            Shot::Fan => self.shoot && mp >= self.cost(*s),
        })
    }

    pub fn cost(&self, shot: Shot) -> f64 {
        match shot {
            Shot::Fan => 20.0,
            Shot::Ring => f64::from(self.ring_mp),
        }
    }

    /// 一次打出几颗。
    pub fn count(&self, shot: Shot) -> u8 {
        match shot {
            Shot::Fan => 5,
            Shot::Ring => self.ring_n as u8,
        }
    }
}

/// 撞人的基础伤害，越快越疼。
pub fn ram_damage(speed: f64) -> f64 {
    RAM_LOW + (RAM_HIGH - RAM_LOW) * ((speed - RAM_MIN) / (SPEED - RAM_MIN)).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Shot {
    /// 单击：5 颗散开。
    Fan = 0,
    /// 大招：绕着圈往外转。
    Ring = 1,
}

impl Shot {
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Fan),
            1 => Some(Self::Ring),
            _ => None,
        }
    }

    pub const fn speed(self) -> f64 {
        match self {
            Self::Fan => 620.0,
            Self::Ring => 330.0,
        }
    }

    pub const fn life(self) -> f64 {
        match self {
            Self::Fan => 1.6,
            Self::Ring => 2.6,
        }
    }

    /// 每秒转多少弧度。
    const fn turn(self) -> f64 {
        match self {
            Self::Fan => 0.0,
            Self::Ring => 0.45,
        }
    }

    pub const fn radius(self) -> f64 {
        match self {
            Self::Fan => 11.0,
            Self::Ring => 12.0,
        }
    }

    pub const fn damage(self) -> f64 {
        3.0
    }

    /// 同一次发射，一个人最多中几颗。
    pub const fn most(self) -> u8 {
        5
    }

    /// 第 `i` 颗往哪边飞。
    fn angle(self, aim: f64, i: u8, n: u8) -> f64 {
        match self {
            Self::Fan => aim + (f64::from(i) / f64::from(n - 1) - 0.5) * 0.6,
            Self::Ring => aim + f64::from(i) / f64::from(n) * TAU,
        }
    }
}

/// 一颗弹。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bullet {
    pub by: super::No,
    pub cast: u32,
    pub index: u8,
    pub shot: Shot,
    pub angle: f64,
    pub x: f64,
    pub y: f64,
    pub left: f64,
}

impl Bullet {
    /// 一次发射的全部弹。每台电脑照同样的参数自己算，不用一颗颗传。
    pub fn volley(
        by: super::No,
        cast: u32,
        shot: Shot,
        n: u8,
        from: (f64, f64),
        aim: f64,
    ) -> impl Iterator<Item = Self> {
        (0..n).map(move |index| {
            let angle = shot.angle(aim, index, n);
            Self {
                by,
                cast,
                index,
                shot,
                angle,
                x: from.0 + angle.cos() * 30.0,
                y: from.1 + angle.sin() * 30.0,
                left: shot.life(),
            }
        })
    }

    /// 往前飞，返回还在不在。
    pub fn fly(&mut self, dt: f64) -> bool {
        self.angle += self.shot.turn() * dt;
        self.x += self.angle.cos() * self.shot.speed() * dt;
        self.y += self.angle.sin() * self.shot.speed() * dt;
        self.left -= dt;
        self.left > 0.0 && (0.0..=FIELD_W).contains(&self.x) && (0.0..=FIELD_H).contains(&self.y)
    }

    pub fn touches(&self, x: f64, y: f64) -> bool {
        (x - self.x).hypot(y - self.y) <= BODY * 0.8 + self.shot.radius()
    }
}

/// 每台电脑算出一样的随机数，和 engine.js 里的是同一种。
#[derive(Clone, Debug)]
pub struct Random(u32);

impl Random {
    pub const fn new(seed: u32) -> Self {
        Self(seed)
    }

    /// 0～1。
    pub fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

/// 第 `k` 条小鱼干（从 0 数）什么时候掉、掉在哪。
pub fn fish(seed: u32, k: u32) -> (f64, (f64, f64)) {
    let mut r = Random::new(seed ^ k.wrapping_mul(0x9e37_79b1));
    (
        FISH_FIRST_SEC + FISH_EVERY_SEC * f64::from(k),
        (150.0 + r.roll() * 1300.0, 150.0 + r.roll() * 560.0),
    )
}

pub fn in_field(x: f64, y: f64) -> (f64, f64) {
    (x.clamp(BODY, FIELD_W - BODY), y.clamp(BODY, FIELD_H - BODY))
}

/// 把角度收到 -π～π，传的时候用。
pub fn wrap(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}
