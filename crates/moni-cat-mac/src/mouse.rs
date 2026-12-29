//! 把鼠标事件攒成 `Touch`。只在内存里计数，用完清零，不记录位置和时间。

use moni_core::play::Touch;

/// 触控板和妙控鼠标滑过多少点算滚轮一格。
const POINTS_PER_NOTCH: f64 = 40.0;
/// 系统会给快速滚动加速，一次事件最多算这么多格。
const MAX_NOTCHES: f64 = 3.0;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    LeftDown,
    RightDown,
    Wheel(Wheel),
}

/// 一次滚动，字段含义同 `NSEvent`。
#[derive(Clone, Copy, Debug, Default)]
pub struct Wheel {
    pub delta: f64,
    /// 触控板、妙控鼠标给的是点数，普通滚轮给的是行数。
    pub precise: bool,
    /// 开着“自然滚动”，方向和手指相反。
    pub inverted: bool,
    /// 手指离开后的惯性。
    pub momentum: bool,
}

impl Wheel {
    /// 滚了几格，手指或滚轮往上为正。
    fn notches(self) -> f64 {
        // 惯性不是人在滚，算进去的话轻轻一划猫就转晕了。
        if self.momentum || self.delta == 0.0 {
            return 0.0;
        }
        let n = if self.precise {
            self.delta / POINTS_PER_NOTCH
        } else {
            self.delta.signum() * self.delta.abs().clamp(1.0, MAX_NOTCHES)
        };
        if self.inverted { -n } else { n }
    }
}

/// 上次取走之后攒下的操作。
#[derive(Debug, Default)]
pub struct Counts {
    left: u32,
    right: u32,
    wheel: f64,
    /// 一共收到过多少条，自检用。
    pub events: u32,
}

impl Counts {
    pub fn record(&mut self, event: Event) {
        self.events += 1;
        match event {
            Event::LeftDown => self.left += 1,
            Event::RightDown => self.right += 1,
            Event::Wheel(w) => self.wheel += w.notches(),
        }
    }

    /// `pressing` 是左键现在是不是按着。
    pub fn take(&mut self, pressing: bool) -> Touch {
        Touch {
            left: std::mem::take(&mut self.left),
            right: std::mem::take(&mut self.right),
            wheel: std::mem::take(&mut self.wheel),
            pressing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel(delta: f64) -> Wheel {
        Wheel {
            delta,
            ..Default::default()
        }
    }

    #[test]
    fn clicks_and_wheel_are_counted_once() {
        let mut c = Counts::default();
        c.record(Event::LeftDown);
        c.record(Event::RightDown);
        c.record(Event::Wheel(wheel(-1.0)));
        c.record(Event::Wheel(wheel(-1.0)));
        let t = c.take(true);
        assert_eq!((t.left, t.right, t.wheel, t.pressing), (1, 1, -2.0, true));
        let t = c.take(false);
        assert_eq!((t.left, t.right, t.wheel, t.pressing), (0, 0, 0.0, false));
        assert_eq!(c.events, 4);
    }

    #[test]
    fn wheel_and_trackpad_both_come_out_in_notches() {
        // 慢慢滚时系统给不到 1 行，快滚时给很多行。
        assert_eq!(wheel(0.1).notches(), 1.0);
        assert_eq!(wheel(-14.0).notches(), -MAX_NOTCHES);
        let pad = Wheel {
            delta: -20.0,
            precise: true,
            ..Default::default()
        };
        assert_eq!(pad.notches(), -0.5);
        let natural = Wheel {
            inverted: true,
            ..pad
        };
        assert_eq!(natural.notches(), 0.5);
        let coasting = Wheel {
            momentum: true,
            ..pad
        };
        assert_eq!(coasting.notches(), 0.0);
    }
}
