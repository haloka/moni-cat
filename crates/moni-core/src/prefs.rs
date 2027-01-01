//! 菜单里选的角色、大小等，存在用户自己的电脑上，下次打开还是一样。
//!
//! 单词卡和 AI 的设置各有自己的文件，见 `cards` 和 `ai`。

use std::io;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::cards::{read, write};
use crate::skin::Skin;
use crate::text::Lang;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prefs {
    /// 存在哪里；为空时不存（自检）。
    path: Option<PathBuf>,
    pub follow: bool,
    pub skin: Skin,
    pub size: u32,
    pub speed: u32,
    pub play: bool,
    pub mood: bool,
    /// 没选过就跟着系统的语言。
    pub lang: Option<Lang>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            path: None,
            follow: false,
            skin: Skin::default(),
            size: 80,
            speed: 900,
            play: true,
            mood: true,
            lang: None,
        }
    }
}

impl Prefs {
    /// 没有这个文件、读不懂，或者缺了哪一项，就用预设的：这些重选一次就好，不值得打不开程序。
    /// 大小和速度是不是菜单里有的，由各平台自己核对。
    pub fn open(path: PathBuf) -> Self {
        let text = read(&path).unwrap_or_else(|err| {
            eprintln!("{}: {err}", path.display());
            String::new()
        });
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        let preset = Self::default();
        let on = |name: &str, preset: bool| v[name].as_bool().unwrap_or(preset);
        let number = |name: &str, preset: u32| {
            let n = v[name].as_u64().and_then(|n| u32::try_from(n).ok());
            n.unwrap_or(preset)
        };
        Self {
            follow: on("follow", preset.follow),
            skin: v["skin"]
                .as_str()
                .and_then(Skin::from_name)
                .unwrap_or_default(),
            size: number("size", preset.size),
            speed: number("speed", preset.speed),
            play: on("play", preset.play),
            mood: on("mood", preset.mood),
            lang: v["lang"].as_str().and_then(Lang::try_from_tag),
            path: Some(path),
        }
    }

    /// 改一项，真的变了才写进文件。
    pub fn change(&mut self, change: impl FnOnce(&mut Self)) -> io::Result<()> {
        let before = self.clone();
        change(self);
        let Some(path) = self.path.as_ref().filter(|_| *self != before) else {
            return Ok(());
        };
        let v = json!({
            "follow": self.follow,
            "skin": self.skin.name(),
            "size": self.size,
            "speed": self.speed,
            "play": self.play,
            "mood": self.mood,
            "lang": self.lang.map(Lang::tag),
        });
        write(path, &format!("{v:#}\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_still_there_next_time() {
        let dir = std::env::temp_dir().join(format!("moni-prefs-{}", std::process::id()));
        let file = dir.join("settings.json");
        let open = || Prefs::open(file.clone());
        let mut p = open();
        let preset = Prefs {
            path: Some(file.clone()),
            ..Prefs::default()
        };
        assert_eq!(p, preset);
        p.change(|_| {}).unwrap();
        assert!(!file.exists(), "没改就不写");
        for skin in Skin::ALL {
            p.change(|p| p.skin = skin).unwrap();
            assert_eq!(open(), p);
        }
        for lang in Lang::ALL {
            p.change(|p| p.lang = Some(lang)).unwrap();
            assert_eq!(open(), p);
        }
        p.change(|p| {
            (p.size, p.speed) = (144, 1400);
            (p.follow, p.play, p.mood) = (true, false, false);
        })
        .unwrap();
        assert_eq!(open(), p);

        // 坏掉或缺几项都能打开。
        write(&file, "看不懂").unwrap();
        assert_eq!(open(), preset);
        write(&file, r#"{"skin":"dog","size":-3,"play":false}"#).unwrap();
        assert_eq!(
            open(),
            Prefs {
                play: false,
                ..preset
            }
        );
        std::fs::remove_dir_all(&dir).unwrap();

        // 自检的不写到任何地方。
        Prefs::default().change(|p| p.size = 56).unwrap();
    }
}
