//! 自检：用脚本代替真实光标，在真的桌面窗口上走一遍跟随和点穿，不动用户的鼠标。

use std::time::Instant;

use objc2_app_kit::{NSApplication, NSWindow, NSWindowNumberListOptions};
use objc2_core_foundation::CGPoint;

use moni_core::cards::Pace;
use moni_core::follow::START_GAP_DIP;
use moni_core::update::{Notice, Version};
use moni_core::vitals::Reading;

use super::face::Hand;
use super::{App, describe};
use crate::menu::Action;
use crate::pet::{Input, Pet};
use crate::screen::Screen;

const DRAG_BY: (i32, i32) = (-160, -110);
/// 先按住不动这么久再拖：按下时光标已经动了的话，挪的距离会少一截。
const DRAG_HOLD: f64 = 0.3;
const DRAG_SEC: f64 = 0.8;

#[derive(Clone, Copy, Debug)]
enum Step {
    /// 光标停在某点，猫应跑到旁边停下。
    Reach((i32, i32)),
    /// 光标压在猫身上，不按 Control：点击应落到下面的窗口。
    PassThrough,
    /// 按住 Control：猫应接住鼠标。
    Catch,
    /// 按住 Control 把猫拖开再松手。
    Drag,
    /// 念单词和例句。
    Voice,
    /// 抽一张单词卡，保存，再翻单词本。
    Card,
    /// 提醒有新版本，再关上。
    Notice,
    /// 动物园的几层窗口铺满屏幕，鼠标照样点得到下面。
    Zoo,
}

pub struct SelfTest {
    steps: Vec<(String, Step)>,
    index: usize,
    since: Instant,
    /// 当前这一项开始时猫的位置。
    start: Option<(i32, i32)>,
    ticks: u32,
    failed: u32,
    stole_focus: bool,
    /// 念到一半叫停过了；这一刻有没有出声；叫停后念了几句。
    stopped: bool,
    sounding: bool,
    spoken: usize,
    /// 动物园的排行榜、画面、灰层三个窗口的编号。
    layers: [isize; 3],
    /// 真实读到的电脑状态。
    pub reading: Reading,
}

impl SelfTest {
    pub fn new(screens: &[Screen]) -> Self {
        let mut steps = Vec::new();
        for (i, s) in screens.iter().enumerate() {
            let w = s.monitor.work;
            let at = |fx: f64, fy: f64| {
                (
                    w.left + (f64::from(w.right - w.left) * fx) as i32,
                    w.top + (f64::from(w.bottom - w.top) * fy) as i32,
                )
            };
            println!(
                "屏幕 {}: {:?}，可用 {:?}，每点 {} 像素",
                i + 1,
                s.monitor.bounds,
                w,
                s.density
            );
            for (name, p) in [("左上", at(0.25, 0.3)), ("右下", at(0.7, 0.7))] {
                steps.push((format!("跑到屏幕 {} {name}", i + 1), Step::Reach(p)));
            }
        }
        steps.push(("不按 Control 时点穿".to_owned(), Step::PassThrough));
        steps.push(("按住 Control 时接住".to_owned(), Step::Catch));
        steps.push(("按住 Control 拖动".to_owned(), Step::Drag));
        steps.push(("念单词和例句".to_owned(), Step::Voice));
        steps.push(("抽单词卡并保存".to_owned(), Step::Card));
        steps.push(("提醒有新版本".to_owned(), Step::Notice));
        steps.push(("动物园铺满屏幕也点得穿".to_owned(), Step::Zoo));
        Self {
            steps,
            index: 0,
            since: Instant::now(),
            start: None,
            ticks: 0,
            failed: 0,
            stole_focus: false,
            stopped: false,
            sounding: false,
            spoken: 0,
            layers: [0; 3],
            reading: Reading::default(),
        }
    }

    pub fn input(&self, pet: &Pet) -> Input {
        let cat = center(pet);
        let Some(&(_, step)) = self.steps.get(self.index) else {
            return Input {
                cursor: cat,
                ..Default::default()
            };
        };
        let t = self.since.elapsed().as_secs_f64();
        match step {
            Step::Reach(cursor) => Input {
                cursor,
                ..Default::default()
            },
            Step::PassThrough | Step::Voice | Step::Card | Step::Notice | Step::Zoo => Input {
                cursor: cat,
                ..Default::default()
            },
            Step::Catch => Input {
                cursor: cat,
                control: true,
                ..Default::default()
            },
            Step::Drag => {
                let from = self.start.unwrap_or(cat);
                let k = ((t - DRAG_HOLD) / DRAG_SEC).clamp(0.0, 1.0);
                let along = |by: i32| (f64::from(by) * k).round() as i32;
                Input {
                    cursor: (from.0 + along(DRAG_BY.0), from.1 + along(DRAG_BY.1)),
                    control: true,
                    left_down: t < DRAG_HOLD + DRAG_SEC + 0.1,
                    ..Default::default()
                }
            }
        }
    }

    /// 每帧画完后看一眼。全部跑完返回是否通过。
    pub fn observe(&mut self, app: &mut App) -> Option<bool> {
        self.ticks += 1;
        self.stole_focus |=
            NSApplication::sharedApplication(app.mtm).isActive() || app.cat.panel().isKeyWindow();
        let cat = center(&app.pet);
        let start = *self.start.get_or_insert(cat);
        let t = self.since.elapsed().as_secs_f64();

        let result = match self.steps[self.index].1 {
            Step::Reach(p) => {
                let gap = app.pet.follower.gap_dip((f64::from(p.0), f64::from(p.1)));
                let there = !app.pet.follower.chasing && gap <= START_GAP_DIP;
                (t > 1.0 && there || t > 12.0).then(|| {
                    let fps = f64::from(self.ticks) / t;
                    (there, format!("离光标 {gap:.0} 点，每秒 {fps:.0} 帧"))
                })
            }
            // 系统换“点不点得穿”要一点时间，电脑忙的时候更久；换好了才看，太久就算没过。
            Step::PassThrough | Step::Catch => {
                let under = window_at(app, cat);
                let caught = under == app.cat.number();
                let want = matches!(self.steps[self.index].1, Step::Catch);
                let passed = caught == want && app.cat.is_click_through() != want;
                (t > 0.6 && passed || t > 5.0).then(|| {
                    let who = if caught { "猫" } else { "下面的窗口" };
                    (passed, format!("点击落在{who}（窗口 {under}），{t:.1} 秒"))
                })
            }
            Step::Drag => (t > DRAG_HOLD + DRAG_SEC + 0.5).then(|| {
                let moved = (cat.0 - start.0, cat.1 - start.1);
                let off = (moved.0 - DRAG_BY.0).abs().max((moved.1 - DRAG_BY.1).abs());
                (
                    off <= 3 && !app.pet.is_held(),
                    format!("挪了 {moved:?}，应为 {DRAG_BY:?}"),
                )
            }),
            // 念一下就叫停再重念：单词和例句都要念完。
            Step::Voice => {
                if self.ticks == 1 {
                    app.learn(Action::Draw);
                    app.speak();
                } else if !self.stopped && t > 0.6 {
                    self.stopped = true;
                    app.voice.hush();
                    app.speak();
                } else if self.stopped {
                    let sounding = app.voice.is_sounding();
                    self.spoken += usize::from(sounding && !self.sounding);
                    self.sounding = sounding;
                }
                let done = self.stopped && self.spoken > 0 && !app.voice.is_busy();
                (done || t > 20.0).then(|| {
                    let current = app.study.as_ref().and_then(|s| s.current());
                    let want = current.map_or(0, |(speech, card)| {
                        card.spoken(*speech)
                            .iter()
                            .filter(|s| !s.is_empty())
                            .count()
                    });
                    let spoken = self.spoken;
                    (
                        done && want > 0 && spoken == want,
                        format!("叫停后重念，念了 {spoken} 句，应为 {want}"),
                    )
                })
            }
            Step::Card => {
                if self.ticks == 1 {
                    app.learn(Action::Draw);
                    app.card.click_times(app.mtm);
                }
                (t > 1.0).then(|| {
                    let word = |app: &App| Some(app.study.as_ref()?.current()?.1.word.clone());
                    let drawn = word(app);
                    let open = app.card.is_open() && app.card.number() > 0;
                    // 按钮能拖着滑，点一下也还管用。
                    let clicked = app.auto.times() == 2;
                    let roomy = app.card.can_swipe_all_over();
                    let menu = app.card.right_click_offers();
                    let picked = menu && app.card.select_word() && {
                        let before = app.study.as_ref().map_or(0, |s| s.saved());
                        app.pick();
                        app.study.as_ref().map_or(0, |s| s.saved()) == before + 1
                    };
                    // 像手指那样往右滑过去，等于保存。
                    let window = app.card.zone(app.flip);
                    app.swiped(Hand::Press(false));
                    app.swiped(Hand::Pull(150.0, 4.0));
                    let slid = app.card.slid() > 100.0 && app.card.zone(app.flip) == window;
                    app.swiped(Hand::Release);
                    for _ in 0..60 {
                        app.swipe_on(1.0 / 60.0);
                    }
                    let slid = slid && app.card.slid() == 0.0;
                    let next = word(app);
                    app.learn(Action::Book);
                    let kept = word(app);
                    app.card.close();
                    // 跳出来复习的那张，答完就收起来。
                    app.learn(Action::Review(Pace::Minutes5));
                    let shown = app.card.is_open() && word(app) == drawn;
                    app.answer(true);
                    let reviewed = shown && !app.card.is_open();
                    if let Some(dir) = app.study.take().map(|s| s.folder().to_owned()) {
                        let _ = std::fs::remove_dir_all(dir);
                    }
                    (
                        open && picked
                            && clicked
                            && roomy
                            && slid
                            && reviewed
                            && drawn.is_some()
                            && next != drawn
                            && kept == drawn,
                        format!(
                            "圈选{}，按钮{}，滑的范围{}，抽到 {drawn:?}，下一张 {next:?}，单词本里是 {kept:?}，复习完{}",
                            if picked { "能存" } else { "没存上" },
                            if clicked { "点得到" } else { "点不到" },
                            if roomy { "是整张" } else { "有缺口" },
                            if reviewed { "会收起来" } else { "没收起来" },
                        ),
                    )
                })
            }
            Step::Notice => {
                if self.ticks == 1
                    && let (Some(new), Some(old)) =
                        (Version::parse("v9.9.9"), Version::parse("v1.0.0"))
                {
                    app.tell(Notice::Newer(new, old));
                }
                (t > 1.0).then(|| {
                    let open = app.notice.is_open() && app.notice.fits();
                    app.notice.close();
                    (open && !app.notice.is_open(), "跳出来又关上".to_owned())
                })
            }
            Step::Zoo => {
                if self.ticks == 1 {
                    let screen = app.pet.screens()[0];
                    match app.zoo.rehearse(app.flip, screen) {
                        Ok(layers) => self.layers = layers,
                        Err(err) => println!("动物园的窗口: {err}"),
                    }
                }
                (t > 1.0).then(|| {
                    let w = app.pet.screens()[0].monitor.work;
                    let mut blocked = 0;
                    for i in 1..8 {
                        for j in 1..8 {
                            let at = (
                                w.left + (w.right - w.left) * i / 8,
                                w.top + (w.bottom - w.top) * j / 8,
                            );
                            blocked += u32::from(self.layers.contains(&window_at(app, at)));
                        }
                    }
                    let order = stacked(app, &self.layers);
                    let (open, drawn) = app.zoo.finish_rehearsal();
                    (
                        blocked == 0 && order && open && drawn,
                        format!(
                            "49 个点挡住 {blocked} 个，次序{}，画面{}，加入窗口{}",
                            if order { "对" } else { "不对" },
                            if drawn { "没走样" } else { "走样了" },
                            if open { "打得开" } else { "打不开" },
                        ),
                    )
                })
            }
        };
        let (passed, detail) = result?;
        self.line(passed, &self.steps[self.index].0.clone(), &detail);
        self.index += 1;
        self.since = Instant::now();
        self.start = None;
        self.ticks = 0;
        if self.index < self.steps.len() {
            return None;
        }

        let focus = if self.stole_focus {
            "抢过焦点"
        } else {
            "没抢过"
        };
        self.line(!self.stole_focus, "不抢焦点", focus);
        println!("电脑状态: {}", describe(&self.reading));
        println!(
            "期间收到真实鼠标按键和滚轮 {} 次（自检时点几下、滚几下，应当大于 0）",
            app.counts.events
        );
        Some(self.failed == 0)
    }

    fn line(&mut self, passed: bool, name: &str, detail: &str) {
        self.failed += u32::from(!passed);
        println!("{} {name}: {detail}", if passed { "通过" } else { "失败" });
    }
}

fn center(pet: &Pet) -> (i32, i32) {
    let c = pet.follower.center;
    (c.0.round() as i32, c.1.round() as i32)
}

/// 从上往下是不是猫、排行榜、画面、灰层。
fn stacked(app: &App, layers: &[isize; 3]) -> bool {
    let want = [app.cat.number(), layers[0], layers[1], layers[2]];
    let Some(all) = NSWindow::windowNumbersWithOptions(NSWindowNumberListOptions(0), app.mtm)
    else {
        return false;
    };
    let seen: Vec<isize> = all
        .iter()
        .map(|n| n.integerValue())
        .filter(|n| want.contains(n))
        .collect();
    seen == want
}

/// 在这一点按下鼠标会落到哪个窗口，返回窗口号。
fn window_at(app: &App, p: (i32, i32)) -> isize {
    let p = app.flip.point((f64::from(p.0) + 0.5, f64::from(p.1) + 0.5));
    NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(CGPoint::new(p.0, p.1), 0, app.mtm)
}
