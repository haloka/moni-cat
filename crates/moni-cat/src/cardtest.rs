//! 单词卡的自检：发真的窗口消息去点、去滑、去圈字，不联网，数据放在临时目录。

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
};

use crate::app::App;
use crate::menu::MenuAction;
use crate::panel::{BAR, Do};
use moni_core::ai::{Link, Who};
use moni_core::cards::{Deck, Pace, Study};
use moni_core::geometry::scale_dip;
use moni_core::sound::ENDLESS;
use moni_core::update::{Notice, Version};

type Step = (
    &'static str,
    fn(&mut CardTest, &mut App),
    f64,
    fn(&mut CardTest, &App) -> bool,
);

pub struct CardTest {
    index: usize,
    since: Instant,
    started: bool,
    failed: bool,
    word: String,
    saved: usize,
    frame: i32,
}

impl Default for CardTest {
    fn default() -> Self {
        Self {
            index: 0,
            since: Instant::now(),
            started: false,
            failed: false,
            word: String::new(),
            saved: 0,
            frame: 0,
        }
    }
}

fn word(app: &App) -> String {
    let now = app.desk.study.as_ref().and_then(Study::current);
    now.map_or(String::new(), |(_, c)| c.word.clone())
}

fn saved(app: &App) -> usize {
    app.desk.study.as_ref().map_or(0, Study::saved)
}

fn post(app: &App, hwnd: HWND, msg: u32, wp: usize, at: (i32, i32)) {
    let monitor = moni_core::follow::monitor_at(&app.monitors, app.follower.center);
    let dpi = monitor.map_or(96, |m| m.dpi);
    let (x, y) = (scale_dip(at.0, dpi), scale_dip(at.1, dpi));
    let lp = LPARAM(((y as u16 as isize) << 16) | x as u16 as isize);
    let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wp), lp) };
}

/// 按下、挪过去、松开，和真的鼠标一样。
fn drag(app: &App, from: (i32, i32), by: i32) {
    let card = app.desk.card.hwnd();
    post(app, card, WM_LBUTTONDOWN, 1, from);
    for i in 1..=10 {
        post(app, card, WM_MOUSEMOVE, 1, (from.0 + by * i / 10, from.1));
    }
    post(app, card, WM_LBUTTONUP, 0, (from.0 + by, from.1));
}

const STEPS: &[Step] = &[
    (
        "抽一张",
        |_, app| {
            // 集中学习才会一张接一张，别的节奏答完就收起来。
            app.learn(MenuAction::Pace(Pace::Focus));
            app.learn(MenuAction::Deck(Deck::JaN3));
        },
        // 等第一次的晃动提示晃完。
        3.0,
        |_, app| app.desk.card.is_open() && !word(app).is_empty(),
    ),
    (
        "角色不进卡片",
        |_, _| {},
        0.1,
        |_, app| app.follower.avoid.is_some(),
    ),
    (
        "点次数按钮",
        |_, app| drag(app, (40, BAR + 58), 0),
        0.4,
        |_, app| app.desk.auto.times() == 2,
    ),
    (
        "点播放再点停止",
        |_, app| drag(app, (300, BAR + 58), 0),
        0.4,
        |_, app| {
            // 没装这个语言的声音时会马上停下。
            println!("  正在念: {}", app.desk.voice.is_busy());
            true
        },
    ),
    (
        "圈选单词，浮出按钮",
        |t, app| {
            t.saved = saved(app);
            app.desk.card.select_word();
        },
        0.4,
        |_, app| app.desk.card.offers_pick() && app.desk.card.selection().is_some(),
    ),
    (
        "加入单词本",
        |_, app| app.press_button(Do::Pick, false),
        0.3,
        |t, app| saved(app) == t.saved + 1 && !app.desk.card.offers_pick(),
    ),
    (
        "滑一点点会弹回来",
        |t, app| {
            t.word = word(app);
            drag(app, (170, BAR + 210), 60);
        },
        1.0,
        |t, app| word(app) == t.word && app.desk.card.slid() == 0.0,
    ),
    (
        "左滑换下一张，窗口不动",
        |t, app| {
            t.word = word(app);
            t.saved = saved(app);
            t.frame = app.desk.card.zone().map_or(0, |z| z.left as i32);
            drag(app, (200, BAR + 210), -150);
        },
        1.2,
        |t, app| {
            let left = app.desk.card.zone().map_or(0, |z| z.left as i32);
            word(app) != t.word && saved(app) == t.saved && left == t.frame
        },
    ),
    (
        "右滑保存",
        |t, app| {
            t.word = word(app);
            t.saved = saved(app);
            drag(app, (100, BAR + 210), 150);
        },
        1.2,
        |t, app| word(app) != t.word && saved(app) == t.saved + 1,
    ),
    (
        "触控板左右滑",
        |t, app| {
            t.word = word(app);
            let card = app.desk.card.hwnd();
            for _ in 0..12 {
                post(app, card, WM_MOUSEHWHEEL, 30 << 16, (0, 0));
            }
        },
        1.4,
        |t, app| word(app) != t.word,
    ),
    (
        "展开讲解方式，选新闻时事",
        |_, app| {
            app.press_button(Do::Fold, false);
            app.press_button(Do::Style(4), false);
        },
        0.3,
        |_, app| {
            let ai = app.desk.ai.as_ref();
            ai.is_some_and(|ai| ai.settings.searches() && ai.settings.folded)
        },
    ),
    (
        "没绑定时先打开设置",
        |_, app| app.press_button(Do::Explain, false),
        0.4,
        |_, app| app.desk.ai_window.is_open(),
    ),
    (
        "选自己编辑，关上设置",
        |_, app| {
            app.press_button(Do::Style(5), true);
            app.press_button(Do::Close, true);
        },
        0.3,
        |_, app| !app.desk.ai_window.is_open(),
    ),
    (
        "对话和网页链接",
        |_, app| {
            if let Some(ai) = &mut app.desk.ai {
                ai.talk = Default::default();
                ai.talk.add(Who::User, "卡片");
                ai.talk.add(Who::Ai, "「単語」の説明 [1]");
                ai.talk.cite(vec![Link {
                    title: "example".to_owned(),
                    url: "https://example.com/".to_owned(),
                }]);
            }
            app.desk.show_talk("");
        },
        0.5,
        |_, app| app.desk.card.is_chatting(),
    ),
    (
        "跳出一张复习",
        |_, app| app.learn(MenuAction::Review(Pace::Minutes5)),
        0.4,
        |_, app| {
            let study = app.desk.study.as_ref();
            app.desk.card.is_open() && !word(app).is_empty() && study.is_some_and(|s| !s.goes_on())
        },
    ),
    (
        "复习完滑走就收起来",
        |t, app| {
            t.saved = saved(app);
            drag(app, (100, BAR + 210), 150);
        },
        1.2,
        |t, app| !app.desk.card.is_open() && saved(app) == t.saved,
    ),
    (
        "翻单词本",
        |_, app| app.learn(MenuAction::Book),
        0.4,
        |_, app| !app.desk.card.is_chatting() && !word(app).is_empty() && saved(app) == 2,
    ),
    (
        "关上卡片",
        |_, app| drag(app, (320, 16), 0),
        0.4,
        |_, app| !app.desk.card.is_open() && app.follower.avoid.is_none(),
    ),
    (
        "提醒有新版本",
        |_, app| {
            if let (Some(new), Some(old)) = (Version::parse("v9.9.9"), Version::parse("v1.0.0")) {
                app.tell(Notice::Newer(new, old));
            }
        },
        0.4,
        |_, app| app.notice.is_open(),
    ),
    (
        "点以后再说",
        |_, app| {
            let window = app.notice.hwnd();
            for (msg, wp) in [(WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
                post(app, window, msg, wp, (60, BAR + 164));
            }
        },
        0.4,
        |_, app| !app.notice.is_open(),
    ),
];

impl CardTest {
    /// 每帧叫一次，全部走完返回是否通过。
    pub fn observe(&mut self, app: &mut App) -> Option<bool> {
        let Some(&(name, act, secs, check)) = STEPS.get(self.index) else {
            debug_assert!(app.desk.auto.times() <= ENDLESS);
            if let Some(dir) = app.desk.study.take().map(|s| s.folder().to_owned()) {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Some(!self.failed);
        };
        if !std::mem::replace(&mut self.started, true) {
            self.since = Instant::now();
            act(self, app);
            return None;
        }
        if self.since.elapsed().as_secs_f64() < secs {
            return None;
        }
        let front = unsafe { GetForegroundWindow() };
        let ours = [
            app.desk.card.hwnd(),
            app.desk.ai_window.hwnd(),
            app.notice.hwnd(),
        ];
        let stole = ours.contains(&front);
        let passed = check(self, app) && !stole;
        self.failed |= !passed;
        let mark = if passed { "通过" } else { "失败" };
        let focus = if stole { "，抢了焦点" } else { "" };
        println!(
            "{mark} {name}{focus}（{}，存了 {}，滑开 {:.0}）",
            word(app),
            saved(app),
            app.desk.card.slid()
        );
        self.index += 1;
        self.started = false;
        None
    }
}
