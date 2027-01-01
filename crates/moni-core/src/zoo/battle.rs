//! 几台“电脑”在内存里连起来打，看各边是不是算得一样。

use std::collections::BTreeMap;

use super::No;
use super::bot::Bot;
use super::game::{Fire, Game, Input, Out, Phase, Seen};
use super::level::{Slip, results};
use super::rules::{FIELD_H, FIELD_W, Random, Rules};
use super::wire::{Event, State};

enum Sent {
    State(Vec<u8>),
    Event(Vec<u8>),
    Slip([u8; 16], Slip),
}

/// 每条消息晚几帧到；位置会丢，事件不丢也不乱序。
struct Net {
    games: Vec<Game>,
    bots: Vec<Option<Bot>>,
    inputs: Vec<Input>,
    queue: BTreeMap<u64, Vec<(usize, usize, Sent)>>,
    frame: u64,
    delay: u64,
    lose: f64,
    r: Random,
    done: Vec<Option<Vec<Slip>>>,
    seen: Vec<Vec<Seen>>,
}

const DT: f64 = 1.0 / 60.0;

impl Net {
    fn new(n: usize, seed: u32, rules: Rules, delay: u64, lose: f64) -> Self {
        let mut r = Random::new(seed);
        let games = (0..n)
            .map(|i| {
                let at = (150.0 + r.roll() * 1300.0, 150.0 + r.roll() * 600.0);
                Game::new(i as No + 1, 0, rules, at)
            })
            .collect();
        Self {
            games,
            bots: (0..n)
                .map(|i| Some(Bot::new(seed * 31 + i as u32)))
                .collect(),
            inputs: vec![Input::default(); n],
            queue: BTreeMap::new(),
            frame: 0,
            delay,
            lose,
            r,
            done: vec![None; n],
            seen: vec![Vec::new(); n],
        }
    }

    fn send(&mut self, from: usize, out: Out) {
        for to in (0..self.games.len()).filter(|to| *to != from) {
            let sent = match &out {
                Out::State(_) if self.r.roll() < self.lose => continue,
                Out::State(s) => Sent::State(s.encode().to_vec()),
                Out::Event(e) => Sent::Event(e.encode()),
                Out::Slip(start, slip) => Sent::Slip(start.id, slip.clone()),
                Out::Done(..) => continue,
            };
            self.queue
                .entry(self.frame + self.delay)
                .or_default()
                .push((from, to, sent));
        }
        if let Out::Done(_, slips) = out {
            self.done[from] = Some(slips);
        }
    }

    fn step(&mut self) {
        self.frame += 1;
        for (from, to, sent) in self.queue.remove(&self.frame).unwrap_or_default() {
            let (g, no) = (&mut self.games[to], from as No + 1);
            match sent {
                Sent::State(b) => g.state_from(no, State::decode(&b).expect("自己发的")),
                Sent::Event(b) => g.event_from(no, Event::decode(&b).expect("自己发的")),
                Sent::Slip(id, slip) => drop(g.slip(id, slip)),
            }
        }
        for i in 0..self.games.len() {
            let input = match &mut self.bots[i] {
                Some(bot) => bot.play(&self.games[i]),
                None => self.inputs[i],
            };
            let mut out = Vec::new();
            self.games[i].step(DT, &input, &mut out);
            self.seen[i].append(&mut self.games[i].seen);
            for o in out {
                self.send(i, o);
            }
            check(&self.games[i]);
        }
    }

    fn run(&mut self, secs: f64) {
        for _ in 0..(secs / DT) as u32 {
            self.step();
        }
    }
}

fn check(g: &Game) {
    let m = &g.me;
    assert!(
        [m.x, m.y, m.vx, m.vy, m.hp, m.mp]
            .iter()
            .all(|v| v.is_finite())
    );
    assert!((0.0..=FIELD_W).contains(&m.x) && (0.0..=FIELD_H).contains(&m.y));
    assert!((0.0..=f64::from(g.rules.hp)).contains(&m.hp) && (0.0..=100.0).contains(&m.mp));
    assert!(g.bullets.len() <= super::rules::MAX_BULLETS);
    assert!(g.fish.len() <= 2, "{}", g.fish.len());
}

fn short() -> Rules {
    Rules {
        secs: 60,
        ..Rules::default()
    }
}

/// 打一整局，每边算出来的名次、血量都一样，和服务端照单子算的也一样。
#[test]
fn every_computer_ends_a_match_with_the_same_result() {
    let mut kos = 0;
    for (n, delay, lose) in [(2, 1, 0.0), (3, 2, 0.02), (4, 6, 0.1), (8, 3, 0.05)] {
        for seed in 1..=4 {
            let mut net = Net::new(n, seed, short(), delay, lose);
            net.run(1.0);
            let start = net.games[0].start([seed as u8; 16], 1_798_782_167, seed, 3000);
            net.send(0, start.expect("能开局"));
            net.run(3.0 + 60.0 + 4.0);

            let first = match &net.games[0].phase {
                Phase::Over(_, scores) => scores.clone(),
                other => panic!("应该打完了 {other:?}"),
            };
            assert_eq!(first.len(), n);
            kos += first.iter().map(|s| s.ko).sum::<u32>();
            assert_eq!(
                first.iter().map(|s| s.ko).sum::<u32>(),
                first.iter().map(|s| s.out).sum::<u32>()
            );
            for (i, g) in net.games.iter().enumerate() {
                assert!(matches!(&g.phase, Phase::Over(_, s) if *s == first), "{i}");
                let slips = net.done[i].as_ref().expect("交了单子");
                assert_eq!(results(slips, 0), first);
            }
        }
    }
    assert!(kos > 60, "打得不够热闹: {kos}");
}

/// 大家都停手以后，每边看到的血量和各自说的一样。
#[test]
fn health_agrees_everywhere_once_things_are_quiet() {
    for seed in 1..=6 {
        let mut net = Net::new(4, seed, short(), 3, 0.1);
        net.run(25.0);
        net.bots = (0..4).map(|_| None).collect();
        for (input, g) in net.inputs.iter_mut().zip(&net.games) {
            *input = Input {
                cursor: (g.me.x, g.me.y),
                fight: true,
                ..Input::default()
            };
        }
        net.run(4.0);
        for g in &net.games {
            for (no, p) in &g.peers {
                let real = net.games[*no as usize - 1].me.hp;
                let (me, them) = (&net.games[*no as usize - 1].me, &p.state);
                assert!(
                    (f64::from(p.state.hp) - real).abs() <= 4.0,
                    "{seed} {no}: 说 {} 看 {} 躺 {:.2} 打晕 {} 标记 {:b}",
                    real,
                    them.hp,
                    me.out,
                    me.count.out,
                    them.flags.0
                );
                let (x, y) = (
                    net.games[*no as usize - 1].me.x,
                    net.games[*no as usize - 1].me.y,
                );
                assert!((p.x - x).hypot(p.y - y) < 2.0);
            }
        }
        // 血回满以后一点不差。
        net.run(30.0);
        for g in &net.games {
            assert_eq!(g.me.hp, 100.0);
            assert!(g.peers.values().all(|p| p.state.hp == 100));
        }
    }
}

/// 没应战的不掉血，弹幕和冲撞都穿过去；休战、在全屏看视频的也打不到。
#[test]
fn the_peaceful_and_the_absent_are_never_hurt() {
    let mut net = Net::new(4, 5, short(), 2, 0.0);
    for i in [0, 1] {
        net.bots[i] = None;
    }
    let calm = super::game::Calm {
        at: (700.0, 450.0),
        ..Default::default()
    };
    net.inputs[0] = Input {
        calm,
        ..Input::default()
    };
    net.inputs[1] = Input {
        fight: true,
        away: true,
        cursor: (900.0, 450.0),
        ..Input::default()
    };
    net.run(4.0);
    for g in &mut net.games[..2] {
        g.seen.clear();
    }
    net.seen.iter_mut().for_each(Vec::clear);
    net.run(40.0);
    for i in [0, 1] {
        let hit = net.seen[i]
            .iter()
            .any(|s| matches!(s, Seen::Hit { who: 0, .. }));
        assert!(!hit, "{i}");
        assert_eq!(net.games[i].me.hp, 100.0);
    }
    assert!(net.seen[2].iter().any(|s| matches!(s, Seen::Hit { .. })));
}

/// 半路连上的人也进得了这一局；两个人同时开局，最后是同一局。
#[test]
fn latecomers_join_and_two_starts_become_one() {
    let mut net = Net::new(3, 9, short(), 2, 0.0);
    net.run(0.5);
    let a = net.games[0].start([7; 16], 1, 1, 2000).unwrap();
    let b = net.games[1].start([3; 16], 1, 2, 2000).unwrap();
    net.send(0, a);
    net.send(1, b);
    net.run(12.0);
    let id = |g: &Game| match g.current() {
        Some(Event::Start(s)) => (s.id, s.seed),
        other => panic!("{other:?}"),
    };
    assert!(net.games.iter().all(|g| id(g) == ([3; 16], 2)));
    // 正在打的时候再点开局没有用。
    assert!(net.games[2].start([1; 16], 1, 1, 2000).is_none());

    let mut late = Game::new(9, 0, short(), (100.0, 100.0));
    let now = net.games[0].current().unwrap();
    late.event_from(1, Event::decode(&now.encode()).unwrap());
    assert!(late.is_match_on());
    let (x, y) = (late.clock().unwrap(), net.games[0].clock().unwrap());
    assert!((x - y).abs() < 0.05, "{x} {y}");
    let mut out = Vec::new();
    for _ in 0..30 {
        late.step(DT, &Input::default(), &mut out);
    }
    let fish = |g: &Game| g.fish.iter().map(|f| f.0).collect::<Vec<_>>();
    let gone = fish(&late);
    assert!(gone.iter().all(|k| *k >= 1), "早就掉过的不补: {gone:?}");
}

/// 单击马上发弹幕；按住 1 秒放大招；按着时碰了别的键就不发。
#[test]
fn a_tap_fires_a_hold_rings_and_a_shortcut_does_nothing() {
    let run = |held: u32, end: Fire| {
        let mut g = Game::new(1, 0, Rules::default(), (800.0, 450.0));
        let mut out = Vec::new();
        let base = Input {
            fight: true,
            cursor: (1200.0, 450.0),
            ..Input::default()
        };
        g.step(DT, &base, &mut out);
        g.step(
            DT,
            &Input {
                fire: Fire::Press,
                ..base
            },
            &mut out,
        );
        for _ in 0..held {
            g.step(DT, &base, &mut out);
        }
        g.step(DT, &Input { fire: end, ..base }, &mut out);
        g.step(
            DT,
            &Input {
                fire: Fire::Release,
                ..base
            },
            &mut out,
        );
        (g.bullets.len(), 100.0 - g.me.mp)
    };
    let (n, cost) = run(3, Fire::Release);
    assert!(n == 5 && (19.0..=20.0).contains(&cost), "{n} {cost}");
    let (n, cost) = run(63, Fire::Release);
    assert!(n == 24 && (79.0..=80.0).contains(&cost), "{n} {cost}");
    assert_eq!(run(3, Fire::Cancel), (0, 0.0));
}

/// 改过程序的人：蓝用不完、从屏幕另一头发射、乱报自己是谁，都没用。
#[test]
fn impossible_shots_are_ignored() {
    let mut g = Game::new(1, 0, Rules::default(), (800.0, 450.0));
    let mut out = Vec::new();
    let input = Input {
        fight: true,
        cursor: (800.0, 450.0),
        ..Input::default()
    };
    let foe = State {
        x: 300.0,
        y: 450.0,
        flags: super::wire::Flags(super::wire::Flags::FIGHT),
        hp: 100,
        ..State::default()
    };
    g.state_from(2, foe);
    g.step(DT, &input, &mut out);
    let shot = |cast, x| Event::Shot {
        cast,
        shot: super::rules::Shot::Ring,
        x,
        y: 450.0,
        aim: 0.0,
    };
    g.event_from(2, shot(1, 1500.0));
    assert_eq!(g.bullets.len(), 0);
    for cast in 2..40 {
        g.event_from(2, shot(cast, 300.0));
    }
    assert_eq!(g.bullets.len(), 24, "只放得出一次大招");
    g.event_from(5, shot(99, 300.0));
    g.state_from(1, foe);
    assert!(!g.peers.contains_key(&1) && g.bullets.len() == 24);
}

/// 比一比两边差多少：伤害、发射和设计稿的样机在同一个水平。
#[test]
fn a_duel_lasts_about_as_long_as_in_the_design() {
    let mut ends: Vec<f64> = (1..=60)
        .map(|seed| {
            let mut net = Net::new(2, seed, Rules::default(), 1, 0.0);
            let out = |net: &Net| net.games.iter().any(|g| g.me.count.out > 0);
            while !out(&net) && net.frame < 120 * 60 {
                net.step();
            }
            net.frame as f64 * DT
        })
        .collect();
    ends.sort_by(f64::total_cmp);
    let median = ends[ends.len() / 2];
    println!("一对一 {:.0} / {median:.0} / {:.0} 秒", ends[6], ends[54]);
    assert!((18.0..45.0).contains(&median), "{median}");
}

fn foe(x: f64) -> State {
    State {
        x,
        y: 450.0,
        flags: super::wire::Flags(super::wire::Flags::FIGHT),
        hp: 100,
        ..State::default()
    }
}

/// 打过的局、快打完的局、规则对不上的局，都不再打。
#[test]
fn old_short_or_altered_matches_are_not_started() {
    let start = |id, from, rev, rules| {
        Event::Start(super::wire::Start {
            id: [id; 16],
            from,
            unix: 1,
            seed: 1,
            rev,
            rules,
        })
    };
    let idle = Input::default();
    let fresh = || {
        let mut g = Game::new(1, 0, short(), (800.0, 450.0));
        g.set_rules(3, short());
        g.meet(2);
        g
    };
    let run = |g: &mut Game, secs: f64| {
        let mut out = Vec::new();
        for _ in 0..(secs / DT) as u32 {
            g.step(DT, &idle, &mut out);
        }
    };
    let mut g = fresh();
    g.event_from(2, start(9, 1000, 3, short()));
    run(&mut g, 80.0);
    assert!(matches!(g.phase, Phase::Free));
    // 有人睡眠醒来，以为那一局还在。
    g.meet(2);
    g.event_from(2, start(9, -20_000, 3, short()));
    assert!(matches!(g.phase, Phase::Free));
    // 刚连上的人说有一局正在打，可以进；平时说就不信。
    g.event_from(2, start(8, -20_000, 3, short()));
    assert!(g.is_match_on());
    let mut g = fresh();
    run(&mut g, 20.0);
    g.event_from(2, start(7, -20_000, 3, short()));
    g.meet(2);
    g.event_from(2, start(6, -55_000, 3, short()));
    let rough = Rules {
        dmg: 200,
        ..short()
    };
    g.event_from(2, start(5, 1000, 3, rough));
    assert!(matches!(g.phase, Phase::Free));
    // 名单还没更新到这一版的，先信它，打完再照名单来。
    g.event_from(2, start(4, 1000, 4, rough));
    assert!(matches!(g.phase, Phase::Soon(_)) && g.rules.dmg == 200);
    g.set_rules(4, rough);
    g.set_rules(5, Rules::default());
    assert_eq!(g.rules, rough);
    run(&mut g, 70.0);
    assert_eq!(g.rules, Rules::default());
}

/// 画面来得再少，对局也照真实时间结束。
#[test]
fn the_clock_keeps_real_time_however_rarely_it_is_called() {
    let mut g = Game::new(1, 0, short(), (800.0, 450.0));
    let (input, mut out) = (Input::default(), Vec::new());
    g.start([1; 16], 1, 1, 1000);
    for _ in 0..40 {
        g.step(1.0, &input, &mut out);
    }
    assert!((g.now - 40.0).abs() < 0.1, "{}", g.now);
    g.step(3600.0, &input, &mut out);
    g.step(0.1, &input, &mut out);
    assert!(!g.is_match_on());
}

/// 撞了人会回蓝，接着发射不能被当成作弊；自己说自己撞了自己，骗不到蓝。
#[test]
fn honest_shots_after_ramming_count_and_made_up_rams_do_not() {
    let mut shots = [0, 0];
    for seed in 1..=8 {
        let rules = Rules {
            ko: 2,
            mp_regen: 3,
            ..short()
        };
        let mut net = Net::new(2, seed, rules, 2, 0.0);
        net.bots = vec![None, None];
        for step in 0..60 * 60 {
            // 两边都来回冲，蓝一够就点发射。
            for i in 0..2 {
                let (me, foe) = (&net.games[i].me, &net.games[1 - i].me);
                let back = step % 90 < 35;
                let to = if back {
                    2.0 * me.x - foe.x
                } else {
                    foe.x + (foe.x - me.x).signum() * 170.0
                };
                let fire = match (step + i * 7) % 20 {
                    0 if me.mp >= 20.0 => Fire::Press,
                    3 => Fire::Release,
                    _ => Fire::None,
                };
                net.inputs[i] = Input {
                    cursor: (to, foe.y),
                    fight: true,
                    fire,
                    ..Input::default()
                };
            }
            net.step();
        }
        shots[0] += net.games.iter().map(Game::casts).sum::<u32>();
        shots[1] += net.games.iter().map(|g| g.refused).sum::<u32>();
    }
    println!("发射 {} 次，没认 {} 次", shots[0], shots[1]);
    assert!(shots[0] > 200 && shots[1] * 100 <= shots[0], "{shots:?}");

    let mut g = Game::new(1, 0, Rules::default(), (800.0, 450.0));
    let mut out = Vec::new();
    g.state_from(2, foe(300.0));
    g.step(DT, &Input::default(), &mut out);
    for cast in 1..30 {
        g.event_from(
            2,
            Event::Hit {
                by: 2,
                with: super::level::With::Ram,
                cast: 0,
                index: 0,
                dmg: 1,
                hp: 99,
            },
        );
        g.event_from(
            2,
            Event::Shot {
                cast,
                shot: super::rules::Shot::Ring,
                x: 300.0,
                y: 450.0,
                aim: 0.0,
            },
        );
    }
    assert_eq!(g.bullets.len(), 24);
}
