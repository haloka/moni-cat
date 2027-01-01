//! 电脑之间传的东西怎么变成字节。别人发来的一律当作不可信：长度、范围不对就不要。

use super::No;
use super::level::With;
use super::rules::{FIELD_H, FIELD_W, Rules, SPEED, Shot};

/// 版本不同的不能一起玩。
pub const VERSION: u16 = 1;

/// 位置和动作，每秒 30 次；丢了就用下一次的。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub seq: u32,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    /// `Frame::index`。
    pub frame: u16,
    pub flags: Flags,
    pub hp: u16,
    pub mp: u8,
    pub skin: u8,
    /// 离地高度，按身高的几成算。
    pub lift: f64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags(pub u16);

impl Flags {
    pub const LEFT: u16 = 1;
    /// 应战中。
    pub const FIGHT: u16 = 1 << 1;
    pub const OUT: u16 = 1 << 2;
    pub const SAFE: u16 = 1 << 3;
    pub const REST: u16 = 1 << 4;
    pub const STUN: u16 = 1 << 5;
    pub const CHARGE: u16 = 1 << 6;
    const ALL: u16 = (1 << 7) - 1;

    pub const fn has(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    pub const fn with(self, bit: u16, on: bool) -> Self {
        Self(if on { self.0 | bit } else { self.0 & !bit })
    }
}

/// 开一局。`from` 是离开局还有多少毫秒，已经开了就是负的。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Start {
    pub id: [u8; 16],
    pub from: i32,
    /// 开局的 Unix 秒，单子上要写，大家用同一个。
    pub unix: u64,
    pub seed: u32,
    pub rev: u32,
    pub rules: Rules,
}

/// 走可靠通道，一条都不丢。
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Shot {
        cast: u32,
        shot: Shot,
        x: f64,
        y: f64,
        aim: f64,
    },
    /// 我挨了一下。
    Hit {
        by: No,
        with: With,
        cast: u32,
        index: u8,
        dmg: u16,
        hp: u16,
    },
    /// 我倒下了。
    Down {
        by: No,
        with: With,
        help: Vec<No>,
    },
    /// 我吃了第几条小鱼干。
    Eat {
        k: u32,
        hp: u16,
    },
    Start(Start),
}

const MOST_HELP: usize = 32;
/// 位置按 1/32 格传。
const GRID: f64 = 32.0;

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }
    fn i16(&mut self) -> Option<i16> {
        self.take().map(i16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn place(&mut self, most: f64) -> Option<f64> {
        let v = f64::from(self.u16()?) / GRID;
        (v <= most).then_some(v)
    }
}

fn place(v: f64, most: f64) -> [u8; 2] {
    ((v.clamp(0.0, most) * GRID).round() as u16).to_le_bytes()
}

const fn with_code(w: With) -> u8 {
    match w {
        With::Ram => 0,
        With::Shot => 1,
    }
}

const fn with_from(code: u8) -> Option<With> {
    match code {
        0 => Some(With::Ram),
        1 => Some(With::Shot),
        _ => None,
    }
}

impl State {
    pub const BYTES: usize = 22;

    pub fn encode(&self) -> [u8; Self::BYTES] {
        let mut out = Vec::with_capacity(Self::BYTES);
        out.push(VERSION as u8);
        out.extend(self.seq.to_le_bytes());
        out.extend(place(self.x, FIELD_W));
        out.extend(place(self.y, FIELD_H));
        for v in [self.vx, self.vy] {
            out.extend((v.clamp(-2000.0, 2000.0).round() as i16).to_le_bytes());
        }
        out.extend(self.frame.to_le_bytes());
        out.extend(self.flags.0.to_le_bytes());
        out.extend(self.hp.to_le_bytes());
        out.extend([self.mp, self.skin]);
        out.push((self.lift.clamp(0.0, 1.0) * 255.0).round() as u8);
        out.try_into().expect("长度是写死的")
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::BYTES || bytes[0] != VERSION as u8 {
            return None;
        }
        let mut r = Reader(&bytes[1..]);
        let s = Self {
            seq: r.u32()?,
            x: r.place(FIELD_W)?,
            y: r.place(FIELD_H)?,
            vx: f64::from(r.i16()?),
            vy: f64::from(r.i16()?),
            frame: r.u16()?,
            flags: Flags(r.u16()?),
            hp: r.u16()?,
            mp: r.u8()?,
            skin: r.u8()?,
            lift: f64::from(r.u8()?) / 255.0,
        };
        // 跑得比规则允许的快，就是改过程序。
        let fast = s.vx.hypot(s.vy) > SPEED * 1.05;
        (!fast && s.flags.0 & !Flags::ALL == 0 && s.mp <= 100).then_some(s)
    }
}

impl Event {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Self::Shot {
                cast,
                shot,
                x,
                y,
                aim,
            } => {
                out.push(1);
                out.extend(cast.to_le_bytes());
                out.push(*shot as u8);
                out.extend(place(*x, FIELD_W));
                out.extend(place(*y, FIELD_H));
                out.extend(((aim * 10_000.0).round() as i16).to_le_bytes());
            }
            Self::Hit {
                by,
                with,
                cast,
                index,
                dmg,
                hp,
            } => {
                out.push(2);
                out.extend(by.to_le_bytes());
                out.push(with_code(*with));
                out.extend(cast.to_le_bytes());
                out.push(*index);
                out.extend(dmg.to_le_bytes());
                out.extend(hp.to_le_bytes());
            }
            Self::Down { by, with, help } => {
                out.push(3);
                out.extend(by.to_le_bytes());
                out.push(with_code(*with));
                let help = &help[..help.len().min(MOST_HELP)];
                out.push(help.len() as u8);
                for no in help {
                    out.extend(no.to_le_bytes());
                }
            }
            Self::Eat { k, hp } => {
                out.push(4);
                out.extend(k.to_le_bytes());
                out.extend(hp.to_le_bytes());
            }
            Self::Start(s) => {
                out.push(5);
                out.extend(s.id);
                out.extend(s.from.to_le_bytes());
                out.extend(s.unix.to_le_bytes());
                out.extend(s.seed.to_le_bytes());
                out.extend(s.rev.to_le_bytes());
                let r = &s.rules;
                for v in [r.dmg, r.hp, r.mp_regen, r.ko, r.ring_mp, r.ring_n, r.secs] {
                    out.extend(v.to_le_bytes());
                }
                out.push(u8::from(r.shoot) | u8::from(r.ring) << 1 | u8::from(r.fish) << 2);
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader(bytes);
        let event = match r.u8()? {
            1 => Self::Shot {
                cast: r.u32()?,
                shot: Shot::from_code(r.u8()?)?,
                x: r.place(FIELD_W)?,
                y: r.place(FIELD_H)?,
                aim: f64::from(r.i16()?) / 10_000.0,
            },
            2 => Self::Hit {
                by: r.u32()?,
                with: with_from(r.u8()?)?,
                cast: r.u32()?,
                index: r.u8()?,
                dmg: r.u16()?,
                hp: r.u16()?,
            },
            3 => {
                let (by, with, n) = (r.u32()?, with_from(r.u8()?)?, usize::from(r.u8()?));
                if n > MOST_HELP {
                    return None;
                }
                let help = (0..n).map(|_| r.u32()).collect::<Option<Vec<_>>>()?;
                Self::Down { by, with, help }
            }
            4 => Self::Eat {
                k: r.u32()?,
                hp: r.u16()?,
            },
            5 => {
                let (id, from) = (r.take()?, r.take().map(i32::from_le_bytes)?);
                let unix = r.take().map(u64::from_le_bytes)?;
                let (seed, rev) = (r.u32()?, r.u32()?);
                let mut n = [0u16; 7];
                for v in &mut n {
                    *v = r.u16()?;
                }
                let on = r.u8()?;
                let [dmg, hp, mp_regen, ko, ring_mp, ring_n, secs] = n;
                let rules = Rules {
                    dmg,
                    hp,
                    mp_regen,
                    ko,
                    ring_mp,
                    ring_n,
                    secs,
                    shoot: on & 1 != 0,
                    ring: on & 2 != 0,
                    fish: on & 4 != 0,
                };
                let soon = from <= 60_000 && from >= -i32::from(rules.secs.min(600) as i16) * 1000;
                if on > 7 || !rules.is_fair() || !soon {
                    return None;
                }
                Self::Start(Start {
                    id,
                    from,
                    unix,
                    seed,
                    rev,
                    rules,
                })
            }
            _ => return None,
        };
        // 后面不该还有东西。
        r.0.is_empty().then_some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::super::rules::Random;
    use super::*;

    fn samples() -> Vec<Event> {
        vec![
            Event::Shot {
                cast: 7,
                shot: Shot::Ring,
                x: 12.5,
                y: 899.0,
                aim: -3.1,
            },
            Event::Hit {
                by: 3,
                with: With::Ram,
                cast: 0,
                index: 0,
                dmg: 12,
                hp: 88,
            },
            Event::Down {
                by: 3,
                with: With::Shot,
                help: vec![1, 2],
            },
            Event::Eat { k: 4, hp: 100 },
            Event::Start(Start {
                id: [9; 16],
                from: -4_000,
                unix: 1_798_782_167,
                seed: 5,
                rev: 3,
                rules: Rules::default(),
            }),
        ]
    }

    #[test]
    fn everything_survives_the_trip() {
        for e in samples() {
            assert_eq!(Event::decode(&e.encode()), Some(e));
        }
        let s = State {
            seq: 77,
            x: 800.25,
            y: 33.5,
            vx: -899.0,
            vy: 12.0,
            frame: 89,
            flags: Flags(Flags::LEFT | Flags::OUT),
            hp: 300,
            mp: 100,
            skin: 3,
            lift: 1.0,
        };
        assert_eq!(State::decode(&s.encode()), Some(s));
    }

    #[test]
    fn broken_or_cheating_bytes_are_refused() {
        for e in samples() {
            let good = e.encode();
            for cut in 0..good.len() {
                assert_eq!(Event::decode(&good[..cut]), None, "{e:?}");
            }
            let mut long = good.clone();
            long.push(0);
            assert_eq!(Event::decode(&long), None);
        }
        let fast = State {
            vx: 1500.0,
            ..State::default()
        };
        assert_eq!(State::decode(&fast.encode()), None);
        let unfair = Rules {
            dmg: 900,
            ..Rules::default()
        };
        let start = Event::Start(Start {
            id: [0; 16],
            from: 0,
            unix: 0,
            seed: 0,
            rev: 0,
            rules: unfair,
        });
        assert_eq!(Event::decode(&start.encode()), None);
        // 乱写的字节不能让程序崩溃。
        let mut r = Random::new(3);
        for _ in 0..200_000 {
            let n = (r.roll() * 60.0) as usize;
            let junk: Vec<u8> = (0..n).map(|_| (r.roll() * 256.0) as u8).collect();
            let _ = Event::decode(&junk);
            let _ = State::decode(&junk);
        }
    }
}
