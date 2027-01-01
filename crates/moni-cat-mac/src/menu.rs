//! 菜单内容：项目与 Windows 版 `menu.rs` 一致，文字共用 `moni_core::text`；这里不碰 AppKit。

use moni_core::cards::{Deck, Pace};
use moni_core::skin::Skin;
use moni_core::text::{self, Lang, Text};

/// 大小档位（点）。
pub const SIZES: [(u32, &str); 4] = [(56, "56"), (80, "80"), (112, "112"), (144, "144")];
/// 奔跑速度档位（最高速度，点/秒）。
pub const SPEEDS: [u32; 3] = [500, 900, 1400];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Follow(bool),
    Skin(Skin),
    Size(u32),
    Speed(u32),
    Play(bool),
    Mood(bool),
    Lang(Lang),
    /// 抽一张单词卡。
    Draw,
    /// 翻自己的单词本。
    Book,
    /// 换词库，并抽一张。
    Deck(Deck),
    /// 打开 AI 设置窗口。
    AiSettings,
    /// 去系统设置下载声音。
    Voices,
    /// 看看有没有新版本。
    Update,
    /// 多久跳出一个新单词。
    Pace(Pace),
    /// 多久复习一个单词本里的。
    Review(Pace),
    /// 动物园那几项。
    Zoo(Act),
    Show,
    /// 演一个才艺，每次换下一个。
    Trick,
    Scoot,
    Reset,
    Exit,
}

/// 动物园的几项，和 Windows 版一样。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Act {
    Join,
    Fight(bool),
    Start,
    Records,
    RightKey(bool),
    Board(bool),
    Veil(u8),
}

/// 在房间里时，动物园的几项现在怎么选的。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZooState {
    pub fight: bool,
    pub board: bool,
    pub veil: u8,
    pub right_key: bool,
}

/// 菜单里能调的几项。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Options {
    pub follow: bool,
    pub skin: Skin,
    pub size: u32,
    pub speed: u32,
    pub play: bool,
    pub mood: bool,
    pub lang: Lang,
    pub deck: Deck,
    pub pace: Pace,
    pub review: Pace,
    /// 不在房间里时为空。
    pub zoo: Option<ZooState>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            follow: false,
            skin: Skin::default(),
            size: 80,
            speed: 900,
            play: true,
            mood: true,
            lang: text::lang(),
            deck: Deck::default(),
            pace: Pace::default(),
            review: Pace::default(),
            zoo: None,
        }
    }
}

impl Options {
    /// 这一项要不要打勾。
    pub fn is_on(&self, action: Action) -> bool {
        match action {
            Action::Follow(on) => self.follow == on,
            Action::Skin(skin) => self.skin == skin,
            Action::Size(v) => self.size == v,
            Action::Speed(v) => self.speed == v,
            Action::Play(on) => self.play == on,
            Action::Mood(on) => self.mood == on,
            Action::Lang(lang) => self.lang == lang,
            Action::Deck(deck) => self.deck == deck,
            Action::Pace(pace) => self.pace == pace,
            Action::Review(pace) => self.review == pace,
            Action::Zoo(act) => self.zoo.is_some_and(|z| match act {
                Act::Fight(on) => z.fight == on,
                Act::RightKey(on) => z.right_key == on,
                Act::Board(on) => z.board == on,
                Act::Veil(level) => z.veil == level,
                Act::Join | Act::Start | Act::Records => false,
            }),
            Action::Draw
            | Action::Book
            | Action::AiSettings
            | Action::Voices
            | Action::Update
            | Action::Show
            | Action::Trick
            | Action::Scoot
            | Action::Reset
            | Action::Exit => false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Entry {
    Header(&'static str),
    Item(&'static str, Action),
    /// Windows 版并排的几个按钮，这里收进子菜单。
    Group(&'static str, Vec<(&'static str, Action)>),
    Separator,
}

/// `in_room` 是动物园有没有进房间。
pub fn entries(t: &Text, in_room: bool) -> Vec<Entry> {
    let switch = |action: fn(bool) -> Action| vec![(t.on, action(true)), (t.off, action(false))];
    let mut all = vec![
        Entry::Header(t.follow_mode),
        Entry::Item(t.stay, Action::Follow(false)),
        Entry::Item(t.chase, Action::Follow(true)),
        Entry::Header(t.ctrl_hint),
        Entry::Separator,
        Entry::Group(
            t.skin,
            Skin::ALL
                .map(|skin| (skin.label(t), Action::Skin(skin)))
                .to_vec(),
        ),
        Entry::Group(
            t.size,
            SIZES.map(|(v, label)| (label, Action::Size(v))).to_vec(),
        ),
        Entry::Group(
            t.speed,
            [0, 1, 2]
                .map(|i| (t.speeds[i], Action::Speed(SPEEDS[i])))
                .to_vec(),
        ),
        Entry::Group(t.play, switch(Action::Play)),
        Entry::Group(t.mood, switch(Action::Mood)),
        Entry::Group(
            t.language,
            Lang::ALL
                .map(|lang| (lang.native_name(), Action::Lang(lang)))
                .to_vec(),
        ),
        Entry::Separator,
    ];
    all.extend(learning(t));
    all.push(Entry::Separator);
    all.extend(zoo(t, in_room));
    all.extend([
        Entry::Separator,
        Entry::Item(t.update_check, Action::Update),
        Entry::Separator,
        Entry::Item(t.show_all, Action::Show),
        Entry::Item(t.trick, Action::Trick),
        Entry::Item(t.scoot, Action::Scoot),
        Entry::Item(t.reset, Action::Reset),
        Entry::Item(t.exit, Action::Exit),
    ]);
    all
}

/// 单词卡的几项。
fn learning(t: &Text) -> [Entry; 7] {
    [
        Entry::Item(t.draw_card, Action::Draw),
        Entry::Item(t.word_book, Action::Book),
        Entry::Group(
            t.pace,
            std::iter::zip(t.paces, Pace::ALL)
                .map(|(name, pace)| (name, Action::Pace(pace)))
                .collect(),
        ),
        Entry::Group(
            t.review,
            std::iter::zip(t.review_paces(), Pace::REVIEW)
                .map(|(name, pace)| (*name, Action::Review(pace)))
                .collect(),
        ),
        Entry::Group(
            t.decks,
            std::iter::zip(t.deck_names, Deck::ALL)
                .map(|(name, deck)| (name, Action::Deck(deck)))
                .collect(),
        ),
        Entry::Item(t.ai_settings, Action::AiSettings),
        Entry::Item(t.better_voice, Action::Voices),
    ]
}

/// 没进房间只有「加入房间」，进了才有别的。
fn zoo(t: &Text, in_room: bool) -> Vec<Entry> {
    let z = &t.zoo;
    let item = |label, act| Entry::Item(label, Action::Zoo(act));
    if !in_room {
        return vec![Entry::Header(z.zoo), item(z.join, Act::Join)];
    }
    let group = |label, choices: Vec<(&'static str, Act)>| {
        let choices = choices.into_iter().map(|(l, act)| (l, Action::Zoo(act)));
        Entry::Group(label, choices.collect())
    };
    vec![
        Entry::Header(z.zoo),
        item(z.peace, Act::Fight(false)),
        item(z.fight, Act::Fight(true)),
        item(z.start, Act::Start),
        item(z.records, Act::Records),
        group(
            z.fire_key,
            vec![
                (z.fire_mac[0], Act::RightKey(false)),
                (z.fire_mac[1], Act::RightKey(true)),
            ],
        ),
        group(
            z.board,
            vec![(t.on, Act::Board(true)), (t.off, Act::Board(false))],
        ),
        group(
            z.veil,
            vec![
                (t.off, Act::Veil(0)),
                (z.veils[0], Act::Veil(1)),
                (z.veils[1], Act::Veil(2)),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use moni_core::text::Lang;

    use super::*;

    const WINDOWS_MENU: &str = include_str!("../../moni-cat/src/menu.rs");

    /// 文字两边共用，这里核对项目和顺序：Windows 菜单里依次用到的字段，这边也依次用到。
    #[test]
    fn entries_match_the_windows_menu() {
        let start = WINDOWS_MENU.find("header(&mut out, &mut y, t.").unwrap();
        let end = WINDOWS_MENU.find("out.height_dip = y").unwrap();
        for lang in Lang::ALL {
            let t = lang.text();
            let fields = WINDOWS_MENU[start..end].split("t.").skip(1);
            let mut windows = Vec::new();
            for f in fields {
                let name = f.split(|c: char| !c.is_ascii_lowercase() && c != '_');
                match name.into_iter().next().unwrap_or_default() {
                    "follow_mode" => windows.push(t.follow_mode),
                    "stay" => windows.push(t.stay),
                    "chase" => windows.push(t.chase),
                    "ctrl_hint" => windows.push(t.ctrl_hint),
                    "skin" => {
                        windows.push(t.skin);
                        windows.extend(Skin::ALL.map(|s| s.label(t)));
                    }
                    "size" => {
                        windows.push(t.size);
                        windows.extend(SIZES.map(|s| s.1));
                    }
                    "speed" => windows.push(t.speed),
                    "speeds" => windows.extend(t.speeds),
                    "play" => windows.push(t.play),
                    "mood" => windows.push(t.mood),
                    "language" => {
                        windows.push(t.language);
                        windows.extend(Lang::ALL.map(Lang::native_name));
                    }
                    "on" => windows.push(t.on),
                    "off" => windows.push(t.off),
                    "draw_card" => windows.push(t.draw_card),
                    "word_book" => windows.push(t.word_book),
                    "pace" => windows.push(t.pace),
                    "paces" => windows.extend(t.paces),
                    "review" => windows.push(t.review),
                    "review_paces" => windows.extend(t.review_paces()),
                    "decks" => windows.push(t.decks),
                    "deck_names" => windows.extend(t.deck_names),
                    "ai_settings" => windows.push(t.ai_settings),
                    "better_voice" => windows.push(t.better_voice),
                    "update_check" => windows.push(t.update_check),
                    "show_all" => windows.push(t.show_all),
                    "trick" => windows.push(t.trick),
                    "scoot" => windows.push(t.scoot),
                    "reset" => windows.push(t.reset),
                    "exit" => windows.push(t.exit),
                    // `out.items` 之类，不是文字。
                    _ => {}
                }
            }
            let mut ours = Vec::new();
            for entry in entries(t, false) {
                match entry {
                    // 动物园在 Windows 上另有一栏，下面单独核对。
                    Entry::Header(s) if s == t.zoo.zoo => {}
                    Entry::Item(_, Action::Zoo(_)) => {}
                    Entry::Header(s) | Entry::Item(s, _) => ours.push(s),
                    Entry::Group(s, items) => {
                        ours.push(s);
                        ours.extend(items.iter().map(|i| i.0));
                    }
                    Entry::Separator => {}
                }
            }
            assert_eq!(ours, windows, "{lang:?}");
        }
    }

    #[test]
    fn each_choice_has_exactly_one_tick() {
        let state = Options {
            zoo: Some(ZooState {
                fight: false,
                board: true,
                veil: 1,
                right_key: false,
            }),
            ..Options::default()
        };
        let entries = entries(Lang::En.text(), true);
        for entry in &entries {
            if let Entry::Group(name, items) = entry {
                let on = items.iter().filter(|i| state.is_on(i.1)).count();
                assert_eq!(on, 1, "{name}");
            }
        }
        let follow: Vec<bool> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Item(_, a @ Action::Follow(_)) => Some(state.is_on(*a)),
                _ => None,
            })
            .collect();
        assert_eq!(follow, [true, false]);
        let on = |act| state.is_on(Action::Zoo(act));
        assert!(on(Act::Fight(false)) && !on(Act::Fight(true)) && !on(Act::Start));
    }

    #[test]
    fn a_room_can_only_be_joined_from_outside() {
        let acts = |in_room| {
            let mut all = Vec::new();
            for e in entries(Lang::Zh.text(), in_room) {
                match e {
                    Entry::Item(_, Action::Zoo(act)) => all.push(act),
                    Entry::Group(_, items) => all.extend(items.iter().filter_map(|i| match i.1 {
                        Action::Zoo(act) => Some(act),
                        _ => None,
                    })),
                    _ => {}
                }
            }
            all
        };
        assert_eq!(acts(false), [Act::Join]);
        let inside = acts(true);
        assert_eq!(inside.len(), 11);
        assert!(!inside.contains(&Act::Join) && inside.contains(&Act::Fight(true)));
    }
}
