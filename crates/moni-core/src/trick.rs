//! 才艺：拿着小道具的动作，坐着没事时自己演，也可以在菜单里点。
//!
//! 这里是每个角色都会的通用才艺。角色自己的专属动作不在这里定义：
//! 由素材脚本登记，见 `Skin::specials`。
//!
//! 全部不分左右。素材由 s2-assets/tools/tricks.py 生成。

use std::f64::consts::{PI, TAU};

use crate::brain::Frame;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Trick {
    /// 挥手打招呼。
    Wave,
    /// 跟着音符跳舞。
    Dance,
    /// 吃点心：猫吃鱼，青蛙吃西瓜，兔子吃草莓。
    Snack,
    /// 捧着杯子喝热茶。
    Tea,
    /// 戴上眼镜看书。
    Read,
    /// 戴着耳机听歌。
    Music,
    /// 吹泡泡糖，吹破了糊一脸。
    Gum,
    /// 抓着气球飘起来。
    Balloon,
}

/// 气球飘多高（按身高算），头尾各用多久升起和落下。
const FLOAT_LIFT: f64 = 0.18;
const FLOAT_EDGE_SEC: f64 = 0.9;

impl Trick {
    pub const ALL: [Self; 8] = [
        Self::Wave,
        Self::Dance,
        Self::Snack,
        Self::Tea,
        Self::Read,
        Self::Music,
        Self::Gum,
        Self::Balloon,
    ];

    /// 一共几张画面。
    pub const fn total() -> usize {
        let last = Self::ALL[Self::ALL.len() - 1];
        last.first() + last.count() as usize
    }

    /// 这个动作有几张画面。
    pub const fn count(self) -> u8 {
        match self {
            Self::Dance => 4,
            Self::Gum => 3,
            _ => 2,
        }
    }

    /// 第一张在才艺素材里的位置。
    pub const fn first(self) -> usize {
        let mut at = 0;
        let mut i = 0;
        while i < self as usize {
            at += Self::ALL[i].count() as usize;
            i += 1;
        }
        at
    }

    pub const fn secs(self) -> f64 {
        match self {
            Self::Wave => 2.4,
            Self::Dance => 5.0,
            Self::Snack => 3.8,
            Self::Tea => 4.6,
            Self::Read => 6.4,
            Self::Music => 5.4,
            Self::Gum => 4.4,
            Self::Balloon => 5.0,
        }
    }

    /// 第 `t` 秒显示哪一张。
    pub fn frame(self, t: f64) -> Frame {
        let beat = |secs: f64| ((t / secs) as u32 % u32::from(self.count())) as u8;
        let i = match self {
            Self::Wave => beat(0.24),
            Self::Dance => beat(0.36),
            // 先端详一下，再一口一口吃。
            Self::Snack if t < 1.0 => 0,
            Self::Snack => u8::from((t - 1.0) % 0.9 < 0.6),
            Self::Tea => u8::from((1.2..2.3).contains(&t) || (3.2..4.1).contains(&t)),
            // 隔一阵翻一页。
            Self::Read => u8::from(t % 2.1 >= 1.75),
            Self::Music => beat(0.5),
            Self::Gum if t < 1.4 => 0,
            Self::Gum => 1 + u8::from(t >= 3.2),
            Self::Balloon => beat(0.8),
        };
        Frame::Trick(self, i)
    }

    /// 离地高度，按身高算。
    pub fn lift(self, t: f64) -> f64 {
        if self != Self::Balloon {
            return 0.0;
        }
        let edge = (t.min(self.secs() - t) / FLOAT_EDGE_SEC).clamp(0.0, 1.0);
        let rise = 0.5 - 0.5 * (edge * PI).cos();
        rise * (FLOAT_LIFT - 0.03 + 0.03 * (t * 2.6).sin())
    }

    /// 身体的起伏：跳舞、听歌时跟着节拍，吃东西时嚼一嚼。
    pub fn breath(self, t: f64) -> f64 {
        match self {
            Self::Dance => 0.030 * (t / 0.36 * TAU).sin(),
            Self::Music => 0.022 * (t / 0.5 * TAU).sin(),
            Self::Snack if t >= 1.0 => 0.014 * (t * 13.0).sin(),
            _ => 0.012 * (t * 2.4).sin(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_picture_of_every_trick_is_shown() {
        for trick in Trick::ALL {
            let seen: BTreeSet<Frame> = (0..(trick.secs() * 100.0) as u32)
                .map(|i| trick.frame(f64::from(i) / 100.0))
                .collect();
            let all: BTreeSet<Frame> = (0..trick.count()).map(|i| Frame::Trick(trick, i)).collect();
            assert_eq!(seen, all, "{trick:?}");
        }
    }

    #[test]
    fn only_the_balloon_leaves_the_ground_and_it_lands_gently() {
        for trick in Trick::ALL {
            let top = (0..=500)
                .map(|i| trick.lift(trick.secs() * f64::from(i) / 500.0))
                .fold(0.0, f64::max);
            assert_eq!(top > 0.0, trick == Trick::Balloon, "{trick:?}");
            assert!(top <= FLOAT_LIFT);
            assert!(trick.lift(0.0).abs() < 1e-9 && trick.lift(trick.secs()).abs() < 1e-9);
        }
    }
}
