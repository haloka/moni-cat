//! 三台“电脑”走真的加密连接进同一个房间。imehub 用一个假的代替，真的在 buildplay 仓库里测。

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use moni_core::zoo::bot::Bot;
use moni_core::zoo::game::{Game, Input, Out, Phase};
use moni_core::zoo::level::Score;
use moni_core::zoo::wire::Start;
use moni_net::hub::{Hub, HubKeys, Local, Why};
use moni_net::session::{News, Session, Ticket};
use moni_net::{Keys, decode, encode};
use sdr_crypto::DeviceIdentity;
use serde_json::{Value, json};

const CODE: &str = "K7Q4-2MFX";

#[derive(Default)]
struct Room {
    seq: u64,
    members: BTreeMap<u32, Value>,
    kicked: Vec<u32>,
    slips: BTreeMap<(String, u32), u32>,
    /// 假装服务器断了。
    down: bool,
}

/// 假的 imehub：只做测试要的那几样。
struct Fake {
    url: String,
    keys: HubKeys,
    room: Arc<Mutex<Room>>,
}

impl Fake {
    fn start() -> Self {
        let sign = Arc::new(DeviceIdentity::from_seed([9; 32]).unwrap());
        let key = encode(&sign.ed25519_public_key_array());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let room = Arc::new(Mutex::new(Room::default()));
        let shared = Arc::clone(&room);
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let (room, sign) = (Arc::clone(&shared), Arc::clone(&sign));
                std::thread::spawn(move || serve(s, &room, &sign));
            }
        });
        Self {
            url,
            keys: HubKeys::parse([format!("ck-t:{key}").as_str()]).unwrap(),
            room,
        }
    }

    fn hub(&self) -> Arc<Hub> {
        Arc::new(Hub::new(Box::new(Local), &self.url, self.keys.clone()))
    }

    fn kick(&self, no: u32) {
        let mut r = self.room.lock().unwrap();
        r.members.remove(&no);
        r.kicked.push(no);
        r.seq += 1;
    }
}

fn serve(mut s: std::net::TcpStream, room: &Mutex<Room>, sign: &DeviceIdentity) {
    let (mut got, mut part) = (Vec::new(), [0; 8192]);
    let (head, body) = loop {
        let Ok(n @ 1..) = s.read(&mut part) else {
            return;
        };
        got.extend(&part[..n]);
        let Some(cut) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&got[..cut]).to_string();
        let size: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "))
            .map_or(0, |v| v.parse().unwrap());
        if got.len() >= cut + 4 + size {
            break (head, got[cut + 4..].to_vec());
        }
    };
    if room.lock().unwrap().down {
        return;
    }
    let v: Value = serde_json::from_slice(&body).unwrap();
    let token = head
        .lines()
        .find_map(|l| l.strip_prefix("Authorization: Bearer "))
        .and_then(|t| t.parse::<u32>().ok());
    let error = |code: &str| json!({"error": {"code": code, "message": ""}});
    let roster = |r: &Room| {
        let payload =
            json!({"v": 1, "room": "room-1", "name": "测试", "seq": r.seq, "at": 1, "full": 20,
            "rev": 1, "rules": {"dmg":100,"hp":100,"mp_regen":8,"ko":5,"ring_mp":80,"ring_n":24,
            "secs":60,"shoot":true,"ring":true,"fish":true},
            "members": r.members.values().collect::<Vec<_>>()})
            .to_string();
        let message = [b"moni-zoo-roster-v1\0", payload.as_bytes()].concat();
        json!({"v": 2, "payload_b64": encode(payload.as_bytes()),
               "sigs": [{"kid": "ck-t", "sig_b64": encode(&sign.sign_ed25519(&message))}]})
    };
    let (status, reply) = match (head.split(' ').nth(1).unwrap(), token) {
        ("/api/v1/zoo/join", _) => {
            let message = format!(
                "moni-zoo-join-v1\0{}\0{}\0{}\0{}\0{}",
                v["code"].as_str().unwrap(),
                v["name"].as_str().unwrap(),
                v["at"],
                sdr_crypto::encode_hex(&sdr_crypto::sha384_bytes(
                    &decode(v["mldsa_b64"].as_str().unwrap()).unwrap()
                )),
                sdr_crypto::encode_hex(&decode(v["ed_b64"].as_str().unwrap()).unwrap()),
            );
            let b = |k: &str| decode(v[k].as_str().unwrap()).unwrap();
            sdr_crypto::verify_ed25519(&b("ed_b64"), message.as_bytes(), &b("sig_ed_b64")).unwrap();
            sdr_crypto::verify_mldsa87(&b("mldsa_b64"), message.as_bytes(), &b("sig_mldsa_b64"))
                .unwrap();
            if v["code"] != "K7Q42MFX" {
                (404, error("bad_code"))
            } else {
                let mut r = room.lock().unwrap();
                r.seq += 1;
                let no = r.members.len() as u32 + r.kicked.len() as u32 + 1;
                let m = json!({"no": no, "name": v["name"], "skin": v["skin"], "level": 1,
                    "crown": false, "online": true, "mldsa_b64": v["mldsa_b64"],
                    "ed_b64": v["ed_b64"], "addrs": []});
                r.members.insert(no, m);
                let roster = roster(&r);
                (
                    200,
                    json!({"room": "room-1", "no": no, "token": no.to_string(), "roster": roster}),
                )
            }
        }
        (_, Some(no)) if room.lock().unwrap().kicked.contains(&no) => (403, error("kicked")),
        ("/api/v1/zoo/sync", Some(no)) => {
            let end = Instant::now() + Duration::from_secs(v["wait"].as_u64().unwrap().min(5));
            loop {
                let mut r = room.lock().unwrap();
                if r.kicked.contains(&no) {
                    break (403, error("kicked"));
                }
                if r.members[&no]["addrs"] != v["addrs"] {
                    r.members.get_mut(&no).unwrap()["addrs"] = v["addrs"].clone();
                    r.seq += 1;
                }
                if r.seq > v["have"].as_u64().unwrap() {
                    break (200, json!({"changed": true, "roster": roster(&r)}));
                }
                drop(r);
                if Instant::now() > end {
                    break (200, json!({"changed": false}));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        ("/api/v1/zoo/slips", Some(_)) => {
            let mut r = room.lock().unwrap();
            for s in v["slips"].as_array().unwrap() {
                let b: Value = serde_json::from_str(s["body"].as_str().unwrap()).unwrap();
                let key = (
                    b["match"].as_str().unwrap().to_owned(),
                    b["no"].as_u64().unwrap() as u32,
                );
                *r.slips.entry(key).or_default() += 1;
            }
            (200, json!({"stored": 1, "known": 0, "rejected": []}))
        }
        _ => (401, error("bad_token")),
    };
    let reply = reply.to_string();
    let _ = write!(
        s,
        "HTTP/1.0 {status} X\r\nContent-Length: {}\r\n\r\n{reply}",
        reply.len()
    );
}

struct Pc {
    keys: Arc<Keys>,
    session: Option<Session>,
    game: Game,
    bot: Option<Bot>,
    out: Option<Why>,
    hub: Option<bool>,
    linked: Vec<u32>,
    done: Option<Vec<Score>>,
    start: Option<Start>,
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("moni-zoo-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

impl Pc {
    fn join(fake: &Fake, name: &str) -> Self {
        let keys = Arc::new(Keys::new(None).unwrap());
        let hub = fake.hub();
        let got = hub.join(&keys, CODE, name, 1, &[]).unwrap();
        let ticket = Ticket {
            room: got.room,
            no: got.no,
            token: got.token,
        };
        let rules = got.roster.rules;
        let session =
            Session::open(hub, Arc::clone(&keys), ticket, 1, folder(name), true).expect("开得了");
        let at = (200.0 * f64::from(got.no), 300.0);
        Self {
            keys,
            session: Some(session),
            game: Game::new(got.no, 1, rules, at),
            bot: Some(Bot::new(got.no)),
            out: None,
            hub: None,
            linked: Vec::new(),
            done: None,
            start: None,
        }
    }

    fn step(&mut self, dt: f64) {
        let Some(session) = &self.session else {
            return;
        };
        for n in session.news() {
            match n {
                News::State(no, s) => self.game.state_from(no, s),
                News::Event(no, e) => self.game.event_from(no, e),
                News::Slip(id, slip, signed) => {
                    let no = slip.no;
                    if self.game.slip(id, slip) {
                        session.keep(id, no, &signed);
                    }
                }
                News::Linked(no) => {
                    self.linked.retain(|n| *n != no);
                    self.linked.push(no);
                    self.game.meet(no);
                    if let Some(e) = self.game.current() {
                        session.tell(no, e);
                    }
                }
                News::Lost(no) => {
                    self.linked.retain(|n| *n != no);
                    self.game.leave(no);
                }
                News::Out(why) => self.out = Some(why),
                News::Hub(ok) => self.hub = Some(ok),
                News::Failed(err) => panic!("{err}"),
                News::Roster(_) | News::Board(_) => {}
            }
        }
        let input = match &mut self.bot {
            Some(bot) => bot.play(&self.game),
            None => Input {
                cursor: (self.game.me.x, self.game.me.y),
                fight: true,
                ..Input::default()
            },
        };
        let mut out = Vec::new();
        self.game.step(dt, &input, &mut out);
        for o in out {
            match o {
                Out::State(s) => session.state(s),
                Out::Event(e) => session.event(e),
                Out::Slip(start, slip) => session.slip(&start, &slip),
                Out::Done(start, _) => self.start = Some(start),
            }
        }
        if let Phase::Over(_, scores) = &self.game.phase {
            self.done = Some(scores.clone());
        }
    }
}

/// 对局走得比真实时间快这么多倍，测试不用等满一局；每秒发的消息仍在限流以内。
const PACE: f64 = 2.5;

/// 一直走，直到 `until` 成立。
fn run(pcs: &mut [Pc], secs: f64, mut until: impl FnMut(&mut [Pc]) -> bool) -> bool {
    let (start, mut last) = (Instant::now(), Instant::now());
    while start.elapsed().as_secs_f64() < secs {
        std::thread::sleep(Duration::from_millis(8));
        let dt = last.elapsed().as_secs_f64() * PACE;
        last = Instant::now();
        pcs.iter_mut().for_each(|pc| pc.step(dt));
        if until(pcs) {
            return true;
        }
    }
    false
}

fn all_linked(pcs: &mut [Pc]) -> bool {
    let n = pcs.len();
    pcs.iter().all(|p| p.linked.len() == n - 1)
}

/// 关掉程序，对方马上知道；重开以后回到正在打的那一局。
#[test]
fn quitting_is_noticed_and_coming_back_rejoins_the_match() {
    let fake = Fake::start();
    let mut pcs: Vec<Pc> = ["子", "丑"].iter().map(|n| Pc::join(&fake, n)).collect();
    assert!(run(&mut pcs, 8.0, all_linked));
    let Some(Out::Event(event)) = pcs[0].game.start([6; 16], 1_798_782_167, 3, 500) else {
        panic!();
    };
    pcs[0].session.as_ref().unwrap().event(event);
    assert!(run(&mut pcs, 3.0, |p| p
        .iter()
        .all(|p| p.game.is_match_on())));

    let t = Instant::now();
    let ticket = pcs[1].session.take().unwrap().ticket.clone();
    assert!(run(&mut pcs[..1], 5.0, |p| p[0].linked.is_empty()));
    let took = t.elapsed().as_secs_f64();
    println!("关程序以后 {took:.2} 秒对方知道");
    assert!(took < 1.5);

    let dir = std::env::temp_dir().join(format!("moni-zoo-{}-丑", std::process::id()));
    let keys = Arc::clone(&pcs[1].keys);
    pcs[1].session = Some(Session::open(fake.hub(), keys, ticket, 1, dir, true).unwrap());
    pcs[1].linked.clear();
    pcs[1].game = Game::new(2, 1, pcs[0].game.rules, (500.0, 500.0));
    assert!(
        run(&mut pcs, 8.0, |p| p[1].game.is_match_on()),
        "没回到那一局"
    );
}

#[test]
fn three_computers_play_a_whole_match_while_the_server_is_down() {
    let fake = Fake::start();
    let mut pcs: Vec<Pc> = ["阿明", "Mika", "田中"]
        .iter()
        .map(|n| Pc::join(&fake, n))
        .collect();
    let t = Instant::now();
    assert!(run(&mut pcs, 8.0, all_linked), "连不上");
    println!("三台全部连上用了 {:.2} 秒", t.elapsed().as_secs_f64());

    let start = pcs[0].game.start([5; 16], 1_798_782_167, 3, 500).unwrap();
    let Out::Event(event) = start else { panic!() };
    pcs[0].session.as_ref().unwrap().event(event);
    assert!(run(&mut pcs, 3.0, |p| p
        .iter()
        .all(|p| p.game.is_match_on())));

    // 打到一半服务器断了，照常打。
    fake.room.lock().unwrap().down = true;
    assert!(
        run(&mut pcs, 32.0, |p| p.iter().all(|p| p.done.is_some())),
        "没打完"
    );
    let first = pcs[0].done.clone().unwrap();
    assert_eq!(first.len(), 3);
    assert!(first.iter().map(|s| s.ko).sum::<u32>() > 0, "没人倒下过");
    assert!(pcs.iter().all(|p| p.done.as_ref() == Some(&first)));
    assert!(pcs.iter().all(|p| p.start.unwrap().id == [5; 16]));
    assert!(fake.room.lock().unwrap().slips.is_empty());

    // 恢复以后自动补交：三张单子都到了。重新打开程序也会接着交。
    let dirs: Vec<PathBuf> = ["阿明", "Mika", "田中"]
        .iter()
        .map(|n| std::env::temp_dir().join(format!("moni-zoo-{}-{n}", std::process::id())))
        .collect();
    for dir in &dirs {
        let n = std::fs::read_dir(dir.join("room-room-1/pending"))
            .unwrap()
            .count();
        assert_eq!(n, 3, "{dir:?}");
    }
    fake.room.lock().unwrap().down = false;
    let (hub, keys) = (fake.hub(), Arc::new(Keys::new(None).unwrap()));
    let ticket = pcs[0].session.as_ref().unwrap().ticket.clone();
    pcs.iter_mut().for_each(|p| p.session = None);
    let again = Session::open(hub, keys, ticket, 1, dirs[0].clone(), true).unwrap();
    let t = Instant::now();
    while fake.room.lock().unwrap().slips.len() < 3 && t.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let slips = fake.room.lock().unwrap().slips.clone();
    assert_eq!(slips.len(), 3);
    drop(again);
    dirs.iter().for_each(|d| drop(std::fs::remove_dir_all(d)));
}

#[test]
fn strangers_cannot_connect_and_the_kicked_are_cut_off_at_once() {
    let fake = Fake::start();
    let hub = fake.hub();
    let stranger = Keys::new(None).unwrap();
    let wrong = hub.join(&stranger, "AAAA-AAAA", "路人", 0, &[]);
    assert_eq!(wrong.err(), Some(Why::BadCode));

    let mut pcs: Vec<Pc> = ["甲", "乙", "丙"]
        .iter()
        .map(|n| Pc::join(&fake, n))
        .collect();
    assert!(run(&mut pcs, 8.0, all_linked));

    // 有钥匙但不在名单里的人，知道地址也连不进来。
    let addr = {
        let r = fake.room.lock().unwrap();
        let a = r.members[&1]["addrs"][0].as_str().unwrap().to_owned();
        a.parse().unwrap()
    };
    let target = pcs_record(&fake, 1);
    assert!(!dial(&stranger, addr, &target, true), "陌生人连上了");

    fake.kick(3);
    let t = Instant::now();
    let cut =
        |p: &mut [Pc]| p[0].linked == [2] && p[1].linked == [1] && p[2].out == Some(Why::Kicked);
    assert!(run(&mut pcs, 5.0, cut), "没断开");
    let took = t.elapsed().as_secs_f64();
    println!("被踢以后 {took:.2} 秒断开");
    assert!(took < 2.0);
    assert!(pcs[0].game.peers.keys().all(|no| *no != 3));
}

/// 名单里的人、钥匙也对，但说的不是动物园的暗号（比如别的程序），连上也马上断开。
#[test]
fn a_member_that_is_not_a_zoo_is_refused() {
    let fake = Fake::start();
    let mut pcs = vec![Pc::join(&fake, "甲")];
    let keys = Keys::new(None).unwrap();
    let other = fake.hub().join(&keys, CODE, "乙", 0, &[]).unwrap();
    assert_eq!(other.no, 2);
    assert!(!run(&mut pcs, 1.5, |p| !p[0].linked.is_empty()));
    let addr = {
        let r = fake.room.lock().unwrap();
        r.members[&1]["addrs"][0].as_str().unwrap().parse().unwrap()
    };
    let target = pcs_record(&fake, 1);
    let handle = std::thread::spawn(move || dial(&keys, addr, &target, false));
    run(&mut pcs, 5.0, |_| handle.is_finished());
    assert!(!handle.join().unwrap(), "不说暗号也留着");
    assert!(pcs[0].linked.is_empty());
}

fn pcs_record(fake: &Fake, no: u32) -> sdr_crypto::PairedPeerRecord {
    let r = fake.room.lock().unwrap();
    let b = |k: &str| decode(r.members[&no][k].as_str().unwrap()).unwrap();
    sdr_crypto::PairedPeerRecord::with_ed25519(
        b("mldsa_b64").try_into().unwrap(),
        b("ed_b64").try_into().unwrap(),
    )
}

/// 直接用 mini-sdr 拨过去，说点别的，看 4 秒以后还连着没有。
fn dial(
    keys: &Keys,
    addr: std::net::SocketAddr,
    target: &sdr_crypto::PairedPeerRecord,
    quiet: bool,
) -> bool {
    use sdr_quic::{SdrQuicClient, SdrTransportProfile};
    use sdr_udp_relay::{PacketBufPool, SdrRelayMuxSocket};
    let id = DeviceIdentity::from_seed(keys.seed()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let at = "127.0.0.1:0".parse().unwrap();
        let (socket, _) = SdrRelayMuxSocket::bind(at, PacketBufPool::new(), None).unwrap();
        let client = SdrQuicClient::on_socket(
            socket,
            sdr_crypto::PeerSessionStorePool::new(),
            sdr_crypto::AppAlpnNamespace::MiniSdrRemoteControlV1,
        )
        .unwrap();
        let got = client
            .connect_with_profile_and_initial_rtt(
                addr,
                &id,
                target,
                sdr_crypto::CryptoProfileId::HybridBalanced,
                SdrTransportProfile::DirectLan,
                None,
            )
            .await;
        let Ok((conn, _)) = got else {
            return false;
        };
        if !quiet && let Ok(mut s) = conn.open_uni().await {
            let _ = s.write_all(&[7; 80]).await;
        }
        tokio::time::timeout(Duration::from_secs(4), conn.closed())
            .await
            .is_err()
    })
}
