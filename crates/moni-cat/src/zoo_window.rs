//! 动物园的小窗口：还没进房间时填房间码和名字，进了以后看成员和战绩。

use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

use crate::panel::{
    ACCENT, Align, BAD, BAR, Do, Event, Field, FieldKind, GOOD, Item, Look, MAIN, Panel, QUIET,
};
use moni_core::follow::Monitor;
use moni_core::geometry::{RectI32, scale_dip};
use moni_core::text::{Text, text};
use moni_core::zoo::level::title;
use moni_core::zoo::words::fill;
use moni_net::hub::{Board, Why};

const WIDTH: i32 = 420;
const MARGIN: i32 = 20;
const INNER: i32 = WIDTH - MARGIN * 2;

/// 房间里的一个人现在怎么样。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reach {
    Linked,
    Unreachable,
    Offline,
}

#[derive(Clone, Debug, Default)]
pub struct RoomView {
    pub name: String,
    /// 名字、级别、连没连上。自己不在里面。
    pub others: Vec<(String, u32, Option<Reach>)>,
    pub board: Option<Board>,
    /// 要说的一句话，比如连不上服务器。
    pub note: String,
}

#[derive(Clone, Debug)]
enum View {
    Join { note: String, busy: bool },
    Room(Box<RoomView>),
}

fn at(x: i32, y: i32, w: i32, h: i32) -> RectI32 {
    RectI32::new(x, y, x + w, y + h)
}

/// 加入窗口里两个文字框的位置。
struct Fields {
    code: RectI32,
    name: RectI32,
}

fn join_layout(note: &str, busy: bool, t: &Text) -> (Vec<Item>, Fields, i32) {
    let z = &t.zoo;
    let mut out = Vec::new();
    let mut y = BAR + 14;
    let field = |r: RectI32| Item {
        look: Look::Field,
        ..Item::text(r, "", 12, MAIN)
    };
    let inside = |r: RectI32| RectI32::new(r.left + 6, r.top + 6, r.right - 3, r.bottom - 4);
    let mut rects = Vec::new();
    for label in [z.code, z.name] {
        out.push(Item::text(at(MARGIN, y, 80, 30), label, 13, MAIN));
        let r = at(MARGIN + 86, y, INNER - 86, 30);
        out.push(field(r));
        rects.push(inside(r));
        y += 38;
    }
    out.push(Item::text(
        at(MARGIN + 86, y - 4, INNER - 86, 18),
        z.name_hint,
        12,
        QUIET,
    ));
    y += 24;
    let label = if busy { z.joining } else { z.go };
    let mut go = Item::button(at(MARGIN, y, INNER, 34), label, Look::Primary, Do::ZooJoin);
    if busy {
        (go.look, go.what) = (Look::Button, None);
    }
    out.push(go);
    y += 42;
    out.push(Item::wrapped(at(MARGIN, y, INNER, 38), note, 13, BAD));
    y += 42;
    out.push(Item::wrapped(at(MARGIN, y, INNER, 90), z.about, 12, QUIET));
    let fields = Fields {
        code: rects[0],
        name: rects[1],
    };
    (out, fields, y + 96)
}

fn room_layout(v: &RoomView, t: &Text) -> (Vec<Item>, i32) {
    let z = &t.zoo;
    let mut out = Vec::new();
    let mut y = BAR + 12;
    let line = |out: &mut Vec<Item>, y: &mut i32, text: String, size, color| {
        out.push(Item::text(at(MARGIN, *y, INNER, 22), text, size, color));
        *y += 24;
    };
    if !v.note.is_empty() {
        out.push(Item::wrapped(at(MARGIN, y, INNER, 36), &v.note, 13, BAD));
        y += 40;
    }
    if let Some(b) = &v.board {
        let level = fill(
            z.level,
            &[("n", &b.level.lv.to_string()), ("a", title(b.level.lv, t))],
        );
        let need = if b.level.need > 0 {
            format!("{level}　{} / {}", b.level.xp, b.level.need)
        } else {
            level
        };
        line(&mut out, &mut y, need, 15, ACCENT);
        let today = [
            ("a", &*b.today.xp.to_string()),
            ("b", &*b.today.cap.to_string()),
        ];
        line(&mut out, &mut y, fill(z.today, &today), 12, QUIET);
        let mine = b.pets.iter().find(|p| p.no == b.me);
        if let Some(p) = mine.filter(|p| p.games > 0) {
            let all = [("a", &*p.games.to_string()), ("b", &*p.wins.to_string())];
            let text = format!(
                "{}　{} {}　{} {}",
                fill(z.history, &all),
                z.kos,
                p.ko,
                z.out,
                p.out
            );
            line(&mut out, &mut y, text, 13, MAIN);
            if let Some(n) = p.nemesis {
                let who = name_of(b, n.no, t);
                let text = fill(z.nemesis, &[("a", &who), ("n", &n.n.to_string())]);
                line(&mut out, &mut y, text, 13, MAIN);
            }
        }
        for (label, week) in [(z.this_week, Some(&b.week)), (z.last_week, b.weeks.first())] {
            let Some(week) = week.filter(|w| !w.medals.is_empty()) else {
                continue;
            };
            y += 4;
            out.push(Item::text(at(MARGIN, y, INNER, 20), label, 13, MAIN).bold());
            y += 22;
            for (i, m) in week.medals.iter().enumerate() {
                let Some(k) = KEYS.iter().position(|k| *k == m.key) else {
                    continue;
                };
                let x = MARGIN + (i as i32 % 2) * (INNER / 2);
                let row = y + (i as i32 / 2) * 20;
                let text = format!("{}　{} {}", z.medals[k], name_of(b, m.no, t), m.value);
                out.push(Item::text(at(x, row, INNER / 2 - 6, 18), text, 12, MAIN));
            }
            y += (week.medals.len() as i32 + 1) / 2 * 20;
        }
        if mine.is_none_or(|p| p.games == 0) {
            line(&mut out, &mut y, z.nothing_yet.to_owned(), 13, QUIET);
        }
    }
    y += 10;
    members(&mut out, &mut y, v, t);
    (out, y + 8)
}

/// 房间里的别人。人多时两个一行、不写级别，小屏幕也放得下。
fn members(out: &mut Vec<Item>, y: &mut i32, v: &RoomView, t: &Text) {
    let z = &t.zoo;
    let others = &v.others[..v.others.len().min(19)];
    let columns = if others.len() > 8 { 2 } else { 1 };
    let wide = (INNER - 20 * (columns - 1)) / columns;
    for (i, (name, level, reach)) in others.iter().enumerate() {
        let (word, color) = match reach {
            Some(Reach::Linked) => (z.linked, GOOD),
            Some(Reach::Unreachable) => (z.unlinked, BAD),
            Some(Reach::Offline) => (z.offline, QUIET),
            None => ("…", QUIET),
        };
        let i = i as i32;
        let (x, row) = (MARGIN + i % columns * (wide + 20), *y + i / columns * 22);
        out.push(Item::text(at(x, row, 110, 20), name, 13, MAIN));
        if columns == 1 {
            let who = fill(
                z.level,
                &[("n", &level.to_string()), ("a", title(*level, t))],
            );
            out.push(Item::text(at(x + 150, row, 140, 20), who, 12, QUIET));
        }
        let state = Item::text(at(x + wide - 68, row, 68, 20), word, 12, color);
        out.push(state.aligned(Align::Right));
    }
    *y += (others.len() as i32 + columns - 1) / columns * 22;
}

/// 榜上奖牌的名字，次序同 `Words::medals`。
const KEYS: [&str; 6] = ["ko", "shot", "ram", "assist", "best", "taken"];

fn name_of(b: &Board, no: u32, t: &Text) -> String {
    match b.pets.iter().find(|p| p.no == no) {
        Some(p) if !p.left => p.name.clone(),
        _ => t.zoo.gone.to_owned(),
    }
}

/// 出错时说什么。
pub fn explain(why: Why, t: &Text) -> &'static str {
    let z = &t.zoo;
    match why {
        Why::BadCode => z.bad_code,
        Why::OldCode => z.old_code,
        Why::Full => z.full,
        Why::Kicked | Why::Forgotten => z.kicked,
        Why::Closed => z.closed,
        Why::BadName => z.bad_name,
        Why::Clock => z.clock,
        Why::Busy => z.busy,
        Why::Network => z.network,
        Why::Refused | Why::Strange => z.update,
    }
}

pub struct ZooWindow {
    // 文字框要先于窗口释放。
    code: Field,
    name: Field,
    panel: Panel,
    view: View,
}

impl ZooWindow {
    pub fn create() -> Result<Self, String> {
        let panel = Panel::create()?;
        Ok(Self {
            code: Field::create(&panel, FieldKind::Line)?,
            name: Field::create(&panel, FieldKind::Line)?,
            panel,
            view: View::Join {
                note: String::new(),
                busy: false,
            },
        })
    }

    pub fn is_open(&self) -> bool {
        self.panel.is_open()
    }

    pub fn has_focus(&self) -> bool {
        self.panel.has_focus()
    }

    /// 在这两个框里按回车就是加入。
    pub fn is_field(&self, hwnd: HWND) -> bool {
        self.code.is(hwnd) || self.name.is(hwnd)
    }

    pub fn close(&self) {
        self.panel.close();
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.panel.take_events()
    }

    fn high(&self) -> i32 {
        match &self.view {
            View::Join { note, busy } => join_layout(note, *busy, text()).2,
            View::Room(v) => room_layout(v, text()).1,
        }
    }

    fn open(&self, monitor: Monitor) {
        if !self.is_open() {
            let high = self.high();
            self.panel.resize((WIDTH, high));
            let r = monitor.work;
            let (w, h) = (scale_dip(WIDTH, monitor.dpi), scale_dip(high, monitor.dpi));
            let x = (r.left + r.right - w) / 2;
            let y = ((r.top + r.bottom - h) / 2).max(r.top);
            self.panel.open((x, y), monitor.dpi);
        }
        self.refresh();
    }

    pub fn open_join(&mut self, monitor: Monitor, code: &str, name: &str, note: &str) {
        self.view = View::Join {
            note: note.to_owned(),
            busy: false,
        };
        self.code.set(code);
        self.name.set(name);
        self.open(monitor);
    }

    pub fn open_room(&mut self, monitor: Monitor, v: RoomView) {
        self.view = View::Room(Box::new(v));
        self.open(monitor);
    }

    pub fn typed(&self) -> (String, String) {
        (self.code.get(), self.name.get())
    }

    pub fn join_state(&mut self, text: &str, waiting: bool) {
        if let View::Join { note, busy } = &mut self.view {
            text.clone_into(note);
            *busy = waiting;
        }
    }

    pub fn is_room(&self) -> bool {
        matches!(self.view, View::Room(_))
    }

    pub fn show_room(&mut self, v: RoomView) {
        self.view = View::Room(Box::new(v));
    }

    /// 每帧照现在的内容摆好。
    pub fn refresh(&self) {
        let (t, dpi) = (text(), self.panel.dpi());
        let px = |r: RectI32| {
            let s = |v| scale_dip(v, dpi);
            Some(RectI32::new(s(r.left), s(r.top), s(r.right), s(r.bottom)))
        };
        match &self.view {
            View::Join { note, busy } => {
                let (items, fields, high) = join_layout(note, *busy, t);
                self.panel.set_title(t.zoo.join_title);
                self.panel.resize((WIDTH, high));
                self.panel.set_items(items);
                self.code.place(&self.panel, px(fields.code));
                self.name.place(&self.panel, px(fields.name));
            }
            View::Room(v) => {
                let (items, high) = room_layout(v, t);
                self.panel.set_title(&format!("{} · {}", t.zoo.zoo, v.name));
                self.panel.resize((WIDTH, high));
                self.panel.set_items(items);
                self.code.place(&self.panel, None);
                self.name.place(&self.panel, None);
            }
        }
    }
}

/// 剪贴板里的文字。只在用户点了「加入房间」时才读，找里面的房间码。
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

#[cfg(test)]
mod tests {
    use super::*;
    use moni_core::text::Lang;
    use moni_net::hub::{Level, Medal, Nemesis, Pet, Today, Week};

    fn apart(items: &[Item], high: i32) {
        for (i, a) in items.iter().enumerate() {
            let r = a.rect;
            assert!(r.left >= MARGIN && r.right <= WIDTH - MARGIN && r.bottom <= high);
            for b in &items[i + 1..] {
                let b = b.rect;
                let clear = r.right <= b.left
                    || b.right <= r.left
                    || r.bottom <= b.top
                    || b.bottom <= r.top;
                assert!(clear, "{a:?} {b:?}");
            }
        }
    }

    /// 用系统字体真的排一遍：会换行的说明，在三种语言里都不会被切掉；一行的也放得下。
    #[test]
    fn every_sentence_fits_its_place() {
        use crate::menu::create_menu_font;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, DT_CALCRECT, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DeleteDC,
            DeleteObject, DrawTextW, HGDIOBJ, SelectObject,
        };
        let why = [
            Why::BadCode,
            Why::OldCode,
            Why::Full,
            Why::Kicked,
            Why::Closed,
            Why::BadName,
            Why::Clock,
            Why::Busy,
            Why::Network,
            Why::Strange,
        ];
        // SAFETY: 只量大小，用完就删。
        unsafe {
            let dc = CreateCompatibleDC(None);
            for lang in Lang::ALL {
                let t = lang.text();
                for note in why.map(|w| explain(w, t)) {
                    for i in join_layout(note, false, t).0 {
                        let (size, wrap) = match i.look {
                            Look::Text { size, wrap, .. } => (size, wrap),
                            Look::Primary => (13, false),
                            _ => continue,
                        };
                        let font = create_menu_font(lang, size, 96, false);
                        let old = SelectObject(dc, HGDIOBJ(font.0));
                        let mut r = RECT {
                            right: i.rect.right - i.rect.left,
                            ..Default::default()
                        };
                        let room = (r.right, i.rect.bottom - i.rect.top);
                        let mut wide: Vec<u16> = i.label.encode_utf16().collect();
                        let how = if wrap { DT_WORDBREAK } else { DT_SINGLELINE };
                        if !wide.is_empty() {
                            DrawTextW(dc, &mut wide, &mut r, how | DT_CALCRECT | DT_NOPREFIX);
                        }
                        SelectObject(dc, old);
                        let _ = DeleteObject(HGDIOBJ(font.0));
                        let label = &i.label;
                        assert!(
                            r.right <= room.0 && r.bottom <= room.1,
                            "{label} {r:?} {room:?}"
                        );
                    }
                }
            }
            let _ = DeleteDC(dc);
        }
    }

    #[test]
    fn nothing_overlaps_even_with_a_full_room() {
        let week = Week {
            from: 0,
            medals: KEYS
                .iter()
                .map(|k| Medal {
                    key: (*k).to_owned(),
                    no: 1,
                    value: 9,
                })
                .collect(),
        };
        let pet = Pet {
            no: 1,
            name: "阿明".into(),
            games: 3,
            nemesis: Some(Nemesis { no: 7, n: 2 }),
            ..Pet::default()
        };
        let v = RoomView {
            name: "研发部".into(),
            others: vec![("一二三四五六七八".into(), 30, Some(Reach::Unreachable)); 19],
            board: Some(Board {
                me: 1,
                level: Level {
                    lv: 4,
                    xp: 20,
                    need: 220,
                },
                today: Today { xp: 30, cap: 400 },
                week: week.clone(),
                weeks: vec![week],
                pets: vec![pet],
            }),
            note: "连不上".into(),
        };
        for lang in Lang::ALL {
            let t = lang.text();
            let (items, high) = room_layout(&v, t);
            apart(&items, high);
            // 1080p 放大到 150% 的屏幕只有 720 高，成员都要看得到。
            assert!(high <= 660, "{high}");
            let (items, fields, high) = join_layout("x", false, t);
            apart(&items, high);
            assert!(fields.name.bottom < high);
        }
        // 走了的人还在记录里，名字不显示。
        assert_eq!(
            name_of(v.board.as_ref().unwrap(), 7, Lang::Zh.text()),
            "已退出"
        );
    }
}
