//! 单词卡和 AI 设置共用的深色小窗口：自己画标题栏和按钮，能圈选、能打字的地方才用系统的文字框。
//!
//! 窗口只把用户做了什么记下来，主循环每帧取走再处理，所以这里从不碰程序的状态。

use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    HINSTANCE, HWND, LPARAM, LRESULT, POINT, POINTL, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_CENTER, DT_LEFT, DT_RIGHT,
    DT_WORDBREAK, DeleteDC, DeleteObject, EndPaint, FW_BOLD, FW_NORMAL, GetMonitorInfoW,
    GetTextExtentPoint32W, HDC, HFONT, HGDIOBJ, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SelectObject, SetBkColor,
    SetTextColor,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Controls::RichEdit::{
    CFE_UNDERLINE, CFM_COLOR, CFM_UNDERLINE, CHARFORMATW, CHARRANGE, EM_EXGETSEL, EM_EXSETSEL,
    EM_SETBKGNDCOLOR, EM_SETCHARFORMAT, EM_SETEVENTMASK, EM_SETLANGOPTIONS, EM_SETPARAFORMAT,
    EN_MSGFILTER, EN_SELCHANGE, ENM_MOUSEEVENTS, ENM_SELCHANGE, MSGFILTER, PARAFORMAT, PFA_CENTER,
    PFM_ALIGNMENT, SCF_ALL, SCF_SELECTION, SELCHANGE,
};
use windows::Win32::UI::Controls::{
    EM_CHARFROMPOS, EM_POSFROMCHAR, EM_SCROLLCARET, EM_SETREADONLY, NMHDR, SetWindowTheme,
    WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE,
    ES_NOHIDESEL, ES_PASSWORD, ES_READONLY, GWLP_USERDATA, GetClientRect, GetCursorPos,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HWND_TOP, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, IsChild, IsWindowVisible, LoadCursorW, MA_ACTIVATE, MA_NOACTIVATE,
    RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageW, SetCursor, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, WINDOW_STYLE, WM_CAPTURECHANGED, WM_CLOSE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC,
    WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL,
    WM_MOUSEMOVE, WM_NOTIFY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VSCROLL,
    WindowFromPoint,
};
use windows::core::{PCWSTR, w};

use crate::menu::{MenuDibCanvas, Rgb, scale_rect, sdf_round_rect, unscale_dip};
use crate::web::wide;
use moni_core::geometry::{RectI32, scale_dip, unpack_signed_point};
use moni_core::text;

const PANEL_CLASS: PCWSTR = w!("MoniCat.Panel.v1");
const CHIP_CLASS: PCWSTR = w!("MoniCat.Chip.v1");

/// 标题栏多高（DIP）。
pub const BAR: i32 = 32;
/// 手抖一点还算是点，不算拖。
const CLICK_SLOP: i32 = 6;

const BACK: Rgb = Rgb::from_u8(24, 27, 36);
const FIELD: Rgb = Rgb::from_u8(34, 38, 52);
const EDGE: Rgb = Rgb::from_u8(62, 70, 92);
const HOVER: Rgb = Rgb::from_u8(46, 53, 72);
pub const MAIN: Rgb = Rgb::from_u8(238, 242, 250);
pub const QUIET: Rgb = Rgb::from_u8(160, 170, 194);
pub const ACCENT: Rgb = Rgb::from_u8(44, 245, 229);
const ACCENT_BACK: Rgb = Rgb::from_u8(42, 78, 96);
pub const GOOD: Rgb = Rgb::from_u8(98, 222, 142);
pub const BAD: Rgb = Rgb::from_u8(255, 134, 146);

/// 按钮按了做什么。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Do {
    Close,
    Times,
    Speak,
    Auto,
    Skip,
    Keep,
    /// 第几个字典。
    Dictionary(usize),
    Explain,
    Ask,
    Fold,
    Style(usize),
    Settings,
    /// 把圈选的字放进单词本。
    Pick,
    Provider(usize),
    Model(usize),
    Page,
    Test,
    Forget,
    /// 动物园：加入房间。
    ZooJoin,
    /// 去下载新版本；以后再说。
    Download,
    Later,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Click(Do),
    /// 在卡片上按下，真为按在空白处。
    Press(bool),
    /// 拖了多远（DIP）。
    Pull(f64, f64),
    Release,
    Cancel,
    /// 触控板左右滑或者滚轮左右拨（DIP）。
    Wheel(f64),
    /// 点了解释里的网页。
    Open(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Text {
        size: i32,
        bold: bool,
        wrap: bool,
    },
    Button,
    /// 最显眼的那个按钮。
    Primary,
    Pill(bool),
    /// 播放，真为停止。
    Play(bool),
    /// 文字框的底。
    Field,
}

/// 窗口里画的一样东西，位置按 DIP。
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub what: Option<Do>,
    pub rect: RectI32,
    pub label: String,
    pub look: Look,
    pub color: Rgb,
    pub align: Align,
}

impl Item {
    pub fn text(rect: RectI32, label: impl Into<String>, size: i32, color: Rgb) -> Self {
        Self {
            what: None,
            rect,
            label: label.into(),
            look: Look::Text {
                size,
                bold: false,
                wrap: false,
            },
            color,
            align: Align::Left,
        }
    }

    pub fn wrapped(rect: RectI32, label: impl Into<String>, size: i32, color: Rgb) -> Self {
        let mut made = Self::text(rect, label, size, color);
        made.look = Look::Text {
            size,
            bold: false,
            wrap: true,
        };
        made
    }

    pub fn button(rect: RectI32, label: impl Into<String>, look: Look, what: Do) -> Self {
        Self {
            what: Some(what),
            rect,
            label: label.into(),
            look,
            color: MAIN,
            align: Align::Center,
        }
    }

    /// 没有边框、能点的字。
    pub fn link(rect: RectI32, label: impl Into<String>, color: Rgb, what: Do) -> Self {
        let mut made = Self::text(rect, label, 12, color);
        made.what = Some(what);
        made
    }

    pub fn aligned(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    pub fn bold(mut self) -> Self {
        if let Look::Text { bold, .. } = &mut self.look {
            *bold = true;
        }
        self
    }
}

pub fn hit(items: &[Item], at: (i32, i32)) -> Option<Do> {
    items
        .iter()
        .rev()
        .find(|i| i.what.is_some() && i.rect.contains(at.0, at.1))
        .and_then(|i| i.what)
}

/// 鼠标按着的时候在做什么。
#[derive(Clone, Copy, Debug, Default)]
enum Hold {
    #[default]
    None,
    /// 拖标题栏：光标离窗口左上角多远（像素）。
    Title((i32, i32)),
    Press {
        what: Option<Do>,
        start: (i32, i32),
        last: (i32, i32),
        moved: bool,
    },
}

/// 解释里能点的网页：从哪到哪、网址。
pub type Spot = (usize, usize, String);

struct Shared {
    events: RefCell<Vec<Event>>,
    items: RefCell<Vec<Item>>,
    title: RefCell<String>,
    chip: RefCell<String>,
    size: Cell<(i32, i32)>,
    dpi: Cell<u32>,
    hover: Cell<Option<Do>>,
    hold: Cell<Hold>,
    /// 能圈选的文字框。
    boxes: RefCell<Vec<HWND>>,
    /// 最后一个文字框里的网页。
    spots: RefCell<Vec<Spot>>,
}

impl Shared {
    fn push(&self, event: Event) {
        self.events.borrow_mut().push(event);
    }

    fn close_box(&self) -> RectI32 {
        let wide = self.size.get().0;
        RectI32::new(wide - 38, 2, wide - 4, BAR - 2)
    }

    fn hit(&self, at: (i32, i32)) -> Option<Do> {
        if self.close_box().contains(at.0, at.1) {
            return Some(Do::Close);
        }
        hit(&self.items.borrow(), at)
    }
}

pub struct Panel {
    hwnd: HWND,
    chip: HWND,
    /// 窗口过程一直用着它的地址，所以放在堆上，窗口销毁之后才释放。
    shared: Box<Shared>,
}

impl Panel {
    pub fn create() -> Result<Self, String> {
        register()?;
        let shared = Box::new(Shared {
            events: RefCell::default(),
            items: RefCell::default(),
            title: RefCell::default(),
            chip: RefCell::default(),
            size: Cell::new((100, 100)),
            dpi: Cell::new(96),
            hover: Cell::default(),
            hold: Cell::default(),
            boxes: RefCell::default(),
            spots: RefCell::default(),
        });
        let hwnd = window(
            PANEL_CLASS,
            WS_POPUP | WS_CLIPCHILDREN,
            None,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        )?;
        let made = |chip| Self { hwnd, chip, shared };
        let chip = window(
            CHIP_CLASS,
            WS_CHILD | WS_CLIPSIBLINGS,
            Some(hwnd),
            Default::default(),
        );
        // 从这里起出错也会由 `Drop` 销毁窗口。
        let made = made(*chip.as_ref().unwrap_or(&HWND::default()));
        chip?;
        // SAFETY: `shared` 活得比窗口久，见 `Drop`。
        unsafe {
            let at = &raw const *made.shared as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, at);
            SetWindowLongPtrW(made.chip, GWLP_USERDATA, at);
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const round).cast(),
                size_of::<u32>() as u32,
            );
        }
        Ok(made)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn dpi(&self) -> u32 {
        self.shared.dpi.get()
    }

    pub fn is_open(&self) -> bool {
        // SAFETY: 窗口有效。
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.shared.events.take()
    }

    pub fn set_title(&self, title: &str) {
        if *self.shared.title.borrow() != title {
            title.clone_into(&mut self.shared.title.borrow_mut());
            let title = wide(title);
            // SAFETY: 字符串以零结尾。
            let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(title.as_ptr())) };
            self.redraw();
        }
    }

    fn redraw(&self) {
        // SAFETY: 窗口有效。
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    /// 换上新的内容，没变就不重画。
    pub fn set_items(&self, items: Vec<Item>) {
        if *self.shared.items.borrow() != items {
            self.shared.items.replace(items);
            self.redraw();
        }
    }

    /// 改窗口大小，左上角不动；变高后下面放不下就往上挪，留在现在这块屏幕里。
    pub fn resize(&self, size: (i32, i32)) {
        let r = self.frame();
        let (wide, high) = (scale_dip(size.0, self.dpi()), scale_dip(size.1, self.dpi()));
        let same = self.shared.size.replace(size) == size;
        if same && (r.right - r.left, r.bottom - r.top) == (wide, high) {
            return;
        }
        // 只是换了缩放不一样的屏幕时不挪，用户正拖着它。
        let top = match self.work() {
            Some(work) if !same && self.is_open() => r.top.min(work.bottom - high).max(work.top),
            _ => r.top,
        };
        self.place((r.left, top), (wide, high));
        self.redraw();
    }

    fn place(&self, at: (i32, i32), size: (i32, i32)) {
        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        // SAFETY: 窗口有效。
        let _ = unsafe { SetWindowPos(self.hwnd, None, at.0, at.1, size.0, size.1, flags) };
    }

    /// 窗口现在在哪块屏幕上，不含任务栏（像素）。
    fn work(&self) -> Option<RECT> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: 窗口有效，`cbSize` 已填好。
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut info).as_bool()
        }
        .then_some(info.rcWork)
    }

    /// 窗口在屏幕上的位置（像素）。
    pub fn frame(&self) -> RectI32 {
        let mut r = RECT::default();
        // SAFETY: 窗口有效。
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        RectI32::new(r.left, r.top, r.right, r.bottom)
    }

    /// 打开在这里（像素），不抢焦点。
    pub fn open(&self, at: (i32, i32), dpi: u32) {
        self.shared.dpi.set(dpi);
        let size = self.shared.size.get();
        self.place(at, (scale_dip(size.0, dpi), scale_dip(size.1, dpi)));
        // SAFETY: 窗口有效。
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            // 排到最前面，角色跳起来也挡不到。
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }

    pub fn close(&self) {
        // SAFETY: 窗口有效。
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    /// 鼠标停在哪个按钮上。
    pub fn hover(&self) -> Option<Do> {
        self.shared.hover.get()
    }

    /// 浮在最上面的小按钮，`at` 是左上角（像素）；为空就收起来。
    pub fn float_chip(&self, at: Option<(i32, i32)>, size: (i32, i32), label: &str) {
        let Some(at) = at else {
            // SAFETY: 窗口有效。
            let _ = unsafe { ShowWindow(self.chip, SW_HIDE) };
            return;
        };
        let changed = self.shared.chip.replace(label.to_owned()) != label;
        // SAFETY: 窗口有效。
        unsafe {
            let (x, y) = (scale_dip(size.0, self.dpi()), scale_dip(size.1, self.dpi()));
            let _ = SetWindowPos(self.chip, Some(HWND_TOP), at.0, at.1, x, y, SWP_NOACTIVATE);
            let _ = ShowWindow(self.chip, SW_SHOWNOACTIVATE);
            if changed {
                let _ = InvalidateRect(Some(self.chip), None, false);
            }
        }
    }

    pub fn has_chip(&self) -> bool {
        // SAFETY: 窗口有效。
        unsafe { IsWindowVisible(self.chip) }.as_bool()
    }

    /// 键盘正在这个窗口里打字。
    pub fn has_focus(&self) -> bool {
        // SAFETY: 窗口有效。
        unsafe { IsChild(self.hwnd, GetFocus()) }.as_bool()
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: 先断开 `shared` 再销毁，之后窗口过程不会再用到它。
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            SetWindowLongPtrW(self.chip, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// 用哪种字体。日语要用日文字体，不然同一个汉字会画成中文字形。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Face {
    Ja,
    En,
    /// 界面语言自己的字体。
    Ui,
}

/// 字体、多大（DIP）、粗不粗。
pub type Style = (Face, i32, bool);

fn font(style: Style, dpi: u32) -> HFONT {
    let name = match (style.0, text::lang()) {
        (Face::Ja, _) | (Face::Ui, text::Lang::Ja) => "Yu Gothic UI",
        (Face::Ui, text::Lang::Zh) => "Microsoft YaHei UI",
        _ => "Segoe UI",
    };
    let name = wide(name);
    let weight = if style.2 { FW_BOLD } else { FW_NORMAL };
    // SAFETY: 字符串以零结尾。
    unsafe {
        CreateFontW(
            -scale_dip(style.1, dpi),
            0,
            0,
            0,
            weight.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            PCWSTR(name.as_ptr()),
        )
    }
}

/// 一行字多宽、多高（像素）。
pub fn measure(line: &str, style: Style, dpi: u32) -> (i32, i32) {
    let wide: Vec<u16> = line.encode_utf16().collect();
    let mut size = SIZE::default();
    // SAFETY: 用完都还原并删掉。
    unsafe {
        let dc = CreateCompatibleDC(None);
        let font = font(style, dpi);
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteDC(dc);
    }
    (size.cx, size.cy)
}

/// 系统的文字框，窗口销毁时跟着销毁。
struct Control {
    hwnd: HWND,
    font: Cell<HFONT>,
    rect: Cell<Option<RectI32>>,
}

impl Control {
    fn create(panel: &Panel, class: PCWSTR, style: WINDOW_STYLE) -> Result<Self, String> {
        let style = WS_CHILD | WS_CLIPSIBLINGS | style;
        let hwnd = window(class, style, Some(panel.hwnd), Default::default())?;
        // 滚动条也用深色的；老系统没有就算了。
        // SAFETY: 窗口有效。
        let _ = unsafe { SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None) };
        Ok(Self {
            hwnd,
            font: Cell::default(),
            rect: Cell::new(None),
        })
    }

    fn send(&self, msg: u32, wp: usize, lp: isize) -> isize {
        // SAFETY: 窗口有效；带指针的消息由调用的地方保证指针有效。
        unsafe { SendMessageW(self.hwnd, msg, Some(WPARAM(wp)), Some(LPARAM(lp))) }.0
    }

    /// 摆到哪里（像素），为空就藏起来。
    fn place(&self, rect: Option<RectI32>) {
        if self.rect.replace(rect) == rect {
            return;
        }
        // SAFETY: 窗口有效。
        unsafe {
            if let Some(r) = rect {
                let flags = SWP_NOACTIVATE | SWP_NOZORDER;
                let (x, y) = (r.right - r.left, r.bottom - r.top);
                let _ = SetWindowPos(self.hwnd, None, r.left, r.top, x, y, flags);
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    fn set_font(&self, style: Style, dpi: u32) {
        let made = font(style, dpi);
        self.send(WM_SETFONT, made.0 as usize, 1);
        let old = self.font.replace(made);
        // SAFETY: 文字框已经换用新的字体。
        let _ = unsafe { DeleteObject(HGDIOBJ(old.0)) };
    }

    fn set_text(&self, text: &str) {
        let text = wide(text);
        // SAFETY: 字符串以零结尾。
        let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(text.as_ptr())) };
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        // SAFETY: 窗口可能已经跟着上一层销毁了，那样只是返回错误；字体不再有人用。
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(HGDIOBJ(self.font.get().0));
        }
    }
}

/// 只能看和圈选的文字。
pub struct Reading {
    control: Control,
    centered: bool,
    text: RefCell<String>,
    shown: Cell<Option<(Style, u32)>>,
}

impl Reading {
    pub fn create(panel: &Panel, scrolls: bool) -> Result<Self, String> {
        static LOADED: OnceLock<bool> = OnceLock::new();
        // SAFETY: 系统自带的库，一直留着不卸载。
        if !LOADED.get_or_init(|| unsafe { LoadLibraryW(w!("msftedit.dll")) }.is_ok()) {
            return Err("LoadLibraryW(msftedit)".to_owned());
        }
        let mut style = ES_MULTILINE | ES_READONLY | ES_NOHIDESEL;
        if scrolls {
            style |= ES_AUTOVSCROLL;
        }
        let mut style = WINDOW_STYLE(style as u32);
        if scrolls {
            style |= WS_VSCROLL;
        }
        let control = Control::create(panel, w!("RICHEDIT50W"), style)?;
        let back = if scrolls { FIELD } else { BACK };
        control.send(EM_SETBKGNDCOLOR, 0, back.colorref().0 as isize);
        // 不要自作主张换字体，日文和中文的字形会混在一起。
        control.send(EM_SETLANGOPTIONS, 0, 0);
        let events = ENM_MOUSEEVENTS | ENM_SELCHANGE;
        control.send(EM_SETEVENTMASK, 0, events as isize);
        panel.shared.boxes.borrow_mut().push(control.hwnd);
        Ok(Self {
            control,
            centered: !scrolls,
            text: RefCell::default(),
            shown: Cell::new(None),
        })
    }

    /// 写上文字。`spots` 是能点的网页，只有最后建立的那个文字框可以有。
    pub fn set(&self, panel: &Panel, text: &str, style: Style, color: Rgb, spots: &[Spot]) {
        let look = Some((style, panel.dpi()));
        if self.shown.replace(look) == look && *self.text.borrow() == text {
            return;
        }
        text.clone_into(&mut self.text.borrow_mut());
        self.control.set_font(style, panel.dpi());
        self.control.set_text(text);
        self.paint(SCF_ALL, color, false);
        if self.centered {
            let mut p = PARAFORMAT {
                cbSize: size_of::<PARAFORMAT>() as u32,
                dwMask: PFM_ALIGNMENT,
                ..Default::default()
            };
            p.wAlignment = PFA_CENTER;
            self.select(0, -1);
            self.control
                .send(EM_SETPARAFORMAT, 0, &raw const p as isize);
        } else {
            for (from, to, _) in spots {
                self.select(*from as i32, *to as i32);
                self.paint(SCF_SELECTION, ACCENT, true);
            }
            panel.shared.spots.replace(spots.to_vec());
        }
        self.select(0, 0);
    }

    fn paint(&self, which: u32, color: Rgb, underline: bool) {
        let mut f = CHARFORMATW {
            cbSize: size_of::<CHARFORMATW>() as u32,
            dwMask: CFM_COLOR | CFM_UNDERLINE,
            crTextColor: color.colorref(),
            ..Default::default()
        };
        if underline {
            f.dwEffects = CFE_UNDERLINE;
        }
        self.control
            .send(EM_SETCHARFORMAT, which as usize, &raw const f as isize);
    }

    pub fn select(&self, from: i32, to: i32) {
        let range = CHARRANGE {
            cpMin: from,
            cpMax: to,
        };
        self.control.send(EM_EXSETSEL, 0, &raw const range as isize);
    }

    pub fn show_end(&self) {
        let end = self.text.borrow().encode_utf16().count() as i32;
        self.select(end, end);
        self.control.send(EM_SCROLLCARET, 0, 0);
    }

    pub fn place(&self, rect: Option<RectI32>) {
        self.control.place(rect);
    }

    pub fn is_shown(&self) -> bool {
        self.control.rect.get().is_some()
    }

    /// 圈了哪一段。
    pub fn selection(&self) -> Option<(usize, usize)> {
        let mut r = CHARRANGE::default();
        self.control.send(EM_EXGETSEL, 0, &raw mut r as isize);
        let (from, to) = (
            usize::try_from(r.cpMin).ok()?,
            usize::try_from(r.cpMax).ok()?,
        );
        // 全选时会多算一个结尾。
        let to = to.min(self.text.borrow().encode_utf16().count());
        (to > from).then_some((from, to))
    }

    pub fn text(&self) -> String {
        self.text.borrow().clone()
    }

    /// 第几个字在窗口里的位置（像素）；滚出去看不到了为空。
    pub fn spot(&self, index: usize) -> Option<(i32, i32)> {
        let frame = self.control.rect.get()?;
        let mut p = POINTL::default();
        self.control
            .send(EM_POSFROMCHAR, &raw mut p as usize, index as isize);
        let inside = p.y > -4 && p.y < frame.bottom - frame.top;
        inside.then_some((frame.left + p.x, frame.top + p.y))
    }
}

/// 能打字的框。
pub struct Field {
    control: Control,
    shown: Cell<Option<(text::Lang, u32)>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldKind {
    Line,
    /// 打进去的字看不见。
    Secret,
    Lines,
}

impl Field {
    pub fn create(panel: &Panel, kind: FieldKind) -> Result<Self, String> {
        let style = match kind {
            FieldKind::Line => ES_AUTOHSCROLL,
            FieldKind::Secret => ES_AUTOHSCROLL | ES_PASSWORD,
            FieldKind::Lines => ES_MULTILINE | ES_AUTOVSCROLL,
        };
        let mut style = WINDOW_STYLE(style as u32);
        if kind == FieldKind::Lines {
            style |= WS_VSCROLL;
        }
        Ok(Self {
            control: Control::create(panel, w!("EDIT"), style)?,
            shown: Cell::new(None),
        })
    }

    pub fn place(&self, panel: &Panel, rect: Option<RectI32>) {
        let look = Some((text::lang(), panel.dpi()));
        if self.shown.replace(look) != look {
            self.control.set_font((Face::Ui, 13, false), panel.dpi());
        }
        self.control.place(rect);
    }

    pub fn get(&self) -> String {
        // SAFETY: 窗口有效，缓冲区够长。
        let text = unsafe {
            let len = GetWindowTextLengthW(self.control.hwnd).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = GetWindowTextW(self.control.hwnd, &mut buf).max(0) as usize;
            String::from_utf16_lossy(&buf[..got])
        };
        text.replace("\r\n", "\n").trim().to_owned()
    }

    pub fn set(&self, text: &str) {
        self.control.set_text(&text.replace('\n', "\r\n"));
    }

    pub fn set_read_only(&self, on: bool) {
        self.control.send(EM_SETREADONLY, usize::from(on), 0);
    }

    pub fn enable(&self, on: bool) {
        // SAFETY: 窗口有效。
        let _ = unsafe { EnableWindow(self.control.hwnd, on) };
    }

    pub fn is(&self, hwnd: HWND) -> bool {
        self.control.hwnd == hwnd
    }
}

fn window(
    class: PCWSTR,
    style: WINDOW_STYLE,
    parent: Option<HWND>,
    ex: windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE,
) -> Result<HWND, String> {
    // SAFETY: 类已经登记过。
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let instance = Some(HINSTANCE(module.0));
        CreateWindowExW(
            ex, class, None, style, 0, 0, 1, 1, parent, None, instance, None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))
    }
}

fn register() -> Result<(), String> {
    static DONE: OnceLock<bool> = OnceLock::new();
    let done = DONE.get_or_init(|| {
        // SAFETY: 窗口过程一直有效。
        unsafe {
            let instance = GetModuleHandleW(None).map_or(HINSTANCE::default(), |m| HINSTANCE(m.0));
            let class = |proc_, name| WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassW(&class(panel_proc, PANEL_CLASS)) != 0
                && RegisterClassW(&class(chip_proc, CHIP_CLASS)) != 0
        }
    });
    if *done {
        Ok(())
    } else {
        Err("RegisterClassW(panel)".to_owned())
    }
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    // SAFETY: 没有别的要求。
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

unsafe extern "system" fn chip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: 见 `Panel::drop`。
    let shared = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared).as_ref() };
    let Some(shared) = shared else {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP => shared.push(Event::Click(Do::Pick)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint_with(hwnd, |canvas, r| {
            canvas.fill_gradient_glass(BACK, BACK);
            let dpi = shared.dpi.get();
            let rect = [0.0, 0.0, r.right as f32, r.bottom as f32];
            let line = dpi as f32 / 96.0;
            canvas.round_rect(rect, 6.0 * line, ACCENT_BACK, Some((ACCENT, line)));
            let label = shared.chip.borrow();
            canvas.draw_text(text::lang(), &label, r, dpi, 13, true, ACCENT, DT_CENTER);
        }),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: 见 `Panel::drop`。
    let shared = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared).as_ref() };
    let default = || unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    let Some(shared) = shared else {
        return default();
    };
    let dpi = shared.dpi.get();
    let dip = |p: (i32, i32)| (unscale_dip(p.0, dpi), unscale_dip(p.1, dpi));
    match msg {
        // 点到能圈选、能打字的地方才要键盘，点按钮不抢走正在用的程序的焦点。
        WM_MOUSEACTIVATE => {
            let under = unsafe { WindowFromPoint(cursor()) };
            let typing = under != hwnd && unsafe { IsChild(hwnd, under) }.as_bool();
            return LRESULT(if typing { MA_ACTIVATE } else { MA_NOACTIVATE } as isize);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => paint_with(hwnd, |canvas, r| paint(canvas, r, shared)),
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            static BRUSH: OnceLock<usize> = OnceLock::new();
            let color = if msg == WM_CTLCOLOREDIT { MAIN } else { QUIET };
            let dc = HDC(wp.0 as *mut _);
            // SAFETY: 系统给的画布在处理消息期间有效；刷子一直留着。
            return unsafe {
                SetTextColor(dc, color.colorref());
                SetBkColor(dc, FIELD.colorref());
                let brush = BRUSH.get_or_init(|| CreateSolidBrush(FIELD.colorref()).0 as usize);
                LRESULT(*brush as isize)
            };
        }
        WM_LBUTTONDOWN => {
            let at = unpack_signed_point(lp.0);
            let what = shared.hit(dip(at));
            let bar = dip(at).1 < BAR && what.is_none();
            let hold = if bar {
                Hold::Title(at)
            } else {
                // 圈着的字留着，播放要念它；点空白处才放开。
                shared.push(Event::Press(what.is_none()));
                Hold::Press {
                    what,
                    start: at,
                    last: at,
                    moved: false,
                }
            };
            shared.hold.set(hold);
            unsafe { SetCapture(hwnd) };
        }
        WM_MOUSEMOVE => {
            let at = unpack_signed_point(lp.0);
            match shared.hold.get() {
                Hold::None => {
                    let over = shared.hit(dip(at));
                    if shared.hover.replace(over) != over {
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut track) };
                }
                Hold::Title(grab) => {
                    let p = cursor();
                    let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE;
                    let (x, y) = (p.x - grab.0, p.y - grab.1);
                    let _ = unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, flags) };
                }
                Hold::Press {
                    what,
                    start,
                    last,
                    moved,
                } => {
                    let slop = scale_dip(CLICK_SLOP, dpi);
                    let far = (at.0 - start.0).abs().max((at.1 - start.1).abs()) > slop;
                    shared.hold.set(Hold::Press {
                        what,
                        start,
                        last: at,
                        moved: moved || far,
                    });
                    let scale = f64::from(dpi) / 96.0;
                    shared.push(Event::Pull(
                        f64::from(at.0 - last.0) / scale,
                        f64::from(at.1 - last.1) / scale,
                    ));
                }
            }
        }
        WM_LBUTTONUP => {
            let hold = shared.hold.take();
            let _ = unsafe { ReleaseCapture() };
            if let Hold::Press { what, moved, .. } = hold {
                shared.push(Event::Release);
                // 没挪开就算点中。不再看按钮在不在光标下：晃动提示时按下，它会马上回到原位。
                if let Some(what) = what.filter(|_| !moved) {
                    shared.push(Event::Click(what));
                }
            }
        }
        // 自己松开时 `hold` 已经清掉了，到这里的是被系统打断。
        WM_CAPTURECHANGED => {
            if let Hold::Press { .. } = shared.hold.take() {
                shared.push(Event::Cancel);
            }
        }
        WM_MOUSELEAVE => {
            if shared.hover.take().is_some() {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
        }
        WM_SETCURSOR if wp.0 == hwnd.0 as usize && shared.hover.get().is_some() => {
            let hand = unsafe { LoadCursorW(None, IDC_HAND) }.unwrap_or_default();
            unsafe { SetCursor(Some(hand)) };
            return LRESULT(1);
        }
        WM_MOUSEHWHEEL => {
            // 往右拨是正的，这时内容往左走。
            let notches = f64::from((wp.0 >> 16) as u16 as i16) / 120.0;
            shared.push(Event::Wheel(-notches * 60.0));
        }
        WM_NOTIFY => return unsafe { notified(shared, lp) },
        WM_DPICHANGED => {
            shared.dpi.set((wp.0 & 0xFFFF) as u32);
            let r = unsafe { *(lp.0 as *const RECT) };
            let flags = SWP_NOACTIVATE | SWP_NOZORDER;
            let (x, y) = (r.right - r.left, r.bottom - r.top);
            let _ = unsafe { SetWindowPos(hwnd, None, r.left, r.top, x, y, flags) };
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        WM_CLOSE => shared.push(Event::Click(Do::Close)),
        _ => return default(),
    }
    LRESULT(0)
}

/// `at` 是不是真的点在一个字上。`from` 是这个字的左上角，`to` 是下一个字的（像素）。
fn on_letter(at: (i32, i32), from: (i32, i32), to: (i32, i32), dpi: u32) -> bool {
    // 一行最后一个字的下一个在别的行，就当它和字号一样宽。
    let right = if to.1 == from.1 && to.0 > from.0 {
        to.0
    } else {
        from.0 + scale_dip(14, dpi)
    };
    let slop = scale_dip(3, dpi);
    (from.0 - slop..=right + slop).contains(&at.0)
        && (from.1..from.1 + scale_dip(22, dpi)).contains(&at.1)
}

/// 文字框里发生的事。返回非零就不让文字框再处理。
///
/// # Safety
/// `lp` 是 `WM_NOTIFY` 带来的。
unsafe fn notified(shared: &Shared, lp: LPARAM) -> LRESULT {
    // SAFETY: 系统保证处理消息期间有效，`code` 说明是哪种结构。
    let head = unsafe { &*(lp.0 as *const NMHDR) };
    match head.code {
        EN_SELCHANGE => {
            let now = unsafe { std::ptr::read_unaligned(lp.0 as *const SELCHANGE) }.chrg;
            if now.cpMax > now.cpMin {
                // 一次只圈一个地方。先抄一份，放开时会再进来。
                let others = shared.boxes.borrow().clone();
                let none = CHARRANGE::default();
                for other in others.into_iter().filter(|b| *b != head.hwndFrom) {
                    let lp = LPARAM(&raw const none as isize);
                    unsafe { SendMessageW(other, EM_EXSETSEL, None, Some(lp)) };
                }
            }
        }
        EN_MSGFILTER => {
            let m = unsafe { std::ptr::read_unaligned(lp.0 as *const MSGFILTER) };
            if m.msg == WM_RBUTTONUP {
                shared.push(Event::Click(Do::Pick));
                return LRESULT(1);
            }
            let last = shared.boxes.borrow().last().copied();
            if m.msg == WM_LBUTTONUP && last == Some(head.hwndFrom) {
                let (x, y) = unpack_signed_point(m.lParam.0);
                let p = POINTL { x, y };
                let mut range = CHARRANGE::default();
                let at = unsafe {
                    let to = Some(LPARAM(&raw mut range as isize));
                    SendMessageW(head.hwndFrom, EM_EXGETSEL, None, to);
                    let lp = Some(LPARAM(&raw const p as isize));
                    SendMessageW(head.hwndFrom, EM_CHARFROMPOS, None, lp).0
                };
                // 点在空白处时，系统会给最近的那个字，要看是不是真的点在字上。
                let mut from = POINTL::default();
                let mut to = POINTL::default();
                for (p, i) in [(&mut from, at), (&mut to, at + 1)] {
                    let p = Some(WPARAM(&raw mut *p as usize));
                    unsafe { SendMessageW(head.hwndFrom, EM_POSFROMCHAR, p, Some(LPARAM(i))) };
                }
                // 圈选着松手也不算点。
                if range.cpMin == range.cpMax
                    && on_letter((x, y), (from.x, from.y), (to.x, to.y), shared.dpi.get())
                    && let Ok(at) = usize::try_from(at)
                    && let Some(s) = shared.spots.borrow().iter().find(|s| s.0 <= at && at < s.1)
                {
                    shared.push(Event::Open(s.2.clone()));
                }
            }
        }
        _ => {}
    }
    LRESULT(0)
}

fn paint_with(hwnd: HWND, draw: impl FnOnce(&mut MenuDibCanvas, RECT)) {
    let mut ps = PAINTSTRUCT::default();
    let mut r = RECT::default();
    // SAFETY: 在处理 `WM_PAINT` 时叫，开始和结束成对。
    unsafe {
        let dc = BeginPaint(hwnd, &mut ps);
        let _ = GetClientRect(hwnd, &mut r);
        if let Some(mut canvas) = MenuDibCanvas::create(dc, r.right, r.bottom) {
            draw(&mut canvas, r);
            canvas.present(dc);
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

fn paint(canvas: &mut MenuDibCanvas, whole: RECT, shared: &Shared) {
    let dpi = shared.dpi.get();
    let s = dpi as f32 / 96.0;
    let lang = text::lang();
    let (w, h) = (whole.right, whole.bottom);
    canvas.fill_gradient_glass(BACK, BACK);
    let hover = shared.hover.get();
    for item in shared.items.borrow().iter() {
        let r = scale_rect(item.rect, dpi);
        let f = [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32];
        let lit = item.what.is_some() && item.what == hover;
        let align = match item.align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        let write = |canvas: &MenuDibCanvas, size, bold, color, how: DRAW_TEXT_FORMAT| {
            canvas.draw_text(lang, &item.label, r, dpi, size, bold, color, how);
        };
        match item.look {
            Look::Text { size, bold, wrap } => {
                let how = if wrap { align | DT_WORDBREAK } else { align };
                let color = if lit {
                    item.color.mix(MAIN, 0.5)
                } else {
                    item.color
                };
                write(canvas, size, bold, color, how);
            }
            Look::Field => canvas.round_rect(f, 6.0 * s, FIELD, Some((EDGE, s))),
            Look::Button | Look::Pill(false) => {
                let fill = if lit { HOVER } else { FIELD };
                canvas.round_rect(f, 6.0 * s, fill, Some((EDGE, s)));
                write(canvas, 13, false, item.color, align);
            }
            Look::Primary | Look::Pill(true) => {
                let fill = if lit {
                    ACCENT_BACK.mix(ACCENT, 0.15)
                } else {
                    ACCENT_BACK
                };
                canvas.round_rect(f, 6.0 * s, fill, Some((ACCENT, s)));
                write(canvas, 13, true, ACCENT, align);
            }
            Look::Play(stop) => {
                let fill = if lit { HOVER } else { FIELD };
                canvas.round_rect(f, 6.0 * s, fill, Some((EDGE, s)));
                let (x, y) = ((f[0] + f[2]) * 0.5, (f[1] + f[3]) * 0.5);
                let half = 5.0 * s;
                if stop {
                    let square = [x - half, y - half, x + half, y + half];
                    canvas.round_rect(square, s, item.color, None);
                } else {
                    triangle(canvas, (x, y), half * 1.15, item.color);
                }
            }
        }
    }

    // 标题栏最后画，滑出去的字不会盖到它。
    let line = (s.round() as i32).max(1);
    let bar = scale_dip(BAR, dpi);
    canvas.fill_rect_px([0, 0, w, bar], FIELD);
    canvas.fill_rect_px([0, bar - line, w, bar], EDGE);
    let title = RectI32::new(12, 0, shared.size.get().0 - 42, BAR);
    let title = scale_rect(title, dpi);
    let name = shared.title.borrow();
    canvas.draw_text(lang, &name, title, dpi, 13, true, MAIN, DT_LEFT);
    let close = scale_rect(shared.close_box(), dpi);
    let lit = hover == Some(Do::Close);
    cross(canvas, close, 4.5 * s, if lit { BAD } else { QUIET });
    for r in [
        [0, 0, w, line],
        [0, h - line, w, h],
        [0, 0, line, h],
        [w - line, 0, w, h],
    ] {
        canvas.fill_rect_px(r, EDGE);
    }
}

/// 朝右的三角形。
fn triangle(canvas: &mut MenuDibCanvas, at: (f32, f32), half: f32, color: Rgb) {
    let (left, tip) = (at.0 - half * 0.75, at.0 + half);
    let bounds = [left - 1.0, at.1 - half - 1.0, tip + 1.0, at.1 + half + 1.0];
    canvas.shade(bounds, |x, y| {
        // 离斜边和左边还有多远，取最近的。
        let slope = half / (tip - left);
        let edge = ((tip - x) * slope - (y - at.1).abs()) / slope.hypot(1.0);
        Some((color, (edge.min(x - left) + 0.5).clamp(0.0, 1.0)))
    });
}

fn cross(canvas: &mut MenuDibCanvas, r: RECT, half: f32, color: Rgb) {
    let (cx, cy) = (
        (r.left + r.right) as f32 * 0.5,
        (r.top + r.bottom) as f32 * 0.5,
    );
    let thin = half * 0.16;
    let bounds = [
        cx - half - 1.0,
        cy - half - 1.0,
        cx + half + 1.0,
        cy + half + 1.0,
    ];
    canvas.shade(bounds, |x, y| {
        // 转 45 度就是一横一竖。
        let (x, y) = (x - cx, y - cy);
        let (u, v) = ((x + y) * 0.707, (x - y) * 0.707);
        let one = sdf_round_rect(u, v, [-half * 1.3, -thin, half * 1.3, thin], 0.0);
        let two = sdf_round_rect(u, v, [-thin, -half * 1.3, thin, half * 1.3], 0.0);
        Some((color, (0.5 - one.min(two)).clamp(0.0, 1.0)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_space_near_a_link_is_not_the_link() {
        let on = |at, to| on_letter(at, (100, 50), to, 96);
        assert!(on((104, 58), (108, 50)));
        // 右边、下面和上面的空白。
        assert!(!on((180, 58), (0, 68)));
        assert!(!on((104, 90), (108, 50)));
        assert!(!on((104, 40), (108, 50)));
        // 行末那个字本身还是点得到。
        assert!(on((106, 58), (0, 68)));
    }
}
