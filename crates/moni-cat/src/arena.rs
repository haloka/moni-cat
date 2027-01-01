//! 动物园的窗口：一整张透明的画面层、对局时的灰层、右上角的排行榜。
//!
//! 三个窗口都点得穿、不抢焦点，投屏和截图里默认看不到。

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DeleteObject, FW_BOLD, GetTextExtentPoint32W, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LWA_ALPHA, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::layered::{LayeredSurface, TextCanvas};
use moni_core::follow::Monitor;
use moni_core::geometry::RectI32;
use moni_core::zoo::paint::{Letters, Mask, Sheet, merge};
use moni_core::zoo::show::Frames;

const VEIL_CLASS: PCWSTR = w!("MoniCat.Veil.v1");
/// 中性灰：白窗口压暗一点，黑窗口提亮一点。太白会刺眼，太黑又看不清小黑猫。
const VEIL: COLORREF = COLORREF(0x00A2_9E9E);
/// 淡、浓两档的不透明度（0～255）。
pub const VEIL_ALPHA: [f32; 2] = [50.0, 102.0];
/// 一秒最多画这么多次，高刷新率的屏幕上不多费。
const FRAME: Duration = Duration::from_millis(14);
const BOARD_EVERY: Duration = Duration::from_millis(120);
/// 别的程序也会抢最上面的位置，隔一会儿重新排一次。
const RESTACK: Duration = Duration::from_secs(2);
/// 一帧最多分几块更新。
const PARTS: usize = 6;

/// 用系统字体写字，写过的留着。
pub struct Ink {
    canvas: TextCanvas,
    known: HashMap<(String, u32), Rc<Mask>>,
}

impl Ink {
    fn new() -> Result<Self, String> {
        Ok(Self {
            canvas: TextCanvas::new()?,
            known: HashMap::new(),
        })
    }

    fn write(&mut self, text: &str, px: u32) -> Mask {
        let wide: Vec<u16> = text.encode_utf16().take(200).collect();
        let font = font(px);
        let dc = self.canvas.dc();
        let mut size = Default::default();
        // SAFETY: 字体和画布都有效，用完换回原来的字体再删。
        unsafe {
            let old = SelectObject(dc, HGDIOBJ(font.0));
            let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
            let (w, h) = (size.cx.clamp(1, 2000), size.cy.clamp(1, 400));
            let mut out = Mask::default();
            if self.canvas.resize(w, h).is_ok() {
                let dc = self.canvas.dc();
                SelectObject(dc, HGDIOBJ(font.0));
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0x00FF_FFFF));
                let _ = TextOutW(dc, 0, 0, &wide);
                out = Mask {
                    width: w,
                    height: h,
                    alpha: self.canvas.coverage(w, h),
                };
            }
            SelectObject(self.canvas.dc(), old);
            let _ = DeleteObject(HGDIOBJ(font.0));
            out
        }
    }
}

fn font(px: u32) -> HFONT {
    // SAFETY: 参数都是普通的值。
    unsafe {
        CreateFontW(
            -(px.clamp(9, 200) as i32),
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        )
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
        let m = Rc::new(self.write(text, px));
        self.known.insert((text.to_owned(), px), Rc::clone(&m));
        m
    }
}

/// 一张点得穿的透明窗口。
struct Glass {
    hwnd: HWND,
    surface: LayeredSurface,
    area: RectI32,
    shown: bool,
    /// 上一帧画过哪些地方。
    last: Vec<RectI32>,
}

impl Glass {
    fn create(instance: HINSTANCE, private: bool) -> Result<Self, String> {
        Ok(Self {
            hwnd: window(instance, w!("Static"), private)?,
            surface: LayeredSurface::new(),
            area: RectI32::new(0, 0, 0, 0),
            shown: false,
            last: Vec::new(),
        })
    }

    fn hide(&mut self) {
        if self.shown {
            // SAFETY: 窗口有效。
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.shown = false;
        }
    }

    /// 画一帧：擦掉上一帧画过的，画新的，只提交变了的几块。
    fn draw(
        &mut self,
        area: RectI32,
        fade: f32,
        paint: impl FnOnce(&mut Sheet),
    ) -> Result<(), String> {
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let whole = area != self.area || !self.shown;
        self.surface.ensure_size(w as u32, h as u32)?;
        let px = self.surface.pixels();
        if whole {
            px.fill(0);
            self.last.clear();
        }
        for r in &self.last {
            for y in r.top..r.bottom {
                let from = (y * w + r.left) as usize * 4;
                px[from..from + (r.right - r.left) as usize * 4].fill(0);
            }
        }
        let mut touched = Vec::new();
        paint(&mut Sheet {
            width: w,
            height: h,
            px,
            fade,
            touched: &mut touched,
        });
        merge(&mut touched, PARTS);
        let mut dirty = std::mem::replace(&mut self.last, touched.clone());
        dirty.extend(touched);
        merge(&mut dirty, PARTS);
        self.area = area;
        let origin = (area.left, area.top);
        if whole {
            self.surface.commit_position(self.hwnd, origin)?;
        } else {
            for r in &dirty {
                self.surface.commit_part(self.hwnd, origin, *r)?;
            }
        }
        if !self.shown {
            // SAFETY: 窗口有效。
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
            self.shown = true;
        }
        Ok(())
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        // SAFETY: 窗口是自己建的。
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

fn window(instance: HINSTANCE, class: PCWSTR, private: bool) -> Result<HWND, String> {
    // SAFETY: 类名有效；系统自带的 Static 只显示一张图，不处理消息。
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|e| format!("CreateWindowExW(动物园): {e}"))?;
        if private {
            // 太旧的系统没有这个功能，照样能玩。
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        Ok(hwnd)
    }
}

pub struct Arena {
    stage: Glass,
    board: Glass,
    veil: HWND,
    veil_at: Option<(RectI32, u8)>,
    ink: Ink,
    drawn: Instant,
    board_drawn: Instant,
    stacked: Instant,
    /// 上次排次序时，哪几个窗口显示着。
    order: [bool; 3],
    board_fade: f32,
}

impl Arena {
    /// `private` 为真时，投屏和截图里看不到。
    pub fn create(instance: HINSTANCE, private: bool) -> Result<Self, String> {
        // SAFETY: 类只登记一次，重复登记会失败，不要紧。
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(veil_proc),
                hInstance: instance,
                hbrBackground: CreateSolidBrush(VEIL),
                lpszClassName: VEIL_CLASS,
                ..Default::default()
            });
        }
        let past = Instant::now()
            .checked_sub(Duration::from_secs(9))
            .unwrap_or_else(Instant::now);
        Ok(Self {
            stage: Glass::create(instance, private)?,
            board: Glass::create(instance, private)?,
            veil: window(instance, VEIL_CLASS, private)?,
            veil_at: None,
            ink: Ink::new()?,
            drawn: past,
            board_drawn: past,
            stacked: past,
            order: [false; 3],
            board_fade: 1.0,
        })
    }

    pub fn hide(&mut self) {
        self.stage.hide();
        self.board.hide();
        self.show_veil(None);
    }

    /// 到时候画下一帧了没有，返回离上一帧多久。
    pub fn due(&mut self) -> Option<f64> {
        let since = self.drawn.elapsed();
        (since >= FRAME).then(|| {
            self.drawn = Instant::now();
            since.as_secs_f64().min(0.1)
        })
    }

    /// 画别人的动物、弹幕和特效。
    pub fn stage(
        &mut self,
        monitor: Monitor,
        fade: f32,
        paint: impl FnOnce(&mut Frames),
    ) -> Result<(), String> {
        let area = monitor.work;
        let (ink, dpi) = (&mut self.ink, monitor.scale() as f32);
        self.stage.draw(area, fade, |sheet| {
            paint(&mut Frames {
                sheet,
                origin: (area.left, area.top),
                dpi,
                letters: ink,
            });
        })
    }

    /// 右上角，让开窗口的关闭按钮；鼠标靠近就变淡。
    pub fn board(
        &mut self,
        monitor: Monitor,
        size: (i32, i32),
        cursor: (i32, i32),
        fade: f32,
        paint: impl FnOnce(&mut Frames),
    ) -> Result<(), String> {
        let dpi = monitor.scale() as f32;
        let gap = (12.0 * dpi) as i32;
        let (left, top) = (
            monitor.work.right - size.0 - gap,
            monitor.work.top + (48.0 * dpi) as i32,
        );
        let area = RectI32::new(left, top, left + size.0, top + size.1);
        let near = RectI32::new(
            area.left - gap * 3,
            area.top - gap * 3,
            area.right + gap,
            area.bottom + gap * 3,
        );
        let goal = if near.contains(cursor.0, cursor.1) {
            0.12
        } else {
            1.0
        };
        self.board_fade += (goal - self.board_fade) * 0.25;
        self.board.surface.opacity = (self.board_fade * fade * 255.0).round() as u8;
        if self.board_drawn.elapsed() < BOARD_EVERY && self.board.shown && self.board.area == area {
            return self
                .board
                .surface
                .commit_position(self.board.hwnd, (area.left, area.top));
        }
        self.board_drawn = Instant::now();
        let ink = &mut self.ink;
        self.board.draw(area, 1.0, |sheet| {
            paint(&mut Frames {
                sheet,
                origin: (area.left, area.top),
                dpi,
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
    pub fn show_veil(&mut self, want: Option<(Monitor, f32)>) {
        let want = want.map(|(m, alpha)| (m.bounds, alpha.round() as u8));
        let want = want.filter(|(_, alpha)| *alpha > 0);
        if want == self.veil_at {
            return;
        }
        // SAFETY: 窗口有效。
        unsafe {
            match want {
                Some((r, alpha)) => {
                    let _ = SetLayeredWindowAttributes(self.veil, COLORREF(0), alpha, LWA_ALPHA);
                    if self.veil_at.is_none_or(|(old, _)| old != r) {
                        let _ = SetWindowPos(
                            self.veil,
                            Some(self.stage.hwnd),
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOACTIVATE,
                        );
                        let _ = ShowWindow(self.veil, SW_SHOWNOACTIVATE);
                    }
                }
                None => {
                    let _ = ShowWindow(self.veil, SW_HIDE);
                }
            }
        }
        self.veil_at = want;
    }

    /// 从上往下：自己的猫、排行榜、画面、灰层。猫自己不动，菜单和小窗口还在它上面。
    pub fn restack(&mut self, cat: HWND) {
        // 刚显示出来的窗口会在最上面，马上排好。
        let shown = [self.stage.shown, self.board.shown, self.veil_at.is_some()];
        if self.stacked.elapsed() < RESTACK && shown == self.order {
            return;
        }
        self.order = shown;
        self.stacked = Instant::now();
        let mut above = cat;
        for hwnd in [self.board.hwnd, self.stage.hwnd, self.veil] {
            // SAFETY: 窗口都有效，只换次序。
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(above),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
            above = hwnd;
        }
    }

    #[cfg(test)]
    fn windows(&self) -> [HWND; 3] {
        [self.stage.hwnd, self.board.hwnd, self.veil]
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        // SAFETY: 窗口是自己建的。
        let _ = unsafe { DestroyWindow(self.veil) };
    }
}

unsafe extern "system" fn veil_proc(
    hwnd: HWND,
    msg: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 三个窗口都显示出来（几乎看不见），鼠标指到的还是下面原来的窗口，也不抢焦点。
    #[test]
    fn the_mouse_reaches_whatever_is_underneath() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetSystemMetrics, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN,
            WindowFromPoint,
        };
        // SAFETY: 只查询，不点击。
        unsafe {
            let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let all = RectI32::new(0, 0, w, h);
            let screen = Monitor {
                bounds: all,
                work: all,
                dpi: 96,
            };
            let module = GetModuleHandleW(None).unwrap();
            let mut a = Arena::create(HINSTANCE(module.0), true).unwrap();
            let focus = GetForegroundWindow();
            let cover = |f: &mut Frames| {
                let (w, h) = (f.sheet.width as f32, f.sheet.height as f32);
                f.sheet.round([0.0, 0.0, w, h], 0.0, [128; 3], 0.005);
            };
            a.show_veil(Some((screen, 1.0)));
            a.stage(screen, 1.0, cover).unwrap();
            a.board(screen, (230, 200), (0, 0), 1.0, cover).unwrap();
            a.restack(a.stage.hwnd);
            assert!(a.windows().iter().all(|w| IsWindowVisible(*w).as_bool()));
            for i in 1..12 {
                for j in 1..12 {
                    let at = POINT {
                        x: w * i / 12,
                        y: h * j / 12,
                    };
                    let got = WindowFromPoint(at);
                    assert!(!a.windows().contains(&got), "{at:?}");
                }
            }
            assert_eq!(GetForegroundWindow(), focus);
            a.hide();
            assert!(a.windows().iter().all(|w| !IsWindowVisible(*w).as_bool()));
        }
    }

    /// 菜单在猫上面，猫在动物园的窗口上面，灰层在最下面；过一会儿重新排也一样。
    #[test]
    fn the_menu_stays_above_the_cat_and_the_zoo_below() {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDNEXT, GetTopWindow, GetWindow};
        // SAFETY: 只取自己的模块。
        let module = HINSTANCE(unsafe { GetModuleHandleW(None) }.unwrap().0);
        let far = RectI32::new(-9000, -9000, -8900, -8900);
        let show = |g: &mut Glass| g.draw(far, 1.0, |_| {}).unwrap();
        let mut cat = Glass::create(module, true).unwrap();
        show(&mut cat);
        let mut a = Arena::create(module, true).unwrap();
        let mut menu = Glass::create(module, true).unwrap();
        show(&mut menu);
        let screen = Monitor {
            bounds: far,
            work: far,
            dpi: 96,
        };
        a.show_veil(Some((screen, 1.0)));
        a.stage(screen, 1.0, |_| {}).unwrap();
        a.board(screen, (20, 20), (0, 0), 1.0, |_| {}).unwrap();
        for _ in 0..2 {
            a.restack(cat.hwnd);
            let [stage, board, veil] = a.windows();
            let want = [menu.hwnd, cat.hwnd, board, stage, veil];
            let mut seen = Vec::new();
            // SAFETY: 只从上往下数一遍窗口。
            unsafe {
                let mut next = GetTopWindow(None);
                while let Ok(hwnd) = next {
                    if want.contains(&hwnd) {
                        seen.push(hwnd);
                    }
                    next = GetWindow(hwnd, GW_HWNDNEXT);
                }
            }
            assert!(seen == want, "{seen:?} {want:?}");
            a.stacked = Instant::now() - Duration::from_secs(5);
        }
    }

    /// 东西挪走以后，原来的地方要干干净净，不留影子。
    #[test]
    fn nothing_is_left_behind_when_things_move() {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        // SAFETY: 只取自己的模块。
        let module = unsafe { GetModuleHandleW(None) }.unwrap();
        let mut moving = Glass::create(HINSTANCE(module.0), true).unwrap();
        let mut still = Glass::create(HINSTANCE(module.0), true).unwrap();
        // 放在屏幕外面，不打扰人。
        let area = RectI32::new(-9000, -9000, -8400, -8600);
        let scene = |step: i32| {
            move |s: &mut Sheet| {
                for i in 0..9 {
                    let (x, y) = ((i * 67 + step * 13) % 640, (i * 41 + step * 7) % 430);
                    s.disc(x as f32, y as f32, 18.0, [200, 40, 90], 0.8);
                    s.star(y as f32, x as f32, 15.0, step as f32, [250, 210, 60], 1.0);
                }
            }
        };
        for step in 0..60 {
            moving.draw(area, 1.0, scene(step)).unwrap();
            still.hide();
            still.draw(area, 1.0, scene(step)).unwrap();
            assert!(moving.surface.pixels() == still.surface.pixels(), "{step}");
        }
    }

    #[test]
    fn words_are_drawn_with_smooth_edges() {
        let mut ink = Ink::new().unwrap();
        let m = ink.mask("阿明 Mika 12", 26);
        assert!(m.width > 60 && m.height >= 26);
        assert_eq!(m.alpha.len(), (m.width * m.height) as usize);
        assert!(m.alpha.contains(&255) && m.alpha.iter().any(|a| (40..200).contains(a)));
        assert!(Rc::ptr_eq(&m, &ink.mask("阿明 Mika 12", 26)));
        let other = ink.mask("阿明 Mika 12", 13);
        assert!(other.width < m.width);
    }

    /// 把一场对局离屏画成图片，改画面时用来看：
    /// `ZOO_PICTURE=<文件夹> cargo test -p moni-cat picture -- --ignored`。
    #[test]
    #[ignore = "只在看画面时用"]
    fn picture() {
        use moni_core::brain::{Dir, Frame};
        use moni_core::text::{Lang, set_lang};
        use moni_core::zoo::game::{Fire, Game, Input, Phase};
        use moni_core::zoo::level::{Down, Slip, With, results};
        use moni_core::zoo::rules::{Rules, Shot};
        use moni_core::zoo::show::{People, Person, Show};
        use moni_core::zoo::view::View;
        use moni_core::zoo::wire::{Event, Flags, State};

        set_lang(Lang::Zh);
        let dir = std::path::PathBuf::from(std::env::var_os("ZOO_PICTURE").unwrap());
        let (w, h) = (1600, 900);
        let mut ink = Ink::new().unwrap();
        let people: People = [
            (2, "阿明", 12),
            (3, "Mika", 7),
            (4, "田中", 3),
            (5, "小美", 30),
        ]
        .map(|(no, name, level)| {
            let name = name.to_owned();
            (no, Person { name, level })
        })
        .into();
        for (file, fight, dpi) in [
            ("fight", true, 1.0),
            ("calm", false, 1.0),
            ("over", true, 1.5),
        ] {
            let mut g = Game::new(1, 0, Rules::default(), (620.0, 520.0));
            let mut out = Vec::new();
            let input = Input {
                fight,
                cursor: (1100.0, 300.0),
                ..Input::default()
            };
            g.start([1; 16], 0, 5, 0);
            let foe = |skin, x, y, frame: Frame, hp, flags| State {
                skin,
                x,
                y,
                hp,
                frame: frame.index() as u16,
                flags: Flags(Flags::FIGHT | flags),
                ..State::default()
            };
            for (i, s) in [
                foe(0, 900.0, 300.0, Frame::Hunt(2), 64, 0),
                foe(1, 1180.0, 520.0, Frame::PatSide(1), 91, Flags::LEFT),
                foe(2, 300.0, 300.0, Frame::Trip(3), 0, Flags::OUT),
                foe(3, 760.0, 720.0, Frame::Run(Dir::Side, 2), 33, Flags::CHARGE),
            ]
            .into_iter()
            .enumerate()
            {
                g.state_from(i as u32 + 2, s);
            }
            g.crown = 2;
            g.step(0.02, &input, &mut out);
            let shot = |x, y, shot, aim| Event::Shot {
                cast: 1,
                shot,
                x,
                y,
                aim,
            };
            g.event_from(3, shot(1180.0, 520.0, Shot::Fan, 3.0));
            g.event_from(2, shot(900.0, 300.0, Shot::Ring, 0.0));
            let press = Input {
                fire: Fire::Press,
                ..input
            };
            g.step(0.02, &press, &mut out);
            for _ in 0..24 {
                for no in 2..6 {
                    let mut s = g.peers[&no].state;
                    s.seq += 1;
                    g.state_from(no, s);
                }
                g.step(1.0 / 60.0, &input, &mut out);
            }
            g.fish = vec![(0, (480.0, 640.0))];
            if file == "over" {
                let down = |by, at| Down {
                    by,
                    with: With::Shot,
                    at,
                    help: vec![3],
                };
                let slip = |no, downs, hurt| Slip { no, downs, hurt };
                let slips = [
                    slip(1, vec![down(2, 9.0)], vec![(2, 40, 60)]),
                    slip(2, vec![down(1, 20.0), down(1, 50.0)], vec![(1, 120, 80)]),
                    slip(3, vec![down(1, 70.0)], vec![(1, 30, 70), (5, 9, 0)]),
                    slip(5, vec![], vec![(3, 0, 12)]),
                ];
                g.phase = Phase::Over(99.0, results(&slips, 2));
            }
            let mut view = View::fit(RectI32::new(0, 0, w, h));
            while view.turn(0.05, fight) {}
            // 左半边深色窗口，右半边浅色窗口，都蒙上灰层。
            let mut px: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let c: u16 = if i % w < w / 2 { 30 } else { 250 };
                    let c = if fight {
                        ((c + 218) / 2) as u8
                    } else {
                        c as u8
                    };
                    [c, c, c, 255]
                })
                .collect();
            let (mut show, mut touched) = (Show::default(), Vec::new());
            let mut f = Frames {
                sheet: &mut Sheet {
                    width: w,
                    height: h,
                    px: &mut px,
                    fade: 1.0,
                    touched: &mut touched,
                },
                origin: (0, 0),
                dpi,
                letters: &mut ink,
            };
            show.draw(0.03, &mut g, view, &people, &mut f);
            Show::card(&g, &people, Some((620, 90)), &mut f);
            save(&dir.join(format!("{file}.png")), w, h, &px);
            let (bw, bh) = Show::board_size(&g, dpi);
            let (mut px, mut touched) = (vec![255u8; (bw * bh * 4) as usize], Vec::new());
            let mut f = Frames {
                sheet: &mut Sheet {
                    width: bw,
                    height: bh,
                    px: &mut px,
                    fade: 1.0,
                    touched: &mut touched,
                },
                origin: (0, 0),
                dpi,
                letters: &mut ink,
            };
            Show::board(&g, &people, 9, &mut f);
            save(&dir.join(format!("{file}-board.png")), bw, bh, &px);
        }
    }

    fn save(file: &std::path::Path, w: i32, h: i32, bgra: &[u8]) {
        let rgba: Vec<u8> = bgra
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect();
        let out = std::io::BufWriter::new(std::fs::File::create(file).unwrap());
        let mut e = png::Encoder::new(out, w as u32, h as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
}
