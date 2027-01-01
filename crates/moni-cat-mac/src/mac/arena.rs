//! 动物园的窗口：一整张透明的画面层、对局时的灰层、右上角的排行榜。
//!
//! 三个窗口都点得穿、不抢焦点。画面层很大，切成小块，每帧只换变了的几块。

use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSColor, NSFont, NSFontAttributeName, NSGraphicsContext, NSStringDrawing as _,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    kCGColorSpaceSRGB,
};
use objc2_foundation::{NSDictionary, NSString};
use objc2_quartz_core::{CALayer, CATransaction};

use moni_core::geometry::RectI32;
use moni_core::zoo::paint::{Letters, Mask, Sheet};
use moni_core::zoo::show::Frames;

use super::overlay::{Overlay, cg_image};
use crate::screen::{Flip, Image, Screen};

/// 中性灰：白窗口压暗一点，黑窗口提亮一点。太白会刺眼，太黑又看不清小黑猫。
const VEIL: [f64; 3] = [158.0 / 255.0, 158.0 / 255.0, 162.0 / 255.0];
/// 淡、浓两档的不透明度（0～255）。
pub const VEIL_ALPHA: [f32; 2] = [50.0, 102.0];
/// 一秒最多画这么多次，高刷新率的屏幕上不多费。
const FRAME: Duration = Duration::from_millis(14);
const BOARD_EVERY: Duration = Duration::from_millis(120);
/// 一小块的边长（像素）。
const TILE: i32 = 256;

/// 用系统字体写字，写过的留着。
#[derive(Default)]
pub struct Ink {
    known: HashMap<(String, u32), Rc<Mask>>,
}

fn write(text: &str, px: u32) -> Mask {
    let text: String = text.chars().take(200).collect();
    let text = NSString::from_str(&text);
    let font = NSFont::boldSystemFontOfSize(f64::from(px.clamp(9, 200)));
    // SAFETY: 系统常量。
    let name = unsafe { NSFontAttributeName };
    let style =
        NSDictionary::from_slices::<NSString>(&[name], &[AsRef::<AnyObject>::as_ref(&*font)]);
    // SAFETY: 字体那一项放的是 NSFont。
    let size = unsafe { text.sizeWithAttributes(Some(&style)) };
    let (w, h) = (
        size.width.ceil().clamp(1.0, 2000.0) as usize,
        size.height.ceil().clamp(1.0, 400.0) as usize,
    );
    let mut alpha = vec![0u8; w * h];
    // SAFETY: 画布就是 `alpha`，一行 `w` 个字节，用完之前它都在；只有不透明度，不用颜色空间。
    unsafe {
        let canvas = CGBitmapContextCreate(
            alpha.as_mut_ptr().cast::<c_void>(),
            w,
            h,
            8,
            w,
            None,
            CGImageAlphaInfo::Only.0,
        );
        let Some(canvas) = canvas else {
            return Mask::default();
        };
        let context = NSGraphicsContext::graphicsContextWithCGContext_flipped(&canvas, false);
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        text.drawAtPoint_withAttributes(CGPoint::new(0.0, 0.0), Some(&style));
        NSGraphicsContext::restoreGraphicsState_class();
    }
    Mask {
        width: w as i32,
        height: h as i32,
        alpha,
    }
}

impl Letters for Ink {
    fn mask(&mut self, text: &str, px: u32) -> Rc<Mask> {
        if let Some(m) = self.known.get(&(text.to_owned(), px)) {
            return Rc::clone(m);
        }
        // 倒数和伤害数字会越攒越多。
        if self.known.len() > 400 {
            self.known.clear();
        }
        let m = Rc::new(write(text, px));
        self.known.insert((text.to_owned(), px), Rc::clone(&m));
        m
    }
}

/// 画面的像素，切成小块。
#[derive(Default)]
struct Mosaic {
    width: i32,
    height: i32,
    px: Vec<u8>,
    /// 上一帧画过哪些地方。
    last: Vec<RectI32>,
}

impl Mosaic {
    fn columns(&self) -> i32 {
        (self.width + TILE - 1) / TILE
    }

    fn rows(&self) -> i32 {
        (self.height + TILE - 1) / TILE
    }

    /// 第几块在哪里。
    fn tile(&self, index: usize) -> RectI32 {
        let i = index as i32;
        let (x, y) = (i % self.columns() * TILE, i / self.columns() * TILE);
        RectI32::new(
            x,
            y,
            (x + TILE).min(self.width),
            (y + TILE).min(self.height),
        )
    }

    fn resize(&mut self, width: i32, height: i32) {
        (self.width, self.height) = (width, height);
        self.px.clear();
        self.px.resize((width * height * 4) as usize, 0);
        self.last.clear();
    }

    /// 擦掉上一帧画过的，画新的，返回哪几块变了。
    fn draw(&mut self, fade: f32, paint: impl FnOnce(&mut Sheet)) -> Vec<usize> {
        for r in &self.last {
            for y in r.top..r.bottom {
                let from = (y * self.width + r.left) as usize * 4;
                self.px[from..from + (r.right - r.left) as usize * 4].fill(0);
            }
        }
        let mut touched = Vec::new();
        paint(&mut Sheet {
            width: self.width,
            height: self.height,
            px: &mut self.px,
            fade,
            touched: &mut touched,
        });
        let columns = self.columns();
        let mut dirty = vec![false; (columns * self.rows()) as usize];
        for r in self.last.iter().chain(&touched) {
            for row in r.top / TILE..=(r.bottom - 1) / TILE {
                for column in r.left / TILE..=(r.right - 1) / TILE {
                    dirty[(row * columns + column) as usize] = true;
                }
            }
        }
        self.last = touched;
        (0..dirty.len()).filter(|i| dirty[*i]).collect()
    }

    /// 剪下一块；整块都是透明的就返回空。
    fn cut(&self, r: RectI32) -> Option<Image> {
        let wide = (r.right - r.left) as usize * 4;
        let rows = (r.top..r.bottom).map(|y| {
            let from = (y * self.width + r.left) as usize * 4;
            &self.px[from..from + wide]
        });
        if rows.clone().all(|row| row.iter().all(|v| *v == 0)) {
            return None;
        }
        Some(Image {
            width: (r.right - r.left) as u32,
            height: (r.bottom - r.top) as u32,
            bgra: rows.flatten().copied().collect(),
        })
    }
}

/// 一张点得穿的透明窗口。
struct Glass {
    window: Overlay,
    mosaic: Mosaic,
    tiles: Vec<Retained<CALayer>>,
    /// 窗口的位置和大小（点），以及像素密度。
    place: Option<(RectI32, f64)>,
    shown: bool,
}

impl Glass {
    fn create(mtm: MainThreadMarker, levels: isize, private: bool) -> Self {
        Self {
            window: overlay(mtm, levels, private),
            mosaic: Mosaic::default(),
            tiles: Vec::new(),
            place: None,
            shown: false,
        }
    }

    fn hide(&mut self) {
        self.window.hide();
        self.shown = false;
    }

    fn draw(
        &mut self,
        flip: Flip,
        area: RectI32,
        density: f64,
        fade: f32,
        paint: impl FnOnce(&mut Sheet),
    ) -> Result<(), String> {
        // 图层换内容默认会淡入淡出，关掉。
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let done = self.update(flip, area, density, fade, paint);
        CATransaction::commit();
        done?;
        if !self.shown {
            self.window.show(None);
            self.shown = true;
        }
        Ok(())
    }

    fn update(
        &mut self,
        flip: Flip,
        area: RectI32,
        density: f64,
        fade: f32,
        paint: impl FnOnce(&mut Sheet),
    ) -> Result<(), String> {
        if self.place != Some((area, density)) {
            self.place = Some((area, density));
            self.lay_out(flip, area, density);
        }
        for i in self.mosaic.draw(fade, paint) {
            let image = self.mosaic.cut(self.mosaic.tile(i));
            let image = image
                .map(|image| cg_image(&image, CGImageAlphaInfo::PremultipliedFirst))
                .transpose()?;
            // SAFETY: `contents` 接受 CGImage，也接受空。
            unsafe { self.tiles[i].setContents(image.as_ref().map(|i| i.as_ref())) };
        }
        Ok(())
    }

    /// 自检用：让系统把图层画出来，看每一块是不是都在该在的地方、没有上下颠倒。
    fn is_faithful(&self) -> bool {
        let Some((_, density)) = self.place else {
            return false;
        };
        let (w, h) = (self.mosaic.width as usize, self.mosaic.height as usize);
        let mut seen = vec![0u8; w * h * 4];
        // SAFETY: 画布就是 `seen`，一行 `w * 4` 个字节，用完之前它都在。
        unsafe {
            let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB));
            let canvas = CGBitmapContextCreate(
                seen.as_mut_ptr().cast::<c_void>(),
                w,
                h,
                8,
                w * 4,
                space.as_deref(),
                CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
            );
            let Some(canvas) = canvas else {
                return false;
            };
            CGContext::scale_ctm(Some(&canvas), density, density);
            self.window.layer().renderInContext(&canvas);
        }
        let close = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 2;
        seen.iter().zip(&self.mosaic.px).all(close)
    }

    /// 窗口换了位置或大小，重新铺一遍。
    fn lay_out(&mut self, flip: Flip, area: RectI32, density: f64) {
        let size = (
            f64::from(area.right - area.left),
            f64::from(area.bottom - area.top),
        );
        self.window
            .place(flip, (f64::from(area.left), f64::from(area.top)), size);
        let px = |v: f64| (v * density).round() as i32;
        let old = (self.mosaic.width, self.mosaic.height);
        self.mosaic.resize(px(size.0), px(size.1));
        if old != (self.mosaic.width, self.mosaic.height) {
            for tile in self.tiles.drain(..) {
                tile.removeFromSuperlayer();
            }
            let count = self.mosaic.columns() * self.mosaic.rows();
            self.tiles = (0..count)
                .map(|_| {
                    let tile = CALayer::new();
                    self.window.layer().addSublayer(&tile);
                    tile
                })
                .collect();
        }
        for (i, tile) in self.tiles.iter().enumerate() {
            let r = self.mosaic.tile(i);
            let p = |v: i32| f64::from(v) / density;
            // 图层的原点在左下角。
            tile.setFrame(CGRect::new(
                CGPoint::new(p(r.left), size.1 - p(r.bottom)),
                CGSize::new(p(r.right - r.left), p(r.bottom - r.top)),
            ));
            // SAFETY: 空的内容就是什么都不画。
            unsafe { tile.setContents(None) };
        }
    }
}

fn overlay(mtm: MainThreadMarker, levels: isize, private: bool) -> Overlay {
    let window = Overlay::create(mtm);
    window.lower(levels);
    if private {
        window.keep_private();
    }
    window
}

pub struct Arena {
    stage: Glass,
    board: Glass,
    veil: Overlay,
    veil_at: Option<(RectI32, u8)>,
    ink: Ink,
    drawn: Option<Instant>,
    board_drawn: Option<Instant>,
    board_fade: f32,
}

impl Arena {
    /// `private` 为真时，请系统投屏和截图时略过。
    ///
    /// 从上往下：自己的猫、排行榜、画面、灰层。
    pub fn create(mtm: MainThreadMarker, private: bool) -> Self {
        let veil = overlay(mtm, 3, private);
        let [r, g, b] = VEIL;
        veil.panel()
            .setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
                r, g, b, 1.0,
            )));
        Self {
            stage: Glass::create(mtm, 2, private),
            board: Glass::create(mtm, 1, private),
            veil,
            veil_at: None,
            ink: Ink::default(),
            drawn: None,
            board_drawn: None,
            board_fade: 1.0,
        }
    }

    pub fn hide(&mut self) {
        self.stage.hide();
        self.board.hide();
        self.show_veil(
            Flip {
                primary_height: 0.0,
            },
            None,
        );
    }

    /// 画面正显示着，而且看得见。锁屏、熄屏时为假。
    pub fn is_visible(&self) -> bool {
        self.stage.shown && self.stage.window.is_visible()
    }

    /// 自检用：画面层和排行榜显示出来的和画的一样。
    pub fn is_faithful(&self) -> bool {
        self.stage.is_faithful() && self.board.is_faithful()
    }

    /// 三个窗口的编号，自检用。
    pub fn numbers(&self) -> [isize; 3] {
        [
            self.board.window.number(),
            self.stage.window.number(),
            self.veil.number(),
        ]
    }

    /// 到时候画下一帧了没有，返回离上一帧多久。
    pub fn due(&mut self) -> Option<f64> {
        let since = self.drawn.map_or(FRAME, |at| at.elapsed());
        (since >= FRAME).then(|| {
            self.drawn = Some(Instant::now());
            since.as_secs_f64().min(0.1)
        })
    }

    /// 画别人的动物、弹幕和特效。坐标是像素，以可用区域的左上角为原点。
    pub fn stage(
        &mut self,
        flip: Flip,
        screen: Screen,
        fade: f32,
        paint: impl FnOnce(&mut Frames),
    ) -> Result<(), String> {
        let (ink, density) = (&mut self.ink, screen.density);
        self.stage
            .draw(flip, screen.monitor.work, density, fade, |sheet| {
                paint(&mut Frames {
                    sheet,
                    origin: (0, 0),
                    dpi: density as f32,
                    letters: ink,
                });
            })
    }

    /// 右上角；鼠标靠近就变淡。`size` 是像素。
    pub fn board(
        &mut self,
        flip: Flip,
        screen: Screen,
        size: (i32, i32),
        cursor: (i32, i32),
        fade: f32,
        paint: impl FnOnce(&mut Frames),
    ) -> Result<(), String> {
        const GAP: i32 = 12;
        let (work, density) = (screen.monitor.work, screen.density);
        let points = |v: i32| (f64::from(v) / density).ceil() as i32;
        let (w, h) = (points(size.0), points(size.1));
        let (left, top) = (work.right - w - GAP, work.top + 48);
        let area = RectI32::new(left, top, left + w, top + h);
        let near = RectI32::new(
            area.left - GAP * 3,
            area.top - GAP * 3,
            area.right + GAP,
            area.bottom + GAP * 3,
        );
        let goal = if near.contains(cursor.0, cursor.1) {
            0.12
        } else {
            1.0
        };
        self.board_fade += (goal - self.board_fade) * 0.25;
        self.board
            .window
            .set_opacity(f64::from(self.board_fade * fade));
        let fresh = self
            .board_drawn
            .is_some_and(|at| at.elapsed() < BOARD_EVERY);
        if fresh && self.board.shown && self.board.place == Some((area, density)) {
            return Ok(());
        }
        self.board_drawn = Some(Instant::now());
        let ink = &mut self.ink;
        self.board.draw(flip, area, density, 1.0, |sheet| {
            paint(&mut Frames {
                sheet,
                origin: (0, 0),
                dpi: density as f32,
                letters: ink,
            });
        })
    }

    pub fn hide_board(&mut self) {
        self.board.hide();
    }

    pub fn hide_stage(&mut self) {
        self.stage.hide();
    }

    /// 灰层只在对局时有；画一次就不用再管。
    pub fn show_veil(&mut self, flip: Flip, want: Option<(Screen, f32)>) {
        let want = want.map(|(s, alpha)| (s.monitor.bounds, alpha.round() as u8));
        let want = want.filter(|(_, alpha)| *alpha > 0);
        if want == self.veil_at {
            return;
        }
        match want {
            Some((r, alpha)) => {
                self.veil.set_opacity(f64::from(alpha) / 255.0);
                if self.veil_at.is_none_or(|(old, _)| old != r) {
                    let size = (f64::from(r.right - r.left), f64::from(r.bottom - r.top));
                    self.veil
                        .place(flip, (f64::from(r.left), f64::from(r.top)), size);
                    self.veil.show(None);
                }
            }
            None => self.veil.hide(),
        }
        self.veil_at = want;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 东西挪走以后，原来的地方要干干净净；没说变了的小块真的没变。
    #[test]
    fn nothing_is_left_behind_when_things_move() {
        let size = (900, 700);
        let scene = |step: i32| {
            move |s: &mut Sheet| {
                for i in 0..9 {
                    let (x, y) = ((i * 67 + step * 13) % 940, (i * 41 + step * 7) % 730);
                    s.disc(x as f32, y as f32, 18.0, [200, 40, 90], 0.8);
                    s.star(y as f32, x as f32, 15.0, step as f32, [250, 210, 60], 1.0);
                }
            }
        };
        let (mut moving, mut still) = (Mosaic::default(), Mosaic::default());
        moving.resize(size.0, size.1);
        let count = (moving.columns() * moving.rows()) as usize;
        assert_eq!(count, 12);
        let mut shown: Vec<Option<Image>> = vec![None; count];
        let mut skipped = 0;
        for step in 0..60 {
            let dirty = moving.draw(1.0, scene(step));
            skipped += count - dirty.len();
            for i in dirty {
                shown[i] = moving.cut(moving.tile(i));
            }
            still.resize(size.0, size.1);
            still.draw(1.0, scene(step));
            assert!(moving.px == still.px, "{step}");
            for (i, seen) in shown.iter().enumerate() {
                assert!(*seen == still.cut(still.tile(i)), "{step} {i}");
            }
        }
        assert!(skipped > 0, "没动的地方不用换");
    }

    #[test]
    fn words_are_drawn_upright_with_smooth_edges() {
        let mut ink = Ink::default();
        let m = ink.mask("阿明 Mika 12", 26);
        assert!(m.width > 60 && m.height >= 26, "{}x{}", m.width, m.height);
        assert_eq!(m.alpha.len(), (m.width * m.height) as usize);
        assert!(m.alpha.contains(&255) && m.alpha.iter().any(|a| (40..200).contains(a)));
        assert!(Rc::ptr_eq(&m, &ink.mask("阿明 Mika 12", 26)));
        assert!(ink.mask("阿明 Mika 12", 13).width < m.width);
        // 「L」的横在下面。
        let l = ink.mask("L", 60);
        let row = |y: i32| {
            let from = (y * l.width) as usize;
            let row = &l.alpha[from..from + l.width as usize];
            row.iter().map(|a| u32::from(*a)).sum::<u32>()
        };
        let widest = (0..l.height).max_by_key(|y| row(*y)).unwrap();
        assert!(widest > l.height / 2, "{widest} / {}", l.height);
    }
}
