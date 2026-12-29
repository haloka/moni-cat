//! 不挡字：打字时隐去，光标停在文字上时离远一点并变淡。纯计算。
//!
//! 只知道“有人在按键”，不知道按了哪个键。

/// 这么久之内按键按下、抬起一共这么多次，才算在打字；碰一下单个键不算。
const TYPING_EVENTS: usize = 3;
const TYPING_SEC: f64 = 1.2;
/// 松开 Ctrl 后这么久之内的按键不算：那是快捷键，或者是要来抓猫。
const CTRL_SEC: f64 = 0.15;
/// 隐去之后光标挪动多少才回来，桌子震一下不算。
const RETURN_DIP: f64 = 6.0;

/// 光标在文字上（或离开）多久才算数，扫过去不算。
const ON_TEXT_SEC: f64 = 0.15;
const OFF_TEXT_SEC: f64 = 0.4;
/// 在文字上时多离开这么远。
const TEXT_GAP_DIP: f64 = 80.0;

const HIDDEN: f64 = 0.08;
const FAINT: f64 = 0.35;
const FADE_OUT_SEC: f64 = 0.18;
const FADE_IN_SEC: f64 = 0.25;

/// 这一帧看到的迹象。
#[derive(Clone, Copy, Debug, Default)]
pub struct Signs {
    /// 新收到几次按键（按下和抬起各算一次）。
    pub keys: u32,
    pub ctrl: bool,
    /// 光标是不是文字上的“I”形；看不到光标时为空，保持原来的判断。
    pub on_text: Option<bool>,
    /// 光标位置（DIP）。
    pub cursor: (f64, f64),
    /// 点了鼠标或滚了滚轮。
    pub touched: bool,
    /// 正被拎着、菜单开着，或按住 Ctrl 指着猫：要看得清。
    pub grabbed: bool,
    /// 自由放置时位置是人选的，不躲。
    pub enabled: bool,
}

#[derive(Debug)]
pub struct Manners {
    clock: f64,
    keys: Vec<f64>,
    ctrl_at: f64,
    /// 隐去时光标在哪。
    hidden_at: Option<(f64, f64)>,
    on_text: bool,
    /// 和 `on_text` 相反的情形持续了多久。
    other_for: f64,
    opacity: f64,
    goal: f64,
}

impl Default for Manners {
    fn default() -> Self {
        Self {
            clock: 0.0,
            keys: Vec::new(),
            ctrl_at: f64::NEG_INFINITY,
            hidden_at: None,
            on_text: false,
            other_for: 0.0,
            opacity: 1.0,
            goal: 1.0,
        }
    }
}

impl Manners {
    pub fn update(&mut self, dt: f64, s: &Signs) {
        self.clock += dt;
        self.watch_typing(s);
        self.watch_text(dt, s);

        self.goal = if self.is_hidden() {
            HIDDEN
        } else if self.on_text && !s.grabbed {
            FAINT
        } else {
            1.0
        };
        self.opacity = if self.goal < self.opacity {
            (self.opacity - dt / FADE_OUT_SEC).max(self.goal)
        } else {
            (self.opacity + dt / FADE_IN_SEC).min(self.goal)
        };
    }

    fn watch_typing(&mut self, s: &Signs) {
        if s.ctrl {
            self.ctrl_at = self.clock;
        }
        let back = self.hidden_at.is_some_and(|at| {
            (s.cursor.0 - at.0).hypot(s.cursor.1 - at.1) >= RETURN_DIP || s.touched
        });
        if back || s.grabbed || !s.enabled {
            self.hidden_at = None;
            self.keys.clear();
            return;
        }
        if s.keys > 0 && self.clock - self.ctrl_at > CTRL_SEC {
            self.keys
                .extend(std::iter::repeat_n(self.clock, s.keys as usize));
        }
        self.keys.retain(|at| self.clock - at <= TYPING_SEC);
        if self.keys.len() >= TYPING_EVENTS && self.hidden_at.is_none() {
            self.hidden_at = Some(s.cursor);
        }
    }

    fn watch_text(&mut self, dt: f64, s: &Signs) {
        if !s.enabled {
            self.on_text = false;
            self.other_for = 0.0;
            return;
        }
        let Some(now) = s.on_text else {
            return;
        };
        if now == self.on_text {
            self.other_for = 0.0;
            return;
        }
        self.other_for += dt;
        let need = if now { ON_TEXT_SEC } else { OFF_TEXT_SEC };
        if self.other_for >= need {
            self.on_text = now;
            self.other_for = 0.0;
        }
    }

    /// 正在打字，猫隐去并停在原地。
    pub fn is_hidden(&self) -> bool {
        self.hidden_at.is_some()
    }

    /// 比平时多离开光标多远（DIP）。
    pub fn extra_gap(&self) -> f64 {
        if self.on_text { TEXT_GAP_DIP } else { 0.0 }
    }

    /// 整只猫的不透明度，0～1。
    pub fn opacity(&self) -> f64 {
        self.opacity
    }

    /// 正在变淡或变回来，需要勤画。
    pub fn is_fading(&self) -> bool {
        self.opacity != self.goal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    const STILL: Signs = Signs {
        keys: 0,
        ctrl: false,
        on_text: Some(false),
        cursor: (500.0, 300.0),
        touched: false,
        grabbed: false,
        enabled: true,
    };

    fn run(m: &mut Manners, secs: f64, s: Signs) {
        for _ in 0..(secs / DT).round() as u32 {
            m.update(DT, &s);
        }
    }

    /// 敲一下键：按下，80 毫秒后抬起。
    fn tap(m: &mut Manners, s: Signs) {
        for _ in 0..2 {
            m.update(DT, &Signs { keys: 1, ..s });
            run(m, 0.08, s);
        }
    }

    #[test]
    fn typing_hides_it_until_the_mouse_moves() {
        let mut m = Manners::default();
        tap(&mut m, STILL);
        assert!(!m.is_hidden(), "碰一下单个键不算打字");
        tap(&mut m, STILL);
        assert!(m.is_hidden());
        run(&mut m, 0.3, STILL);
        assert_eq!((m.opacity(), m.is_fading()), (HIDDEN, false));

        // 停下来回头看刚打的字，一直不挡；鼠标被碰歪一点也不算。
        run(&mut m, 60.0, STILL);
        let nudged = Signs {
            cursor: (503.0, 302.0),
            ..STILL
        };
        run(&mut m, 5.0, nudged);
        assert!(m.is_hidden());

        let moved = Signs {
            cursor: (510.0, 300.0),
            ..STILL
        };
        run(&mut m, 0.3, moved);
        assert!(!m.is_hidden());
        assert_eq!(m.opacity(), 1.0);
    }

    #[test]
    fn a_click_brings_it_back_and_slow_single_keys_do_not_hide_it() {
        let mut m = Manners::default();
        tap(&mut m, STILL);
        tap(&mut m, STILL);
        m.update(
            DT,
            &Signs {
                touched: true,
                ..STILL
            },
        );
        assert!(!m.is_hidden());
        for _ in 0..5 {
            tap(&mut m, STILL);
            run(&mut m, 1.5, STILL);
            assert!(!m.is_hidden());
        }
    }

    #[test]
    fn shortcuts_and_grabbing_with_ctrl_do_not_count_as_typing() {
        let mut m = Manners::default();
        let ctrl = Signs {
            ctrl: true,
            ..STILL
        };
        for _ in 0..4 {
            tap(&mut m, ctrl);
            // 松开 Ctrl 本身也是一次按键。
            m.update(DT, &Signs { keys: 1, ..STILL });
            run(&mut m, 0.1, STILL);
        }
        assert!(!m.is_hidden());
        tap(&mut m, STILL);
        tap(&mut m, STILL);
        assert!(m.is_hidden());
        m.update(
            DT,
            &Signs {
                grabbed: true,
                ..STILL
            },
        );
        assert!(!m.is_hidden());
    }

    #[test]
    fn on_text_it_steps_back_and_goes_faint() {
        let mut m = Manners::default();
        let text = Signs {
            on_text: Some(true),
            ..STILL
        };
        run(&mut m, 0.1, text);
        run(&mut m, 0.1, STILL);
        assert_eq!(m.extra_gap(), 0.0, "扫过一行字不算");
        run(&mut m, 0.5, text);
        assert_eq!((m.extra_gap(), m.opacity()), (TEXT_GAP_DIP, FAINT));
        // 有的程序打字时把光标藏起来，这时保持原样。
        run(
            &mut m,
            3.0,
            Signs {
                on_text: None,
                ..text
            },
        );
        assert_eq!(m.opacity(), FAINT);
        // 要抓它的时候看得清。
        run(
            &mut m,
            0.4,
            Signs {
                grabbed: true,
                ..text
            },
        );
        assert_eq!(m.opacity(), 1.0);
        run(&mut m, 0.8, STILL);
        assert_eq!((m.extra_gap(), m.opacity()), (0.0, 1.0));
    }

    #[test]
    fn a_cat_placed_by_hand_never_hides() {
        let mut m = Manners::default();
        let free = Signs {
            enabled: false,
            on_text: Some(true),
            ..STILL
        };
        for _ in 0..5 {
            tap(&mut m, free);
        }
        assert_eq!(
            (m.is_hidden(), m.extra_gap(), m.opacity()),
            (false, 0.0, 1.0)
        );
    }
}
