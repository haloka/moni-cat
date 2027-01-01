//! 猫此刻做什么动作、什么表情：纯计算。

use std::collections::VecDeque;

use crate::anime::Anime;
use crate::skin::Skin;
use crate::trick::Trick;
use crate::vitals::{Mood, Relief};

/// 移动多远换一帧跑步，以及最快多久换一帧。
const RUN_FRAME_DIP: f64 = 12.0;
const RUN_FRAME_SEC: f64 = 1.0 / 30.0;

const CROUCH_SEC: f64 = 0.12;
const AIR_SEC: f64 = 0.60;
const LAND_SEC: f64 = 0.18;
/// 跳起和拎起的高度，按猫身高度算。
const JUMP_LIFT: f64 = 0.42;
const HELD_LIFT: f64 = 0.14;

/// 光标多久不动就犯困；之后依次打哈欠、趴下、犯困、睡着。
const BORED_SEC: f64 = 20.0;
const SLEEPY_SEC: f64 = 2.5;
const YAWN_SEC: f64 = 1.2;
const LOAF_SEC: f64 = 8.0;
const DROWSY_SEC: f64 = 5.0;

/// 蹭屁股：光标停这么久、还没犯困时有机会偷偷来一次。
const MISCHIEF_SEC: f64 = 10.0;
const MISCHIEF_CHANCE: f64 = 0.25;
const MISCHIEF_GAP_SEC: f64 = 600.0;
const SQUAT_SEC: f64 = 1.6;
/// 光标停这么久才有心思舔毛。
const GROOM_IDLE_SEC: f64 = 5.0;
/// 光标在旁边停多久会歪头看你；多久没人理会哭；离开多久算“很久才回来”。
const TILT_IDLE_SEC: f64 = 1.5;
const TEARY_IDLE_SEC: f64 = 14.0;
const AWAY_SEC: f64 = 300.0;
/// 光标停这么久才有心思表演；演完隔多久再演。
const TRICK_IDLE_SEC: f64 = 4.0;
const TRICK_GAP_SEC: f64 = 25.0;
/// 热多久就瘫下去；撑着的样子一次演多久、隔多久。
const MELT_SEC: f64 = 25.0;
const FULL_SECS: f64 = 12.0;
const FULL_GAP_SEC: f64 = 45.0;
/// 伸懒腰：起身、拱背、前伸、站好，各到第几秒为止。
const STRETCH: [f64; 4] = [0.35, 1.6, 2.8, 3.3];
const SCOOT_FRAME_SEC: f64 = 0.16;
/// 一共蹭几下、蹭多远。
const SCOOT_BEATS: f64 = 4.5;
pub const SCOOT_DIP: f64 = 120.0;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum View {
    Front,
    Quarter,
    Side,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Dir {
    Side,
    Down,
    Up,
}

impl Dir {
    const fn frames(self) -> u32 {
        match self {
            Self::Side => 7,
            Self::Down | Self::Up => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Frame {
    Sit(View),
    SitBlink(View),
    Run(Dir, u8),
    Jump(u8),
    Held(u8),
    Loaf,
    LoafBlink,
    Drowsy,
    Sleep,
    Happy,
    Surprised,
    Curious,
    Sleepy,
    Yawn,
    Dizzy,
    Grumpy,
    /// 蹲着使劲。
    Squat(u8),
    /// 屁股贴地往前蹭。
    Scoot(u8),
    /// 回头看，心虚。
    LookBack,
    /// 装没事。
    Innocent,
    /// 往侧面、下面、上面伸爪拍：0、1 是一只爪的抬起和落下，2、3 是另一只。
    PatSide(u8),
    PatDown(u8),
    PatUp(u8),
    /// 坐着的背影和侧后。
    Back,
    BackQuarter,
    /// 被摸得舒服，和翻肚皮。
    Pet(u8),
    Belly(u8),
    /// 0、1 压低身子扭屁股，2 扑出去，3 按住。
    Hunt(u8),
    /// 伸懒腰：起身、拱背、前伸打哈欠、站好。
    Arch(u8),
    /// 0、1 急刹，2、3 滑铲。
    Dash(u8),
    /// 绊倒、飞出去、趴平、趴着晕。
    Trip(u8),
    /// 团成球滚，8 个角度。
    Ball(u8),
    /// 0、1 舔嘴，2 舔爪，3 用爪洗脸。
    Lick(u8),
    /// 0、1 舔腿，2、3 后腿挠背。
    Groom(u8),
    /// 0、1 吐舌头喘，2 热瘫，3 凉快了抖抖身子。
    Hot(u8),
    /// 0、1 撑得圆滚滚，2 没电，3 充上电精神了。
    Full(u8),
    /// 动漫镜头，每个两张。
    Anime(Anime, u8),
    /// 才艺。
    Trick(Trick, u8),
    /// 角色自己的专属动作，第几张。
    Special(u8),
}

/// 梳理自己的几种动作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Groom {
    Lips,
    Paw,
    Leg,
    Scratch,
}

impl Groom {
    pub const fn secs(self) -> f64 {
        match self {
            Self::Lips => 1.3,
            Self::Paw => 3.4,
            Self::Leg => 3.6,
            Self::Scratch => 2.2,
        }
    }

    fn frame(self, t: f64) -> Frame {
        let beat = |secs: f64| ((t / secs) as u32 % 2) as u8;
        match self {
            Self::Lips => Frame::Lick(beat(0.32)),
            // 舔几下爪子，再拿它抹脸。
            Self::Paw => Frame::Lick(if t % 1.15 < 0.65 { 2 } else { 3 }),
            Self::Leg => Frame::Groom(beat(0.38)),
            Self::Scratch => Frame::Groom(2 + beat(0.09)),
        }
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self::Sit(View::Quarter)
    }
}

impl Frame {
    /// `index` 反过来查；没有的编号、眼睛图层返回空。专属动作各角色张数不同，用之前再和 `Skin::count` 比。
    pub fn from_index(index: usize) -> Option<Self> {
        static ALL: std::sync::OnceLock<Vec<Frame>> = std::sync::OnceLock::new();
        let all = ALL.get_or_init(all_frames);
        let first = 135 + Trick::total();
        match index {
            0..130 => all.get(index).copied(),
            130..135 => None,
            i if i < first => all.get(i - 5).copied(),
            i => u8::try_from(i - first).ok().map(Self::Special),
        }
    }

    /// 在 `frames::frames` 里的位置，顺序与 pack.py 的 ORDER 一致。
    pub const fn index(self) -> usize {
        match self {
            Self::Sit(v) => v as usize * 2,
            Self::SitBlink(v) => v as usize * 2 + 1,
            Self::Run(Dir::Side, i) => 6 + i as usize,
            Self::Run(Dir::Down, i) => 13 + i as usize,
            Self::Run(Dir::Up, i) => 21 + i as usize,
            Self::Jump(i) => 29 + i as usize,
            Self::Held(i) => 33 + i as usize,
            Self::Loaf => 37,
            Self::LoafBlink => 38,
            Self::Drowsy => 39,
            Self::Sleep => 40,
            Self::Happy => 41,
            Self::Surprised => 42,
            Self::Curious => 43,
            Self::Sleepy => 44,
            Self::Yawn => 45,
            Self::Dizzy => 46,
            Self::Grumpy => 47,
            Self::Squat(i) => 48 + i as usize,
            Self::Scoot(i) => 50 + i as usize,
            Self::LookBack => 54,
            Self::Innocent => 55,
            Self::PatSide(i) => 56 + i as usize,
            Self::PatDown(i) => 60 + i as usize,
            Self::PatUp(i) => 64 + i as usize,
            Self::Back => 68,
            Self::BackQuarter => 69,
            Self::Pet(i) => 70 + i as usize,
            Self::Belly(i) => 72 + i as usize,
            Self::Hunt(i) => 74 + i as usize,
            Self::Arch(i) => 78 + i as usize,
            Self::Dash(i) => 82 + i as usize,
            Self::Trip(i) => 86 + i as usize,
            Self::Ball(i) => 90 + i as usize,
            Self::Lick(i) => 98 + i as usize,
            Self::Groom(i) => 102 + i as usize,
            Self::Hot(i) => 106 + i as usize,
            Self::Full(i) => 110 + i as usize,
            Self::Anime(a, i) => 114 + a as usize * 2 + i as usize,
            // 130～134 是眼睛图层。
            Self::Trick(what, i) => 135 + what.first() + i as usize,
            Self::Special(i) => 135 + Trick::total() + i as usize,
        }
    }

    /// 眼睛单独一层的帧：眼睛层在 `frames::frames` 里的位置，
    /// 以及往后、往前、往上、往下最多移动多少（素材像素，猫坐高 300，朝右为前）。
    pub const fn eyes(self) -> Option<(usize, [f64; 4])> {
        match self {
            Self::Sit(View::Front) => Some((130, [14.0, 14.0, 11.0, 9.0])),
            Self::Sit(View::Quarter) => Some((131, [12.0, 5.0, 9.0, 7.0])),
            Self::Sit(View::Side) => Some((132, [10.0, 3.0, 9.0, 7.0])),
            Self::Loaf => Some((133, [12.0, 5.0, 9.0, 7.0])),
            Self::Curious => Some((134, [11.0, 9.0, 8.0, 8.0])),
            _ => None,
        }
    }

    /// 素材朝右画的，朝左时要翻转；正面和背面的不翻。
    pub const fn has_side(self) -> bool {
        matches!(
            self,
            Self::Sit(View::Quarter | View::Side)
                | Self::SitBlink(View::Quarter | View::Side)
                | Self::Run(Dir::Side, _)
                | Self::Jump(_)
                | Self::Loaf
                | Self::LoafBlink
                | Self::Drowsy
                | Self::Sleep
                | Self::Squat(_)
                | Self::Scoot(_)
                | Self::LookBack
                | Self::Innocent
                | Self::PatSide(_)
                | Self::BackQuarter
                | Self::Pet(_)
                | Self::Belly(_)
                | Self::Hunt(_)
                | Self::Arch(_)
                | Self::Dash(_)
                | Self::Trip(_)
                | Self::Ball(_)
                | Self::Lick(_)
                | Self::Groom(_)
                | Self::Hot(_)
                | Self::Full(_)
                | Self::Anime(Anime::Puff | Anime::Tsun | Anime::Glance, _)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Act {
    Sit,
    Run,
    Jump,
    Held,
    Land,
    Happy,
    Curious,
    Surprised,
    Sleepy,
    Yawn,
    Loaf,
    Drowsy,
    Sleep,
    Dizzy,
    Grumpy,
    Squat,
    Scoot,
    LookBack,
    Innocent,
    /// 伸懒腰，先拱起背。
    Stretch,
    /// 舔嘴、舔毛、挠背。
    Groom,
    /// 电脑状态带来的心情：热、撑、没电。
    Mood(Mood),
    /// 凉快下来抖抖身子，充上电精神一下。
    Relief(Relief),
    /// 动漫镜头。
    Anime(Anime),
    /// 才艺。
    Trick(Trick),
    /// 角色自己的专属动作，第几个。
    Special(u8),
}

/// 用户在单词卡上做了什么，角色跟着有反应。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reaction {
    /// 卡片打开了：挥手。
    Greet,
    /// 看看用户在弄什么：开始滑卡片、去查字典。
    Look,
    /// 保存：开心。
    Keep,
    /// 不要：傲娇地扭头。
    Drop,
    /// 从单词本移出去：挥手告别。
    Farewell,
    /// AI 答好了：星星眼。
    Eureka,
    /// AI 没答上来：晕了。
    Fail,
}

/// 这一帧看到的情况，长度都是 DIP。
#[derive(Clone, Copy, Debug, Default)]
pub struct Senses {
    /// 光标相对猫身中心。
    pub cursor: (f64, f64),
    /// 光标到猫身边缘。
    pub gap: f64,
    /// 光标这一帧移动了多少。
    pub cursor_moved: f64,
    pub follow_on: bool,
    /// 正在陪玩（拍爪、转圈等），自己的作息先停着。
    pub playing: bool,
    /// 电脑状态，以及刚刚有没有好转。
    pub mood: Mood,
    pub relief: Option<Relief>,
    pub chasing: bool,
    /// 猫这一帧跑了多少。
    pub step: (f64, f64),
    /// 被拎着时为真。
    pub held: bool,
    /// 拎着时，猫这一帧横向移动了多少。
    pub held_dx: f64,
}

pub struct Brain {
    pub act: Act,
    /// 进入当前动作多久了。
    t: f64,
    clock: f64,
    rng: u32,
    /// 困倦过程的快慢，自检时调小，免得等半分钟；这时也不会自己去蹭屁股。
    pace: f64,

    idle: f64,
    drift: f64,
    cursor_speed: f64,
    curious: f64,
    last_curious: f64,
    last_happy: f64,

    view: View,
    view_age: f64,
    blink_at: f64,

    dir: Dir,
    dir_age: f64,
    run_frame: u32,
    run_dist: f64,
    run_wait: f64,
    run_total: f64,

    swing: f64,
    swing_sign: f64,
    swing_rest: f64,
    reversals: Vec<f64>,
    lifted: Vec<f64>,
    shaken: bool,
    lift: f64,

    /// 伸完懒腰接着做什么；这一觉睡多久会醒来伸一次。
    after_stretch: Act,
    nap: f64,

    /// 会不会自己想起来舔毛；自检时关掉，免得打乱步骤。
    pub groom_on: bool,
    groom: Groom,
    after_groom: Act,
    next_groom: f64,
    /// 会不会自己演动漫镜头；自检时关掉，免得打乱步骤。
    pub anime_on: bool,
    anime_secs: f64,
    /// 菜单里点了“演一遍表情”，还剩哪些没演。
    playlist: VecDeque<Anime>,
    showing: bool,
    /// 蹭屁股时被抓包了。
    caught: bool,
    /// 光标离开很久，等它回来要抱抱。
    missed: bool,
    /// 这次停下鼠标之后，已经想过要不要歪头、要不要哭。
    tilted: bool,
    cried: bool,
    next_tilt: f64,
    next_glance: f64,
    next_trick: f64,
    /// 菜单里点到第几个才艺了；正在演的是不是菜单点的（演完之前不去追光标）。
    trick_turn: usize,
    performing: bool,
    /// 陪着用户做的事，一直做到叫停：听发音、等 AI 时看书。
    company: Option<Trick>,
    /// 现在是哪个角色，决定有哪些专属动作。
    skin: Skin,
    /// 撑着的样子下次什么时候再演。
    full_again: f64,

    last_scoot: f64,
    /// 这次停下鼠标已经掷过骰子了。
    rolled: bool,
    /// 菜单里点的：不怕被看见，从头演到尾。
    on_request: bool,
    /// 这一帧屁股往前拖了多少 DIP。
    pub push: f64,
}

impl Brain {
    pub fn new(seed: u32, pace: f64) -> Self {
        Self {
            act: Act::Sit,
            t: 0.0,
            clock: 0.0,
            rng: seed | 1,
            pace,
            idle: 0.0,
            drift: 0.0,
            cursor_speed: 0.0,
            curious: 0.0,
            last_curious: -100.0,
            last_happy: -100.0,
            view: View::Quarter,
            view_age: 0.0,
            blink_at: 2.0,
            dir: Dir::Side,
            dir_age: 0.0,
            run_frame: 0,
            run_dist: 0.0,
            run_wait: 0.0,
            run_total: 0.0,
            swing: 0.0,
            swing_sign: 0.0,
            swing_rest: 0.0,
            reversals: Vec::new(),
            lifted: Vec::new(),
            shaken: false,
            lift: 0.0,
            after_stretch: Act::Loaf,
            nap: 60.0,
            groom_on: pace >= 1.0,
            groom: Groom::Paw,
            after_groom: Act::Sit,
            next_groom: 8.0,
            anime_on: pace >= 1.0,
            anime_secs: 0.0,
            playlist: VecDeque::new(),
            showing: false,
            caught: false,
            missed: false,
            tilted: false,
            cried: false,
            next_tilt: 6.0,
            next_glance: 20.0,
            next_trick: 12.0,
            trick_turn: 0,
            performing: false,
            company: None,
            skin: Skin::default(),
            full_again: 0.0,
            last_scoot: -1e9,
            rolled: false,
            on_request: false,
            push: 0.0,
        }
    }

    fn go(&mut self, act: Act) {
        self.act = act;
        self.t = 0.0;
        if !matches!(act, Act::Anime(_)) {
            self.playlist.clear();
            self.showing = false;
            self.caught &= act == Act::Surprised;
        }
        self.performing &= matches!(act, Act::Trick(_) | Act::Special(_));
        match act {
            Act::Run => self.run_total = 0.0,
            Act::Happy => self.last_happy = self.clock,
            Act::Sleep => self.nap = 50.0 + 40.0 * self.random(),
            Act::Curious => {
                self.last_curious = self.clock;
                self.curious = 0.0;
            }
            Act::Held => {
                self.reversals.clear();
                self.shaken = false;
                self.swing = 0.0;
                self.swing_sign = 0.0;
                self.lifted.push(self.clock);
                let since = self.clock - 12.0;
                self.lifted.retain(|&at| at >= since);
            }
            _ => {}
        }
    }

    /// 这些动作做完之前先不追：刚惊醒、在空中、晕着。
    pub fn blocks_chase(&self) -> bool {
        matches!(
            self.act,
            Act::Surprised
                | Act::Jump
                | Act::Land
                | Act::Dizzy
                | Act::Squat
                | Act::Scoot
                | Act::LookBack
        ) || (self.act == Act::Innocent && self.idle > 0.1)
            || self.act == Act::Anime(Anime::Puff)
            || (matches!(self.act, Act::Anime(_)) && (self.showing || self.caught))
            || self.performing
    }

    fn anime(&mut self, what: Anime) {
        self.anime_secs = what.secs();
        self.go(Act::Anime(what));
    }

    /// 把八个动漫镜头挨个演一遍，演完之前不去追光标。
    pub fn show_all(&mut self) {
        self.go(Act::Sit);
        self.playlist = Anime::ALL.into();
        self.showing = true;
        self.next_in_show();
    }

    /// 告诉它现在是哪个角色；没换就什么也不做。
    pub fn set_skin(&mut self, skin: Skin) {
        if self.skin == skin {
            return;
        }
        self.skin = skin;
        self.trick_turn = 0;
        // 上一个角色的专属动作，新角色不会。
        if matches!(self.act, Act::Special(_)) {
            self.go(Act::Sit);
        }
    }

    /// 菜单里点了“表演才艺”：每点一次换下一个，先演专属的，再演通用的。
    pub fn perform(&mut self) {
        let own = self.skin.specials().len();
        let turn = self.trick_turn % (own + Trick::ALL.len());
        self.trick_turn = turn + 1;
        self.start_trick(match turn.checked_sub(own) {
            None => Act::Special(turn as u8),
            Some(i) => Act::Trick(Trick::ALL[i]),
        });
        self.performing = true;
    }

    /// 喂了一个单词：吃掉。
    pub fn eat(&mut self) {
        self.start_trick(Act::Trick(Trick::Snack));
        self.performing = true;
    }

    /// 单词卡上有动静。睡着了也会醒来看；被拎着、在空中、正追着跑时顾不上。
    pub fn react(&mut self, to: Reaction) {
        let resting = matches!(self.act, Act::Loaf | Act::Drowsy | Act::Sleep | Act::Yawn);
        if !(self.can_play() || resting || self.performing) {
            return;
        }
        self.idle = 0.0;
        self.drift = 0.0;
        match to {
            Reaction::Greet | Reaction::Farewell => self.start_trick(Act::Trick(Trick::Wave)),
            Reaction::Look => self.go(Act::Curious),
            Reaction::Keep => self.go(Act::Happy),
            Reaction::Drop => {
                self.anime(Anime::Tsun);
                self.anime_secs = 1.8;
            }
            Reaction::Eureka => self.anime(Anime::Tilt),
            Reaction::Fail => self.go(Act::Dizzy),
        }
    }

    /// 陪用户做一件事，做到传 `None` 为止。每帧叫一次。
    pub fn accompany(&mut self, what: Option<Trick>) {
        if self.company != what
            && let Some(old) = self.company
            && self.act == Act::Trick(old)
        {
            self.go(Act::Sit);
        }
        self.company = what;
    }

    /// 有事要陪就陪着。先把刚才的反应演完；返回这一帧是不是正陪着。
    fn keep_company(&mut self) -> bool {
        let Some(what) = self.company else {
            return false;
        };
        self.idle = 0.0;
        self.drift = 0.0;
        if self.act != Act::Trick(what) {
            let reacting = matches!(self.act, Act::Happy | Act::Curious | Act::Anime(_));
            let resting = matches!(self.act, Act::Loaf | Act::Drowsy | Act::Sleep);
            if reacting || !(self.can_play() || resting) {
                return false;
            }
            self.go(Act::Trick(what));
        }
        true
    }

    /// 自己想演的时候：有专属动作的，一半机会演专属的。
    fn improvise(&mut self) {
        let own = self.skin.specials().len();
        let special = own > 0 && self.random() < 0.5;
        let count = if special { own } else { Trick::ALL.len() };
        let pick = ((self.random() * count as f64) as usize).min(count - 1);
        self.start_trick(if special {
            Act::Special(pick as u8)
        } else {
            Act::Trick(Trick::ALL[pick])
        });
    }

    fn start_trick(&mut self, act: Act) {
        let secs = match act {
            Act::Special(i) => self.special_shot(i, f64::INFINITY).1,
            Act::Trick(what) => what.secs(),
            _ => 0.0,
        };
        self.next_trick = self.clock + secs + TRICK_GAP_SEC + TRICK_GAP_SEC * self.random();
        self.go(act);
    }

    /// 专属动作第 `t` 秒是第几张，以及一共多少秒。
    fn special_shot(&self, which: u8, t: f64) -> (u8, f64) {
        let shots = self.skin.specials()[usize::from(which)];
        let (mut now, mut end) = (shots[0].0, 0.0);
        for &(frame, ms) in shots {
            if t >= end {
                now = frame;
            }
            end += f64::from(ms) / 1000.0;
        }
        (now, end)
    }

    fn next_in_show(&mut self) {
        match self.playlist.pop_front() {
            Some(what) => {
                self.anime(what);
                // 炸毛平时很快，单独演的时候多停一会儿才看得清。
                self.anime_secs = self.anime_secs.max(1.6);
            }
            None => self.go(Act::Sit),
        }
    }

    /// 被摸到翻肚皮，回过神来害羞。
    pub fn blush(&mut self) {
        if self.can_play() {
            self.anime(Anime::Shy);
        }
    }

    /// 坐着时一时兴起。
    fn whim(&mut self, s: &Senses) -> Option<Anime> {
        if !self.tilted
            && self.idle >= TILT_IDLE_SEC
            && s.gap < 70.0
            && self.clock >= self.next_tilt
        {
            self.tilted = true;
            if self.random() < 0.5 {
                self.next_tilt = self.clock + 25.0 + 20.0 * self.random();
                return Some(Anime::Tilt);
            }
        }
        if !self.cried && self.idle >= TEARY_IDLE_SEC {
            self.cried = true;
            if self.random() < 0.4 {
                return Some(Anime::Teary);
            }
        }
        // 走开几步会离开光标，跟随时不做。
        if !s.follow_on && self.idle >= 6.0 && self.clock >= self.next_glance {
            self.next_glance = self.clock + 40.0 + 50.0 * self.random();
            return Some(Anime::Glance);
        }
        None
    }

    /// 蹭一次屁股。
    pub fn scoot(&mut self, on_request: bool) {
        self.on_request = on_request;
        self.last_scoot = self.clock;
        self.go(Act::Squat);
    }

    /// 这些动作中途不跟着光标翻身。
    pub fn keeps_facing(&self) -> bool {
        matches!(
            self.act,
            Act::Loaf
                | Act::Drowsy
                | Act::Sleep
                | Act::Stretch
                | Act::Groom
                | Act::Mood(_)
                | Act::Relief(_)
                | Act::Anime(_)
                | Act::Trick(_)
                | Act::Special(_)
                | Act::Squat
                | Act::Scoot
                | Act::LookBack
                | Act::Innocent
        )
    }

    /// 被点了一下。
    pub fn click(&mut self) {
        self.go(Act::Jump);
    }

    pub fn update(&mut self, dt: f64, s: &Senses) {
        self.clock += dt;
        self.t += dt;
        self.view_age += dt;
        self.dir_age += dt;
        self.push = 0.0;
        self.notice_cursor(dt, s);

        // 离地高度平滑过渡；跳跃的高度另算。
        let want = if s.held { HELD_LIFT } else { 0.0 };
        self.lift += (want - self.lift) * (1.0 - (-dt / 0.06).exp());
        if (want - self.lift).abs() < 0.002 {
            self.lift = want;
        }

        if s.held {
            if self.act != Act::Held {
                self.go(Act::Held);
            }
            self.swing(dt, s.held_dx);
            return;
        }
        if self.act == Act::Held {
            self.go(Act::Land);
        }

        if s.chasing && self.act != Act::Run && !self.blocks_chase() {
            if self.act == Act::Sleep {
                self.anime(Anime::Puff);
            } else if self.act == Act::Drowsy {
                self.go(Act::Surprised);
            } else {
                self.go(Act::Run);
            }
        }

        if s.playing && self.act != Act::Run {
            self.idle = 0.0;
            self.drift = 0.0;
            if self.act != Act::Sit {
                self.go(Act::Sit);
            }
            self.look(s);
            return;
        }

        if let Some(relief) = s.relief
            && (self.can_play() || matches!(self.act, Act::Loaf | Act::Drowsy | Act::Sleep))
        {
            self.go(Act::Relief(relief));
        }
        // 睡着时太热也会热醒，瘫在那里。
        if s.mood == Mood::Hot && matches!(self.act, Act::Loaf | Act::Drowsy | Act::Sleep) {
            self.go(Act::Mood(Mood::Hot));
        }

        if self.keep_company() {
            return;
        }

        let t = self.t;
        match self.act {
            Act::Mood(m) if m != s.mood => self.go(Act::Sit),
            // 撑着的样子演一会儿就收，隔一阵再来。
            Act::Mood(Mood::Full) if t >= FULL_SECS => {
                self.full_again = self.clock + FULL_GAP_SEC;
                self.go(Act::Sit);
            }
            // 没电又没人理，就去睡；热的时候睡不着。
            Act::Mood(Mood::Weak | Mood::Full) if self.idle >= BORED_SEC * self.pace => {
                self.go(Act::Sleepy);
            }
            Act::Relief(_) if t >= 1.3 => self.go(Act::Sit),
            Act::Run if s.chasing => self.run(dt, s.step),
            Act::Run => {
                if std::mem::take(&mut self.missed) {
                    self.anime(Anime::Hug);
                    return;
                }
                let pleased = self.run_total > 200.0 && self.clock - self.last_happy > 3.0;
                self.go(if pleased { Act::Happy } else { Act::Sit });
            }
            Act::Jump if t >= CROUCH_SEC + AIR_SEC + LAND_SEC => self.go(Act::Happy),
            Act::Land if t >= 0.16 => {
                // 反复拎它：先嫌弃地看你，再拎就生气。
                match self.lifted.len() {
                    _ if self.shaken => self.go(Act::Dizzy),
                    0..=2 => self.go(Act::Sit),
                    3 | 4 => self.anime(Anime::Jitome),
                    _ => {
                        self.lifted.clear();
                        self.go(Act::Grumpy);
                    }
                }
            }
            Act::Dizzy if t >= 1.4 => self.go(Act::Grumpy),
            // 气完了还要扭过头去，再偷瞄你一眼。
            Act::Grumpy if t >= 1.2 && self.anime_on => self.anime(Anime::Tsun),
            Act::Grumpy if t >= 1.2 => self.go(Act::Sit),
            // 正哭着你动了一下，马上破涕为笑。
            Act::Anime(Anime::Teary) if self.idle < 0.1 && !self.showing => self.go(Act::Happy),
            Act::Anime(_) if t >= self.anime_secs => self.next_in_show(),
            Act::Anime(what) => self.push = what.walk(t) * dt,
            Act::Trick(what) if t >= what.secs() => {
                // 吹泡泡糖和飘完气球没什么可高兴的，其余演完得意一下。
                let proud = !matches!(what, Trick::Gum | Trick::Balloon | Trick::Read);
                self.go(if proud { Act::Happy } else { Act::Sit });
            }
            Act::Special(i) if t >= self.special_shot(i, t).1 => self.go(Act::Sit),
            Act::Happy if t >= 0.9 => self.go(Act::Sit),
            Act::Curious if t >= 1.4 => self.go(Act::Sit),
            Act::Surprised if t >= 0.4 && self.caught && self.anime_on => {
                // 被抓包，捂一下脸再过来。
                self.anime(Anime::Shy);
                self.anime_secs = 1.3;
            }
            Act::Surprised if t >= 0.4 => self.go(Act::Sit),
            // 正干坏事时光标动了：被抓包。
            Act::Squat | Act::Scoot | Act::LookBack if self.idle < 0.1 && !self.on_request => {
                self.go(Act::Surprised);
                self.caught = true;
            }
            Act::Squat if t >= SQUAT_SEC => self.go(Act::Scoot),
            Act::Scoot if t >= SCOOT_BEATS * 4.0 * SCOOT_FRAME_SEC => self.go(Act::LookBack),
            Act::Scoot => {
                // 每一下只在中间两帧（前爪撑住、身子拖过去）往前走。
                let pulling = matches!(self.scoot_frame(), 1 | 2);
                if pulling {
                    self.push = SCOOT_DIP / (SCOOT_BEATS * 2.0 * SCOOT_FRAME_SEC) * dt;
                }
            }
            Act::LookBack if t >= 1.1 => self.go(Act::Innocent),
            Act::Innocent if t >= 1.3 => self.go(Act::Sit),
            Act::Sit
                if s.mood != Mood::Fine
                    && !(s.mood == Mood::Full && self.clock < self.full_again)
                    && !(s.mood == Mood::Weak && self.idle >= BORED_SEC * self.pace) =>
            {
                self.go(Act::Mood(s.mood));
            }
            Act::Sit => {
                if self.missed && self.idle < 0.1 && s.gap < 80.0 {
                    self.missed = false;
                    self.anime(Anime::Hug);
                    return;
                }
                if self.anime_on
                    && let Some(what) = self.whim(s)
                {
                    self.anime(what);
                    return;
                }
                if self.anime_on && self.idle >= TRICK_IDLE_SEC && self.clock >= self.next_trick {
                    self.improvise();
                    return;
                }
                if self.idle < MISCHIEF_SEC {
                    self.rolled = false;
                } else if !self.rolled && self.pace >= 1.0 {
                    self.rolled = true;
                    let rested = self.clock - self.last_scoot > MISCHIEF_GAP_SEC;
                    if self.random() < MISCHIEF_CHANCE && rested {
                        self.scoot(false);
                        return;
                    }
                }
                if self.groom_on && self.idle >= GROOM_IDLE_SEC && self.clock >= self.next_groom {
                    let dice = self.random();
                    let what = match dice {
                        d if d < 0.35 => Groom::Paw,
                        d if d < 0.60 => Groom::Leg,
                        d if d < 0.85 => Groom::Scratch,
                        _ => Groom::Lips,
                    };
                    self.groom(what, Act::Sit);
                } else if self.idle >= BORED_SEC * self.pace {
                    self.go(Act::Sleepy);
                } else if self.curious >= 0.8 && self.clock - self.last_curious > 8.0 {
                    self.go(Act::Curious);
                }
            }
            Act::Sleepy | Act::Yawn if self.idle < 0.1 => self.go(Act::Sit),
            Act::Sleepy if t >= SLEEPY_SEC * self.pace => self.go(Act::Yawn),
            // 打完哈欠先拱起背伸个懒腰，再趴下；睡一阵也会起来伸一次，换个姿势接着睡。
            Act::Yawn if t >= YAWN_SEC * self.pace.max(0.3) => self.stretch_then(Act::Loaf),
            Act::Sleep if t >= self.nap => self.stretch_then(Act::Loaf),
            Act::Stretch if t >= STRETCH[3] => {
                // 趴下之前多半还要舔几下。
                let next = self.after_stretch;
                if next == Act::Loaf && self.groom_on && self.random() < 0.6 {
                    let what = if self.random() < 0.5 {
                        Groom::Paw
                    } else {
                        Groom::Leg
                    };
                    self.groom(what, next);
                } else {
                    self.go(next);
                }
            }
            // 舔着毛光标动了，马上停下；刚扑完舔嘴不受影响。
            Act::Groom if self.idle < 0.1 && self.groom != Groom::Lips => self.go(Act::Sit),
            Act::Groom if t >= self.groom.secs() => self.go(self.after_groom),
            // 跟随时光标在旁边小动不吵醒它；自由放置时没有追赶来叫醒，光标凑近就醒。
            Act::Loaf | Act::Drowsy | Act::Sleep
                if !s.follow_on && self.idle < 0.1 && s.gap < 60.0 =>
            {
                let asleep = self.act == Act::Sleep;
                if asleep {
                    self.anime(Anime::Puff);
                } else {
                    self.stretch_then(Act::Sit);
                }
            }
            Act::Loaf if t >= LOAF_SEC * self.pace => self.go(Act::Drowsy),
            Act::Drowsy if t >= DROWSY_SEC * self.pace => self.go(Act::Sleep),
            _ => {}
        }

        self.look(s);
        if self.clock >= self.blink_at + 0.13 {
            self.blink_at = self.clock + 3.0 + 2.0 * self.random();
        }
    }

    /// 开始梳理，完了接着做 `next`。
    pub fn groom(&mut self, what: Groom, next: Act) {
        self.groom = what;
        self.after_groom = next;
        self.next_groom = self.clock + what.secs() + 14.0 + 16.0 * self.random();
        self.go(Act::Groom);
    }

    /// 扑中了、被摸舒服了，舔舔嘴。
    pub fn lick_lips(&mut self) {
        if self.can_play() {
            self.groom(Groom::Lips, Act::Sit);
        }
    }

    fn stretch_then(&mut self, next: Act) {
        self.after_stretch = next;
        self.go(Act::Stretch);
    }

    /// 坐着没别的事，可以陪玩。
    pub fn can_play(&self) -> bool {
        matches!(
            self.act,
            Act::Sit
                | Act::Happy
                | Act::Curious
                | Act::Grumpy
                | Act::Innocent
                | Act::Sleepy
                | Act::Groom
                | Act::Mood(_)
                | Act::Relief(_)
        ) || matches!(self.act, Act::Anime(what)
            if what != Anime::Puff && !self.showing && !self.caught)
            || (matches!(self.act, Act::Trick(_) | Act::Special(_)) && !self.performing)
    }

    fn scoot_frame(&self) -> u8 {
        ((self.t / SCOOT_FRAME_SEC) as u32 % 4) as u8
    }

    fn notice_cursor(&mut self, dt: f64, s: &Senses) {
        // 桌面轻微震动会让光标跳一两个像素，累计超过 3 DIP 才算动过。
        let before = self.idle;
        self.idle += dt;
        self.drift += s.cursor_moved;
        // 只在刚满的那一刻记一次，免得抱完又要抱。
        self.missed |= self.anime_on && before < AWAY_SEC && self.idle >= AWAY_SEC;
        if self.drift > 3.0 {
            self.idle = 0.0;
            self.drift = 0.0;
            self.tilted = false;
            self.cried = false;
        } else if self.idle > 1.0 && s.cursor_moved == 0.0 {
            self.drift = 0.0;
        }
        if dt > 0.0 {
            let k = 1.0 - (-dt / 0.2).exp();
            self.cursor_speed += (s.cursor_moved / dt - self.cursor_speed) * k;
        }
        let teasing = s.gap < 90.0 && (20.0..260.0).contains(&self.cursor_speed);
        self.curious = if teasing {
            self.curious + dt
        } else {
            (self.curious - dt * 0.5).max(0.0)
        };
    }

    fn look(&mut self, s: &Senses) {
        let (dx, dy) = s.cursor;
        let side = if s.gap <= 0.0 {
            0.0
        } else {
            dx.abs() / dx.hypot(dy).max(1.0)
        };
        // 当前朝向多留一点余量，光标停在分界线上时不来回跳。
        let keep = |v: View| if self.view == v { 0.04 } else { 0.0 };
        let next = if side < 0.45 + keep(View::Front) {
            View::Front
        } else if side >= 0.93 - keep(View::Side) {
            View::Side
        } else {
            View::Quarter
        };
        if next != self.view && self.view_age >= 0.15 {
            self.view = next;
            self.view_age = 0.0;
        }
    }

    fn run(&mut self, dt: f64, step: (f64, f64)) {
        let dist = step.0.hypot(step.1);
        self.run_total += dist;
        self.run_dist += dist;
        self.run_wait += dt;
        if dist > 0.01 && (self.dir_age >= 0.12 || self.t <= dt) {
            let angle = step.1.abs().atan2(step.0.abs()).to_degrees();
            let limit = if self.dir == Dir::Side { 60.0 } else { 40.0 };
            let next = match (angle > limit, step.1 > 0.0) {
                (false, _) => Dir::Side,
                (true, true) => Dir::Down,
                (true, false) => Dir::Up,
            };
            if next != self.dir {
                self.dir = next;
                self.dir_age = 0.0;
            }
        }
        if self.run_dist >= RUN_FRAME_DIP && self.run_wait >= RUN_FRAME_SEC {
            self.run_frame = self.run_frame.wrapping_add(1);
            self.run_dist = 0.0;
            self.run_wait = 0.0;
        }
    }

    fn swing(&mut self, dt: f64, dx: f64) {
        if dt > 0.0 {
            self.swing += (dx / dt - self.swing) * (1.0 - (-dt / 0.08).exp());
        }
        self.swing_rest = if self.swing.abs() > 140.0 {
            0.0
        } else {
            self.swing_rest + dt
        };
        if self.swing.abs() > 250.0 && self.swing.signum() != self.swing_sign {
            if self.swing_sign != 0.0 {
                self.reversals.push(self.clock);
            }
            self.swing_sign = self.swing.signum();
        }
        let since = self.clock - 2.0;
        self.reversals.retain(|&at| at >= since);
        self.shaken |= self.reversals.len() >= 4;
    }

    pub fn frame(&self) -> Frame {
        let blink = (self.blink_at..self.blink_at + 0.13).contains(&self.clock);
        match self.act {
            Act::Sit if blink => Frame::SitBlink(self.view),
            Act::Sit => Frame::Sit(self.view),
            Act::Run => Frame::Run(self.dir, (self.run_frame % self.dir.frames()) as u8),
            Act::Jump => Frame::Jump(if self.t < CROUCH_SEC {
                0
            } else if self.t < CROUCH_SEC + AIR_SEC * 0.35 {
                1
            } else if self.t < CROUCH_SEC + AIR_SEC {
                2
            } else {
                3
            }),
            Act::Land => Frame::Jump(3),
            // 往右拎，身子和腿往左甩。
            Act::Held if self.swing > 140.0 => Frame::Held(0),
            Act::Held if self.swing < -140.0 => Frame::Held(2),
            Act::Held => {
                let beat = if self.swing_rest < 1.5 { 0.35 } else { 0.9 };
                Frame::Held(if ((self.t / beat) as u32).is_multiple_of(2) {
                    1
                } else {
                    3
                })
            }
            Act::Loaf if blink => Frame::LoafBlink,
            Act::Loaf => Frame::Loaf,
            Act::Drowsy => Frame::Drowsy,
            Act::Sleep => Frame::Sleep,
            Act::Happy => Frame::Happy,
            Act::Curious => Frame::Curious,
            Act::Surprised => Frame::Surprised,
            Act::Sleepy => Frame::Sleepy,
            Act::Yawn => Frame::Yawn,
            Act::Dizzy => Frame::Dizzy,
            Act::Grumpy => Frame::Grumpy,
            Act::Anime(what) => what.frame(self.t),
            Act::Trick(what) => what.frame(self.t),
            Act::Special(i) => Frame::Special(self.special_shot(i, self.t).0),
            Act::Squat => Frame::Squat(((self.t / 0.4) as u32 % 2) as u8),
            Act::Scoot => Frame::Scoot(self.scoot_frame()),
            Act::LookBack => Frame::LookBack,
            Act::Innocent => Frame::Innocent,
            Act::Groom => self.groom.frame(self.t),
            Act::Mood(Mood::Hot) if self.t >= MELT_SEC * self.pace => Frame::Hot(2),
            Act::Mood(Mood::Hot) => Frame::Hot(((self.t / 0.42) as u32 % 2) as u8),
            Act::Mood(Mood::Weak) => Frame::Full(2),
            Act::Mood(_) => Frame::Full(((self.t / 1.7) as u32 % 2) as u8),
            Act::Relief(Relief::Cooled) => Frame::Hot(3),
            Act::Relief(Relief::Charged) => Frame::Full(3),
            Act::Stretch => {
                let stage = STRETCH.iter().position(|&end| self.t < end).unwrap_or(3);
                Frame::Arch(stage as u8)
            }
        }
    }

    /// 离地高度，按猫身高度算。
    pub fn lift(&self) -> f64 {
        let v = (self.t - CROUCH_SEC) / AIR_SEC;
        let jump = if self.act == Act::Jump && (0.0..1.0).contains(&v) {
            4.0 * v * (1.0 - v) * JUMP_LIFT
        } else {
            0.0
        };
        let hop = match self.act {
            Act::Anime(what) => what.lift(self.t),
            Act::Trick(what) => what.lift(self.t),
            _ => 0.0,
        };
        self.lift + jump + hop
    }

    /// 呼吸：身体高度的变化比例。
    pub fn breath(&self) -> f64 {
        match self.act {
            Act::Sleep => 0.03 * (self.clock * 2.0).sin(),
            Act::Anime(what) => what.breath(self.t),
            Act::Trick(what) => what.breath(self.t),
            // 热得直喘；抖干身子；撑得慢慢起伏。
            Act::Mood(Mood::Hot) => 0.022 * (self.clock * 11.0).sin(),
            Act::Relief(Relief::Cooled) => 0.02 * (self.t * 42.0).sin() * (1.0 - self.t / 1.3),
            Act::Mood(Mood::Full) => 0.03 * (self.clock * 1.8).sin(),
            // 舔的时候一点一点的。
            Act::Groom if self.groom != Groom::Scratch => 0.014 * (self.t * 13.0).sin(),
            Act::Groom => 0.02 * (self.t * 35.0).sin(),
            // 背慢慢拱到最高再放下来。
            Act::Stretch if (STRETCH[0]..STRETCH[1]).contains(&self.t) => {
                let v = (self.t - STRETCH[0]) / (STRETCH[1] - STRETCH[0]);
                0.07 * (v * std::f64::consts::PI).sin()
            }
            Act::Run
            | Act::Jump
            | Act::Land
            | Act::Held
            | Act::Yawn
            | Act::Surprised
            | Act::Scoot => 0.0,
            // 使劲时微微发抖。
            Act::Squat => 0.012 * (self.clock * 45.0).sin(),
            _ => 0.012 * (self.clock * 2.4).sin(),
        }
    }

    /// 需要跟着屏幕刷新率画。
    pub fn is_lively(&self) -> bool {
        matches!(
            self.act,
            Act::Run
                | Act::Jump
                | Act::Land
                | Act::Held
                | Act::Squat
                | Act::Scoot
                | Act::Stretch
                | Act::Groom
                | Act::Anime(_)
                | Act::Trick(_)
                | Act::Special(_)
        ) || self.lift > 0.0
    }

    fn random(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        f64::from(self.rng) / f64::from(u32::MAX)
    }
}

/// 每个角色都有的画面（不含眼睛图层和专属动作），按 `index` 排列。
pub fn all_frames() -> Vec<Frame> {
    let mut v = Vec::new();
    for view in [View::Front, View::Quarter, View::Side] {
        v.extend([Frame::Sit(view), Frame::SitBlink(view)]);
    }
    v.extend((0..7).map(|i| Frame::Run(Dir::Side, i)));
    v.extend((0..8).map(|i| Frame::Run(Dir::Down, i)));
    v.extend((0..8).map(|i| Frame::Run(Dir::Up, i)));
    v.extend((0..4).map(Frame::Jump));
    v.extend((0..4).map(Frame::Held));
    v.extend([Frame::Loaf, Frame::LoafBlink, Frame::Drowsy, Frame::Sleep]);
    v.extend([
        Frame::Happy,
        Frame::Surprised,
        Frame::Curious,
        Frame::Sleepy,
    ]);
    v.extend([Frame::Yawn, Frame::Dizzy, Frame::Grumpy]);
    v.extend((0..2).map(Frame::Squat));
    v.extend((0..4).map(Frame::Scoot));
    v.extend([Frame::LookBack, Frame::Innocent]);
    v.extend((0..4).map(Frame::PatSide));
    v.extend((0..4).map(Frame::PatDown));
    v.extend((0..4).map(Frame::PatUp));
    v.extend([Frame::Back, Frame::BackQuarter]);
    v.extend((0..2).map(Frame::Pet));
    v.extend((0..2).map(Frame::Belly));
    v.extend((0..4).map(Frame::Hunt));
    v.extend((0..4).map(Frame::Arch));
    v.extend((0..4).map(Frame::Dash));
    v.extend((0..4).map(Frame::Trip));
    v.extend((0..8).map(Frame::Ball));
    v.extend((0..4).map(Frame::Lick));
    v.extend((0..4).map(Frame::Groom));
    v.extend((0..4).map(Frame::Hot));
    v.extend((0..4).map(Frame::Full));
    v.extend(
        Anime::ALL
            .into_iter()
            .flat_map(|a| [Frame::Anime(a, 0), Frame::Anime(a, 1)]),
    );
    v.extend(
        Trick::ALL
            .into_iter()
            .flat_map(|t| (0..t.count()).map(move |i| Frame::Trick(t, i))),
    );
    v
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const DT: f64 = 1.0 / 60.0;

    struct World {
        brain: Brain,
        seen: BTreeSet<Frame>,
        acts: Vec<Act>,
    }

    impl World {
        fn new() -> Self {
            Self {
                brain: Brain {
                    groom_on: false,
                    anime_on: false,
                    ..Brain::new(7, 1.0)
                },
                seen: BTreeSet::new(),
                acts: vec![Act::Sit],
            }
        }

        fn run(&mut self, secs: f64, s: impl Fn(f64) -> Senses) {
            for i in 0..(secs / DT).round() as u32 {
                self.brain.update(DT, &s(f64::from(i) * DT));
                self.seen.insert(self.brain.frame());
                if self.acts.last() != Some(&self.brain.act) {
                    self.acts.push(self.brain.act);
                }
            }
        }

        fn chase(&mut self, secs: f64, dir: (f64, f64)) {
            self.run(secs, |_| Senses {
                follow_on: true,
                chasing: true,
                gap: 300.0,
                cursor: (dir.0 * 300.0, dir.1 * 300.0),
                step: (dir.0 * 600.0 * DT, dir.1 * 600.0 * DT),
                ..Default::default()
            });
        }

        fn sit(&mut self, secs: f64, cursor: (f64, f64)) {
            self.run(secs, |_| still(cursor));
        }
    }

    fn still(cursor: (f64, f64)) -> Senses {
        Senses {
            follow_on: true,
            gap: 40.0,
            cursor,
            ..Default::default()
        }
    }

    fn shake(t: f64) -> Senses {
        Senses {
            follow_on: true,
            held: true,
            held_dx: 900.0 * (t * std::f64::consts::TAU * 2.5).cos() * DT,
            ..Default::default()
        }
    }

    #[test]
    fn a_full_day_shows_every_frame_that_is_not_for_playing() {
        let mut w = World::new();
        for dir in [(1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            w.chase(1.5, dir);
        }
        for cursor in [(0.0, -80.0), (60.0, 60.0), (80.0, 5.0)] {
            w.sit(12.0, cursor);
            // 光标偶尔动一下，猫就不会犯困。
            w.run(0.1, |_| Senses {
                cursor_moved: 5.0,
                ..still(cursor)
            });
        }
        w.run(2.0, |_| Senses {
            cursor_moved: 100.0 * DT,
            ..still((60.0, 60.0))
        });
        w.brain.click();
        w.sit(2.0, (60.0, 60.0));
        w.run(2.0, shake);
        w.run(2.0, |_| Senses {
            held: true,
            follow_on: true,
            ..Default::default()
        });
        w.sit(4.0, (60.0, 60.0));
        w.brain.scoot(true);
        w.sit(9.0, (60.0, 60.0));
        w.brain.show_all();
        w.sit(24.0, (60.0, 60.0));
        w.brain.go(Act::Drowsy);
        w.chase(1.0, (1.0, 0.0));
        for (mood, relief) in [
            (Mood::Hot, Some(Relief::Cooled)),
            (Mood::Full, None),
            (Mood::Weak, Some(Relief::Charged)),
        ] {
            // 光标偶尔动一下，免得它先睡着。
            for _ in 0..3 {
                w.run(0.1, |_| Senses {
                    cursor_moved: 5.0,
                    mood,
                    ..still((60.0, 60.0))
                });
                w.run(10.0, |_| Senses {
                    mood,
                    ..still((60.0, 60.0))
                });
            }
            w.run(DT, |_| Senses {
                relief,
                ..still((60.0, 60.0))
            });
            w.sit(1.5, (60.0, 60.0));
        }
        for what in [Groom::Lips, Groom::Paw, Groom::Leg, Groom::Scratch] {
            w.brain.groom(what, Act::Sit);
            w.sit(what.secs() + 0.1, (60.0, 60.0));
            assert_ne!(w.brain.act, Act::Groom, "{what:?}");
        }
        w.sit(60.0, (60.0, 60.0));
        assert_eq!(w.brain.act, Act::Sleep);
        w.chase(1.0, (1.0, 0.0));

        let used: BTreeSet<usize> = w.seen.iter().map(|f| f.index()).collect();
        let missing: Vec<usize> = (0..56)
            .chain(78..82)
            .chain(98..130)
            .filter(|i| !used.contains(i))
            .collect();
        assert!(missing.is_empty(), "没出现过: {missing:?}");
        assert_eq!(used.len(), w.seen.len(), "两个动作用了同一帧");
    }

    #[test]
    fn falls_asleep_step_by_step_and_is_startled_awake() {
        let mut w = World::new();
        w.sit(45.0, (60.0, 60.0));
        w.chase(1.0, (1.0, 0.0));
        w.sit(0.2, (60.0, 60.0));
        use Act::*;
        assert_eq!(
            w.acts,
            [
                Sit,
                Sleepy,
                Yawn,
                Stretch,
                Loaf,
                Drowsy,
                Sleep,
                Anime(crate::anime::Anime::Puff),
                Sit,
                Run,
                Happy
            ]
        );
    }

    #[test]
    fn small_cursor_moves_nearby_do_not_wake_it_but_do_stop_a_yawn() {
        let nudge = |_| Senses {
            cursor_moved: 4.0,
            ..still((60.0, 60.0))
        };
        let mut w = World::new();
        w.sit(45.0, (60.0, 60.0));
        w.run(0.5, nudge);
        assert_eq!(w.brain.act, Act::Sleep);

        let mut w = World::new();
        w.sit(21.0, (60.0, 60.0));
        assert_eq!(w.brain.act, Act::Sleepy);
        w.run(0.1, nudge);
        assert_eq!(w.brain.act, Act::Sit);
    }

    #[test]
    fn without_following_a_cursor_coming_close_wakes_it() {
        let mut w = World::new();
        let far = |_| Senses {
            gap: 500.0,
            cursor: (500.0, 0.0),
            ..Default::default()
        };
        w.run(45.0, far);
        assert_eq!(w.brain.act, Act::Sleep);
        w.run(1.0, |t| Senses {
            cursor_moved: 5.0,
            ..far(t)
        });
        assert_eq!(w.brain.act, Act::Sleep);
        w.run(0.1, |_| Senses {
            cursor_moved: 5.0,
            gap: 30.0,
            ..Default::default()
        });
        assert_eq!(w.brain.act, Act::Anime(Anime::Puff));
    }

    #[test]
    fn a_click_jumps_once_and_lands() {
        let mut w = World::new();
        w.brain.click();
        let mut top: f64 = 0.0;
        for _ in 0..120 {
            w.brain.update(DT, &still((60.0, 60.0)));
            top = top.max(w.brain.lift());
        }
        assert!((top - JUMP_LIFT).abs() < 0.01);
        assert_eq!(w.brain.lift(), 0.0);
        assert_eq!(w.brain.act, Act::Sit);
    }

    #[test]
    fn only_real_shaking_makes_it_dizzy_and_repeated_lifting_makes_it_grumpy() {
        let carry = |_| Senses {
            held: true,
            held_dx: 500.0 * DT,
            ..Default::default()
        };
        let mut w = World::new();
        w.run(1.0, carry);
        w.sit(0.5, (60.0, 60.0));
        assert_eq!(w.brain.act, Act::Sit);
        for _ in 0..2 {
            w.run(0.5, carry);
            w.sit(0.3, (60.0, 60.0));
        }
        assert_eq!(w.brain.act, Act::Anime(Anime::Jitome), "第三次先嫌弃");
        for _ in 0..2 {
            w.run(0.5, carry);
            w.sit(0.3, (60.0, 60.0));
        }
        assert_eq!(w.brain.act, Act::Grumpy, "第五次就生气");

        let mut w = World::new();
        w.run(2.0, shake);
        w.sit(0.5, (60.0, 60.0));
        assert_eq!(w.brain.act, Act::Dizzy);
        assert!(w.brain.blocks_chase());
    }

    #[test]
    fn scooting_plays_through_and_drags_the_whole_way() {
        let mut w = World::new();
        w.brain.scoot(true);
        let mut dragged = 0.0;
        for i in 0..(8.0 / DT) as u32 {
            // 菜单里点的，光标一直在动也演完。
            let s = Senses {
                cursor_moved: 3.0,
                ..still((60.0, 60.0))
            };
            w.brain.update(DT, &s);
            dragged += w.brain.push;
            if w.acts.last() != Some(&w.brain.act) {
                w.acts.push(w.brain.act);
            }
            assert!(i > 5 || w.brain.blocks_chase());
        }
        use Act::*;
        assert_eq!(w.acts[..6], [Sit, Squat, Scoot, LookBack, Innocent, Sit]);
        assert!((dragged - SCOOT_DIP).abs() < 6.0, "{dragged}");
    }

    #[test]
    fn caught_in_the_act_it_freezes_then_runs_over() {
        for wait in [0.8, 3.0] {
            let mut w = World::new();
            w.sit(1.0, (60.0, 60.0));
            w.brain.scoot(false);
            w.sit(wait, (60.0, 60.0));
            w.run(0.1, |_| Senses {
                cursor_moved: 6.0,
                ..still((60.0, 60.0))
            });
            assert_eq!(w.brain.act, Act::Surprised, "{wait}");
            w.chase(1.0, (1.0, 0.0));
            assert_eq!(w.brain.act, Act::Run);
        }
    }

    #[test]
    fn mischief_happens_only_when_left_alone_and_rarely() {
        let (mut tries, mut hits) = (0, 0);
        for seed in 1..400u32 {
            let mut b = Brain::new(seed.wrapping_mul(2_654_435_761), 1.0);
            b.groom_on = false;
            b.anime_on = false;
            let mut when = None;
            for i in 0..(19.0 / 0.05) as u32 {
                b.update(0.05, &still((60.0, 60.0)));
                if b.act == Act::Squat {
                    when = when.or(Some(f64::from(i) * 0.05));
                }
            }
            tries += 1;
            if let Some(at) = when {
                hits += 1;
                assert!((9.5..11.0).contains(&at), "{at}");
            }
        }
        let share = f64::from(hits) / f64::from(tries);
        assert!((0.15..0.35).contains(&share), "{share}");

        // 刚蹭过，10 分钟内不再来；光标一直动也不会来。
        let mut b = Brain::new(3, 1.0);
        b.scoot(true);
        let mut count = 0;
        for i in 0..(590.0 / 0.05) as u32 {
            let nudge = if i % 300 == 0 { 9.0 } else { 0.0 };
            let was = b.act;
            b.update(
                0.05,
                &Senses {
                    cursor_moved: nudge,
                    ..still((60.0, 60.0))
                },
            );
            count += u32::from(b.act == Act::Squat && was != Act::Squat);
        }
        assert_eq!(count, 0);
    }

    #[test]
    fn a_long_sleep_is_broken_by_a_stretch_and_then_goes_on() {
        let mut w = World::new();
        w.sit(150.0, (60.0, 60.0));
        use Act::*;
        assert_eq!(
            w.acts[..10],
            [
                Sit, Sleepy, Yawn, Stretch, Loaf, Drowsy, Sleep, Stretch, Loaf, Drowsy
            ]
        );
        // 伸到一半光标跑了，立刻去追。
        let mut w = World::new();
        w.sit(24.5, (60.0, 60.0));
        assert_eq!(w.brain.act, Stretch);
        w.chase(0.1, (1.0, 0.0));
        assert_eq!(w.brain.act, Run);
    }

    #[test]
    fn it_grooms_now_and_then_when_left_alone_and_stops_when_the_cursor_moves() {
        let mut kinds = Vec::new();
        let mut before_loaf = 0;
        for seed in 1..60u32 {
            let mut b = Brain::new(seed.wrapping_mul(2_654_435_761), 1.0);
            let mut last = b.act;
            for i in 0..(30.0 / 0.05) as u32 {
                b.update(0.05, &still((60.0, 60.0)));
                if b.act == Act::Groom && last != Act::Groom {
                    assert!(f64::from(i) * 0.05 >= GROOM_IDLE_SEC);
                    if !kinds.contains(&b.groom) {
                        kinds.push(b.groom);
                    }
                    before_loaf += u32::from(last == Act::Stretch);
                }
                last = b.act;
            }
        }
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        assert!((15..55).contains(&before_loaf), "{before_loaf}");

        // 光标一动就停；正在追就直接跑。
        let mut w = World::new();
        w.sit(1.0, (60.0, 60.0));
        w.brain.groom(Groom::Leg, Act::Sit);
        w.sit(1.0, (60.0, 60.0));
        w.run(0.1, |_| Senses {
            cursor_moved: 5.0,
            ..still((60.0, 60.0))
        });
        assert_eq!(w.brain.act, Act::Sit);
        w.brain.groom(Groom::Scratch, Act::Sit);
        w.chase(0.05, (1.0, 0.0));
        assert_eq!(w.brain.act, Act::Run);
        assert!(!w.brain.blocks_chase());
    }

    #[test]
    fn computer_moods_show_while_sitting_and_never_get_in_the_way_of_running() {
        let with = |mood, relief| {
            move |_| Senses {
                mood,
                relief,
                ..still((60.0, 60.0))
            }
        };
        let mut w = World::new();
        w.run(30.0, with(Mood::Hot, None));
        assert_eq!(w.brain.act, Act::Mood(Mood::Hot));
        assert_eq!(w.brain.frame(), Frame::Hot(2), "热久了瘫下");
        assert!(w.brain.can_play());
        // 跑起来照跑，停下还是热。
        w.run(0.1, |_| Senses {
            chasing: true,
            step: (5.0, 0.0),
            ..with(Mood::Hot, None)(0.0)
        });
        assert_eq!(w.brain.act, Act::Run);
        w.run(1.5, with(Mood::Hot, None));
        assert_eq!(w.brain.act, Act::Mood(Mood::Hot));
        w.run(DT, with(Mood::Fine, Some(Relief::Cooled)));
        assert_eq!(w.brain.act, Act::Relief(Relief::Cooled));
        w.sit(1.5, (60.0, 60.0));
        assert!(!matches!(w.brain.act, Act::Mood(_) | Act::Relief(_)));

        // 睡着了也会热醒。
        let mut w = World::new();
        w.sit(45.0, (60.0, 60.0));
        assert_eq!(w.brain.act, Act::Sleep);
        w.run(0.1, with(Mood::Hot, None));
        assert_eq!(w.brain.act, Act::Mood(Mood::Hot));

        // 撑着的样子一次只演 12 秒，一分钟里占不到一半。
        let mut w = World::new();
        let mut full = 0;
        for i in 0..(114.0 / DT) as u32 {
            let nudge = if i % 600 == 0 { 5.0 } else { 0.0 };
            w.brain.update(
                DT,
                &Senses {
                    cursor_moved: nudge,
                    ..with(Mood::Full, None)(0.0)
                },
            );
            full += u32::from(w.brain.act == Act::Mood(Mood::Full));
        }
        let share = f64::from(full) * DT / 114.0;
        assert!((0.15..0.30).contains(&share), "{share}");
    }

    #[test]
    fn the_show_plays_all_eight_in_order_even_if_the_cursor_moves() {
        let mut w = World::new();
        w.brain.show_all();
        w.run(24.0, |_| Senses {
            cursor_moved: 3.0,
            chasing: true,
            ..still((60.0, 60.0))
        });
        let shown: Vec<Anime> = w
            .acts
            .iter()
            .filter_map(|a| match a {
                Act::Anime(what) => Some(*what),
                _ => None,
            })
            .collect();
        assert_eq!(shown, Anime::ALL);
        assert_eq!(w.brain.act, Act::Run, "演完就去追");
        // 演到一半被拎起来，就不接着演了。
        w.brain.show_all();
        w.sit(1.0, (60.0, 60.0));
        w.run(0.5, |_| Senses {
            held: true,
            ..Default::default()
        });
        w.sit(1.0, (60.0, 60.0));
        assert!(!w.brain.showing && !matches!(w.brain.act, Act::Anime(_)));
    }

    #[test]
    fn asking_for_tricks_goes_through_all_of_them_even_if_the_cursor_moves() {
        let mut w = World::new();
        let moving = |_| Senses {
            cursor_moved: 3.0,
            chasing: true,
            ..still((60.0, 60.0))
        };
        for what in Trick::ALL {
            w.brain.perform();
            assert_eq!(w.brain.act, Act::Trick(what));
            w.run(what.secs() - 0.1, moving);
            assert_eq!(w.brain.act, Act::Trick(what), "演完之前不去追");
            assert!(!w.brain.can_play());
            w.run(0.3, moving);
            assert_eq!(w.brain.act, Act::Run, "演完就去追");
        }
        w.brain.perform();
        assert_eq!(w.brain.act, Act::Trick(Trick::Wave), "从头再来");
        // 演到一半被拎起来就停。
        w.run(0.5, |_| Senses {
            held: true,
            ..Default::default()
        });
        w.sit(1.0, (60.0, 60.0));
        assert!(!w.brain.performing && !matches!(w.brain.act, Act::Trick(_)));
    }

    #[test]
    fn pets_respond_to_what_happens_on_the_card() {
        for (to, act) in [
            (Reaction::Greet, Act::Trick(Trick::Wave)),
            (Reaction::Look, Act::Curious),
            (Reaction::Keep, Act::Happy),
            (Reaction::Drop, Act::Anime(Anime::Tsun)),
            (Reaction::Farewell, Act::Trick(Trick::Wave)),
            (Reaction::Eureka, Act::Anime(Anime::Tilt)),
            (Reaction::Fail, Act::Dizzy),
        ] {
            let mut w = World::new();
            w.brain.react(to);
            assert_eq!(w.brain.act, act);
            w.sit(0.3, (60.0, 60.0));
            assert_eq!(w.brain.act, act, "{to:?} 一闪就没了");
            w.sit(8.0, (60.0, 60.0));
            assert_ne!(w.brain.act, act, "{to:?} 停不下来");
            // 睡着时也会醒来看。
            w.brain.go(Act::Sleep);
            w.brain.react(to);
            assert_eq!(w.brain.act, act);
            // 被拎着时顾不上。
            w.brain.go(Act::Held);
            w.brain.react(to);
            assert_eq!(w.brain.act, Act::Held);
        }
    }

    #[test]
    fn pets_keep_company_until_told_to_stop() {
        let mut w = World::new();
        let with = |w: &mut World, secs: f64, what| {
            for _ in 0..(secs / DT) as u32 {
                w.brain.accompany(what);
                w.sit(DT, (60.0, 60.0));
            }
            w.brain.act
        };
        let (read, music) = (Some(Trick::Read), Some(Trick::Music));
        // 比平时演一遍久得多。
        assert_eq!(with(&mut w, 30.0, music), Act::Trick(Trick::Music));
        assert_eq!(with(&mut w, 1.0, read), Act::Trick(Trick::Read));
        // 中间的反应先演完再接着陪。
        w.brain.react(Reaction::Keep);
        assert_eq!(with(&mut w, 0.3, read), Act::Happy);
        assert_eq!(with(&mut w, 2.0, read), Act::Trick(Trick::Read));
        assert_eq!(with(&mut w, 0.1, None), Act::Sit);
        // 要追光标就先去追。
        with(&mut w, 1.0, music);
        w.chase(0.5, (1.0, 0.0));
        assert_eq!(w.brain.act, Act::Run);
    }

    #[test]
    fn a_character_with_its_own_acts_shows_them_first_and_drops_them_when_swapped() {
        let skin = Skin::ALL
            .into_iter()
            .find(|s| !s.specials().is_empty())
            .unwrap();
        let mut w = World::new();
        w.brain.set_skin(skin);
        for (i, shots) in skin.specials().iter().enumerate() {
            w.brain.perform();
            assert_eq!(w.brain.act, Act::Special(i as u8));
            let mut seen = Vec::new();
            for _ in 0..(30.0 / DT) as u32 {
                if let Frame::Special(n) = w.brain.frame()
                    && seen.last() != Some(&n)
                {
                    seen.push(n);
                }
                w.sit(DT, (60.0, 60.0));
                if w.brain.act == Act::Sit {
                    break;
                }
            }
            let planned: Vec<u8> = shots.iter().map(|s| s.0).collect();
            assert_eq!(seen, planned, "按登记的顺序演完");
            assert_eq!(w.brain.act, Act::Sit);
        }
        w.brain.perform();
        assert_eq!(w.brain.act, Act::Trick(Trick::Wave), "专属的演完接着通用的");
        w.brain.set_skin(Skin::Cat);
        w.brain.set_skin(skin);
        w.brain.perform();
        assert_eq!(w.brain.act, Act::Special(0));
        w.brain.set_skin(Skin::Cat);
        assert_eq!(w.brain.act, Act::Sit);
        assert!(!w.brain.performing);
    }

    #[test]
    fn bored_pets_do_tricks_on_their_own_but_drop_them_to_chase() {
        let mut seen = BTreeSet::new();
        for seed in 1..80u32 {
            let mut w = World::new();
            w.brain = Brain {
                groom_on: false,
                ..Brain::new(seed.wrapping_mul(2_654_435_761), 1.0)
            };
            // 刚启动不演；停了一阵才演。
            w.sit(11.0, (60.0, 200.0));
            assert!(!w.acts.iter().any(|a| matches!(a, Act::Trick(_))));
            for _ in 0..(12.0 / DT) as u32 {
                w.sit(DT, (60.0, 200.0));
                if matches!(w.brain.act, Act::Trick(_)) {
                    break;
                }
            }
            if let Act::Trick(what) = w.brain.act {
                seen.insert(what);
                assert!(w.brain.can_play());
                w.chase(0.1, (1.0, 0.0));
                assert_eq!(w.brain.act, Act::Run, "自己演的，光标一动就去追");
            }
        }
        assert_eq!(seen.len(), Trick::ALL.len(), "{seen:?}");
    }

    #[test]
    fn anime_moments_come_from_the_right_situations() {
        let with_anime = |seed: u32| {
            let mut w = World::new();
            w.brain = Brain {
                groom_on: false,
                ..Brain::new(seed, 1.0)
            };
            w
        };
        // 停在它旁边：有时歪头；一直没人理：有时哭，你一动就笑。
        let (mut tilts, mut tears) = (0, 0);
        for seed in 1..60u32 {
            let mut w = with_anime(seed.wrapping_mul(2_654_435_761));
            w.sit(19.0, (60.0, 60.0));
            tilts += u32::from(w.acts.contains(&Act::Anime(Anime::Tilt)));
            if w.acts.contains(&Act::Anime(Anime::Teary)) {
                tears += 1;
            }
            assert!(!w.acts.contains(&Act::Anime(Anime::Glance)), "跟随时不走开");
        }
        assert!((15..45).contains(&tilts), "{tilts}");
        assert!((8..40).contains(&tears), "{tears}");
        let mut w = with_anime(5);
        w.sit(1.0, (60.0, 60.0));
        w.brain.anime(Anime::Teary);
        w.sit(1.0, (60.0, 60.0));
        w.run(0.1, |_| Senses {
            cursor_moved: 6.0,
            ..still((60.0, 60.0))
        });
        assert_eq!(w.brain.act, Act::Happy);

        // 蹭屁股被抓包，捂脸，然后还是会来追。
        let mut w = with_anime(5);
        w.sit(1.0, (60.0, 60.0));
        w.brain.scoot(false);
        w.sit(1.0, (60.0, 60.0));
        w.run(0.1, |_| Senses {
            cursor_moved: 6.0,
            ..still((60.0, 60.0))
        });
        w.chase(2.5, (1.0, 0.0));
        assert!(
            w.acts
                .ends_with(&[Act::Surprised, Act::Anime(Anime::Shy), Act::Sit, Act::Run]),
            "{:?}",
            w.acts
        );

        // 离开很久再回来，追到之后要抱抱，只要一次。
        let mut w = with_anime(5);
        w.sit(320.0, (60.0, 60.0));
        w.acts.clear();
        for _ in 0..2 {
            w.chase(2.0, (1.0, 0.0));
            w.run(1.0, |_| Senses {
                cursor_moved: 1.0,
                ..still((60.0, 60.0))
            });
        }
        let hugs = w
            .acts
            .iter()
            .filter(|a| **a == Act::Anime(Anime::Hug))
            .count();
        assert_eq!(hugs, 1, "{:?}", w.acts);

        // 自由放置时走开几步再回头。
        let mut w = with_anime(5);
        let mut walked = 0.0;
        for i in 0..(60.0 / DT) as u32 {
            let nudge = if i % 840 == 0 { 5.0 } else { 0.0 };
            let s = Senses {
                follow_on: false,
                cursor_moved: nudge,
                gap: 300.0,
                ..still((340.0, 0.0))
            };
            w.brain.update(DT, &s);
            walked += w.brain.push;
        }
        assert!(walked >= 55.0, "{walked}");
    }

    #[test]
    fn playing_keeps_it_awake_and_pauses_its_own_moods() {
        let mut w = World::new();
        w.run(60.0, |_| Senses {
            playing: true,
            ..still((60.0, 60.0))
        });
        assert_eq!(w.acts, [Act::Sit]);
    }

    #[test]
    fn view_does_not_flicker_on_the_boundary() {
        let mut w = World::new();
        let mut changes = 0;
        let mut last = w.brain.view;
        for i in 0..600 {
            let wobble = if i % 2 == 0 { 0.44 } else { 0.46 };
            w.brain.update(DT, &still((100.0 * wobble, 89.0)));
            changes += u32::from(w.brain.view != last);
            last = w.brain.view;
        }
        assert!(changes <= 1, "{changes}");
    }

    #[test]
    fn run_frames_advance_with_distance_and_are_capped() {
        for (speed, want) in [(120.0, 10.0), (900.0, 30.0)] {
            let mut b = Brain::new(1, 1.0);
            let n = 240.0;
            for _ in 0..(n as u32 * 2) {
                b.update(
                    1.0 / n,
                    &Senses {
                        follow_on: true,
                        chasing: true,
                        step: (speed / n, 0.0),
                        ..Default::default()
                    },
                );
            }
            let fps = f64::from(b.run_frame) / 2.0;
            assert!((fps - want).abs() < 2.0, "{speed}: {fps}");
        }
    }
}
