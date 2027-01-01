//! 往一张预乘 BGRA 的画布上画圆、条、星星和字。两个系统共用。

use crate::geometry::RectI32;

/// 红、绿、蓝。
pub type Rgb = [u8; 3];

pub const INK: Rgb = [28, 16, 18];
pub const WHITE: Rgb = [255, 255, 255];
pub const GOLD: Rgb = [255, 210, 63];
pub const RED: Rgb = [229, 25, 95];
pub const BLUE: Rgb = [31, 107, 255];
pub const MINT: Rgb = [157, 255, 138];

/// 一张画布，左上角在屏幕的 `origin`。记着画过哪些地方，下一帧只擦这些。
pub struct Sheet<'a> {
    pub width: i32,
    pub height: i32,
    pub px: &'a mut [u8],
    /// 整体不透明度，打字时变淡。
    pub fade: f32,
    pub touched: &'a mut Vec<RectI32>,
}

/// 一行字的形状，只有不透明度，颜色画的时候再定。
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub width: i32,
    pub height: i32,
    pub alpha: Vec<u8>,
}

/// 把字变成 `Mask`，由各系统提供。
pub trait Letters {
    fn mask(&mut self, text: &str, px: u32) -> std::rc::Rc<Mask>;
}

impl Sheet<'_> {
    fn clip(&self, r: RectI32) -> Option<RectI32> {
        let c = RectI32::new(
            r.left.max(0),
            r.top.max(0),
            r.right.min(self.width),
            r.bottom.min(self.height),
        );
        (c.left < c.right && c.top < c.bottom).then_some(c)
    }

    fn touch(&mut self, r: RectI32) -> Option<RectI32> {
        let c = self.clip(r)?;
        self.touched.push(c);
        Some(c)
    }

    /// 盖一个像素，`a` 是 0～1。
    fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        let a = a * self.fade;
        if a <= 0.003 {
            return;
        }
        let i = (y * self.width + x) as usize * 4;
        let Some(px) = self.px.get_mut(i..i + 4) else {
            return;
        };
        let keep = 1.0 - a;
        for (d, s) in px.iter_mut().zip([c[2], c[1], c[0], 255]) {
            *d = (f32::from(s) * a + f32::from(*d) * keep + 0.5) as u8;
        }
    }

    /// 照距离函数涂：`d` 小于 0 在里面，边缘平滑一个像素。
    fn fill(&mut self, r: [f32; 4], c: Rgb, a: f32, d: impl Fn(f32, f32) -> f32) {
        let area = RectI32::new(
            r[0].floor() as i32 - 1,
            r[1].floor() as i32 - 1,
            r[2].ceil() as i32 + 1,
            r[3].ceil() as i32 + 1,
        );
        let Some(area) = self.touch(area) else {
            return;
        };
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let cover = (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                self.blend(x, y, c, cover * a);
            }
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        self.fill([x - r, y - r, x + r, y + r], c, a, |px, py| {
            (px - x).hypot(py - y) - r
        });
    }

    /// 一段圆环，从正上方顺时针走 `part`（0～1）。
    pub fn ring(&mut self, at: (f32, f32), r: f32, wide: f32, part: f32, c: Rgb, a: f32) {
        self.arc(at, (r, wide), (0.0, part), c, a);
    }

    /// 从 `from`（一圈的几成）开始，走 `part` 的圆弧。
    pub fn arc(
        &mut self,
        (x, y): (f32, f32),
        (r, wide): (f32, f32),
        (from, part): (f32, f32),
        c: Rgb,
        a: f32,
    ) {
        const TAU: f32 = std::f32::consts::TAU;
        let e = r + wide;
        self.fill([x - e, y - e, x + e, y + e], c, a, |px, py| {
            let turn = (px - x).atan2(y - py) / TAU;
            if (turn - from).rem_euclid(1.0) > part {
                return 1.0;
            }
            ((px - x).hypot(py - y) - r).abs() - wide / 2.0
        });
    }

    pub fn round(&mut self, r: [f32; 4], radius: f32, c: Rgb, a: f32) {
        let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
        let (hw, hh) = ((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0);
        let k = radius.min(hw).min(hh).max(0.0);
        self.fill(r, c, a, |x, y| {
            let (qx, qy) = ((x - cx).abs() - hw + k, (y - cy).abs() - hh + k);
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - k
        });
    }

    /// 血条、蓝条：白底、深色边，`part` 是还剩几成。
    pub fn bar(&mut self, x: f32, y: f32, w: f32, h: f32, part: f32, c: Rgb) {
        let (l, e) = (x - w / 2.0, (h * 0.4).max(1.0));
        self.round([l - e, y - e, l + w + e, y + h + e], h, INK, 1.0);
        self.round([l, y, l + w, y + h], h / 2.0, WHITE, 1.0);
        let wide = w * part.clamp(0.0, 1.0);
        if wide > 0.5 {
            self.round([l, y, l + wide, y + h], h / 2.0, c, 1.0);
        }
    }

    /// 凸出来的尖角朝外的多边形：把中心到边缘的方向分成 `n` 份。
    pub fn star(&mut self, x: f32, y: f32, r: f32, turn: f32, c: Rgb, a: f32) {
        let points: Vec<(f32, f32)> = (0..10)
            .map(|i| {
                let t = turn + i as f32 * std::f32::consts::PI / 5.0;
                let k = if i % 2 == 0 { r } else { r * 0.45 };
                (x + t.cos() * k, y + t.sin() * k)
            })
            .collect();
        self.shape(&points, c, a);
    }

    /// 任意多边形，边缘平滑。
    pub fn shape(&mut self, points: &[(f32, f32)], c: Rgb, a: f32) {
        let edge = |f: fn(f32, f32) -> f32, g: fn(&(f32, f32)) -> f32, from: f32| {
            points.iter().map(g).fold(from, f)
        };
        let r = [
            edge(f32::min, |p| p.0, f32::MAX),
            edge(f32::min, |p| p.1, f32::MAX),
            edge(f32::max, |p| p.0, f32::MIN),
            edge(f32::max, |p| p.1, f32::MIN),
        ];
        self.fill(r, c, a, |x, y| {
            let (mut d, mut inside) = (f32::MAX, false);
            let mut j = points.len() - 1;
            for i in 0..points.len() {
                let ((ax, ay), (bx, by)) = (points[i], points[j]);
                let (ex, ey) = (bx - ax, by - ay);
                let t = ((x - ax) * ex + (y - ay) * ey) / (ex * ex + ey * ey).max(1e-6);
                let t = t.clamp(0.0, 1.0);
                d = d.min((x - ax - ex * t).hypot(y - ay - ey * t));
                if (ay > y) != (by > y) && x < ex * (y - ay) / ey + ax {
                    inside = !inside;
                }
                j = i;
            }
            if inside { -d } else { d }
        });
    }

    pub fn crown(&mut self, x: f32, y: f32, s: f32) {
        const P: [(f32, f32); 7] = [
            (-0.5, 0.0),
            (-0.6, -0.7),
            (-0.25, -0.35),
            (0.0, -0.85),
            (0.25, -0.35),
            (0.6, -0.7),
            (0.5, 0.0),
        ];
        let at = |k: f32, up: f32| P.map(|(u, v)| (x + u * s * k, y + (v * k + up) * s));
        self.shape(&at(1.28, 0.1), INK, 1.0);
        self.shape(&at(1.0, 0.0), GOLD, 1.0);
    }

    pub fn fish(&mut self, x: f32, y: f32, s: f32) {
        const SKIN: Rgb = [255, 157, 60];
        for (grow, c) in [(0.1, INK), (0.0, SKIN)] {
            let (rx, ry) = (s * (0.6 + grow), s * (0.34 + grow));
            let tail = [
                (x - s * (0.4 - grow), y),
                (x - s * (0.95 + grow), y - s * (0.34 + grow)),
                (x - s * (0.95 + grow), y + s * (0.34 + grow)),
            ];
            self.shape(&tail, c, 1.0);
            self.fill([x - rx, y - ry, x + rx, y + ry], c, 1.0, |px, py| {
                (((px - x) / rx).hypot((py - y) / ry) - 1.0) * ry
            });
        }
        self.disc(x + s * 0.32, y - s * 0.07, (s * 0.07).max(1.0), INK, 1.0);
    }

    /// 字的中心放在 `x`、`y`。`edge` 是深色描边多宽，0 就不描。
    pub fn words(&mut self, m: &Mask, x: f32, y: f32, edge: i32, c: Rgb, a: f32) {
        let (l, t) = (
            (x - m.width as f32 / 2.0).round() as i32,
            (y - m.height as f32 / 2.0).round() as i32,
        );
        let area = RectI32::new(l - edge, t - edge, l + m.width + edge, t + m.height + edge);
        let Some(area) = self.touch(area) else {
            return;
        };
        let at = |x: i32, y: i32| {
            if x < 0 || y < 0 || x >= m.width || y >= m.height {
                0
            } else {
                m.alpha[(y * m.width + x) as usize]
            }
        };
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let (mx, my) = (x - l, y - t);
                if edge > 0 {
                    let mut most = 0;
                    for dy in -edge..=edge {
                        for dx in -edge..=edge {
                            if dx * dx + dy * dy <= edge * edge + 1 {
                                most = most.max(at(mx + dx, my + dy));
                            }
                        }
                    }
                    self.blend(x, y, INK, f32::from(most) / 255.0 * a);
                }
                self.blend(x, y, c, f32::from(at(mx, my)) / 255.0 * a);
            }
        }
    }

    /// 把一张画好的动物放上去，左上角在 `x`、`y`。
    pub fn picture(&mut self, bgra: &[u8], side: i32, x: i32, y: i32, a: f32) {
        let Some(area) = self.touch(RectI32::new(x, y, x + side, y + side)) else {
            return;
        };
        let a = a * self.fade;
        for py in area.top..area.bottom {
            let from = ((py - y) * side + area.left - x) as usize * 4;
            let to = (py * self.width + area.left) as usize * 4;
            let n = (area.right - area.left) as usize * 4;
            let rows = self.px[to..to + n]
                .chunks_exact_mut(4)
                .zip(bgra[from..from + n].chunks_exact(4));
            for (d, s) in rows {
                if s[3] == 0 {
                    continue;
                }
                let keep = 1.0 - f32::from(s[3]) / 255.0 * a;
                for (d, s) in d.iter_mut().zip(s) {
                    *d = (f32::from(*s) * a + f32::from(*d) * keep + 0.5) as u8;
                }
            }
        }
    }
}

/// 把挨着的脏区并起来：不超过 `most` 块，并起来以后也不会漏。
pub fn merge(rects: &mut Vec<RectI32>, most: usize) {
    let area = |r: &RectI32| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    let join = |a: &RectI32, b: &RectI32| {
        RectI32::new(
            a.left.min(b.left),
            a.top.min(b.top),
            a.right.max(b.right),
            a.bottom.max(b.bottom),
        )
    };
    let mut i = 0;
    while i < rects.len() {
        let mut j = i + 1;
        while j < rects.len() {
            let both = join(&rects[i], &rects[j]);
            // 并起来比分开画还省，就并。
            if area(&both) <= area(&rects[i]) + area(&rects[j]) + 4096 {
                rects[i] = both;
                rects.swap_remove(j);
                j = i + 1;
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    while rects.len() > most {
        let (mut best, mut at) = (i64::MAX, (0, 1));
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let more = area(&join(&rects[i], &rects[j])) - area(&rects[i]) - area(&rects[j]);
                if more < best {
                    (best, at) = (more, (i, j));
                }
            }
        }
        rects[at.0] = join(&rects[at.0], &rects[at.1]);
        rects.swap_remove(at.1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::rules::Random;
    use super::*;

    #[test]
    fn drawing_stays_inside_the_sheet_and_inside_the_touched_places() {
        let (w, h) = (90, 60);
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut touched = Vec::new();
        let m = Mask {
            width: 20,
            height: 10,
            alpha: vec![200; 200],
        };
        let mut r = Random::new(1);
        for _ in 0..400 {
            let mut s = Sheet {
                width: w,
                height: h,
                px: &mut px,
                fade: 1.0,
                touched: &mut touched,
            };
            let (x, y) = (
                r.roll() as f32 * 150.0 - 30.0,
                r.roll() as f32 * 120.0 - 30.0,
            );
            s.disc(x, y, 9.0, RED, 0.5);
            s.star(x, y, 12.0, x, GOLD, 1.0);
            s.ring((x, y), 14.0, 4.0, 0.6, WHITE, 1.0);
            s.bar(x, y, 40.0, 5.0, 0.3, RED);
            s.crown(x, y, 18.0);
            s.fish(x, y, 20.0);
            s.words(&m, x, y, 2, WHITE, 1.0);
            s.picture(&[50; 12 * 12 * 4], 12, x as i32, y as i32, 0.7);
        }
        for (i, p) in px.chunks_exact(4).enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            assert!(p[..3].iter().all(|c| *c <= p[3]), "要保持预乘");
            if p[3] > 0 {
                assert!(touched.iter().any(|r| r.contains(x, y)));
            }
        }
    }

    #[test]
    fn merged_places_cover_everything_that_was_there() {
        let mut r = Random::new(8);
        for round in 0..60 {
            let old: Vec<RectI32> = (0..round)
                .map(|_| {
                    let (x, y) = ((r.roll() * 900.0) as i32, (r.roll() * 500.0) as i32);
                    RectI32::new(x, y, x + 10 + (r.roll() * 90.0) as i32, y + 20)
                })
                .collect();
            let mut new = old.clone();
            merge(&mut new, 6);
            assert!(new.len() <= 6);
            for o in &old {
                let inside = |n: &RectI32| {
                    n.left <= o.left && n.top <= o.top && n.right >= o.right && n.bottom >= o.bottom
                };
                assert!(new.iter().any(inside));
            }
        }
    }
}
