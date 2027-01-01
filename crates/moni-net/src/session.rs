//! 在房间里：名单、直连、交战绩都在后台跑，界面每帧来取一次消息。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use moni_core::zoo::No;
use moni_core::zoo::level::Slip;
use moni_core::zoo::wire::{Event, Start, State};
use tokio::sync::mpsc::UnboundedSender;

use crate::Keys;
use crate::files::Files;
use crate::hub::{Board, Hub, Roster, Why};
use crate::mesh::{self, Order};
use crate::slip::{self, Signed};

/// 后台告诉界面的。
#[derive(Debug)]
pub enum News {
    Roster(Arc<Roster>),
    /// 和谁连上了、断开了。
    Linked(No),
    Lost(No),
    State(No, State),
    Event(No, Event),
    Slip([u8; 16], Slip, Signed),
    /// imehub 连不连得上。
    Hub(bool),
    /// 不在这个房间了。
    Out(Why),
    Board(Result<Board, Why>),
    Failed(String),
}

/// 加入以后要存下来的，下次直接回到房间。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ticket {
    pub room: String,
    pub no: No,
    pub token: String,
}

enum Mail {
    /// 有单子要交。
    Slips,
    Board,
}

pub struct Session {
    pub ticket: Ticket,
    keys: Arc<Keys>,
    orders: UnboundedSender<Order>,
    news: Receiver<News>,
    mail: Sender<Mail>,
    files: Files,
    hub: Arc<Hub>,
    skin: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    mesh: Option<JoinHandle<()>>,
}

/// 名单没变时，一次最多等多久。
const WAIT_SEC: u32 = 20;
/// 没交成的战绩多久以后再交。打完一局大家会同时交，服务端一次只收一家，所以错开一点。
fn retry(port: u16) -> Duration {
    Duration::from_secs(12 + u64::from(port % 17))
}

impl Session {
    /// `local` 为真只在本机连（开发和测试用）。
    pub fn open(
        hub: Arc<Hub>,
        keys: Arc<Keys>,
        ticket: Ticket,
        skin: u8,
        dir: PathBuf,
        local: bool,
    ) -> Result<Self, String> {
        let ip = if local {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let socket = mesh::bind(SocketAddr::from((ip, 0)))?;
        let port = socket.local_addr().map_err(|e| e.to_string())?.port();
        let (orders, inbox) = tokio::sync::mpsc::unbounded_channel();
        let (say, news) = channel();
        let (mail, letters) = channel();
        let files = Files::open(&dir, &ticket.room);
        let skin = Arc::new(AtomicU8::new(skin));
        let stop = Arc::new(AtomicBool::new(false));

        let (me, room, k, n) = (
            ticket.no,
            ticket.room.clone(),
            Arc::clone(&keys),
            say.clone(),
        );
        let mesh = spawn("zoo-mesh", move || {
            let run = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|rt| rt.block_on(mesh::run(me, room, k, socket, inbox, n.clone())));
            if let Err(err) = run {
                let _ = n.send(News::Failed(err));
            }
        })?;
        let sync = Sync {
            hub: Arc::clone(&hub),
            token: ticket.token.clone(),
            skin: Arc::clone(&skin),
            stop: Arc::clone(&stop),
            orders: orders.clone(),
            news: say.clone(),
            mail: mail.clone(),
            port,
            local,
        };
        spawn("zoo-sync", move || sync.run())?;
        let post = Post {
            hub: Arc::clone(&hub),
            token: ticket.token.clone(),
            stop: Arc::clone(&stop),
            files: files.clone(),
            news: say,
            retry: retry(port),
        };
        spawn("zoo-mail", move || post.run(&letters))?;
        // 上次没交完的接着交。
        let _ = mail.send(Mail::Slips);
        Ok(Self {
            ticket,
            keys,
            orders,
            news,
            mail,
            files,
            hub,
            skin,
            stop,
            mesh: Some(mesh),
        })
    }

    /// 取走后台攒下的消息。
    pub fn news(&self) -> Vec<News> {
        self.news.try_iter().take(2_000).collect()
    }

    /// 别人这一局的单子也存下来，谁都可以替大家交。只存正在打的这一局的。
    pub fn keep(&self, id: [u8; 16], no: No, signed: &Signed) {
        if let Err(err) = self.files.keep(&slip::uuid(id), no, signed) {
            eprintln!("战绩存不下来: {err}");
        }
        let _ = self.mail.send(Mail::Slips);
    }

    pub fn state(&self, s: State) {
        let _ = self.orders.send(Order::State(s));
    }

    pub fn event(&self, e: Event) {
        let _ = self.orders.send(Order::Event(e));
    }

    pub fn tell(&self, no: No, e: Event) {
        let _ = self.orders.send(Order::To(no, e));
    }

    /// 一局打完，给自己的单子签名，发给大家，也存下来。
    pub fn slip(&self, start: &Start, slip: &Slip) {
        let signed = slip::sign(&self.keys, &self.ticket.room, start, slip);
        self.keep(start.id, slip.no, &signed);
        let _ = self.orders.send(Order::Slip(signed));
    }

    pub fn set_skin(&self, skin: u8) {
        self.skin.store(skin, Relaxed);
    }

    /// 去取榜，结果从 `news` 里来。
    pub fn ask_board(&self) {
        let _ = self.mail.send(Mail::Board);
    }

    /// 退出房间。先把没交的战绩交掉，再告诉服务器一声；连不上也照样退出。
    pub fn leave(self) {
        let (hub, token) = (Arc::clone(&self.hub), self.ticket.token.clone());
        let files = self.files.clone();
        self.stop.store(true, Relaxed);
        let _ = spawn("zoo-leave", move || {
            while hand_in(&hub, &token, &files) {}
            for _ in 0..3 {
                if hub.leave(&token) != Err(Why::Network) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    }
}

impl Drop for Session {
    /// 和大家断开。等告别发完，最多半秒。
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        let _ = self.orders.send(Order::Stop);
        let Some(mesh) = self.mesh.take() else {
            return;
        };
        let start = Instant::now();
        while !mesh.is_finished() && start.elapsed() < Duration::from_millis(500) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(run)
        .map_err(|e| format!("开不了后台线程: {e}"))
}

struct Sync {
    hub: Arc<Hub>,
    token: String,
    skin: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    orders: UnboundedSender<Order>,
    news: Sender<News>,
    mail: Sender<Mail>,
    port: u16,
    local: bool,
}

impl Sync {
    fn run(self) {
        let (mut have, mut fails, mut told) = (0, 0u32, None);
        while !self.stop.load(Relaxed) {
            let addrs = addresses(self.port, self.local);
            let skin = self.skin.load(Relaxed);
            // 刚断过线先问一次就回，马上知道通没通。
            let wait = if fails > 0 { 0 } else { WAIT_SEC };
            let asked = Instant::now();
            let got = self.hub.sync(&self.token, have, &addrs, skin, wait);
            if self.stop.load(Relaxed) {
                return;
            }
            let ok = got.is_ok();
            if ok != told.unwrap_or(!ok) {
                told = Some(ok);
                let _ = self.news.send(News::Hub(ok));
                if ok {
                    // 断线时攒下的战绩马上交。
                    let _ = self.mail.send(Mail::Slips);
                }
            }
            match got {
                Ok(found) => {
                    fails = 0;
                    let Some(roster) = found.map(Arc::new) else {
                        // 服务器要重启时会提前回，别马上又去问。
                        if asked.elapsed() < Duration::from_secs(1) {
                            std::thread::sleep(Duration::from_millis(1500));
                        }
                        continue;
                    };
                    have = roster.seq;
                    let _ = self.orders.send(Order::Roster(Arc::clone(&roster)));
                    let _ = self.news.send(News::Roster(roster));
                }
                Err(why @ (Why::Kicked | Why::Closed | Why::Forgotten)) => {
                    let _ = self.news.send(News::Out(why));
                    return;
                }
                Err(_) => {
                    // 连不上服务器：已经连上的人照常玩。
                    fails += 1;
                    let wait = Duration::from_secs((1 << fails.min(5)).min(15));
                    std::thread::sleep(wait);
                }
            }
        }
    }
}

struct Post {
    hub: Arc<Hub>,
    token: String,
    stop: Arc<AtomicBool>,
    files: Files,
    news: Sender<News>,
    retry: Duration,
}

impl Post {
    fn run(self, letters: &Receiver<Mail>) {
        loop {
            match letters.recv_timeout(self.retry) {
                Ok(Mail::Board) => {
                    let _ = self.news.send(News::Board(self.hub.board(&self.token)));
                }
                // 没交成的过一会儿再交。
                Ok(Mail::Slips) | Err(RecvTimeoutError::Timeout) => {
                    while !self.stop.load(Relaxed) && hand_in(&self.hub, &self.token, &self.files) {
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.stop.load(Relaxed) {
                return;
            }
        }
    }
}

/// 交一批，返回要不要接着交下一批。
fn hand_in(hub: &Hub, token: &str, files: &Files) -> bool {
    let batch = files.batch();
    if batch.is_empty() {
        return false;
    }
    let slips: Vec<Signed> = batch.iter().map(|(_, s)| s.clone()).collect();
    let refused = match hub.slips(token, &slips) {
        Ok(refused) => refused,
        // 服务端说整批不对：一张一张交，坏的那张丢掉，别让它堵着后面的。
        Err(Why::Refused) if batch.len() > 1 => {
            let mut refused = Vec::new();
            for (i, slip) in slips.iter().enumerate() {
                match hub.slips(token, std::slice::from_ref(slip)) {
                    Ok(r) => refused.extend(r.iter().map(|(_, later)| (i, *later))),
                    Err(Why::Refused) => refused.push((i, false)),
                    Err(_) => return false,
                }
            }
            refused
        }
        Err(Why::Refused) => vec![(0, false)],
        // 断网、代理插了一脚：都留着，过一会儿再交。
        Err(_) => return false,
    };
    let gone = refused.iter().filter(|(_, later)| !later).count();
    if gone > 0 {
        eprintln!("有 {gone} 张战绩服务器不收");
    }
    let mut done = 0;
    for (i, (path, _)) in batch.iter().enumerate() {
        if !refused.contains(&(i, true)) {
            files.done(path);
            done += 1;
        }
    }
    done > 0
}

/// 这台电脑在公司里、家里的地址。
fn addresses(port: u16, local: bool) -> Vec<SocketAddr> {
    if local {
        return vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port))];
    }
    static LAST: Mutex<Vec<IpAddr>> = Mutex::new(Vec::new());
    let mut ips: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| i.ip())
        .filter(|ip| match ip {
            IpAddr::V4(ip) => {
                let o = ip.octets();
                ip.is_private() || (o[0] == 100 && o[1] & 0xc0 == 64)
            }
            IpAddr::V6(_) => false,
        })
        .collect();
    ips.sort();
    ips.dedup();
    ips.truncate(8);
    // 网卡刚断开的一瞬间什么都没有，先用上次的。
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if ips.is_empty() {
        ips.clone_from(&last);
    } else {
        last.clone_from(&ips);
    }
    ips.into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;
    use crate::hub::{Http, HubKeys};

    /// 不管问什么，都答同一句；坏的那张单子除外。
    struct Says(u16, &'static str);

    impl Http for Says {
        fn post(&self, _: &str, _: Option<&str>, body: &str) -> Option<(u16, Vec<u8>)> {
            let bad = r#"{"error":{"code":"bad_request","message":"x"}}"#;
            let (status, said) = if body.contains("broken") {
                (400, bad)
            } else {
                (self.0, self.1)
            };
            Some((status, said.into()))
        }
    }

    #[test]
    fn only_the_server_itself_can_turn_records_down() {
        let dir = std::env::temp_dir().join(format!("moni-zoo-hand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = Files::open(&dir, "r");
        for (n, body) in [(1, "one"), (2, "broken"), (3, "three")] {
            let (body, sig_b64) = (body.to_owned(), "x".to_owned());
            files.keep("m", n, &Signed { body, sig_b64 }).unwrap();
        }
        let hand = |status, said| {
            let key = encode(&Keys::new(None).unwrap().0.ed25519_public_key_array());
            let keys = HubKeys::parse([format!("ck-t:{key}").as_str()]).unwrap();
            let hub = Hub::new(Box::new(Says(status, said)), "http://x", keys);
            hand_in(&hub, "t", &files);
            files.batch().len()
        };
        // 公司的代理、酒店的登录页、半截的答复：一张也不能丢。
        std::fs::remove_file(&files.batch()[1].0).unwrap();
        assert_eq!(hand(200, "<html>sign in</html>"), 2);
        assert_eq!(hand(403, "<html>blocked</html>"), 2);
        assert_eq!(hand(200, "{}"), 2);
        assert_eq!(hand(502, ""), 2);
        // 今天满了，留到明天。
        let full = r#"{"stored":1,"known":0,"rejected":[{"i":1,"why":"too_many"}]}"#;
        assert_eq!(hand(200, full), 1);
        // 坏的那张扔掉，别的照交。
        let broken = Signed {
            body: "broken".into(),
            sig_b64: "x".into(),
        };
        files.keep("m", 2, &broken).unwrap();
        assert_eq!(hand(200, r#"{"stored":1,"known":0,"rejected":[]}"#), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
