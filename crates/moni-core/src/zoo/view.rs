//! 场地和屏幕怎么对应。应战时铺满屏幕，和平时别人缩在屏幕底部。

use super::rules::{FIELD_H, FIELD_W};
use crate::geometry::RectI32;

/// 身体画多高（场地的格）。碰撞大小大家一样，画出来也一样。
pub const TALL: f64 = 84.0;
/// 缩在底部时多大。
const SMALL: f64 = 0.62;
/// 底部那一条从哪开始、有多高。
const STRIP_TOP: f64 = 655.0;
const STRIP: f64 = 0.215;
const TURN_SEC: f64 = 0.18;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// 场地左上角在屏幕的哪里，一格是几个像素。
    left: f64,
    top: f64,
    pub scale: f64,
    /// 1 是铺满，0 是缩在底部。
    zoom: f64,
}

impl View {
    /// 等比放进屏幕里，放在正中。
    pub fn fit(work: RectI32) -> Self {
        let (w, h) = (
            f64::from(work.right - work.left).max(1.0),
            f64::from(work.bottom - work.top).max(1.0),
        );
        let scale = (w / FIELD_W).min(h / FIELD_H);
        Self {
            left: f64::from(work.left) + (w - FIELD_W * scale) / 2.0,
            top: f64::from(work.top) + (h - FIELD_H * scale) / 2.0,
            scale,
            zoom: 0.0,
        }
    }

    /// 屏幕换了，铺满还是缩着照旧。
    pub fn refit(&mut self, work: RectI32) {
        *self = Self {
            zoom: self.zoom,
            ..Self::fit(work)
        };
    }

    pub fn to_field(self, p: (f64, f64)) -> (f64, f64) {
        (
            (p.0 - self.left) / self.scale,
            (p.1 - self.top) / self.scale,
        )
    }

    /// 自己的猫始终在真实位置。
    pub fn own(self, p: (f64, f64)) -> (f64, f64) {
        (self.left + p.0 * self.scale, self.top + p.1 * self.scale)
    }

    /// 别人的动物、弹幕和特效。
    pub fn other(self, p: (f64, f64)) -> (f64, f64) {
        let y = p.1 * self.zoom + (STRIP_TOP + p.1 * STRIP) * (1.0 - self.zoom);
        self.own((p.0, y))
    }

    /// 弹幕和特效画多大。
    pub fn size(self) -> f64 {
        self.scale * (SMALL + (1.0 - SMALL) * self.zoom)
    }

    pub fn own_px(self) -> u32 {
        (TALL * self.scale).round().max(16.0) as u32
    }

    /// 别人的动物画多高。只有两档，过渡时不一直变，免得反复缩放素材。
    pub fn other_px(self, fight: bool) -> u32 {
        let k = if fight { 1.0 } else { SMALL };
        (TALL * self.scale * k).round().max(16.0) as u32
    }

    /// 在两种样子之间滑过去，返回还在不在动。
    pub fn turn(&mut self, dt: f64, fight: bool) -> bool {
        let goal = f64::from(u8::from(fight));
        self.zoom += (goal - self.zoom) * (1.0 - (-dt / TURN_SEC).exp());
        if (goal - self.zoom).abs() < 0.002 {
            self.zoom = goal;
        }
        self.zoom != goal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_fits_any_screen_without_stretching() {
        for (w, h) in [(1920, 1040), (1280, 1024), (3840, 1600), (1080, 1880)] {
            let v = View::fit(RectI32::new(-50, 20, -50 + w, 20 + h));
            let (a, b) = (v.own((0.0, 0.0)), v.own((FIELD_W, FIELD_H)));
            assert!(a.0 >= -50.5 && a.1 >= 19.5 && b.0 <= f64::from(w) - 49.5);
            assert!(b.1 <= f64::from(h) + 20.5);
            let back = v.to_field(v.own((321.0, 654.0)));
            assert!((back.0 - 321.0).abs() < 1e-6 && (back.1 - 654.0).abs() < 1e-6);
        }
    }

    #[test]
    fn others_stay_at_the_bottom_until_you_fight() {
        let mut v = View::fit(RectI32::new(0, 0, 1600, 900));
        for y in [0.0, 450.0, FIELD_H] {
            assert!(v.other((100.0, y)).1 >= 650.0);
        }
        while v.turn(0.016, true) {}
        assert_eq!(v.other((100.0, 200.0)), v.own((100.0, 200.0)));
        assert!(v.other_px(true) > v.other_px(false));
    }
}
