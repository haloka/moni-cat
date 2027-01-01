//! 战绩先存在自己电脑上，再交给 imehub；没交成的下次接着交。

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::slip::{LONGEST, Signed};

/// 攒着没交的最多这么多张，一直连不上也不会把硬盘写满。
const MOST: usize = 2000;
/// 一次交几张。
pub const BATCH: usize = 40;

#[derive(Clone)]
pub struct Files {
    dir: PathBuf,
}

impl Files {
    pub fn open(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir.join("pending"));
        Self {
            dir: dir.to_owned(),
        }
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
        let mut out = Vec::new();
        for path in self.pending() {
            let slip = std::fs::read_to_string(&path)
                .ok()
                .filter(|t| t.len() < LONGEST * 2)
                .and_then(|t| serde_json::from_str(&t).ok());
            match slip {
                Some(slip) => out.push((path, slip)),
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
        let f = Files::open(&dir);
        let slip = |n: u32| Signed {
            body: format!("{{\"n\":{n}}}"),
            sig_b64: "x".into(),
        };
        for n in 0..50 {
            f.keep("m", n, &slip(n)).unwrap();
            f.keep("m", n, &slip(n)).unwrap();
        }
        std::fs::write(dir.join("pending/0broken.json"), "{").unwrap();
        let first = Files::open(&dir).batch();
        assert_eq!(first.len(), BATCH);
        first.iter().for_each(|(p, _)| f.done(p));
        let rest = f.batch();
        assert_eq!(rest.len(), 10);
        rest.iter().for_each(|(p, _)| f.done(p));
        assert!(f.batch().is_empty());
        let log = std::fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert_eq!(log.lines().count(), 50, "留底每张一次");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
