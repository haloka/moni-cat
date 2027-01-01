use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    FF_DONTCARE, FW_BOLD, FW_NORMAL, GdiFlush, GetMonitorInfoW, HBITMAP, HDC, HFONT, HGDIOBJ,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_LBUTTON,
    VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, IDC_ARROW, IsWindow,
    IsWindowVisible, KillTimer, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, PostMessageW,
    RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WM_CANCELMODE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::WM_APP_MENU_ACTION;
use moni_core::cards::{Deck, Pace};
use moni_core::geometry::{RectI32, scale_dip, unpack_signed_point};
use moni_core::skin::Skin;
use moni_core::text::{self, Lang, Text};

/// 左半栏多宽（DIP），右半栏是单词卡：都排在一栏会比屏幕还高。
const LEFT_WIDTH_DIP: i32 = 246;
/// Logical width of the dark-glass context menu in DIP.
pub const MENU_WIDTH_DIP: i32 = ZOO_FROM_DIP + 216;
/// 第三栏是动物园，从这里开始。
const ZOO_FROM_DIP: i32 = LEFT_WIDTH_DIP + 300;

/// Minimum allowed font size in logical DIP (strictly >= 12 DIP, ensuring >= 9px at every DPI).
pub const MIN_MENU_FONT_DIP: i32 = 12;
pub const HEADER_FONT_DIP: i32 = 12;
pub const ITEM_FONT_DIP: i32 = 13;

const MENU_CLASS_NAME: PCWSTR = w!("MoniCat.Menu.v1");
const MENU_DISMISS_TIMER_ID: usize = 0x5045_5401;
const MENU_DISMISS_POLL_MS: u32 = 25;

/// 大小档位（DIP）。
pub const SIZES: [(u32, &str); 4] = [(56, "56"), (80, "80"), (112, "112"), (144, "144")];
/// 奔跑速度档位（最高速度，DIP/秒）。
pub const SPEEDS: [u32; 3] = [500, 900, 1400];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    /// 动物园。
    Zoo(Act),
    Follow(bool),
    Skin(Skin),
    Size(u32),
    Speed(u32),
    Play(bool),
    Mood(bool),
    Lang(Lang),
    /// 抽一张单词卡。
    Draw,
    /// 翻自己的单词本。
    Book,
    /// 多久跳出一个新单词。
    Pace(Pace),
    /// 多久复习一个单词本里的。
    Review(Pace),
    /// 换词库，并抽一张。
    Deck(Deck),
    AiSettings,
    /// 去系统设置下载声音。
    Voices,
    /// 看看有没有新版本。
    Update,
    Scoot,
    Show,
    /// 演一个才艺，每次换下一个。
    Trick,
    ResetToTaskbar,
    Exit,
}

impl MenuAction {
    pub fn to_wparam(self) -> usize {
        match self {
            Self::Exit => 1,
            Self::ResetToTaskbar => 2,
            Self::Scoot => 3,
            Self::Show => 4,
            Self::Trick => 5,
            Self::Draw => 6,
            Self::Book => 7,
            Self::AiSettings => 9,
            Self::Voices => 10,
            Self::Update => 11,
            Self::Follow(on) => 0x1_0000 + on as usize,
            Self::Size(v) => 0x2_0000 + v as usize,
            Self::Speed(v) => 0x3_0000 + v as usize,
            Self::Play(on) => 0x4_0000 + on as usize,
            Self::Mood(on) => 0x5_0000 + on as usize,
            Self::Lang(l) => 0x6_0000 + l.to_code() as usize,
            Self::Skin(s) => 0x7_0000 + s.to_code() as usize,
            Self::Deck(deck) => 0x8_0000 + index(&Deck::ALL, deck),
            Self::Pace(pace) => 0x9_0000 + index(&Pace::ALL, pace),
            Self::Review(pace) => 0xA_0000 + index(&Pace::REVIEW, pace),
            Self::Zoo(act) => 0xB_0000 + act.code(),
        }
    }

    pub fn from_wparam(v: usize) -> Option<Self> {
        let low = (v & 0xFFFF) as u32;
        match (v >> 16, low) {
            (0, 1) => Some(Self::Exit),
            (0, 2) => Some(Self::ResetToTaskbar),
            (0, 3) => Some(Self::Scoot),
            (0, 4) => Some(Self::Show),
            (0, 5) => Some(Self::Trick),
            (0, 6) => Some(Self::Draw),
            (0, 7) => Some(Self::Book),
            (0, 9) => Some(Self::AiSettings),
            (0, 10) => Some(Self::Voices),
            (0, 11) => Some(Self::Update),
            (1, 0 | 1) => Some(Self::Follow(low == 1)),
            (2, _) => Some(Self::Size(low)),
            (3, _) => Some(Self::Speed(low)),
            (4, 0 | 1) => Some(Self::Play(low == 1)),
            (5, 0 | 1) => Some(Self::Mood(low == 1)),
            (6, code) => Lang::from_code(code).map(Self::Lang),
            (7, code) => Skin::from_code(code).map(Self::Skin),
            (8, i) => Deck::ALL.get(i as usize).copied().map(Self::Deck),
            (9, i) => Pace::ALL.get(i as usize).copied().map(Self::Pace),
            (10, i) => Pace::REVIEW.get(i as usize).copied().map(Self::Review),
            (11, code) => Act::from_code(code).map(Self::Zoo),
            _ => None,
        }
    }
}

fn index<T: PartialEq>(all: &[T], one: T) -> usize {
    all.iter().position(|x| *x == one).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuState {
    pub follow: bool,
    pub skin: Skin,
    pub size: u32,
    pub speed: u32,
    pub play: bool,
    pub mood: bool,
    pub lang: Lang,
    pub deck: Deck,
    pub pace: Pace,
    pub review: Pace,
    /// 在动物园的房间里时才有。
    pub zoo: Option<ZooState>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZooState {
    pub fight: bool,
    pub board: bool,
    /// 灰层：0 关，1 淡，2 浓。
    pub veil: u8,
    /// 发射键用单独的右 Ctrl。
    pub right_key: bool,
}

/// 动物园那一栏的操作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Act {
    Join,
    Fight(bool),
    Start,
    Records,
    RightKey(bool),
    Board(bool),
    Veil(u8),
}

impl Act {
    const fn code(self) -> usize {
        match self {
            Self::Join => 0,
            Self::Start => 1,
            Self::Records => 2,
            Self::Fight(on) => 4 + on as usize,
            Self::RightKey(on) => 6 + on as usize,
            Self::Board(on) => 8 + on as usize,
            Self::Veil(level) => 10 + level as usize,
        }
    }

    const fn from_code(code: u32) -> Option<Self> {
        let on = code % 2 == 1;
        Some(match code {
            0 => Self::Join,
            1 => Self::Start,
            2 => Self::Records,
            4 | 5 => Self::Fight(on),
            6 | 7 => Self::RightKey(on),
            8 | 9 => Self::Board(on),
            10..=12 => Self::Veil((code - 10) as u8),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuItemVisual {
    Radio { checked: bool },
    Pill { selected: bool },
    Action { danger: bool },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuSectionHeader {
    pub label: &'static str,
    pub rect_dip: RectI32,
    pub font_dip: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuHitItem {
    pub action: MenuAction,
    pub label: &'static str,
    pub rect_dip: RectI32,
    pub font_dip: i32,
    pub visual: MenuItemVisual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuLayout {
    pub lang: Lang,
    pub width_dip: i32,
    pub height_dip: i32,
    pub headers: Vec<MenuSectionHeader>,
    /// 从哪到哪，以及多高。
    pub dividers_dip: Vec<((i32, i32), i32)>,
    pub items: Vec<MenuHitItem>,
}

/// 菜单布局：纯计算。
pub fn build_menu_layout(state: &MenuState, t: &Text) -> MenuLayout {
    const PAD_X: i32 = 10;
    const HEADER_H: i32 = 22;
    const ROW_H: i32 = 30;
    const GAP: i32 = 2;

    let mut out = MenuLayout {
        lang: state.lang,
        width_dip: MENU_WIDTH_DIP,
        height_dip: 0,
        headers: Vec::new(),
        dividers_dip: Vec::new(),
        items: Vec::new(),
    };
    let mut y = 8;
    // 现在排的这一栏从哪到哪。
    let column = Cell::new((PAD_X, LEFT_WIDTH_DIP - PAD_X));

    let header = |out: &mut MenuLayout, y: &mut i32, label| {
        out.headers.push(MenuSectionHeader {
            label,
            rect_dip: RectI32::new(column.get().0 + 6, *y, column.get().1, *y + HEADER_H),
            font_dip: HEADER_FONT_DIP,
        });
        *y += HEADER_H + GAP;
    };
    let row = |out: &mut MenuLayout, y: &mut i32, action, label, visual| {
        out.items.push(MenuHitItem {
            action,
            label,
            rect_dip: RectI32::new(column.get().0, *y, column.get().1, *y + ROW_H),
            font_dip: ITEM_FONT_DIP,
            visual,
        });
        *y += ROW_H + GAP;
    };
    let pills = |out: &mut MenuLayout, y: &mut i32, items: &[(MenuAction, &'static str, bool)]| {
        let n = items.len() as i32;
        let (from, to) = column.get();
        let w = (to - from - 6 * (n - 1)) / n;
        for (i, &(action, label, selected)) in items.iter().enumerate() {
            let left = from + (w + 6) * i as i32;
            out.items.push(MenuHitItem {
                action,
                label,
                rect_dip: RectI32::new(left, *y, left + w, *y + ROW_H),
                font_dip: ITEM_FONT_DIP,
                visual: MenuItemVisual::Pill { selected },
            });
        }
        *y += ROW_H + GAP;
    };
    let divider = |out: &mut MenuLayout, y: &mut i32| {
        *y += 4;
        out.dividers_dip.push((column.get(), *y));
        *y += 6;
    };

    header(&mut out, &mut y, t.follow_mode);
    for (on, label) in [(false, t.stay), (true, t.chase)] {
        let visual = MenuItemVisual::Radio {
            checked: state.follow == on,
        };
        row(&mut out, &mut y, MenuAction::Follow(on), label, visual);
    }
    header(&mut out, &mut y, t.ctrl_hint);
    divider(&mut out, &mut y);

    header(&mut out, &mut y, t.skin);
    let skins = Skin::ALL.map(|s| (MenuAction::Skin(s), s.label(t), state.skin == s));
    // 角色多了，一行两个才放得下名字。
    for pair in skins.chunks(2) {
        pills(&mut out, &mut y, pair);
    }
    header(&mut out, &mut y, t.size);
    let sizes = SIZES.map(|(v, label)| (MenuAction::Size(v), label, state.size == v));
    pills(&mut out, &mut y, &sizes);
    header(&mut out, &mut y, t.speed);
    let speeds = [0, 1, 2].map(|i| {
        let v = SPEEDS[i];
        (MenuAction::Speed(v), t.speeds[i], state.speed == v)
    });
    pills(&mut out, &mut y, &speeds);
    header(&mut out, &mut y, t.play);
    let play = [(true, t.on), (false, t.off)];
    let play = play.map(|(on, label)| (MenuAction::Play(on), label, state.play == on));
    pills(&mut out, &mut y, &play);
    header(&mut out, &mut y, t.mood);
    let mood = [(true, t.on), (false, t.off)];
    let mood = mood.map(|(on, label)| (MenuAction::Mood(on), label, state.mood == on));
    pills(&mut out, &mut y, &mood);
    header(&mut out, &mut y, t.language);
    let langs = Lang::ALL.map(|l| (MenuAction::Lang(l), l.native_name(), state.lang == l));
    pills(&mut out, &mut y, &langs);
    divider(&mut out, &mut y);

    let plain = MenuItemVisual::Action { danger: false };
    let left = (
        column.replace((LEFT_WIDTH_DIP + PAD_X, ZOO_FROM_DIP - PAD_X)),
        y,
    );
    y = 8;
    row(&mut out, &mut y, MenuAction::Draw, t.draw_card, plain);
    row(&mut out, &mut y, MenuAction::Book, t.word_book, plain);
    divider(&mut out, &mut y);
    header(&mut out, &mut y, t.pace);
    let paces: Vec<_> = std::iter::zip(t.paces, Pace::ALL)
        .map(|(label, p)| (MenuAction::Pace(p), label, state.pace == p))
        .collect();
    for pair in paces.chunks(2) {
        pills(&mut out, &mut y, pair);
    }
    header(&mut out, &mut y, t.review);
    let paces: Vec<_> = std::iter::zip(t.review_paces(), Pace::REVIEW)
        .map(|(label, p)| (MenuAction::Review(p), *label, state.review == p))
        .collect();
    for pair in paces.chunks(2) {
        pills(&mut out, &mut y, pair);
    }
    header(&mut out, &mut y, t.decks);
    for (label, deck) in std::iter::zip(t.deck_names, Deck::ALL) {
        let visual = MenuItemVisual::Radio {
            checked: state.deck == deck,
        };
        row(&mut out, &mut y, MenuAction::Deck(deck), label, visual);
    }
    divider(&mut out, &mut y);
    row(
        &mut out,
        &mut y,
        MenuAction::AiSettings,
        t.ai_settings,
        plain,
    );
    row(&mut out, &mut y, MenuAction::Voices, t.better_voice, plain);
    divider(&mut out, &mut y);
    row(&mut out, &mut y, MenuAction::Update, t.update_check, plain);
    let right_height = y;
    column.set(left.0);
    y = left.1;

    row(&mut out, &mut y, MenuAction::Show, t.show_all, plain);
    row(&mut out, &mut y, MenuAction::Trick, t.trick, plain);
    row(&mut out, &mut y, MenuAction::Scoot, t.scoot, plain);
    row(&mut out, &mut y, MenuAction::ResetToTaskbar, t.reset, plain);
    row(
        &mut out,
        &mut y,
        MenuAction::Exit,
        t.exit,
        MenuItemVisual::Action { danger: true },
    );
    out.height_dip = y.max(right_height) + 6;

    // 第三栏。Mac 版还没有动物园，那边核对菜单的测试只看到上面为止。
    column.set((ZOO_FROM_DIP + PAD_X, MENU_WIDTH_DIP - PAD_X));
    y = 8;
    header(&mut out, &mut y, t.zoo.zoo);
    if let Some(zoo) = state.zoo {
        let act = MenuAction::Zoo;
        let modes = [(false, t.zoo.peace), (true, t.zoo.fight)];
        let modes = modes.map(|(on, label)| (act(Act::Fight(on)), label, zoo.fight == on));
        pills(&mut out, &mut y, &modes);
        row(&mut out, &mut y, act(Act::Start), t.zoo.start, plain);
        row(&mut out, &mut y, act(Act::Records), t.zoo.records, plain);
        divider(&mut out, &mut y);
        header(&mut out, &mut y, t.zoo.fire_key);
        let keys = [(false, t.zoo.fire_both), (true, t.zoo.fire_right)];
        let keys = keys.map(|(on, label)| (act(Act::RightKey(on)), label, zoo.right_key == on));
        pills(&mut out, &mut y, &keys);
        header(&mut out, &mut y, t.zoo.board);
        let board = [(true, t.on), (false, t.off)];
        let board = board.map(|(on, label)| (act(Act::Board(on)), label, zoo.board == on));
        pills(&mut out, &mut y, &board);
        header(&mut out, &mut y, t.zoo.veil);
        let veil = [(0, t.off), (1, t.zoo.veils[0]), (2, t.zoo.veils[1])];
        let veil = veil.map(|(level, label)| (act(Act::Veil(level)), label, zoo.veil == level));
        pills(&mut out, &mut y, &veil);
    } else {
        row(
            &mut out,
            &mut y,
            MenuAction::Zoo(Act::Join),
            t.zoo.join,
            plain,
        );
    }
    out.height_dip = out.height_dip.max(y + 6);
    out
}

/// Pure hit-testing in logical DIP coordinates against a `MenuLayout`.
pub fn hit_test_menu(layout: &MenuLayout, x_dip: i32, y_dip: i32) -> Option<MenuAction> {
    layout
        .items
        .iter()
        .find(|item| item.rect_dip.contains(x_dip, y_dip))
        .map(|item| item.action)
}

/// Computes an onscreen clamped popup position inside `work` (preferring upward open near taskbar).
pub fn compute_menu_origin(
    anchor: (i32, i32),
    menu_w: i32,
    menu_h: i32,
    work: RectI32,
) -> (i32, i32) {
    let x = if anchor.0 + menu_w <= work.right {
        anchor.0
    } else {
        anchor.0.saturating_sub(menu_w)
    };
    let y = if anchor.1 + menu_h <= work.bottom {
        anchor.1
    } else {
        anchor.1.saturating_sub(menu_h)
    };
    let max_x = work.right.saturating_sub(menu_w).max(work.left);
    let max_y = work.bottom.saturating_sub(menu_h).max(work.top);
    (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb([f32; 3]);

impl Rgb {
    pub const fn from_u8(r: u8, g: u8, b: u8) -> Self {
        Self([r as f32, g as f32, b as f32])
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self([
            self.0[0] + (other.0[0] - self.0[0]) * t,
            self.0[1] + (other.0[1] - self.0[1]) * t,
            self.0[2] + (other.0[2] - self.0[2]) * t,
        ])
    }

    fn ch(v: f32) -> u32 {
        v.round().clamp(0.0, 255.0) as u32
    }

    fn pixel(self) -> u32 {
        (Self::ch(self.0[0]) << 16) | (Self::ch(self.0[1]) << 8) | Self::ch(self.0[2])
    }

    pub fn colorref(self) -> COLORREF {
        COLORREF(Self::ch(self.0[0]) | (Self::ch(self.0[1]) << 8) | (Self::ch(self.0[2]) << 16))
    }
}

pub struct MenuDibCanvas {
    dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

impl MenuDibCanvas {
    pub fn create(target: HDC, width: i32, height: i32) -> Option<Self> {
        let width = width.max(1);
        let height = height.max(1);
        unsafe {
            let dc = CreateCompatibleDC(Some(target));
            if dc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bmp) if !bmp.is_invalid() && !bits.is_null() => bmp,
                Ok(bmp) => {
                    if !bmp.is_invalid() {
                        let _ = DeleteObject(HGDIOBJ(bmp.0));
                    }
                    let _ = DeleteDC(dc);
                    return None;
                }
                Err(_) => {
                    let _ = DeleteDC(dc);
                    return None;
                }
            };
            let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.0));
            SetBkMode(dc, TRANSPARENT);
            Some(Self {
                dc,
                bitmap,
                old_bitmap,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        let _ = unsafe { GdiFlush() };
        unsafe {
            std::slice::from_raw_parts_mut(
                self.bits,
                usize::try_from(self.width * self.height).unwrap_or(0),
            )
        }
    }

    pub fn fill_gradient_glass(&mut self, top: Rgb, bottom: Rgb) {
        let w = self.width;
        let h = self.height.max(1);
        let pixels = self.pixels();
        for y in 0..h {
            let t = y as f32 / (h - 1).max(1) as f32;
            let row_px = top.mix(bottom, t).pixel();
            let start = (y * w) as usize;
            pixels[start..start + w as usize].fill(row_px);
        }
    }

    pub fn shade(
        &mut self,
        bounds: [f32; 4],
        mut sample: impl FnMut(f32, f32) -> Option<(Rgb, f32)>,
    ) {
        let width = self.width;
        let x0 = (bounds[0].floor() as i32).max(0);
        let y0 = (bounds[1].floor() as i32).max(0);
        let x1 = (bounds[2].ceil() as i32).min(width);
        let y1 = (bounds[3].ceil() as i32).min(self.height);
        let pixels = self.pixels();
        for y in y0..y1 {
            let row = (y * width) as usize;
            for x in x0..x1 {
                let Some((color, alpha)) = sample(x as f32 + 0.5, y as f32 + 0.5) else {
                    continue;
                };
                if alpha <= 0.0 {
                    continue;
                }
                let px = &mut pixels[row + x as usize];
                *px = if alpha >= 1.0 {
                    color.pixel()
                } else {
                    let old = *px;
                    Rgb([
                        ((old >> 16) & 0xFF) as f32,
                        ((old >> 8) & 0xFF) as f32,
                        (old & 0xFF) as f32,
                    ])
                    .mix(color, alpha)
                    .pixel()
                };
            }
        }
    }

    pub fn round_rect(
        &mut self,
        rect: [f32; 4],
        radius: f32,
        fill: Rgb,
        border: Option<(Rgb, f32)>,
    ) {
        self.shade(
            [rect[0] - 1.0, rect[1] - 1.0, rect[2] + 1.0, rect[3] + 1.0],
            |x, y| {
                let d = sdf_round_rect(x, y, rect, radius);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    return None;
                }
                if let Some((bcol, bw)) = border {
                    let inner = (0.5 - (d + bw)).clamp(0.0, 1.0);
                    Some((bcol.mix(fill, inner), cov))
                } else {
                    Some((fill, cov))
                }
            },
        );
    }

    fn disc(&mut self, cx: f32, cy: f32, radius: f32, fill: Rgb, ring: Option<(Rgb, f32)>) {
        let ext = radius + ring.map_or(1.5, |(_, w)| w + 1.5);
        self.shade([cx - ext, cy - ext, cx + ext, cy + ext], |x, y| {
            let dist = (x - cx).hypot(y - cy);
            let outer = radius + ring.map_or(0.0, |(_, w)| w);
            let cov = (0.5 - (dist - outer)).clamp(0.0, 1.0);
            if cov <= 0.0 {
                return None;
            }
            if let Some((rcol, _)) = ring {
                let inner = (0.5 - (dist - radius)).clamp(0.0, 1.0);
                Some((rcol.mix(fill, inner), cov))
            } else {
                Some((fill, cov))
            }
        });
    }

    pub fn fill_rect_px(&mut self, r: [i32; 4], color: Rgb) {
        let x0 = r[0].max(0);
        let y0 = r[1].max(0);
        let x1 = r[2].min(self.width);
        let y1 = r[3].min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let px = color.pixel();
        let w = self.width;
        let pixels = self.pixels();
        for y in y0..y1 {
            let row = (y * w) as usize;
            pixels[row + x0 as usize..row + x1 as usize].fill(px);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &self,
        lang: Lang,
        label: &str,
        rect: RECT,
        dpi: u32,
        font_dip: i32,
        bold: bool,
        color: Rgb,
        align: DRAW_TEXT_FORMAT,
    ) {
        if label.is_empty() || rect.right <= rect.left || rect.bottom <= rect.top {
            return;
        }
        let enforced_dip = font_dip.max(MIN_MENU_FONT_DIP);
        let font = create_menu_font(lang, enforced_dip, dpi, bold);
        if font.is_invalid() {
            return;
        }
        let mut utf16: Vec<u16> = label.encode_utf16().collect();
        let mut r = rect;
        // 会换行的从上往下排，其余的上下居中。
        let place = if align.contains(DT_WORDBREAK) {
            DT_NOPREFIX
        } else {
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
        };
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(font.0));
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, color.colorref());
            DrawTextW(self.dc, &mut utf16, &mut r, align | place);
            SelectObject(self.dc, old);
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }

    pub fn present(&self, target: HDC) {
        let _ = unsafe {
            BitBlt(
                target,
                0,
                0,
                self.width,
                self.height,
                Some(self.dc),
                0,
                0,
                SRCCOPY,
            )
        };
    }
}

impl Drop for MenuDibCanvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_bitmap);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

pub fn sdf_round_rect(x: f32, y: f32, rect: [f32; 4], radius: f32) -> f32 {
    let [x0, y0, x1, y1] = rect;
    let hw = (x1 - x0) * 0.5;
    let hh = (y1 - y0) * 0.5;
    let r = radius.min(hw).min(hh).max(0.0);
    let qx = (x - (x0 + x1) * 0.5).abs() - (hw - r);
    let qy = (y - (y0 + y1) * 0.5).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// 每种语言用系统界面自己的字体，日文用中文字体会出现中文字形。
const fn font_family(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "Microsoft YaHei UI",
        Lang::En => "Segoe UI",
        Lang::Ja => "Yu Gothic UI",
    }
}

pub fn create_menu_font(lang: Lang, font_dip: i32, dpi: u32, bold: bool) -> HFONT {
    let mut wide: Vec<u16> = font_family(lang).encode_utf16().take(31).collect();
    wide.push(0);
    let height = -scale_dip(font_dip.max(MIN_MENU_FONT_DIP), dpi).max(12);
    let weight = if bold {
        FW_BOLD.0 as i32
    } else {
        FW_NORMAL.0 as i32
    };
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            u32::from(DEFAULT_PITCH.0) | u32::from(FF_DONTCARE.0),
            PCWSTR(wide.as_ptr()),
        )
    }
}

pub fn unscale_dip(px: i32, dpi: u32) -> i32 {
    let safe_dpi = i64::from(dpi.max(48));
    ((i64::from(px) * 96 + safe_dpi / 2) / safe_dpi) as i32
}

pub fn scale_rect(r: RectI32, dpi: u32) -> RECT {
    RECT {
        left: scale_dip(r.left, dpi),
        top: scale_dip(r.top, dpi),
        right: scale_dip(r.right, dpi),
        bottom: scale_dip(r.bottom, dpi),
    }
}

fn paint_menu(
    target: HDC,
    client: RECT,
    dpi: u32,
    layout: &MenuLayout,
    hovered: Option<MenuAction>,
) {
    let w = client.right.saturating_sub(client.left).max(1);
    let h = client.bottom.saturating_sub(client.top).max(1);
    let Some(mut canvas) = MenuDibCanvas::create(target, w, h) else {
        return;
    };
    let s = dpi.max(48) as f32 / 96.0;

    // Dark-glass obsidian backdrop with subtle iridescent top highlight.
    let bg_top = Rgb::from_u8(28, 31, 41);
    let bg_bottom = Rgb::from_u8(18, 20, 27);
    let border_col = Rgb::from_u8(62, 70, 92);
    let divider_col = Rgb::from_u8(48, 54, 72);
    let header_col = Rgb::from_u8(148, 158, 182);
    let text_col = Rgb::from_u8(238, 242, 250);
    let hover_bg = Rgb::from_u8(46, 53, 72);
    let danger_hover_bg = Rgb::from_u8(88, 36, 44);
    let danger_text = Rgb::from_u8(255, 134, 146);
    let accent_cyan = Rgb::from_u8(44, 245, 229);
    let accent_amber = Rgb::from_u8(255, 198, 92);
    let pill_bg = Rgb::from_u8(34, 38, 52);
    let pill_selected_bg = Rgb::from_u8(42, 78, 96);

    canvas.fill_gradient_glass(bg_top, bg_bottom);
    let edge = (s.round() as i32).max(1);
    canvas.fill_rect_px([0, 0, w, edge], border_col);
    canvas.fill_rect_px([0, h - edge, w, h], border_col);
    canvas.fill_rect_px([0, 0, edge, h], border_col);
    canvas.fill_rect_px([w - edge, 0, w, h], border_col);

    // Subtle 2px top neon accent bar.
    let accent_h = (2.0 * s).round().max(1.0) as i32;
    let half_w = w / 2;
    canvas.fill_rect_px([edge, edge, half_w, edge + accent_h], accent_amber);
    canvas.fill_rect_px([half_w, edge, w - edge, edge + accent_h], accent_cyan);

    for &((from, to), y) in &layout.dividers_dip {
        let py = scale_dip(y, dpi);
        let (from, to) = (scale_dip(from + 2, dpi), scale_dip(to - 2, dpi));
        canvas.fill_rect_px([from, py, to, py + edge], divider_col);
    }
    let pad = scale_dip(12, dpi);
    for middle in [LEFT_WIDTH_DIP, ZOO_FROM_DIP] {
        let middle = scale_dip(middle, dpi);
        canvas.fill_rect_px([middle, pad, middle + edge, h - pad], divider_col);
    }

    for hdr in &layout.headers {
        let r = scale_rect(hdr.rect_dip, dpi);
        canvas.draw_text(
            layout.lang,
            hdr.label,
            r,
            dpi,
            hdr.font_dip,
            false,
            header_col,
            DT_LEFT,
        );
    }

    for item in &layout.items {
        let r = scale_rect(item.rect_dip, dpi);
        let rf = [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32];
        let is_hovered = hovered == Some(item.action);
        let item_lang = match item.action {
            MenuAction::Lang(lang) => lang,
            _ => layout.lang,
        };

        match item.visual {
            MenuItemVisual::Pill { selected } => {
                let fill = if selected {
                    pill_selected_bg
                } else if is_hovered {
                    hover_bg
                } else {
                    pill_bg
                };
                let border = if selected {
                    Some((accent_cyan, (1.2 * s).max(1.0)))
                } else {
                    Some((divider_col, (1.0 * s).max(1.0)))
                };
                canvas.round_rect(rf, 6.0 * s, fill, border);
                let col = if selected { accent_cyan } else { text_col };
                canvas.draw_text(
                    item_lang,
                    item.label,
                    r,
                    dpi,
                    item.font_dip,
                    selected,
                    col,
                    DT_CENTER,
                );
            }
            MenuItemVisual::Radio { checked } => {
                if is_hovered {
                    canvas.round_rect(rf, 6.0 * s, hover_bg, None);
                }
                let cy = (rf[1] + rf[3]) * 0.5;
                let cx = rf[0] + 14.0 * s;
                if checked {
                    canvas.disc(cx, cy, 4.2 * s, accent_cyan, Some((bg_bottom, 1.0 * s)));
                } else {
                    canvas.disc(cx, cy, 4.0 * s, bg_bottom, Some((header_col, 1.2 * s)));
                }
                let text_rect = RECT {
                    left: r.left + scale_dip(26, dpi),
                    top: r.top,
                    right: r.right - scale_dip(8, dpi),
                    bottom: r.bottom,
                };
                let col = if checked { accent_cyan } else { text_col };
                canvas.draw_text(
                    item_lang,
                    item.label,
                    text_rect,
                    dpi,
                    item.font_dip,
                    checked,
                    col,
                    DT_LEFT,
                );
            }
            MenuItemVisual::Action { danger } => {
                if is_hovered {
                    let bg = if danger { danger_hover_bg } else { hover_bg };
                    canvas.round_rect(rf, 6.0 * s, bg, None);
                }
                let text_rect = RECT {
                    left: r.left + scale_dip(10, dpi),
                    top: r.top,
                    right: r.right - scale_dip(10, dpi),
                    bottom: r.bottom,
                };
                let col = if danger { danger_text } else { text_col };
                canvas.draw_text(
                    item_lang,
                    item.label,
                    text_rect,
                    dpi,
                    item.font_dip,
                    false,
                    col,
                    DT_LEFT,
                );
            }
        }
    }

    canvas.present(target);
}

struct MenuWindowData {
    owner_hwnd: HWND,
    dpi: u32,
    layout: MenuLayout,
    hovered: Option<MenuAction>,
    pressed: Option<MenuAction>,
    tracking_leave: bool,
    visible: bool,
    wait_button_release: bool,
}

/// Persistent non-activating dark-glass context menu popup window.
pub struct ContextMenuPopup {
    hwnd: HWND,
    data: *mut RefCell<MenuWindowData>,
}

impl ContextMenuPopup {
    pub fn create(owner_hwnd: HWND) -> Result<Self, String> {
        ensure_menu_class_registered()?;
        let hinstance = unsafe { GetModuleHandleW(None) }
            .map_err(|err| format!("GetModuleHandleW failed: {err}"))?;

        let layout = build_menu_layout(
            &MenuState {
                follow: false,
                skin: Skin::default(),
                size: 80,
                speed: 900,
                play: true,
                mood: true,
                lang: text::lang(),
                deck: Deck::default(),
                pace: Pace::default(),
                zoo: None,
                review: Pace::default(),
            },
            text::text(),
        );
        let boxed = Box::new(RefCell::new(MenuWindowData {
            owner_hwnd,
            dpi: 96,
            layout,
            hovered: None,
            pressed: None,
            tracking_leave: false,
            visible: false,
            wait_button_release: false,
        }));
        let raw_ptr = Box::into_raw(boxed);

        let ex_style = WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                MENU_CLASS_NAME,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(HINSTANCE(hinstance.0)),
                Some(raw_ptr.cast()),
            )
        }
        .map_err(|err| {
            // SAFETY: creation failed before WM_NCDESTROY could free `raw_ptr`.
            unsafe {
                drop(Box::from_raw(raw_ptr));
            }
            format!("CreateWindowExW(menu) failed: {err}")
        })?;

        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 242, LWA_ALPHA);
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const pref).cast(),
                size_of::<u32>() as u32,
            );
            let border = COLORREF(0x005C_463E); // subtle cool slate border
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const border).cast(),
                size_of::<COLORREF>() as u32,
            );
        }

        Ok(Self {
            hwnd,
            data: raw_ptr,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn show_at(&self, anchor: (i32, i32), state: MenuState) {
        if self.hwnd.is_invalid() || !unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
            return;
        }
        let pt = POINT {
            x: anchor.0,
            y: anchor.1,
        };
        let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            RectI32::new(
                info.rcWork.left,
                info.rcWork.top,
                info.rcWork.right,
                info.rcWork.bottom,
            )
        } else {
            RectI32::new(0, 0, 1920, 1080)
        };

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let dpi = if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
            .is_ok()
        {
            dpi_x.max(48)
        } else {
            96
        };

        let layout = build_menu_layout(&state, text::text());
        let width_px = scale_dip(layout.width_dip, dpi);
        let height_px = scale_dip(layout.height_dip, dpi);
        let (x, y) = compute_menu_origin(anchor, width_px, height_px, work);

        // SAFETY: `self.data` remains valid while `self.hwnd` is alive.
        if let Ok(mut guard) = unsafe { (*self.data).try_borrow_mut() } {
            guard.dpi = dpi;
            guard.layout = layout;
            guard.hovered = None;
            guard.pressed = None;
            guard.tracking_leave = false;
            guard.visible = true;
            guard.wait_button_release = is_mouse_button_down();
        }

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                width_px,
                height_px,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = SetTimer(
                Some(self.hwnd),
                MENU_DISMISS_TIMER_ID,
                MENU_DISMISS_POLL_MS,
                None,
            );
        }
    }

    pub fn hide(&self) {
        if self.hwnd.is_invalid() || !unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
            return;
        }
        hide_menu_hwnd(self.hwnd, self.data);
    }

    pub fn destroy(&mut self) {
        if !self.hwnd.is_invalid() && unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
        self.hwnd = HWND::default();
        self.data = std::ptr::null_mut();
    }
}

impl Drop for ContextMenuPopup {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn ensure_menu_class_registered() -> Result<(), String> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            let hinstance = unsafe { GetModuleHandleW(None) }
                .map_err(|err| format!("GetModuleHandleW failed: {err}"))?;
            let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(menu_wnd_proc),
                hInstance: HINSTANCE(hinstance.0),
                hCursor: cursor,
                lpszClassName: MENU_CLASS_NAME,
                ..Default::default()
            };
            let atom = unsafe { RegisterClassW(&wc) };
            if atom == 0 {
                return Err("RegisterClassW(menu) failed".to_owned());
            }
            Ok(())
        })
        .clone()
}

fn is_mouse_button_down() -> bool {
    unsafe {
        (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(i32::from(VK_RBUTTON.0)) as u16 & 0x8000) != 0
    }
}

fn hide_menu_hwnd(hwnd: HWND, ptr: *mut RefCell<MenuWindowData>) {
    unsafe {
        let _ = KillTimer(Some(hwnd), MENU_DISMISS_TIMER_ID);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    if !ptr.is_null()
        && let Ok(mut guard) = unsafe { (*ptr).try_borrow_mut() }
    {
        guard.visible = false;
        guard.hovered = None;
        guard.pressed = None;
        guard.tracking_leave = false;
    }
}

unsafe extern "system" fn menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut RefCell<MenuWindowData>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    if msg == WM_NCDESTROY {
        unsafe {
            let _ = KillTimer(Some(hwnd), MENU_DISMISS_TIMER_ID);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
        }
        return LRESULT(0);
    }

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_CANCELMODE => {
            hide_menu_hwnd(hwnd, ptr);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut client = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut client) };
            if let Ok(guard) = unsafe { (*ptr).try_borrow() } {
                paint_menu(hdc, client, guard.dpi, &guard.layout, guard.hovered);
            }
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (px, py) = unpack_signed_point(lparam.0);
            let mut need_repaint = false;
            let mut need_track = false;
            if let Ok(mut guard) = unsafe { (*ptr).try_borrow_mut() } {
                let x_dip = unscale_dip(px, guard.dpi);
                let y_dip = unscale_dip(py, guard.dpi);
                let hit = hit_test_menu(&guard.layout, x_dip, y_dip);
                if guard.hovered != hit {
                    guard.hovered = hit;
                    need_repaint = true;
                }
                if !guard.tracking_leave {
                    guard.tracking_leave = true;
                    need_track = true;
                }
            }
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
            }
            if need_repaint {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let mut need_repaint = false;
            if let Ok(mut guard) = unsafe { (*ptr).try_borrow_mut() } {
                guard.tracking_leave = false;
                if guard.hovered.is_some() {
                    guard.hovered = None;
                    need_repaint = true;
                }
            }
            if need_repaint {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (px, py) = unpack_signed_point(lparam.0);
            if let Ok(mut guard) = unsafe { (*ptr).try_borrow_mut() } {
                let x_dip = unscale_dip(px, guard.dpi);
                let y_dip = unscale_dip(py, guard.dpi);
                guard.pressed = hit_test_menu(&guard.layout, x_dip, y_dip);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (px, py) = unpack_signed_point(lparam.0);
            let mut dispatch: Option<(HWND, MenuAction)> = None;
            if let Ok(mut guard) = unsafe { (*ptr).try_borrow_mut() } {
                let x_dip = unscale_dip(px, guard.dpi);
                let y_dip = unscale_dip(py, guard.dpi);
                let hit = hit_test_menu(&guard.layout, x_dip, y_dip);
                if hit.is_some() && hit == guard.pressed {
                    dispatch = hit.map(|act| (guard.owner_hwnd, act));
                }
                guard.pressed = None;
            }
            hide_menu_hwnd(hwnd, ptr);
            if let Some((owner, action)) = dispatch {
                let _ = unsafe {
                    PostMessageW(
                        Some(owner),
                        WM_APP_MENU_ACTION,
                        WPARAM(action.to_wparam()),
                        LPARAM(0),
                    )
                };
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == MENU_DISMISS_TIMER_ID => {
            let esc_down =
                unsafe { (GetAsyncKeyState(i32::from(VK_ESCAPE.0)) as u16 & 0x8000) != 0 };
            if esc_down {
                hide_menu_hwnd(hwnd, ptr);
                return LRESULT(0);
            }
            let btn_down = is_mouse_button_down();
            let mut should_dismiss = false;
            if let Ok(mut guard) = unsafe { (*ptr).try_borrow_mut() } {
                if !guard.visible {
                    return LRESULT(0);
                }
                if guard.wait_button_release {
                    if !btn_down {
                        guard.wait_button_release = false;
                    }
                } else if btn_down {
                    let mut cursor = POINT::default();
                    let mut rect = RECT::default();
                    if unsafe { GetCursorPos(&mut cursor) }.is_ok()
                        && unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
                    {
                        let inside = cursor.x >= rect.left
                            && cursor.x < rect.right
                            && cursor.y >= rect.top
                            && cursor.y < rect.bottom;
                        if !inside {
                            should_dismiss = true;
                        }
                    }
                }
            }
            if should_dismiss {
                hide_menu_hwnd(hwnd, ptr);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::GetTextExtentPoint32W;

    use super::*;

    const STATE: MenuState = MenuState {
        follow: true,
        skin: Skin::Cat,
        size: 80,
        speed: 900,
        play: true,
        mood: true,
        lang: Lang::Zh,
        deck: Deck::JaN3,
        pace: Pace::Focus,
        review: Pace::Minutes10,
        zoo: Some(ZooState {
            fight: false,
            board: true,
            veil: 1,
            right_key: false,
        }),
    };

    /// 真的用系统字体量一遍，三种语言在常见缩放下都放得下，不会被切掉。
    #[test]
    fn every_label_fits_in_every_language() {
        let dc = unsafe { CreateCompatibleDC(None) };
        for lang in Lang::ALL {
            let state = MenuState { lang, ..STATE };
            let layout = build_menu_layout(&state, lang.text());
            let headers = layout
                .headers
                .iter()
                .map(|h| (lang, h.label, h.rect_dip, 0, h.font_dip, false));
            let items = layout.items.iter().map(|i| {
                // 文字两边留的空，和 paint_menu 一致；选中的项是粗体，按粗体量。
                let (inset, bold) = match i.visual {
                    MenuItemVisual::Pill { .. } => (8, true),
                    MenuItemVisual::Radio { .. } => (34, true),
                    MenuItemVisual::Action { .. } => (20, false),
                };
                let item_lang = match i.action {
                    MenuAction::Lang(l) => l,
                    _ => lang,
                };
                (item_lang, i.label, i.rect_dip, inset, i.font_dip, bold)
            });
            for (font_lang, label, r, inset, font_dip, bold) in headers.chain(items) {
                for dpi in [96, 120, 144, 192] {
                    let wide: Vec<u16> = label.encode_utf16().collect();
                    let mut size = SIZE::default();
                    unsafe {
                        let font = create_menu_font(font_lang, font_dip, dpi, bold);
                        let old = SelectObject(dc, HGDIOBJ(font.0));
                        assert!(GetTextExtentPoint32W(dc, &wide, &mut size).as_bool());
                        SelectObject(dc, old);
                        let _ = DeleteObject(HGDIOBJ(font.0));
                    }
                    let room = scale_dip(r.right - r.left - inset, dpi);
                    assert!(
                        size.cx > 0 && size.cx <= room,
                        "{label}: {} / {room} ({dpi} dpi)",
                        size.cx
                    );
                }
            }
        }
        let _ = unsafe { DeleteDC(dc) };
    }

    #[test]
    fn every_item_is_reachable_and_survives_the_message_round_trip() {
        let layout = build_menu_layout(&STATE, Lang::Zh.text());
        assert_eq!(
            layout.items.len(),
            2 + Skin::ALL.len()
                + SIZES.len()
                + SPEEDS.len()
                + 4
                + Lang::ALL.len()
                + 5
                + 2
                + Pace::ALL.len()
                + Pace::REVIEW.len()
                + Deck::ALL.len()
                + 3
                // 动物园：三对开关，三档灰层，开一局，房间和战绩。
                + 11
        );
        for item in &layout.items {
            let r = item.rect_dip;
            assert!(r.left >= 0 && r.right <= layout.width_dip);
            assert!(r.top >= 0 && r.bottom <= layout.height_dip);
            assert!(item.font_dip >= MIN_MENU_FONT_DIP);
            let hit = hit_test_menu(&layout, (r.left + r.right) / 2, (r.top + r.bottom) / 2);
            assert_eq!(hit, Some(item.action));
            assert_eq!(
                MenuAction::from_wparam(item.action.to_wparam()),
                Some(item.action)
            );
        }
        let selected = layout
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i.visual,
                    MenuItemVisual::Pill { selected: true }
                        | MenuItemVisual::Radio { checked: true }
                )
            })
            .count();
        assert_eq!(selected, 14);
        let outside = MenuState { zoo: None, ..STATE };
        let layout = build_menu_layout(&outside, Lang::Zh.text());
        let zoo = |i: &&MenuHitItem| matches!(i.action, MenuAction::Zoo(_));
        let zoo: Vec<_> = layout.items.iter().filter(zoo).collect();
        assert!(zoo.len() == 1 && zoo[0].action == MenuAction::Zoo(Act::Join));
        // 常见的小屏幕也放得下。
        assert!(layout.height_dip <= 720, "{}", layout.height_dip);
    }

    #[test]
    fn menu_opens_inside_a_screen_with_negative_coordinates() {
        let work = RectI32::new(-1920, -1080, 0, -48);
        let (x, y) = compute_menu_origin((-20, -60), 246, 380, work);
        assert!(x >= work.left && x + 246 <= work.right);
        assert!(y >= work.top && y + 380 <= work.bottom);
    }
}
