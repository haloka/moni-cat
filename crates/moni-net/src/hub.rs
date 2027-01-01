//! 和 imehub 说话。名单要核对签名，收到的每一项都当作不可信。

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use moni_core::zoo::No;
use moni_core::zoo::rules::Rules;
use sdr_crypto::{MLDSA87_PUBKEY_BYTES, PairedPeerRecord, verify_ed25519};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::slip::Signed;
use crate::{Keys, decode, encode};

pub const HUB: &str = "https://imehub.socie.link";
/// imehub 签名单用的公钥：`<编号>:<公钥>`。
const HUB_KEYS: &[&str] = &["ck-202612:Fo0ZQhgtVGLAEToQGE8AY819c5uawGRqvR4qHzxpquM"];
const ROSTER: &[u8] = b"moni-zoo-roster-v1\0";
const JOIN: &str = "moni-zoo-join-v1";
const LARGEST: usize = 4 << 20;
/// 一个房间最多多少人，多了就是名单坏了。
const MOST: usize = 64;

/// 发一个 POST 并等回复，连不上返回 `None`。各系统用自己的联网办法。
pub trait Http: Send + Sync {
    fn post(&self, url: &str, token: Option<&str>, body: &str) -> Option<(u16, Vec<u8>)>;
}

/// 只连本机的 `http://127.0.0.1`，开发和测试用。
pub struct Local;

impl Http for Local {
    fn post(&self, url: &str, token: Option<&str>, body: &str) -> Option<(u16, Vec<u8>)> {
        let rest = url.strip_prefix("http://")?;
        let (host, path) = rest.split_at(rest.find('/')?);
        let addr: SocketAddr = host
            .parse()
            .ok()
            .filter(|a: &SocketAddr| a.ip().is_loopback())?;
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(40))).ok()?;
        let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
        let head = format!(
            "POST {path} HTTP/1.0\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).ok()?;
        s.write_all(body.as_bytes()).ok()?;
        let mut got = Vec::new();
        s.take(LARGEST as u64).read_to_end(&mut got).ok()?;
        let cut = got.windows(4).position(|w| w == b"\r\n\r\n")?;
        let status = std::str::from_utf8(got.get(9..12)?).ok()?.parse().ok()?;
        Some((status, got[cut + 4..].to_vec()))
    }
}

/// 为什么不行。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Why {
    BadCode,
    OldCode,
    Full,
    Kicked,
    Closed,
    /// token 不认了，要重新加入。
    Forgotten,
    BadName,
    /// 这台电脑的时间差得太多。
    Clock,
    Busy,
    Network,
    /// 服务端明说这个请求不对，再发一遍也一样。
    Refused,
    /// 签名不对，或者看不懂：版本太旧，也可能是代理、登录页插了一脚。
    Strange,
}

fn why(status: u16, body: &[u8]) -> Why {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let code = v["error"]["code"]
        .as_str()
        .or(v["code"].as_str())
        .or(v["error"].as_str())
        .unwrap_or_default();
    match code {
        "bad_code" => Why::BadCode,
        "code_expired" => Why::OldCode,
        "room_full" => Why::Full,
        "kicked" => Why::Kicked,
        "room_closed" => Why::Closed,
        "bad_token" => Why::Forgotten,
        "bad_name" => Why::BadName,
        "bad_clock" => Why::Clock,
        "rate_limited" => Why::Busy,
        "bad_request" | "invalid" => Why::Refused,
        _ if status == 429 => Why::Busy,
        _ if status >= 500 => Why::Network,
        _ => Why::Strange,
    }
}

#[derive(Clone, Debug)]
pub struct Member {
    pub no: No,
    pub name: String,
    pub skin: u8,
    pub level: u32,
    pub crown: bool,
    pub online: bool,
    pub addrs: Vec<SocketAddr>,
    pub(crate) record: PairedPeerRecord,
}

impl Member {
    pub(crate) fn ed(&self) -> Vec<u8> {
        self.record
            .ed25519_pubkey
            .map_or(Vec::new(), |k| k.to_vec())
    }
}

#[derive(Clone, Debug)]
pub struct Roster {
    pub room: String,
    pub name: String,
    pub seq: u64,
    pub rev: u32,
    pub rules: Rules,
    pub members: Vec<Member>,
}

#[derive(Deserialize)]
struct Envelope {
    payload_b64: String,
    sigs: Vec<Sig>,
}

#[derive(Deserialize)]
struct Sig {
    kid: String,
    sig_b64: String,
}

#[derive(Deserialize)]
struct RawRoster {
    v: u32,
    room: String,
    name: String,
    seq: u64,
    rev: u32,
    rules: RawRules,
    members: Vec<RawMember>,
}

#[derive(Deserialize)]
struct RawRules {
    dmg: u16,
    hp: u16,
    mp_regen: u16,
    ko: u16,
    ring_mp: u16,
    ring_n: u16,
    secs: u16,
    shoot: bool,
    ring: bool,
    fish: bool,
}

#[derive(Deserialize)]
struct RawMember {
    no: No,
    name: String,
    skin: u8,
    level: u32,
    crown: bool,
    online: bool,
    mldsa_b64: String,
    ed_b64: String,
    addrs: Option<Vec<String>>,
}

/// 认得的公钥。
#[derive(Clone)]
pub struct HubKeys(Vec<(String, Vec<u8>)>);

impl Default for HubKeys {
    fn default() -> Self {
        Self::parse(HUB_KEYS.iter().copied()).expect("写死的公钥")
    }
}

impl HubKeys {
    pub fn parse<'a>(keys: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        keys.into_iter()
            .map(|k| {
                let (kid, key) = k.trim().split_once(':')?;
                let key = decode(key).filter(|k| k.len() == 32)?;
                Some((kid.to_owned(), key))
            })
            .collect::<Option<Vec<_>>>()
            .filter(|k| !k.is_empty())
            .map(Self)
    }

    /// 核对签名，再看内容。
    fn open(&self, envelope: Value) -> Option<Roster> {
        let e: Envelope = serde_json::from_value(envelope).ok()?;
        let payload = decode(&e.payload_b64)?;
        let message = [ROSTER, &payload].concat();
        let good = e.sigs.iter().take(4).any(|s| {
            let known = self.0.iter().filter(|(kid, _)| *kid == s.kid);
            decode(&s.sig_b64).is_some_and(|sig| {
                known
                    .into_iter()
                    .any(|(_, key)| verify_ed25519(key, &message, &sig).is_ok())
            })
        });
        if !good {
            return None;
        }
        let r: RawRoster = serde_json::from_slice(&payload).ok()?;
        let x = &r.rules;
        let rules = Rules {
            dmg: x.dmg,
            hp: x.hp,
            mp_regen: x.mp_regen,
            ko: x.ko,
            ring_mp: x.ring_mp,
            ring_n: x.ring_n,
            secs: x.secs,
            shoot: x.shoot,
            ring: x.ring,
            fish: x.fish,
        };
        if r.v != 1 || !rules.is_fair() || r.members.len() > MOST {
            return None;
        }
        let members = r.members.into_iter().map(member).collect::<Option<_>>()?;
        Some(Roster {
            room: r.room,
            name: r.name,
            seq: r.seq,
            rev: r.rev,
            rules,
            members,
        })
    }
}

fn member(m: RawMember) -> Option<Member> {
    let mldsa: [u8; MLDSA87_PUBKEY_BYTES] = decode(&m.mldsa_b64)?.try_into().ok()?;
    let ed: [u8; 32] = decode(&m.ed_b64)?.try_into().ok()?;
    let addrs = m.addrs.unwrap_or_default();
    Some(Member {
        no: m.no,
        // 名字要画在屏幕上，太长、看不见的字都不要。
        name: m
            .name
            .chars()
            .filter(|c| !c.is_control())
            .take(16)
            .collect(),
        skin: m.skin,
        level: m.level.min(moni_core::zoo::level::TOP_LEVEL),
        crown: m.crown,
        online: m.online,
        addrs: addrs
            .iter()
            .filter_map(|a| a.parse().ok())
            .filter(is_near)
            .take(8)
            .collect(),
        record: PairedPeerRecord::with_ed25519(mldsa, ed),
    })
}

/// 只连公司里、家里的地址和本机，名单里写了别的也不连。
fn is_near(a: &SocketAddr) -> bool {
    let near = match a.ip() {
        std::net::IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_private() || ip.is_loopback() || (o[0] == 100 && o[1] & 0xc0 == 64)
        }
        std::net::IpAddr::V6(ip) => ip.is_loopback() || ip.segments()[0] & 0xfe00 == 0xfc00,
    };
    near && a.port() >= 1024
}

/// 从一段话里找出房间码，写成大写、不带横线。群里的整条消息都可以贴进来。
pub fn find_code(text: &str) -> Option<String> {
    const LETTERS: &str = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .map(|w| w.replace('-', "").to_ascii_uppercase())
        .find(|w| w.len() == 8 && w.chars().all(|c| LETTERS.contains(c)))
}

/// 名字算多宽：汉字、假名这些算 2，其余算 1。
pub fn width(name: &str) -> usize {
    name.chars()
        .map(|c| if (c as u32) < 0x1100 { 1 } else { 2 })
        .sum()
}

pub fn is_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && width(name) <= 16 && !name.chars().any(char::is_control)
}

/// 加入以后要记住的。
#[derive(Clone, Debug)]
pub struct Joined {
    pub room: String,
    pub no: No,
    pub token: String,
    pub roster: Roster,
}

pub struct Hub {
    http: Box<dyn Http>,
    base: String,
    keys: HubKeys,
}

impl Hub {
    pub fn new(http: Box<dyn Http>, base: &str, keys: HubKeys) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
            keys,
        }
    }

    fn call(&self, what: &str, token: Option<&str>, body: &Value) -> Result<Value, Why> {
        let url = format!("{}/api/v1/zoo/{what}", self.base);
        let (status, got) = self
            .http
            .post(&url, token, &body.to_string())
            .ok_or(Why::Network)?;
        if status != 200 {
            return Err(why(status, &got));
        }
        serde_json::from_slice(&got).map_err(|_| Why::Strange)
    }

    pub fn join(
        &self,
        keys: &Keys,
        code: &str,
        name: &str,
        skin: u8,
        addrs: &[SocketAddr],
    ) -> Result<Joined, Why> {
        let code = find_code(code).ok_or(Why::BadCode)?;
        let name = name.trim();
        if !is_name(name) {
            return Err(Why::BadName);
        }
        let at = now();
        let ed = keys.0.ed25519_public_key_array();
        let message = [
            JOIN,
            &code,
            name,
            &at.to_string(),
            &keys.fingerprint(),
            &sdr_crypto::encode_hex(&ed),
        ]
        .join("\0");
        let strong = keys.0.sign(message.as_bytes()).map_err(|_| Why::Strange)?;
        let body = json!({
            "v": 1, "code": code, "name": name, "skin": skin, "at": at,
            "mldsa_b64": encode(keys.0.public_key_bytes()), "ed_b64": encode(&ed),
            "addrs": texts(addrs),
            "sig_mldsa_b64": encode(&strong),
            "sig_ed_b64": encode(&keys.0.sign_ed25519(message.as_bytes())),
        });
        let mut got = self.call("join", None, &body)?;
        let roster = self.keys.open(got["roster"].take()).ok_or(Why::Strange)?;
        let text = |v: &Value| v.as_str().map(str::to_owned).ok_or(Why::Strange);
        let (room, token) = (text(&got["room"])?, text(&got["token"])?);
        let no = got["no"]
            .as_u64()
            .and_then(|n| No::try_from(n).ok())
            .filter(|_| room == roster.room)
            .ok_or(Why::Strange)?;
        Ok(Joined {
            room,
            no,
            token,
            roster,
        })
    }

    /// 名单没变就等 `wait` 秒再回，返回空。
    pub fn sync(
        &self,
        token: &str,
        have: u64,
        addrs: &[SocketAddr],
        skin: u8,
        wait: u32,
    ) -> Result<Option<Roster>, Why> {
        let body = json!({
            "v": 1, "have": have, "addrs": texts(addrs), "skin": skin, "wait": wait,
        });
        let mut got = self.call("sync", Some(token), &body)?;
        if got["changed"] != true {
            return Ok(None);
        }
        let roster = self.keys.open(got["roster"].take()).ok_or(Why::Strange)?;
        // 比手上的还旧，不要。
        Ok((roster.seq >= have).then_some(roster))
    }

    pub fn leave(&self, token: &str) -> Result<(), Why> {
        self.call("leave", Some(token), &json!({"v": 1})).map(drop)
    }

    /// 返回服务端不收的是第几张、是不是以后再交：房间今天的局数满了，明天还能交；别的再交也没用。
    pub fn slips(&self, token: &str, slips: &[Signed]) -> Result<Vec<(usize, bool)>, Why> {
        let got = self.call("slips", Some(token), &json!({"v": 1, "slips": slips}))?;
        // 没说收了几张的，不是我们的服务端在答。
        let bad = match (got["stored"].as_u64(), got["rejected"].as_array()) {
            (Some(_), Some(bad)) => bad.clone(),
            _ => return Err(Why::Strange),
        };
        Ok(bad
            .iter()
            .filter_map(|r| {
                let i = usize::try_from(r["i"].as_u64()?).ok()?;
                Some((i, r["why"] == "too_many"))
            })
            .collect())
    }

    pub fn board(&self, token: &str) -> Result<Board, Why> {
        let got = self.call("board", Some(token), &json!({"v": 1}))?;
        serde_json::from_value(got).map_err(|_| Why::Strange)
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn texts(addrs: &[SocketAddr]) -> Vec<String> {
    addrs.iter().map(ToString::to_string).collect()
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Board {
    pub me: No,
    pub level: Level,
    pub today: Today,
    pub week: Week,
    #[serde(default)]
    pub weeks: Vec<Week>,
    #[serde(default)]
    pub pets: Vec<Pet>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Level {
    pub lv: u32,
    pub xp: u32,
    pub need: u32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Today {
    pub xp: u32,
    pub cap: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Week {
    pub from: i64,
    #[serde(default)]
    pub medals: Vec<Medal>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Medal {
    pub key: String,
    pub no: No,
    pub value: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Pet {
    pub no: No,
    pub name: String,
    pub left: bool,
    pub lv: u32,
    pub games: u32,
    pub wins: u32,
    pub ko: u32,
    pub out: u32,
    pub best: u32,
    #[serde(default)]
    pub nemesis: Option<Nemesis>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Nemesis {
    pub no: No,
    pub n: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_found_in_a_whole_message() {
        let all = "墨霓动物园，房间码 K7Q4-2MFX\n复制这条消息，在猫的菜单里点“加入”";
        assert_eq!(find_code(all).as_deref(), Some("K7Q42MFX"));
        assert_eq!(find_code("k7q42mfx").as_deref(), Some("K7Q42MFX"));
        assert_eq!(find_code("K7Q4-2MF"), None);
        // 0、1、I、L、O 不会出现在房间码里。
        assert_eq!(find_code("K7Q4-2MF0"), None);
        assert_eq!(find_code(""), None);
    }

    #[test]
    fn names_are_measured_by_width() {
        assert!(is_name("一二三四五六七八") && !is_name("一二三四五六七八九"));
        assert!(is_name("abcdefghijklmnop") && !is_name("abcdefghijklmnopq"));
        assert!(!is_name("  ") && !is_name("a\nb"));
    }

    #[test]
    fn only_nearby_addresses_are_dialled() {
        let near = |a: &str| is_near(&a.parse().unwrap());
        assert!(near("192.168.1.9:5000") && near("10.1.2.3:5000") && near("127.0.0.1:5000"));
        assert!(near("172.20.0.1:5000") && near("100.64.1.1:5000"));
        assert!(!near("8.8.8.8:5000") && !near("192.168.1.9:80") && !near("100.128.0.1:5000"));
    }

    #[test]
    fn errors_are_understood() {
        let e = |code: &str| format!("{{\"error\":{{\"code\":\"{code}\",\"message\":\"x\"}}}}");
        assert_eq!(why(403, e("kicked").as_bytes()), Why::Kicked);
        assert_eq!(why(429, b"busy"), Why::Busy);
        assert_eq!(why(502, b"<html>"), Why::Network);
        assert_eq!(why(400, e("bad_request").as_bytes()), Why::Refused);
        // 代理、登录页的答复，不能当成服务端不收。
        assert_eq!(why(400, b""), Why::Strange);
        assert_eq!(why(403, b"<html>"), Why::Strange);
    }

    #[test]
    fn an_unsigned_or_altered_list_is_refused() {
        let hub = Keys::new(Some(&[4; 32])).unwrap();
        let key = encode(&hub.0.ed25519_public_key_array());
        let keys = HubKeys::parse([format!("ck-t:{key}").as_str()]).unwrap();
        let pet = Keys::new(None).unwrap();
        let payload = json!({
            "v": 1, "room": "r", "name": "研发部", "seq": 4, "at": 1, "full": 20, "rev": 2,
            "rules": {"dmg":100,"hp":100,"mp_regen":8,"ko":5,"ring_mp":80,"ring_n":24,
                      "secs":180,"shoot":true,"ring":true,"fish":true},
            "members": [{"no":1,"name":"阿明\u{7}","skin":0,"level":99,"crown":true,"online":true,
                "mldsa_b64": encode(pet.0.public_key_bytes()),
                "ed_b64": encode(&pet.0.ed25519_public_key_array()),
                "addrs": ["192.168.1.2:5000", "8.8.8.8:53", "junk"]}]
        })
        .to_string();
        let envelope = |payload: &str, kid: &str| {
            let message = [ROSTER, payload.as_bytes()].concat();
            json!({"v": 2, "payload_b64": encode(payload.as_bytes()),
                   "sigs": [{"kid": kid, "sig_b64": encode(&hub.0.sign_ed25519(&message))}]})
        };
        let got = keys.open(envelope(&payload, "ck-t")).unwrap();
        assert_eq!((got.seq, got.members.len()), (4, 1));
        let m = &got.members[0];
        assert_eq!((m.name.as_str(), m.level, m.addrs.len()), ("阿明", 30, 1));

        assert!(keys.open(envelope(&payload, "ck-other")).is_none());
        let mut forged = envelope(&payload, "ck-t");
        forged["payload_b64"] = json!(encode(payload.replace("\"seq\":4", "\"seq\":9").as_bytes()));
        assert!(keys.open(forged).is_none());
        let unfair = payload.replace("\"dmg\":100", "\"dmg\":900");
        assert!(keys.open(envelope(&unfair, "ck-t")).is_none());
        assert!(
            HubKeys::default()
                .open(envelope(&payload, "ck-t"))
                .is_none()
        );
    }
}
