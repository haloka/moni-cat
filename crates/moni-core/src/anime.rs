//! 借日本动漫经典镜头设计的八个表情：先停半拍，再突然变化。

use std::f64::consts::TAU;

use crate::brain::{Dir, Frame};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Anime {
    /// 歪头星星眼。
    Tilt,
    /// 害羞捂脸，再偷看一眼。
    Shy,
    /// 炸毛跳起。
    Puff,
    /// 泪眼求关注。
    Teary,
    /// 半眯嫌弃眼。
    Jitome,
    /// 傲娇扭头，再偷瞄。
    Tsun,
    /// 走开几步，回眸。
    Glance,
    /// 打滚求抱。
    Hug,
}

/// 回眸前先走多久、多快（DIP/秒）。
const WALK_SEC: f64 = 1.0;
const WALK_SPEED: f64 = 60.0;
/// 炸毛时蹦多久、多高。
const PUFF_AIR: f64 = 0.32;
const PUFF_LIFT: f64 = 0.28;

impl Anime {
    pub const ALL: [Self; 8] = [
        Self::Tilt,
        Self::Shy,
        Self::Puff,
        Self::Teary,
        Self::Jitome,
        Self::Tsun,
        Self::Glance,
        Self::Hug,
    ];

    pub const fn secs(self) -> f64 {
        match self {
            Self::Tilt => 2.4,
            Self::Shy => 2.8,
            // 惊醒时要赶紧去追，不能拖。
            Self::Puff => 0.55,
            Self::Teary => 3.2,
            Self::Jitome => 2.4,
            Self::Tsun => 3.4,
            Self::Glance => 3.2,
            Self::Hug => 3.6,
        }
    }

    /// 第 `t` 秒显示哪一张。
    pub fn frame(self, t: f64) -> Frame {
        let second = match self {
            Self::Tilt => t >= 1.1,
            // 捂住，偷看，又捂住。
            Self::Shy => (1.2..2.2).contains(&t),
            Self::Puff => t >= PUFF_AIR,
            Self::Teary => t >= 1.4,
            Self::Jitome => t >= 1.2,
            Self::Tsun => t >= 2.0,
            Self::Glance if t < WALK_SEC => {
                return Frame::Run(Dir::Side, ((t * 9.0) as u32 % 7) as u8);
            }
            // 停住半拍，再回头。
            Self::Glance => t >= WALK_SEC + 0.5,
            Self::Hug => (t / 0.9) as u32 % 2 == 1,
        };
        Frame::Anime(self, u8::from(second))
    }

    /// 这时往前走多快（DIP/秒）。
    pub fn walk(self, t: f64) -> f64 {
        if self == Self::Glance && t < WALK_SEC {
            WALK_SPEED
        } else {
            0.0
        }
    }

    pub fn lift(self, t: f64) -> f64 {
        if self == Self::Puff && t < PUFF_AIR {
            let v = t / PUFF_AIR;
            4.0 * v * (1.0 - v) * PUFF_LIFT
        } else {
            0.0
        }
    }

    /// 身体的细小起伏：炸毛和含泪时发抖，其余正常呼吸。
    pub fn breath(self, t: f64) -> f64 {
        match self {
            Self::Puff => 0.014 * (t * 7.0 * TAU).sin(),
            Self::Teary => 0.010 * (t * 3.5 * TAU).sin(),
            Self::Glance if t < WALK_SEC => 0.0,
            _ => 0.012 * (t * 2.4).sin(),
        }
    }
}
