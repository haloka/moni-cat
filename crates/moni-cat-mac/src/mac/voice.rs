//! 念单词和例句。英语单词有真人录音就放录音，存在本地，下次不用再下载。

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::{
    AVAudioPlayer, AVSpeechBoundary, AVSpeechSynthesisVoice, AVSpeechSynthesizer, AVSpeechUtterance,
};
use objc2_foundation::{NSData, NSString};

use moni_core::cards::{Card, Speech};
use moni_core::sound::{Lines, is_mp3, naturalness, recording, recordings_url};

use super::card::download;

/// 等录音等多久，再久就先用系统的声音念。
const PATIENCE: Duration = Duration::from_secs(3);
/// 比平常说话（0.5）慢一点，听得清楚。
const RATE: f32 = 0.46;

/// 叫它念了，最多等多久才开始。
const START: Duration = Duration::from_secs(3);

/// 是谁念的。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Said {
    /// 真人录音。
    Person,
    System,
    /// 这台电脑没有这个语言的声音。
    Nobody,
}

/// 单词，以及它的录音；没连上时为空，下次再试。
type Found = (String, Option<Option<Vec<u8>>>);

pub struct Voice {
    speaker: Retained<AVSpeechSynthesizer>,
    player: Option<Retained<AVAudioPlayer>>,
    /// 还没念的几句，用哪个声音念。
    lines: Lines,
    reader: Option<Retained<AVSpeechSynthesisVoice>>,
    /// 什么时候叫它念的，真的念起来后为空。
    asked: Cell<Option<Instant>>,
    /// 录音存在哪里；自检时为空，不联网。
    folder: Option<PathBuf>,
    /// 这次运行里确定没有录音的词。
    missing: HashMap<String, ()>,
    waiting: Option<(Speech, Card, Instant)>,
    send: Sender<Found>,
    receive: Receiver<Found>,
}

impl Voice {
    pub fn new(folder: Option<PathBuf>) -> Self {
        let (send, receive) = channel();
        Self {
            // SAFETY: 没有别的要求。
            speaker: unsafe { AVSpeechSynthesizer::new() },
            player: None,
            lines: Lines::default(),
            reader: None,
            asked: Cell::new(None),
            folder,
            missing: HashMap::new(),
            waiting: None,
            send,
            receive,
        }
    }

    /// 念这张卡。要先去找录音的话返回 `None`，找到或等不及了由 `update` 念。
    pub fn speak(&mut self, speech: Speech, card: &Card) -> Option<Said> {
        self.hush();
        let word = &card.word;
        if let Some(file) = self.file(speech, word)
            && !file.is_file()
            && !self.missing.contains_key(word)
        {
            self.waiting = Some((speech, card.clone(), Instant::now() + PATIENCE));
            let (word, send) = (word.clone(), self.send.clone());
            std::thread::spawn(move || {
                let found = find(&word);
                // 程序正在退出时没人收，不要紧。
                let _ = send.send((word, found));
            });
            return None;
        }
        Some(self.say(speech, card))
    }

    /// 每帧叫一次：收下录音，等着念的就念，念完一句接下一句。
    pub fn update(&mut self, dt: f64, now: Instant) -> Option<Said> {
        let sounding = self.is_sounding();
        if let Some(line) = self.lines.update(dt, sounding) {
            self.read(&line);
        }
        let mut answered = false;
        while let Ok((word, found)) = self.receive.try_recv() {
            answered |= self.waiting.as_ref().is_some_and(|w| w.1.word == word);
            match found {
                Some(Some(mp3)) => {
                    if let Some(file) = self.file(Speech::En, &word)
                        && let Err(err) = keep(&file, &mp3)
                    {
                        eprintln!("{}: {err}", file.display());
                        self.missing.insert(word, ());
                    }
                }
                Some(None) => {
                    self.missing.insert(word, ());
                }
                None => {}
            }
        }
        let (speech, card, _) = self.waiting.take_if(|w| answered || now >= w.2)?;
        Some(self.say(speech, &card))
    }

    /// 还在找录音、在念，或者停一下就接着念。
    pub fn is_busy(&self) -> bool {
        self.waiting.is_some() || !self.lines.is_empty() || self.is_sounding()
    }

    pub fn is_sounding(&self) -> bool {
        // SAFETY: 没有别的要求。
        let speaking = unsafe {
            self.speaker.isSpeaking() || self.player.as_ref().is_some_and(|p| p.isPlaying())
        };
        if speaking {
            self.asked.set(None);
        }
        // 电脑忙的时候，叫它念了要过一会儿才说自己在念，这段时间不能当作念完了。
        speaking || self.asked.get().is_some_and(|at| at.elapsed() < START)
    }

    fn read(&self, line: &str) {
        // SAFETY: 参数都是有效的对象，没有别的要求。
        unsafe {
            let words = AVSpeechUtterance::speechUtteranceWithString(&NSString::from_str(line));
            words.setVoice(self.reader.as_deref());
            words.setRate(RATE);
            // 自检时照样念，但不出声。
            words.setVolume(if self.folder.is_some() { 1.0 } else { 0.0 });
            self.speaker.speakUtterance(&words);
            self.asked.set(Some(Instant::now()));
        }
    }

    /// 不念了：换卡片或关窗口的时候。
    pub fn hush(&mut self) {
        self.asked.set(None);
        self.waiting = None;
        self.lines.clear();
        // SAFETY: 没在念的时候调用也没关系。
        unsafe {
            if let Some(player) = self.player.take() {
                player.stop();
            }
            if self.speaker.isSpeaking() {
                self.speaker
                    .stopSpeakingAtBoundary(AVSpeechBoundary::Immediate);
                // 叫停过的朗读器有时再也不出声，换一个新的。
                self.speaker = AVSpeechSynthesizer::new();
            }
        }
    }

    fn say(&mut self, speech: Speech, card: &Card) -> Said {
        let recorded = self
            .file(speech, &card.word)
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|mp3| play(&mp3));
        self.reader = best_voice(speech);
        let mut parts = &card.spoken(speech)[..];
        let person = recorded.is_some();
        if let Some(player) = recorded {
            self.player = Some(player);
            parts = &parts[1..];
        }
        if self.reader.is_none() {
            return if person { Said::Person } else { Said::Nobody };
        }
        self.lines.set(parts.iter().copied(), person);
        if person { Said::Person } else { Said::System }
    }

    /// 录音存在哪个文件。只有英语找得到，而且单词要能当文件名。
    fn file(&self, speech: Speech, word: &str) -> Option<PathBuf> {
        let plain = !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_alphabetic() || matches!(c, '-' | '\'' | ' '));
        (speech == Speech::En && plain).then_some(())?;
        Some(self.folder.as_ref()?.join(format!("{word}.mp3")))
    }
}

/// 去网上找录音。`None` 是没连上，`Some(None)` 是没有录音。
fn find(word: &str) -> Option<Option<Vec<u8>>> {
    let reply = String::from_utf8(download(&recordings_url(word))?).ok()?;
    match recording(&reply, word)? {
        Some(url) => download(&url).filter(|d| is_mp3(d)).map(Some),
        None => Some(None),
    }
}

fn keep(file: &Path, mp3: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // 写到一半断电也不会留下半个文件。
    let part = file.with_extension("part");
    std::fs::write(&part, mp3)?;
    std::fs::rename(part, file)
}

/// 开始放录音；坏掉的返回 `None`。
fn play(mp3: &[u8]) -> Option<Retained<AVAudioPlayer>> {
    let data = NSData::with_bytes(mp3);
    // SAFETY: 参数是有效的对象，没有别的要求。
    unsafe {
        let player = AVAudioPlayer::initWithData_error(AVAudioPlayer::alloc(), &data).ok()?;
        player.play().then_some(player)
    }
}

/// 这个语言最自然的声音。每次现找，刚下载好的马上就能用。
fn best_voice(speech: Speech) -> Option<Retained<AVSpeechSynthesisVoice>> {
    // SAFETY: 没有别的要求。
    unsafe {
        let best = AVSpeechSynthesisVoice::speechVoices()
            .into_iter()
            .filter(|v| v.language().to_string() == speech.voice())
            .map(|v| {
                let id = v.identifier().to_string();
                ((naturalness(&id, v.quality().0), id), v)
            })
            .filter(|(rank, _)| rank.0 > 0)
            .max_by(|a, b| a.0.cmp(&b.0));
        best.map(|b| b.1).or_else(|| {
            AVSpeechSynthesisVoice::voiceWithLanguage(Some(&NSString::from_str(speech.voice())))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_english_words_become_file_names() {
        let voice = Voice::new(Some(PathBuf::from("/x")));
        let file = |s, w| voice.file(s, w);
        assert_eq!(file(Speech::En, "ape"), Some(PathBuf::from("/x/ape.mp3")));
        assert_eq!(file(Speech::En, "../ape"), None);
        assert_eq!(file(Speech::Ja, "ape"), None);
        assert_eq!(Voice::new(None).file(Speech::En, "ape"), None);
    }

    /// 真的下载一个录音并确认能放：`cargo test -- --ignored`。
    #[test]
    #[ignore = "需要网络"]
    fn a_real_recording_can_be_found_and_opened() {
        let mp3 = find("accumulate").expect("连得上").expect("有录音");
        let data = NSData::with_bytes(&mp3);
        // SAFETY: 参数是有效的对象。
        let player = unsafe { AVAudioPlayer::initWithData_error(AVAudioPlayer::alloc(), &data) };
        // SAFETY: 同上。
        assert!(unsafe { player.unwrap().duration() } > 0.3);
        assert_eq!(find("zzyzxqq"), Some(None));
        for speech in [Speech::Ja, Speech::En] {
            // SAFETY: 同上。
            println!("{speech:?} {}", unsafe {
                best_voice(speech).unwrap().identifier()
            });
        }
    }
}
