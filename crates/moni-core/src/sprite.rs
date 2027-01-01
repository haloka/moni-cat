//! 把当前这一帧和影子画到预乘 BGRA 画布上。

#[cfg(test)]
use crate::brain::Frame;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::skin::Skin;
use crate::stage::{Shot, Stage};

/// 素材里猫坐着的高度。
const SOURCE_HEIGHT: f32 = 300.0;
/// 画布边长是猫身的几倍；脚底离画布底边多远（按猫身算）。
const CANVAS_RATIO: f32 = 2.0;
const FEET_FROM_BOTTOM: f32 = 0.24;
/// 透明度低于它的光晕、细边和影子不接鼠标。
const HIT_ALPHA: u8 = 128;
/// 浅色桌面上看得清用的深色细边（BGR）和浓度。
const EDGE_BGR: [f32; 3] = [34.0 / 255.0, 16.0 / 255.0, 26.0 / 255.0];
const EDGE_ALPHA: f32 = 0.42;
const SHADOW_ALPHA: f32 = 0.27;
/// 呼吸的最小变化是 1/4 像素，变化更小就不重画。
const BREATH_STEPS: f32 = 4.0;
/// 眼睛偏向和淡入淡出都分成这么多级。
const LEVELS: f64 = 16.0;
const STARS: usize = 5;
const STAR_STEPS: f64 = 96.0;
const STAR_BGR: [f32; 3] = [0.62, 0.91, 1.0];
/// 这几张是只有眼睛的图层，不描边。
const EYES: std::ops::Range<usize> = 130..135;

/// 缩放好的一帧，带细边。
#[derive(Clone)]
struct Scaled {
    width: i32,
    height: i32,
    /// 左上角相对脚底中点。
    left: i32,
    top: i32,
    bgra: Vec<[u8; 4]>,
    solid: Vec<u8>,
}

/// 解码成预乘 BGRA。
fn decode(png_bytes: &[u8]) -> Result<(usize, usize, Vec<[f32; 4]>), String> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png_bytes))
        .read_info()
        .map_err(|e| format!("读取猫素材失败: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("猫素材过大")?];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("解码猫素材失败: {e}"))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("猫素材必须是 8 位 RGBA".to_owned());
    }
    let pixels = buf[..info.buffer_size()]
        .chunks_exact(4)
        .map(|p| {
            let a = f32::from(p[3]) / 255.0;
            let c = |v: u8| f32::from(v) / 255.0 * a;
            [c(p[2]), c(p[1]), c(p[0]), a]
        })
        .collect();
    Ok((info.width as usize, info.height as usize, pixels))
}

/// 每个目标像素覆盖的源像素和权重。目标坐标以脚底为原点，所有帧落在同一套网格上，换帧时不会抖。
fn spans(first: i32, count: usize, offset: f32, len: usize, k: f32) -> Vec<Vec<(usize, f32)>> {
    (0..count)
        .map(|d| {
            let a = (first + d as i32) as f32 / k - offset;
            let b = a + 1.0 / k;
            let from = a.floor().max(0.0) as usize;
            let to = b.ceil().clamp(0.0, len as f32) as usize;
            (from..to)
                .map(|s| {
                    let cover = b.min((s + 1) as f32) - a.max(s as f32);
                    (s, cover.max(0.0) * k)
                })
                .collect()
        })
        .collect()
}

fn scale_frame(skin: Skin, index: usize, size_px: u32) -> Result<Scaled, String> {
    let (bytes, off_x, off_y) = skin.frame(index);
    let (sw, sh, src) = decode(bytes)?;
    let k = size_px as f32 / SOURCE_HEIGHT;
    let edge = (size_px as f32 / 110.0).round().max(1.0) as i32;
    let pad = edge + 1;

    let range = |off: i32, len: usize| {
        let first = (off as f32 * k).floor() as i32 - pad;
        let last = ((off as f32 + len as f32) * k).ceil() as i32 + pad;
        (first, (last - first) as usize)
    };
    let (left, w) = range(off_x, sw);
    let (top, h) = range(off_y, sh);
    let cols = spans(left, w, off_x as f32, sw, k);
    let rows = spans(top, h, off_y as f32, sh, k);

    let mut mid = vec![[0.0f32; 4]; w * sh];
    for y in 0..sh {
        for (x, span) in cols.iter().enumerate() {
            for &(sx, wt) in span {
                add(&mut mid[y * w + x], src[y * sw + sx], wt);
            }
        }
    }
    let mut out = vec![[0.0f32; 4]; w * h];
    for (y, span) in rows.iter().enumerate() {
        for &(sy, wt) in span {
            for x in 0..w {
                add(&mut out[y * w + x], mid[sy * w + x], wt);
            }
        }
    }

    let solid = out.iter().map(|p| to_u8(p[3])).collect();
    let rim = if EYES.contains(&index) {
        vec![0.0; w * h]
    } else {
        rim_mask(&out, w, h, edge)
    };
    let bgra = out
        .iter()
        .zip(rim)
        .map(|(p, r)| {
            let under = r * EDGE_ALPHA * (1.0 - p[3]);
            let a = to_u8(p[3] + under);
            let c = |i: usize| to_u8(p[i] + EDGE_BGR[i] * under).min(a);
            [c(0), c(1), c(2), a]
        })
        .collect();
    Ok(Scaled {
        width: w as i32,
        height: h as i32,
        left,
        top,
        bgra,
        solid,
    })
}

/// 猫的轮廓往外扩 `edge` 像素再略微模糊；胡须和光晕这类半透明部分扩得淡一些。
fn rim_mask(px: &[[f32; 4]], w: usize, h: usize, edge: i32) -> Vec<f32> {
    let mut m: Vec<f32> = px
        .iter()
        .map(|p| if p[3] > 0.59 { 1.0 } else { p[3] * 0.6 })
        .collect();
    let at = |v: &[f32], x: i32, y: i32| {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            0.0
        } else {
            v[y as usize * w + x as usize]
        }
    };
    let sweep = |v: &[f32], f: &dyn Fn(f32, f32, f32) -> f32| {
        let mut out = v.to_vec();
        for (dx, dy) in [(1, 0), (0, 1)] {
            let prev = out.clone();
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    out[y as usize * w + x as usize] = f(
                        at(&prev, x - dx, y - dy),
                        at(&prev, x, y),
                        at(&prev, x + dx, y + dy),
                    );
                }
            }
        }
        out
    };
    for _ in 0..edge {
        m = sweep(&m, &|a, b, c| a.max(b).max(c));
    }
    sweep(&m, &|a, b, c| (a + 2.0 * b + c) * 0.25)
}

/// 把正方形 PNG 缩成 `side` 像素的图标，输出非预乘 BGRA（系统图标要这种格式）。
pub fn icon(png_bytes: &[u8], side: usize) -> Result<Vec<u8>, String> {
    let (w, h, src) = decode(png_bytes)?;
    if w != h || side == 0 {
        return Err("图标素材必须是正方形".to_owned());
    }
    let lines = spans(0, side, 0.0, w, side as f32 / w as f32);
    let mut out = Vec::with_capacity(side * side * 4);
    for row in &lines {
        for column in &lines {
            let mut p = [0.0; 4];
            for &(y, wy) in row {
                for &(x, wx) in column {
                    add(&mut p, src[y * w + x], wx * wy);
                }
            }
            let a = p[3].max(1e-4);
            out.extend([
                to_u8(p[0] / a),
                to_u8(p[1] / a),
                to_u8(p[2] / a),
                to_u8(p[3]),
            ]);
        }
    }
    Ok(out)
}

fn add(dst: &mut [f32; 4], src: [f32; 4], weight: f32) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += s * weight;
    }
}

fn to_u8(v: f32) -> u8 {
    (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// 一次把所有帧都缩放好，多线程分摊，换大小或跨屏时不卡。
fn scale_all(skin: Skin, size_px: u32) -> Result<Vec<Scaled>, String> {
    let count = skin.count();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(1, 8));
    let chunk = count.div_ceil(workers);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..count)
            .step_by(chunk)
            .map(|from| {
                scope.spawn(move || {
                    (from..(from + chunk).min(count))
                        .map(|i| scale_frame(skin, i, size_px))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        let mut all = Vec::with_capacity(count);
        for h in handles {
            all.extend(h.join().map_err(|_| "缩放素材的线程崩溃")??);
        }
        Ok(all)
    })
}

/// 一帧要画的内容；相同就不用重画。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pose {
    pub skin: Skin,
    pub size_px: u32,
    shot: Shot,
    /// 正在淡出的上一个画面，和新画面占的份额（0～16）。
    fading: Option<(Shot, u8)>,
    /// 眼睛偏向，-16～16，屏幕方向。
    gaze: (i8, i8),
    /// 头顶转圈的星星转到哪了（一圈 96 级）。
    stars: Option<u8>,
    /// 离地高度（像素）。
    lift_px: u32,
    /// 头顶升降了多少（呼吸、压扁、拉长），单位 1/4 像素。
    rise: i32,
}

impl Pose {
    pub fn new(
        skin: Skin,
        size_px: u32,
        stage: &Stage,
        lift: f64,
        breath: f64,
        stars: Option<f64>,
    ) -> Self {
        let size = f64::from(size_px);
        let shot = stage.shot();
        let fading = stage
            .fading()
            .map(|(from, share)| (from, (share * LEVELS).round() as u8));
        let moving_eyes = |s: Shot| s.frame.eyes().is_some();
        let level = |v: f64| (v.clamp(-1.0, 1.0) * LEVELS).round() as i8;
        Self {
            skin,
            size_px,
            shot,
            fading,
            gaze: if moving_eyes(shot) || fading.is_some_and(|f| moving_eyes(f.0)) {
                (level(stage.gaze.0), level(stage.gaze.1))
            } else {
                (0, 0)
            },
            stars: stars.map(|turn| (turn.rem_euclid(1.0) * STAR_STEPS) as u8),
            lift_px: (lift * size).round() as u32,
            rise: ((breath + stage.stretch()) * size * f64::from(BREATH_STEPS)).round() as i32,
        }
    }
}

type Frames = Arc<Vec<Scaled>>;
type Known = (Skin, u32, Weak<Vec<Scaled>>);

/// 同一个角色、同一个大小只缩放一次，几只动物共用；没人用了就释放。
fn frames_of(skin: Skin, size_px: u32) -> Result<Frames, String> {
    static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.retain(|k| k.2.strong_count() > 0);
    let same = known.iter().find(|k| (k.0, k.1) == (skin, size_px));
    if let Some(frames) = same.and_then(|k| k.2.upgrade()) {
        return Ok(frames);
    }
    let frames = Arc::new(scale_all(skin, size_px)?);
    known.push((skin, size_px, Arc::downgrade(&frames)));
    Ok(frames)
}

#[derive(Default)]
pub struct Canvas {
    skin: Skin,
    size_px: u32,
    frames: Frames,
    pub side: u32,
    pub bgra: Vec<u8>,
    solid: Vec<u8>,
    /// 淡入淡出时两个画面各画一张，再混合。
    layers: [Layer; 2],
}

/// 一张画好的猫（不含影子）。
#[derive(Default)]
struct Layer {
    bgra: Vec<u8>,
    solid: Vec<u8>,
}

/// 画到画布上的位置和变形。
#[derive(Clone, Copy)]
struct Placement {
    side: i32,
    feet_x: i32,
    ground: i32,
    stretch: f32,
    flip: bool,
    /// 在素材方向上的平移（像素，朝右为正），只用于眼睛。
    shift: (f32, f32),
}

impl Canvas {
    /// 猫身中心在画布里的位置（离地高度为 0 时）。
    pub fn body_center(size_px: u32) -> (i32, i32) {
        let feet = feet(size_px);
        (feet.0, feet.1 - (size_px as f32 * 0.5).round() as i32)
    }

    pub fn hit(&self, x: i32, y: i32) -> bool {
        let side = self.side as i32;
        x >= 0 && y >= 0 && x < side && y < side && self.solid[(y * side + x) as usize] >= HIT_ALPHA
    }

    pub fn draw(&mut self, pose: Pose) -> Result<(), String> {
        if (self.skin, self.size_px) != (pose.skin, pose.size_px) || self.frames.is_empty() {
            self.frames = frames_of(pose.skin, pose.size_px)?;
            (self.skin, self.size_px) = (pose.skin, pose.size_px);
        }
        self.side = canvas_side(pose.size_px);
        let side = self.side as i32;
        let area = (side * side) as usize;
        let size = pose.size_px as f32;
        let (fx, fy) = feet(pose.size_px);
        let place = Placement {
            side,
            feet_x: fx,
            ground: fy - pose.lift_px as i32,
            stretch: 1.0 + pose.rise as f32 / BREATH_STEPS / size,
            flip: false,
            shift: (0.0, 0.0),
        };

        reset(&mut self.bgra, area * 4);
        reset(&mut self.solid, area);
        draw_shadow(&mut self.bgra, side, (fx, fy), size, pose.lift_px as f32);

        let stars = pose.stars.map(|turn| {
            let head = star_center(pose.shot, size);
            let center = (fx as f32 + head.0, place.ground as f32 - head.1);
            (center, f32::from(turn) / STAR_STEPS as f32)
        });
        if let Some((center, turn)) = stars {
            draw_stars(&mut self.bgra, side, center, size, turn, false);
        }

        let Some((from, share)) = pose.fading else {
            let mut out = Layer {
                bgra: std::mem::take(&mut self.bgra),
                solid: std::mem::take(&mut self.solid),
            };
            paint_shot(
                &self.frames,
                pose.skin,
                pose.shot,
                pose.gaze,
                size,
                place,
                &mut out,
            );
            self.bgra = out.bgra;
            self.solid = out.solid;
            if let Some((center, turn)) = stars {
                draw_stars(&mut self.bgra, side, center, size, turn, true);
            }
            return Ok(());
        };

        for (layer, shot) in self.layers.iter_mut().zip([from, pose.shot]) {
            reset(&mut layer.bgra, area * 4);
            reset(&mut layer.solid, area);
            paint_shot(&self.frames, pose.skin, shot, pose.gaze, size, place, layer);
        }
        let [old, new] = &self.layers;
        let t = f32::from(share) / LEVELS as f32;
        let mix = |a: u8, b: u8| f32::from(a) + (f32::from(b) - f32::from(a)) * t;
        for i in 0..area {
            self.solid[i] = mix(old.solid[i], new.solid[i]) as u8;
            let p = i * 4..i * 4 + 4;
            let (a, b) = (&old.bgra[p.clone()], &new.bgra[p.clone()]);
            if a[3] == 0 && b[3] == 0 {
                continue;
            }
            let src = [
                mix(a[0], b[0]),
                mix(a[1], b[1]),
                mix(a[2], b[2]),
                mix(a[3], b[3]),
            ];
            over(&mut self.bgra[p], src);
        }
        if let Some((center, turn)) = stars {
            draw_stars(&mut self.bgra, side, center, size, turn, true);
        }
        Ok(())
    }
}

fn reset(v: &mut Vec<u8>, len: usize) {
    v.clear();
    v.resize(len, 0);
}

/// 把预乘颜色盖到已有像素上。
fn over(dst: &mut [u8], src: [f32; 4]) {
    let keep = 1.0 - src[3] / 255.0;
    for (d, s) in dst.iter_mut().zip(src) {
        *d = (s + f32::from(*d) * keep + 0.5) as u8;
    }
    let alpha = dst[3];
    for d in &mut dst[..3] {
        *d = (*d).min(alpha);
    }
}

/// 画一个画面；眼睛单独一层的再把眼睛画上去。
fn paint_shot(
    frames: &[Scaled],
    skin: Skin,
    shot: Shot,
    gaze: (i8, i8),
    size: f32,
    place: Placement,
    out: &mut Layer,
) {
    let place = Placement {
        flip: shot.flip,
        ..place
    };
    // 刚换角色时，正在淡出的可能是上一个角色的专属动作，这个角色没有。
    let sprite = frames.get(shot.frame.index()).unwrap_or(&frames[0]);
    paint(sprite, place, out);
    if let Some((index, limits)) = shot.frame.eyes() {
        let limits = limits.map(|v| v * skin.gaze());
        paint(
            &frames[index],
            Placement {
                shift: eye_shift(gaze, shot.flip, limits, size),
                ..place
            },
            out,
        );
    }
}

/// 眼睛在素材方向上移动多少像素。猫朝左时素材是翻转的，横向要反过来。
fn eye_shift(gaze: (i8, i8), flip: bool, limits: [f64; 4], size: f32) -> (f32, f32) {
    let k = f64::from(size / SOURCE_HEIGHT) / LEVELS;
    let x = f64::from(if flip { -gaze.0 } else { gaze.0 });
    let y = f64::from(gaze.1);
    let [back, front, up, down] = limits;
    (
        (x * k * if x < 0.0 { back } else { front }) as f32,
        (y * k * if y < 0.0 { up } else { down }) as f32,
    )
}

/// 以脚底为准上下伸缩，亚像素平移用双线性插值。
fn paint(sprite: &Scaled, p: Placement, out: &mut Layer) {
    let get = |r: i32, c: i32| {
        if r < 0 || c < 0 || r >= sprite.height || c >= sprite.width {
            ([0.0; 4], 0.0)
        } else {
            let i = (r * sprite.width + c) as usize;
            (sprite.bgra[i].map(f32::from), f32::from(sprite.solid[i]))
        }
    };
    let blend = |a: ([f32; 4], f32), b: ([f32; 4], f32), t: f32| {
        let mut c = a.0;
        for (x, y) in c.iter_mut().zip(b.0) {
            *x += (y - *x) * t;
        }
        (c, a.1 + (b.1 - a.1) * t)
    };
    let shift = p.shift.0.floor();
    let tx = p.shift.0 - shift;
    for y in 0..p.side {
        let row = ((y - p.ground) as f32 + 0.5) / p.stretch - 0.5 - sprite.top as f32 - p.shift.1;
        let r0 = row.floor();
        let ty = row - r0;
        let r0 = r0 as i32;
        if r0 < -1 || r0 >= sprite.height {
            continue;
        }
        for c in 0..=sprite.width {
            // 目标列 c 取素材第 c-1 和 c 列，按平移的小数部分混合。
            if tx == 0.0 && c == sprite.width {
                break;
            }
            let column = sprite.left + c + shift as i32;
            let x = p.feet_x + if p.flip { -column - 1 } else { column };
            if x < 0 || x >= p.side {
                continue;
            }
            let at = |r: i32| {
                if tx == 0.0 {
                    get(r, c)
                } else {
                    blend(get(r, c), get(r, c - 1), tx)
                }
            };
            let (color, solid) = if ty > 0.0 {
                blend(at(r0), at(r0 + 1), ty)
            } else {
                at(r0)
            };
            if color[3] <= 0.0 {
                continue;
            }
            let i = (y * p.side + x) as usize;
            over(&mut out.bgra[i * 4..i * 4 + 4], color);
            out.solid[i] = out.solid[i].max((solid + 0.5) as u8);
        }
    }
}

fn canvas_side(size_px: u32) -> u32 {
    (size_px as f32 * CANVAS_RATIO).round() as u32
}

/// 脚底中点在画布里的位置。
fn feet(size_px: u32) -> (i32, i32) {
    let side = canvas_side(size_px);
    (
        side as i32 / 2,
        (side as f32 - size_px as f32 * FEET_FROM_BOTTOM).round() as i32,
    )
}

/// 晕的时候，星星绕着头顶哪里转：相对脚底往右、往上多少像素。
fn star_center(shot: Shot, size: f32) -> (f32, f32) {
    if matches!(shot.frame, crate::brain::Frame::Trip(_)) {
        // 趴着时头在身子前面，也低。
        let x = size * 0.30;
        (if shot.flip { -x } else { x }, size * 0.60)
    } else {
        (0.0, size * 0.98)
    }
}

/// 五颗四角星绕头顶转。`front` 为假画转到头后面的，为真画前面的。
fn draw_stars(bgra: &mut [u8], side: i32, center: (f32, f32), size: f32, turn: f32, front: bool) {
    for i in 0..STARS {
        let angle = (turn + i as f32 / STARS as f32) * std::f32::consts::TAU;
        let depth = angle.sin();
        if (depth >= 0.0) != front {
            continue;
        }
        let x = center.0 + angle.cos() * size * 0.36;
        let y = center.1 + depth * size * 0.09;
        let r = size * 0.095 * (0.85 + 0.2 * depth);
        let reach = (r * 1.6).ceil() as i32;
        for py in (y as i32 - reach).max(0)..(y as i32 + reach + 1).min(side) {
            for px in (x as i32 - reach).max(0)..(x as i32 + reach + 1).min(side) {
                let (dx, dy) = ((px as f32 + 0.5 - x).abs(), (py as f32 + 0.5 - y).abs());
                // 四角星：往四个尖收的凹边。
                let shape = |r: f32| {
                    let f = (dx / r).sqrt() + (dy / r).sqrt();
                    ((1.0 - f) * r * 0.55).clamp(0.0, 1.0)
                };
                let star = shape(r);
                let edge = shape(r * 1.3) * 0.5;
                let glow = (1.0 - dx.hypot(dy) / (r * 1.5)).max(0.0).powi(2) * 0.35;
                let i = ((py * side + px) * 4) as usize;
                let dst = &mut bgra[i..i + 4];
                over(dst, tint(EDGE_BGR, edge));
                over(dst, tint(STAR_BGR, glow));
                over(dst, tint(STAR_BGR, star));
            }
        }
    }
}

/// 某个颜色按浓度变成预乘值（0～255）。
fn tint(bgr: [f32; 3], alpha: f32) -> [f32; 4] {
    let a = alpha * 255.0;
    [bgr[0] * a, bgr[1] * a, bgr[2] * a, a]
}

/// 椭圆影子：离地越高越小、越淡、越虚。
fn draw_shadow(bgra: &mut [u8], side: i32, feet: (i32, i32), size: f32, lift: f32) {
    let h = (lift / (size * 0.35)).clamp(0.0, 1.0);
    let rx = size * 0.44 * (1.0 - 0.3 * h);
    let ry = size * 0.10 * (1.0 - 0.3 * h);
    let alpha = SHADOW_ALPHA * (1.0 - 0.7 * h);
    let blur = 0.35 * (1.0 + 2.0 * h);
    let reach = 1.0 + blur;
    let cy = feet.1 as f32 - size * 0.02;
    let y0 = ((cy - ry * reach).floor() as i32).max(0);
    let y1 = ((cy + ry * reach).ceil() as i32).min(side);
    for y in y0..y1 {
        for x in 0..side {
            let nx = (x as f32 + 0.5 - feet.0 as f32) / rx;
            let ny = (y as f32 + 0.5 - cy) / ry;
            let t = ((reach - nx.hypot(ny)) / (2.0 * blur)).clamp(0.0, 1.0);
            bgra[((y * side + x) * 4 + 3) as usize] = to_u8(alpha * t * t * (3.0 - 2.0 * t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{View, all_frames};

    fn pose(skin: Skin, size: u32, frame: Frame, right: bool, lift: f64, breath: f64) -> Pose {
        Pose::new(
            skin,
            size,
            &Stage::new(Shot::new(frame, right)),
            lift,
            breath,
            None,
        )
    }

    fn draw(
        c: &mut Canvas,
        skin: Skin,
        size: u32,
        frame: Frame,
        right: bool,
        lift: f64,
        breath: f64,
    ) {
        c.draw(pose(skin, size, frame, right, lift, breath))
            .unwrap();
    }

    /// 每个角色配每种大小。
    fn skins<const N: usize>(sizes: [u32; N]) -> impl Iterator<Item = (Skin, u32)> {
        Skin::ALL
            .into_iter()
            .flat_map(move |skin| sizes.map(|size| (skin, size)))
    }

    fn rows(c: &Canvas, min: usize) -> (i32, i32) {
        let side = c.side as i32;
        let wide = |y: &i32| (0..side).filter(|&x| c.hit(x, *y)).count() >= min;
        (
            (0..side).find(wide).unwrap(),
            (0..side).rev().find(wide).unwrap(),
        )
    }

    #[test]
    fn frame_order_matches_the_asset_list() {
        let all = all_frames();
        let eyes: Vec<usize> = all.iter().filter_map(|f| f.eyes()).map(|e| e.0).collect();
        assert_eq!(eyes, EYES.collect::<Vec<_>>());
        for skin in Skin::ALL {
            // 专属动作排在最后，每一张都用得上。
            let used: std::collections::BTreeSet<u8> = skin
                .specials()
                .iter()
                .flat_map(|shots| shots.iter().map(|s| s.0))
                .collect();
            assert!(used.iter().copied().eq(0..used.len() as u8), "{skin:?}");
            assert_eq!(
                skin.count(),
                all.len() + eyes.len() + used.len(),
                "{skin:?}"
            );
            if let Some(&i) = used.last() {
                assert_eq!(Frame::Special(i).index(), skin.count() - 1, "{skin:?}");
            }
        }
        // 眼睛图层夹在中间，其余画面依次排开。
        let places = (0..).filter(|i| !EYES.contains(i));
        for (i, f) in places.zip(&all) {
            assert_eq!(f.index(), i, "{f:?}");
        }
    }

    #[test]
    fn no_frame_is_cut_off_by_the_canvas() {
        let mut c = Canvas::default();
        for (skin, size) in skins([56, 80, 120]) {
            let specials = skin.specials().iter().copied().flatten();
            let specials = specials.map(|s| Frame::Special(s.0));
            for frame in all_frames().into_iter().chain(specials) {
                let lift = match frame {
                    Frame::Jump(1 | 2) => 0.42,
                    Frame::Held(_) => 0.14,
                    Frame::Hunt(2) => 0.30,
                    Frame::Anime(crate::anime::Anime::Puff, 0) => 0.28,
                    Frame::Trip(0 | 1) => 0.12,
                    Frame::Trick(crate::trick::Trick::Balloon, _) => 0.18,
                    _ => 0.0,
                };
                for right in [true, false] {
                    draw(
                        &mut c,
                        skin,
                        size,
                        frame,
                        right,
                        lift,
                        if lift > 0.3 { 0.0 } else { 0.12 },
                    );
                    let side = c.side as usize;
                    for i in 0..side {
                        for (x, y) in [(i, 0), (i, side - 1), (0, i), (side - 1, i)] {
                            let a = c.bgra[(y * side + x) * 4 + 3];
                            assert_eq!(a, 0, "{skin:?} {frame:?} {size} right={right} ({x},{y})");
                        }
                    }
                    let ok = |p: &[u8]| p[..3].iter().all(|v| *v <= p[3]);
                    assert!(c.bgra.chunks_exact(4).all(ok), "{skin:?} {frame:?} {size}");
                }
            }
        }
    }

    #[test]
    fn sitting_cat_has_the_requested_height_and_stands_on_the_ground() {
        let mut c = Canvas::default();
        for (skin, size) in skins([56, 80, 120, 216]) {
            for view in [View::Front, View::Quarter, View::Side] {
                draw(&mut c, skin, size, Frame::Sit(view), true, 0.0, 0.0);
                let (top, bottom) = rows(&c, 3);
                let tol = 3 + size as i32 / 30;
                let height = bottom - top + 1;
                assert!(
                    (height - size as i32).abs() <= tol,
                    "{skin:?} {view:?} {size}: {height}"
                );
                assert!(
                    (bottom + 1 - feet(size).1).abs() <= 2,
                    "{skin:?} {view:?} {size}: {bottom}"
                );
            }
        }
    }

    #[test]
    fn switching_the_skin_redraws_at_the_same_size() {
        let mut c = Canvas::default();
        let mut image = |skin| {
            draw(&mut c, skin, 80, Frame::Happy, true, 0.0, 0.0);
            c.bgra.clone()
        };
        let cat = image(Skin::Cat);
        assert_ne!(cat, image(Skin::Frog));
        assert_ne!(cat, image(Skin::Rabbit));
        assert_ne!(image(Skin::Frog), image(Skin::Rabbit));
        assert_ne!(image(Skin::Frog), image(Skin::Plush));
        assert_eq!(cat, image(Skin::Cat));
        for skin in Skin::ALL {
            assert_eq!(icon(skin.tray_png(), 16).unwrap().len(), 16 * 16 * 4);
        }
    }

    #[test]
    fn flipping_mirrors_side_views_only() {
        let mut c = Canvas::default();
        let mut image = |frame, right| {
            draw(&mut c, Skin::Cat, 80, frame, right, 0.0, 0.0);
            c.solid.clone()
        };
        assert_eq!(image(Frame::Happy, true), image(Frame::Happy, false));
        let (a, b) = (image(Frame::Loaf, true), image(Frame::Loaf, false));
        assert_ne!(a, b);
        let mirrored: Vec<u8> = a
            .chunks(160)
            .flat_map(|r| r.iter().rev().copied())
            .collect();
        assert_eq!(mirrored, b);
    }

    #[test]
    fn breathing_moves_the_head_but_not_the_feet() {
        let mut c = Canvas::default();
        let mut span = |breath| {
            draw(&mut c, Skin::Cat, 120, Frame::Sleep, true, 0.0, breath);
            rows(&c, 3)
        };
        let (rest, inhale) = (span(0.0), span(0.03));
        assert!(inhale.0 < rest.0, "{rest:?} {inhale:?}");
        assert!((inhale.1 - rest.1).abs() <= 1, "{rest:?} {inhale:?}");
    }

    /// 眼睛像素（鲜艳、不透明）的中心和个数。只看脸的下半部，避开内耳和描边。
    fn eye_center(c: &Canvas, plain: &Canvas) -> (f64, f64, usize) {
        let side = c.side as usize;
        let (mut x, mut y, mut n) = (0.0, 0.0, 0usize);
        for i in 0..side * side {
            let (a, b) = (&c.bgra[i * 4..i * 4 + 4], &plain.bgra[i * 4..i * 4 + 4]);
            // 和“只画脸”的差别就是眼睛。
            if (0..3).any(|k| a[k].abs_diff(b[k]) > 60) {
                x += (i % side) as f64;
                y += (i / side) as f64;
                n += 1;
            }
        }
        (x / n.max(1) as f64, y / n.max(1) as f64, n)
    }

    #[test]
    fn eyes_move_toward_the_cursor_on_screen_and_stay_on_the_face() {
        let frames = || all_frames().into_iter().filter(|f| f.eyes().is_some());
        for (skin, size) in skins([160]) {
            for (frame, right) in frames().flat_map(|f| [(f, true), (f, false)]) {
                let mut face = Canvas::default();
                let base = pose(skin, size, frame, right, 0.0, 0.0);
                face.draw(base).unwrap();
                let index = frame.eyes().unwrap().0;
                Arc::make_mut(&mut face.frames)[index].bgra.fill([0; 4]);
                face.draw(base).unwrap();

                let look = |gaze| {
                    let mut c = Canvas::default();
                    c.draw(Pose { gaze, ..base }).unwrap();
                    for (i, p) in c.bgra.chunks_exact(4).enumerate() {
                        let old = &face.bgra[i * 4..i * 4 + 4];
                        if (0..3).any(|k| p[k].abs_diff(old[k]) > 60) {
                            assert!(
                                face.solid[i] > 250,
                                "{skin:?} {frame:?} 眼睛跑出脸外 {gaze:?}"
                            );
                        }
                    }
                    eye_center(&c, &face)
                };
                let mid = look((0, 0));
                assert!(mid.2 > 40, "{skin:?} {frame:?} 没画出眼睛");
                for gaze in [
                    (16i8, 0i8),
                    (-16, 0),
                    (0, 16),
                    (0, -16),
                    (11, 11),
                    (-11, -11),
                ] {
                    let at = look(gaze);
                    let (dx, dy) = (at.0 - mid.0, at.1 - mid.1);
                    let along = dx * f64::from(gaze.0) + dy * f64::from(gaze.1);
                    assert!(
                        along > 8.0,
                        "{skin:?} {frame:?} right={right} {gaze:?}: {dx:.1},{dy:.1}"
                    );
                }
            }
        }
    }

    #[test]
    fn stars_circle_the_head_inside_the_canvas_without_catching_the_mouse() {
        for (frame, right) in [
            (Frame::Dizzy, true),
            (Frame::Trip(3), true),
            (Frame::Trip(3), false),
        ] {
            let base = pose(Skin::Cat, 80, frame, right, 0.0, 0.0);
            let mut plain = Canvas::default();
            plain.draw(base).unwrap();
            let mut seen = std::collections::BTreeSet::new();
            for step in (0..96).step_by(8) {
                let mut c = Canvas::default();
                c.draw(Pose {
                    stars: Some(step),
                    ..base
                })
                .unwrap();
                assert_eq!(c.solid, plain.solid);
                let side = c.side as usize;
                let lit = c
                    .bgra
                    .iter()
                    .zip(&plain.bgra)
                    .filter(|(a, b)| a.abs_diff(**b) > 40)
                    .count();
                assert!(lit > 150, "{frame:?} {step}: {lit}");
                for i in 0..side {
                    for (x, y) in [(i, 0), (0, i), (side - 1, i)] {
                        assert_eq!(c.bgra[(y * side + x) * 4 + 3], 0, "{frame:?} {step}");
                    }
                }
                seen.insert(c.bgra);
            }
            assert_eq!(seen.len(), 12, "星星没有转");
        }
    }

    #[test]
    fn fading_goes_smoothly_from_one_picture_to_the_other() {
        let old = Shot::new(Frame::Sit(View::Quarter), true);
        let base = pose(Skin::Cat, 80, Frame::Sit(View::Front), true, 0.0, 0.0);
        let mut c = Canvas::default();
        let mut image = |fading| {
            c.draw(Pose { fading, ..base }).unwrap();
            assert!(
                c.bgra
                    .chunks_exact(4)
                    .all(|p| p[..3].iter().all(|v| *v <= p[3]))
            );
            c.bgra.clone()
        };
        let diff = |a: &[u8], b: &[u8]| -> u64 {
            a.iter()
                .zip(b)
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum()
        };
        let end = image(None);
        let all: Vec<u64> = (0..=16)
            .map(|t| diff(&image(Some((old, t))), &end))
            .collect();
        assert!(all.windows(2).all(|w| w[1] < w[0]), "{all:?}");
        assert!(all[16] < all[0] / 50, "{all:?}");
    }

    #[test]
    fn shadow_and_edge_do_not_catch_the_mouse() {
        let mut c = Canvas::default();
        draw(
            &mut c,
            Skin::Cat,
            80,
            Frame::Sit(View::Front),
            true,
            0.0,
            0.0,
        );
        let side = c.side as i32;
        let soft = (0..side * side)
            .filter(|&i| c.bgra[(i * 4 + 3) as usize] > 40 && !c.hit(i % side, i / side))
            .count();
        assert!(soft > 200, "{soft}");
    }
}
