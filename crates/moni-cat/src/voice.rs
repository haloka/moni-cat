//! 念单词和例句。英语单词有真人录音就放录音，存在本地，下次不用再下载；其余用系统的声音。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::core::{HSTRING, Result};

use crate::web::download;
use moni_core::cards::{Card, Speech};
use moni_core::sound::{Lines, is_mp3, recording, recordings_url};

/// 等录音等多久，再久就先用系统的声音念。
const PATIENCE: Duration = Duration::from_secs(3);
/// 刚开始放的时候系统还没说自己在放，这段时间也算在放。
const START: Duration = Duration::from_millis(600);
/// 比平常说话慢一点，听得清楚。
const RATE: f64 = 0.9;

/// 是谁念的。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Said {
    /// 真人录音。
    Person,
    System,
    /// 这台电脑没有这个语言的声音。
    Nobody,
}

enum News {
    /// 单词，以及它的录音；没连上时为空，下次再试。
    Found(String, Option<Option<Vec<u8>>>),
    /// 第几次朗读合成好了；合成不了为空。
    Made(u64, Option<Vec<u8>>),
}

pub struct Voice {
    player: Option<(MediaPlayer, Instant)>,
    lines: Lines,
    /// 正在合成第几次朗读，叫停后迟来的就不放了。
    making: Option<u64>,
    count: u64,
    speech: Speech,
    /// 录音存在哪里；自检时为空，不联网也不出声。
    folder: Option<PathBuf>,
    /// 这次运行里确定没有录音的词。
    missing: HashSet<String>,
    waiting: Option<(Speech, Card, Instant)>,
    send: Sender<News>,
    receive: Receiver<News>,
}

impl Voice {
    pub fn new(folder: Option<PathBuf>) -> Self {
        let (send, receive) = channel();
        Self {
            player: None,
            lines: Lines::default(),
            making: None,
            count: 0,
            speech: Speech::Ja,
            folder,
            missing: HashSet::new(),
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
            && !self.missing.contains(word)
        {
            self.waiting = Some((speech, card.clone(), Instant::now() + PATIENCE));
            let (word, send) = (word.clone(), self.send.clone());
            std::thread::spawn(move || {
                let found = find(&word);
                // 程序正在退出时没人收，不要紧。
                let _ = send.send(News::Found(word, found));
            });
            return None;
        }
        Some(self.say(speech, card))
    }

    /// 每帧叫一次：收下录音和合成好的声音，念完一句接下一句。
    pub fn update(&mut self, dt: f64, now: Instant) -> Option<Said> {
        let mut answered = false;
        while let Ok(news) = self.receive.try_recv() {
            match news {
                News::Found(word, found) => {
                    answered |= self.waiting.as_ref().is_some_and(|w| w.1.word == word);
                    self.keep(word, found);
                }
                News::Made(id, wav) => {
                    if self.making.take_if(|m| *m == id).is_some() {
                        self.player = wav.and_then(|w| self.play(&w, "audio/wav"));
                    }
                }
            }
        }
        let sounding = self.is_sounding();
        if let Some(line) = self.lines.update(dt, sounding) {
            self.count += 1;
            self.making = Some(self.count);
            let (id, speech, send) = (self.count, self.speech, self.send.clone());
            std::thread::spawn(move || {
                let made = synthesize(speech, &line)
                    .inspect_err(|e| eprintln!("{e}"))
                    .ok();
                let _ = send.send(News::Made(id, made));
            });
        }
        let (speech, card, _) = self.waiting.take_if(|w| answered || now >= w.2)?;
        Some(self.say(speech, &card))
    }

    fn keep(&mut self, word: String, found: Option<Option<Vec<u8>>>) {
        match found {
            Some(Some(mp3)) => {
                if let Some(file) = self.file(Speech::En, &word)
                    && let Err(err) = store(&file, &mp3)
                {
                    eprintln!("{}: {err}", file.display());
                    self.missing.insert(word);
                }
            }
            Some(None) => {
                self.missing.insert(word);
            }
            None => {}
        }
    }

    /// 还在找录音、在念，或者停一下就接着念。
    pub fn is_busy(&self) -> bool {
        self.waiting.is_some() || !self.lines.is_empty() || self.is_sounding()
    }

    fn is_sounding(&self) -> bool {
        self.making.is_some()
            || self.player.as_ref().is_some_and(|(player, since)| {
                since.elapsed() < START
                    || player
                        .PlaybackSession()
                        .and_then(|s| s.PlaybackState())
                        .is_ok_and(|s| {
                            matches!(
                                s,
                                MediaPlaybackState::Opening
                                    | MediaPlaybackState::Buffering
                                    | MediaPlaybackState::Playing
                            )
                        })
            })
    }

    /// 不念了：换卡片或关窗口的时候。
    pub fn hush(&mut self) {
        self.waiting = None;
        self.making = None;
        self.lines.clear();
        if let Some((player, _)) = self.player.take() {
            let _ = player.Pause();
            let _ = player.Close();
        }
    }

    fn say(&mut self, speech: Speech, card: &Card) -> Said {
        let recorded = self
            .file(speech, &card.word)
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|mp3| self.play(&mp3, "audio/mpeg"));
        let person = recorded.is_some();
        self.player = recorded;
        self.speech = speech;
        if voice(speech).is_err() {
            return if person { Said::Person } else { Said::Nobody };
        }
        let parts = card.spoken(speech);
        self.lines
            .set(parts.into_iter().skip(usize::from(person)), person);
        if person { Said::Person } else { Said::System }
    }

    fn play(&self, data: &[u8], kind: &str) -> Option<(MediaPlayer, Instant)> {
        start(data, kind, self.folder.is_some())
            .inspect_err(|e| eprintln!("{e}"))
            .ok()
            .map(|p| (p, Instant::now()))
    }

    /// 录音存在哪个文件。只有英语找得到，而且单词要能当文件名。
    fn file(&self, speech: Speech, word: &str) -> Option<PathBuf> {
        let plain = !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_alphabetic() || matches!(c, '-' | '\'' | ' '));
        (speech == Speech::En && plain).then_some(())?;
        // Windows 不让用 con、aux 这些当文件名，加个下划线就没事。
        Some(self.folder.as_ref()?.join(format!("_{word}.mp3")))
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

fn store(file: &Path, mp3: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // 写到一半断电也不会留下半个文件。
    let part = file.with_extension("part");
    std::fs::write(&part, mp3)?;
    std::fs::rename(part, file)
}

/// 开始放一段声音。
fn start(data: &[u8], kind: &str, audible: bool) -> Result<MediaPlayer> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(data)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let player = MediaPlayer::new()?;
    player.SetIsMuted(!audible)?;
    // 不接管键盘的播放键，也不出现在系统的媒体控制里，那是给音乐软件用的。
    if let Ok(keys) = player.CommandManager() {
        let _ = keys.SetIsEnabled(false);
    }
    player.SetSource(&MediaSource::CreateFromStream(
        &stream,
        &HSTRING::from(kind),
    )?)?;
    player.Play()?;
    Ok(player)
}

/// 是不是同一种语言，不管哪个地区：en-GB 和 en-US 算同一种。
fn same_language(a: &str, b: &str) -> bool {
    let main = |s: &str| s.split('-').next().unwrap_or_default().to_ascii_lowercase();
    main(a) == main(b)
}

/// 这个语言的声音，没有美式英语就用别的英语。每次现找，刚装好的马上就能用。
fn voice(speech: Speech) -> Result<VoiceInformation> {
    let all = SpeechSynthesizer::AllVoices()?;
    let mut close = None;
    // 不用迭代器：它遇到读不到的会直接崩溃。
    for i in 0..all.Size()? {
        let voice = all.GetAt(i)?;
        let language = voice.Language()?.to_string();
        if language.eq_ignore_ascii_case(speech.voice()) {
            return Ok(voice);
        }
        if close.is_none() && same_language(&language, speech.voice()) {
            close = Some(voice);
        }
    }
    close.ok_or_else(windows::core::Error::empty)
}

/// 把一句话变成 WAV，在后台线程用。
fn synthesize(speech: Speech, line: &str) -> Result<Vec<u8>> {
    let maker = SpeechSynthesizer::new()?;
    maker.SetVoice(&voice(speech)?)?;
    maker.Options()?.SetSpeakingRate(RATE)?;
    let stream = maker
        .SynthesizeTextToStreamAsync(&HSTRING::from(line))?
        .join()?;
    let size = u32::try_from(stream.Size()?).unwrap_or(0);
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut wav = vec![0; size as usize];
    reader.ReadBytes(&mut wav)?;
    Ok(wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_english_words_become_file_names() {
        let voice = Voice::new(Some(PathBuf::from("x")));
        let file = |s, w| voice.file(s, w);
        let want = Path::new("x").join("_ape.mp3");
        assert_eq!(file(Speech::En, "ape"), Some(want));
        assert_eq!(file(Speech::En, "../ape"), None);
        assert_eq!(file(Speech::Ja, "ape"), None);
        assert_eq!(Voice::new(None).file(Speech::En, "ape"), None);
    }

    #[test]
    fn any_english_voice_will_do_when_there_is_no_american_one() {
        assert!(same_language("en-GB", Speech::En.voice()));
        assert!(same_language("JA-jp", Speech::Ja.voice()));
        assert!(!same_language("zh-CN", Speech::Ja.voice()));
    }

    /// 真的合成一句：`cargo test -- --ignored`。
    #[test]
    #[ignore = "要用系统的声音"]
    fn the_system_voice_makes_a_wav() {
        let wav = synthesize(Speech::En, "She glowered at him.").unwrap();
        assert!(wav.starts_with(b"RIFF") && wav.len() > 10_000);
    }
}
