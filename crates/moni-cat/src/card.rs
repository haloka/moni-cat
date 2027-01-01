//! 单词卡的窗口、剪贴板，以及在后台下载词库。抽哪张、存到哪里见 `moni_core::cards`。

use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

use crate::panel::{
    ACCENT, Align, BAD, BAR, Do, Event, Face, Field, FieldKind, GOOD, Item, Look, MAIN, Panel,
    QUIET, Reading, Spot, Style, measure,
};
use crate::web::download;
use moni_core::ai::{Settings, models_url};
use moni_core::cards::{Card, DICTIONARIES, Deck, Pile, Speech, Study};
use moni_core::follow::{Monitor, Zone};
use moni_core::geometry::{RectI32, scale_dip};
use moni_core::sound::{Auto, times_label};
use moni_core::text::{Text, text};

const WIDTH: i32 = 340;
const MARGIN: i32 = 20;
/// 单词两边的按钮多宽。
const SIDE: i32 = 52;
/// 单词能占多宽，两边留给按钮。
const WORD: i32 = WIDTH - 2 * (MARGIN + SIDE);
/// 卡片正面到哪里为止，下面是对话。
const FACE: i32 = BAR + 296;
/// 对话最高、最矮；屏幕小就矮一点。
const CHAT: (i32, i32) = (300, 170);
/// 最下面的“AI 讲解方式”：标题，以及展开时多的一块。
const TITLE: i32 = 34;
const MODE: i32 = 142;
const PICK: (i32, i32) = (140, 28);

/// 卡片上现在显示什么。每帧照着它重新排一遍，没变就不重画。
#[derive(Clone, Debug, Default)]
struct View {
    /// 有卡片可看，不是空的词库。
    full: bool,
    book: bool,
    speech: Option<Speech>,
    word: String,
    reading: String,
    example: String,
    note: String,
    links: Vec<String>,
    /// 单词那块滑开多远、离算数多远，以及盖上的大字。
    slide: (f64, f64, String),
    times: String,
    can_stop: bool,
    auto: String,
    auto_on: bool,
    selected: bool,
    bound: bool,
    style: usize,
    folded: bool,
    chatting: bool,
    busy: bool,
    talk: String,
    spots: Vec<Spot>,
    /// 对话多高。
    chat_high: i32,
}

/// 文字框摆在哪里，藏起来时为空。
#[derive(Debug, Default)]
struct Spots {
    talk: Option<RectI32>,
    question: Option<RectI32>,
}

/// 排好卡片，返回要画的东西、文字框的位置和总高。纯计算。
fn layout(v: &View, t: &Text, hover: Option<Do>) -> (Vec<Item>, Spots, i32) {
    let at = |x: i32, y: i32, w: i32, h: i32| RectI32::new(x, BAR + y, x + w, BAR + y + h);
    let inner = WIDTH - MARGIN * 2;
    let mut out = Vec::new();

    // 单词左边是念几遍，右边是播放，跟着单词一起滑。
    let x = v.slide.0.round() as i32;
    if v.full {
        let look = Look::Button;
        let times = at(MARGIN - 6 + x, 44, SIDE, 28);
        out.push(Item::button(times, &v.times, look, Do::Times));
        let speak = at(WIDTH - MARGIN + 6 - SIDE + x, 44, SIDE, 28);
        let mut speak = Item::button(speak, "", Look::Play(v.can_stop), Do::Speak);
        speak.color = ACCENT;
        out.push(speak);
    }
    // 停在按钮上时，这行说明它是做什么的。
    let tip = match hover {
        Some(Do::Times) => t.play_times,
        Some(Do::Speak) if v.can_stop => t.card_stop,
        Some(Do::Speak) if v.selected => t.play_selected,
        Some(Do::Speak) => t.card_speak,
        _ => &v.note,
    };
    let note = at(MARGIN + x, 176, inner, 18);
    out.push(Item::text(note, tip, 12, QUIET).aligned(Align::Center));

    if v.slide.1 != 0.0 {
        // 滑的时候盖上大字，越远越清楚。
        let color = if v.slide.1 > 0.0 { GOOD } else { BAD };
        let color = QUIET.mix(color, v.slide.1.abs() as f32);
        let stamp = Item::text(at(MARGIN, 4, inner, 30), &v.slide.2, 20, color);
        out.push(stamp.aligned(Align::Center).bold());
    } else if v.book && v.full {
        let color = if v.auto_on { ACCENT } else { QUIET };
        let auto = Item::link(at(WIDTH - 170, 8, 160, 22), &v.auto, color, Do::Auto);
        out.push(auto.aligned(Align::Right));
    }

    if v.full {
        // 箭头提示往哪边滑，也能点；单词本里往哪边滑都是下一张。
        let row = |x, w| at(x, 198, w, 24);
        let (skip, hint) = if v.book {
            (format!("× {}", t.card_remove), t.swipe_next)
        } else {
            (format!("← {}", t.card_skip), t.swipe_hint)
        };
        out.push(Item::link(row(MARGIN, 80), skip, BAD, Do::Skip).bold());
        if v.book {
            let hint = Item::text(row(MARGIN + 80, inner - 80), hint, 12, QUIET);
            out.push(hint.aligned(Align::Right));
        } else {
            let hint = Item::text(row(MARGIN + 80, inner - 160), hint, 12, QUIET);
            out.push(hint.aligned(Align::Center));
            let keep = format!("{} →", t.card_keep);
            let keep = Item::link(row(WIDTH - MARGIN - 80, 80), keep, GOOD, Do::Keep);
            out.push(keep.aligned(Align::Right).bold());
        }
        // 字典链接紧挨在 AI 按钮上面。
        let wide = inner / DICTIONARIES as i32;
        for (i, name) in v.links.iter().enumerate() {
            let rect = at(MARGIN + i as i32 * wide, 226, wide, 22);
            let link = Item::link(rect, format!("{name} ↗"), ACCENT, Do::Dictionary(i));
            out.push(link.aligned(Align::Center));
        }
        let first = if v.bound { "" } else { t.ai_bind_first };
        let label = format!("{}{first}", t.ai_explain);
        let look = if v.busy { Look::Button } else { Look::Primary };
        out.push(Item::button(
            at(MARGIN, 252, inner, 32),
            label,
            look,
            Do::Explain,
        ));
    }

    let mut y = FACE;
    let mut spots = Spots::default();
    if v.chatting {
        let below = |x, dy, w, h| RectI32::new(x, y + dy, x + w, y + dy + h);
        let frame = |r: RectI32| RectI32::new(r.left + 6, r.top + 5, r.right - 3, r.bottom - 4);
        let talk = below(MARGIN, 0, inner, v.chat_high - 64);
        let hint = below(MARGIN, v.chat_high - 60, inner, 18);
        let ask = below(MARGIN, v.chat_high - 40, inner - 84, 28);
        let send = below(WIDTH - MARGIN - 78, v.chat_high - 40, 78, 28);
        for r in [talk, ask] {
            out.push(Item {
                look: Look::Field,
                ..Item::text(r, "", 12, MAIN)
            });
        }
        out.push(Item::text(hint, t.ai_hint, 12, QUIET));
        let mut send = Item::button(send, t.ai_ask, Look::Button, Do::Ask);
        if v.busy {
            send.color = QUIET;
        }
        out.push(send);
        spots.talk = Some(frame(talk));
        spots.question = Some(frame(ask));
        y += v.chat_high;
    }

    let names = styles(t);
    let mark = if v.folded { "+" } else { "–" };
    let name = names.get(v.style).map_or("", String::as_str);
    let label = format!("{mark} {}：{name}", t.ai_mode);
    let title = RectI32::new(MARGIN, y + 4, WIDTH - MARGIN, y + 28);
    out.push(Item::link(title, label, QUIET, Do::Fold).bold());
    y += TITLE;
    if !v.folded {
        let hint = RectI32::new(MARGIN, y - 4, WIDTH - MARGIN, y + 14);
        out.push(Item::text(hint, t.ai_mode_hint, 12, QUIET));
        out.extend(style_pills(&names, v.style, (MARGIN, y + 20), inner));
        let more = RectI32::new(MARGIN, y + 98, WIDTH - MARGIN, y + 126);
        let label = format!("{}…", t.ai_settings);
        out.push(Item::button(more, label, Look::Button, Do::Settings));
        y += MODE;
    }
    (out, spots, y)
}

/// 讲法的名字，最后一个是自己写的。
pub fn styles(t: &Text) -> Vec<String> {
    let names = t.ai_styles.iter().map(|s| s.0);
    names.chain([t.ai_custom]).map(str::to_owned).collect()
}

/// 一行三个地排好讲法。
pub fn style_pills(names: &[String], chosen: usize, at: (i32, i32), wide: i32) -> Vec<Item> {
    let w = (wide - 12) / 3;
    let pill = |(i, name): (usize, &String)| {
        let (x, y) = (at.0 + (w + 6) * (i % 3) as i32, at.1 + 36 * (i / 3) as i32);
        let rect = RectI32::new(x, y, x + w, y + 30);
        Item::button(rect, name, Look::Pill(i == chosen), Do::Style(i))
    };
    names.iter().enumerate().map(pill).collect()
}

pub struct CardWindow {
    // 文字框要先于窗口释放。
    word: Reading,
    reading: Reading,
    example: Reading,
    talk: Reading,
    question: Field,
    panel: Panel,
    view: View,
    /// 屏幕能用的高度（DIP）。
    room: i32,
}

impl CardWindow {
    pub fn create() -> Result<Self, String> {
        let panel = Panel::create()?;
        let line = || Reading::create(&panel, false);
        Ok(Self {
            word: line()?,
            reading: line()?,
            example: line()?,
            talk: Reading::create(&panel, true)?,
            question: Field::create(&panel, FieldKind::Line)?,
            view: View {
                folded: true,
                chat_high: CHAT.0,
                ..View::default()
            },
            panel,
            room: 1000,
        })
    }

    pub fn is_open(&self) -> bool {
        self.panel.is_open()
    }

    pub fn close(&self) {
        self.panel.close();
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.panel.take_events()
    }

    /// 键盘正在卡片里用。
    pub fn has_focus(&self) -> bool {
        self.panel.has_focus()
    }

    pub fn is_question(&self, hwnd: HWND) -> bool {
        self.question.is(hwnd)
    }

    /// 打开在角色头顶，放不下就挪进屏幕；已经开着就留在原地。
    pub fn open(&mut self, pet: (f64, f64), size: f64, monitor: Monitor) {
        if self.is_open() {
            return;
        }
        let work = monitor.work;
        let scale = monitor.scale();
        self.room = (f64::from(work.bottom - work.top) / scale) as i32;
        let high = layout(&self.view, text(), None).2;
        self.panel.resize((WIDTH, high));
        let card = (f64::from(WIDTH) * scale, f64::from(high) * scale);
        let at = place(pet, size * scale, card, work);
        self.panel.open((at.0 as i32, at.1 as i32), monitor.dpi);
        self.refresh();
    }

    /// 照 `view` 摆好每样东西。每帧叫一次。
    pub fn refresh(&self) {
        let v = &self.view;
        let dpi = self.panel.dpi();
        let (items, spots, high) = layout(v, text(), self.panel.hover());
        self.panel.resize((WIDTH, high));
        self.panel.set_items(items);

        // 文字框只有字那么宽，旁边的空白处就能按着滑。
        let face = match v.speech {
            Some(Speech::Ja) => Face::Ja,
            Some(Speech::En) => Face::En,
            None => Face::Ui,
        };
        let lines: [(&Reading, &str, Style, i32, i32, i32); 3] = [
            (&self.word, &v.word, word_style(v, face), WORD, 36, 48),
            (&self.reading, &v.reading, (face, 15, false), 300, 86, 24),
            (&self.example, &v.example, (face, 16, false), 300, 114, 58),
        ];
        let slide = scale_dip(1000, dpi) as f64 / 1000.0 * v.slide.0;
        for (i, (line, words, style, room, top, high)) in lines.into_iter().enumerate() {
            let color = if i == 1 { QUIET } else { MAIN };
            line.set(&self.panel, words, style, color, &[]);
            let room = scale_dip(room, dpi);
            let (wide, tall) = measure(words, style, dpi);
            let wide = (wide + scale_dip(6, dpi)).min(room);
            let high = scale_dip(high, dpi);
            // 单词上下居中，其余从上往下排。
            let down = if i == 0 { (high - tall).max(0) / 2 } else { 0 };
            let left = (scale_dip(WIDTH, dpi) - wide) / 2 + slide.round() as i32;
            let top = scale_dip(BAR + top, dpi) + down;
            let rect = RectI32::new(left, top, left + wide, top + high - down);
            line.place((!words.is_empty()).then_some(rect));
        }
        let px = |r: RectI32| {
            let s = |v| scale_dip(v, dpi);
            RectI32::new(s(r.left), s(r.top), s(r.right), s(r.bottom))
        };
        self.talk
            .set(&self.panel, &v.talk, (Face::Ui, 13, false), MAIN, &v.spots);
        self.talk.place(spots.talk.map(px));
        self.question.place(&self.panel, spots.question.map(px));
    }

    /// 照 AI 的设置写好按钮和最下面那一栏。
    pub fn show_ai(&mut self, s: &Settings) {
        self.view.bound = s.is_bound();
        self.view.style = s.style;
        self.view.folded = s.folded;
    }

    /// 打开对话并写上内容，最后一行是正在想或者出错的原因。
    pub fn chat(&mut self, talk: &str, spots: Vec<Spot>, last: &str, busy: bool) {
        let gap = if talk.is_empty() || last.is_empty() {
            ""
        } else {
            "\n\n"
        };
        let v = &mut self.view;
        v.talk = format!("{talk}{gap}{last}");
        v.spots = spots;
        v.busy = busy;
        v.chatting = true;
        let rest = FACE + TITLE + if v.folded { 0 } else { MODE };
        v.chat_high = (self.room - rest).clamp(CHAT.1, CHAT.0);
        self.refresh();
        // 追问时翻到最新的；第一次的解释从头看。
        if talk.contains(text().ai_you) || talk.is_empty() {
            self.talk.show_end();
        }
    }

    /// 自动播放的按钮。开着时写明每张几遍；`held` 是暂停着。
    pub fn show_auto(&mut self, auto: &Auto, held: bool) {
        let t = text();
        let all = times_label(auto.times());
        let v = &mut self.view;
        v.auto_on = auto.is_on();
        v.auto = if auto.is_on() {
            let mark = if held { "| |" } else { "⟳" };
            format!("{mark} {} ×{all}", t.auto_on)
        } else {
            t.auto_off.to_owned()
        };
        // 正在念时写第几遍。
        v.times = match auto.round() {
            Some(n) => format!("{n}/{all}"),
            None => format!("×{all}"),
        };
        v.can_stop = auto.can_stop();
    }

    pub fn is_chatting(&self) -> bool {
        self.view.chatting
    }

    /// 卡片占着哪一块，角色不能进来。
    pub fn zone(&self) -> Option<Zone> {
        self.is_open().then(|| {
            let r = self.panel.frame();
            Zone {
                left: f64::from(r.left),
                top: f64::from(r.top),
                right: f64::from(r.right),
                bottom: f64::from(r.bottom),
            }
        })
    }

    fn readings(&self) -> [&Reading; 4] {
        [&self.word, &self.reading, &self.example, &self.talk]
    }

    fn selecting(&self) -> Option<(&Reading, usize, usize)> {
        let found = |r: &'_ Reading| r.is_shown().then(|| r.selection()).flatten();
        self.readings()
            .into_iter()
            .find_map(|r| found(r).map(|(from, to)| (r, from, to)))
    }

    /// 圈选的地方的全文，以及圈了哪一段。卡片上的字和下面的解释都算。
    pub fn selection(&self) -> Option<(String, usize, usize)> {
        self.selecting().map(|(r, from, to)| (r.text(), from, to))
    }

    /// 圈了字就在旁边浮出按钮，没圈就收起来。每帧叫一次；还按着鼠标圈的时候先不出来。
    pub fn float_pick(&mut self, dragging: bool) {
        let found = self.selecting();
        let selected = found.is_some();
        if !dragging || !selected {
            let label = format!("＋ {}", text().pick_word);
            let at = found.and_then(|(r, from, to)| {
                let (start, end) = (r.spot(from)?, r.spot(to)?);
                Some(self.beside(start, end))
            });
            self.panel.float_chip(at, PICK, &label);
        }
        self.view.selected = selected;
    }

    /// 按钮放在圈的字上面；上面放不下就放下面，不盖住圈的字。
    fn beside(&self, start: (i32, i32), end: (i32, i32)) -> (i32, i32) {
        let px = |v| scale_dip(v, self.panel.dpi());
        // 圈了好几行就对着第一行。
        let right = if end.1 == start.1 { end.0 } else { px(WIDTH) };
        let limit = px(WIDTH - PICK.0 - 4);
        let x = ((start.0 + right - px(PICK.0)) / 2).clamp(px(4), limit);
        let above = start.1 - px(PICK.1 + 2);
        if above >= px(BAR) {
            (x, above)
        } else {
            (x, end.1 + px(44))
        }
    }

    /// 自检用：旁边浮出了“加入单词本”。
    pub fn offers_pick(&self) -> bool {
        self.panel.has_chip()
    }

    /// 自检用：像用户那样圈选卡片上的单词。
    pub fn select_word(&self) {
        self.word.select(0, -1);
    }

    pub fn deselect(&self) {
        for r in self.readings() {
            r.select(0, 0);
        }
    }

    pub fn question(&self) -> String {
        self.question.get()
    }

    pub fn set_question(&self, text: &str) {
        self.question.set(text);
    }

    pub fn hwnd(&self) -> HWND {
        self.panel.hwnd()
    }

    /// 单词那块滑开了多远。
    pub fn slid(&self) -> f64 {
        self.view.slide.0
    }

    /// 把单词那块滑到 `x`，盖上 `stamp`，往右是绿的，往左是红的。窗口不动。
    pub fn slide(&mut self, x: f64, lean: f64, stamp: String) {
        self.view.slide = (x, lean, stamp);
    }

    /// 换成正在看的那张；`note` 是下面那行小字。
    pub fn show(&mut self, study: &Study, note: &str) {
        let t = text();
        self.deselect();
        self.set_question("");
        let book = study.pile() == Pile::Book;
        let title = if book {
            format!("{} · {}", t.word_book, study.saved())
        } else {
            let index = Deck::ALL.iter().position(|d| *d == study.deck());
            t.deck_names[index.unwrap_or_default()].to_owned()
        };
        self.panel.set_title(&title);
        let v = &mut self.view;
        v.chatting = false;
        v.busy = false;
        v.talk.clear();
        v.spots.clear();
        v.book = book;
        v.full = study.current().is_some();
        v.links.clear();
        if let Some((speech, card)) = study.current() {
            v.speech = Some(*speech);
            v.word.clone_from(&card.word);
            v.reading.clone_from(&card.reading);
            v.example = if card.example.is_empty() {
                t.no_example.to_owned()
            } else {
                card.example.clone()
            };
            let names = card.dictionaries(*speech).map(|(name, _)| name.to_owned());
            v.links.extend(names);
        } else {
            v.speech = None;
            v.word.clear();
            v.reading.clear();
            v.example = if book { t.book_empty } else { t.deck_done }.to_owned();
        }
        self.tell(note);
    }

    pub fn tell(&mut self, note: &str) {
        note.clone_into(&mut self.view.note);
    }
}

/// 字多就缩小，长单词也放得进一行。
fn word_style(v: &View, face: Face) -> Style {
    let count = v.word.chars().count().max(1) as f64;
    let each = if v.speech == Some(Speech::En) {
        0.62
    } else {
        1.05
    };
    let size = (f64::from(WORD - 6) / (count * each)).min(34.0);
    (face, size as i32, true)
}

/// 卡片左上角：角色头顶正中，上面放不下就放旁边，不出屏幕。
fn place(pet: (f64, f64), size: f64, card: (f64, f64), work: RectI32) -> (f64, f64) {
    let gap = 12.0;
    let (left, top) = (f64::from(work.left), f64::from(work.top));
    let (right, bottom) = (f64::from(work.right), f64::from(work.bottom));
    let above = pet.1 - size * 0.5 - gap - card.1;
    let (x, y) = if above >= top {
        (pet.0 - card.0 * 0.5, above)
    } else {
        let beside = pet.0 + size * 0.5 + gap;
        let x = if beside + card.0 <= right {
            beside
        } else {
            pet.0 - size * 0.5 - gap - card.0
        };
        (x, pet.1 - card.1 * 0.5)
    };
    (
        x.min(right - card.0).max(left),
        y.min(bottom - card.1).max(top),
    )
}

/// 剪贴板里的文字。只在用户点了“加入复制的单词”时才读。
pub fn copied(owner: HWND) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    // SAFETY: 打开和关闭成对；数据在关闭之前有效，长度照系统给的算。
    unsafe {
        IsClipboardFormatAvailable(CF_UNICODETEXT).ok()?;
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|data| {
            let data = HGLOBAL(data.0);
            let start = GlobalLock(data).cast::<u16>();
            if start.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(start, GlobalSize(data) / 2);
            let text = units.split(|c| *c == 0).next().unwrap_or_default();
            let text = String::from_utf16_lossy(text);
            let _ = GlobalUnlock(data);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

/// 会从线上更新的东西。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Online {
    Deck(Deck),
    /// AI 的模型表。
    Models,
}

/// 在后台下载词库，下好了在主循环里收。
pub struct Downloads {
    send: Sender<(Online, Option<String>)>,
    receive: Receiver<(Online, Option<String>)>,
    /// 这次运行已经试过的，失败了也不反复打扰网络。
    tried: Vec<Online>,
}

impl Default for Downloads {
    fn default() -> Self {
        let (send, receive) = channel();
        Self {
            send,
            receive,
            tried: Vec::new(),
        }
    }
}

impl Downloads {
    pub fn start(&mut self, what: Online) {
        if self.tried.contains(&what) {
            return;
        }
        self.tried.push(what);
        let send = self.send.clone();
        std::thread::spawn(move || {
            let url = match what {
                Online::Deck(deck) => deck.url(),
                Online::Models => models_url(),
            };
            let text = download(&url).and_then(|data| String::from_utf8(data).ok());
            // 程序正在退出时没人收，不要紧。
            let _ = send.send((what, text));
        });
    }

    pub fn finished(&self) -> Option<(Online, String)> {
        self.receive
            .try_iter()
            .find_map(|(what, text)| Some((what, text?)))
    }
}

/// 第几个字典的网址。
pub fn dictionary(speech: Speech, card: &Card, index: usize) -> Option<String> {
    let all = card.dictionaries(speech);
    all.get(index).map(|(_, url)| url.clone())
}

#[cfg(test)]
mod tests {
    use moni_core::text::Lang;

    use super::*;
    use crate::panel::hit;

    fn view(book: bool) -> View {
        View {
            full: true,
            book,
            links: vec!["Jisho".to_owned(), "Weblio".to_owned(), "Goo".to_owned()],
            chatting: true,
            chat_high: CHAT.0,
            note: "x".to_owned(),
            ..View::default()
        }
    }

    #[test]
    fn everything_stays_inside_and_no_buttons_overlap() {
        for lang in Lang::ALL {
            for book in [false, true] {
                let (items, spots, high) = layout(&view(book), lang.text(), None);
                let buttons: Vec<_> = items.iter().filter(|i| i.what.is_some()).collect();
                assert!(buttons.len() >= 13, "{}", buttons.len());
                for i in &items {
                    let r = i.rect;
                    assert!(r.left >= 0 && r.right <= WIDTH, "{i:?}");
                    assert!(r.top >= BAR && r.bottom <= high, "{i:?}");
                }
                for b in &buttons {
                    let r = b.rect;
                    let middle = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    assert_eq!(hit(&items, middle), b.what);
                    let over = |a: RectI32, b: RectI32| {
                        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
                    };
                    let others = buttons.iter().filter(|o| o.what != b.what);
                    assert_eq!(others.filter(|o| over(o.rect, r)).count(), 0, "{b:?}");
                    for s in [spots.talk, spots.question].into_iter().flatten() {
                        assert!(!over(s, r), "{b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_label_fits_in_every_language() {
        for lang in Lang::ALL {
            // 字体照界面语言选，这里逐个换过去量。
            text::set(lang);
            for book in [false, true] {
                let mut v = view(book);
                (v.auto, v.times) = (lang.text().auto_off.to_owned(), "3/∞".to_owned());
                for style in 0..=moni_core::ai::STYLES {
                    v.style = style;
                    let (items, _, _) = layout(&v, lang.text(), None);
                    for i in items {
                        let bold = matches!(
                            i.look,
                            Look::Pill(true) | Look::Primary | Look::Text { bold: true, .. }
                        );
                        let size = match i.look {
                            Look::Text { size, .. } => size,
                            _ => 13,
                        };
                        let (wide, _) = measure(&i.label, (Face::Ui, size, bold), 96);
                        let room = i.rect.right - i.rect.left;
                        assert!(wide <= room, "{lang:?} {}: {wide} / {room}", i.label);
                    }
                }
            }
        }
    }

    mod text {
        pub fn set(lang: moni_core::text::Lang) {
            moni_core::text::set_lang(lang);
        }
    }

    #[test]
    fn the_card_opens_above_the_pet_and_inside_the_screen() {
        let work = RectI32::new(-1920, 0, 0, 1040);
        let card = (340.0, 362.0);
        assert_eq!(place((-900.0, 900.0), 80.0, card, work), (-1070.0, 486.0));
        for pet in [(-1900.0, 60.0), (-20.0, 60.0), (-20.0, 1000.0)] {
            let (x, y) = place(pet, 80.0, card, work);
            assert!((-1920.0..=-340.0).contains(&x) && (0.0..=678.0).contains(&y));
        }
    }
}
