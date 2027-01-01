//! 一局的单子：挨打的人写清楚挨了谁多少打、被谁撂倒，签上名。

use moni_core::zoo::No;
use moni_core::zoo::level::{Down, Slip, With};
use moni_core::zoo::wire::Start;
use serde::{Deserialize, Serialize};

use crate::{Keys, decode, encode};

const DOMAIN: &[u8] = b"moni-zoo-slip-v1\0";
/// 一张单子最长多少字节，再长就是乱写的。
pub const LONGEST: usize = 24 << 10;

#[derive(Debug, Deserialize, Serialize)]
struct Body {
    v: u32,
    room: String,
    #[serde(rename = "match")]
    id: String,
    no: No,
    start: u64,
    secs: u16,
    rev: u32,
    kos: Vec<Ko>,
    hurt: Vec<Hurt>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Ko {
    by: No,
    with: String,
    at: f64,
    help: Vec<No>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Hurt {
    by: No,
    ram: u32,
    shot: u32,
}

/// 签了名的单子，原样传、原样存。
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Signed {
    pub body: String,
    pub sig_b64: String,
}

/// 16 个字节写成 UUID 的样子。
pub fn uuid(id: [u8; 16]) -> String {
    let h: String = id.iter().map(|b| format!("{b:02x}")).collect();
    let part = |a: usize, b: usize| &h[a..b];
    format!(
        "{}-{}-{}-{}-{}",
        part(0, 8),
        part(8, 12),
        part(12, 16),
        part(16, 20),
        part(20, 32)
    )
}

pub fn from_uuid(text: &str) -> Option<[u8; 16]> {
    let hex: Vec<u8> = text.bytes().filter(|b| *b != b'-').collect();
    if text.len() != 36 || hex.len() != 32 {
        return None;
    }
    let mut id = [0; 16];
    for (out, pair) in id.iter_mut().zip(hex.chunks(2)) {
        *out = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(id)
}

fn message(body: &str) -> Vec<u8> {
    [DOMAIN, body.as_bytes()].concat()
}

pub fn sign(keys: &Keys, room: &str, start: &Start, slip: &Slip) -> Signed {
    let body = Body {
        v: 1,
        room: room.to_owned(),
        id: uuid(start.id),
        no: slip.no,
        start: start.unix,
        secs: start.rules.secs,
        rev: start.rev,
        kos: slip
            .downs
            .iter()
            .map(|d| Ko {
                by: d.by,
                with: if d.with == With::Ram { "ram" } else { "shot" }.to_owned(),
                at: d.at,
                help: d.help.clone(),
            })
            .collect(),
        hurt: slip
            .hurt
            .iter()
            .map(|&(by, ram, shot)| Hurt { by, ram, shot })
            .collect(),
    };
    let body = serde_json::to_string(&body).expect("都是普通的数和字");
    let sig_b64 = encode(&keys.0.sign_ed25519(&message(&body)));
    Signed { body, sig_b64 }
}

/// 服务端的限制，超了它不会收，存下来只会堵着后面的。
fn is_sane(b: &Body) -> bool {
    let mut by: Vec<No> = b.hurt.iter().map(|h| h.by).collect();
    by.sort_unstable();
    by.dedup();
    let secs = f64::from(b.secs);
    (60..=600).contains(&b.secs)
        && b.kos.len() <= usize::from(b.secs) / 2 + 1
        && b.hurt.len() <= 80
        && by.len() == b.hurt.len()
        && b.hurt
            .iter()
            .all(|h| h.by != b.no && h.ram <= 100_000 && h.shot <= 100_000)
        && b.kos
            .iter()
            .all(|k| k.by != b.no && k.help.len() <= 40 && (0.0..=secs + 5.0).contains(&k.at))
}

/// 核对是不是 `no` 本人签的、是不是这个房间的，返回是哪一局和内容。
pub fn check(signed: &Signed, room: &str, no: No, ed: &[u8]) -> Option<([u8; 16], Slip)> {
    if signed.body.len() > LONGEST {
        return None;
    }
    let sig = decode(&signed.sig_b64)?;
    sdr_crypto::verify_ed25519(ed, &message(&signed.body), &sig).ok()?;
    let b: Body = serde_json::from_str(&signed.body).ok()?;
    if b.v != 1 || b.room != room || b.no != no || !is_sane(&b) {
        return None;
    }
    let downs = b
        .kos
        .into_iter()
        .map(|k| {
            let with = match k.with.as_str() {
                "ram" => With::Ram,
                "shot" => With::Shot,
                _ => return None,
            };
            k.at.is_finite().then_some(Down {
                by: k.by,
                with,
                at: k.at,
                help: k.help,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let hurt = b.hurt.iter().map(|h| (h.by, h.ram, h.shot)).collect();
    Some((from_uuid(&b.id)?, Slip { no, downs, hurt }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use moni_core::zoo::rules::Rules;

    #[test]
    fn a_slip_is_only_accepted_from_its_own_author_in_its_own_room() {
        let (me, other) = (Keys::new(None).unwrap(), Keys::new(None).unwrap());
        let start = Start {
            id: [0xa5; 16],
            from: 0,
            unix: 1_798_782_167,
            seed: 1,
            rev: 3,
            rules: Rules::default(),
        };
        let slip = Slip {
            no: 3,
            downs: vec![Down {
                by: 1,
                with: With::Shot,
                at: 42.5,
                help: vec![2],
            }],
            hurt: vec![(1, 30, 84)],
        };
        let signed = sign(&me, "room", &start, &slip);
        let ed = me.0.ed25519_public_key_array();
        let good = Some(([0xa5; 16], slip.clone()));
        assert_eq!(check(&signed, "room", 3, &ed), good);
        assert_eq!(check(&signed, "room", 2, &ed), None);
        assert_eq!(check(&signed, "another", 3, &ed), None);
        let wrong = other.0.ed25519_public_key_array();
        assert_eq!(check(&signed, "room", 3, &wrong), None);
        // 没完没了的、自己打自己的，签名对也不要。
        let many = Slip {
            downs: vec![slip.downs[0].clone(); 400],
            ..slip.clone()
        };
        let myself = Slip {
            hurt: vec![(3, 1, 1)],
            ..slip.clone()
        };
        let twice = Slip {
            hurt: vec![(1, 1, 1), (1, 1, 1)],
            ..slip.clone()
        };
        for bad in [many, myself, twice] {
            assert_eq!(
                check(&sign(&me, "room", &start, &bad), "room", 3, &ed),
                None
            );
        }
        let mut edited = signed.clone();
        edited.body = edited.body.replace("42.5", "43.5");
        assert_eq!(check(&edited, "room", 3, &ed), None);
    }

    #[test]
    fn match_ids_look_like_uuids() {
        let id: [u8; 16] = std::array::from_fn(|i| i as u8 * 17);
        assert_eq!(uuid(id), "00112233-4455-6677-8899-aabbccddeeff");
        assert_eq!(from_uuid(&uuid(id)), Some(id));
        assert_eq!(from_uuid("00112233"), None);
    }
}
