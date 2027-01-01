//! 单词卡：词库、单词本和抽卡，不碰窗口和网络。
//!
//! 词库是仓库 `cards/` 里的文字档，每行一张卡，用 Tab 隔开，第一行是栏名，多出来的栏会被忽略。
//! 程序内置一份；各平台再从 `Deck::url` 下载新的交给 `Study::update_deck`，存在本地，断网时照用。
//! 保存的卡片和不要的单词只写在用户自己的电脑上。

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, io};

use crate::text::Text;

/// 线上词库放在哪里。
pub(crate) const ONLINE: &str = "https://raw.githubusercontent.com/haloka/moni-cat/main/cards";
/// 下载过的词库多久之后再看看有没有新的。
const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);
/// 每种语言有几个字典。
pub const DICTIONARIES: usize = 3;
/// 加进单词本的单词最多几个字。
const LONGEST_WORD: usize = 40;
/// 圈选时顺便带上的例句最多几个字，再长卡片放不下。
const LONGEST_SENTENCE: usize = 90;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Speech {
    Ja,
    En,
}

impl Speech {
    const fn code(self) -> &'static str {
        match self {
            Self::Ja => "ja",
            Self::En => "en",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        [Self::Ja, Self::En].into_iter().find(|s| s.code() == code)
    }

    /// 发音用的语言标签。
    pub const fn voice(self) -> &'static str {
        match self {
            Self::Ja => "ja-JP",
            Self::En => "en-US",
        }
    }

    /// 可以直接查单词的线上字典：名字和网址，单词接在网址后面。
    const fn dictionaries(self) -> [(&'static str, &'static str); DICTIONARIES] {
        match self {
            Self::Ja => [
                ("日日 Weblio", "https://www.weblio.jp/content/"),
                ("日中 Weblio", "https://cjjc.weblio.jp/content/"),
                ("日英 Jisho", "https://jisho.org/search/"),
            ],
            Self::En => [
                (
                    "英中 Cambridge",
                    "https://dictionary.cambridge.org/search/direct/?datasetsearch=english-chinese-simplified&q=",
                ),
                ("英中 有道", "https://www.youdao.com/result?lang=en&word="),
                ("英日 英辞郎", "https://eow.alc.co.jp/search?q="),
            ],
        }
    }

    /// 有假名或汉字算日语，否则有英文字母算英语。
    fn guess(text: &str) -> Option<Self> {
        if text.chars().any(is_japanese) {
            Some(Self::Ja)
        } else if text.chars().any(|c| c.is_ascii_alphabetic()) {
            Some(Self::En)
        } else {
            None
        }
    }
}

fn is_japanese(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '々')
}

/// 词库。英语由浅到深：高中、四六级、托福雅思、GRE。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Deck {
    #[default]
    JaN3,
    JaN2,
    JaN1,
    En1,
    En2,
    En3,
    En4,
}

impl Deck {
    pub const ALL: [Self; 7] = [
        Self::JaN3,
        Self::JaN2,
        Self::JaN1,
        Self::En1,
        Self::En2,
        Self::En3,
        Self::En4,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::JaN3 => "ja-n3",
            Self::JaN2 => "ja-n2",
            Self::JaN1 => "ja-n1",
            Self::En1 => "en-1",
            Self::En2 => "en-2",
            Self::En3 => "en-3",
            Self::En4 => "en-4",
        }
    }

    pub const fn speech(self) -> Speech {
        match self {
            Self::JaN3 | Self::JaN2 | Self::JaN1 => Speech::Ja,
            _ => Speech::En,
        }
    }

    pub fn url(self) -> String {
        format!("{ONLINE}/{}.tsv", self.name())
    }

    const fn built_in(self) -> &'static str {
        match self {
            Self::JaN3 => include_str!("../../../cards/ja-n3.tsv"),
            Self::JaN2 => include_str!("../../../cards/ja-n2.tsv"),
            Self::JaN1 => include_str!("../../../cards/ja-n1.tsv"),
            Self::En1 => include_str!("../../../cards/en-1.tsv"),
            Self::En2 => include_str!("../../../cards/en-2.tsv"),
            Self::En3 => include_str!("../../../cards/en-3.tsv"),
            Self::En4 => include_str!("../../../cards/en-4.tsv"),
        }
    }
}

/// 多久自己跳出一张卡。新单词和复习各选各的。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Pace {
    /// 集中学习：回答完马上换下一张。
    Focus,
    Minutes5,
    Minutes10,
    Minutes30,
    Minutes60,
    /// 不自己跳出来，想看时自己抽。
    #[default]
    Off,
}

impl Pace {
    pub const ALL: [Self; 6] = [
        Self::Focus,
        Self::Minutes5,
        Self::Minutes10,
        Self::Minutes30,
        Self::Minutes60,
        Self::Off,
    ];

    /// 复习能选的。一直翻单词本就是“单词本”那一项，不用再来一个集中学习。
    pub const REVIEW: [Self; 5] = [
        Self::Minutes5,
        Self::Minutes10,
        Self::Minutes30,
        Self::Minutes60,
        Self::Off,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Minutes5 => "5",
            Self::Minutes10 => "10",
            Self::Minutes30 => "30",
            Self::Minutes60 => "60",
            Self::Off => "off",
        }
    }

    /// 上一张收起来 `rested` 之后，该不该跳出下一张。
    pub fn is_due(self, rested: Duration) -> bool {
        let minutes = match self {
            Self::Focus | Self::Off => return false,
            Self::Minutes5 => 5,
            Self::Minutes10 => 10,
            Self::Minutes30 => 30,
            Self::Minutes60 => 60,
        };
        rested >= Duration::from_secs(minutes * 60)
    }
}

/// 上一张收起来之后，至少隔这么久才跳下一张：新单词和复习同时到时间也不会连着跳。
const BREATH: Duration = Duration::from_secs(120);

/// 什么时候该跳出卡片。新单词和复习分开计时，卡片开着的时候都不走。
#[derive(Debug, Default)]
pub struct Reminder {
    /// 上一次计时到哪里，卡片开着时为空。
    last: Option<Instant>,
    /// 这一种上次出现之后，卡片收着的时间。
    deck: Duration,
    book: Duration,
    /// 上一张（不管哪种）收起来多久了。
    quiet: Duration,
}

impl Reminder {
    /// 卡片开着时每帧叫一次。
    pub fn showing(&mut self, pile: Pile) {
        self.last = None;
        self.quiet = Duration::ZERO;
        match pile {
            Pile::Deck => self.deck = Duration::ZERO,
            Pile::Book => self.book = Duration::ZERO,
        }
    }

    /// 卡片收着时每帧叫一次。刚收起来的那一次返回真。
    pub fn resting(&mut self, now: Instant) -> bool {
        let Some(last) = self.last.replace(now) else {
            return true;
        };
        let more = now.duration_since(last);
        for time in [&mut self.deck, &mut self.book, &mut self.quiet] {
            *time += more;
        }
        false
    }

    /// 现在该跳出哪一种。单词本空着就没有复习。
    pub fn due(&self, study: &Study) -> Option<Pile> {
        if self.quiet < BREATH {
            None
        } else if study.saved() > 0 && study.review().is_due(self.book) {
            Some(Pile::Book)
        } else {
            study.pace().is_due(self.deck).then_some(Pile::Deck)
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Card {
    pub word: String,
    /// 假名或音标；和单词一样时为空。
    pub reading: String,
    pub example: String,
    /// 例句在 Tatoeba 的编号。
    pub source: String,
}

impl Card {
    /// 念出来的内容：先单词后例句。日语单词照假名念，免得多音字念错。
    pub fn spoken(&self, speech: Speech) -> [&str; 2] {
        let word = if speech == Speech::Ja && !self.reading.is_empty() {
            &self.reading
        } else {
            &self.word
        };
        [word, &self.example]
    }

    /// 去各个字典查这个单词：名字和网址。
    pub fn dictionaries(&self, speech: Speech) -> [(&'static str, String); DICTIONARIES] {
        speech
            .dictionaries()
            .map(|(name, url)| (name, format!("{url}{}", encoded(&self.word))))
    }
}

/// 网址里只留字母、数字和几个安全的符号，其余按 UTF-8 写成 %XX。
pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// 按栏名读表格，返回每一行里要的几栏；缺的栏是空的。没有 `word` 栏时不是我们的文件。
pub(crate) fn table<'a, const N: usize>(
    text: &'a str,
    names: [&str; N],
) -> Option<impl Iterator<Item = [&'a str; N]>> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let head: Vec<&str> = lines.next()?.split('\t').map(str::trim).collect();
    head.contains(&"word").then_some(())?;
    let at = names.map(|name| head.iter().position(|h| *h == name));
    Some(lines.map(move |line| {
        let cells: Vec<&str> = line.split('\t').collect();
        at.map(|i| i.and_then(|i| cells.get(i)).map_or("", |c| c.trim()))
    }))
}

/// 读词库；不是词库（比如网站返回的错误页）或者一张卡都没有时返回 `None`。
fn parse(text: &str) -> Option<Vec<Card>> {
    let cards: Vec<Card> = table(text, ["word", "reading", "example", "source"])?
        .filter(|row| !row[0].is_empty())
        .map(|row| {
            let [word, reading, example, source] = row.map(str::to_owned);
            Card {
                word,
                reading,
                example,
                source,
            }
        })
        .collect();
    (!cards.is_empty()).then_some(cards)
}

/// 还没有这个文件时是空的；读不了要报错，不能当成空的，否则下次保存就把它盖掉了。
pub(crate) fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

/// 先写到旁边再换过去，写到一半断电也不会丢掉原来的。
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let side = path.with_extension("tmp");
    fs::write(&side, text)?;
    fs::rename(side, path)
}

/// 下载来的文件还没有，或者该看看有没有新的了。
pub fn is_old(path: &Path) -> bool {
    let age = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    age.is_none_or(|age| age > FRESH)
}

/// 现在抽的是哪一叠。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pile {
    /// 词库里没见过的。
    Deck,
    /// 自己的单词本。
    Book,
}

/// 圈选的字为什么放不进单词本。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refused {
    /// 没有日语或英语。
    Nothing,
    TooLong,
}

/// 圈选的字放进单词本的结果，带着存下的词。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Picked {
    Added(String),
    Already(String),
}

/// 去掉两边的标点，看是不是一个单词。
fn one_word(text: &str) -> Result<(Speech, &str), Refused> {
    let word = text.trim().trim_matches(|c: char| {
        c.is_ascii_punctuation() || "。、，．！？「」『』（）【】：；“”‘’…".contains(c)
    });
    let speech = Speech::guess(word).ok_or(Refused::Nothing)?;
    if word.chars().count() > LONGEST_WORD || word.contains(['\n', '\r', '\t']) {
        return Err(Refused::TooLong);
    }
    Ok((speech, word))
}

/// 念圈选的部分：是哪种语言，念什么。只有中文解释的话为空。
pub fn to_speak(part: &str, current: Option<&(Speech, Card)>) -> Option<(Speech, Card)> {
    let part = part.trim();
    let studying = current.map(|c| c.0);
    let kana = part.chars().any(|c| matches!(c, '\u{3041}'..='\u{30ff}'));
    let kanji = part.chars().any(is_japanese);
    let latin = part.chars().any(|c| c.is_ascii_alphabetic());
    let speech = if kana {
        Speech::Ja
    } else if latin && (!kanji || studying == Some(Speech::En)) {
        Speech::En
    } else if kanji && studying == Some(Speech::Ja) {
        Speech::Ja
    } else {
        return None;
    };
    // 圈的正好是卡片上的单词，照卡片上的读音念。
    if let Some((s, card)) = current
        && *s == speech
        && card.word == part
    {
        let example = String::new();
        return Some((
            speech,
            Card {
                example,
                ..card.clone()
            },
        ));
    }
    let word = match speech {
        Speech::Ja => part.to_owned(),
        // 夹在里面的中文不念。
        Speech::En => part.chars().filter(|c| !is_japanese(*c)).collect(),
    };
    Some((
        speech,
        Card {
            word,
            ..Card::default()
        },
    ))
}

/// 圈选的字所在的那句。要像正在学的语言的完整句子才算，解释的话不要。
fn sentence(speech: Speech, before: &str, word: &str, after: &str) -> Option<String> {
    let stop = |c: char| matches!(c, '。' | '？' | '！' | '?' | '!' | '.');
    let edge =
        |c: char| stop(c) || matches!(c, '\n' | '\r' | '\t' | '：' | '【' | '】' | '①'..='⑳');
    let head = before.rsplit(edge).next()?;
    let end = after.find(edge)?;
    let mark = after[end..].chars().next().filter(|c| stop(*c))?;
    let tail = &after[..end];
    // 行首的“1. ”“・”“- ”不是句子的一部分。
    let head = head.trim_start_matches(|c: char| {
        c.is_whitespace() || c.is_ascii_digit() || "・-–•*)）、".contains(c)
    });
    let rest = format!("{head}{tail}");
    let real = match speech {
        Speech::Ja => rest.chars().any(|c| matches!(c, '\u{3041}'..='\u{3096}')),
        Speech::En => rest.split_whitespace().count() >= 2 && !rest.chars().any(is_japanese),
    };
    let whole = format!("{head}{word}{tail}{mark}");
    (real && whole.chars().count() <= LONGEST_SENTENCE).then_some(whole)
}

/// 单词本，加上正在看的那张卡。
#[derive(Debug)]
pub struct Study {
    dir: PathBuf,
    deck: Deck,
    pace: Pace,
    review: Pace,
    /// 正在看的是跳出来复习的那一张，看完就收起来。
    once: bool,
    times: u8,
    swiped: bool,
    cards: Vec<Card>,
    saved: Vec<(Speech, Card)>,
    skipped: HashSet<(Speech, String)>,
    pile: Pile,
    current: Option<(Speech, Card)>,
    /// 单词本这一轮还没看的，存的是单词。
    queue: Vec<(Speech, String)>,
    random: u32,
}

impl Study {
    /// 打开 `dir` 里的单词本，没有就是新的。
    pub fn open(dir: PathBuf, seed: u32) -> io::Result<Self> {
        let wrong = |name: &str| io::Error::new(ErrorKind::InvalidData, format!("{name} 格式不对"));
        let text = read(&dir.join("saved.tsv"))?;
        let mut saved = Vec::new();
        if !text.is_empty() {
            let rows = table(&text, ["lang", "word", "reading", "example", "source"]);
            for [lang, word, reading, example, source] in rows.ok_or_else(|| wrong("saved.tsv"))? {
                if let Some(speech) = Speech::from_code(lang)
                    && !word.is_empty()
                {
                    let card = Card {
                        word: word.to_owned(),
                        reading: reading.to_owned(),
                        example: example.to_owned(),
                        source: source.to_owned(),
                    };
                    saved.push((speech, card));
                }
            }
        }
        let text = read(&dir.join("skipped.tsv"))?;
        let mut skipped = HashSet::new();
        if !text.is_empty() {
            let rows = table(&text, ["lang", "word"]).ok_or_else(|| wrong("skipped.tsv"))?;
            skipped.extend(
                rows.filter_map(|[lang, word]| Some((Speech::from_code(lang)?, word.to_owned()))),
            );
        }
        let name = read(&dir.join("deck.txt"))?;
        let deck = Deck::ALL.into_iter().find(|d| d.name() == name.trim());
        let name = read(&dir.join("pace.txt"))?;
        let pace = Pace::ALL.into_iter().find(|p| p.name() == name.trim());
        let name = read(&dir.join("review.txt"))?;
        let review = Pace::REVIEW.into_iter().find(|p| p.name() == name.trim());
        let swiped = dir.join("swiped.txt").exists();
        let times = read(&dir.join("times.txt"))?.trim().parse().unwrap_or(1);
        Ok(Self {
            dir,
            deck: deck.unwrap_or_default(),
            pace: pace.unwrap_or_default(),
            review: review.unwrap_or_default(),
            once: false,
            times,
            swiped,
            cards: Vec::new(),
            saved,
            skipped,
            pile: Pile::Deck,
            current: None,
            queue: Vec::new(),
            random: seed | 1,
        })
    }

    /// 单词本放在哪个文件夹。
    pub fn folder(&self) -> &Path {
        &self.dir
    }

    pub fn deck(&self) -> Deck {
        self.deck
    }

    pub fn pile(&self) -> Pile {
        self.pile
    }

    /// 正在看的卡；这一叠没有了就是空的。
    pub fn current(&self) -> Option<&(Speech, Card)> {
        self.current.as_ref()
    }

    /// 单词本里有几张。
    pub fn saved(&self) -> usize {
        self.saved.len()
    }

    /// 换词库，下次打开还是它。
    pub fn set_deck(&mut self, deck: Deck) -> io::Result<()> {
        self.deck = deck;
        self.cards.clear();
        write(&self.dir.join("deck.txt"), deck.name())
    }

    /// 用户滑过卡片，不用再教了。
    pub fn has_swiped(&self) -> bool {
        self.swiped
    }

    pub fn note_swiped(&mut self) -> io::Result<()> {
        if self.swiped {
            return Ok(());
        }
        self.swiped = true;
        write(&self.dir.join("swiped.txt"), "")
    }

    /// 按一次播放念几遍，由 `sound::Auto` 限制范围。
    pub fn times(&self) -> u8 {
        self.times
    }

    pub fn set_times(&mut self, times: u8) -> io::Result<()> {
        self.times = times;
        write(&self.dir.join("times.txt"), &times.to_string())
    }

    pub fn pace(&self) -> Pace {
        self.pace
    }

    /// 换多久一个新单词，下次打开还是它。
    pub fn set_pace(&mut self, pace: Pace) -> io::Result<()> {
        self.pace = pace;
        write(&self.dir.join("pace.txt"), pace.name())
    }

    pub fn review(&self) -> Pace {
        self.review
    }

    /// 换多久复习一个，下次打开还是它。
    pub fn set_review(&mut self, pace: Pace) -> io::Result<()> {
        self.review = pace;
        write(&self.dir.join("review.txt"), pace.name())
    }

    /// 卡片的标题：是新单词还是复习，以及从哪里来的。
    pub fn title(&self, t: &Text) -> String {
        match self.pile {
            Pile::Deck => {
                let index = Deck::ALL.iter().position(|d| *d == self.deck);
                let deck = t.deck_names[index.unwrap_or_default()];
                format!("{} · {deck}", t.new_word)
            }
            Pile::Book => format!("{} · {} {}", t.old_word, t.word_book, self.saved.len()),
        }
    }

    /// 答完这张是不是接着下一张：集中学习和自己翻单词本时才是。
    pub fn goes_on(&self) -> bool {
        match self.pile {
            Pile::Deck => self.pace == Pace::Focus,
            Pile::Book => !self.once,
        }
    }

    /// 打开了自动播放：不止复习这一张，接着翻下去。
    pub fn keep_going(&mut self) {
        self.once = false;
    }

    /// 开始看这一叠的第一张。
    pub fn start(&mut self, pile: Pile) {
        self.pile = pile;
        self.once = false;
        if pile == Pile::Book {
            self.queue.clear();
        }
        self.current = None;
        self.next();
    }

    /// 从单词本里拿一张复习。一轮里每张只出现一次，不会老是同一张。
    pub fn remind(&mut self) {
        self.pile = Pile::Book;
        self.once = true;
        // 移出去的词不占位子。
        let saved: HashSet<_> = self.saved.iter().map(|(s, c)| (*s, &*c.word)).collect();
        self.queue
            .retain(|(s, word)| saved.contains(&(*s, &**word)));
        self.next();
    }

    /// 左边和中间的按钮。词库里：保存，或者以后不再出现。单词本里：留着看下一张，或者移出去。
    /// 写不进文件时报错，还停在这张上。
    pub fn answer(&mut self, keep: bool) -> io::Result<()> {
        let Some((speech, card)) = self.current.clone() else {
            return Ok(());
        };
        match (self.pile, keep) {
            (Pile::Deck, true) => self.save(speech, card)?,
            (Pile::Deck, false) => {
                let key = (speech, card.word);
                self.skipped.insert(key.clone());
                if let Err(e) = self.write_skipped() {
                    self.skipped.remove(&key);
                    return Err(e);
                }
            }
            (Pile::Book, true) => {}
            (Pile::Book, false) => {
                if let Some(i) = self.find_saved(speech, &card.word) {
                    let gone = self.saved.remove(i);
                    if let Err(e) = self.write_saved() {
                        self.saved.insert(i, gone);
                        return Err(e);
                    }
                }
            }
        }
        if self.pile == Pile::Book && self.once {
            // 下一张留到下次再拿。
            self.current = None;
        } else {
            self.next();
        }
        Ok(())
    }

    /// 把卡片或解释里圈选的字放进单词本，正在看的那张不变。`text` 是圈选的地方的全文，
    /// `from..to` 是圈了哪一段，按 UTF-16 数。词库里没有这个词时，用它所在的那句当例句。
    pub fn pick(
        &mut self,
        text: &str,
        from: usize,
        to: usize,
    ) -> io::Result<Result<Picked, Refused>> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let part =
            |a: usize, b: usize| String::from_utf16_lossy(units.get(a..b).unwrap_or_default());
        let selected = part(from, to);
        let (speech, word) = match one_word(&selected) {
            Ok(found) => found,
            Err(why) => return Ok(Err(why)),
        };
        // 学英语时圈到的汉字多半是中文解释，不是要学的词。
        let kana = word.chars().any(|c| matches!(c, '\u{3041}'..='\u{30ff}'));
        let studying = self.current.as_ref().map(|c| c.0);
        if speech == Speech::Ja && !kana && studying == Some(Speech::En) {
            return Ok(Err(Refused::Nothing));
        }
        if self.find_saved(speech, word).is_some() {
            return Ok(Ok(Picked::Already(word.to_owned())));
        }
        let mut card = self.look_up(speech, word);
        let known = !card.reading.is_empty();
        if !known
            && let Some(s) = sentence(speech, &part(0, from), &selected, &part(to, units.len()))
        {
            card.example = s;
            card.source.clear();
        }
        let name = card.word.clone();
        // 只写假名也可能认出是哪个词，那个词也许早就存了。
        if self.find_saved(speech, &name).is_some() {
            return Ok(Ok(Picked::Already(name)));
        }
        self.save(speech, card)?;
        Ok(Ok(Picked::Added(name)))
    }

    /// 要不要去线上看看有没有新的词库。
    pub fn is_stale(&self, deck: Deck) -> bool {
        is_old(&self.cached(deck))
    }

    /// 收下下载来的词库；内容不对就不要，继续用原来的。正在看的那张不会变。
    pub fn update_deck(&mut self, deck: Deck, text: &str) -> io::Result<bool> {
        let Some(cards) = parse(text) else {
            return Ok(false);
        };
        write(&self.cached(deck), text)?;
        if deck == self.deck {
            self.cards = cards;
        }
        Ok(true)
    }

    fn cached(&self, deck: Deck) -> PathBuf {
        self.dir.join("decks").join(format!("{}.tsv", deck.name()))
    }

    /// 下载过的优先，没有或者坏了就用内置的。
    fn load(&self, deck: Deck) -> Vec<Card> {
        fs::read_to_string(self.cached(deck))
            .ok()
            .and_then(|text| parse(&text))
            .or_else(|| parse(deck.built_in()))
            .unwrap_or_default()
    }

    fn look_up(&self, speech: Speech, word: &str) -> Card {
        let same = |c: &Card| match speech {
            Speech::Ja => c.word == word,
            Speech::En => c.word.eq_ignore_ascii_case(word),
        };
        let uses = |c: &Card| match speech {
            // 一个假名哪句都有，配上也没意义。
            Speech::Ja => word.chars().count() > 1 && c.example.contains(word),
            Speech::En => c
                .example
                .split(|c: char| !c.is_ascii_alphabetic() && c != '\'')
                .any(|w| w.eq_ignore_ascii_case(word)),
        };
        let mut example = None;
        let mut sounds = Vec::new();
        for deck in Deck::ALL.into_iter().filter(|d| d.speech() == speech) {
            for card in self.load(deck) {
                if same(&card) {
                    return card;
                }
                if example.is_none() && uses(&card) {
                    example = Some((card.example.clone(), card.source.clone()));
                }
                if speech == Speech::Ja && card.reading == word {
                    sounds.push(card);
                }
            }
        }
        // 只写了假名：读这个音的只有一个词才算是它，同音词分不清就不猜。
        if sounds.len() == 1 {
            return sounds.remove(0);
        }
        let (example, source) = example.unwrap_or_default();
        Card {
            word: word.to_owned(),
            example,
            source,
            ..Card::default()
        }
    }

    fn find_saved(&self, speech: Speech, word: &str) -> Option<usize> {
        self.saved.iter().position(|(s, c)| {
            *s == speech
                && match speech {
                    Speech::Ja => c.word == word,
                    Speech::En => c.word.eq_ignore_ascii_case(word),
                }
        })
    }

    fn save(&mut self, speech: Speech, card: Card) -> io::Result<()> {
        if self.find_saved(speech, &card.word).is_some() {
            return Ok(());
        }
        self.saved.push((speech, card));
        let done = self.write_saved();
        if done.is_err() {
            self.saved.pop();
        }
        done
    }

    fn write_saved(&self) -> io::Result<()> {
        let mut text = String::from("lang\tword\treading\texample\tsource\n");
        for (speech, c) in &self.saved {
            let row = [speech.code(), &c.word, &c.reading, &c.example, &c.source];
            text += &row.join("\t");
            text.push('\n');
        }
        write(&self.dir.join("saved.tsv"), &text)
    }

    fn write_skipped(&self) -> io::Result<()> {
        let mut rows: Vec<String> = self
            .skipped
            .iter()
            .map(|(speech, word)| format!("{}\t{word}\n", speech.code()))
            .collect();
        rows.sort_unstable();
        let text = format!("lang\tword\n{}", rows.concat());
        write(&self.dir.join("skipped.tsv"), &text)
    }

    fn next(&mut self) {
        let last = self.current.take();
        self.current = match self.pile {
            Pile::Deck => {
                if self.cards.is_empty() {
                    self.cards = self.load(self.deck);
                }
                let speech = self.deck.speech();
                let saved: HashSet<&str> = self
                    .saved
                    .iter()
                    .filter(|s| s.0 == speech)
                    .map(|s| s.1.word.as_str())
                    .collect();
                let left: Vec<usize> = (0..self.cards.len())
                    .filter(|&i| {
                        let word = &self.cards[i].word;
                        !saved.contains(word.as_str())
                            && !self.skipped.contains(&(speech, word.clone()))
                    })
                    .collect();
                let pick = self.below(left.len());
                left.get(pick).map(|&i| (speech, self.cards[i].clone()))
            }
            Pile::Book => {
                if self.queue.is_empty() {
                    self.queue = self
                        .saved
                        .iter()
                        .map(|(s, c)| (*s, c.word.clone()))
                        .collect();
                    // 重新洗牌时，刚看过的那张别马上又出现。
                    if let Some((s, c)) = last
                        && self.queue.len() > 1
                    {
                        self.queue.retain(|q| *q != (s, c.word.clone()));
                    }
                }
                let pick = self.below(self.queue.len());
                (pick < self.queue.len())
                    .then(|| self.queue.swap_remove(pick))
                    .and_then(|(s, word)| self.find_saved(s, &word))
                    .map(|i| self.saved[i].clone())
            }
        };
    }

    /// 0 到 n-1 之间随便一个。
    fn below(&mut self, n: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as usize % n.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用完就删的单词本目录。
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("moni-cards-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn open(&self) -> Study {
            Study::open(self.0.clone(), 7).unwrap()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn word(s: &Study) -> String {
        s.current().unwrap().1.word.clone()
    }

    /// 圈选一个词放进单词本。
    fn add(s: &mut Study, word: &str) -> Result<Picked, Refused> {
        s.pick(word, 0, word.encode_utf16().count()).unwrap()
    }

    const SMALL: &str =
        "word\treading\texample\tsource\tnew\n一\tいち\t一つ。\t1\tx\n二\tに\t二つ。\t2\n";

    #[test]
    fn built_in_decks_are_complete_and_never_overlap() {
        for speech in [Speech::Ja, Speech::En] {
            let mut seen = HashSet::new();
            for deck in Deck::ALL.into_iter().filter(|d| d.speech() == speech) {
                let cards = parse(deck.built_in()).unwrap();
                assert!(cards.len() > 1000, "{deck:?}");
                for c in cards {
                    assert_eq!(Speech::guess(&c.word), Some(speech), "{c:?}");
                    assert!(!c.example.is_empty() && !c.source.is_empty(), "{c:?}");
                    assert!(seen.insert(c.word.clone()), "{deck:?} 重复 {}", c.word);
                }
            }
        }
    }

    #[test]
    fn answered_cards_never_come_back_and_survive_a_restart() {
        let home = Home::new("answers");
        let mut s = home.open();
        assert!(s.update_deck(Deck::JaN3, SMALL).unwrap());
        s.start(Pile::Deck);
        let kept = word(&s);
        s.answer(true).unwrap();
        assert_ne!(word(&s), kept);
        s.answer(false).unwrap();
        assert!(s.current().is_none(), "两张都回答过了");

        let mut s = home.open();
        s.start(Pile::Deck);
        assert!(s.current().is_none());
        assert_eq!(s.saved(), 1);
        s.start(Pile::Book);
        assert_eq!(word(&s), kept);
        assert!(!s.current().unwrap().1.reading.is_empty());
        s.answer(true).unwrap();
        assert_eq!(word(&s), kept, "只有一张就一直是它");
        s.answer(false).unwrap();
        assert!(s.current().is_none());
        assert_eq!(home.open().saved(), 0);
    }

    #[test]
    fn the_chosen_deck_and_pace_are_remembered() {
        let home = Home::new("deck");
        let mut s = home.open();
        assert_eq!(s.pace(), Pace::Off, "没选过就不打扰");
        assert_eq!(s.times(), 1);
        assert!(!s.has_swiped());
        s.note_swiped().unwrap();
        assert!(home.open().has_swiped());
        s.set_times(3).unwrap();
        assert_eq!(home.open().times(), 3);
        for pace in Pace::ALL {
            s.set_pace(pace).unwrap();
            assert_eq!(home.open().pace(), pace);
        }
        assert_eq!(s.review(), Pace::Off, "两种分开记");
        for pace in Pace::REVIEW {
            s.set_review(pace).unwrap();
            assert_eq!(home.open().review(), pace);
        }
        assert_eq!(home.open().pace(), Pace::Off);
        assert_eq!(s.deck(), Deck::JaN3);
        s.set_deck(Deck::En4).unwrap();
        s.start(Pile::Deck);
        assert_eq!(s.current().unwrap().0, Speech::En);
        assert_eq!(home.open().deck(), Deck::En4);
    }

    #[test]
    fn the_book_shows_every_card_once_per_round() {
        let home = Home::new("round");
        let mut s = home.open();
        for w in ["apple", "river", "stone", "cloud"] {
            add(&mut s, w).unwrap();
        }
        s.start(Pile::Book);
        let mut seen = HashSet::new();
        for _ in 0..4 {
            seen.insert(word(&s));
            s.answer(true).unwrap();
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn selected_words_are_saved_with_their_sentence() {
        let home = Home::new("pick");
        let mut s = home.open();
        s.start(Pile::Deck);
        let showing = s.current().cloned();
        let mut pick = |text: &str, word: &str| {
            let from = text[..text.find(word).unwrap()].encode_utf16().count();
            let to = from + word.encode_utf16().count();
            s.pick(text, from, to).unwrap()
        };
        // 前面有占两个 UTF-16 单位的字也不会错位。
        let answer =
            "😀【例句】\n1. 彼はズボラ飯が好きだ。（他喜欢懒人饭。）\n近义词：ズボラ屋 指人";
        assert_eq!(
            pick(answer, "ズボラ飯"),
            Ok(Picked::Added("ズボラ飯".to_owned()))
        );
        assert_eq!(
            pick(answer, "ズボラ飯"),
            Ok(Picked::Already("ズボラ飯".to_owned()))
        );
        assert_eq!(
            pick(answer, "ズボラ屋"),
            Ok(Picked::Added("ズボラ屋".to_owned()))
        );
        assert_eq!(
            pick("・We saw a zzyzx there. 我们看到了。", "zzyzx"),
            Ok(Picked::Added("zzyzx".to_owned()))
        );
        assert_eq!(pick("123", "123"), Err(Refused::Nothing));
        assert_eq!(
            s.pick("短", 5, 9).unwrap(),
            Err(Refused::Nothing),
            "范围不对也不出错"
        );
        assert_eq!(s.current().cloned(), showing, "正在看的不变");

        let again = home.open();
        let examples: Vec<&str> = again.saved.iter().map(|c| c.1.example.as_str()).collect();
        assert_eq!(
            examples,
            ["彼はズボラ飯が好きだ。", "", "We saw a zzyzx there."]
        );

        // 学英语时圈到中文解释不收。
        s.set_deck(Deck::En2).unwrap();
        s.start(Pile::Deck);
        assert_eq!(s.pick("意思是情绪", 3, 5).unwrap(), Err(Refused::Nothing));
    }

    #[test]
    fn a_selection_is_spoken_in_its_own_language() {
        let card = Card {
            word: "上手".to_owned(),
            reading: "じょうず".to_owned(),
            example: "上手だ。".to_owned(),
            ..Card::default()
        };
        let ja = (Speech::Ja, card);
        let en = (Speech::En, Card::default());
        let say = |part: &str, now: &(Speech, Card)| {
            to_speak(part, Some(now)).map(|(s, c)| (s, c.spoken(s).map(str::to_owned)))
        };
        let only = |s: Speech, w: &str| Some((s, [w.to_owned(), String::new()]));
        assert_eq!(say(" 上手 ", &ja), only(Speech::Ja, "じょうず"));
        assert_eq!(say("学校", &ja), only(Speech::Ja, "学校"));
        assert_eq!(say("行きます", &en), only(Speech::Ja, "行きます"));
        assert_eq!(say("want to go", &ja), only(Speech::En, "want to go"));
        assert_eq!(say("读作 want to", &en), only(Speech::En, " want to"));
        assert_eq!(say("连读", &en), None);
        assert_eq!(say("123", &ja), None);
    }

    #[test]
    fn added_words_bring_their_reading_and_example() {
        let home = Home::new("add");
        let mut s = home.open();
        let last = |s: &Study| s.saved.last().unwrap().clone();
        let known = parse(Deck::JaN2.built_in()).unwrap().remove(0);
        add(&mut s, &format!(" {}。\n", known.word)).unwrap();
        assert_eq!(last(&s), (Speech::Ja, known));
        add(&mut s, "Sentiment").unwrap();
        assert_eq!(last(&s).1.word, "sentiment");
        let again = add(&mut s, "sentiment");
        assert_eq!(again, Ok(Picked::Already("sentiment".to_owned())));
        // 词库里没有的也收，只是没有读音。
        add(&mut s, "zzyzx").unwrap();
        assert_eq!(last(&s).1.example, "");

        // 只写假名：唯一的认得出，同音的不乱猜。
        add(&mut s, "とけこむ").unwrap();
        assert_eq!(last(&s).1.word, "溶け込む");
        add(&mut s, "こうせい").unwrap();
        assert_eq!(last(&s).1.word, "こうせい");

        assert_eq!(add(&mut s, "  123 "), Err(Refused::Nothing));
        assert_eq!(add(&mut s, ""), Err(Refused::Nothing));
        assert_eq!(add(&mut s, &"あ".repeat(41)), Err(Refused::TooLong));
        assert_eq!(add(&mut s, "two\nlines"), Err(Refused::TooLong));
        assert_eq!(home.open().saved(), 5);
    }

    #[test]
    fn a_reminder_shows_one_card_and_goes_round_the_whole_book() {
        let home = Home::new("remind");
        let mut s = home.open();
        for w in ["apple", "river", "stone", "cloud"] {
            add(&mut s, w).unwrap();
        }
        let mut seen = HashSet::new();
        for _ in 0..4 {
            s.remind();
            assert!(!s.goes_on(), "看完一张就收起来");
            seen.insert(word(&s));
            s.answer(true).unwrap();
            // 中间学了新单词也不打乱这一轮。
            s.start(Pile::Deck);
        }
        assert_eq!(seen.len(), 4);
        // 移出去的词不再出现。
        for left in (0..4).rev() {
            s.remind();
            assert!(s.current().is_some());
            s.answer(false).unwrap();
            assert_eq!(s.saved(), left);
        }
        s.remind();
        assert!(s.current().is_none());
        // 自己翻的，或者开了自动播放，就一直翻下去。
        s.keep_going();
        assert!(s.goes_on());
        s.remind();
        s.start(Pile::Book);
        assert!(s.goes_on());
    }

    #[test]
    fn new_words_and_reviews_keep_their_own_time() {
        let home = Home::new("both");
        let mut s = home.open();
        s.set_pace(Pace::Minutes5).unwrap();
        s.set_review(Pace::Minutes10).unwrap();
        // 每分钟看一次，跳出来就看完马上收起来；记下第几分钟跳了哪种。
        let run = |s: &Study| {
            let (mut r, start) = (Reminder::default(), Instant::now());
            let mut popped = Vec::new();
            r.resting(start);
            for minute in 1..=20 {
                let now = start + Duration::from_secs(minute * 60);
                r.resting(now);
                if let Some(pile) = r.due(s) {
                    popped.push((minute, pile));
                    r.showing(pile);
                    assert!(r.resting(now), "刚收起来");
                }
            }
            popped
        };
        let deck = [5, 10, 15, 20].map(|m| (m, Pile::Deck));
        assert_eq!(run(&s), deck, "单词本空着就只有新单词");
        add(&mut s, "apple").unwrap();
        let (new, old) = (Pile::Deck, Pile::Book);
        assert_eq!(
            run(&s),
            [(5, new), (10, old), (12, new), (17, new), (20, old)]
        );
        s.set_pace(Pace::Off).unwrap();
        assert_eq!(run(&s), [(10, old), (20, old)]);
        s.set_review(Pace::Off).unwrap();
        assert_eq!(run(&s), []);
    }

    #[test]
    fn the_title_says_whether_the_word_is_new() {
        let home = Home::new("title");
        let mut s = home.open();
        let t = crate::text::Lang::Zh.text();
        s.start(Pile::Deck);
        assert_eq!(s.title(t), "新单词 · 日语 N3");
        add(&mut s, "apple").unwrap();
        s.start(Pile::Book);
        assert_eq!(s.title(t), "复习 · 单词本 1");
    }

    #[test]
    fn a_bad_download_is_ignored_and_a_good_one_replaces_the_deck() {
        let home = Home::new("download");
        let mut s = home.open();
        assert!(s.is_stale(Deck::JaN3));
        for bad in ["404: Not Found", "", "<html>word</html>", "word\treading\n"] {
            assert!(!s.update_deck(Deck::JaN3, bad).unwrap(), "{bad}");
        }
        assert!(s.is_stale(Deck::JaN3));
        assert!(s.update_deck(Deck::JaN3, SMALL).unwrap());
        assert!(!s.is_stale(Deck::JaN3));
        assert_eq!(home.open().load(Deck::JaN3).len(), 2);
    }

    /// 单词本坏了要报错：当成空的话，下次保存就把用户的东西盖掉了。
    #[test]
    fn a_damaged_book_is_reported_instead_of_overwritten() {
        let home = Home::new("damaged");
        write(&home.0.join("saved.tsv"), "看不懂的东西").unwrap();
        assert!(Study::open(home.0.clone(), 7).is_err());
        assert_eq!(read(&home.0.join("saved.tsv")).unwrap(), "看不懂的东西");
    }

    #[test]
    fn a_failed_write_keeps_the_card_on_the_table() {
        let home = Home::new("failed");
        let mut s = home.open();
        s.start(Pile::Deck);
        let before = word(&s);
        // 该是文件夹的地方有个文件，什么都写不进去。
        fs::write(&home.0, "").unwrap();
        assert!(s.answer(true).is_err());
        assert!(s.answer(false).is_err());
        assert_eq!((word(&s), s.saved()), (before, 0));
        fs::remove_file(&home.0).unwrap();
    }

    #[test]
    fn dictionary_links_carry_the_word_safely() {
        let link = |word: &str, speech| {
            let card = Card {
                word: word.to_owned(),
                ..Card::default()
            };
            card.dictionaries(speech).map(|d| d.1)
        };
        assert_eq!(
            link("猫", Speech::Ja)[2],
            "https://jisho.org/search/%E7%8C%AB"
        );
        assert!(link("well-off", Speech::En)[0].ends_with("&q=well-off"));
        // 复制来的字里有符号也不会改掉网址的意思。
        assert!(link("a b/../&x=1#", Speech::En)[2].ends_with("?q=a%20b%2F..%2F%26x%3D1%23"));
    }

    #[test]
    fn only_timed_paces_pop_up_and_not_too_early() {
        let after = |minutes: u64| Duration::from_secs(minutes * 60);
        for (pace, minutes) in [
            (Pace::Minutes5, 5),
            (Pace::Minutes10, 10),
            (Pace::Minutes30, 30),
            (Pace::Minutes60, 60),
        ] {
            assert!(!pace.is_due(after(minutes) - Duration::from_secs(1)));
            assert!(pace.is_due(after(minutes)));
        }
        assert!(!Pace::Focus.is_due(after(999)) && !Pace::Off.is_due(after(999)));
    }

    #[test]
    fn japanese_is_spoken_from_the_reading() {
        let card = parse(SMALL).unwrap().remove(0);
        assert_eq!(card.spoken(Speech::Ja), ["いち", "一つ。"]);
        assert_eq!(card.spoken(Speech::En), ["一", "一つ。"]);
    }
}
