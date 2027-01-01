//! 战绩先存在自己电脑上，再交给 imehub；没交成的下次接着交。

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::slip::{LONGEST, Signed};

/// 攒着没交的最多这么多张，一直连不上也不会把硬盘写满。
const MOST: usize = 2000;
/// 一次最多交几张、多少字节；服务端一次收 640 KB。
const BATCH: usize = 40;
const BATCH_BYTES: usize = 400 << 10;

#[derive(Clone)]
pub struct Files {
    dir: PathBuf,
}

impl Files {
    /// 每个房间各放各的：换了房间，原来那间没交的还留着，不会交错地方。
    pub fn open(dir: &Path, room: &str) -> Self {
        let plain = |c: &char| c.is_ascii_alphanumeric() || *c == '-';
        let room: String = room.chars().filter(plain).take(64).collect();
        let dir = dir.join(format!("room-{room}"));
        let _ = std::fs::create_dir_all(dir.join("pending"));
        Self { dir }
    }

    /// 记下一张单子：一份留底，一份等着交。
    pub fn keep(&self, id: &str, no: u32, slip: &Signed) -> std::io::Result<()> {
        let path = self.dir.join("pending").join(format!("{id}-{no}.json"));
        if path.exists() || self.pending().len() >= MOST {
            return Ok(());
        }
        let line = serde_json::to_string(slip)?;
        // 先写到旁边再改名，断电也不会留下半张。
        let half = path.with_extension("half");
        std::fs::write(&half, &line)?;
        std::fs::rename(&half, &path)?;
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("history.jsonl"))?;
        writeln!(log, "{line}")
    }

    fn pending(&self) -> Vec<PathBuf> {
        let Ok(list) = std::fs::read_dir(self.dir.join("pending")) else {
            return Vec::new();
        };
        let mut all: Vec<_> = list
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        all.sort();
        all
    }

    /// 下一批要交的。读不懂的丢掉，免得一直卡在它上面。
    pub fn batch(&self) -> Vec<(PathBuf, Signed)> {
        let (mut out, mut size) = (Vec::new(), 0);
        for path in self.pending() {
            let slip: Option<Signed> = std::fs::read_to_string(&path)
                .ok()
                .filter(|t| t.len() < LONGEST * 2)
                .and_then(|t| serde_json::from_str(&t).ok());
            match slip {
                Some(slip) => {
                    // 引号要转义，传的时候会更长。
                    size += slip.body.len() * 5 / 4 + 200;
                    if !out.is_empty() && size > BATCH_BYTES {
                        break;
                    }
                    out.push((path, slip));
                }
                None => self.done(&path),
            }
            if out.len() == BATCH {
                break;
            }
        }
        out
    }

    pub fn done(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips_wait_on_disk_until_they_are_handed_in() {
        let dir = std::env::temp_dir().join(format!("moni-zoo-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = Files::open(&dir, "r-1/..");
        let dir = dir.join("room-r-1");
        let slip = |n: u32| Signed {
            body: format!("{{\"n\":{n}}}"),
            sig_b64: "x".into(),
        };
        for n in 0..50 {
            f.keep("m", n, &slip(n)).unwrap();
            f.keep("m", n, &slip(n)).unwrap();
        }
        std::fs::write(dir.join("pending/0broken.json"), "{").unwrap();
        let first = f.batch();
        assert_eq!(first.len(), BATCH);
        first.iter().for_each(|(p, _)| f.done(p));
        let rest = f.batch();
        assert_eq!(rest.len(), 10);
        rest.iter().for_each(|(p, _)| f.done(p));
        assert!(f.batch().is_empty());
        let log = std::fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert_eq!(log.lines().count(), 50, "留底每张一次");
        for n in 0..30 {
            let big = Signed {
                body: "x".repeat(23 << 10),
                sig_b64: "x".into(),
            };
            f.keep("big", n, &big).unwrap();
        }
        assert!((5..30).contains(&f.batch().len()), "太大的分几次交");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}
