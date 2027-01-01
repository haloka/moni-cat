//! 发音从哪里来：英语单词先找 Wiktionary 上的真人录音，其余用系统里最自然的声音。只算不联网。

use std::collections::VecDeque;

use serde_json::Value;

use crate::cards::encoded;

/// 查一个英语单词有哪些录音的网址。
pub fn recordings_url(word: &str) -> String {
    format!(
        "https://en.wiktionary.org/w/api.php?action=query&format=json&formatversion=2&redirects=1\
         &generator=images&gimlimit=200&prop=videoinfo&viprop=derivatives&titles={}",
        encoded(word)
    )
}

/// 从查到的录音里挑一个：美音优先，再来是志愿者录的，然后才是其他口音。
/// `None` 是回复读不懂，`Some(None)` 是确实没有。
pub fn recording(reply: &str, word: &str) -> Option<Option<String>> {
    let value: Value = serde_json::from_str(reply).ok()?;
    if !value.is_object() || !value["error"].is_null() {
        return None;
    }
    let word = word.to_lowercase();
    let mut found: Vec<(usize, String)> = Vec::new();
    for page in value["query"]["pages"].as_array().into_iter().flatten() {
        let title = page["title"].as_str().unwrap_or_default().to_lowercase();
        let Some(name) = title.strip_prefix("file:") else {
            continue;
        };
        // 同一页还有别的语言、别的词的录音，名字要正好以这个词结尾。
        let name = name.replace('_', " ");
        let stem = name.rsplit_once('.').map_or(name.as_str(), |n| n.0);
        let ours = stem
            .strip_suffix(word.as_str())
            .is_some_and(|rest| rest.ends_with(['-', ' ']));
        let rank = ["en-us-", "ll-q1860 (eng)-", "en-"]
            .iter()
            .position(|p| name.starts_with(p));
        let Some(rank) = rank.filter(|_| ours) else {
            continue;
        };
        let url = page["videoinfo"][0]["derivatives"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["src"].as_str())
            .find(|u| u.starts_with("https://upload.wikimedia.org/") && u.ends_with(".mp3"));
        if let Some(url) = url {
            found.push((rank, url.to_owned()));
        }
    }
    found.sort();
    Some(found.into_iter().next().map(|f| f.1))
}

/// 下载来的是不是 mp3，不是就别存。
pub fn is_mp3(data: &[u8]) -> bool {
    data.starts_with(b"ID3") || matches!(data, [0xff, b, ..] if b & 0xe0 == 0xe0)
}

/// 系统语音有多自然，0 是不用。`quality` 是系统给的：1 普通，2 增强，3 高级。
pub fn naturalness(id: &str, quality: isize) -> u8 {
    if id.contains(".eloquence.") || id.contains(".speech.synthesis.") {
        0
    } else if quality >= 3 {
        4
    } else if quality == 2 {
        3
    } else if id.contains(".siri_") {
        2
    } else {
        1
    }
}

/// 接下来要一句句念的话，句子之间停一下。
///
/// 停顿由这里数，不用系统的“念之前先等一会”：macOS 在等的时候说自己没在念，
/// 而且等到一半叫停的话，那个朗读器从此再也不出声。
#[derive(Debug, Default)]
pub struct Lines {
    rest: VecDeque<String>,
    /// 安静了多久。
    quiet: f64,
}

/// 单词和例句之间停多久。
const PAUSE: f64 = 0.45;

impl Lines {
    /// 换成这几句；前面还有录音在放的话 `after` 为真，先停一下再念。
    pub fn set<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>, after: bool) {
        self.rest = lines
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        self.quiet = if after { 0.0 } else { PAUSE };
    }

    pub fn clear(&mut self) {
        self.rest.clear();
    }

    /// 还有没念的。句子之间的停顿也算没念完。
    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// 每帧叫一次；`speaking` 是还在出声。返回现在该念的那句。
    pub fn update(&mut self, dt: f64, speaking: bool) -> Option<String> {
        if speaking {
            self.quiet = 0.0;
            return None;
        }
        self.quiet += dt;
        if self.quiet < PAUSE {
            return None;
        }
        self.quiet = 0.0;
        self.rest.pop_front()
    }
}

/// 次数的最后一档：一直念，直到叫停。
pub const ENDLESS: u8 = 4;

/// 按钮上怎么写次数。
pub fn times_label(times: u8) -> String {
    if times == ENDLESS {
        "∞".to_owned()
    } else {
        times.to_string()
    }
}

/// 念几遍，以及翻单词本时念够了自动换下一张。
#[derive(Debug)]
pub struct Auto {
    times: u8,
    /// 念够了换下一张。
    on: bool,
    /// 用户按了播放，还没念够。
    asked: bool,
    done: u8,
    /// 已经安静了多久。
    quiet: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cue {
    /// 念这张卡。
    Play,
    /// 把刚才念的再念一遍。
    Again,
    Next,
}

impl Auto {
    pub fn new(times: u8) -> Self {
        Self {
            times: times.clamp(1, ENDLESS),
            on: false,
            asked: false,
            done: 0,
            quiet: 0.0,
        }
    }

    /// ×1、×2、×3、×∞ 轮着换，返回换成了几。
    pub fn cycle_times(&mut self) -> u8 {
        self.times = self.times % ENDLESS + 1;
        self.done = self.done.min(self.times);
        self.times
    }

    pub fn times(&self) -> u8 {
        self.times
    }

    /// 打开或关上自动换下一张。
    pub fn toggle(&mut self) {
        self.on = !self.on;
        self.quiet = 0.0;
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// 用户按了播放，第一遍已经在念。
    pub fn play(&mut self) {
        self.asked = true;
        self.done = 1;
        self.quiet = 0.0;
    }

    fn is_enough(&self) -> bool {
        self.times != ENDLESS && self.done >= self.times
    }

    /// 用户按了播放，还要接着念好几遍：这时播放按钮改成停止。
    pub fn can_stop(&self) -> bool {
        self.asked && self.times > 1
    }

    /// 都停下，次数还留着。
    pub fn stop(&mut self) {
        *self = Self::new(self.times);
    }

    /// 只关掉自动换下一张。
    pub fn turn_off(&mut self) {
        self.on = false;
    }

    /// 换了一张卡，从第一遍数起。
    pub fn restart(&mut self) {
        self.asked = false;
        self.done = 0;
        self.quiet = 0.0;
    }

    /// 几遍之间的停顿也算还在念。
    pub fn is_playing(&self) -> bool {
        self.asked || self.on
    }

    /// 正在念第几遍；只念一遍或没在念时为空。
    pub fn round(&self) -> Option<u8> {
        ((self.on || self.asked) && self.times > 1 && self.done > 0).then_some(self.done)
    }

    /// 每帧叫一次。`speaking` 是还在念；`held` 是用户在忙，先不自动往下走。
    pub fn update(&mut self, dt: f64, speaking: bool, held: bool) -> Option<Cue> {
        if self.asked && !speaking && self.is_enough() {
            self.asked = false;
        }
        if speaking || !(self.asked || self.on && !held) {
            self.quiet = 0.0;
            return None;
        }
        self.quiet += dt;
        let (wait, cue) = if self.asked {
            (0.7, Cue::Again)
        } else if self.done == 0 {
            (0.4, Cue::Play)
        } else if !self.is_enough() {
            (0.9, Cue::Play)
        } else {
            (1.6, Cue::Next)
        };
        if self.quiet < wait {
            return None;
        }
        self.quiet = 0.0;
        if cue == Cue::Next {
            self.done = 0;
        } else {
            self.done = self.done.saturating_add(1);
        }
        Some(cue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_american_recording_of_the_very_word_is_picked() {
        let page = |title: &str, n: u8| {
            format!(
                r#"{{"title":"File:{title}","videoinfo":[{{"derivatives":[{{"src":"https://upload.wikimedia.org/{n}.ogg"}},{{"src":"https://upload.wikimedia.org/{n}.mp3"}}]}}]}}"#
            )
        };
        let reply = |pages: &[String]| format!(r#"{{"query":{{"pages":[{}]}}}}"#, pages.join(","));
        let all = reply(&[
            page("En-uk-ape.ogg", 1),
            page("LL-Q1860 (eng)-Someone-ape.wav", 2),
            page("en-us-grape.ogg", 3),
            page("Fr-ape.ogg", 4),
            page("En-us-ape.ogg", 5),
        ]);
        let url = |n: u8| Some(Some(format!("https://upload.wikimedia.org/{n}.mp3")));
        assert_eq!(recording(&all, "Ape"), url(5));
        assert_eq!(recording(&all, "grape"), url(3));
        assert_eq!(recording(&all, "rape"), Some(None));
        assert_eq!(recording(r#"{"batchcomplete":true}"#, "x"), Some(None));
        assert_eq!(recording("<html>", "x"), None);
        assert_eq!(recording(r#"{"error":{"code":"ratelimited"}}"#, "x"), None);
        assert!(recordings_url("a & b").ends_with("titles=a%20%26%20b"));
        assert!(is_mp3(b"ID3\x04") && is_mp3(&[0xff, 0xfb]) && !is_mp3(b"<html>"));
    }

    #[test]
    fn better_voices_win_and_novelty_ones_never_do() {
        let premium = naturalness("com.apple.voice.premium.ja-JP.X", 3);
        let enhanced = naturalness("com.apple.voice.enhanced.ja-JP.Kyoko", 2);
        let siri = naturalness("com.apple.ttsbundle.siri_O-Ren_ja-JP_compact", 1);
        let plain = naturalness("com.apple.voice.compact.ja-JP.Kyoko", 1);
        assert!(premium > enhanced && enhanced > siri && siri > plain && plain > 0);
        assert_eq!(naturalness("com.apple.eloquence.ja-JP.Flo", 1), 0);
        assert_eq!(naturalness("com.apple.speech.synthesis.voice.Bells", 1), 0);
    }

    #[test]
    fn the_example_follows_the_word_after_a_pause() {
        let mut lines = Lines::default();
        // 放着单词的录音，放完停一下才念例句。
        lines.set(["", "She did."], true);
        for _ in 0..100 {
            assert_eq!(lines.update(0.1, true), None);
        }
        assert_eq!(lines.update(0.1, false), None);
        assert!(!lines.is_empty(), "停顿的时候也算还没念完");
        assert_eq!(lines.update(0.4, false).as_deref(), Some("She did."));
        assert!(lines.is_empty());
        // 没有录音就马上念第一句。
        lines.set(["a", "b"], false);
        assert_eq!(lines.update(0.0, false).as_deref(), Some("a"));
        assert_eq!(lines.update(0.1, true), None);
        assert_eq!(lines.update(0.1, false), None);
        lines.clear();
        assert_eq!(lines.update(9.0, false), None);
    }

    /// 接下来的几个动作；每次念的时候都一直等。
    fn cues(auto: &mut Auto, count: usize) -> Vec<Cue> {
        let mut cues = Vec::new();
        for _ in 0..count {
            assert_eq!(auto.update(60.0, true, false), None);
            cues.extend((0..100).find_map(|_| auto.update(0.1, false, false)));
        }
        cues
    }

    #[test]
    fn each_card_is_played_the_chosen_number_of_times() {
        use Cue::{Next, Play};
        let mut auto = Auto::new(1);
        assert_eq!(auto.cycle_times(), 2);
        assert_eq!(cues(&mut auto, 2), [], "关着不动");
        auto.toggle();
        assert_eq!(cues(&mut auto, 6), [Play, Play, Next, Play, Play, Next]);
        assert_eq!(auto.update(60.0, false, true), None, "用户在忙就等着");
        auto.toggle();
        assert_eq!(cues(&mut auto, 2), []);
        let next = [(); 3].map(|()| auto.cycle_times());
        assert_eq!(next, [3, ENDLESS, 1]);
        assert_eq!(next.map(times_label), ["3", "∞", "1"]);
        assert_eq!(Auto::new(9).times(), ENDLESS);
    }

    #[test]
    fn endless_play_goes_on_until_it_is_stopped() {
        let mut auto = Auto::new(ENDLESS);
        auto.play();
        assert!(auto.can_stop());
        assert_eq!(cues(&mut auto, 300), [Cue::Again; 300]);
        auto.stop();
        assert!(!auto.can_stop());
        assert_eq!(cues(&mut auto, 3), []);
        assert_eq!(auto.times(), ENDLESS, "次数还留着");
        // 自动换卡开着也一直念这张。
        auto.toggle();
        assert_eq!(cues(&mut auto, 300), [Cue::Play; 300]);
    }

    #[test]
    fn pressing_play_repeats_and_then_stops() {
        use Cue::{Again, Next};
        let mut auto = Auto::new(3);
        auto.play();
        assert_eq!(auto.round(), Some(1));
        // 圈着字也照样念够。
        assert_eq!(auto.update(1.0, false, true), Some(Again));
        assert_eq!(cues(&mut auto, 3), [Again], "三遍就停，不换卡");
        assert_eq!(auto.round(), None);
        // 自动开着时念够了照样往下走。
        auto.toggle();
        auto.play();
        assert_eq!(cues(&mut auto, 3), [Again, Again, Next]);
        auto.play();
        auto.restart();
        assert_eq!(auto.round(), None, "换了卡就不接着念");
    }
}
