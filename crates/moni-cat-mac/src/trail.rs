//! 蹭屁股留下的印子：在哪、多长、什么时候淡掉。窗口由平台那边负责。

use moni_core::brain::SCOOT_DIP;
use moni_core::smear::{HALF_HEIGHT, MARGIN, draw};

use crate::screen::{Image, snap};

/// 印子留多久，再用多久淡掉。
const STAY_SEC: f64 = 4.0;
const FADE_SEC: f64 = 3.0;

#[derive(Debug, Default)]
pub struct Trail {
    /// 起点（左上原点，点）和朝向（右为 1）。
    start: (f64, f64),
    dir: f64,
    density: f64,
    length: f64,
    age: f64,
    drawn: i32,
    visible: bool,
}

impl Trail {
    /// 新的一次，从屁股所在的位置开始。
    pub fn begin(&mut self, start: (f64, f64), dir: f64, density: f64) {
        *self = Self {
            start,
            dir,
            density,
            drawn: -1,
            ..Self::default()
        };
    }

    /// 屁股又往前拖了多少。
    pub fn push(&mut self, moved: f64) {
        self.length = (self.length + moved).min(SCOOT_DIP);
        self.age = 0.0;
        self.visible = true;
    }

    pub fn update(&mut self, dt: f64) {
        self.age += dt;
        if self.age >= STAY_SEC + FADE_SEC {
            self.visible = false;
        }
    }

    /// 现在的不透明度，`None` 表示不用显示。
    pub fn opacity(&self) -> Option<f64> {
        self.visible
            .then(|| (1.0 - (self.age - STAY_SEC) / FADE_SEC).clamp(0.0, 1.0))
    }

    pub fn density(&self) -> f64 {
        self.density
    }

    /// 正在淡出，需要勤画。
    pub fn is_fading(&self) -> bool {
        self.visible && self.age > STAY_SEC
    }

    /// 变长了就重画，返回左上角的位置和图。
    pub fn paint(&mut self) -> Option<((f64, f64), Image)> {
        let px = (self.length * self.density) as i32;
        if !self.visible || px == self.drawn {
            return None;
        }
        self.drawn = px;
        let (w, h, bgra) = draw(self.length, self.dir, self.density);
        let left = if self.dir > 0.0 {
            self.start.0 - MARGIN
        } else {
            self.start.0 - self.length - MARGIN
        };
        let origin = (
            snap(left, self.density),
            snap(self.start.1 - HALF_HEIGHT, self.density),
        );
        Some((origin, Image::whole_points(w, h, &bgra, self.density)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smear_grows_then_stays_then_fades_away() {
        let mut t = Trail::default();
        assert_eq!((t.opacity(), t.paint()), (None, None));
        t.begin((500.0, 300.0), 1.0, 2.0);
        t.push(30.0);
        let (origin, image) = t.paint().unwrap();
        assert_eq!(origin, (500.0 - MARGIN, 300.0 - HALF_HEIGHT));
        assert_eq!(image.points(2.0), (30.0 + MARGIN * 2.0, HALF_HEIGHT * 2.0));
        assert_eq!(t.paint(), None, "没变长就不重画");

        t.push(SCOOT_DIP * 3.0);
        assert_eq!(t.length, SCOOT_DIP);
        t.update(STAY_SEC - 0.1);
        assert_eq!((t.opacity(), t.is_fading()), (Some(1.0), false));
        t.update(FADE_SEC * 0.5 + 0.1);
        assert!((t.opacity().unwrap() - 0.5).abs() < 0.01 && t.is_fading());
        t.update(FADE_SEC);
        assert_eq!((t.opacity(), t.is_fading()), (None, false));
    }

    #[test]
    fn going_left_keeps_the_starting_point_on_the_right() {
        let mut t = Trail::default();
        t.begin((500.0, 300.0), -1.0, 1.0);
        t.push(40.0);
        let (origin, image) = t.paint().unwrap();
        assert_eq!(origin.0 + image.points(1.0).0, 500.0 + MARGIN);
    }
}
