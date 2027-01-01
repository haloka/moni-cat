//! 照名单和每个人直连。名单外的进不来，被踢的马上断开。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use moni_core::zoo::No;
use moni_core::zoo::wire::{Event, State, VERSION};
use quinn::{Connection, RecvStream, SendStream};
use sdr_crypto::{
    AppAlpnNamespace, CryptoProfileId, MultiProfileServerOptions, PeerSessionStorePool,
    SHA384_BYTES, UnifiedTrustState,
};
use sdr_quic::{SdrMultiProfileQuicServer, SdrQuicClient, SdrTransportProfile};
use sdr_udp_relay::{PacketBufPool, SdrRelayMuxSocket};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::Keys;
use crate::hub::{Member, Roster};
use crate::session::News;
use crate::slip::{self, Signed};

/// 借用 mini-sdr 的远程控制类型。宠物的钥匙不在别的程序的名单里，本来就连不进去；
/// 连上以后再对一次暗号，不是动物园、不是同一个房间就断开。
const KIND: AppAlpnNamespace = AppAlpnNamespace::MiniSdrRemoteControlV1;
const HELLO: &[u8] = b"moni-zoo\n";

const EVENT: u8 = 1;
const SLIP: u8 = 2;
/// 一条消息最长多少。
const LONGEST: usize = slip::LONGEST + 1024;
const DIAL_SEC: u64 = 4;
/// 这么久没有任何消息，就允许新的连接顶替它。
const STALE_MS: u64 = 3_000;
/// 每秒最多收几条事件、攒到多少；再多就是在刷屏，断开。
const EVENTS: (f64, f64) = (20.0, 80.0);
const STATES: (f64, f64) = (90.0, 240.0);

pub enum Order {
    Roster(Arc<Roster>),
    State(State),
    Event(Event),
    /// 只告诉一个人。
    To(No, Event),
    Slip(Signed),
    Stop,
}

struct Link {
    id: u64,
    conn: Connection,
    out: mpsc::Sender<Vec<u8>>,
    heard: Arc<AtomicU64>,
    /// 谁拨过来的。两边同时拨通时，留编号小的那边拨的。
    dialer: No,
}

enum Inner {
    Up(No, No, Connection, SendStream, RecvStream),
    DialFailed(No),
    Down(No, u64),
}

pub struct Mesh {
    me: No,
    room: String,
    keys: Arc<Keys>,
    trust: Arc<Mutex<UnifiedTrustState>>,
    client: Arc<SdrQuicClient>,
    members: HashMap<No, Member>,
    links: HashMap<No, Link>,
    /// 下次什么时候拨，已经失败几次；正在拨的时候是空。
    dials: HashMap<No, (Option<Instant>, u32)>,
    news: std::sync::mpsc::Sender<News>,
    inner: mpsc::UnboundedSender<Inner>,
    clock: Instant,
    count: u64,
}

fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    out.extend((body.len() as u32 + 1).to_le_bytes());
    out.push(kind);
    out.extend(body);
    out
}

/// 绑一个端口收别人的连接。
pub fn bind(at: SocketAddr) -> Result<std::net::UdpSocket, String> {
    std::net::UdpSocket::bind(at).map_err(|e| format!("绑不了端口 {at}: {e}"))
}

pub async fn run(
    me: No,
    room: String,
    keys: Arc<Keys>,
    socket: std::net::UdpSocket,
    mut orders: mpsc::UnboundedReceiver<Order>,
    news: std::sync::mpsc::Sender<News>,
) -> Result<(), String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let out_at = match socket.local_addr() {
        Ok(a) if a.ip().is_loopback() => SocketAddr::new(a.ip(), 0),
        _ => SocketAddr::from(([0, 0, 0, 0], 0)),
    };
    let trust = Arc::new(Mutex::new(UnifiedTrustState::default()));
    let (socket, mux) =
        SdrRelayMuxSocket::wrap_std(socket, PacketBufPool::new(), None).map_err(|e| text(&e))?;
    let server = SdrMultiProfileQuicServer::bind_on_socket(
        socket,
        &keys.0,
        Arc::clone(&trust),
        MultiProfileServerOptions {
            namespaces: vec![KIND],
            ..MultiProfileServerOptions::default()
        },
        mux.registry(),
        4 << 20,
        1 << 20,
        Some(SdrTransportProfile::DirectLan),
        2,
    )
    .map_err(|e| text(&e))?;
    let (socket, _mux) =
        SdrRelayMuxSocket::bind(out_at, PacketBufPool::new(), None).map_err(|e| text(&e))?;
    let client = SdrQuicClient::on_socket(socket, PeerSessionStorePool::new(), KIND)
        .map_err(|e| text(&e))?;
    let (inner, mut inbox) = mpsc::unbounded_channel();
    let mut mesh = Mesh {
        me,
        room,
        keys,
        trust,
        client: Arc::new(client),
        members: HashMap::new(),
        links: HashMap::new(),
        dials: HashMap::new(),
        news,
        inner,
        clock: Instant::now(),
        count: 0,
    };
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            order = orders.recv() => match order {
                // 退出房间、关程序。
                Some(Order::Stop) | None => break,
                Some(order) => mesh.obey(order),
            },
            got = server.accept() => match got {
                Ok(Some(peer)) => mesh.greet_visitor(peer.conn, peer.canonical_fp_sha384),
                _ => return Err("收不了别人的连接".to_owned()),
            },
            Some(what) = inbox.recv() => mesh.settle(what),
            _ = tick.tick() => mesh.dial(),
        }
    }
    for link in mesh.links.values() {
        link.conn.close(0u32.into(), b"bye");
    }
    // 留一点时间把告别发出去，对方马上就知道，不用等超时。
    tokio::time::sleep(Duration::from_millis(120)).await;
    mesh.client.close();
    server.close();
    tokio::time::sleep(Duration::from_millis(60)).await;
    Ok(())
}

impl Mesh {
    fn obey(&mut self, order: Order) {
        match order {
            Order::Roster(r) => self.take_roster(&r),
            Order::State(s) => {
                let bytes = Bytes::copy_from_slice(&s.encode());
                for link in self.links.values() {
                    // 发不出去就算了，下一次的更新。
                    let _ = link.conn.send_datagram(bytes.clone());
                }
            }
            Order::Event(e) => self.broadcast(&frame(EVENT, &e.encode())),
            Order::To(no, e) => {
                if let Some(link) = self.links.get(&no) {
                    let _ = link.out.try_send(frame(EVENT, &e.encode()));
                }
            }
            Order::Slip(s) => {
                let body = serde_json::to_vec(&s).unwrap_or_default();
                self.broadcast(&frame(SLIP, &body));
            }
            Order::Stop => {}
        }
    }

    fn broadcast(&mut self, bytes: &[u8]) {
        for link in self.links.values() {
            if link.out.try_send(bytes.to_vec()).is_err() {
                // 堵得厉害：断开重连，比丢掉中间几条好。
                link.conn.close(3u32.into(), b"slow");
            }
        }
    }

    fn take_roster(&mut self, r: &Roster) {
        let mut trust = self.trust.lock().unwrap_or_else(PoisonError::into_inner);
        let gone: Vec<No> = self
            .members
            .keys()
            .copied()
            .filter(|no| r.members.iter().all(|m| m.no != *no))
            .collect();
        for no in gone {
            if let Some(m) = self.members.remove(&no) {
                trust.revoke_peer(&m.record.canonical_fp_sha384);
            }
            self.dials.remove(&no);
            if let Some(link) = self.links.remove(&no) {
                link.conn.close(1u32.into(), b"removed");
                let _ = self.news.send(News::Lost(no));
            }
        }
        for m in r.members.iter().filter(|m| m.no != self.me) {
            let old = self.members.insert(m.no, m.clone());
            if old.is_none() && trust.insert_paired_record(m.record.clone()).is_err() {
                self.members.remove(&m.no);
                continue;
            }
            // 换了地址或者刚上线，马上再拨。
            if old.is_none_or(|o| o.addrs != m.addrs) && !self.links.contains_key(&m.no) {
                let wait = if self.me < m.no { 0 } else { 2_500 };
                let at = Instant::now() + Duration::from_millis(wait);
                self.dials.insert(m.no, (Some(at), 0));
            }
        }
    }

    /// 到时间的就拨。编号小的先拨，另一边等一会儿再试，防火墙只挡一个方向时也连得上。
    fn dial(&mut self) {
        let now = Instant::now();
        for (&no, (at, _)) in &mut self.dials {
            let Some(m) = self.members.get(&no) else {
                continue;
            };
            if self.links.contains_key(&no) || m.addrs.is_empty() || at.is_none_or(|t| t > now) {
                continue;
            }
            *at = None;
            let (client, keys) = (Arc::clone(&self.client), Arc::clone(&self.keys));
            let (m, room, me) = (m.clone(), self.room.clone(), self.me);
            let inner = self.inner.clone();
            tokio::spawn(async move {
                let got = reach(&client, &keys, &m).await;
                let what = match got {
                    Some(conn) => match hello(&conn, &room).await {
                        Some((send, receive)) => Inner::Up(m.no, me, conn, send, receive),
                        None => {
                            conn.close(2u32.into(), b"not a zoo");
                            Inner::DialFailed(m.no)
                        }
                    },
                    None => Inner::DialFailed(m.no),
                };
                let _ = inner.send(what);
            });
        }
    }

    fn greet_visitor(&self, conn: Connection, fp: [u8; SHA384_BYTES]) {
        let who = self
            .members
            .values()
            .find(|m| m.record.canonical_fp_sha384 == fp)
            .map(|m| m.no);
        let Some(no) = who else {
            conn.close(1u32.into(), b"unknown");
            return;
        };
        let (room, inner) = (self.room.clone(), self.inner.clone());
        tokio::spawn(async move {
            match hello(&conn, &room).await {
                Some((send, receive)) => {
                    let _ = inner.send(Inner::Up(no, no, conn, send, receive));
                }
                None => conn.close(2u32.into(), b"not a zoo"),
            }
        });
    }

    fn settle(&mut self, what: Inner) {
        match what {
            Inner::DialFailed(no) => {
                if let Some((at, tries)) = self.dials.get_mut(&no) {
                    *tries += 1;
                    let wait = (2 * u64::from(*tries)).min(20);
                    *at = Some(Instant::now() + Duration::from_secs(wait));
                }
            }
            Inner::Down(no, id) => {
                if self.links.get(&no).is_some_and(|l| l.id == id) {
                    self.links.remove(&no);
                    let _ = self.news.send(News::Lost(no));
                    let at = Instant::now() + Duration::from_secs(1);
                    self.dials.insert(no, (Some(at), 0));
                }
            }
            Inner::Up(no, dialer, conn, send, receive) => {
                self.welcome(no, dialer, conn, send, receive);
            }
        }
    }

    fn welcome(
        &mut self,
        no: No,
        dialer: No,
        conn: Connection,
        send: SendStream,
        receive: RecvStream,
    ) {
        let Some(member) = self.members.get(&no) else {
            conn.close(1u32.into(), b"removed");
            return;
        };
        if let Some(old) = self.links.get(&no) {
            let quiet = self.clock.elapsed().as_millis() as u64 - old.heard.load(Relaxed);
            let better = dialer < old.dialer || quiet > STALE_MS;
            if !better {
                conn.close(0u32.into(), b"duplicate");
                return;
            }
            old.conn.close(0u32.into(), b"duplicate");
        }
        self.count += 1;
        let id = self.count;
        let heard = Arc::new(AtomicU64::new(self.clock.elapsed().as_millis() as u64));
        let (out, queue) = mpsc::channel(256);
        let reader = Reader {
            no,
            ed: member.ed(),
            room: self.room.clone(),
            news: self.news.clone(),
            heard: Arc::clone(&heard),
            clock: self.clock,
        };
        let inner = self.inner.clone();
        let c = conn.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = write(send, queue) => {}
                () = reader.events(receive) => {}
                () = reader.states(&c) => {}
                _ = c.closed() => {}
            }
            c.close(0u32.into(), b"bye");
            let _ = inner.send(Inner::Down(no, id));
        });
        self.links.insert(
            no,
            Link {
                id,
                conn,
                out,
                heard,
                dialer,
            },
        );
        self.dials.insert(no, (None, 0));
        // 顶替旧连接也要说：对方可能刚重开程序，要告诉它现在这一局。
        let _ = self.news.send(News::Linked(no));
    }
}

/// 几个地址一起试，谁先通用谁。
async fn reach(client: &SdrQuicClient, keys: &Keys, m: &Member) -> Option<Connection> {
    let mut tries: Vec<_> = m
        .addrs
        .iter()
        .map(|addr| {
            Box::pin(async move {
                let dial = client.connect_with_profile_and_initial_rtt(
                    *addr,
                    &keys.0,
                    &m.record,
                    CryptoProfileId::HybridBalanced,
                    SdrTransportProfile::DirectLan,
                    None,
                );
                match timeout(Duration::from_secs(DIAL_SEC), dial).await {
                    Ok(Ok((conn, _))) => Some(conn),
                    _ => None,
                }
            })
        })
        .collect();
    std::future::poll_fn(move |cx| {
        let mut i = 0;
        while i < tries.len() {
            match tries[i].as_mut().poll(cx) {
                std::task::Poll::Ready(Some(conn)) => return std::task::Poll::Ready(Some(conn)),
                std::task::Poll::Ready(None) => drop(tries.swap_remove(i)),
                std::task::Poll::Pending => i += 1,
            }
        }
        if tries.is_empty() {
            std::task::Poll::Ready(None)
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

/// 两边各说一次暗号：是动物园、版本一样、在同一个房间。
async fn hello(conn: &Connection, room: &str) -> Option<(SendStream, RecvStream)> {
    let word = [HELLO, &VERSION.to_le_bytes(), room.as_bytes()].concat();
    let talk = async {
        let mut send = conn.open_uni().await.ok()?;
        send.write_all(&word).await.ok()?;
        let mut receive = conn.accept_uni().await.ok()?;
        let mut got = vec![0; word.len()];
        receive.read_exact(&mut got).await.ok()?;
        (got == word).then_some((send, receive))
    };
    timeout(Duration::from_secs(3), talk).await.ok().flatten()
}

async fn write(mut send: SendStream, mut queue: mpsc::Receiver<Vec<u8>>) {
    while let Some(bytes) = queue.recv().await {
        if send.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

struct Reader {
    no: No,
    ed: Vec<u8>,
    room: String,
    news: std::sync::mpsc::Sender<News>,
    heard: Arc<AtomicU64>,
    clock: Instant,
}

/// 限流：每秒补几个，最多攒几个。
struct Bucket {
    left: f64,
    at: Instant,
    per_sec: f64,
    most: f64,
}

impl Bucket {
    fn new((per_sec, most): (f64, f64)) -> Self {
        Self {
            left: most,
            at: Instant::now(),
            per_sec,
            most,
        }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        let more = now.duration_since(self.at).as_secs_f64() * self.per_sec;
        self.at = now;
        self.left = (self.left + more).min(self.most) - 1.0;
        let ok = self.left >= 0.0;
        self.left = self.left.max(0.0);
        ok
    }
}

impl Reader {
    fn hear(&self) {
        self.heard
            .store(self.clock.elapsed().as_millis() as u64, Relaxed);
    }

    /// 位置：多了就丢，不断开。
    async fn states(&self, conn: &Connection) {
        let mut bucket = Bucket::new(STATES);
        while let Ok(bytes) = conn.read_datagram().await {
            self.hear();
            if let Some(s) = State::decode(&bytes).filter(|_| bucket.take()) {
                let _ = self.news.send(News::State(self.no, s));
            }
        }
    }

    /// 事件和单子。看不懂、太长、刷屏，都断开。
    async fn events(&self, mut receive: RecvStream) {
        let mut bucket = Bucket::new(EVENTS);
        loop {
            let mut size = [0; 4];
            if receive.read_exact(&mut size).await.is_err() {
                return;
            }
            let size = u32::from_le_bytes(size) as usize;
            if !(1..=LONGEST).contains(&size) || !bucket.take() {
                return;
            }
            let mut body = vec![0; size];
            if receive.read_exact(&mut body).await.is_err() {
                return;
            }
            self.hear();
            let news = match body[0] {
                EVENT => Event::decode(&body[1..]).map(|e| News::Event(self.no, e)),
                SLIP => serde_json::from_slice::<Signed>(&body[1..])
                    .ok()
                    .and_then(|signed| {
                        let (id, slip) = slip::check(&signed, &self.room, self.no, &self.ed)?;
                        Some(News::Slip(id, slip, signed))
                    }),
                _ => None,
            };
            let Some(news) = news else {
                return;
            };
            let _ = self.news.send(news);
        }
    }
}
