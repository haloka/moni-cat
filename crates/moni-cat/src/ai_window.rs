//! AI 设置窗口：选服务和模型、绑定 token、选讲解方式；以及在后台发问。

use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::HWND;

use crate::card::{style_pills, styles};
use crate::panel::{Align, BAR, Do, Event, Field, FieldKind, Item, Look, MAIN, Panel, QUIET};
use crate::web::{fetch, save_key, saved_key};
use moni_core::ai::{Link, Provider, STYLES, Settings, Trouble, Turn, cited, reply, request};
use moni_core::follow::Monitor;
use moni_core::geometry::{RectI32, scale_dip};
use moni_core::text::{Lang, Text, text};

/// 一次提问。
pub struct Job {
    pub provider: Provider,
    pub model: String,
    pub system: String,
    pub turns: Vec<Turn>,
    /// 正在测试的 token，能用就存起来；为空就用存着的。
    pub new_key: Option<String>,
    /// 要不要让它上网搜。
    pub search: bool,
}

type Answer = (u64, Result<(String, Vec<Link>), Trouble>);

/// 在后台发问，答案在主循环里收。
pub struct Line {
    send: Sender<Answer>,
    receive: Receiver<Answer>,
    count: u64,
}

impl Default for Line {
    fn default() -> Self {
        let (send, receive) = channel();
        Self {
            send,
            receive,
            count: 0,
        }
    }
}

impl Line {
    /// 返回这次提问的编号，答案带着同一个。
    pub fn ask(&mut self, job: Job) -> u64 {
        self.count += 1;
        let (id, send) = (self.count, self.send.clone());
        std::thread::spawn(move || {
            // 程序正在退出时没人收，不要紧。
            let _ = send.send((id, answer(&job)));
        });
        id
    }

    pub fn answered(&self) -> Option<Answer> {
        self.receive.try_recv().ok()
    }
}

fn answer(job: &Job) -> Result<(String, Vec<Link>), Trouble> {
    let account = job.provider.code();
    let key = match &job.new_key {
        Some(key) => key.clone(),
        None => saved_key(account).ok_or(Trouble::NoKey)?,
    };
    let r = request(
        job.provider,
        &job.model,
        &key,
        &job.system,
        &job.turns,
        job.search,
    );
    let mut headers = r.headers;
    headers.push(("Content-Type", "application/json".to_owned()));
    let (status, body) = fetch(&r.url, &headers, Some(&r.body)).ok_or(Trouble::Network)?;
    let body = String::from_utf8_lossy(&body);
    let got = if job.search {
        cited(job.provider, status, &body)?
    } else {
        (reply(job.provider, status, &body)?, Vec::new())
    };
    if job.new_key.is_some() {
        save_key(account, &key).map_err(Trouble::Other)?;
    }
    Ok(got)
}

const WIDTH: i32 = 440;
const MARGIN: i32 = 20;
const INNER: i32 = WIDTH - MARGIN * 2;

#[derive(Debug, Default)]
struct View {
    provider: usize,
    models: Vec<String>,
    model: usize,
    bound: bool,
    note: String,
    testing: bool,
    style: usize,
}

struct Fields {
    key: RectI32,
    prompt: RectI32,
}

fn layout(v: &View, t: &Text) -> (Vec<Item>, Fields, i32) {
    let mut out = Vec::new();
    let mut y = BAR + 12;
    let at = |x: i32, y: i32, w: i32, h: i32| RectI32::new(x, y, x + w, y + h);
    let field = |r: RectI32| Item {
        look: Look::Field,
        ..Item::text(r, "", 12, MAIN)
    };
    let inside = |r: RectI32| RectI32::new(r.left + 6, r.top + 6, r.right - 3, r.bottom - 4);

    let half = (INNER - 6) / 2;
    for (i, p) in Provider::ALL.iter().enumerate() {
        let rect = at(MARGIN + (half + 6) * i as i32, y, half, 30);
        let look = Look::Pill(i == v.provider);
        out.push(Item::button(rect, p.label(), look, Do::Provider(i)));
    }
    y += 38;
    for (i, name) in v.models.iter().enumerate() {
        let look = Look::Pill(i == v.model);
        out.push(Item::button(
            at(MARGIN, y, INNER, 28),
            name,
            look,
            Do::Model(i),
        ));
        y += 32;
    }
    y += 6;
    out.push(Item::wrapped(
        at(MARGIN, y, INNER, 60),
        t.ai_steps,
        13,
        MAIN,
    ));
    y += 64;
    let page = Item::button(
        at(MARGIN, y, 170, 28),
        t.ai_open_page,
        Look::Button,
        Do::Page,
    );
    out.push(page);
    y += 38;
    let key = at(MARGIN, y, INNER - 146, 30);
    out.push(field(key));
    let side = |y| at(WIDTH - MARGIN - 138, y, 138, 30);
    let mut test = Item::button(side(y), t.ai_test, Look::Primary, Do::Test);
    if v.testing {
        (test.look, test.what) = (Look::Button, None);
    }
    out.push(test);
    y += 38;
    out.push(Item::wrapped(
        at(MARGIN, y, INNER - 146, 36),
        &v.note,
        12,
        MAIN,
    ));
    if v.bound {
        out.push(Item::button(side(y), t.ai_forget, Look::Button, Do::Forget));
    }
    y += 42;
    let privacy = match Provider::ALL[v.provider.min(1)] {
        Provider::Google => t.ai_privacy_google,
        Provider::OpenAi => t.ai_privacy_openai,
    };
    out.push(Item::wrapped(at(MARGIN, y, INNER, 66), privacy, 12, QUIET));
    y += 72;
    let label = Item::text(at(MARGIN, y, INNER, 20), t.ai_style, 13, MAIN);
    out.push(label.aligned(Align::Left).bold());
    y += 24;
    out.extend(style_pills(&styles(t), v.style, (MARGIN, y), INNER));
    y += 74;
    let prompt = at(MARGIN, y, INNER, 104);
    out.push(field(prompt));
    let fields = Fields {
        key: inside(key),
        prompt: inside(prompt),
    };
    (out, fields, y + 104 + 14)
}

pub struct AiWindow {
    // 文字框要先于窗口释放。
    key: Field,
    prompt: Field,
    panel: Panel,
    view: View,
}

impl AiWindow {
    pub fn create() -> Result<Self, String> {
        let panel = Panel::create()?;
        Ok(Self {
            key: Field::create(&panel, FieldKind::Secret)?,
            prompt: Field::create(&panel, FieldKind::Lines)?,
            panel,
            view: View::default(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.panel.is_open()
    }

    pub fn hwnd(&self) -> HWND {
        self.panel.hwnd()
    }

    pub fn has_focus(&self) -> bool {
        self.panel.has_focus()
    }

    pub fn is_key(&self, hwnd: HWND) -> bool {
        self.key.is(hwnd)
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.panel.take_events()
    }

    pub fn close(&self) {
        self.panel.close();
    }

    /// 打开在这块屏幕正中。
    pub fn open(&mut self, monitor: Monitor) {
        if !self.is_open() {
            let high = layout(&self.view, text()).2;
            self.panel.resize((WIDTH, high));
            let r = monitor.work;
            let (w, h) = (scale_dip(WIDTH, monitor.dpi), scale_dip(high, monitor.dpi));
            let x = (r.left + r.right - w) / 2;
            let y = ((r.top + r.bottom - h) / 2).max(r.top);
            self.panel.open((x, y), monitor.dpi);
        }
        self.refresh();
    }

    /// 照 `view` 摆好每样东西。每帧叫一次。
    pub fn refresh(&self) {
        let dpi = self.panel.dpi();
        let (items, fields, high) = layout(&self.view, text());
        self.panel.resize((WIDTH, high));
        self.panel.set_items(items);
        let px = |r: RectI32| {
            let s = |v| scale_dip(v, dpi);
            Some(RectI32::new(s(r.left), s(r.top), s(r.right), s(r.bottom)))
        };
        self.key.place(&self.panel, px(fields.key));
        self.prompt.place(&self.panel, px(fields.prompt));
    }

    /// 照现在的设置填好每一栏。`note` 是绑定状态那一行，空的就写绑没绑定。
    pub fn show(&mut self, s: &Settings, models: &str, note: &str) {
        let t = text();
        self.panel.set_title(t.ai_settings);
        let list = s.provider.models(models);
        let chosen = s.model(models);
        let v = &mut self.view;
        v.provider = s.provider as usize;
        let index = list.iter().position(|m| Some(&m.id) == chosen.as_ref());
        v.model = index.unwrap_or(0);
        v.models = list
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let mark = if i == 0 { t.ai_default } else { "" };
                format!("{}{mark}", m.name)
            })
            .collect();
        v.bound = s.is_bound();
        let bound = if v.bound { t.ai_bound } else { t.ai_unbound };
        v.note = if note.is_empty() { bound } else { note }.to_owned();
        v.style = s.style;
        let own = s.style == STYLES;
        let shown = if own && s.custom.is_empty() {
            t.ai_custom_hint
        } else {
            s.prompt(t)
        };
        // 正在写的内容没变就别动它，光标会跳回开头。
        if self.prompt.get() != shown.trim() {
            self.prompt.set(shown);
        }
        self.prompt.set_read_only(!own);
    }

    pub fn tell(&mut self, note: &str) {
        note.clone_into(&mut self.view.note);
    }

    pub fn can_test(&mut self, on: bool) {
        self.view.testing = !on;
        self.key.enable(on);
    }

    pub fn key(&self) -> String {
        self.key.get()
    }

    pub fn clear_key(&self) {
        self.key.set("");
    }

    /// 用户自己写的内容；没选“自己编辑”，或者还是那句提示时为空。
    pub fn take_edit(&self) -> Option<String> {
        if self.view.style != STYLES {
            return None;
        }
        let written = self.prompt.get();
        let hint = Lang::ALL.iter().any(|l| l.text().ai_custom_hint == written);
        (!hint).then_some(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_do_not_overlap_and_the_window_fits_a_small_screen() {
        for lang in Lang::ALL {
            let v = View {
                models: vec!["m".to_owned(); 3],
                bound: true,
                ..View::default()
            };
            let (items, fields, high) = layout(&v, lang.text());
            assert!(high <= 720, "{high}");
            assert!(fields.prompt.bottom < high && fields.key.right < WIDTH);
            for (i, a) in items.iter().enumerate() {
                let r = a.rect;
                assert!(r.left >= MARGIN && r.right <= WIDTH - MARGIN && r.bottom < high);
                for b in &items[i + 1..] {
                    let b = b.rect;
                    let apart = r.right <= b.left
                        || b.right <= r.left
                        || r.bottom <= b.top
                        || b.bottom <= r.top;
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
    }
}
