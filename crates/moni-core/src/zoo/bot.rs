//! 假装有人在动鼠标：一个人也能试玩，测试也用它。准头一般，和设计稿样机里的一样。

use super::game::{Fire, Game, Input};
use super::rules::{MAX_MP, Random, Shot};

#[derive(Clone, Copy, Debug)]
enum Plan {
    Walk((f64, f64)),
    Ram { foe: super::No, off: f64 },
    Shoot { foe: super::No, err: f64 },
}

pub struct Bot {
    r: Random,
    plan: Plan,
    until: f64,
    holding: bool,
}

impl Bot {
    pub fn new(seed: u32) -> Self {
        Self {
            r: Random::new(seed),
            plan: Plan::Walk((800.0, 450.0)),
            until: 0.0,
            holding: false,
        }
    }

    /// 这一帧怎么动。
    pub fn play(&mut self, g: &Game) -> Input {
        let mut input = Input {
            fight: true,
            ..Input::default()
        };
        let me = (g.me.x, g.me.y);
        if g.now >= self.until {
            if self.holding {
                self.holding = false;
                input.fire = Fire::Release;
            } else {
                self.choose(g, &mut input);
            }
        }
        let place = |no| g.peers.get(&no).map(|p| (p.x, p.y));
        let toward = |to: (f64, f64)| {
            let (dx, dy) = (to.0 - me.0, to.1 - me.1);
            let d = dx.hypot(dy).max(1.0);
            (dx / d, dy / d)
        };
        input.cursor = match self.plan {
            Plan::Walk(at) => at,
            Plan::Ram { foe, off } => match place(foe) {
                Some(at) => {
                    let (nx, ny) = toward(at);
                    (at.0 + nx * 170.0 - ny * off, at.1 + ny * 170.0 + nx * off)
                }
                None => me,
            },
            Plan::Shoot { foe, err } => match place(foe) {
                Some(at) => {
                    let a = (at.1 - me.1).atan2(at.0 - me.0) + err;
                    (me.0 + a.cos() * 200.0, me.1 + a.sin() * 200.0)
                }
                None => me,
            },
        };
        input
    }

    fn choose(&mut self, g: &Game, input: &mut Input) {
        let far = |p: &super::game::Peer| (p.x - g.me.x).hypot(p.y - g.me.y);
        let mut foes: Vec<_> = g
            .peers
            .iter()
            .filter(|(_, p)| p.fights() && !p.is_out())
            .map(|(no, p)| (*no, far(p)))
            .collect();
        foes.sort_by(|a, b| a.1.total_cmp(&b.1));
        let roll = self.r.roll();
        let hungry = g.me.hp < f64::from(g.rules.hp) * 0.55;
        if let Some((_, at)) = g.fish.first().filter(|_| hungry && roll < 0.5) {
            self.plan = Plan::Walk(*at);
            self.until = g.now + 1.2;
            return;
        }
        let pick = if self.r.roll() < 0.7 {
            0
        } else {
            (self.r.roll() * foes.len() as f64) as usize
        };
        let foe = foes.get(pick).map(|f| f.0);
        match foe {
            Some(foe) if roll >= 0.68 => {
                let ring = g.rules.ring && g.me.mp > g.rules.cost(Shot::Ring).min(MAX_MP) + 2.0;
                let hold = if ring && self.r.roll() < 0.3 {
                    1.1
                } else {
                    0.1
                };
                let err = (self.r.roll() - 0.5) * 0.5;
                self.plan = Plan::Shoot { foe, err };
                self.until = g.now + hold;
                self.holding = true;
                input.fire = Fire::Press;
            }
            Some(foe) if roll >= 0.4 => {
                let off = (self.r.roll() - 0.5) * 150.0;
                self.plan = Plan::Ram { foe, off };
                self.until = g.now + 0.7 + self.r.roll() * 0.5;
            }
            _ => {
                let at = (
                    120.0 + self.r.roll() * 1360.0,
                    120.0 + self.r.roll() * 660.0,
                );
                self.plan = Plan::Walk(at);
                self.until = g.now + 0.7 + self.r.roll() * 1.3;
            }
        }
    }
}
