//! 单词卡：抽卡、滑动、发音和 AI 讲解。做法和 Mac 版的 `mac/mod.rs` 一样。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{MSG, WM_KEYDOWN};

use crate::ai_window::{AiWindow, Job, Line};
use crate::app::{App, seed};
use crate::card::{self, CardWindow, Downloads, Online};
use crate::menu::MenuAction;
use crate::panel::{Do, Event};
use crate::voice::{Said, Voice};
use crate::web::{browse, download, forget_key};
use moni_core::ai::{
    Explained, LONGEST_QUESTION, MODELS, Provider, STYLES, Settings, Talk, Turn, Who, is_model_list,
};
use moni_core::brain::Reaction;
use moni_core::cards::{self, Card, Pace, Picked, Pile, Refused, Reminder, Speech, Study};
use moni_core::follow::{Monitor, monitor_at};
use moni_core::prefs::Prefs;
use moni_core::sound::{Auto, Cue};
use moni_core::swipe::Swipe;
use moni_core::text::{self, text};
use moni_core::trick::Trick;
use moni_core::update::{Notice, Updates};

/// 发布里给这个平台下载的文件。
const RELEASE_FILE: &str = "moni-cat-windows-x64.zip";
/// 系统设置里的“语音”那一页，在那里下载声音。
const VOICE_SETTINGS: &str = "ms-settings:speech";
/// 触控板停下多久算松手。
const WHEEL_REST: Duration = Duration::from_millis(150);

/// 和单词卡有关的一切。
pub struct Desk {
    pub card: CardWindow,
    /// 单词本；打不开时为空。
    pub study: Option<Study>,
    downloads: Downloads,
    /// AI 的设置和对话；打不开时为空。
    pub ai: Option<Ai>,
    pub ai_window: AiWindow,
    line: Line,
    pub voice: Voice,
    pub auto: Auto,
    /// 刚才念的，要再念几遍时用。
    saying: Option<(Speech, Card)>,
    pub swipe: Swipe,
    /// 单词那块离开了原位。
    sliding: bool,
    /// 上次在触控板上左右滑是什么时候；松手后为空。
    wheeled: Option<Instant>,
    /// 单词卡从什么时候起没开着；开着时为空。
    reminder: Reminder,
    testing: bool,
}

impl Desk {
    pub fn new(testing: bool) -> Result<Self, String> {
        let study = open_study(testing);
        let voices = study
            .as_ref()
            .filter(|_| !testing)
            .map(|s| s.folder().join("voices"));
        Ok(Self {
            card: CardWindow::create()?,
            downloads: Downloads::default(),
            ai: study.as_ref().and_then(|s| Ai::open(s.folder())),
            ai_window: AiWindow::create()?,
            line: Line::default(),
            voice: Voice::new(voices),
            auto: Auto::new(study.as_ref().map_or(1, Study::times)),
            saying: None,
            swipe: Swipe::default(),
            sliding: false,
            wheeled: None,
            study,
            reminder: Reminder::default(),
            testing,
        })
    }

    /// 检查更新用的；提醒过哪一版和单词本放在一起。
    pub fn updates(&self) -> Updates {
        let file = self.study.as_ref().map(|s| s.folder().join("update.txt"));
        Updates::new(RELEASE_FILE, download, file)
    }

    /// 单词在滑，要跟着屏幕刷新走。
    pub fn is_moving(&self) -> bool {
        self.sliding
    }

    /// 回车发送、Esc 关窗口。返回真就不再交给文字框。
    pub fn takes_key(&self, msg: &MSG, events: &mut Vec<Do>) -> bool {
        if msg.message != WM_KEYDOWN {
            return false;
        }
        let what = if msg.wParam.0 == usize::from(VK_RETURN.0) {
            if self.card.is_question(msg.hwnd) {
                Do::Ask
            } else if self.ai_window.is_key(msg.hwnd) {
                Do::Test
            } else {
                return false;
            }
        } else if msg.wParam.0 == usize::from(VK_ESCAPE.0) {
            if self.card.has_focus() {
                self.card.close();
            } else if self.ai_window.has_focus() {
                self.ai_window.close();
            } else {
                return false;
            }
            return true;
        } else {
            return false;
        };
        events.push(what);
        true
    }

    fn is_book(&self) -> bool {
        self.study.as_ref().is_some_and(|s| s.pile() == Pile::Book)
    }

    /// 是谁念的，写在卡片上。
    fn heard(&mut self, said: Option<Said>) {
        match said {
            Some(Said::Person) => self.card.tell(text().recorded),
            Some(Said::Nobody) => {
                self.card.tell(text().no_voice);
                self.auto.stop();
            }
            Some(Said::System) | None => {}
        }
    }

    /// 念整张卡一遍。
    fn speak_card(&mut self) {
        self.saying = self.study.as_ref().and_then(Study::current).cloned();
        self.speak_again();
    }

    /// 把刚才念的再念一遍。
    fn speak_again(&mut self) {
        if let Some((speech, card)) = &self.saying {
            let said = self.voice.speak(*speech, card);
            self.heard(said);
        }
    }

    /// 按了播放：圈了字就只念圈的部分，没圈就念整张卡，念选好的次数。
    pub fn speak(&mut self) {
        let part = self.card.selection().map(|(all, from, to)| {
            let units: Vec<u16> = all.encode_utf16().collect();
            String::from_utf16_lossy(units.get(from..to).unwrap_or_default())
        });
        let Some(part) = part else {
            self.auto.play();
            self.speak_card();
            return;
        };
        let current = self.study.as_ref().and_then(Study::current);
        let Some((speech, words)) = cards::to_speak(&part, current) else {
            self.card.tell(text().pick_nothing);
            return;
        };
        let said = self.voice.speak(speech, &words);
        self.auto.play();
        self.saying = Some((speech, words));
        self.heard(said);
    }

    fn cycle_times(&mut self) {
        let times = self.auto.cycle_times();
        if let Some(study) = &mut self.study
            && let Err(err) = study.set_times(times)
        {
            eprintln!("{}: {err}", text().book_failed);
        }
    }

    /// 换了界面语言，卡片上的字也跟着换。
    pub fn redraw(&mut self) {
        if self.ai_window.is_open() {
            self.show_settings("");
        }
        if let Some(ai) = &mut self.ai {
            ai.leave();
            self.card.show_ai(&ai.settings);
        }
        if let Some(study) = &self.study
            && self.card.is_open()
        {
            self.card.show(study, "");
        }
    }

    fn receive_downloads(&mut self) {
        let done = match self.downloads.finished() {
            Some((Online::Deck(deck), cards)) => match &mut self.study {
                Some(study) => study.update_deck(deck, &cards).map(|_| ()),
                None => Ok(()),
            },
            Some((Online::Models, list)) => match &mut self.ai {
                Some(ai) if is_model_list(&list) => {
                    let saved = cards::write(&ai.models_file, &list);
                    ai.models = list;
                    saved
                }
                _ => Ok(()),
            },
            None => Ok(()),
        };
        if let Err(err) = done {
            eprintln!("{}: {err}", text().book_failed);
        }
    }

    fn show_settings(&mut self, note: &str) {
        if let Some(ai) = &self.ai {
            self.ai_window.show(&ai.settings, &ai.models, note);
        }
    }

    pub fn open_ai(&mut self, monitor: Option<Monitor>) {
        let Some(ai) = &self.ai else {
            return;
        };
        if cards::is_old(&ai.models_file) && !self.testing {
            self.downloads.start(Online::Models);
        }
        self.show_settings("");
        if let Some(monitor) = monitor {
            self.ai_window.open(monitor);
        }
    }

    fn choose_provider(&mut self, provider: Provider) {
        self.keep_prompt();
        let Some(ai) = &mut self.ai else {
            return;
        };
        if provider != ai.settings.provider {
            ai.settings.provider = provider;
            // 免得把一家的 token 贴给另一家。
            self.ai_window.clear_key();
            self.card.show_ai(&ai.settings);
            ai.save();
        }
        self.show_settings("");
    }

    fn choose_model(&mut self, model: usize) {
        self.keep_prompt();
        let Some(ai) = &mut self.ai else {
            return;
        };
        let provider = ai.settings.provider;
        if let Some(m) = provider.models(&ai.models).get(model) {
            ai.settings.models[provider as usize].clone_from(&m.id);
            ai.save();
        }
        self.show_settings("");
    }

    /// 展开或收起卡片最下面的讲解方式，下次还是这样。
    fn fold(&mut self) {
        if let Some(ai) = &mut self.ai {
            ai.settings.folded = !ai.settings.folded;
            ai.save();
            self.card.show_ai(&ai.settings);
        }
    }

    /// 返回要不要打开设置：自己写的还是空的，先去写。
    fn choose_style(&mut self, style: usize) -> bool {
        self.keep_prompt();
        let Some(ai) = &mut self.ai else {
            return false;
        };
        ai.settings.style = style.min(STYLES);
        ai.save();
        self.card.show_ai(&ai.settings);
        self.card.tell(if ai.settings.searches() {
            text().ai_search_note
        } else {
            ""
        });
        let empty = ai.settings.style == STYLES && ai.settings.custom.is_empty();
        self.show_settings("");
        empty
    }

    /// 记下用户自己写的讲法。
    fn keep_prompt(&mut self) {
        let Some(ai) = &mut self.ai else {
            return;
        };
        if ai.settings.style != STYLES {
            return;
        }
        let Some(written) = self.ai_window.take_edit() else {
            return;
        };
        if written != ai.settings.custom {
            ai.settings.custom = written;
            ai.save();
        }
    }

    /// 试一下贴上来的 token，能用就存起来。没贴新的就试已经存着的。
    fn test_key(&mut self) {
        let Some(ai) = &mut self.ai else {
            return;
        };
        if ai.testing.is_some() {
            return;
        }
        let key = self.ai_window.key();
        if key.is_empty() && !ai.settings.is_bound() {
            self.ai_window.tell(text().ai_unbound);
            return;
        }
        let Some(model) = ai.settings.model(&ai.models) else {
            return;
        };
        let provider = ai.settings.provider;
        let id = self.line.ask(Job {
            provider,
            model,
            system: "Reply with the single word OK.".to_owned(),
            turns: vec![Turn {
                who: Who::User,
                text: "OK?".to_owned(),
            }],
            new_key: (!key.is_empty()).then_some(key),
            search: false,
        });
        ai.testing = Some((id, provider));
        self.ai_window.can_test(false);
        self.ai_window.tell(text().ai_testing);
    }

    fn forget_key(&mut self) {
        self.keep_prompt();
        if let Some(ai) = &mut self.ai {
            forget_key(ai.settings.provider.code());
            ai.settings.bound[ai.settings.provider as usize] = false;
            ai.save();
            self.card.show_ai(&ai.settings);
            self.show_settings("");
        }
    }

    /// 在解释下面接着问。
    fn follow_up(&mut self) {
        let Some(ai) = &mut self.ai else {
            return;
        };
        let question = self.card.question();
        if question.is_empty() || ai.waiting.is_some() {
            return;
        }
        if question.chars().count() > LONGEST_QUESTION {
            self.show_talk(text().ai_long);
            return;
        }
        ai.talk.add(Who::User, &question);
        // 整段对话用同一家、同一种讲法，中途改设置不影响它。
        ai.waiting = Some(self.line.ask(Job {
            provider: ai.asked,
            model: ai.model.clone(),
            system: ai.system.clone(),
            turns: ai.talk.outgoing(),
            new_key: None,
            search: ai.searching,
        }));
        self.card.set_question("");
        self.show_talk("");
    }

    pub fn show_talk(&mut self, note: &str) {
        if let Some(ai) = &self.ai {
            let t = text();
            let busy = ai.waiting.is_some();
            let last = if busy { t.ai_thinking } else { note };
            let (talk, links) = ai.talk.shown(t);
            self.card.chat(&talk, links, last, busy);
        }
    }
}

impl App {
    fn monitor(&self) -> Option<Monitor> {
        monitor_at(&self.monitors, self.follower.center)
    }

    /// 每帧叫一次。`busy` 是正在忙别的（菜单开着、按着鼠标、全屏），这时不跳出卡片。
    pub fn study_on(&mut self, dt: f64, left_down: bool, busy: bool) {
        let now = Instant::now();
        for event in self.desk.card.take_events() {
            self.card_event(event, now);
        }
        for event in self.desk.ai_window.take_events() {
            if let Event::Click(what) = event {
                self.press_button(what, true);
            }
        }
        self.desk.receive_downloads();
        self.receive_answers();
        if !self.desk.ai_window.is_open() {
            self.desk.keep_prompt();
        }
        self.pop_card(now, busy || left_down);
        if self.desk.wheeled.is_some_and(|at| {
            now.duration_since(at) > WHEEL_REST || self.desk.swipe.lean().abs() >= 1.0
        }) {
            // 滑够了就不等惯性停下；`wheeled` 留到停下，惯性不会再滑走下一张。
            self.desk.swipe.release();
        }
        self.desk
            .wheeled
            .take_if(|at| now.duration_since(*at) > WHEEL_REST);
        self.swipe_on(dt);
        self.auto_play(dt, now);
        if self.desk.card.is_open() {
            self.desk.card.float_pick(left_down);
            self.desk.card.refresh();
        }
        if self.desk.ai_window.is_open() {
            self.desk.ai_window.refresh();
        }
        self.follower.avoid = self.desk.card.zone();
    }

    fn card_event(&mut self, event: Event, now: Instant) {
        match event {
            Event::Click(what) => self.press_button(what, false),
            Event::Open(url) => browse(&url),
            Event::Press(empty) => {
                // 点一下空白处，放开圈着的字。
                if empty {
                    self.desk.card.deselect();
                }
                self.hold_card();
            }
            Event::Pull(dx, dy) => self.desk.swipe.pull(dx, dy),
            Event::Release => self.desk.swipe.release(),
            Event::Cancel => self.desk.swipe.cancel(),
            Event::Wheel(dx) => {
                if self.desk.wheeled.replace(now).is_none() {
                    self.hold_card();
                }
                self.desk.swipe.pull(dx, 0.0);
            }
        }
    }

    fn hold_card(&mut self) {
        let study = self.desk.study.as_ref();
        if study.and_then(Study::current).is_some() {
            self.desk.swipe.press();
        }
    }

    /// 按了卡片或设置窗口上的按钮。
    pub fn press_button(&mut self, what: Do, settings: bool) {
        let desk = &mut self.desk;
        match what {
            Do::Close if settings => desk.ai_window.close(),
            Do::Close => desk.card.close(),
            Do::Times => desk.cycle_times(),
            Do::Speak => {
                if desk.auto.can_stop() {
                    desk.voice.hush();
                    desk.auto.stop();
                } else {
                    desk.speak();
                }
            }
            Do::Auto => {
                desk.auto.toggle();
                if let Some(study) = &mut desk.study {
                    study.keep_going();
                }
            }
            Do::Skip => self.answer(false),
            Do::Keep => self.answer(true),
            Do::Dictionary(index) => {
                self.brain.react(Reaction::Look);
                let now = desk.study.as_ref().and_then(Study::current);
                if let Some(url) = now.and_then(|(s, c)| card::dictionary(*s, c, index)) {
                    browse(&url);
                }
            }
            Do::Explain => self.explain(),
            Do::Ask => desk.follow_up(),
            Do::Fold => desk.fold(),
            Do::Style(style) => {
                // 在卡片上选好了就收起来，标题上看得到选了哪种。
                if !settings && let Some(ai) = &mut desk.ai {
                    ai.settings.folded = true;
                }
                if desk.choose_style(style) {
                    let monitor = self.monitor();
                    self.desk.open_ai(monitor);
                }
            }
            Do::Settings => {
                let monitor = self.monitor();
                self.desk.open_ai(monitor);
            }
            Do::Pick => self.pick(),
            Do::Provider(i) => desk.choose_provider(Provider::ALL[i.min(1)]),
            Do::Model(i) => desk.choose_model(i),
            Do::Page => {
                if let Some(ai) = &desk.ai {
                    browse(ai.settings.provider.key_page());
                }
            }
            Do::Test => desk.test_key(),
            Do::Forget => desk.forget_key(),
            Do::Later => self.notice.close(),
            Do::Download => {
                if let Some(new) = self.notice.notice().and_then(Notice::offer) {
                    browse(&new.page());
                }
                self.notice.close();
            }
        }
    }

    /// 每帧叫一次：查有没有新版本，有就说一声。
    pub fn look_for_update(&mut self, now: Instant, busy: bool) {
        match self.notice.clicked() {
            Some(Do::Close) => self.notice.close(),
            Some(what) => self.press_button(what, false),
            None => {}
        }
        if self.notice.is_open() {
            self.notice.refresh();
        }
        // 自检不连网。
        if self.desk.testing {
            return;
        }
        let busy = busy || self.desk.card.is_open() || self.desk.ai_window.is_open();
        if let Some(notice) = self.updates.update(now, busy) {
            self.tell(notice);
        }
    }

    /// 在角色旁边说有没有新版本。
    pub fn tell(&mut self, notice: Notice) {
        if let Some(monitor) = self.monitor() {
            let f = &self.follower;
            self.notice.show(notice, f.center, f.size_dip, monitor);
        }
    }

    /// 菜单里和单词卡有关的几项。
    pub fn learn(&mut self, action: MenuAction) {
        let desk = &mut self.desk;
        match action {
            MenuAction::Voices => {
                browse(VOICE_SETTINGS);
                return;
            }
            MenuAction::AiSettings => {
                let monitor = self.monitor();
                self.desk.open_ai(monitor);
                return;
            }
            _ => {}
        }
        // 上次没打开的话再试一次，也许已经修好了。
        if desk.study.is_none() {
            desk.study = open_study(desk.testing);
            desk.ai = desk.study.as_ref().and_then(|s| Ai::open(s.folder()));
        }
        let Some(study) = &mut desk.study else {
            return;
        };
        let t = text();
        match action {
            MenuAction::Draw => study.start(Pile::Deck),
            MenuAction::Book => study.start(Pile::Book),
            MenuAction::Deck(deck) => {
                if let Err(err) = study.set_deck(deck) {
                    eprintln!("{}: {err}", t.book_failed);
                }
                study.start(Pile::Deck);
            }
            MenuAction::Pace(pace) => {
                if let Err(err) = study.set_pace(pace) {
                    eprintln!("{}: {err}", t.book_failed);
                }
                if pace == Pace::Off {
                    if study.pile() == Pile::Deck {
                        desk.card.close();
                    }
                    return;
                }
                // 马上来一张，之后再照这个节奏。
                study.start(Pile::Deck);
            }
            MenuAction::Review(pace) => {
                if let Err(err) = study.set_review(pace) {
                    eprintln!("{}: {err}", t.book_failed);
                }
                if pace == Pace::Off {
                    // 自己在翻单词本的话不关。
                    if study.pile() == Pile::Book && !study.goes_on() {
                        desk.card.close();
                    }
                    return;
                }
                // 马上复习一张，之后再照这个节奏。
                study.remind();
            }
            _ => return,
        }
        // 用到哪个词库才去下载哪个。
        let deck = study.deck();
        if study.pile() == Pile::Deck && study.is_stale(deck) && !desk.testing {
            desk.downloads.start(Online::Deck(deck));
        }
        if let Some(ai) = &mut desk.ai {
            ai.leave();
            desk.card.show_ai(&ai.settings);
        }
        desk.voice.hush();
        desk.auto.restart();
        desk.card.show(study, "");
        let f = &self.follower;
        if let Some(monitor) = monitor_at(&self.monitors, f.center) {
            let opening = !desk.card.is_open();
            desk.card.open(f.center, f.size_dip, monitor);
            if opening {
                self.brain.react(Reaction::Greet);
            }
            // 还没滑过的用户，晃一下告诉他。
            if opening && study.current().is_some() && !study.has_swiped() {
                desk.swipe.nudge();
            }
        }
    }

    /// 卡片上的保存和不要。
    fn answer(&mut self, keep: bool) {
        let desk = &mut self.desk;
        let Some(study) = &mut desk.study else {
            return;
        };
        let saving = keep && study.pile() == Pile::Deck;
        if let Err(err) = study.answer(keep) {
            eprintln!("{}: {err}", text().book_failed);
            desk.card.tell(text().book_failed);
            return;
        }
        desk.voice.hush();
        desk.auto.restart();
        if saving {
            self.brain.react(Reaction::Keep);
        } else if !keep {
            self.brain.react(if study.pile() == Pile::Book {
                Reaction::Farewell
            } else {
                Reaction::Drop
            });
        }
        if let Some(ai) = &mut desk.ai {
            ai.leave();
        }
        // 跳出来的只看一张，集中学习和翻单词本时才接着下一张。
        if !study.goes_on() {
            desk.card.close();
        } else {
            desk.card.show(study, "");
        }
    }

    /// 把圈选的字放进单词本，卡片和对话都留在原处。
    fn pick(&mut self) {
        let t = text();
        let desk = &mut self.desk;
        let Some((all, from, to)) = desk.card.selection() else {
            desk.card.tell(t.pick_nothing);
            return;
        };
        let Some(study) = &mut desk.study else {
            return;
        };
        let note = match study.pick(&all, from, to) {
            Ok(Ok(Picked::Added(word))) => {
                self.brain.eat();
                desk.card.deselect();
                format!("{}{word}", t.picked)
            }
            Ok(Ok(Picked::Already(word))) => {
                desk.card.deselect();
                format!("{}{word}", t.picked_already)
            }
            Ok(Err(Refused::Nothing)) => t.pick_nothing.to_owned(),
            Ok(Err(Refused::TooLong)) => t.pick_long.to_owned(),
            Err(err) => {
                eprintln!("{}: {err}", t.book_failed);
                t.book_failed.to_owned()
            }
        };
        desk.card.tell(&note);
    }

    /// 推进滑动；飞出去了就当按了那边的按钮。单词本里往哪边滑都是下一张，免得手滑把存的词弄丢。
    fn swipe_on(&mut self, dt: f64) {
        if !self.desk.card.is_open() {
            self.desk.swipe = Swipe::default();
        }
        if let Some(right) = self.desk.swipe.update(dt) {
            if let Some(study) = &mut self.desk.study
                && let Err(err) = study.note_swiped()
            {
                eprintln!("{}: {err}", text().book_failed);
            }
            self.answer(right || self.desk.is_book());
        }
        self.slide_card();
    }

    /// 照滑动的样子摆好单词那块；没在滑就放回原位。
    fn slide_card(&mut self) {
        let desk = &mut self.desk;
        if !desk.swipe.is_moving() {
            if std::mem::take(&mut desk.sliding) {
                desk.card.slide(0.0, 0.0, String::new());
            }
            return;
        }
        let starting = !std::mem::replace(&mut desk.sliding, true);
        if starting && desk.swipe.is_dragged() {
            desk.card.deselect();
            self.brain.react(Reaction::Look);
        }
        let t = text();
        let lean = desk.swipe.lean();
        let once = desk.study.as_ref().is_some_and(|s| !s.goes_on());
        let stamp = match (desk.is_book(), lean > 0.0) {
            (true, _) if once => format!("✓ {}", t.card_done),
            (true, _) => format!("→ {}", t.card_next),
            (false, true) => format!("♥ {}", t.card_keep),
            (false, false) => format!("× {}", t.card_skip),
        };
        desk.card.slide(desk.swipe.x(), lean, stamp);
    }

    /// 自动播放：念够次数就翻下一张。用户在圈字或和 AI 说话时停着等。
    fn auto_play(&mut self, dt: f64, now: Instant) {
        let desk = &mut self.desk;
        let said = desk.voice.update(dt, now);
        desk.heard(said);
        if !desk.card.is_open() {
            desk.auto.stop();
            self.brain.accompany(None);
            return;
        }
        let book = |s: &Study| s.pile() == Pile::Book && s.current().is_some();
        if !desk.study.as_ref().is_some_and(book) {
            desk.auto.turn_off();
        }
        let held = desk.card.is_chatting() || desk.card.selection().is_some() || desk.sliding;
        match desk.auto.update(dt, desk.voice.is_busy(), held) {
            Some(Cue::Play) => desk.speak_card(),
            Some(Cue::Again) => desk.speak_again(),
            Some(Cue::Next) => self.answer(true),
            None => {}
        }
        let desk = &mut self.desk;
        desk.card.show_auto(&desk.auto, held);
        // 等 AI 时看书，念的时候戴着耳机听。
        let thinking = desk.ai.as_ref().is_some_and(|ai| ai.waiting.is_some());
        let listening = desk.voice.is_busy() || desk.auto.is_playing() && !held;
        self.brain.accompany(if thinking {
            Some(Trick::Read)
        } else if listening {
            Some(Trick::Music)
        } else {
            None
        });
    }

    /// 到时间就跳出一张。正在忙别的就等空下来。
    fn pop_card(&mut self, now: Instant, busy: bool) {
        let desk = &mut self.desk;
        let Some(study) = &desk.study else {
            return;
        };
        if desk.card.is_open() {
            desk.reminder.showing(study.pile());
            return;
        }
        let due = desk.reminder.due(study);
        let review = study.review();
        // 刚关上：声音也停掉。
        if desk.reminder.resting(now) {
            desk.voice.hush();
        }
        // 自检的其他项目不要突然跳出卡片。
        if busy || desk.testing {
            return;
        }
        match due {
            Some(Pile::Deck) => self.learn(MenuAction::Draw),
            // 节奏没变，只是照它来一张。
            Some(Pile::Book) => self.learn(MenuAction::Review(review)),
            None => {}
        }
    }

    /// 卡片上的“AI 讲解”。解释过的直接拿出来，不再花钱。
    fn explain(&mut self) {
        self.desk.keep_prompt();
        let bound = |ai: &Ai| ai.settings.is_bound();
        if !self.desk.ai.as_ref().is_some_and(bound) {
            let monitor = self.monitor();
            self.desk.open_ai(monitor);
            return;
        }
        let desk = &mut self.desk;
        let current = desk.study.as_ref().and_then(Study::current);
        let (Some(ai), Some((speech, card))) = (&mut desk.ai, current) else {
            return;
        };
        let Some(model) = ai.settings.model(&ai.models) else {
            return;
        };
        // 同一个问题正在等，不重复花钱。
        if ai.waiting.is_some() {
            return;
        }
        let system = ai.settings.system(text::lang());
        let key = Explained::key(&model, &system, *speech, card);
        ai.leave();
        ai.talk = Talk::about(*speech, card);
        if let Some(known) = ai.explained.get(&key).map(str::to_owned) {
            ai.talk.add(Who::Ai, &known);
            self.brain.react(Reaction::Eureka);
        } else {
            let id = desk.line.ask(Job {
                provider: ai.settings.provider,
                model: model.clone(),
                system: system.clone(),
                turns: ai.talk.outgoing(),
                new_key: None,
                search: ai.settings.searches(),
            });
            ai.waiting = Some(id);
            // 新闻每天不一样，搜来的内容也不该一直存着。
            if !ai.settings.searches() {
                ai.explaining.push((id, key));
            }
        }
        ai.system = system;
        ai.model = model;
        ai.asked = ai.settings.provider;
        ai.searching = ai.settings.searches();
        desk.show_talk("");
    }

    fn receive_answers(&mut self) {
        let desk = &mut self.desk;
        let Some((id, answer)) = desk.line.answered() else {
            return;
        };
        // 重画设置窗口前先收下正在写的讲法。
        desk.keep_prompt();
        let t = text();
        let Some(ai) = &mut desk.ai else {
            return;
        };
        if let Some((_, provider)) = ai.testing.take_if(|x| x.0 == id) {
            desk.ai_window.can_test(true);
            let note = match &answer {
                Ok(_) => {
                    ai.settings.bound[provider as usize] = true;
                    ai.save();
                    desk.card.show_ai(&ai.settings);
                    desk.ai_window.clear_key();
                    String::new()
                }
                Err(why) => why.message(t),
            };
            // 测试时换到另一家去看了，就别把结果写在那边。
            if provider == ai.settings.provider {
                desk.show_settings(&note);
            }
            return;
        }
        // 卡片已经换掉也把解释留着，钱都花了。
        let key = ai.explaining.iter().position(|x| x.0 == id);
        if let Some((_, key)) = key.map(|i| ai.explaining.swap_remove(i))
            && let Ok((words, _)) = &answer
            && let Err(err) = ai.explained.keep(key, words)
        {
            eprintln!("{}: {err}", t.book_failed);
        }
        if ai.waiting.take_if(|x| *x == id).is_none() {
            return;
        }
        let note = match answer {
            Ok((words, links)) => {
                ai.talk.add(Who::Ai, &words);
                ai.talk.cite(links);
                self.brain.react(Reaction::Eureka);
                String::new()
            }
            Err(why) => {
                self.brain.react(Reaction::Fail);
                // 问题放回输入框，改一改或直接再发。
                if let Some(question) = ai.talk.take_back() {
                    desk.card.set_question(&question);
                }
                why.message(t)
            }
        };
        desk.show_talk(&note);
    }
}

/// AI 解释用到的设置，以及现在这张卡的对话。
pub struct Ai {
    pub settings: Settings,
    explained: Explained,
    /// 模型表，以及它下载后存在哪里。
    models: String,
    models_file: PathBuf,
    pub talk: Talk,
    /// 这段对话开始时用的是哪一家、哪个模型和什么规则。
    asked: Provider,
    searching: bool,
    model: String,
    system: String,
    /// 对话正在等哪个回答。
    waiting: Option<u64>,
    /// 哪几个提问是单词的第一次解释，回来要存下。
    explaining: Vec<(u64, String)>,
    testing: Option<(u64, Provider)>,
}

impl Ai {
    fn open(dir: &Path) -> Option<Self> {
        let opened = Settings::open(dir.join("ai.json"))
            .and_then(|s| Ok((s, Explained::open(dir.join("explained.json"))?)));
        let (settings, explained) = opened
            .inspect_err(|err| eprintln!("{}: {err}", text().book_failed))
            .ok()?;
        let models_file = dir.join("decks").join("models.tsv");
        let models = std::fs::read_to_string(&models_file)
            .ok()
            .filter(|list| is_model_list(list));
        Some(Self {
            asked: settings.provider,
            searching: false,
            settings,
            explained,
            models: models.unwrap_or_else(|| MODELS.to_owned()),
            models_file,
            talk: Talk::default(),
            model: String::new(),
            system: String::new(),
            waiting: None,
            explaining: Vec::new(),
            testing: None,
        })
    }

    /// 换卡片了，不再等这段对话。
    fn leave(&mut self) {
        self.talk = Talk::default();
        self.waiting = None;
    }

    fn save(&self) {
        if let Err(err) = self.settings.save() {
            eprintln!("{}: {err}", text().book_failed);
        }
    }
}

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("MoniCat"))
}

/// 上次在菜单里选的。
pub fn saved_prefs() -> Prefs {
    folder().map_or_else(Prefs::default, |dir| Prefs::open(dir.join("settings.json")))
}

fn open_study(testing: bool) -> Option<Study> {
    let dir = if testing {
        std::env::temp_dir().join(format!("MoniCat-self-test-{}", std::process::id()))
    } else {
        folder()?
    };
    Study::open(dir, seed())
        .inspect_err(|err| eprintln!("{}: {err}", text().book_failed))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真的去 GitHub 查一次：`cargo test -- --ignored`。
    #[test]
    #[ignore = "需要网络"]
    fn github_answers_with_a_release_for_us() {
        let mut updates = Updates::new(RELEASE_FILE, download, None);
        updates.ask();
        let start = Instant::now();
        let answer = loop {
            if let Some(notice) = updates.update(Instant::now(), false) {
                break notice;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "太久了");
            std::thread::sleep(Duration::from_millis(20));
        };
        println!("{answer:?}");
        assert_ne!(answer, Notice::Failed);
    }
}
