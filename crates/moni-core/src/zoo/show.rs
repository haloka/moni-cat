//! 把对局画出来：别人的动物和名字、弹幕、特效、自己的血和蓝、排行榜、结算。

use std::collections::BTreeMap;

use super::No;
use super::game::{Game, Phase, Seen};
use super::level::{Score, gain, level_of, rank_of, title};
use super::paint::{BLUE, GOLD, INK, Letters, MINT, RED, Rgb, Sheet, WHITE};
use super::rules::{Bullet, MAX_MP, Random, SLOW_SEC, Shot};
use super::view::View;
use super::wire::Flags;
use super::words::fill;
use crate::brain::Frame;
use crate::skin::Skin;
use crate::sprite::{Canvas, Pose};
use crate::stage::{Shot as Picture, Stage};
use crate::text::{Text, text};

/// 房间里的一个人，来自签名名单。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Person {
    pub name: String,
    pub level: u32,
}

pub type People = BTreeMap<No, Person>;

/// 每个人的弹幕颜色，按编号轮着来。
const COLORS: [Rgb; 9] = [
    [255, 79, 154],
    [0, 183, 216],
    [255, 138, 0],
    [122, 77, 255],
    [229, 25, 95],
    [31, 107, 255],
    [212, 168, 0],
    [0, 163, 122],
    [255, 107, 74],
];

const fn color(no: No) -> Rgb {
    COLORS[no as usize % COLORS.len()]
}

/// 特效最多这么多个，多了丢掉最早的。
const MOST_FX: usize = 260;

struct Fx {
    at: (f64, f64),
    speed: (f64, f64),
    t: f64,
    long: f64,
    color: Rgb,
    what: What,
    own: bool,
}

enum What {
    Spark(f64),
    Words(String),
}

struct Actor {
    stage: Stage,
    canvas: Canvas,
    drawn: Option<Pose>,
}

pub struct Show {
    actors: BTreeMap<No, Actor>,
    fx: Vec<Fx>,
    r: Random,
    time: f64,
}

/// 画到哪张画布、字多大。
pub struct Frames<'a, 'b> {
    pub sheet: &'a mut Sheet<'b>,
    /// 画布左上角在屏幕的哪里。
    pub origin: (i32, i32),
    /// 屏幕缩放。
    pub dpi: f32,
    pub letters: &'a mut dyn Letters,
}

impl Frames<'_, '_> {
    fn at(&self, p: (f64, f64)) -> (f32, f32) {
        (
            (p.0 - f64::from(self.origin.0)) as f32,
            (p.1 - f64::from(self.origin.1)) as f32,
        )
    }

    /// 描了边的一行字，中心在 `x`、`y`。`size` 按 DIP。
    fn label(&mut self, text: &str, (x, y): (f32, f32), size: f32, c: Rgb, a: f32) {
        let m = self.letters.mask(text, (size * self.dpi).round() as u32);
        let edge = (1.6 * self.dpi).round() as i32;
        self.sheet.words(&m, x, y, edge, c, a);
    }

    /// 不描边的一行字，`align` 是 0 左、0.5 中、1 右。
    fn line(&mut self, text: &str, (x, y): (f32, f32), size: f32, align: f32, c: Rgb, a: f32) {
        let m = self.letters.mask(text, (size * self.dpi).round() as u32);
        let x = x + m.width as f32 * (0.5 - align);
        self.sheet.words(&m, x, y, 0, c, a);
    }
}

pub const BOARD_WIDTH: f32 = 232.0;
const ROW: f32 = 23.0;
const HEAD: f32 = 34.0;

impl Default for Show {
    fn default() -> Self {
        Self {
            actors: BTreeMap::new(),
            fx: Vec::new(),
            r: Random::new(7),
            time: 0.0,
        }
    }
}

impl Show {
    /// 还有东西在动，要勤画。
    pub fn is_busy(&self, g: &Game) -> bool {
        !self.fx.is_empty() || !g.bullets.is_empty() || !g.fish.is_empty() || !g.peers.is_empty()
    }

    fn name<'a>(people: &'a People, no: No, t: &'a Text) -> &'a str {
        if no == 0 {
            t.zoo.me
        } else {
            people.get(&no).map_or("?", |p| p.name.as_str())
        }
    }

    fn sparks(&mut self, at: (f64, f64), n: u32, c: Rgb, own: bool) {
        for _ in 0..n {
            let (a, v) = (self.r.roll() * 7.0, 80.0 + self.r.roll() * 260.0);
            self.fx.push(Fx {
                at,
                speed: (a.cos() * v, a.sin() * v),
                t: 0.0,
                long: 0.35 + self.r.roll() * 0.25,
                color: c,
                what: What::Spark(5.0 + self.r.roll() * 6.0),
                own,
            });
        }
    }

    /// `up` 是往上飘多快，`long` 是留多久。
    fn say(&mut self, at: (f64, f64), text: String, (up, long): (f64, f64), color: Rgb, own: bool) {
        self.fx.push(Fx {
            at,
            speed: (0.0, -up),
            t: 0.0,
            long,
            color,
            what: What::Words(text),
            own,
        });
    }

    /// 刚发生的事变成特效。
    fn react(&mut self, g: &mut Game, people: &People) {
        const PINK: Rgb = [255, 143, 184];
        let t = text();
        for seen in std::mem::take(&mut g.seen) {
            match seen {
                Seen::Hit { who, at, n } => {
                    let own = who == 0;
                    let side = (self.r.roll() - 0.5) * 30.0;
                    let c = if own { PINK } else { WHITE };
                    self.say(
                        (at.0 + side, at.1 - 50.0),
                        format!("-{n}"),
                        (70.0, 0.8),
                        c,
                        own,
                    );
                    self.sparks(at, 5, GOLD, own);
                }
                Seen::Ram { at } => {
                    self.say(
                        (at.0, at.1 - 30.0),
                        t.zoo.boom.into(),
                        (30.0, 0.6),
                        GOLD,
                        false,
                    );
                    self.sparks(at, 12, COLORS[0], false);
                }
                Seen::Bump { at } => self.sparks(at, 3, WHITE, false),
                Seen::Down { who, by, at } => {
                    let parts = [
                        ("a", Self::name(people, by, t)),
                        ("b", Self::name(people, who, t)),
                    ];
                    let line = fill(t.zoo.downed, &parts);
                    self.say((at.0, at.1 - 90.0), line, (22.0, 1.8), WHITE, who == 0);
                    self.sparks(at, 18, GOLD, who == 0);
                }
                Seen::Eat { who, at } => {
                    self.say(
                        (at.0, at.1 - 40.0),
                        "+20".into(),
                        (50.0, 0.9),
                        MINT,
                        who == 0,
                    );
                    self.sparks(at, 6, MINT, who == 0);
                }
                Seen::Begin | Seen::End => {}
            }
        }
        let over = self.fx.len().saturating_sub(MOST_FX);
        self.fx.drain(..over);
    }

    /// 画一帧。自己的猫不在这里画，只画它的血、蓝和蓄力。
    pub fn draw(&mut self, dt: f64, g: &mut Game, view: View, people: &People, f: &mut Frames) {
        self.time += dt;
        self.react(g, people);
        for (_, at) in &g.fish {
            let (x, y) = f.at(view.other(*at));
            let bob = ((self.time * 4.0 + at.0).sin() * 3.0) as f32;
            f.sheet.fish(x, y + bob, (view.size() * 31.0) as f32);
        }
        self.animals(dt, g, view, people, f);
        for b in &g.bullets {
            let skin = if b.by == g.me.no {
                g.me.skin
            } else {
                g.peers.get(&b.by).map_or(0, |p| p.state.skin)
            };
            self.bullet(b, skin, view, f);
        }
        if g.me.fight {
            self.own(g, view, f);
        }
        self.effects(dt, view, f);
        self.clock(g, f);
    }

    fn animals(&mut self, dt: f64, g: &Game, view: View, people: &People, f: &mut Frames) {
        self.actors.retain(|no, _| g.peers.contains_key(no));
        let size = view.other_px(g.me.fight);
        let mut order: Vec<_> = g.peers.iter().collect();
        order.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        for (&no, p) in order {
            let s = &p.state;
            let skin = Skin::from_code(u32::from(s.skin)).unwrap_or_default();
            let index = usize::from(s.frame);
            let frame = Frame::from_index(index)
                .filter(|_| index < skin.count())
                .unwrap_or_default();
            let picture = Picture::new(frame, !s.flags.has(Flags::LEFT));
            let actor = self.actors.entry(no).or_insert_with(|| Actor {
                stage: Stage::new(picture),
                canvas: Canvas::default(),
                drawn: None,
            });
            actor
                .stage
                .update(dt, picture, (0.0, 0.0), s.flags.has(Flags::STUN));
            let pose = Pose::new(skin, size, &actor.stage, s.lift, 0.0, None);
            if actor.drawn != Some(pose) {
                actor.drawn = actor.canvas.draw(pose).is_ok().then_some(pose);
            }
            let (x, y) = f.at(view.other((p.x, p.y)));
            let anchor = Canvas::body_center(size);
            let side = actor.canvas.side as i32;
            let blink = if s.flags.has(Flags::SAFE) {
                0.5 + 0.3 * (self.time * 18.0).sin() as f32
            } else {
                1.0
            };
            let corner = (x.round() as i32 - anchor.0, y.round() as i32 - anchor.1);
            f.sheet
                .picture(&actor.canvas.bgra, side, corner.0, corner.1, blink);
            let tall = size as f32;
            if p.is_out() {
                self.dizzy(x, y, tall, f);
            }
            if s.flags.has(Flags::CHARGE) {
                let k = ((self.time * 6.0).sin() * 0.2 + 0.6) as f32;
                f.sheet
                    .ring((x, y), tall * 0.72, 3.0 * f.dpi, 1.0, color(no), k);
            }
            let top = y - tall * 0.62;
            let bar = p.fights() && g.me.fight;
            let up = if bar { 12.0 * f.dpi } else { 4.0 * f.dpi };
            let person = people.get(&no);
            let name = person.map_or("?", |p| p.name.as_str());
            // 名字的颜色跟着称号走。
            let tint = NAME_TINTS[person.map_or(0, |p| rank_of(p.level))];
            f.label(name, (x, top - up), 13.0, tint, 1.0);
            if bar {
                let part = f32::from(s.hp) / f32::from(g.rules.hp.max(1));
                f.sheet
                    .bar(x, top - 2.0 * f.dpi, 44.0 * f.dpi, 5.0 * f.dpi, part, RED);
            }
            if no == g.crown {
                f.sheet.crown(x, top - up - 9.0 * f.dpi, 18.0 * f.dpi);
            }
        }
    }

    fn dizzy(&self, x: f32, y: f32, tall: f32, f: &mut Frames) {
        for i in 0..3 {
            let a = (self.time * 4.0) as f32 + i as f32 * 2.1;
            let (sx, sy) = (
                x + a.cos() * tall * 0.36,
                y - tall * 0.12 + a.sin() * tall * 0.1,
            );
            f.sheet.star(sx, sy, (tall * 0.09).max(4.0), a, GOLD, 1.0);
        }
    }

    fn bullet(&self, b: &Bullet, skin: u8, view: View, f: &mut Frames) {
        let (x, y) = f.at(view.other((b.x, b.y)));
        let r = (b.shot.radius() * view.size() * 1.25) as f32;
        let a = (b.left * 4.0).min(1.0) as f32;
        let c = color(b.by);
        if skin == Skin::Cat as u8 {
            // 毛线球。
            f.sheet.disc(x, y, r + 1.2, INK, a);
            f.sheet.disc(x, y, r, c, a);
            let turn = (b.angle / std::f64::consts::TAU + self.time * 1.4) as f32;
            for (k, from) in [(0.35, 0.0), (0.72, 0.45)] {
                let line = (r * k, (r * 0.14).max(1.0));
                f.sheet
                    .arc((x, y), line, (turn + from, 0.42), WHITE, a * 0.8);
            }
        } else {
            // 泡泡。
            f.sheet.disc(x, y, r, c, a * 0.5);
            f.sheet.ring((x, y), r, 2.0, 1.0, WHITE, a);
            f.sheet.disc(x - r * 0.35, y - r * 0.35, r * 0.25, WHITE, a);
        }
    }

    fn own(&self, g: &Game, view: View, f: &mut Frames) {
        let m = &g.me;
        let (x, y) = f.at(view.own((m.x, m.y)));
        let tall = view.own_px() as f32;
        let top = y - tall * 0.62;
        let (w, h) = (52.0 * f.dpi, 5.0 * f.dpi);
        let hp = (m.hp / f64::from(g.rules.hp)) as f32;
        f.sheet.bar(x, top - 12.0 * f.dpi, w, h, hp, RED);
        f.sheet
            .bar(x, top - 3.0 * f.dpi, w, h, (m.mp / MAX_MP) as f32, BLUE);
        if g.crown == m.no {
            f.sheet.crown(x, top - 17.0 * f.dpi, 18.0 * f.dpi);
        }
        if m.out > 0.0 {
            self.dizzy(x, y, tall, f);
        }
        let Some(held) = m.held.filter(|h| *h >= SLOW_SEC) else {
            return;
        };
        let shot = g.rules.shot(held, m.mp);
        let ring = shot == Some(Shot::Ring);
        let (r, wide) = (tall * 0.72, 5.0 * f.dpi);
        f.sheet.ring((x, y), r, wide, 1.0, INK, 0.4);
        let c = if ring { COLORS[0] } else { WHITE };
        f.sheet.ring((x, y), r, wide, held.min(1.0) as f32, c, 1.0);
        let t = text();
        let word = shot.map_or(t.zoo.low_mp, |s| t.zoo.shots[s as usize]);
        f.label(word, (x, y + tall * 0.95), 14.0, WHITE, 1.0);
    }

    fn effects(&mut self, dt: f64, view: View, f: &mut Frames) {
        self.fx.retain_mut(|e| {
            e.t += dt;
            e.at.0 += e.speed.0 * dt;
            e.at.1 += e.speed.1 * dt;
            e.t < e.long
        });
        for e in &self.fx {
            let at = if e.own {
                view.own(e.at)
            } else {
                view.other(e.at)
            };
            let (x, y) = f.at(at);
            let a = (((1.0 - e.t / e.long) * 2.0) as f32).min(1.0);
            match &e.what {
                What::Spark(r) => {
                    let r = (r * view.size() * 1.3) as f32;
                    f.sheet.star(x, y, r, (e.t * 8.0) as f32, e.color, a);
                }
                What::Words(text) => {
                    f.label(text, (x, y), 15.0, e.color, a);
                }
            }
        }
    }

    /// 正上方：倒数和剩下的时间。
    fn clock(&self, g: &Game, f: &mut Frames) {
        let Some(left) = g.clock() else {
            return;
        };
        let (t, secs) = (text(), left.ceil() as u32);
        let (line, c) = if g.is_match_on() {
            let time = format!("{}:{:02}", secs / 60, secs % 60);
            let c = if secs <= 10 { [255, 143, 184] } else { GOLD };
            (fill(t.zoo.left, &[("a", &time)]), c)
        } else {
            (fill(t.zoo.soon, &[("n", &secs.to_string())]), WHITE)
        };
        let x = f.sheet.width as f32 / 2.0;
        f.label(&line, (x, 26.0 * f.dpi), 17.0, c, 1.0);
    }

    // ---- 右上角的排行榜 ----

    /// 排行榜多大（像素）。
    pub fn board_size(g: &Game, dpi: f32) -> (i32, i32) {
        let rows = g.peers.len() as f32 + 1.0;
        (
            (BOARD_WIDTH * dpi).ceil() as i32,
            ((HEAD + rows * ROW + 6.0) * dpi).ceil() as i32,
        )
    }

    pub fn board(g: &Game, people: &People, my_level: u32, f: &mut Frames) {
        let (t, k) = (text(), f.dpi);
        let (w, h) = (f.sheet.width as f32, f.sheet.height as f32);
        f.sheet.round([0.0, 0.0, w, h], 10.0 * k, INK, 0.85);
        f.line(t.zoo.kos, (w - 12.0 * k, 17.0 * k), 13.0, 1.0, GOLD, 1.0);
        f.line(t.zoo.zoo, (12.0 * k, 17.0 * k), 13.0, 0.0, GOLD, 1.0);
        for (i, row) in rows(g, people, my_level).iter().enumerate() {
            let y = (HEAD + i as f32 * ROW + 8.0) * k;
            if row.no == g.me.no {
                f.sheet
                    .round([0.0, y - 11.0 * k, w, y + 11.0 * k], 0.0, WHITE, 0.15);
            }
            let a = if row.fights { 1.0 } else { 0.6 };
            let level = row.level.to_string();
            f.line(&level, (30.0 * k, y), 13.0, 1.0, GOLD, 1.0);
            f.line(&row.name, (38.0 * k, y), 13.0, 0.0, WHITE, a);
            if row.no == g.crown {
                f.sheet.crown(112.0 * k, y + 4.0 * k, 11.0 * k);
            }
            let bar = 122.0 * k;
            if row.fights && !row.out {
                let wide = 70.0 * k;
                f.sheet.round(
                    [bar, y - 3.0 * k, bar + wide, y + 3.0 * k],
                    3.0 * k,
                    WHITE,
                    0.25,
                );
                let part = wide * row.hp.clamp(0.0, 1.0);
                if part > 1.0 {
                    f.sheet.round(
                        [bar, y - 3.0 * k, bar + part, y + 3.0 * k],
                        3.0 * k,
                        COLORS[0],
                        1.0,
                    );
                }
            } else {
                let word = if row.out { t.zoo.out } else { t.zoo.calm };
                f.line(word, (bar, y), 13.0, 0.0, WHITE, a);
            }
            let ko = row.ko.to_string();
            f.line(&ko, (w - 12.0 * k, y), 13.0, 1.0, GOLD, 1.0);
        }
    }

    // ---- 结算 ----

    /// 结算画在正中偏上。没有结算时什么都不画。`before` 是打之前一共多少经验、今天已经有多少。
    pub fn card(g: &Game, people: &People, before: Option<(u32, u32)>, f: &mut Frames) {
        let Phase::Over(_, scores) = &g.phase else {
            return;
        };
        if scores.is_empty() {
            return;
        }
        let (t, k) = (text(), f.dpi);
        let medals = medals(scores);
        let (w, h) = (
            400.0 * k,
            (150.0 + medals.len().div_ceil(2) as f32 * 24.0) * k,
        );
        let (cx, top) = (f.sheet.width as f32 / 2.0, 56.0 * k);
        f.sheet.round(
            [cx - w / 2.0, top, cx + w / 2.0, top + h],
            16.0 * k,
            INK,
            0.92,
        );
        f.line(t.zoo.over, (cx, top + 24.0 * k), 20.0, 0.5, GOLD, 1.0);
        let mine = scores.iter().find(|s| s.no == g.me.no);
        let line = match mine {
            Some(s) => fill(
                t.zoo.place,
                &[
                    ("n", &s.place.to_string()),
                    ("a", &s.ko.to_string()),
                    ("b", &s.out.to_string()),
                ],
            ),
            None => t.zoo.watched.to_owned(),
        };
        f.line(&line, (cx, top + 52.0 * k), 15.0, 0.5, WHITE, 1.0);
        for (i, &(medal, no, _)) in medals.iter().enumerate() {
            let x = cx - w / 2.0 + (24.0 + (i % 2) as f32 * 184.0) * k;
            let y = top + (82.0 + (i / 2) as f32 * 24.0) * k;
            f.line(t.zoo.medals[medal], (x, y), 13.0, 0.0, GOLD, 1.0);
            let own = no == g.me.no;
            let name = if own {
                t.zoo.me
            } else {
                Self::name(people, no, t)
            };
            f.line(
                name,
                (x + 84.0 * k, y),
                13.0,
                0.0,
                if own { MINT } else { WHITE },
                1.0,
            );
        }
        let Some(mine) = mine.filter(|s| s.xp > 0) else {
            return;
        };
        let more = before.map_or(mine.xp, |(_, today)| gain(mine.xp, today));
        let gain = fill(t.zoo.gain, &[("n", &more.to_string())]);
        let y = top + h - 48.0 * k;
        f.line(&gain, (cx, y), 15.0, 0.5, MINT, 1.0);
        let Some((before, _)) = before else {
            return;
        };
        let (lv, have, need) = level_of(before + more);
        let level = fill(t.zoo.level, &[("n", &lv.to_string()), ("a", title(lv, t))]);
        f.line(
            &level,
            (cx - w / 2.0 + 24.0 * k, y + 26.0 * k),
            13.0,
            0.0,
            WHITE,
            1.0,
        );
        let part = if need == 0 {
            1.0
        } else {
            have as f32 / need as f32
        };
        f.sheet
            .bar(cx + 70.0 * k, y + 23.0 * k, 200.0 * k, 6.0 * k, part, GOLD);
    }
}

/// 名字的颜色：幼崽到园长。
const NAME_TINTS: [Rgb; 6] = [
    WHITE,
    [190, 236, 255],
    [180, 255, 190],
    [255, 226, 130],
    [255, 190, 150],
    [255, 170, 225],
];

struct Row {
    no: No,
    name: String,
    level: u32,
    fights: bool,
    out: bool,
    hp: f32,
    ko: u32,
    downs: u32,
}

fn rows(g: &Game, people: &People, my_level: u32) -> Vec<Row> {
    let full = f32::from(g.rules.hp.max(1));
    let mut all = vec![Row {
        no: g.me.no,
        name: text().zoo.me.to_owned(),
        level: my_level,
        fights: g.me.fight,
        out: g.me.out > 0.0,
        hp: g.me.hp as f32 / full,
        ko: g.me.count.ko,
        downs: g.me.count.out,
    }];
    all.extend(g.peers.iter().map(|(no, p)| {
        let who = people.get(no).cloned().unwrap_or_default();
        Row {
            no: *no,
            name: who.name,
            level: who.level,
            fights: p.fights(),
            out: p.is_out(),
            hp: f32::from(p.state.hp) / full,
            ko: p.count.ko,
            downs: p.count.out,
        }
    }));
    all.sort_by_key(|r| (!r.fights, std::cmp::Reverse(r.ko), r.downs, r.no));
    all
}

/// 六块奖牌各给谁：（第几块，谁，多少）。没人够格的不给。
pub fn medals(scores: &[Score]) -> Vec<(usize, No, u32)> {
    let value: [fn(&Score) -> u32; 6] = [
        |s| s.ko,
        |s| s.shot,
        |s| s.ram,
        |s| s.assist,
        |s| s.best,
        |s| s.taken,
    ];
    value
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let best = scores
                .iter()
                .max_by_key(|s| (v(s), std::cmp::Reverse(s.no)))?;
            (v(best) > 0).then(|| (i, best.no, v(best)))
        })
        .collect()
}
