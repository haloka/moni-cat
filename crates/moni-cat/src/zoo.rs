//! 动物园在 Windows 上的总控：进出房间、发射键、把对局接到自己的猫和画面上。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_RCONTROL};

use crate::arena::{Arena, VEIL_ALPHA};
use crate::menu::{Act, ZooState};
use crate::panel::{Do, Event as Press};
use crate::web::{fetch, forget_secret, save_secret, saved_secret};
use crate::zoo_window::{Reach, RoomView, ZooWindow, explain};
use moni_core::brain::Frame;
use moni_core::follow::{Monitor, monitor_at};
use moni_core::manners::{Manners, Signs};
use moni_core::skin::Skin;
use moni_core::text::text;
use moni_core::zoo::No;
use moni_core::zoo::bot::Bot;
use moni_core::zoo::game::{COUNTDOWN_MS, Calm, Fire, Game, Input, Out, Phase};
use moni_core::zoo::level::{level_of, next_xp};
use moni_core::zoo::show::{People, Person, Show};
use moni_core::zoo::view::View;
use moni_net::hub::{Board, HUB, Http, Hub, HubKeys, Joined, Local, Roster, Why, find_code, now};
use moni_net::session::{News, Session, Ticket};
use moni_net::{Keys, decode, encode};

/// 在线却这么久还没连上，就告诉用户连不上。
const UNREACHABLE: Duration = Duration::from_secs(12);
/// 鼠标在另一块屏幕上待这么久，动物园才跟过去。
const FOLLOW_SCREEN: Duration = Duration::from_millis(1200);

/// 开发和测试用的开关，平时都是空的。见 `docs/zoo/README.md`。
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// 多开：另一份名字，钥匙、设置和数据都分开。
    pub profile: Option<String>,
    /// 连本机的 imehub，以及它的公钥。
    pub hub: Option<(String, String)>,
    /// 一打开就加入：房间码和名字。
    pub join: Option<(String, String)>,
    /// 自己的猫由电脑带着打。
    pub auto: bool,
    /// 一打开就应战，键盘鼠标照常由人操作。
    pub fight: bool,
    /// 什么窗口都不显示，只在后台陪着测。
    pub quiet: bool,
    /// 房间里有别人应战就自动开局，一局接一局。
    pub start: bool,
    /// 每秒把对局记一行到这个文件。
    pub log: Option<PathBuf>,
    /// 投屏和截图里也看得到。
    pub visible: bool,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

pub fn options() -> &'static Options {
    OPTIONS.get_or_init(Options::default)
}

impl Options {
    /// 从参数里取走 `--zoo-…`，剩下的照旧。写错了返回空。
    pub fn take<'a>(args: &[&'a str]) -> Option<Vec<&'a str>> {
        let (mut o, mut rest) = (Self::default(), Vec::new());
        let (mut url, mut key, mut code, mut name) = (None, None, None, None);
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = || it.next().map(|v| (*v).to_owned());
            match arg {
                "--zoo-profile" => {
                    let plain = |p: &String| {
                        (1..=20).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric())
                    };
                    o.profile = Some(value().filter(plain)?);
                }
                "--zoo-hub" => url = Some(value().filter(|u| u.starts_with("http://127.0.0.1:"))?),
                "--zoo-key" => key = Some(value()?),
                "--zoo-code" => code = Some(value()?),
                "--zoo-name" => name = Some(value()?),
                "--zoo-log" => o.log = Some(value()?.into()),
                "--zoo-auto" => o.auto = true,
                "--zoo-fight" => o.fight = true,
                "--zoo-quiet" => o.quiet = true,
                "--zoo-start" => o.start = true,
                "--zoo-visible" => o.visible = true,
                _ => rest.push(arg),
            }
        }
        // 换服务器时一定要给公钥；换的只能是本机的。
        o.hub = match (url, key) {
            (Some(u), Some(k)) => Some((u, k)),
            (None, None) => None,
            _ => return None,
        };
        o.join = match (code, name) {
            (Some(c), Some(n)) => Some((c, n)),
            (None, None) => None,
            _ => return None,
        };
        let _ = OPTIONS.set(o);
        Some(rest)
    }
}

/// 数据放在哪。多开时各放各的。
pub fn data_dir() -> Option<PathBuf> {
    let name = match &options().profile {
        Some(p) => format!("MoniCat-{p}"),
        None => "MoniCat".to_owned(),
    };
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(name))
}

fn secret_name() -> String {
    let profile = options().profile.as_deref().unwrap_or("default");
    format!("MoniCat Zoo/{profile}")
}

/// 用系统的联网，照系统的代理和证书。
struct Web;

impl Http for Web {
    fn post(&self, url: &str, token: Option<&str>, body: &str) -> Option<(u16, Vec<u8>)> {
        if url.starts_with("http://") {
            return Local.post(url, token, body);
        }
        let mut headers = vec![("Content-Type", "application/json".to_owned())];
        if let Some(token) = token {
            headers.push(("Authorization", format!("Bearer {token}")));
        }
        fetch(url, &headers, Some(body))
    }
}

fn hub() -> Result<Hub, String> {
    Ok(match &options().hub {
        Some((url, key)) => {
            let keys = HubKeys::parse([key.as_str()]).ok_or("--zoo-key 的格式不对")?;
            Hub::new(Box::new(Web), url, keys)
        }
        None => Hub::new(Box::new(Web), HUB, HubKeys::default()),
    })
}

/// 钥匙和房间凭证，存在系统的凭据管理器里。
struct Secret {
    seed: [u8; 32],
    ticket: Option<Ticket>,
}

impl Secret {
    fn load() -> Option<Self> {
        let v: Value = serde_json::from_str(&saved_secret(&secret_name())?).ok()?;
        let seed = decode(v["seed"].as_str()?)?.try_into().ok()?;
        let ticket = (|| {
            Some(Ticket {
                room: v["room"].as_str()?.to_owned(),
                no: No::try_from(v["no"].as_u64()?).ok()?,
                token: v["token"].as_str()?.to_owned(),
            })
        })();
        Some(Self { seed, ticket })
    }

    fn save(&self) -> Result<(), String> {
        let mut v = json!({"seed": encode(&self.seed)});
        if let Some(t) = &self.ticket {
            v["room"] = json!(t.room);
            v["no"] = json!(t.no);
            v["token"] = json!(t.token);
        }
        save_secret(&secret_name(), &v.to_string())
    }
}

#[derive(Clone, Debug)]
struct Settings {
    name: String,
    board: bool,
    /// 灰层：0 关，1 淡，2 浓。
    veil: u8,
    right_key: bool,
}

impl Settings {
    fn file() -> Option<PathBuf> {
        Some(data_dir()?.join("zoo").join("settings.json"))
    }

    fn load() -> Self {
        let v: Value = Self::file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            name: v["name"].as_str().unwrap_or_default().to_owned(),
            board: v["board"].as_bool().unwrap_or(true),
            veil: v["veil"].as_u64().map_or(1, |n| n.min(2) as u8),
            right_key: v["right_key"].as_bool().unwrap_or(false),
        }
    }

    fn save(&self) {
        let v = json!({"name": self.name, "board": self.board, "veil": self.veil,
                       "right_key": self.right_key});
        let Some(file) = Self::file() else {
            return;
        };
        let made = file.parent().map(std::fs::create_dir_all);
        if let Err(err) = made.transpose().and(std::fs::write(&file, v.to_string())) {
            eprintln!("{}: {err}", text().zoo.failed);
        }
    }
}

/// 每个键一位，按着是 1。
type Keyboard = [u64; 4];

/// 一个键从按下到松开。
#[derive(Default)]
struct Trigger {
    down: bool,
    /// 这次按着时碰过别的键，当作快捷键。
    spoiled: bool,
    /// 按下发射键时就已经按着的键，有的键盘会一直报某个键按着。
    before: Keyboard,
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: 只读按键现在的状态。
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

/// 除了 Ctrl、Alt 和鼠标键，哪些键按着。只在按住发射键时看，不记下来。
fn others() -> Keyboard {
    let mut all = Keyboard::default();
    for key in 8..=0xFE_u16 {
        if !matches!(key, 0x11 | 0x12 | 0xA2..=0xA5) && is_down(VIRTUAL_KEY(key)) {
            all[usize::from(key) / 64] |= 1 << (key % 64);
        }
    }
    all
}

impl Trigger {
    fn poll(&mut self, right_key: bool, ctrl: bool, alt: bool) -> Fire {
        let down = if right_key {
            is_down(VK_RCONTROL)
        } else {
            ctrl && alt
        };
        self.change(down, if down { others() } else { Keyboard::default() })
    }

    fn change(&mut self, down: bool, others: Keyboard) -> Fire {
        match (std::mem::replace(&mut self.down, down), down) {
            (false, true) => {
                self.before = others;
                self.spoiled = false;
                Fire::Press
            }
            (true, true) => {
                let new = others
                    .iter()
                    .zip(self.before)
                    .any(|(now, was)| now & !was != 0);
                if new && !self.spoiled {
                    self.spoiled = true;
                    return Fire::Cancel;
                }
                Fire::None
            }
            (true, false) if !self.spoiled => Fire::Release,
            _ => Fire::None,
        }
    }
}

/// 这一帧外面的情况。
pub struct Around {
    pub dt: f64,
    pub cursor: (i32, i32),
    pub ctrl: bool,
    pub alt: bool,
    /// 键盘按下、抬起了几次。
    pub keys: u32,
    pub touched: bool,
    /// 全屏看视频、锁屏、正拎着猫或者开着菜单。
    pub away: bool,
    /// 全屏时整个不显示。
    pub hidden: bool,
    /// 平时自己的猫在屏幕的哪里、什么画面。
    pub at: (f64, f64),
    pub frame: Frame,
    pub left: bool,
    pub lift: f64,
    pub skin: Skin,
}

/// 应战时自己的猫照这个来。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battle {
    pub at: (f64, f64),
    pub frame: Frame,
    pub right: bool,
    pub size_px: u32,
    pub opacity: f64,
    /// 动作要来得快，不慢慢过渡。
    pub snap: bool,
}

struct Room {
    session: Session,
    roster: Option<Arc<Roster>>,
    game: Game,
    show: Show,
    people: People,
    linked: BTreeSet<No>,
    /// 从什么时候起在线却没连上。
    waiting: BTreeMap<No, Instant>,
    hub_ok: bool,
    board: Option<Board>,
    level: u32,
    /// 这一局开始前一共多少经验、今天有多少，结算时画升级用。
    xp: Option<(u32, u32)>,
    view: View,
    monitor: Monitor,
    elsewhere: Option<Instant>,
}

/// 正在后台加入房间。
struct Joining {
    keys: Keys,
    name: String,
    answer: Receiver<Result<Joined, Why>>,
}

pub struct Zoo {
    instance: HINSTANCE,
    settings: Settings,
    window: Option<ZooWindow>,
    arena: Option<Arena>,
    joining: Option<Joining>,
    room: Option<Room>,
    fight: bool,
    trigger: Trigger,
    manners: Manners,
    bot: Option<Bot>,
    logged: Instant,
    ticked: Instant,
    /// 出了房间，还没告诉用户为什么。
    note: Option<Why>,
    /// 自己的专属按键在自检里不读键盘。
    testing: bool,
}

impl Zoo {
    pub fn new(instance: HINSTANCE, testing: bool) -> Self {
        Self {
            instance,
            settings: Settings::load(),
            window: None,
            arena: None,
            joining: None,
            room: None,
            fight: false,
            trigger: Trigger::default(),
            manners: Manners::default(),
            bot: options().auto.then(|| Bot::new(crate::app::seed())),
            logged: Instant::now(),
            ticked: Instant::now(),
            note: None,
            testing,
        }
    }

    /// 上次在哪个房间，打开程序就回去。
    pub fn resume(&mut self, monitors: &[Monitor]) {
        if self.testing {
            return;
        }
        if let Some((code, name)) = options().join.clone()
            && Secret::load().is_none_or(|s| s.ticket.is_none())
        {
            self.join(&code, &name);
        } else if let Some(s) = Secret::load()
            && let (Ok(keys), Some(ticket)) = (Keys::new(Some(&s.seed)), s.ticket)
        {
            self.enter(keys, ticket, None, monitors);
        }
        self.fight = options().auto || options().fight;
    }

    pub fn menu(&self) -> Option<ZooState> {
        self.room.as_ref().map(|_| ZooState {
            fight: self.fight,
            board: self.settings.board,
            veil: self.settings.veil,
            right_key: self.settings.right_key,
        })
    }

    /// 自己的猫现在归对局管。
    pub fn is_fighting(&self) -> bool {
        self.fight && self.room.is_some()
    }

    /// 菜单里点了动物园那一栏。`copied` 是剪贴板里的字。
    pub fn act(&mut self, act: Act, monitor: Option<Monitor>, copied: Option<String>) {
        match act {
            Act::Join => {
                let code = copied.as_deref().and_then(find_code).unwrap_or_default();
                let name = self.settings.name.clone();
                if let (Some(w), Some(m)) = (self.window(), monitor) {
                    w.open_join(m, &code, &name, "");
                }
                return;
            }
            Act::Records => {
                if let Some(room) = &self.room {
                    room.session.ask_board();
                    let view = room.describe();
                    if let (Some(w), Some(m)) = (self.window(), monitor) {
                        w.open_room(m, view);
                    }
                }
                return;
            }
            Act::Start => {
                self.start(COUNTDOWN_MS);
                return;
            }
            Act::Fight(on) => {
                self.fight = on;
                return;
            }
            Act::RightKey(on) => self.settings.right_key = on,
            Act::Board(on) => self.settings.board = on,
            Act::Veil(level) => self.settings.veil = level,
        }
        self.settings.save();
    }

    /// 开一局，自己也应战。
    fn start(&mut self, in_ms: i32) {
        let Some(room) = &mut self.room else {
            return;
        };
        let mut id = [0; 16];
        id.copy_from_slice(&Keys::new(None).map_or([0; 32], |k| k.seed())[..16]);
        // 写成 UUID 第 4 版的样子。
        id[6] = id[6] & 0x0f | 0x40;
        id[8] = id[8] & 0x3f | 0x80;
        let unix = now() + u64::try_from(in_ms / 1000).unwrap_or(0);
        if let Some(Out::Event(e)) = room.game.start(id, unix, crate::app::seed(), in_ms) {
            room.session.event(e);
            self.fight = true;
        }
    }

    fn window(&mut self) -> Option<&mut ZooWindow> {
        if self.window.is_none() {
            self.window = ZooWindow::create()
                .inspect_err(|err| eprintln!("{}: {err}", text().zoo.failed))
                .ok();
        }
        self.window.as_mut()
    }

    /// 回车加入、Esc 关窗口。
    pub fn takes_key(&mut self, hwnd: HWND, enter: bool) -> bool {
        let Some(w) = &self.window else {
            return false;
        };
        if enter && w.is_field(hwnd) {
            self.press(Do::ZooJoin);
            true
        } else if !enter && w.has_focus() {
            w.close();
            true
        } else {
            false
        }
    }

    fn press(&mut self, what: Do) {
        match what {
            Do::Close => {
                if let Some(w) = &self.window {
                    w.close();
                }
            }
            Do::ZooJoin if self.joining.is_none() => {
                if let Some(w) = &self.window {
                    let (code, name) = w.typed();
                    self.join(&code, &name);
                }
            }
            Do::ZooLeave(purge) => self.leave(purge),
            _ => {}
        }
    }

    fn join(&mut self, code: &str, name: &str) {
        let seed = Secret::load().map(|s| s.seed);
        let made = Keys::new(seed.as_ref().map(|s| &s[..]))
            .and_then(|a| Ok((Keys::new(Some(&a.seed()))?, a)))
            .and_then(|(a, b)| Ok((a, b, hub()?)));
        let (keys, copy, hub) = match made {
            Ok(all) => all,
            Err(err) => {
                eprintln!("{}: {err}", text().zoo.failed);
                return;
            }
        };
        let (send, receive) = channel();
        let (code, name) = (code.to_owned(), name.trim().to_owned());
        self.joining = Some(Joining {
            keys,
            name: name.clone(),
            answer: receive,
        });
        std::thread::spawn(move || {
            let _ = send.send(hub.join(&copy, &code, &name, 0, &[]));
        });
        if let Some(w) = &mut self.window {
            w.join_state("", true);
        }
    }

    fn joined(&mut self, monitors: &[Monitor]) {
        let Some(joining) = self.joining.take() else {
            return;
        };
        let got = match joining.answer.try_recv() {
            Ok(got) => got,
            // 还没有答案，接着等。
            Err(TryRecvError::Empty) => {
                self.joining = Some(joining);
                return;
            }
            Err(TryRecvError::Disconnected) => Err(Why::Strange),
        };
        let Joining { keys, name, .. } = joining;
        match got {
            Ok(j) => {
                self.settings.name = name;
                self.settings.save();
                let ticket = Ticket {
                    room: j.room,
                    no: j.no,
                    token: j.token,
                };
                let secret = Secret {
                    seed: keys.seed(),
                    ticket: Some(ticket.clone()),
                };
                if let Err(err) = secret.save() {
                    eprintln!("{}: {err}", text().zoo.failed);
                }
                self.enter(keys, ticket, Some(j.roster), monitors);
                if let (Some(w), Some(room)) = (&mut self.window, &self.room)
                    && w.is_open()
                {
                    w.show_room(room.describe());
                }
            }
            Err(why) => {
                eprintln!("{}: {why:?}", text().zoo.failed);
                if let Some(w) = &mut self.window {
                    w.join_state(explain(why, text()), false);
                }
            }
        }
    }

    fn enter(&mut self, keys: Keys, ticket: Ticket, roster: Option<Roster>, monitors: &[Monitor]) {
        let Some(monitor) = monitor_at(monitors, (0.0, 0.0)) else {
            return;
        };
        let dir = data_dir().map(|d| d.join("zoo")).unwrap_or_default();
        let local = options().hub.is_some();
        let no = ticket.no;
        let made = hub()
            .and_then(|hub| Session::open(Arc::new(hub), Arc::new(keys), ticket, 0, dir, local));
        let arena = match self.arena.take() {
            Some(a) => Ok(a),
            None => Arena::create(self.instance, !options().visible),
        };
        let (session, arena) = match made.and_then(|s| Ok((s, arena?))) {
            Ok(all) => all,
            Err(err) => {
                eprintln!("{}: {err}", text().zoo.failed);
                return;
            }
        };
        session.ask_board();
        self.arena = Some(arena);
        let rules = roster.as_ref().map(|r| r.rules).unwrap_or_default();
        let mut room = Room {
            session,
            roster: None,
            game: Game::new(no, 0, rules, (800.0, 450.0)),
            show: Show::default(),
            people: People::new(),
            linked: BTreeSet::new(),
            waiting: BTreeMap::new(),
            hub_ok: true,
            board: None,
            level: 1,
            xp: None,
            view: View::fit(monitor.work),
            monitor,
            elsewhere: None,
        };
        if let Some(r) = roster {
            room.take_roster(Arc::new(r));
        }
        self.room = Some(room);
    }

    fn leave(&mut self, purge: bool) {
        if let Some(room) = self.room.take() {
            room.session.leave(purge);
        }
        self.gone();
        if let Some(w) = &self.window {
            w.close();
        }
    }

    /// 不在房间里了：钥匙留着，下次进来还是同一只宠物。
    fn gone(&mut self) {
        self.room = None;
        self.fight = false;
        if let Some(a) = &mut self.arena {
            a.hide();
        }
        if let Some(s) = Secret::load() {
            let kept = Secret { ticket: None, ..s };
            if kept.save().is_err() {
                forget_secret(&secret_name());
            }
        }
    }

    fn news(&mut self) {
        let Some(room) = &mut self.room else {
            return;
        };
        let mut out = None;
        for n in room.session.news() {
            match n {
                News::Roster(r) => {
                    // 有人升级、新的一局存好了，榜也会变。
                    room.take_roster(r);
                    room.session.ask_board();
                }
                News::Linked(no) => {
                    room.linked.insert(no);
                    room.waiting.remove(&no);
                    room.game.meet(no);
                    if let Some(e) = room.game.current() {
                        room.session.tell(no, e);
                    }
                }
                News::Lost(no) => {
                    room.linked.remove(&no);
                    room.game.leave(no);
                }
                News::State(no, s) => room.game.state_from(no, s),
                News::Event(no, e) => room.game.event_from(no, e),
                News::Slip(id, slip, signed) => {
                    let no = slip.no;
                    if room.game.slip(id, slip) {
                        room.session.keep(id, no, &signed);
                    }
                }
                News::Hub(ok) => room.hub_ok = ok,
                News::Board(Ok(b)) => {
                    room.level = b.level.lv;
                    let before: u32 = (1..b.level.lv).map(next_xp).sum();
                    // 结算还在屏幕上时先不动，升级要从打之前算起；收起来以后再问一次。
                    if !matches!(room.game.phase, Phase::Over(..) | Phase::Settling(_)) {
                        room.xp = Some((before + b.level.xp, b.today.xp));
                    }
                    room.board = Some(b);
                }
                News::Board(Err(_)) => {}
                News::Out(why) => out = Some(why),
                News::Failed(err) => eprintln!("{}: {err}", text().zoo.failed),
            }
        }
        if let Some(why) = out {
            self.gone();
            self.note = Some(why);
        }
    }

    /// 被踢、房间关了，开个小窗口说一声。全屏看视频、投屏讲东西的时候不打扰，等退出全屏再说。
    fn tell(&mut self, monitor: Option<Monitor>, hidden: bool) {
        if hidden || options().quiet {
            return;
        }
        let (Some(why), Some(m)) = (self.note, monitor) else {
            return;
        };
        self.note = None;
        let name = self.settings.name.clone();
        if let Some(w) = self.window() {
            w.close();
            w.open_join(m, "", &name, explain(why, text()));
        }
    }

    /// 每帧叫一次。返回应战时自己的猫该怎么画。
    pub fn tick(&mut self, a: &Around, monitors: &[Monitor], cat: HWND) -> Option<Battle> {
        let here = monitor_at(monitors, (f64::from(a.cursor.0), f64::from(a.cursor.1)));
        // 主循环的 `dt` 封了顶，全屏和锁屏时会偏慢；对局要照真实时间。
        let passed = self.ticked.elapsed().as_secs_f64();
        self.ticked = Instant::now();
        self.joined(monitors);
        self.news();
        self.tell(here, a.hidden);
        self.windows();
        if options().start && self.room.as_ref().is_some_and(Room::is_ready) {
            self.start(COUNTDOWN_MS);
        }
        let right_key = self.settings.right_key;
        let fire = if self.testing || self.bot.is_some() || a.hidden || !self.is_fighting() {
            self.trigger = Trigger::default();
            Fire::Cancel
        } else {
            self.trigger.poll(right_key, a.ctrl, a.alt)
        };
        let fight = self.fight;
        // 打字时整个动物园都隐去。发射键自己不算打字。
        self.manners.update(
            a.dt,
            &Signs {
                keys: a.keys,
                ctrl: a.ctrl || (fight && a.alt),
                on_text: None,
                cursor: (f64::from(a.cursor.0), f64::from(a.cursor.1)),
                touched: a.touched,
                grabbed: false,
                enabled: self.room.is_some(),
            },
        );
        let typing = self.manners.is_hidden();
        let fade = self.manners.opacity();
        let (room, arena) = (self.room.as_mut()?, self.arena.as_mut()?);
        room.follow_screen(here, monitors, a.at, fight);

        let cursor = (f64::from(a.cursor.0), f64::from(a.cursor.1));
        let mut input = match &mut self.bot {
            Some(bot) if fight => bot.play(&room.game),
            // 打字时只是站着不动，和没动鼠标一样，别人看不出区别。
            _ => Input {
                cursor: if typing {
                    (room.game.me.x, room.game.me.y)
                } else {
                    room.view.to_field(cursor)
                },
                fight,
                away: a.away,
                fire,
                calm: Calm::default(),
            },
        };
        input.fight = fight;
        input.calm = Calm {
            at: room.view.to_field(a.at),
            frame: a.frame.index() as u16,
            left: a.left,
            lift: a.lift,
        };
        room.game.me.skin = a.skin as u8;
        room.session.set_skin(a.skin as u8);
        let mut out = Vec::new();
        let showing = matches!(room.game.phase, Phase::Over(..));
        room.game.step(passed, &input, &mut out);
        if showing && !matches!(room.game.phase, Phase::Over(..)) {
            room.session.ask_board();
        }
        for o in out {
            match o {
                Out::State(s) => room.session.state(s),
                Out::Event(e) => room.session.event(e),
                Out::Slip(start, slip) => room.session.slip(&start, &slip),
                Out::Done(..) => {}
            }
        }
        if let Some(file) = &options().log
            && self.logged.elapsed() >= Duration::from_secs(1)
        {
            self.logged = Instant::now();
            room.log(file, fade);
        }

        if a.hidden || options().quiet {
            room.game.seen.clear();
            arena.hide();
        } else {
            let veil = self.settings.veil;
            let board = self.settings.board;
            if let Err(err) = room.draw(arena, a, (fade as f32, veil, board)) {
                eprintln!("{}: {err}", text().zoo.failed);
            }
            arena.restack(cat);
        }
        let g = &room.game;
        fight.then(|| Battle {
            at: room.view.own((g.me.x, g.me.y)),
            frame: g.frame(),
            right: g.me.right,
            size_px: room.view.own_px(),
            opacity: fade
                * if g.me.safe > 0.0 {
                    0.55 + 0.3 * (g.now * 18.0).sin()
                } else {
                    1.0
                },
            snap: g.me.stun > 0.0 || g.now - g.me.shot_time() < 0.3,
        })
    }

    fn windows(&mut self) {
        let events = self.window.as_ref().map(ZooWindow::take_events);
        for e in events.unwrap_or_default() {
            if let Press::Click(what) = e {
                self.press(what);
            }
        }
        if let Some(w) = self.window.as_mut().filter(|w| w.is_open()) {
            if w.is_room()
                && let Some(room) = &self.room
            {
                w.show_room(room.describe());
            }
            w.refresh();
        }
    }

    /// 多久以后要再来一次：打着的时候每帧，看着别人动的时候一秒六十次。
    pub fn pace(&self) -> Option<Option<u32>> {
        let room = self.room.as_ref()?;
        if self.fight || room.game.clock().is_some() {
            return Some(None);
        }
        let moving = |p: &moni_core::zoo::game::Peer| p.state.vx != 0.0 || p.state.vy != 0.0;
        let busy = room.game.peers.values().any(moving) || !room.game.bullets.is_empty();
        Some(Some(if busy { 15 } else { 33 }))
    }

    /// 程序要退出了：和大家断开，留一点时间让对方马上知道。
    pub fn close(&mut self) {
        if self.room.take().is_some() {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

impl Room {
    /// 有人应战，又没在对局：可以自动开局了。
    fn is_ready(&self) -> bool {
        let fights = self.game.peers.values().any(|p| p.fights());
        self.game.phase == Phase::Free && self.game.now > 5.0 && fights
    }

    fn take_roster(&mut self, r: Arc<Roster>) {
        let me = self.session.ticket.no;
        self.game.set_rules(r.rev, r.rules);
        self.game.crown = r.members.iter().find(|m| m.crown).map_or(0, |m| m.no);
        self.people = r
            .members
            .iter()
            .map(|m| {
                let person = Person {
                    name: m.name.clone(),
                    level: m.level,
                };
                (m.no, person)
            })
            .collect();
        if let Some(m) = r.members.iter().find(|m| m.no == me) {
            self.level = self.level.max(m.level);
        }
        let now = Instant::now();
        let wanted = |no: &No| {
            let m = r.members.iter().find(|m| m.no == *no);
            m.is_some_and(|m| m.online) && !self.linked.contains(no)
        };
        self.waiting.retain(|no, _| wanted(no));
        for m in r.members.iter().filter(|m| m.no != me) {
            if wanted(&m.no) {
                self.waiting.entry(m.no).or_insert(now);
            }
        }
        self.roster = Some(r);
    }

    fn describe(&self) -> RoomView {
        let me = self.session.ticket.no;
        let t = text();
        let Some(r) = &self.roster else {
            return RoomView {
                note: if self.hub_ok { "" } else { t.zoo.network }.to_owned(),
                ..RoomView::default()
            };
        };
        let reach = |no: No, online: bool| {
            if self.linked.contains(&no) {
                Some(Reach::Linked)
            } else if !online {
                Some(Reach::Offline)
            } else {
                let since = self.waiting.get(&no)?;
                (since.elapsed() > UNREACHABLE).then_some(Reach::Unreachable)
            }
        };
        RoomView {
            name: r.name.clone(),
            others: r
                .members
                .iter()
                .filter(|m| m.no != me)
                .map(|m| (m.name.clone(), m.level, reach(m.no, m.online)))
                .collect(),
            board: self.board.clone(),
            note: if self.hub_ok { "" } else { t.zoo.network }.to_owned(),
        }
    }

    /// 动物园在哪块屏幕上：和平时跟着猫，应战时跟着鼠标，扫过去不算。
    fn follow_screen(
        &mut self,
        cursor: Option<Monitor>,
        monitors: &[Monitor],
        cat: (f64, f64),
        fight: bool,
    ) {
        let want = if fight {
            cursor
        } else {
            monitor_at(monitors, cat)
        };
        let Some(want) = want else {
            return;
        };
        if want == self.monitor {
            self.elsewhere = None;
            return;
        }
        let since = *self.elsewhere.get_or_insert_with(Instant::now);
        // 同一块屏幕只是换了分辨率或任务栏，马上跟着变。
        let same = monitors.iter().all(|m| *m != self.monitor);
        if same || since.elapsed() > FOLLOW_SCREEN {
            self.monitor = want;
            self.view.refit(want.work);
            self.elsewhere = None;
        }
    }

    fn draw(
        &mut self,
        arena: &mut Arena,
        a: &Around,
        (fade, veil, board): (f32, u8, bool),
    ) -> Result<(), String> {
        let fight = self.game.me.fight;
        let on = self.game.clock().is_some() && fight;
        let alpha = veil
            .checked_sub(1)
            .map(|i| VEIL_ALPHA[usize::from(i.min(1))]);
        arena.show_veil(alpha.filter(|_| on).map(|a| (self.monitor, a * fade)));
        let Some(dt) = arena.due() else {
            return Ok(());
        };
        self.view.turn(dt, fight);
        let (g, show, people) = (&mut self.game, &mut self.show, &self.people);
        if show.is_busy(g) || fight || g.clock().is_some() || matches!(g.phase, Phase::Over(..)) {
            let (view, xp) = (self.view, self.xp);
            arena.stage(self.monitor, fade, |f| {
                show.draw(dt, g, view, people, f);
                Show::card(g, people, xp, f);
            })?;
        } else {
            g.seen.clear();
            arena.hide_stage();
        }
        if board && !g.peers.is_empty() {
            let size = Show::board_size(g, self.monitor.scale() as f32);
            let level = self.level;
            arena.board(self.monitor, size, a.cursor, fade, |f| {
                Show::board(g, people, level, f);
            })
        } else {
            arena.hide_board();
            Ok(())
        }
    }

    /// 测试时每秒记一行，几个程序的记录可以对着看。
    fn log(&self, file: &std::path::Path, fade: f64) {
        use std::io::Write as _;
        let g = &self.game;
        let phase = match &g.phase {
            Phase::Free => "free".to_owned(),
            Phase::Soon(_) => "soon".to_owned(),
            Phase::Running(_) => "running".to_owned(),
            Phase::Settling(_) => "settling".to_owned(),
            Phase::Over(_, s) => {
                let rows: Vec<String> = s
                    .iter()
                    .map(|s| format!("{}:{}/{}/{}/{}", s.no, s.ko, s.out, s.assist, s.xp))
                    .collect();
                format!("over {}", rows.join(" "))
            }
        };
        let peers: BTreeMap<String, Value> = g
            .peers
            .iter()
            .map(|(no, p)| {
                let name = self.people.get(no).map_or("?", |p| p.name.as_str());
                (
                    no.to_string(),
                    json!({"name": name, "hp": p.state.hp, "ko": p.count.ko, "out": p.count.out}),
                )
            })
            .collect();
        let line = json!({
            "at": now(), "me": g.me.no, "hp": g.me.hp.round(), "ko": g.me.count.ko,
            "out": g.me.count.out, "fight": g.me.fight, "phase": phase, "bullets": g.bullets.len(), "mp": g.me.mp.round(), "shown": fade,
            "linked": self.linked, "hub": self.hub_ok, "level": self.level,
            "xp": self.xp.map(|(all, _)| level_of(all).1), "peers": peers,
        });
        let made = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .and_then(|mut f| writeln!(f, "{line}"));
        if let Err(err) = made {
            eprintln!("记录写不了: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_that_starts_with_the_fire_key_is_not_a_shot() {
        let (none, l) = ([0; 4], [0, 1 << (0x4C - 64), 0, 0]);
        let mut t = Trigger::default();
        assert_eq!(t.change(true, none), Fire::Press);
        assert_eq!(t.change(true, none), Fire::None);
        assert_eq!(t.change(false, none), Fire::Release);
        assert_eq!(t.change(false, none), Fire::None);

        assert_eq!(t.change(true, none), Fire::Press);
        assert_eq!(t.change(true, l), Fire::Cancel);
        assert_eq!(t.change(true, none), Fire::None);
        assert_eq!(t.change(false, none), Fire::None);

        // 有的键盘一直报某个键按着，不影响发射。
        assert_eq!(t.change(true, l), Fire::Press);
        assert_eq!(t.change(true, l), Fire::None);
        assert_eq!(t.change(false, l), Fire::Release);
    }

    #[test]
    fn test_switches_are_taken_out_and_only_a_local_server_is_allowed() {
        assert_eq!(Options::take(&["--zoo-hub", "https://evil.example"]), None);
        assert_eq!(Options::take(&["--zoo-hub", "http://127.0.0.1:1"]), None);
        assert_eq!(Options::take(&["--zoo-profile", "../x"]), None);
        assert_eq!(Options::take(&["--zoo-code", "K7Q42MFX"]), None);
        assert_eq!(Options::take(&["--self-test"]), Some(vec!["--self-test"]));
    }
}
