//! 画面过渡：换动作时插入现成的中间帧，加短促的淡入淡出和一点弹性；眼睛朝光标转。
//!
//! 只影响画面，不影响跟随和动作规则，所以不会让猫反应变慢。

use std::collections::VecDeque;

use crate::anime::Anime;
use crate::brain::{Dir, Frame, View};

/// 眼睛转过去的快慢，以及光标离多远时转到头。
const GAZE_SEC: f64 = 0.07;
const GAZE_FULL_DIP: f64 = 110.0;
/// 弹性：约每秒 3.2 下，很快停住。
const SPRING: f64 = 404.0;
const DAMPING: f64 = 18.0;
const POP_MAX: f64 = 0.12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shot {
    pub frame: Frame,
    /// 朝左。正面和背面的帧没有左右，恒为假。
    pub flip: bool,
}

impl Shot {
    pub fn new(frame: Frame, face_right: bool) -> Self {
        Self {
            frame,
            flip: frame.has_side() && !face_right,
        }
    }

    /// 同一段动作里换帧直接切，不做过渡。
    fn same_clip(self, other: Self) -> bool {
        let clip = |f: Frame| match f {
            Frame::SitBlink(v) => Frame::Sit(v),
            Frame::Run(d, _) => Frame::Run(d, 0),
            Frame::Jump(_) => Frame::Jump(0),
            Frame::LoafBlink => Frame::Loaf,
            Frame::Squat(_) => Frame::Squat(0),
            Frame::Scoot(_) => Frame::Scoot(0),
            Frame::Lick(_) => Frame::Lick(0),
            Frame::Groom(_) => Frame::Groom(0),
            Frame::Trick(what, _) => Frame::Trick(what, 0),
            Frame::Special(_) => Frame::Special(0),
            other => other,
        };
        self.flip == other.flip && clip(self.frame) == clip(other.frame)
    }
}

/// 从一个动作到另一个动作怎么过渡。
struct Bridge {
    /// 中间帧和各自停留的秒数。
    mids: Vec<(Shot, f64)>,
    fade: f64,
    /// 开始时身体伸缩多少，正数拉长，负数压扁。
    pop: f64,
}

fn bridge(from: Shot, to: Shot) -> Bridge {
    let plan = |mids: Vec<(Shot, f64)>, fade, pop| Bridge { mids, fade, pop };
    let toward = |frame: Frame, side: Shot| Shot {
        frame,
        flip: frame.has_side() && side.flip,
    };
    // 压低身子：起跑、刹车、趴下和爬起来都先经过它。
    let crouch = |side: Shot, secs| (toward(Frame::Jump(0), side), secs);
    let resting = |f| {
        matches!(
            f,
            Frame::Loaf | Frame::LoafBlink | Frame::Drowsy | Frame::Sleep
        )
    };
    let view = |f| match f {
        Frame::Sit(v) | Frame::SitBlink(v) => Some(v),
        Frame::Run(..) | Frame::Jump(_) | Frame::Held(_) => None,
        Frame::Squat(_) | Frame::Scoot(_) => None,
        Frame::LookBack | Frame::Innocent => Some(View::Quarter),
        Frame::PatSide(_) | Frame::PatDown(_) | Frame::PatUp(_) => None,
        Frame::Back | Frame::BackQuarter | Frame::Pet(_) | Frame::Belly(_) => None,
        Frame::Lick(_) | Frame::Groom(_) | Frame::Hot(_) | Frame::Full(_) => None,
        Frame::Anime(..) | Frame::Trick(..) | Frame::Special(_) => None,
        Frame::Hunt(_) | Frame::Arch(_) | Frame::Dash(_) | Frame::Trip(_) | Frame::Ball(_) => None,
        f if resting(f) => None,
        // 其余表情都是正脸坐姿。
        _ => Some(View::Front),
    };

    match (from.frame, to.frame) {
        (Frame::Held(_), Frame::Held(_)) => plan(vec![], 0.06, 0.0),
        (_, Frame::Held(_)) => plan(vec![], 0.05, 0.06),
        (Frame::Held(_), _) => plan(vec![], 0.04, -0.08),
        (_, Frame::Surprised) => plan(vec![], 0.05, 0.10),
        (_, Frame::Jump(_)) => plan(vec![], 0.05, 0.0),

        (_, Frame::Lick(_) | Frame::Groom(_)) => plan(vec![], 0.12, -0.03),
        (_, Frame::Trick(..) | Frame::Special(_)) => plan(vec![], 0.12, 0.05),
        // 动漫镜头：换第二张时带一点弹性，像“突然变脸”。
        (Frame::Anime(a, _), Frame::Anime(b, _)) if a == b => match a {
            Anime::Puff => plan(vec![], 0.03, -0.08),
            Anime::Tilt | Anime::Shy => plan(vec![], 0.09, 0.05),
            Anime::Jitome => plan(vec![], 0.05, 0.0),
            _ => plan(vec![], 0.14, 0.0),
        },
        (_, Frame::Anime(Anime::Puff, _)) => plan(vec![], 0.03, 0.12),
        (_, Frame::Anime(..)) => plan(vec![], 0.12, 0.04),
        (Frame::Hot(_), Frame::Hot(2)) => plan(vec![], 0.35, 0.0),
        (Frame::Full(0 | 1), Frame::Full(0 | 1)) => plan(vec![], 0.25, 0.0),
        (_, Frame::Full(3)) => plan(vec![], 0.08, 0.10),
        (_, Frame::Hot(_) | Frame::Full(_)) => plan(vec![], 0.14, 0.0),

        // 陪玩的动作：来得快，去得也快。
        (Frame::Arch(_), Frame::Arch(_)) => plan(vec![], 0.18, 0.0),
        (_, Frame::Arch(_)) => plan(vec![], 0.16, 0.0),
        (Frame::Pet(_), Frame::Pet(_)) | (Frame::Belly(_), Frame::Belly(_)) => {
            plan(vec![], 0.14, 0.0)
        }
        (_, Frame::Pet(_)) => plan(vec![], 0.12, 0.0),
        (_, Frame::Belly(_)) | (Frame::Belly(_), _) => plan(vec![], 0.20, -0.05),
        (Frame::Hunt(0 | 1), Frame::Hunt(0 | 1)) => plan(vec![], 0.05, 0.0),
        (_, Frame::Hunt(2)) => plan(vec![], 0.03, 0.08),
        (_, Frame::Hunt(3)) => plan(vec![], 0.04, -0.09),
        (_, Frame::Trip(2)) => plan(vec![], 0.03, -0.10),
        (_, Frame::Hunt(_) | Frame::Dash(_) | Frame::Trip(_) | Frame::Ball(_)) => {
            plan(vec![], 0.05, 0.0)
        }
        (Frame::Hunt(_) | Frame::Dash(_) | Frame::Ball(_), Frame::Run(..)) => {
            plan(vec![], 0.05, -0.05)
        }

        // 左右掉头：先转过正面。
        (Frame::Run(Dir::Side, _), Frame::Run(Dir::Side, _)) => plan(
            vec![(toward(Frame::Run(Dir::Down, 1), to), 0.06)],
            0.05,
            0.0,
        ),
        (Frame::Run(..), Frame::Run(..)) => plan(vec![], 0.07, 0.0),

        // 起跑。
        (f, Frame::Run(Dir::Side, _)) if resting(f) => plan(vec![crouch(to, 0.10)], 0.07, 0.0),
        (_, Frame::Run(Dir::Side, _)) => plan(vec![crouch(to, 0.07)], 0.05, 0.0),
        (_, Frame::Run(..)) => plan(vec![], 0.07, -0.05),

        // 刹车。
        (Frame::Run(Dir::Side, _), _) => plan(vec![crouch(from, 0.09)], 0.06, -0.04),
        (Frame::Run(Dir::Up, _), _) => {
            // 背对着跑过来的，先转到侧面。
            plan(
                vec![(toward(Frame::Sit(View::Side), to), 0.08)],
                0.07,
                -0.05,
            )
        }
        (Frame::Run(..), _) => plan(vec![], 0.09, -0.05),

        // 蹲下，一屁股坐到地上，回头看。
        (_, Frame::Squat(_)) => plan(vec![crouch(to, 0.10)], 0.08, 0.0),
        (_, Frame::Scoot(_)) => plan(vec![], 0.08, -0.07),
        (Frame::LookBack, Frame::Innocent) => plan(vec![], 0.14, 0.0),

        // 趴下、越睡越沉、爬起来。
        (f, Frame::Drowsy) if resting(f) => plan(vec![], 0.30, 0.0),
        (f, Frame::Sleep) if resting(f) => plan(vec![], 0.45, 0.0),
        (_, f) if resting(f) => plan(vec![crouch(to, 0.12)], 0.12, 0.0),
        (f, _) if resting(f) => plan(vec![crouch(from, 0.10)], 0.10, 0.0),

        (a, b) => match (view(a), view(b)) {
            // 坐着左右转身，先看正面。
            (Some(x), Some(y)) if x != View::Front && y != View::Front && from.flip != to.flip => {
                plan(vec![(toward(Frame::Sit(View::Front), to), 0.08)], 0.07, 0.0)
            }
            // 正脸和正侧面之间，经过侧前。
            (Some(View::Side), Some(View::Front)) => plan(
                vec![(toward(Frame::Sit(View::Quarter), from), 0.07)],
                0.07,
                0.0,
            ),
            (Some(View::Front), Some(View::Side)) => plan(
                vec![(toward(Frame::Sit(View::Quarter), to), 0.07)],
                0.07,
                0.0,
            ),
            _ => plan(vec![], 0.09, 0.0),
        },
    }
}

pub struct Stage {
    goal: Shot,
    now: Shot,
    mids: VecDeque<(Shot, f64)>,
    hold: f64,
    from: Option<Shot>,
    fade: f64,
    fade_len: f64,
    pop: f64,
    pop_speed: f64,
    /// 眼睛偏向，横竖各在 -1～1，屏幕方向。
    pub gaze: (f64, f64),
    gaze_moving: bool,
}

impl Stage {
    pub fn new(first: Shot) -> Self {
        Self {
            goal: first,
            now: first,
            mids: VecDeque::new(),
            hold: 0.0,
            from: None,
            fade: 0.0,
            fade_len: 0.0,
            pop: 0.0,
            pop_speed: 0.0,
            gaze: (0.0, 0.0),
            gaze_moving: false,
        }
    }

    /// `look` 是光标相对眼睛的位置（DIP）；`snap` 为真时直接切画面，不过渡。
    pub fn update(&mut self, dt: f64, goal: Shot, look: (f64, f64), snap: bool) {
        let before = std::mem::replace(&mut self.goal, goal);
        if snap {
            self.now = goal;
            self.from = None;
            self.mids.clear();
            self.hold = 0.0;
        } else if !before.same_clip(goal) {
            let plan = bridge(self.now, goal);
            self.mids = plan.mids.into();
            self.hold = 0.0;
            self.fade_len = plan.fade;
            if plan.pop != 0.0 {
                self.pop = plan.pop;
                self.pop_speed = 0.0;
            }
        }

        self.fade += dt;
        if self.fade >= self.fade_len {
            self.from = None;
        }

        self.hold -= dt;
        let next = if self.hold > 0.0 {
            self.now
        } else if let Some((shot, secs)) = self.mids.pop_front() {
            self.hold = secs;
            shot
        } else {
            goal
        };
        if next != self.now {
            if !self.now.same_clip(next) {
                self.from = Some(self.now);
                self.fade = 0.0;
            }
            self.now = next;
        }

        // 分小步算，掉帧时弹簧也不会发散。
        let steps = (dt / 0.004).ceil().max(1.0);
        for _ in 0..steps as u32 {
            let h = dt / steps;
            self.pop_speed -= (SPRING * self.pop + DAMPING * self.pop_speed) * h;
            self.pop += self.pop_speed * h;
        }
        if self.pop.abs() < 0.002 && self.pop_speed.abs() < 0.05 {
            self.pop = 0.0;
            self.pop_speed = 0.0;
        }

        let far = look.0.hypot(look.1);
        let pull = if far > 1.0 {
            (far / GAZE_FULL_DIP).min(1.0) / far
        } else {
            0.0
        };
        let want = (look.0 * pull, look.1 * pull);
        let k = 1.0 - (-dt / GAZE_SEC).exp();
        self.gaze.0 += (want.0 - self.gaze.0) * k;
        self.gaze.1 += (want.1 - self.gaze.1) * k;
        self.gaze_moving = (want.0 - self.gaze.0).hypot(want.1 - self.gaze.1) > 0.04;
    }

    pub fn shot(&self) -> Shot {
        self.now
    }

    /// 正在淡出的上一个画面，以及新画面已经占多少（0～1）。
    pub fn fading(&self) -> Option<(Shot, f64)> {
        self.from
            .map(|s| (s, (self.fade / self.fade_len.max(1e-6)).clamp(0.0, 1.0)))
    }

    /// 身体伸缩的比例。
    pub fn stretch(&self) -> f64 {
        self.pop.clamp(-POP_MAX, POP_MAX)
    }

    /// 画面还在动，需要跟着屏幕刷新率画。
    pub fn is_busy(&self) -> bool {
        let eyes = self.gaze_moving && self.now.frame.eyes().is_some();
        self.from.is_some() || !self.mids.is_empty() || self.hold > 0.0 || self.pop != 0.0 || eyes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::all_frames;

    const DT: f64 = 1.0 / 144.0;

    fn shots() -> Vec<Shot> {
        all_frames()
            .into_iter()
            .flat_map(|f| [Shot::new(f, true), Shot::new(f, false)])
            .collect()
    }

    /// 从 `a` 切到 `b`，返回依次显示过的画面和显示出 `b` 用了多久。
    fn play(a: Shot, b: Shot) -> (Vec<Shot>, f64, Stage) {
        let mut s = Stage::new(a);
        let mut seen = vec![a];
        let mut reached = f64::INFINITY;
        for i in 0..(1.2 / DT) as u32 {
            s.update(DT, b, (0.0, 0.0), false);
            if seen.last() != Some(&s.shot()) {
                seen.push(s.shot());
            }
            if s.shot() == b {
                reached = reached.min(f64::from(i) * DT);
            }
        }
        (seen, reached, s)
    }

    #[test]
    fn every_change_reaches_its_goal_quickly_and_then_settles() {
        for a in shots() {
            for b in shots() {
                let (_, reached, s) = play(a, b);
                assert!(reached <= 0.14, "{a:?} -> {b:?}: {reached:.3}");
                assert_eq!(s.shot(), b);
                assert!(!s.is_busy(), "{a:?} -> {b:?} 停不下来");
            }
        }
    }

    #[test]
    fn turning_round_passes_through_the_front() {
        let sit = |v, right| Shot::new(Frame::Sit(v), right);
        let (seen, ..) = play(sit(View::Quarter, true), sit(View::Quarter, false));
        assert!(seen.contains(&sit(View::Front, true)), "{seen:?}");
        let (seen, ..) = play(sit(View::Side, true), sit(View::Front, true));
        assert!(seen.contains(&sit(View::Quarter, true)), "{seen:?}");

        let run = |right| Shot::new(Frame::Run(Dir::Side, 2), right);
        let (seen, ..) = play(run(true), run(false));
        assert!(
            matches!(seen[1].frame, Frame::Run(Dir::Down, _)),
            "{seen:?}"
        );
    }

    #[test]
    fn running_starts_and_ends_with_a_crouch_facing_the_right_way() {
        for right in [true, false] {
            let sit = Shot::new(Frame::Sit(View::Quarter), right);
            let run = Shot::new(Frame::Run(Dir::Side, 0), right);
            let crouch = Shot::new(Frame::Jump(0), right);
            assert_eq!(play(sit, run).0, [sit, crouch, run]);
            assert_eq!(play(run, sit).0, [run, crouch, sit]);
        }
    }

    #[test]
    fn frames_of_one_clip_cut_without_fading() {
        let mut s = Stage::new(Shot::new(Frame::Run(Dir::Side, 0), true));
        for i in 0..60u8 {
            s.update(
                DT,
                Shot::new(Frame::Run(Dir::Side, i % 7), true),
                (0.0, 0.0),
                false,
            );
            assert!(s.fading().is_none());
            assert_eq!(s.shot().frame, Frame::Run(Dir::Side, i % 7));
        }
        let sit = Shot::new(Frame::Sit(View::Side), true);
        let mut s = Stage::new(sit);
        s.update(
            DT,
            Shot::new(Frame::SitBlink(View::Side), true),
            (0.0, 0.0),
            false,
        );
        assert!(s.fading().is_none());
        assert_eq!(s.shot().frame, Frame::SitBlink(View::Side));
    }

    #[test]
    fn snapping_shows_the_goal_at_once_and_drops_what_was_pending() {
        let all = shots();
        let mut s = Stage::new(all[0]);
        for i in 0..400 {
            let goal = all[(i * 37) % all.len()];
            s.update(DT, goal, (0.0, 0.0), i % 3 != 0);
            if i % 3 != 0 {
                assert_eq!(s.shot(), goal);
                assert!(s.fading().is_none());
            }
        }
    }

    #[test]
    fn changing_its_mind_halfway_still_ends_at_the_last_goal() {
        let all = shots();
        let mut s = Stage::new(all[0]);
        let mut n = 7usize;
        for _ in 0..4000 {
            n = (n * 31 + 17) % 9973;
            s.update(DT, all[n % all.len()], (0.0, 0.0), false);
            assert!(s.stretch().abs() <= POP_MAX);
        }
        for _ in 0..200 {
            s.update(DT, all[3], (0.0, 0.0), false);
        }
        assert_eq!(s.shot(), all[3]);
        assert!(!s.is_busy());
    }

    #[test]
    fn eyes_follow_the_cursor_and_come_to_rest() {
        let mut s = Stage::new(Shot::new(Frame::Sit(View::Front), true));
        for (look, want) in [
            ((400.0, 0.0), (1.0, 0.0)),
            ((-400.0, 0.0), (-1.0, 0.0)),
            ((0.0, -55.0), (0.0, -0.5)),
            ((0.0, 0.0), (0.0, 0.0)),
        ] {
            for _ in 0..90 {
                s.update(DT, s.goal, look, false);
            }
            assert!(
                (s.gaze.0 - want.0).hypot(s.gaze.1 - want.1) < 0.05,
                "{look:?} {:?}",
                s.gaze
            );
            assert!(!s.is_busy());
        }
    }
}
