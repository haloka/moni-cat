//! 屏幕坐标换算。
//!
//! AppKit 的全局坐标以主屏左下角为原点、向上为正，单位是点；`follow.rs` 以左上角为原点、向下为正。
//! 点在各种密度的屏幕之间是连续的，像素不是，所以跟随全程用点（1 点 = 1 DIP，`dpi` 恒为 96），
//! 只有画图时才乘屏幕的像素密度。

use moni_core::follow::{Monitor, monitor_at};
use moni_core::geometry::RectI32;

/// AppKit 的矩形：左下角加宽高，单位是点。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppKitRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub monitor: Monitor,
    /// 一个点有几个像素：普通屏 1，Retina 屏 2。
    pub density: f64,
}

/// 上下翻转坐标，记着主屏高度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
    pub primary_height: f64,
}

impl Flip {
    /// 翻转一个点，来回都用它。
    pub fn point(self, p: (f64, f64)) -> (f64, f64) {
        (p.0, self.primary_height - p.1)
    }

    /// 左上角坐标的矩形换成 AppKit 的。
    pub fn to_appkit(self, origin: (f64, f64), size: (f64, f64)) -> AppKitRect {
        AppKitRect {
            x: origin.0,
            y: self.primary_height - origin.1 - size.1,
            width: size.0,
            height: size.1,
        }
    }

    fn to_top_left(self, r: AppKitRect) -> RectI32 {
        let px = |v: f64| v.round() as i32;
        RectI32::new(
            px(r.x),
            px(self.primary_height - r.y - r.height),
            px(r.x + r.width),
            px(self.primary_height - r.y),
        )
    }

    /// `frame` 是整块屏幕，`visible` 去掉了菜单栏和程序坞。
    pub fn screen(self, frame: AppKitRect, visible: AppKitRect, density: f64) -> Screen {
        Screen {
            monitor: Monitor {
                bounds: self.to_top_left(frame),
                work: self.to_top_left(visible),
                dpi: 96,
            },
            density: density.max(1.0),
        }
    }
}

/// 某点所在屏幕的像素密度。
pub fn density_at(screens: &[Screen], p: (f64, f64)) -> f64 {
    let monitors: Vec<Monitor> = screens.iter().map(|s| s.monitor).collect();
    monitor_at(&monitors, p)
        .and_then(|m| screens.iter().find(|s| s.monitor == m))
        .map_or(1.0, |s| s.density)
}

/// 对齐到整像素，免得画面发虚。
pub fn snap(v: f64, density: f64) -> f64 {
    (v * density).round() / density
}

/// 一张预乘 BGRA 图。
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Image {
    /// 右边和下边补透明像素，让宽高都是整数个点：窗口和图一样大，系统就不会再缩放。
    pub fn whole_points(width: u32, height: u32, bgra: &[u8], density: f64) -> Self {
        let unit = density.round().max(1.0) as u32;
        let (w, h) = (width.next_multiple_of(unit), height.next_multiple_of(unit));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in bgra.chunks_exact(width as usize * 4) {
            out.extend_from_slice(row);
            out.resize(out.len() + ((w - width) * 4) as usize, 0);
        }
        out.resize((w * h * 4) as usize, 0);
        Self {
            width: w,
            height: h,
            bgra: out,
        }
    }

    /// 按点算的大小。
    pub fn points(&self, density: f64) -> (f64, f64) {
        (
            f64::from(self.width) / density,
            f64::from(self.height) / density,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: f64, y: f64, width: f64, height: f64) -> AppKitRect {
        AppKitRect {
            x,
            y,
            width,
            height,
        }
    }

    /// 主屏 1512×982 的 Retina 屏，右上方接一块普通屏，左下方再接一块。
    fn desk() -> (Flip, Vec<Screen>) {
        let flip = Flip {
            primary_height: 982.0,
        };
        let screens = vec![
            flip.screen(
                rect(0.0, 0.0, 1512.0, 982.0),
                rect(0.0, 70.0, 1512.0, 874.0),
                2.0,
            ),
            flip.screen(
                rect(1512.0, 200.0, 1920.0, 1080.0),
                rect(1512.0, 200.0, 1920.0, 1055.0),
                1.0,
            ),
            flip.screen(
                rect(-1280.0, -300.0, 1280.0, 720.0),
                rect(-1280.0, -300.0, 1280.0, 695.0),
                1.0,
            ),
        ];
        (flip, screens)
    }

    #[test]
    fn screens_flip_to_top_left_origin_and_stay_joined() {
        let (_, s) = desk();
        assert_eq!(s[0].monitor.bounds, RectI32::new(0, 0, 1512, 982));
        // 菜单栏 38 点，程序坞 70 点。
        assert_eq!(s[0].monitor.work, RectI32::new(0, 38, 1512, 912));
        assert_eq!(s[1].monitor.bounds, RectI32::new(1512, -298, 3432, 782));
        assert_eq!(s[1].monitor.work, RectI32::new(1512, -273, 3432, 782));
        assert_eq!(s[2].monitor.bounds, RectI32::new(-1280, 562, 0, 1282));
        assert!(s.iter().all(|s| s.monitor.scale() == 1.0));
    }

    #[test]
    fn density_follows_the_screen_under_the_point() {
        let (_, s) = desk();
        assert_eq!(density_at(&s, (1511.0, 500.0)), 2.0);
        assert_eq!(density_at(&s, (1512.0, 500.0)), 1.0);
        assert_eq!(density_at(&s, (-5.0, 700.0)), 1.0);
        // 屏幕外取最近的一块。
        assert_eq!(density_at(&s, (700.0, 1500.0)), 2.0);
        assert_eq!(density_at(&[], (0.0, 0.0)), 1.0);
    }

    #[test]
    fn windows_go_back_to_appkit_coordinates() {
        let (flip, _) = desk();
        let r = flip.to_appkit((100.0, 50.0), (160.0, 160.0));
        assert_eq!(r, rect(100.0, 772.0, 160.0, 160.0));
        assert_eq!(flip.point(flip.point((3.5, -20.0))), (3.5, -20.0));
        assert_eq!(snap(10.3, 2.0), 10.5);
        assert_eq!(snap(10.3, 1.0), 10.0);
    }

    #[test]
    fn odd_images_get_a_clear_edge_on_retina_only() {
        let src: Vec<u8> = (0..3 * 5 * 4).map(|v| v as u8 + 1).collect();
        let same = Image::whole_points(3, 5, &src, 1.0);
        assert_eq!((same.width, same.height), (3, 5));
        assert_eq!(same.bgra, src);

        let out = Image::whole_points(3, 5, &src, 2.0);
        assert_eq!((out.width, out.height), (4, 6));
        assert_eq!(out.points(2.0), (2.0, 3.0));
        assert_eq!(out.bgra.len(), 4 * 6 * 4);
        for y in 0..6usize {
            for x in 0..4usize {
                let got = &out.bgra[(y * 4 + x) * 4..][..4];
                if x < 3 && y < 5 {
                    assert_eq!(got, &src[(y * 3 + x) * 4..][..4]);
                } else {
                    assert_eq!(got, [0; 4]);
                }
            }
        }
    }
}
