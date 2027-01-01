//! 一台电脑上的对局：自己的动物在这里算，别人的动物照收到的画。
//!
//! 挨打的人说了算：弹幕和冲撞碰到我，由我这边扣血，再告诉大家。

use std::collections::{BTreeMap, BTreeSet};

use super::No;
use super::level::{Down, Score, Slip, With, results};
use super::rules::{
    ACCEL, ASSIST, BACK_HP, BACK_MP, BODY, BUMP_MIN, Bullet, CALM_SEC, FISH_HP, FISH_REACH,
    FISH_STAY_SEC, HP_REGEN, MAX_BULLETS, MAX_MP, RAM_GAP_SEC, RAM_MIN, RAM_MP, REST_SEC, Rules,
    SAFE_SEC, SLOW_SEC, SPEED, STOP, Shot, TAP_GAP_SEC, fish, in_field, ram_damage, wrap,
};
use super::wire::{Event, Flags, Start, State};
use crate::brain::{Dir, Frame, View};

const STEP: f64 = 1.0 / 60.0;
/// 动着的时候每秒发 30 次，停着的时候 4 次。
const SEND_SEC: f64 = 1.0 / 30.0;
const SEND_STILL_SEC: f64 = 0.25;
/// 这么久没消息就不再往前推算，再久就当作不见了。
const GUESS_SEC: f64 = 0.15;
const LOST_SEC: f64 = 3.0;
/// 收到的位置和现在画的位置差得不多时，用这么久滑过去。
const SMOOTH_SEC: f64 = 0.05;
const JUMP: f64 = 260.0;
/// 还剩不到这么多就不进别人那一局了。
const LEAST_LEFT_MS: i32 = 10_000;
/// 进行中的局，只在刚连上时告诉对方；平时说有一局早就开始了，不理。
const JUST_MET_SEC: f64 = 10.0;
const MOST_RECENT: usize = 64;
/// 开局倒数。
pub const COUNTDOWN_MS: i32 = 10_000;
/// 打完等别人的单子，结算留在屏幕上多久。
const SETTLE_SEC: f64 = 3.0;
const SHOW_SEC: f64 = 14.0;
/// 别人发射时说的位置，离我看到的最多差这么多。
const SHOT_SLACK: f64 = 300.0;

/// 这一帧的输入。位置都是场地坐标。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub cursor: (f64, f64),
    /// 应战。
    pub fight: bool,
    /// 在全屏看视频、锁屏、开着菜单：不动，也打不到。打字不算，别人会看出来。
    pub away: bool,
    pub fire: Fire,
    /// 和平时自己的猫照平时的样子走，在哪、什么画面。
    pub calm: Calm,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Fire {
    #[default]
    None,
    Press,
    Release,
    /// 按着时又按了别的键：是快捷键，不发射。
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Calm {
    pub at: (f64, f64),
    pub frame: u16,
    pub left: bool,
    pub lift: f64,
}

/// 要告诉别人的。
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    State(State),
    Event(Event),
    /// 一局打完，这是我的单子，签了名发给大家。
    Slip(Start, Slip),
    /// 结果齐了（或者等够了）。
    Done(Start, Vec<Slip>),
}

/// 发生了什么，给画面用。`no` 是 0 表示自己。
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Hit { who: No, at: (f64, f64), n: u16 },
    Ram { at: (f64, f64) },
    Bump { at: (f64, f64) },
    Down { who: No, by: No, at: (f64, f64) },
    Eat { who: No, at: (f64, f64) },
    Begin,
    End,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Count {
    pub ko: u32,
    pub out: u32,
}

/// 自己的动物。
#[derive(Clone, Debug)]
pub struct Me {
    pub no: No,
    pub skin: u8,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    kx: f64,
    ky: f64,
    pub right: bool,
    pub hp: f64,
    pub mp: f64,
    /// 还要躺几秒。
    pub out: f64,
    pub safe: f64,
    pub stun: f64,
    /// 按住多久了。
    pub held: Option<f64>,
    pub fight: bool,
    pub rest: bool,
    lunge: bool,
    run: f64,
    shot_at: f64,
    hurt_at: f64,
    moved_at: f64,
    win_at: f64,
    /// 上次倒下以后，谁打了我多少。
    from: BTreeMap<No, u32>,
    pub count: Count,
}

/// 别人的动物，照收到的画。
#[derive(Clone, Debug)]
pub struct Peer {
    pub state: State,
    /// 现在画在哪。
    pub x: f64,
    pub y: f64,
    heard: f64,
    first: bool,
    budget: f64,
    pub count: Count,
}

impl Me {
    /// 上次发射是什么时候。
    pub fn shot_time(&self) -> f64 {
        self.shot_at
    }
}

impl Peer {
    pub fn fights(&self) -> bool {
        self.state.flags.has(Flags::FIGHT)
    }

    pub fn is_out(&self) -> bool {
        self.state.flags.has(Flags::OUT)
    }

    /// 打得到。
    fn is_target(&self) -> bool {
        let f = self.state.flags;
        self.fights() && !f.has(Flags::OUT) && !f.has(Flags::SAFE) && !f.has(Flags::REST)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// 随便打。
    Free,
    /// 倒数，到这个时刻开局。
    Soon(f64),
    /// 打到这个时刻。
    Running(f64),
    /// 等别人的单子。
    Settling(f64),
    /// 结算留在屏幕上。
    Over(f64, Vec<Score>),
}

/// 挨的一下。
struct Blow {
    by: No,
    with: With,
    cast: u32,
    index: u8,
    base: f64,
}

pub struct Game {
    pub now: f64,
    pub rules: Rules,
    pub me: Me,
    pub peers: BTreeMap<No, Peer>,
    pub bullets: Vec<Bullet>,
    /// 还没被吃掉的小鱼干：第几条、在哪。
    pub fish: Vec<(u32, (f64, f64))>,
    pub phase: Phase,
    /// 戴皇冠的人，没有就是 0。
    pub crown: No,
    start: Option<Start>,
    /// 打过的局。
    recent: Vec<[u8; 16]>,
    /// 名单上写过的规则，新的在后面。
    signed: Vec<(u32, Rules)>,
    /// 什么时候和谁连上的。
    met: BTreeMap<No, f64>,
    /// 谁上次撞谁是什么时候，同一对隔太近的不算。
    rammed: BTreeMap<(No, No), f64>,
    /// 这一局应战过，要交单子。
    joined: bool,
    slip: Slip,
    slips: Vec<Slip>,
    /// 这一局应战过的别人。
    fought: BTreeSet<No>,
    fish_next: u32,
    eaten: Vec<u32>,
    cast: u32,
    hits: BTreeMap<(No, u32), u8>,
    pairs: BTreeMap<No, f64>,
    /// 上次发出去的。
    last: State,
    changed: f64,
    sent: f64,
    left_over: f64,
    /// 有几次发射没有认。
    pub refused: u32,
    pub seen: Vec<Seen>,
}

impl Game {
    pub fn new(no: No, skin: u8, rules: Rules, at: (f64, f64)) -> Self {
        let (x, y) = in_field(at.0, at.1);
        Self {
            now: 0.0,
            rules,
            me: Me {
                no,
                skin,
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                kx: 0.0,
                ky: 0.0,
                right: true,
                hp: f64::from(rules.hp),
                mp: MAX_MP,
                out: 0.0,
                safe: 0.0,
                stun: 0.0,
                held: None,
                fight: false,
                rest: false,
                lunge: false,
                run: 0.0,
                shot_at: -9.0,
                hurt_at: -99.0,
                moved_at: 0.0,
                win_at: -9.0,
                from: BTreeMap::new(),
                count: Count::default(),
            },
            peers: BTreeMap::new(),
            bullets: Vec::new(),
            fish: Vec::new(),
            phase: Phase::Free,
            crown: 0,
            start: None,
            recent: Vec::new(),
            signed: Vec::new(),
            met: BTreeMap::new(),
            rammed: BTreeMap::new(),
            joined: false,
            slip: Slip::default(),
            slips: Vec::new(),
            fought: BTreeSet::new(),
            fish_next: 0,
            eaten: Vec::new(),
            cast: 0,
            hits: BTreeMap::new(),
            pairs: BTreeMap::new(),
            last: State::default(),
            changed: -9.0,
            sent: -9.0,
            left_over: 0.0,
            refused: 0,
            seen: Vec::new(),
        }
    }

    /// 名单上的房间参数。换了也先打完这一局，下一局再用新的。
    pub fn set_rules(&mut self, rev: u32, rules: Rules) {
        if self.signed.last().is_none_or(|(old, _)| rev > *old) {
            self.signed.push((rev, rules));
            let over = self.signed.len().saturating_sub(8);
            self.signed.drain(..over);
        }
        self.use_rules();
    }

    /// 不在对局时，照名单上最新的来。
    fn use_rules(&mut self) {
        let Some(&(_, rules)) = self.signed.last() else {
            return;
        };
        if matches!(self.phase, Phase::Free | Phase::Over(..)) && rules != self.rules {
            let share = self.me.hp / f64::from(self.rules.hp);
            self.rules = rules;
            self.me.hp = (f64::from(rules.hp) * share).round().max(1.0);
        }
    }

    /// 一共发射过几次。
    pub fn casts(&self) -> u32 {
        self.cast
    }

    pub fn is_match_on(&self) -> bool {
        matches!(self.phase, Phase::Running(_))
    }

    /// 离开局、离结束还有几秒。
    pub fn clock(&self) -> Option<f64> {
        match self.phase {
            Phase::Soon(at) | Phase::Running(at) => Some((at - self.now).max(0.0)),
            _ => None,
        }
    }

    /// 开一局。已经在打或者在倒数就不开。
    pub fn start(&mut self, id: [u8; 16], unix: u64, seed: u32, in_ms: i32) -> Option<Out> {
        if !matches!(self.phase, Phase::Free | Phase::Over(..)) {
            return None;
        }
        self.use_rules();
        let rev = self.signed.last().map_or(1, |(rev, _)| *rev);
        let start = Start {
            id,
            from: in_ms,
            unix,
            seed,
            rev,
            rules: self.rules,
        };
        self.take_start(start);
        Some(Out::Event(Event::Start(start)))
    }

    /// 现在这一局，告诉刚连上的人。
    pub fn current(&self) -> Option<Event> {
        let (start, begin) = match self.phase {
            Phase::Soon(at) => (self.start?, at),
            Phase::Running(end) => (self.start?, end - f64::from(self.start?.rules.secs)),
            _ => return None,
        };
        Some(Event::Start(Start {
            from: ((begin - self.now) * 1000.0).round() as i32,
            ..start
        }))
    }

    fn take_start(&mut self, s: Start) {
        // 打过的局不再打一遍：有人睡眠醒来，会以为那一局还在。
        if self.recent.contains(&s.id) {
            return;
        }
        let better = match self.phase {
            Phase::Free | Phase::Over(..) => true,
            // 两个人同时点了开局：都用编号小的那一局。
            Phase::Soon(_) => self.start.is_some_and(|mine| s.id < mine.id),
            _ => false,
        };
        if !better {
            return;
        }
        let begin = self.now + f64::from(s.from) / 1000.0;
        self.rules = s.rules;
        self.start = Some(s);
        self.phase = Phase::Soon(begin);
        self.me.hp = self.me.hp.min(f64::from(s.rules.hp));
        if s.from <= 0 {
            self.begin(begin);
        }
    }

    /// 别人说开局，信不信：规则要和名单上的一样，不能是快打完的，也不能平白说早就开始了。
    fn is_fair_start(&mut self, no: No, s: &Start) -> bool {
        let known = self.signed.iter().find(|(rev, _)| *rev == s.rev);
        let same = known.is_none_or(|(_, rules)| *rules == s.rules);
        let newest = self.signed.last().is_none_or(|(rev, _)| s.rev >= *rev);
        let left = i32::from(s.rules.secs as i16) * 1000 + s.from;
        let met = self
            .met
            .get(&no)
            .is_none_or(|at| self.now - at < JUST_MET_SEC);
        same && (newest || known.is_some()) && left >= LEAST_LEFT_MS && (s.from > 0 || met)
    }

    fn begin(&mut self, begin: f64) {
        self.phase = Phase::Running(begin + f64::from(self.rules.secs));
        if let Some(s) = &self.start {
            self.recent.push(s.id);
            let over = self.recent.len().saturating_sub(MOST_RECENT);
            self.recent.drain(..over);
        }
        self.joined = self.me.fight;
        self.slip = Slip {
            no: self.me.no,
            ..Slip::default()
        };
        self.slips.clear();
        self.fought.clear();
        self.refresh();
        self.me.count = Count::default();
        for p in self.peers.values_mut() {
            p.count = Count::default();
            p.budget = MAX_MP;
        }
        self.seen.push(Seen::Begin);
        // 半路进来的，前面已经掉过的小鱼干不补。
        let gone =
            ((self.now - begin) - super::rules::FISH_FIRST_SEC) / super::rules::FISH_EVERY_SEC;
        self.fish_next = if gone > 0.0 { gone.ceil() as u32 } else { 0 };
    }

    /// 血蓝回满，从头算。
    fn refresh(&mut self) {
        let hp = f64::from(self.rules.hp);
        let m = &mut self.me;
        (m.hp, m.mp, m.out, m.safe, m.stun, m.held) = (hp, MAX_MP, 0.0, 0.0, 0.0, None);
        m.from.clear();
        self.bullets.clear();
        self.fish.clear();
        self.eaten.clear();
        self.hits.clear();
    }

    fn finish(&mut self, out: &mut Vec<Out>) {
        let Some(start) = self.start else {
            return;
        };
        self.seen.push(Seen::End);
        self.phase = Phase::Settling(self.now + SETTLE_SEC);
        self.bullets.clear();
        self.fish.clear();
        if self.joined {
            self.slips.push(self.slip.clone());
            out.push(Out::Slip(start, self.slip.clone()));
        }
    }

    /// 收到别人的单子，签名已经验过。返回是不是这一局要的：不是的不用存。
    pub fn slip(&mut self, id: [u8; 16], slip: Slip) -> bool {
        let ours = self.start.is_some_and(|s| s.id == id);
        let open = matches!(self.phase, Phase::Running(_) | Phase::Settling(_));
        let wanted = ours && open && self.slips.iter().all(|s| s.no != slip.no);
        if wanted {
            self.slips.push(slip);
        }
        wanted
    }

    fn settle(&mut self, out: &mut Vec<Out>) {
        let Some(start) = self.start.take() else {
            self.phase = Phase::Free;
            return;
        };
        let scores = results(&self.slips, self.crown);
        self.refresh();
        self.phase = Phase::Over(self.now + SHOW_SEC, scores);
        for p in self.peers.values_mut() {
            p.budget = MAX_MP;
        }
        self.use_rules();
        out.push(Out::Done(start, std::mem::take(&mut self.slips)));
    }

    /// 这一局应战过、还连着的人都交齐了，就不用再等。
    fn is_settled(&self) -> bool {
        let has = |no: No| self.slips.iter().any(|s| s.no == no);
        (!self.joined || has(self.me.no))
            && self
                .fought
                .iter()
                .all(|no| has(*no) || !self.peers.contains_key(no))
    }

    // ---- 每一帧 ----

    pub fn step(&mut self, dt: f64, input: &Input, out: &mut Vec<Out>) {
        self.fire(input, out);
        // 全屏、锁屏时来得少，睡眠以后隔很久：动作最多补 0.25 秒，时钟照真实时间走。
        let dt = dt.max(0.0);
        self.now += (dt - 0.25).max(0.0);
        self.left_over += dt.min(0.25);
        while self.left_over >= STEP {
            self.left_over -= STEP;
            self.tick(input, out);
        }
        let still = self.me.vx == 0.0 && self.me.vy == 0.0 && self.me.out <= 0.0;
        let still = still && self.me.held.is_none() && self.now - self.me.shot_at > 0.5;
        let calm = !self.me.fight && self.now - self.me.moved_at > 0.3;
        let wait = if (self.me.fight && still) || calm {
            SEND_STILL_SEC
        } else {
            SEND_SEC
        };
        // 倒下、恢复、应战这些一变就马上说，连着说半秒，丢一条也不要紧。
        let next = self.state(input);
        if next.flags != self.last.flags || next.hp.abs_diff(self.last.hp) > 1 {
            self.changed = self.now;
        }
        let wait = if self.now - self.changed < 0.5 {
            SEND_SEC
        } else {
            wait
        };
        if self.now - self.sent >= wait - 1e-6 {
            self.sent = self.now;
            self.last = State {
                seq: self.last.seq.wrapping_add(1),
                ..next
            };
            out.push(Out::State(self.last));
        }
    }

    fn state(&self, input: &Input) -> State {
        let m = &self.me;
        let (frame, left, lift) = if m.fight {
            (self.frame().index() as u16, !m.right, 0.0)
        } else {
            (input.calm.frame, input.calm.left, input.calm.lift)
        };
        let flags = Flags::default()
            .with(Flags::LEFT, left)
            .with(Flags::FIGHT, m.fight)
            .with(Flags::OUT, m.out > 0.0)
            .with(Flags::SAFE, m.safe > 0.0)
            .with(Flags::REST, m.rest)
            .with(Flags::STUN, m.stun > 0.0)
            .with(Flags::CHARGE, m.held.is_some_and(|h| h >= SLOW_SEC));
        State {
            seq: 0,
            x: m.x,
            y: m.y,
            vx: m.vx,
            vy: m.vy,
            frame,
            flags,
            hp: m.hp.round() as u16,
            mp: m.mp.round() as u8,
            skin: m.skin,
            lift,
        }
    }

    /// 应战时自己的猫是什么画面。
    pub fn frame(&self) -> Frame {
        let m = &self.me;
        let since = self.now - m.shot_at;
        let speed = m.vx.hypot(m.vy);
        if m.out > 0.0 {
            Frame::Trip(3)
        } else if m.stun > 0.0 {
            Frame::Trip(1)
        } else if m.held.is_some_and(|h| h >= SLOW_SEC) {
            Frame::Arch(1)
        } else if since < 0.28 {
            Frame::PatSide(u8::from(since >= 0.09))
        } else if m.rest {
            Frame::Sleep
        } else if m.lunge {
            Frame::Hunt(2)
        } else if speed > 40.0 {
            Frame::Run(Dir::Side, ((m.run / 26.0) as u64 % 7) as u8)
        } else if self.now - m.win_at < 1.6 {
            Frame::Happy
        } else {
            Frame::Sit(View::Quarter)
        }
    }

    fn can_act(&self) -> bool {
        self.me.fight && self.me.out <= 0.0 && self.me.stun <= 0.0
    }

    fn can_be_hurt(&self) -> bool {
        self.me.fight && self.me.out <= 0.0 && self.me.safe <= 0.0 && !self.me.rest
    }

    fn fire(&mut self, input: &Input, out: &mut Vec<Out>) {
        match input.fire {
            Fire::None => {}
            Fire::Cancel => self.me.held = None,
            Fire::Press => {
                let ready = self.now - self.me.shot_at >= TAP_GAP_SEC;
                if self.can_act() && self.me.held.is_none() && ready {
                    self.me.held = Some(0.0);
                    self.me.moved_at = self.now;
                }
            }
            Fire::Release => {
                let Some(held) = self.me.held.take() else {
                    return;
                };
                let Some(shot) = self.rules.shot(held, self.me.mp).filter(|_| self.can_act())
                else {
                    return;
                };
                let m = &mut self.me;
                m.mp -= self.rules.cost(shot);
                m.shot_at = self.now;
                m.safe = 0.0;
                let aim = (input.cursor.1 - m.y).atan2(input.cursor.0 - m.x);
                m.right = aim.cos() >= 0.0;
                self.cast += 1;
                let (no, x, y, cast) = (m.no, m.x, m.y, self.cast);
                // 照传过去的精度算，自己这边和别人那边才是同一批弹。
                let event = Event::Shot {
                    cast,
                    shot,
                    x,
                    y,
                    aim: wrap(aim),
                };
                let event = Event::decode(&event.encode()).unwrap_or(event);
                self.shoot(no, &event);
                out.push(Out::Event(event));
            }
        }
    }

    fn shoot(&mut self, by: No, event: &Event) {
        if let Event::Shot {
            cast,
            shot,
            x,
            y,
            aim,
        } = *event
        {
            let n = self.rules.count(shot);
            self.bullets
                .extend(Bullet::volley(by, cast, shot, n, (x, y), aim));
            let over = self.bullets.len().saturating_sub(MAX_BULLETS);
            self.bullets.drain(..over);
        }
    }

    fn tick(&mut self, input: &Input, out: &mut Vec<Out>) {
        self.now += STEP;
        match self.phase {
            Phase::Soon(at) if self.now >= at => self.begin(at),
            Phase::Running(end) if self.now >= end => self.finish(out),
            Phase::Settling(until) if self.now >= until || self.is_settled() => self.settle(out),
            Phase::Over(until, _) if self.now >= until => self.phase = Phase::Free,
            _ => {}
        }
        self.follow_peers();
        self.change_mode(input);
        if self.me.fight {
            self.joined |= self.is_match_on();
            self.walk(input);
            self.collide(out);
            self.eat(out);
        } else {
            self.stroll(input);
        }
        self.fly(out);
        self.drop_fish();
    }

    fn change_mode(&mut self, input: &Input) {
        if self.me.fight == input.fight {
            return;
        }
        let hp = f64::from(self.rules.hp);
        let on_match = self.is_match_on();
        let m = &mut self.me;
        m.fight = input.fight;
        m.held = None;
        (m.vx, m.vy, m.kx, m.ky) = (0.0, 0.0, 0.0, 0.0);
        m.moved_at = self.now;
        // 对局中退出再进来，血不能回满。
        if !on_match {
            (m.hp, m.mp, m.out) = (hp, MAX_MP, 0.0);
            m.from.clear();
        }
        // 刚进来先缓一下。
        m.safe = if m.fight { SAFE_SEC } else { 0.0 };
    }

    /// 和平时照平时的走法，只把位置换算过来。
    fn stroll(&mut self, input: &Input) {
        let (x, y) = in_field(input.calm.at.0, input.calm.at.1);
        let m = &mut self.me;
        let (vx, vy) = ((x - m.x) / STEP, (y - m.y) / STEP);
        let speed = vx.hypot(vy);
        let k = if speed > SPEED { SPEED / speed } else { 1.0 };
        if speed > 30.0 {
            m.moved_at = self.now;
        }
        (m.vx, m.vy) = if speed > 1.0 {
            (vx * k, vy * k)
        } else {
            (0.0, 0.0)
        };
        (m.x, m.y) = (x, y);
        m.rest = false;
    }

    fn walk(&mut self, input: &Input) {
        let now = self.now;
        let (regen, full) = (f64::from(self.rules.mp_regen), f64::from(self.rules.hp));
        let m = &mut self.me;
        if m.out > 0.0 {
            m.out -= STEP;
            if m.out <= 0.0 {
                m.out = 0.0;
                m.hp = (full * BACK_HP).round();
                m.mp = m.mp.max(BACK_MP);
                m.safe = SAFE_SEC;
                m.moved_at = now;
            }
        }
        m.safe = (m.safe - STEP).max(0.0);
        m.stun = (m.stun - STEP).max(0.0);
        if let Some(held) = &mut m.held {
            *held += STEP;
        }
        m.mp = (m.mp + regen * STEP).min(MAX_MP);
        if m.out <= 0.0 && now - m.hurt_at > CALM_SEC {
            m.hp = (m.hp + HP_REGEN * STEP).min(full);
        }
        let (dx, dy) = (input.cursor.0 - m.x, input.cursor.1 - m.y);
        let far = dx.hypot(dy);
        let aiming = m.held.is_some_and(|h| h >= SLOW_SEC);
        let go = m.out <= 0.0 && m.stun <= 0.0 && !aiming && !input.away && far > STOP;
        let want = if go {
            ((far - STOP) * 4.0 + 80.0).clamp(80.0, SPEED)
        } else {
            0.0
        };
        let (wx, wy) = if go {
            (dx / far * want, dy / far * want)
        } else {
            (0.0, 0.0)
        };
        let (ax, ay) = (wx - m.vx, wy - m.vy);
        let need = ax.hypot(ay);
        let k = if need > 0.0 {
            (ACCEL * STEP / need).min(1.0)
        } else {
            0.0
        };
        m.vx += ax * k;
        m.vy += ay * k;
        let slow = (-6.0 * STEP).exp();
        m.kx *= slow;
        m.ky *= slow;
        (m.x, m.y) = in_field(m.x + (m.vx + m.kx) * STEP, m.y + (m.vy + m.ky) * STEP);
        let speed = m.vx.hypot(m.vy);
        m.run += speed * STEP;
        if m.vx.abs() > 40.0 {
            m.right = m.vx > 0.0;
        } else if aiming {
            m.right = dx >= 0.0;
        }
        if speed > 30.0 {
            m.moved_at = now;
        }
        let idle = now - m.moved_at > REST_SEC || (input.away && now - m.moved_at > 0.5);
        m.rest = idle && now - m.hurt_at > CALM_SEC && m.held.is_none() && m.out <= 0.0;
        m.lunge = false;
    }

    /// 别人的动物往前推算一点，再平滑过去。
    fn follow_peers(&mut self) {
        let now = self.now;
        self.peers.retain(|_, p| now - p.heard < LOST_SEC);
        if self.is_match_on() {
            let on = self.peers.iter().filter(|(_, p)| p.fights());
            self.fought.extend(on.map(|(no, _)| *no));
        }
        let k = 1.0 - (-STEP / SMOOTH_SEC).exp();
        let regen = f64::from(self.rules.mp_regen);
        for p in self.peers.values_mut() {
            let ahead = (now - p.heard).min(GUESS_SEC);
            let to = in_field(
                p.state.x + p.state.vx * ahead,
                p.state.y + p.state.vy * ahead,
            );
            if p.first || (to.0 - p.x).hypot(to.1 - p.y) > JUMP {
                (p.x, p.y) = to;
                p.first = false;
            } else {
                p.x += (to.0 - p.x) * k;
                p.y += (to.1 - p.y) * k;
            }
            p.budget = (p.budget + regen * STEP).min(MAX_MP);
        }
    }

    fn collide(&mut self, out: &mut Vec<Out>) {
        let now = self.now;
        let mut blows = Vec::new();
        for (&no, p) in &self.peers {
            let m = &mut self.me;
            let (dx, dy) = (p.x - m.x, p.y - m.y);
            let d = dx.hypot(dy).max(0.01);
            let (nx, ny) = (dx / d, dy / d);
            // 我朝它冲多快，它朝我冲多快。
            let mine = m.vx * nx + m.vy * ny;
            let its = -(p.state.vx * nx + p.state.vy * ny);
            if d < 150.0 && p.fights() && !p.is_out() && mine > RAM_MIN {
                m.lunge = true;
            }
            if d >= BODY * 2.0 || m.out > 0.0 || p.is_out() || !p.fights() {
                continue;
            }
            // 各让一半，对方那边也会让一半。
            let push = (BODY * 2.0 - d) / 2.0;
            (m.x, m.y) = in_field(m.x - nx * push, m.y - ny * push);
            let last = self.pairs.get(&no).copied().unwrap_or(-9.0);
            let fastest = mine.max(its);
            if now - last < RAM_GAP_SEC || fastest < BUMP_MIN {
                continue;
            }
            self.pairs.insert(no, now);
            let at = ((m.x + p.x) / 2.0, (m.y + p.y) / 2.0);
            let mut knock = |force: f64| {
                m.kx -= nx * force;
                m.ky -= ny * force;
            };
            let open = m.out <= 0.0 && m.safe <= 0.0 && !m.rest;
            if !open || !p.is_target() || fastest < RAM_MIN {
                knock(160.0);
                self.seen.push(Seen::Bump { at });
                continue;
            }
            self.seen.push(Seen::Ram { at });
            if mine.min(its) >= RAM_MIN {
                knock(620.0);
                m.stun = 0.25;
                blows.push((no, ram_damage(its) / 2.0));
            } else if its > mine {
                knock(820.0);
                m.stun = 0.35;
                m.held = None;
                blows.push((no, ram_damage(its)));
            } else {
                // 我撞了它：扣多少血由它说，蓝等它说了再回。
                knock(260.0);
            }
        }
        for (by, base) in blows {
            self.hurt(
                Blow {
                    by,
                    with: With::Ram,
                    cast: 0,
                    index: 0,
                    base,
                },
                out,
            );
        }
    }

    fn fly(&mut self, out: &mut Vec<Out>) {
        let can = self.can_be_hurt();
        let (no, x, y) = (self.me.no, self.me.x, self.me.y);
        let mut struck = Vec::new();
        let hits = &mut self.hits;
        self.bullets.retain_mut(|b| {
            if !b.fly(STEP) {
                return false;
            }
            if b.by == no || !can || !b.touches(x, y) {
                return true;
            }
            let n = hits.entry((b.by, b.cast)).or_default();
            if *n >= b.shot.most() {
                return true;
            }
            *n += 1;
            struck.push(*b);
            false
        });
        while hits.len() > 200 {
            hits.pop_first();
        }
        for b in struck {
            if !self.can_be_hurt() {
                break;
            }
            self.me.kx += b.angle.cos() * 150.0;
            self.me.ky += b.angle.sin() * 150.0;
            self.hurt(
                Blow {
                    by: b.by,
                    with: With::Shot,
                    cast: b.cast,
                    index: b.index,
                    base: b.shot.damage(),
                },
                out,
            );
        }
    }

    /// 我挨了一下。
    fn hurt(&mut self, blow: Blow, out: &mut Vec<Out>) {
        let Blow {
            by,
            with,
            cast,
            index,
            base,
        } = blow;
        if self.me.out > 0.0 {
            return;
        }
        let dmg = f64::from(self.rules.damage(base)).min(self.me.hp.ceil()) as u16;
        let now = self.now;
        let m = &mut self.me;
        m.hp = (m.hp - f64::from(dmg)).max(0.0);
        m.hurt_at = now;
        *m.from.entry(by).or_default() += u32::from(dmg);
        let at = (m.x, m.y);
        let hp = m.hp.round() as u16;
        self.seen.push(Seen::Hit { who: 0, at, n: dmg });
        if with == With::Ram
            && let Some(p) = self.peers.get_mut(&by)
        {
            p.budget = (p.budget + RAM_MP).min(MAX_MP);
        }
        if self.is_match_on() {
            let row = match self.slip.hurt.iter_mut().find(|h| h.0 == by) {
                Some(row) => row,
                None => {
                    self.slip.hurt.push((by, 0, 0));
                    self.slip.hurt.last_mut().expect("刚放进去")
                }
            };
            match with {
                With::Ram => row.1 += u32::from(dmg),
                With::Shot => row.2 += u32::from(dmg),
            }
        }
        out.push(Out::Event(Event::Hit {
            by,
            with,
            cast,
            index,
            dmg,
            hp,
        }));
        if hp > 0 {
            return;
        }
        let help: Vec<No> = self
            .me
            .from
            .iter()
            .filter(|(no, sum)| **no != by && **sum >= ASSIST)
            .map(|(no, _)| *no)
            .collect();
        let m = &mut self.me;
        m.hp = 0.0;
        m.out = f64::from(self.rules.ko);
        (m.held, m.stun) = (None, 0.0);
        m.from.clear();
        m.count.out += 1;
        if let Phase::Running(end) = self.phase {
            let begin = end - f64::from(self.rules.secs);
            self.slip.downs.push(Down {
                by,
                with,
                at: ((now - begin) * 10.0).round() / 10.0,
                help: help.clone(),
            });
        }
        if let Some(p) = self.peers.get_mut(&by) {
            p.count.ko += 1;
        }
        self.seen.push(Seen::Down { who: 0, by, at });
        out.push(Out::Event(Event::Down { by, with, help }));
    }

    /// 离开局过了多久；不在对局就没有小鱼干。
    fn elapsed(&self) -> Option<f64> {
        match self.phase {
            Phase::Running(end) => Some(self.now - (end - f64::from(self.rules.secs))),
            _ => None,
        }
    }

    fn drop_fish(&mut self) {
        let (Some(t), Some(start)) = (self.elapsed(), self.start) else {
            return;
        };
        if !self.rules.fish {
            return;
        }
        let (at, place) = fish(start.seed, self.fish_next);
        if t >= at {
            if !self.eaten.contains(&self.fish_next) {
                self.fish.push((self.fish_next, place));
            }
            self.fish_next += 1;
        }
        self.fish
            .retain(|(k, _)| t < fish(start.seed, *k).0 + FISH_STAY_SEC);
    }

    fn eat(&mut self, out: &mut Vec<Out>) {
        let full = f64::from(self.rules.hp);
        let m = &mut self.me;
        if m.out > 0.0 || m.hp >= full {
            return;
        }
        let Some(i) = self
            .fish
            .iter()
            .position(|(_, at)| (at.0 - m.x).hypot(at.1 - m.y) < FISH_REACH)
        else {
            return;
        };
        let (k, at) = self.fish.remove(i);
        self.eaten.push(k);
        m.hp = (m.hp + FISH_HP).min(full);
        self.seen.push(Seen::Eat { who: 0, at });
        out.push(Out::Event(Event::Eat {
            k,
            hp: m.hp.round() as u16,
        }));
    }

    // ---- 收到别人的 ----

    pub fn state_from(&mut self, no: No, s: State) {
        if no == self.me.no {
            return;
        }
        let now = self.now;
        let p = self.peers.entry(no).or_insert_with(|| Peer {
            state: s,
            x: s.x,
            y: s.y,
            heard: now,
            first: true,
            budget: MAX_MP,
            count: Count::default(),
        });
        // 晚到的旧消息不要；差得太多说明对方重开了。
        let newer = s.seq.wrapping_sub(p.state.seq);
        if p.first || newer < u32::MAX - 300 {
            // 晕倒回来、重新应战，它自己的蓝会补上，这边记的也要补。
            let (old, new) = (p.state.flags, s.flags);
            if old.has(Flags::OUT) && !new.has(Flags::OUT) {
                p.budget = p.budget.max(BACK_MP);
            }
            if !old.has(Flags::FIGHT) && new.has(Flags::FIGHT) {
                p.budget = MAX_MP;
            }
            p.state = s;
            p.heard = now;
        }
    }

    pub fn event_from(&mut self, no: No, event: Event) {
        if no == self.me.no {
            return;
        }
        if let Event::Start(s) = event {
            if self.is_fair_start(no, &s) {
                self.take_start(s);
            }
            return;
        }
        let Some(p) = self.peers.get_mut(&no) else {
            return;
        };
        let at = (p.x, p.y);
        // 说自己打了自己，是想骗蓝。
        if matches!(event, Event::Hit { by, .. } | Event::Down { by, .. } if by == no) {
            return;
        }
        match event {
            Event::Shot { shot, x, y, .. } => {
                let near = (x - p.x).hypot(y - p.y) <= SHOT_SLACK;
                let cost = self.rules.cost(shot);
                let allowed = self.rules.shoot && (shot == Shot::Fan || self.rules.ring);
                // 蓝是它自己管的，这里只防离谱的：多留一发的余地。
                if near && allowed && p.fights() && p.budget + 25.0 >= cost {
                    p.budget -= cost;
                    self.shoot(no, &event);
                } else {
                    self.refused += 1;
                }
            }
            Event::Hit {
                by,
                with,
                cast,
                index,
                dmg,
                hp,
            } => {
                p.state.hp = hp;
                self.seen.push(Seen::Hit {
                    who: no,
                    at,
                    n: dmg,
                });
                if with == With::Shot {
                    self.bullets
                        .retain(|b| (b.by, b.cast, b.index) != (by, cast, index));
                } else {
                    let last = self.rammed.insert((by, no), self.now);
                    let soon = last.is_some_and(|t| self.now - t < RAM_GAP_SEC * 0.8);
                    if soon {
                        // 同一对不会撞得这么勤。
                    } else if by == self.me.no {
                        self.me.mp = (self.me.mp + RAM_MP).min(MAX_MP);
                    } else if let Some(q) = self.peers.get_mut(&by) {
                        q.budget = (q.budget + RAM_MP).min(MAX_MP);
                    }
                }
            }
            Event::Down { by, .. } => {
                p.count.out += 1;
                p.state.hp = 0;
                p.state.flags = p.state.flags.with(Flags::OUT, true);
                if by == self.me.no {
                    self.me.count.ko += 1;
                    self.me.win_at = self.now;
                } else if let Some(q) = self.peers.get_mut(&by) {
                    q.count.ko += 1;
                }
                let by = if by == self.me.no { 0 } else { by };
                self.seen.push(Seen::Down { who: no, by, at });
            }
            Event::Eat { k, hp } => {
                p.state.hp = hp;
                self.fish.retain(|f| f.0 != k);
                if self.eaten.len() < 64 {
                    self.eaten.push(k);
                }
                self.seen.push(Seen::Eat { who: no, at });
            }
            Event::Start(_) => {}
        }
    }

    /// 和谁连上了，包括断了又连上的：它可能重开过程序，从头数起。
    pub fn meet(&mut self, no: No) {
        self.met.insert(no, self.now);
        if let Some(p) = self.peers.get_mut(&no) {
            p.first = true;
        }
    }

    pub fn leave(&mut self, no: No) {
        self.peers.remove(&no);
        self.bullets.retain(|b| b.by != no);
    }
}
