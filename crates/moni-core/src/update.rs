//! 有新版本时提醒用户。只问 GitHub 有哪些发布，不自动下载也不自动安装。

use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::cards::{is_old, write};
use crate::text::Text;

const RELEASES: &str = "https://api.github.com/repos/haloka/moni-cat/releases?per_page=20";
const PAGE: &str = "https://github.com/haloka/moni-cat/releases/tag";
/// 多久查一次；没查成就早点再试。
const EVERY: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(3600);

/// 发布的标签，像 `v1.6.0`。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version(u32, u32, u32);

impl Version {
    /// 只认 `v` 加三个数字，`v2.0.0-beta` 这种试用版不算。
    pub fn parse(tag: &str) -> Option<Self> {
        let mut parts = tag.trim().strip_prefix('v')?.split('.');
        let mut next = || {
            let part = parts.next()?;
            let plain = part.bytes().all(|b| b.is_ascii_digit());
            part.parse().ok().filter(|_| plain)
        };
        let made = Self(next()?, next()?, next()?);
        parts.next().is_none().then_some(made)
    }

    /// 这份程序是哪一版。发布时由打包流程写进来，自己编译的没有。
    pub fn current() -> Option<Self> {
        option_env!("MONI_VERSION").and_then(Self::parse)
    }

    /// 在哪里下载。
    pub fn page(self) -> String {
        format!("{PAGE}/{self}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}.{}", self.0, self.1, self.2)
    }
}

/// 发布里最新的一版。`file` 是这个平台的下载文件，还没传上去的版本不算，
/// 不然用户点过去没东西可以下载。回复看不懂时返回 `None`。
fn latest(reply: &[u8], file: &str) -> Option<Option<Version>> {
    let all: Value = serde_json::from_slice(reply).ok()?;
    let ready = |r: &&Value| {
        r["draft"] == false
            && r["prerelease"] == false
            && r["assets"]
                .as_array()
                .is_some_and(|a| a.iter().any(|a| a["name"] == file))
    };
    Some(
        all.as_array()?
            .iter()
            .filter(ready)
            .filter_map(|r| Version::parse(r["tag_name"].as_str()?))
            .max(),
    )
}

/// 要告诉用户的事。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    Checking,
    /// 新的和现在的版本。
    Newer(Version, Version),
    Newest(Version),
    /// 这份是自己编译的，不知道算哪一版；后面是最新发布的。
    Own(Version),
    Failed,
}

impl Notice {
    /// 能去下载哪一版。
    pub fn offer(self) -> Option<Version> {
        match self {
            Self::Newer(v, _) | Self::Own(v) => Some(v),
            _ => None,
        }
    }

    pub fn message(self, t: &Text) -> String {
        match self {
            Self::Checking => t.update_checking.to_owned(),
            Self::Newer(new, now) => {
                format!(
                    "{} {new}\n{} {now}\n\n{}",
                    t.update_found, t.update_now, t.update_how
                )
            }
            Self::Newest(now) => format!("{}\n{} {now}", t.update_newest, t.update_now),
            Self::Own(new) => format!("{} {new}", t.update_own),
            Self::Failed => t.update_failed.to_owned(),
        }
    }
}

type Download = fn(&str) -> Option<Vec<u8>>;

/// 什么时候查、查到了要不要提醒。
pub struct Updates {
    now: Option<Version>,
    /// 这个平台的下载文件叫什么。
    file: &'static str,
    download: Download,
    /// 记着提醒过哪一版；为空就不记。
    reminded: Option<PathBuf>,
    send: Sender<Option<Vec<u8>>>,
    receive: Receiver<Option<Vec<u8>>>,
    checking: bool,
    /// 用户自己点的，查到什么都要说。
    asked: bool,
    due: Option<Instant>,
    /// 查到了新版，等用户空下来再说。
    found: Option<Notice>,
}

impl Updates {
    /// `reminded` 是记录提醒过哪一版的文件。
    pub fn new(file: &'static str, download: Download, reminded: Option<PathBuf>) -> Self {
        Self::of(Version::current(), file, download, reminded)
    }

    fn of(
        now: Option<Version>,
        file: &'static str,
        download: Download,
        reminded: Option<PathBuf>,
    ) -> Self {
        let (send, receive) = channel();
        Self {
            now,
            file,
            download,
            reminded,
            send,
            receive,
            checking: false,
            asked: false,
            // 自己编译的不自动查，不然会一直叫开发的人换回旧的。
            due: now.map(|_| Instant::now()),
            found: None,
        }
    }

    /// 用户点了“检查更新”。
    pub fn ask(&mut self) -> Notice {
        self.asked = true;
        self.start();
        Notice::Checking
    }

    fn start(&mut self) {
        if std::mem::replace(&mut self.checking, true) {
            return;
        }
        let (download, send) = (self.download, self.send.clone());
        std::thread::spawn(move || {
            // 程序正在退出时没人收，不要紧。
            let _ = send.send(download(RELEASES));
        });
    }

    /// 每帧叫一次，返回现在要说的。`busy` 是用户正在忙，这时不主动跳出来。
    pub fn update(&mut self, now: Instant, busy: bool) -> Option<Notice> {
        if self.due.is_some_and(|due| now >= due) {
            self.due = Some(now + EVERY);
            self.start();
        }
        if let Ok(reply) = self.receive.try_recv() {
            self.checking = false;
            let got = reply.and_then(|r| latest(&r, self.file));
            if got.is_none() && self.due.is_some() {
                self.due = Some(now + RETRY);
            }
            let notice = match (got.flatten(), self.now) {
                (None, _) => Notice::Failed,
                (Some(new), None) => Notice::Own(new),
                (Some(new), Some(now)) if new > now => Notice::Newer(new, now),
                (Some(_), Some(now)) => Notice::Newest(now),
            };
            if std::mem::take(&mut self.asked) {
                self.found = None;
                self.note(notice);
                return Some(notice);
            }
            self.found = match notice {
                Notice::Newer(new, _) if self.should_remind(new) => Some(notice),
                _ => None,
            };
        }
        if busy {
            return None;
        }
        let notice = self.found.take()?;
        self.note(notice);
        Some(notice)
    }

    /// 同一版隔几天才再提醒一次。
    fn should_remind(&self, new: Version) -> bool {
        self.reminded.as_ref().is_none_or(|file| {
            let last = std::fs::read_to_string(file).ok();
            last.as_deref().and_then(Version::parse) != Some(new) || is_old(file)
        })
    }

    fn note(&self, notice: Notice) {
        if let (Notice::Newer(new, _), Some(file)) = (notice, &self.reminded)
            && let Err(err) = write(file, &new.to_string())
        {
            eprintln!("{}: {err}", file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Lang;

    const ZIP: &str = "a.zip";
    const LIST: &[u8] = br#"[
        {"tag_name":"v1.11.0","draft":false,"prerelease":false,"assets":[{"name":"other.zip"}]},
        {"tag_name":"v2.0.0","draft":false,"prerelease":true,"assets":[{"name":"a.zip"}]},
        {"tag_name":"v1.9.0","draft":false,"prerelease":false,"assets":[{"name":"a.zip"}]},
        {"tag_name":"v1.10.0","draft":false,"prerelease":false,"assets":[{"name":"other.zip"},{"name":"a.zip"}]},
        {"tag_name":"v3.0.0","draft":true,"prerelease":false,"assets":[{"name":"a.zip"}]}]"#;

    fn v(tag: &str) -> Version {
        Version::parse(tag).unwrap()
    }

    /// 等后台那一次查完。
    fn wait(u: &mut Updates, now: Instant, busy: bool) -> Option<Notice> {
        for _ in 0..500 {
            let got = u.update(now, busy);
            if got.is_some() || !u.checking {
                return got;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("没查完");
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(v("v1.10.0") > v("v1.9.9") && v("v2.0.0") > v("v1.99.0"));
        assert_eq!(v(" v1.5.0\n").page(), format!("{PAGE}/v1.5.0"));
        for bad in [
            "",
            "1.5.0",
            "v1.5",
            "v1.5.0.1",
            "v1.5.0-beta",
            "v1.+5.0",
            "v1..0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_releases_with_our_download_count() {
        assert_eq!(latest(LIST, ZIP), Some(Some(v("v1.10.0"))));
        assert_eq!(latest(LIST, "none.zip"), Some(None));
        // 查得太多时 GitHub 回的是一个对象。
        assert_eq!(latest(br#"{"message":"rate limit"}"#, ZIP), None);
        assert_eq!(latest(b"<html>", ZIP), None);
    }

    #[test]
    fn a_new_version_is_told_once_when_the_user_is_free() {
        let file = std::env::temp_dir().join(format!("moni-update-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let made = || {
            let list: Download = |_| Some(LIST.to_vec());
            Updates::of(Some(v("v1.9.0")), ZIP, list, Some(file.clone()))
        };
        let want = Some(Notice::Newer(v("v1.10.0"), v("v1.9.0")));
        let mut u = made();
        let now = Instant::now();
        assert_eq!(wait(&mut u, now, true), None, "忙的时候先不说");
        assert_eq!(u.update(now, false), want);
        assert_eq!(u.update(now, false), None);
        // 重新打开程序，同一版不再主动说，自己去查还是会说。
        let mut u = made();
        let now = Instant::now();
        assert_eq!(wait(&mut u, now, false), None);
        assert_eq!(u.ask(), Notice::Checking);
        assert_eq!(wait(&mut u, now, true), want);
        // 又出了更新的一版就再说。
        assert!(!u.should_remind(v("v1.10.0")) && u.should_remind(v("v1.11.0")));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn nothing_new_or_no_network_stays_quiet_unless_asked() {
        let cases: [(&str, Download, Notice); 2] = [
            (
                "v1.10.0",
                |_| Some(LIST.to_vec()),
                Notice::Newest(v("v1.10.0")),
            ),
            ("v1.9.0", |_| None, Notice::Failed),
        ];
        for (tag, download, answer) in cases {
            let mut u = Updates::of(Some(v(tag)), ZIP, download, None);
            let now = Instant::now();
            assert_eq!(wait(&mut u, now, false), None);
            let next = u.due.unwrap() - now;
            assert_eq!(
                next,
                if answer == Notice::Failed {
                    RETRY
                } else {
                    EVERY
                }
            );
            u.ask();
            assert_eq!(wait(&mut u, now, false), Some(answer));
        }
        // 自己编译的从不主动查。
        let mut u = Updates::of(None, ZIP, |_| Some(LIST.to_vec()), None);
        assert_eq!(u.update(Instant::now(), false), None);
        assert!(!u.checking);
        u.ask();
        let got = wait(&mut u, Instant::now(), false);
        assert_eq!(got, Some(Notice::Own(v("v1.10.0"))));
    }

    #[test]
    fn notices_read_well() {
        let t = Lang::Zh.text();
        let new = Notice::Newer(v("v1.6.0"), v("v1.5.0"));
        assert!(
            new.message(t)
                .starts_with("有新版本 v1.6.0\n你现在用的是 v1.5.0")
        );
        assert_eq!(new.offer(), Some(v("v1.6.0")));
        assert_eq!(Notice::Newest(v("v1.5.0")).offer(), None);
    }
}
