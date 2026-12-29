//! 电脑状态配什么心情：纯计算，两个平台共用。
//!
//! 数值要持续一阵才算数，开和关用不同的门槛，猫不会一闪一闪地变脸。

/// 一次读到的系统状态，读不到的留空。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// 处理器占用，0～1。
    pub cpu: Option<f64>,
    /// 内存占用，0～1。
    pub memory: Option<f64>,
    pub battery: Option<Battery>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// 剩余电量，0～1。
    pub level: f64,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mood {
    #[default]
    Fine,
    /// 处理器满载：热。
    Hot,
    /// 内存快满：撑。
    Full,
    /// 电量低：没精神。
    Weak,
}

impl Mood {
    /// 跑动速度打几折。
    pub const fn speed(self) -> f64 {
        match self {
            Self::Fine => 1.0,
            Self::Hot => 0.9,
            Self::Full | Self::Weak => 0.75,
        }
    }
}

/// 状态刚变好的那一刻。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Relief {
    /// 凉快下来了。
    Cooled,
    /// 接上电源了。
    Charged,
}

/// 一个有开关两道门槛的指标。
#[derive(Clone, Copy, Debug)]
struct Level {
    high: f64,
    low: f64,
    on_secs: f64,
    off_secs: f64,
    smooth: Option<f64>,
    held: f64,
    on: bool,
}

impl Level {
    const fn new(high: f64, low: f64, on_secs: f64, off_secs: f64) -> Self {
        Self {
            high,
            low,
            on_secs,
            off_secs,
            smooth: None,
            held: 0.0,
            on: false,
        }
    }

    /// 返回这一刻有没有从开变成关。读不到数值时保持原样。
    fn update(&mut self, dt: f64, value: Option<f64>, smooth_secs: f64) -> bool {
        let Some(value) = value else {
            self.held = 0.0;
            return false;
        };
        let k = 1.0 - (-dt / smooth_secs).exp();
        let old = self.smooth.unwrap_or(value);
        let now = old + (value - old) * k;
        self.smooth = Some(now);

        let (past, need) = if self.on {
            (now < self.low, self.off_secs)
        } else {
            (now >= self.high, self.on_secs)
        };
        self.held = if past { self.held + dt } else { 0.0 };
        if self.held < need {
            return false;
        }
        self.held = 0.0;
        self.on = !self.on;
        !self.on
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Vitals {
    cpu: Level,
    memory: Level,
    empty: Level,
    pace: f64,
}

impl Vitals {
    /// `pace` 是各种等待时间的比例，自检时调小。
    pub const fn new(pace: f64) -> Self {
        Self {
            cpu: Level::new(0.85, 0.60, 10.0, 5.0),
            memory: Level::new(0.92, 0.87, 10.0, 5.0),
            // 用“用掉多少电”，剩 15% 就是用掉 85%。
            empty: Level::new(0.85, 0.80, 5.0, 5.0),
            pace,
        }
    }

    pub fn update(&mut self, dt: f64, r: &Reading) -> Option<Relief> {
        let dt = dt / self.pace;
        let cooled = self.cpu.update(dt, r.cpu, 3.0);
        self.memory.update(dt, r.memory, 3.0);

        let charging = r.battery.is_some_and(|b| b.charging);
        let was_weak = self.empty.on;
        if charging || r.battery.is_none() {
            self.empty.on = false;
            self.empty.held = 0.0;
            self.empty.smooth = None;
        } else {
            self.empty.update(dt, r.battery.map(|b| 1.0 - b.level), 0.5);
        }
        if was_weak && charging {
            Some(Relief::Charged)
        } else if cooled {
            Some(Relief::Cooled)
        } else {
            None
        }
    }

    /// 几样同时发生时，没电最要紧，其次是热。
    pub const fn mood(&self) -> Mood {
        if self.empty.on {
            Mood::Weak
        } else if self.cpu.on {
            Mood::Hot
        } else if self.memory.on {
            Mood::Full
        } else {
            Mood::Fine
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 0.1;

    fn cpu(v: f64) -> Reading {
        Reading {
            cpu: Some(v),
            ..Default::default()
        }
    }

    fn power(level: f64, charging: bool) -> Reading {
        Reading {
            battery: Some(Battery { level, charging }),
            ..Default::default()
        }
    }

    fn run(v: &mut Vitals, secs: f64, r: Reading) -> Vec<Relief> {
        (0..(secs / DT) as u32)
            .filter_map(|_| v.update(DT, &r))
            .collect()
    }

    #[test]
    fn a_short_spike_is_ignored_but_a_long_load_makes_it_hot() {
        let mut v = Vitals::new(1.0);
        run(&mut v, 30.0, cpu(0.2));
        run(&mut v, 6.0, cpu(1.0));
        run(&mut v, 10.0, cpu(0.2));
        assert_eq!(v.mood(), Mood::Fine);
        run(&mut v, 20.0, cpu(1.0));
        assert_eq!(v.mood(), Mood::Hot);
        // 在两道门槛之间来回，不变脸。
        for _ in 0..20 {
            assert!(run(&mut v, 3.0, cpu(0.9)).is_empty());
            assert!(run(&mut v, 3.0, cpu(0.65)).is_empty());
            assert_eq!(v.mood(), Mood::Hot);
        }
        assert_eq!(run(&mut v, 20.0, cpu(0.1)), [Relief::Cooled]);
        assert_eq!(v.mood(), Mood::Fine);
    }

    #[test]
    fn low_battery_only_counts_on_battery_power() {
        let mut v = Vitals::new(1.0);
        run(&mut v, 20.0, power(0.10, true));
        assert_eq!(v.mood(), Mood::Fine);
        run(&mut v, 20.0, power(0.10, false));
        assert_eq!(v.mood(), Mood::Weak);
        assert_eq!(run(&mut v, 0.2, power(0.10, true)), [Relief::Charged]);
        assert_eq!(v.mood(), Mood::Fine);
    }

    #[test]
    fn the_most_urgent_mood_wins_and_missing_values_change_nothing() {
        let mut v = Vitals::new(1.0);
        let all = Reading {
            cpu: Some(1.0),
            memory: Some(0.97),
            battery: Some(Battery {
                level: 0.05,
                charging: false,
            }),
        };
        run(&mut v, 20.0, all);
        assert_eq!(v.mood(), Mood::Weak);
        run(
            &mut v,
            20.0,
            Reading {
                battery: None,
                ..all
            },
        );
        assert_eq!(v.mood(), Mood::Hot);
        run(
            &mut v,
            20.0,
            Reading {
                cpu: Some(0.1),
                battery: None,
                ..all
            },
        );
        assert_eq!(v.mood(), Mood::Full);
        assert!(run(&mut v, 60.0, Reading::default()).is_empty());
        assert_eq!(v.mood(), Mood::Full);
    }
}
