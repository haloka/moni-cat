//! 一局怎么算名次和经验，以及级别。服务端（buildplay 的 `internal/zoo`）照同一份标准答案算。

use super::No;
use crate::text::Text;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum With {
    Ram,
    Shot,
}

/// 倒下了一次。
#[derive(Clone, Debug, PartialEq)]
pub struct Down {
    pub by: No,
    pub with: With,
    /// 开局以后第几秒。
    pub at: f64,
    pub help: Vec<No>,
}

/// 挨打的人给自己记的账。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slip {
    pub no: No,
    pub downs: Vec<Down>,
    /// 谁撞掉我多少、射掉我多少。
    pub hurt: Vec<(No, u32, u32)>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Score {
    pub no: No,
    pub place: u32,
    pub ko: u32,
    pub out: u32,
    pub assist: u32,
    pub ram: u32,
    pub shot: u32,
    pub taken: u32,
    pub best: u32,
    pub xp: u32,
    crowns: u32,
    /// 被交了单子的人撂倒几次；被不在场的人撂倒不给经验，免得自己编。
    paid: u32,
}

/// 只认交了单子的人。按名次排好。`crown` 是戴皇冠的人，没有就写 0。
pub fn results(slips: &[Slip], crown: No) -> Vec<Score> {
    let mut all: Vec<Score> = slips
        .iter()
        .map(|s| Score {
            no: s.no,
            ..Score::default()
        })
        .collect();
    let find = |no: No| slips.iter().position(|s| s.no == no);
    let mut order = Vec::new();
    for (me, slip) in slips.iter().enumerate() {
        for (i, down) in slip.downs.iter().enumerate() {
            all[me].out += 1;
            let by = find(down.by);
            if let Some(by) = by {
                all[by].ko += 1;
                all[by].crowns += u32::from(slip.no == crown);
                all[me].paid += 1;
            }
            let mut helped: Vec<No> = down.help.clone();
            helped.sort_unstable();
            helped.dedup();
            for no in helped {
                if let Some(h) = find(no).filter(|_| no != down.by && no != slip.no) {
                    all[h].assist += 1;
                }
            }
            order.push((down.at, slip.no, i, me, by));
        }
        for &(by, ram, shot) in &slip.hurt {
            if let Some(by) = find(by) {
                all[by].ram += ram;
                all[by].shot += shot;
                all[me].taken += ram + shot;
            }
        }
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut streak = vec![0u32; all.len()];
    for (.., me, by) in order {
        if let Some(by) = by {
            streak[by] += 1;
            all[by].best = all[by].best.max(streak[by]);
        }
        streak[me] = 0;
    }
    all.sort_by_key(|s| {
        use std::cmp::Reverse;
        (Reverse(s.ko), s.out, Reverse(s.ram + s.shot), s.no)
    });
    let alone = all.len() < 2;
    for (i, s) in all.iter_mut().enumerate() {
        s.place = i as u32 + 1;
        if !alone {
            let won = if i == 0 && s.ko > 0 { 20 } else { 0 };
            s.xp = 15 + 20 * s.ko + 8 * s.assist + 5 * s.paid + 15 * s.crowns + won;
        }
    }
    all
}

pub const TOP_LEVEL: u32 = 30;
/// 一天最多拿多少经验。
pub const DAY_XP: u32 = 400;

/// 这一局实际涨多少：当天第一局多 30，一天封顶。`today` 是今天已经有的。
pub fn gain(xp: u32, today: u32) -> u32 {
    if xp == 0 {
        return 0;
    }
    let first = if today == 0 { 30 } else { 0 };
    (xp + first).min(DAY_XP.saturating_sub(today))
}

/// 从 `lv` 级升到下一级要多少经验。级别只换称号和外观，不加战斗力。
pub const fn next_xp(lv: u32) -> u32 {
    60 + lv * 40
}

/// 级别、这一级已经有多少经验、升级一共要多少；满级时后两个是 0。
pub fn level_of(mut xp: u32) -> (u32, u32, u32) {
    let mut lv = 1;
    while lv < TOP_LEVEL && xp >= next_xp(lv) {
        xp -= next_xp(lv);
        lv += 1;
    }
    if lv == TOP_LEVEL {
        (lv, 0, 0)
    } else {
        (lv, xp, next_xp(lv))
    }
}

/// 从几级开始叫什么，文字在 `Words::titles`。
const TITLES: [u32; 6] = [1, 5, 10, 15, 20, 30];

/// 第几个称号，0～5。弹幕颜色、名字边框这些外观也按它换。
pub fn rank_of(lv: u32) -> usize {
    TITLES.iter().rposition(|&from| lv >= from).unwrap_or(0)
}

pub fn title(lv: u32, t: &Text) -> &'static str {
    t.zoo.titles[rank_of(lv)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn num(v: &Value) -> u32 {
        v.as_u64().unwrap() as u32
    }

    /// 和服务端用同一份标准答案。
    #[test]
    fn results_and_levels_match_the_shared_answers() {
        let all: Value = serde_json::from_str(include_str!("results.json")).unwrap();
        let cases = all["cases"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let slips: Vec<Slip> = case["slips"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| Slip {
                    no: num(&s["no"]),
                    downs: s["kos"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|k| Down {
                            by: num(&k["by"]),
                            with: if k["with"] == "ram" {
                                With::Ram
                            } else {
                                With::Shot
                            },
                            at: k["at"].as_f64().unwrap(),
                            help: k["help"].as_array().unwrap().iter().map(num).collect(),
                        })
                        .collect(),
                    hurt: s["hurt"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|h| (num(&h["by"]), num(&h["ram"]), num(&h["shot"])))
                        .collect(),
                })
                .collect();
            let got = results(&slips, num(&case["crown"]));
            let want = case["want"].as_array().unwrap();
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(want) {
                let w = |k: &str| num(&w[k]);
                assert_eq!(
                    (g.no, g.place, g.ko, g.out, g.assist),
                    (w("no"), w("place"), w("ko"), w("out"), w("assist")),
                    "{}",
                    case["name"]
                );
                assert_eq!(
                    (g.ram, g.shot, g.taken, g.best, g.xp),
                    (w("ram"), w("shot"), w("taken"), w("best"), w("xp")),
                    "{}",
                    case["name"]
                );
            }
        }
        for l in all["levels"].as_array().unwrap() {
            let w = &l["want"];
            assert_eq!(
                level_of(num(&l["total"])),
                (num(&w["lv"]), num(&w["xp"]), num(&w["need"]))
            );
        }
    }

    #[test]
    fn a_day_has_a_first_match_and_a_limit() {
        assert_eq!(gain(200, 0), 230);
        assert_eq!(gain(200, 230), 170);
        assert_eq!((gain(200, 400), gain(0, 0), gain(900, 0)), (0, 0, 400));
    }

    #[test]
    fn titles_follow_the_level() {
        assert_eq!([1, 4, 5, 14, 29, 30].map(rank_of), [0, 0, 1, 2, 4, 5]);
    }
}
