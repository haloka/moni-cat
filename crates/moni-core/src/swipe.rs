//! 左右滑卡片：跟着手走，滑够了飞出去，不够就弹回来。只算不碰窗口。

/// 挪多远才看得出是横着还是竖着。
const SLOP: f64 = 8.0;
/// 滑多远松手才算数。
const NEED: f64 = 100.0;
/// 飞多远就整个滑出窗口了，以及飞多快。
const GONE: f64 = 350.0;
const FLY_SPEED: f64 = 1800.0;
/// 弹回来的快慢，越大越快。
const BACK_RATE: f64 = 16.0;
/// 提示的晃动：等卡片站稳再开始，先右后左各一下，晃多远、多久。
const NUDGE_WAIT: f64 = 0.6;
const NUDGE_SECS: f64 = 1.8;
const NUDGE_FAR: f64 = 45.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum State {
    #[default]
    Rest,
    /// 按下了，还看不出往哪滑。
    Undecided,
    Drag,
    /// 真为往右。
    Fly(bool),
    Back,
    /// 自己左右晃一下，告诉用户可以滑。
    Nudge,
}

#[derive(Debug, Default)]
pub struct Swipe {
    state: State,
    x: f64,
    y: f64,
    /// 晃了多久。
    t: f64,
}

impl Swipe {
    pub fn press(&mut self) {
        // 正在飞出去的不能再抓住。
        if !matches!(self.state, State::Fly(_)) {
            *self = Self {
                state: State::Undecided,
                ..Self::default()
            };
        }
    }

    /// 自己晃一下当提示；用户一碰就停。
    pub fn nudge(&mut self) {
        if self.state == State::Rest {
            self.state = State::Nudge;
        }
    }

    pub fn pull(&mut self, dx: f64, dy: f64) {
        match self.state {
            State::Undecided => {
                self.x += dx;
                self.y += dy;
                if self.x.abs().max(self.y.abs()) >= SLOP {
                    if self.x.abs() > self.y.abs() * 1.2 {
                        self.state = State::Drag;
                    } else {
                        // 竖着滑的不管，直到下次按下。
                        *self = Self::default();
                    }
                }
            }
            State::Drag => self.x += dx,
            State::Rest | State::Fly(_) | State::Back | State::Nudge => {}
        }
    }

    pub fn release(&mut self) {
        match self.state {
            State::Undecided => *self = Self::default(),
            State::Drag if self.x.abs() >= NEED => self.state = State::Fly(self.x > 0.0),
            State::Drag => self.state = State::Back,
            State::Rest | State::Fly(_) | State::Back | State::Nudge => {}
        }
    }

    /// 手势被系统打断：当作没滑。
    pub fn cancel(&mut self) {
        if self.state == State::Drag {
            self.state = State::Back;
        } else {
            self.release();
        }
    }

    /// 每帧叫一次。飞出去了返回往哪边，真为右。
    pub fn update(&mut self, dt: f64) -> Option<bool> {
        match self.state {
            State::Fly(right) => {
                self.x += if right { FLY_SPEED } else { -FLY_SPEED } * dt;
                if self.x.abs() >= GONE {
                    *self = Self::default();
                    return Some(right);
                }
            }
            State::Back => {
                self.x *= (-dt * BACK_RATE).exp();
                if self.x.abs() < 0.5 {
                    *self = Self::default();
                }
            }
            State::Nudge => {
                self.t += dt;
                let t = (self.t - NUDGE_WAIT) / NUDGE_SECS;
                self.x = NUDGE_FAR * (t.max(0.0) * std::f64::consts::TAU).sin();
                if t >= 1.0 {
                    *self = Self::default();
                }
            }
            State::Rest | State::Undecided | State::Drag => {}
        }
        None
    }

    /// 卡片离开了原位。
    pub fn is_moving(&self) -> bool {
        matches!(
            self.state,
            State::Drag | State::Fly(_) | State::Back | State::Nudge
        )
    }

    /// 是用户在滑，不是自己在晃。
    pub fn is_dragged(&self) -> bool {
        self.state == State::Drag
    }

    pub fn x(&self) -> f64 {
        if self.is_moving() { self.x } else { 0.0 }
    }

    /// 离算数还有多远：-1 是左边够了，1 是右边够了。
    pub fn lean(&self) -> f64 {
        (self.x() / NEED).clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide(steps: &[(f64, f64)]) -> Swipe {
        let mut s = Swipe::default();
        s.press();
        for (dx, dy) in steps {
            s.pull(*dx, *dy);
        }
        s
    }

    fn finish(s: &mut Swipe) -> Option<bool> {
        s.release();
        let mut done = None;
        for _ in 0..120 {
            done = done.or(s.update(1.0 / 60.0));
        }
        assert!(!s.is_moving() && s.x() == 0.0);
        done
    }

    #[test]
    fn far_enough_flies_off_and_short_ones_come_back() {
        assert_eq!(finish(&mut slide(&[(20.0, 1.0); 6])), Some(true));
        assert_eq!(finish(&mut slide(&[(-20.0, 1.0); 6])), Some(false));
        assert_eq!(finish(&mut slide(&[(20.0, 1.0); 4])), None);
        // 滑出去又滑回来，反悔了。
        assert_eq!(finish(&mut slide(&[(150.0, 0.0), (-140.0, 0.0)])), None);
        let mut broken = slide(&[(150.0, 0.0)]);
        broken.cancel();
        assert_eq!(finish(&mut broken), None);
    }

    #[test]
    fn the_hint_shows_both_sides_and_never_answers_by_itself() {
        let mut s = Swipe::default();
        s.nudge();
        let (mut left, mut right) = (0.0_f64, 0.0_f64);
        for _ in 0..200 {
            assert_eq!(s.update(1.0 / 60.0), None);
            left = left.min(s.lean());
            right = right.max(s.lean());
        }
        assert!(left < -0.4 && right > 0.4, "{left} {right}");
        assert!(!s.is_moving());
        // 晃到一半用户按住，就听用户的。
        s.nudge();
        s.update(1.0);
        s.press();
        s.pull(150.0, 0.0);
        assert_eq!(finish(&mut s), Some(true));
    }

    #[test]
    fn clicks_and_vertical_scrolls_do_not_move_the_card() {
        assert!(!slide(&[(3.0, 2.0)]).is_moving());
        let mut s = slide(&[(2.0, 12.0), (200.0, 0.0)]);
        assert!(!s.is_moving(), "一开始是竖的，整次都不算");
        assert_eq!(finish(&mut s), None);
        let mut never = Swipe::default();
        never.pull(300.0, 0.0);
        assert_eq!(finish(&mut never), None, "没按下就不算");
    }
}
