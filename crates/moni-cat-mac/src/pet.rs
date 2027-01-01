//! 猫的每一帧：读到的鼠标 → 互动 → 跟随 → 动作 → 画面。规则与 Windows 版 `app.rs` 的主循环相同。
//!
//! 纯计算，不碰 AppKit。坐标以主屏左上角为原点，单位是点，见 `screen.rs`。

use std::time::Duration;

use moni_core::anime::Anime;
use moni_core::brain::{Act, Brain, Frame, SCOOT_DIP, Senses, View};
use moni_core::follow::{Follower, Monitor, monitor_at};
use moni_core::play::{Move, Play, Scene, Touch};
use moni_core::prefs::Prefs;
use moni_core::sprite::{Canvas, Pose};
use moni_core::stage::{Shot, Stage};
use moni_core::vitals::{Reading, Relief, Vitals};

use crate::menu::{Action, Options, SIZES, SPEEDS};
use crate::screen::{Image, Screen, density_at, snap};
use crate::trail::Trail;

const IDLE_WAIT: Duration = Duration::from_millis(33);
/// 光标在猫附近时要更快发现 Control，免得点下去还没切过来。
const NEAR_WAIT: Duration = Duration::from_millis(10);

const DRAG_START: f64 = 4.0;
const PERCH_MARGIN: f64 = 24.0;
const PERCH_SNAP: f64 = 56.0;

#[derive(Clone, Copy, Debug)]
enum Gesture {
    None,
    /// 按下但还没移动够 4 点。`grab` 是猫身中心减光标。
    Pressed {
        start: (i32, i32),
        grab: (f64, f64),
    },
    Dragging {
        grab: (f64, f64),
    },
}

/// 一次轮询读到的输入。
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub cursor: (i32, i32),
    pub control: bool,
    pub option: bool,
    pub left_down: bool,
    /// 按键和滚轮，不管点在哪里。
    pub touch: Touch,
    pub menu_open: bool,
}

/// 动物园里应战时，自己的猫照这个来。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battle {
    pub at: (f64, f64),
    pub frame: Frame,
    pub right: bool,
    /// 身体画多大（点）。
    pub size: f64,
    pub opacity: f64,
    /// 动作要来得快，不慢慢过渡。
    pub snap: bool,
}

/// 这一帧猫的窗口该怎么摆。
#[derive(Debug)]
pub struct Picture {
    /// 窗口左上角。
    pub origin: (f64, f64),
    pub density: f64,
    /// 画面没变时为空，只需要挪位置。
    pub image: Option<Image>,
}

pub struct Pet {
    pub follower: Follower,
    pub options: Options,
    pub brain: Brain,
    pub play: Play,
    pub trail: Trail,
    pub reading: Reading,
    stage: Stage,
    vitals: Vitals,
    screens: Vec<Screen>,
    monitors: Vec<Monitor>,
    gesture: Gesture,
    /// 最近一次跑动的方向（单位向量），急刹和绊倒时沿它滑。
    run_dir: (f64, f64),
    battle: Option<Battle>,
    last_cursor: Option<(i32, i32)>,
    canvas: Canvas,
    drawn: Option<(Pose, f64)>,
    origin: (f64, f64),
}

impl Pet {
    /// `seed` 只用来错开眨眼的时间。
    pub fn new(screens: Vec<Screen>, seed: u32) -> Self {
        let options = Options::default();
        let monitors = monitors(&screens);
        let size = f64::from(options.size);
        Self {
            follower: Follower::new(
                perch(&monitors, size),
                size,
                f64::from(options.speed),
                &monitors,
            ),
            options,
            brain: Brain::new(seed, 1.0),
            play: Play::default(),
            trail: Trail::default(),
            reading: Reading::default(),
            stage: Stage::new(Shot::new(Frame::Sit(View::Quarter), true)),
            vitals: Vitals::new(1.0),
            screens,
            monitors,
            gesture: Gesture::None,
            run_dir: (0.0, 0.0),
            battle: None,
            last_cursor: None,
            canvas: Canvas::default(),
            drawn: None,
            origin: (0.0, 0.0),
        }
    }

    /// 照上次的设置摆好。菜单里没有的大小和速度不要。
    pub fn restore(&mut self, prefs: &Prefs) {
        for action in [
            Action::Size(prefs.size),
            Action::Speed(prefs.speed),
            Action::Play(prefs.play),
            Action::Mood(prefs.mood),
            // 换了大小，重新站到角落里。
            Action::Reset,
            Action::Follow(prefs.follow),
        ] {
            self.act(action);
        }
    }

    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    /// 屏幕增减、换分辨率、程序坞变化后，猫留在可见范围内。
    pub fn set_screens(&mut self, screens: Vec<Screen>) {
        if !screens.is_empty() && screens != self.screens {
            self.monitors = monitors(&screens);
            self.screens = screens;
            self.settle(self.follower.center);
        }
    }

    /// 推进一帧。不在动物园里打的时候用。
    pub fn update(&mut self, dt: f64, input: &Input) {
        self.think(dt, input, false);
        self.pose(dt, input, None);
    }

    /// 平时该做什么、在哪里，返回动作。`fighting` 为真时位置归对局管。
    pub fn think(&mut self, dt: f64, input: &Input, fighting: bool) -> Frame {
        let cursor = input.cursor;
        let before = self.follower.center;
        let was_held = self.is_held();
        self.update_gesture(cursor);
        if was_held && !input.left_down {
            // 正常由松开按键的事件结束；事件丢了也不能一直拖着猫。
            self.release();
        }
        let placed = self.follower.center;
        if !self.is_held() && !fighting {
            self.follower.leave_zone(dt, &self.monitors);
        }
        self.follower.can_turn = !self.brain.keeps_facing();
        let busy = self.is_held() || input.menu_open;
        let was = self.brain.act;

        let played = self.play.now;
        self.play
            .update(dt, &input.touch, &self.scene(input, busy || fighting));
        if self.play.now == Move::None {
            match played {
                Move::Pin | Move::Pet => self.brain.lick_lips(),
                Move::Belly => self.brain.blush(),
                _ => {}
            }
        }
        let relief = self.vitals.update(dt, &self.reading);
        self.follower.boost = self.play.boost() * self.vitals.mood().speed();
        if fighting {
            // 归对局管。
        } else if self.play.holds_cat() {
            self.coast(dt);
        } else if self.options.follow && !busy && !self.brain.blocks_chase() {
            self.follower.step(dt, cursor, &self.monitors);
            let (dx, dy) = (
                self.follower.center.0 - placed.0,
                self.follower.center.1 - placed.1,
            );
            if dx.hypot(dy) > 0.01 {
                self.run_dir = (dx / dx.hypot(dy), dy / dx.hypot(dy));
            }
        } else if !self.options.follow && !busy {
            self.follower.face(dt, cursor);
        }
        self.brain.set_skin(self.options.skin);
        self.brain
            .update(dt, &self.senses(input, before, placed, relief));
        self.last_cursor = Some(cursor);
        self.trail.update(dt);
        if !fighting {
            self.scoot(was, cursor);
        }
        self.play.frame().map_or(self.brain.frame(), |f| f.0)
    }

    /// 摆好这一帧的姿势；`battle` 是对局要它怎么样。
    pub fn pose(&mut self, dt: f64, input: &Input, battle: Option<Battle>) {
        let cursor = input.cursor;
        let (mut frame, facing) = self.play.frame().unwrap_or((self.brain.frame(), None));
        let mut right = facing.unwrap_or(self.follower.face_right);
        let mut snappy = self.play.is_snappy();
        if let Some(b) = battle {
            self.follower.place(b.at, &self.monitors);
            self.follower.face_right = b.right;
            (frame, right, snappy) = (b.frame, b.right, b.snap);
        } else if self.battle.is_some() {
            // 打完了，变回原来的大小，留在看得见的地方。
            self.settle(self.follower.center);
        }
        self.battle = battle;
        let c = self.follower.center;
        self.stage.update(
            dt,
            Shot::new(frame, right),
            // 光标相对眼睛的位置，眼睛比身体中心高一点。
            (
                f64::from(cursor.0) - c.0,
                f64::from(cursor.1) - c.1 + self.follower.size_dip * 0.07,
            ),
            snappy,
        );
    }

    /// 画出这一帧，并记住窗口位置供 `catches` 判断。
    pub fn paint(&mut self) -> Result<Picture, String> {
        let f = &self.follower;
        let density = density_at(&self.screens, f.center);
        let skin = self.options.skin;
        let pixels = |points: f64| (points * density).round() as u32;
        // 应战时大家一样大，菜单里的大小只管平时。
        let pose = match &self.battle {
            Some(b) => Pose::new(skin, pixels(b.size), &self.stage, 0.0, 0.0, None),
            None => Pose::new(
                skin,
                pixels(f.size_px()),
                &self.stage,
                self.lift(),
                self.brain.breath() + self.play.purr(),
                self.play.stars(),
            ),
        };
        let anchor = Canvas::body_center(pose.size_px);
        // 拍爪和扑的时候整只猫探过去一点，让爪子正好落在光标上。
        let reach = match self.battle {
            Some(_) => (0.0, 0.0),
            None => self.play.offset,
        };
        self.origin = (
            snap(f.center.0 + reach.0, density) - f64::from(anchor.0) / density,
            snap(f.center.1 + reach.1, density) - f64::from(anchor.1) / density,
        );
        let image = if self.drawn == Some((pose, density)) {
            None
        } else {
            self.drawn = None;
            self.canvas.draw(pose)?;
            self.drawn = Some((pose, density));
            let side = self.canvas.side;
            Some(Image::whole_points(side, side, &self.canvas.bgra, density))
        };
        Ok(Picture {
            origin: self.origin,
            density,
            image,
        })
    }

    /// 离地多高。
    pub fn lift(&self) -> f64 {
        self.brain.lift() + self.play.lift()
    }

    /// 整只猫的不透明度。
    pub fn opacity(&self) -> f64 {
        self.battle.map_or(1.0, |b| b.opacity)
    }

    /// 窗口没更新成功时叫它，下一帧整张重画。
    pub fn redraw(&mut self) {
        self.drawn = None;
    }

    /// 猫要不要接住鼠标；为假时点击落到下面的窗口。
    pub fn catches(&self, input: &Input) -> bool {
        // 应战时点得穿，只有按住 Control 才点得到它开菜单；加上 Option 就是发射。
        let ready = match self.battle {
            Some(_) => input.control && !input.option,
            None => !self.options.follow || input.control,
        };
        self.is_held() || (ready && self.is_over(input.cursor))
    }

    /// 点是不是落在猫身上，透明的地方不算。
    fn is_over(&self, p: (i32, i32)) -> bool {
        let Some((_, density)) = self.drawn else {
            return false;
        };
        let px = |v: i32, from: f64| ((f64::from(v) - from) * density).floor() as i32;
        self.canvas
            .hit(px(p.0, self.origin.0), px(p.1, self.origin.1))
    }

    /// 下一帧等多久；`None` 表示正在动，跟着屏幕刷新走。
    pub fn wait(&self, cursor: (i32, i32)) -> Option<Duration> {
        if self.brain.is_lively()
            || self.stage.is_busy()
            || self.play.is_active()
            || self.trail.is_fading()
            || self.follower.chasing
            || self.follower.is_trespassing()
            || self.is_held()
        {
            return None;
        }
        let density = self.drawn.map_or(1.0, |d| d.1);
        let side = f64::from(self.canvas.side) / density;
        let inside = |v: i32, from: f64| (0.0..side).contains(&(f64::from(v) - from));
        let near = inside(cursor.0, self.origin.0) && inside(cursor.1, self.origin.1);
        Some(if near { NEAR_WAIT } else { IDLE_WAIT })
    }

    fn scene(&self, input: &Input, busy: bool) -> Scene {
        let f = &self.follower;
        let at = (f64::from(input.cursor.0), f64::from(input.cursor.1));
        let last = self.last_cursor.unwrap_or(input.cursor);
        Scene {
            cursor: (at.0 - f.center.0, at.1 - f.center.1),
            gap: f.gap_dip(at),
            cursor_step: (at.0 - f64::from(last.0), at.1 - f64::from(last.1)),
            chasing: f.chasing && self.options.follow,
            speed: f.speed,
            size: f.size_dip,
            face_right: f.face_right,
            idle: self.brain.can_play(),
            // 光标在卡片上时不扑。
            enabled: self.options.play
                && !busy
                && !input.control
                && !f.avoid.is_some_and(|z| z.has(at)),
        }
    }

    /// `before` 是这一帧开始时猫的位置，`placed` 是拖动之后、追赶之前的位置。
    fn senses(
        &self,
        input: &Input,
        before: (f64, f64),
        placed: (f64, f64),
        relief: Option<Relief>,
    ) -> Senses {
        let f = &self.follower;
        let at = (f64::from(input.cursor.0), f64::from(input.cursor.1));
        let last = self.last_cursor.unwrap_or(input.cursor);
        Senses {
            cursor: (at.0 - f.center.0, at.1 - f.center.1),
            gap: f.gap_dip(at),
            cursor_moved: (at.0 - f64::from(last.0)).hypot(at.1 - f64::from(last.1)),
            follow_on: self.options.follow,
            playing: self.play.now != Move::None,
            mood: self.vitals.mood(),
            relief,
            chasing: f.chasing && !input.menu_open,
            step: (f.center.0 - placed.0, f.center.1 - placed.1),
            held: matches!(self.gesture, Gesture::Dragging { .. }),
            held_dx: placed.0 - before.0,
        }
    }

    /// 急刹、绊倒时不再追，但会沿原来的方向滑一段。
    fn coast(&mut self, dt: f64) {
        let far = self.play.coast() * dt;
        if far > 0.0 {
            let c = self.follower.center;
            let want = (c.0 + self.run_dir.0 * far, c.1 + self.run_dir.1 * far);
            let to = self.follower.allowed(want, &self.monitors);
            self.follower.slide_to(to, &self.monitors);
        }
    }

    /// 蹭屁股和回眸前走开几步：开始时选好方向，蹭的时候带着猫往前挪并留下印子。
    fn scoot(&mut self, was: Act, cursor: (i32, i32)) {
        let act = self.brain.act;
        if act != was && matches!(act, Act::Squat | Act::Anime(Anime::Glance)) {
            self.follower.face_right = self.scoot_direction(cursor);
        }
        let dir = if self.follower.face_right { 1.0 } else { -1.0 };
        if act == Act::Scoot && was != Act::Scoot {
            let size = self.follower.size_dip;
            let (x, y) = self.follower.center;
            let rear = (x - dir * size * 0.24, y + size * 0.49);
            self.trail
                .begin(rear, dir, density_at(&self.screens, (x, y)));
        }
        if self.brain.push > 0.0 {
            let from = self.follower.center;
            let want = (from.0 + dir * self.brain.push, from.1);
            let to = self.follower.allowed(want, &self.monitors);
            self.follower.place(to, &self.monitors);
            if act == Act::Scoot {
                self.trail.push((to.0 - from.0).abs());
            }
        }
    }

    /// 往哪边蹭：离光标远的那边；那边地方不够就换另一边。真为向右。
    fn scoot_direction(&self, cursor: (i32, i32)) -> bool {
        let (x, y) = self.follower.center;
        let away = f64::from(cursor.0) <= x;
        let end = x + if away { SCOOT_DIP } else { -SCOOT_DIP };
        let got = self.follower.allowed((end, y), &self.monitors);
        if (got.0 - end).abs() < 1.0 {
            away
        } else {
            !away
        }
    }

    fn update_gesture(&mut self, cursor: (i32, i32)) {
        let at = (f64::from(cursor.0), f64::from(cursor.1));
        if let Gesture::Pressed { start, grab } = self.gesture
            && (at.0 - f64::from(start.0)).hypot(at.1 - f64::from(start.1)) >= DRAG_START
        {
            self.gesture = Gesture::Dragging { grab };
        }
        if let Gesture::Dragging { grab } = self.gesture {
            self.settle((at.0 + grab.0, at.1 + grab.1));
        }
    }

    pub fn is_held(&self) -> bool {
        !matches!(self.gesture, Gesture::None)
    }

    pub fn press(&mut self, cursor: (i32, i32)) {
        let c = self.follower.center;
        self.gesture = Gesture::Pressed {
            start: cursor,
            grab: (c.0 - f64::from(cursor.0), c.1 - f64::from(cursor.1)),
        };
    }

    pub fn release(&mut self) {
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::Pressed { .. } => self.brain.click(),
            Gesture::Dragging { .. } if !self.options.follow => self.snap_to_dock(),
            _ => {}
        }
    }

    /// 自由放置时，松手离程序坞（或屏幕底边）够近就落上去。
    fn snap_to_dock(&mut self) {
        let c = self.follower.center;
        if let Some(m) = monitor_at(&self.monitors, c) {
            let floor = f64::from(m.work.bottom) - self.follower.size_dip * 0.5;
            if floor - c.1 <= PERCH_SNAP {
                self.follower.place((c.0, floor), &self.monitors);
            }
        }
    }

    fn settle(&mut self, center: (f64, f64)) {
        let c = self.follower.allowed(center, &self.monitors);
        self.follower.place(c, &self.monitors);
    }

    /// 执行菜单项。`Exit` 由外面处理。
    pub fn act(&mut self, action: Action) {
        match action {
            Action::Follow(on) => {
                self.options.follow = on;
                self.follower.place(self.follower.center, &self.monitors);
            }
            Action::Skin(skin) => self.options.skin = skin,
            Action::Size(v) if SIZES.iter().any(|s| s.0 == v) => {
                self.options.size = v;
                // 脚底不动，往上长。
                let c = self.follower.center;
                let feet = c.1 + self.follower.size_dip * 0.5;
                self.follower.size_dip = f64::from(v);
                self.settle((c.0, feet - self.follower.size_dip * 0.5));
            }
            Action::Speed(v) if SPEEDS.contains(&v) => {
                self.options.speed = v;
                self.follower.max_speed = f64::from(v);
            }
            Action::Play(on) => self.options.play = on,
            Action::Mood(on) => {
                self.options.mood = on;
                if !on {
                    self.reading = Reading::default();
                    self.vitals = Vitals::new(1.0);
                }
            }
            Action::Lang(lang) => self.options.lang = lang,
            Action::Deck(deck) => self.options.deck = deck,
            Action::Pace(pace) => self.options.pace = pace,
            Action::Review(pace) => self.options.review = pace,
            Action::Show => self.brain.show_all(),
            Action::Trick => self.brain.perform(),
            Action::Scoot => self.brain.scoot(true),
            Action::Reset => {
                // 跟随开着的话，放过去马上又会跑回来。
                self.options.follow = false;
                let at = perch(&self.monitors, self.follower.size_dip);
                self.settle(at);
            }
            // 单词卡由窗口那边处理。
            Action::Draw | Action::Book | Action::AiSettings | Action::Voices | Action::Update => {}
            // 动物园也是。
            Action::Zoo(_) => {}
            Action::Size(_) | Action::Speed(_) | Action::Exit => {}
        }
    }
}

fn monitors(screens: &[Screen]) -> Vec<Monitor> {
    screens.iter().map(|s| s.monitor).collect()
}

/// 主屏右下角、站在程序坞上的位置。
fn perch(monitors: &[Monitor], size: f64) -> (f64, f64) {
    monitor_at(monitors, (0.0, 0.0)).map_or((200.0, 200.0), |m| {
        (
            f64::from(m.work.right) - PERCH_MARGIN - size * 0.5,
            f64::from(m.work.bottom) - size * 0.5,
        )
    })
}

#[cfg(test)]
mod tests {
    use moni_core::follow::{START_GAP_DIP, STOP_GAP_DIP};
    use moni_core::vitals::Mood;

    use super::*;
    use crate::screen::{AppKitRect, Flip};

    const DT: f64 = 1.0 / 60.0;

    /// 左边 Retina 主屏，右边接一块普通屏。
    fn desk() -> Vec<Screen> {
        let flip = Flip {
            primary_height: 900.0,
        };
        let r = |x: f64, y: f64, width: f64, height: f64| AppKitRect {
            x,
            y,
            width,
            height,
        };
        vec![
            flip.screen(r(0.0, 0.0, 1440.0, 900.0), r(0.0, 60.0, 1440.0, 815.0), 2.0),
            flip.screen(
                r(1440.0, 0.0, 1920.0, 1080.0),
                r(1440.0, 0.0, 1920.0, 1055.0),
                1.0,
            ),
        ]
    }

    fn pet() -> Pet {
        let mut pet = Pet::new(desk(), 7);
        assert!(!pet.options.follow, "预设待在原地");
        pet.options.follow = true;
        pet
    }

    fn at(x: i32, y: i32) -> Input {
        Input {
            cursor: (x, y),
            ..Default::default()
        }
    }

    fn run(pet: &mut Pet, secs: f64, input: &Input) {
        for _ in 0..(secs / DT) as u32 {
            pet.update(DT, input);
            pet.paint().unwrap();
        }
    }

    fn center(p: &Pet) -> (i32, i32) {
        let c = p.follower.center;
        (c.0.round() as i32, c.1.round() as i32)
    }

    #[test]
    fn starts_on_the_dock_and_runs_to_the_cursor_on_either_screen() {
        let mut p = pet();
        assert_eq!(p.follower.center, (1440.0 - 24.0 - 40.0, 840.0 - 40.0));
        for (x, y, density) in [(300, 400, 2.0), (2600, 500, 1.0), (700, 700, 2.0)] {
            run(&mut p, 6.0, &at(x, y));
            let gap = p.follower.gap_dip((f64::from(x), f64::from(y)));
            assert!(
                !p.follower.chasing && (STOP_GAP_DIP - 1.0..START_GAP_DIP).contains(&gap),
                "({x}, {y}) 差 {gap}"
            );
            let picture = p.paint().unwrap();
            assert_eq!(picture.density, density);
        }
    }

    #[test]
    fn window_keeps_the_body_centered_at_both_densities() {
        let mut p = pet();
        let mut sizes = Vec::new();
        for x in [700, 2600] {
            run(&mut p, 6.0, &at(x, 500));
            p.redraw();
            let picture = p.paint().unwrap();
            let image = picture.image.unwrap();
            assert!(image.width.is_multiple_of(picture.density as u32));
            let size = image.points(picture.density);
            // 左右对称，猫身中心就在窗口正中的竖线上，差不到一个点。
            let middle = picture.origin.0 + size.0 * 0.5;
            assert!((middle - p.follower.center.0).abs() <= 1.0, "{middle}");
            assert_eq!(p.canvas.side, image.width);
            sizes.push(size.0);
        }
        assert!((sizes[0] - sizes[1]).abs() <= 1.0, "{sizes:?}");
    }

    #[test]
    fn clicks_go_through_unless_control_is_held() {
        let mut p = pet();
        run(&mut p, 6.0, &at(700, 500));
        let on_cat = at(center(&p).0, center(&p).1);
        let control = Input {
            control: true,
            ..on_cat
        };
        assert!(!p.catches(&on_cat));
        assert!(p.catches(&control));
        // 窗口里透明的角落不接。
        let corner = (p.origin.0 as i32 + 2, p.origin.1 as i32 + 2);
        assert!(!p.catches(&Input {
            cursor: corner,
            ..control
        }));
        p.act(Action::Follow(false));
        assert!(p.catches(&on_cat));
    }

    #[test]
    fn dragging_moves_the_cat_and_letting_go_near_the_dock_lands_on_it() {
        let mut p = pet();
        p.act(Action::Follow(false));
        let from = center(&p);
        let mut hand = Input {
            left_down: true,
            ..at(from.0, from.1)
        };
        p.press(from);
        for _ in 0..30 {
            hand.cursor.0 -= 10;
            hand.cursor.1 -= 10;
            p.update(DT, &hand);
        }
        assert_eq!(center(&p), (from.0 - 300, from.1 - 300));
        for _ in 0..26 {
            hand.cursor.1 += 10;
            p.update(DT, &hand);
        }
        // 松开的事件丢了，也会因为按键已经抬起而放手。
        hand.left_down = false;
        p.update(DT, &hand);
        assert!(!p.is_held());
        assert_eq!(center(&p), (from.0 - 300, from.1));
    }

    #[test]
    fn a_short_press_is_a_click() {
        let mut p = pet();
        run(&mut p, 1.0, &at(1300, 780));
        let before = p.brain.act;
        p.press(center(&p));
        p.release();
        p.update(DT, &at(1300, 780));
        assert_ne!(p.brain.act, before);
    }

    #[test]
    fn saved_choices_are_used_and_odd_ones_ignored() {
        let mut saved = Prefs::default();
        (saved.size, saved.speed) = (144, 1400);
        (saved.follow, saved.play, saved.mood) = (true, false, false);
        let mut p = Pet::new(desk(), 1);
        p.restore(&saved);
        let o = p.options;
        assert_eq!((o.size, o.speed), (144, 1400));
        assert_eq!((o.follow, o.play, o.mood), (true, false, false));
        assert_eq!(p.follower.size_dip, 144.0);
        assert_eq!(p.follower.center, perch(&p.monitors, 144.0));
        (saved.size, saved.speed) = (9999, 1);
        p.restore(&saved);
        assert_eq!((p.options.size, p.options.speed), (144, 1400));
    }

    #[test]
    fn menu_choices_change_the_cat() {
        use moni_core::skin::Skin;

        let mut p = pet();
        let cat = p.paint().unwrap().image.unwrap().bgra;
        p.act(Action::Skin(Skin::Frog));
        assert_eq!(p.options.skin, Skin::Frog);
        let frog = p.paint().unwrap().image.unwrap().bgra;
        assert_ne!(cat, frog);
        p.act(Action::Skin(Skin::Rabbit));
        let rabbit = p.paint().unwrap().image.unwrap().bgra;
        assert_ne!(cat, rabbit);
        assert_ne!(frog, rabbit);
        p.act(Action::Skin(Skin::Cat));
        assert_eq!(p.options.skin, Skin::Cat);

        let feet = p.follower.center.1 + 40.0;
        p.act(Action::Size(144));
        assert_eq!(p.follower.center.1 + 72.0, feet);
        p.act(Action::Size(99));
        assert_eq!(p.options.size, 144);
        p.act(Action::Speed(1400));
        assert_eq!(p.follower.max_speed, 1400.0);

        p.reading.cpu = Some(1.0);
        run(&mut p, 20.0, &at(1300, 780));
        assert_eq!(p.vitals.mood(), Mood::Hot);
        p.act(Action::Mood(false));
        assert_eq!(p.vitals.mood(), Mood::Fine);

        run(&mut p, 3.0, &at(300, 300));
        p.act(Action::Reset);
        assert!(!p.options.follow);
        assert_eq!(p.follower.center, (1440.0 - 24.0 - 72.0, 840.0 - 72.0));
        run(&mut p, 1.0, &at(300, 300));
        assert_eq!(p.follower.center, (1440.0 - 24.0 - 72.0, 840.0 - 72.0));
    }

    #[test]
    fn an_open_menu_stops_the_chase() {
        let mut p = pet();
        let start = p.follower.center;
        let input = Input {
            menu_open: true,
            ..at(200, 200)
        };
        run(&mut p, 1.0, &input);
        assert_eq!(p.follower.center, start);
    }

    #[test]
    fn scooting_leaves_a_smear_under_the_cat() {
        let mut p = pet();
        let cursor = at(700, 500);
        run(&mut p, 6.0, &cursor);
        let from = p.follower.center;
        p.act(Action::Scoot);
        let mut widest = 0.0f64;
        for _ in 0..(12.0 / DT) as u32 {
            p.update(DT, &cursor);
            if let Some((_, image)) = p.trail.paint() {
                widest = widest.max(image.points(2.0).0);
            }
        }
        assert!(widest > SCOOT_DIP * 0.9, "{widest}");
        assert!((p.follower.center.0 - from.0).abs() > 1.0);
    }

    /// 应战时位置、大小和动作都照对局来，打完变回原来的样子。
    #[test]
    fn a_battle_takes_over_the_cat_and_gives_it_back() {
        let mut p = pet();
        p.act(Action::Follow(false));
        run(&mut p, 1.0, &at(300, 300));
        let normal = p.paint().unwrap();
        let small = p.canvas.side;
        let b = Battle {
            at: (900.0, 400.0),
            frame: Frame::Hunt(1),
            right: false,
            size: 120.0,
            opacity: 0.5,
            snap: true,
        };
        let hand = at(900, 400);
        for _ in 0..10 {
            p.think(DT, &hand, true);
            p.pose(DT, &hand, Some(b));
            p.paint().unwrap();
        }
        assert_eq!((p.follower.center, p.opacity()), (b.at, 0.5));
        assert!(p.canvas.side > small, "{} {small}", p.canvas.side);
        let (control, option) = (true, true);
        assert!(!p.catches(&hand), "点得穿");
        assert!(p.catches(&Input { control, ..hand }));
        assert!(
            !p.catches(&Input {
                control,
                option,
                ..hand
            }),
            "这是在发射"
        );
        run(&mut p, 0.2, &at(300, 300));
        assert_eq!((p.follower.center, p.opacity()), (b.at, 1.0));
        assert_eq!(p.canvas.side, small);
        assert_eq!(normal.density, 2.0);
    }

    #[test]
    fn losing_a_screen_brings_the_cat_back() {
        let mut p = pet();
        run(&mut p, 6.0, &at(2900, 600));
        assert!(p.follower.center.0 > 1440.0);
        p.set_screens(desk()[..1].to_vec());
        assert!(p.follower.center.0 <= 1400.0);
        // 读不到屏幕时保持原样。
        p.set_screens(Vec::new());
        assert_eq!(p.screens().len(), 1);
    }
}
