//! 读鼠标按键和滚轮：用系统的“原始输入”，不装钩子，不拖慢鼠标。
//!
//! 只登记鼠标，不碰键盘；只在内存里计数，用完清零，不记录位置。时间只留最近一次的，用来认出哪些输入不是鼠标。

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageTime, GetMessageW,
    GetSystemMetrics, HWND_MESSAGE, MSG, PostMessageW, RegisterClassW, SM_SWAPBUTTON,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WNDCLASSW,
};
use windows::core::w;

use crate::WM_APP_TOUCH;
use moni_core::play::Touch;

const LEFT_DOWN: u16 = 0x0001;
const LEFT_UP: u16 = 0x0002;
const RIGHT_DOWN: u16 = 0x0004;
const RIGHT_UP: u16 = 0x0008;
const WHEEL: u16 = 0x0400;
/// 滚轮一格。
const NOTCH: f64 = 120.0;

/// 上次取走之后攒下的操作。
#[derive(Default)]
struct Counts {
    left: AtomicU32,
    right: AtomicU32,
    wheel: AtomicI32,
    pressing: AtomicBool,
    events: AtomicU32,
}

impl Counts {
    const fn new() -> Self {
        Self {
            left: AtomicU32::new(0),
            right: AtomicU32::new(0),
            wheel: AtomicI32::new(0),
            pressing: AtomicBool::new(false),
            events: AtomicU32::new(0),
        }
    }

    /// 记下一条鼠标输入，返回要不要叫醒主循环。`swapped` 是用户交换了左右键。
    fn record(&self, flags: u16, data: i16, swapped: bool) -> bool {
        self.events.fetch_add(1, Relaxed);
        let (down, up, other) = if swapped {
            (RIGHT_DOWN, RIGHT_UP, LEFT_DOWN)
        } else {
            (LEFT_DOWN, LEFT_UP, RIGHT_DOWN)
        };
        if flags & down != 0 {
            self.left.fetch_add(1, Relaxed);
            self.pressing.store(true, Relaxed);
        }
        if flags & up != 0 {
            self.pressing.store(false, Relaxed);
        }
        if flags & other != 0 {
            self.right.fetch_add(1, Relaxed);
        }
        if flags & WHEEL != 0 {
            self.wheel.fetch_add(i32::from(data), Relaxed);
        }
        flags & (LEFT_DOWN | LEFT_UP | RIGHT_DOWN | WHEEL) != 0
    }

    fn take(&self) -> Touch {
        Touch {
            left: self.left.swap(0, Relaxed),
            right: self.right.swap(0, Relaxed),
            wheel: f64::from(self.wheel.swap(0, Relaxed)) / NOTCH,
            pressing: self.pressing.load(Relaxed),
        }
    }
}

static COUNTS: Counts = Counts::new();

/// 取走上次之后的操作。
pub fn take() -> Touch {
    COUNTS.take()
}

/// 最近一次鼠标输入的系统时间，没有过时为 `u64::MAX`。
static LAST: AtomicU64 = AtomicU64::new(u64::MAX);

/// 最近一次鼠标输入（包括移动）是什么时候，和 `GetLastInputInfo` 用同一个钟。
pub fn last_time() -> Option<u32> {
    u32::try_from(LAST.load(Relaxed)).ok()
}

/// 一共收到过多少条鼠标输入，自检用。
pub fn events() -> u32 {
    COUNTS.events.load(Relaxed)
}

/// 单开一个线程收鼠标输入，高回报率的鼠标也不会吵到画面循环。线程随程序结束。
pub fn listen(main: HWND, instance: HINSTANCE) -> Result<(), String> {
    let (main, instance) = (main.0 as isize, instance.0 as isize);
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("mouse".to_owned())
        .spawn(move || {
            let result = open(HINSTANCE(instance as *mut _), main);
            let ok = result.is_ok();
            let _ = ready.send(result);
            if !ok {
                return;
            }
            let mut msg = MSG::default();
            // `GetMessageW` 出错时返回 -1（在 BOOL 里也是非零），只能 > 0 才继续。
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                unsafe { DispatchMessageW(&msg) };
            }
        })
        .map_err(|e| format!("开不了鼠标线程: {e}"))?;
    started.recv().map_err(|_| "鼠标线程意外退出".to_owned())?
}

fn open(instance: HINSTANCE, main: isize) -> Result<(), String> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(on_message),
        hInstance: instance,
        lpszClassName: w!("MoniCat.Mouse.v1"),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("RegisterClassW(鼠标) 失败".to_owned());
    }
    MAIN.store(main, Relaxed);
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW(鼠标): {e}"))?;
    let device = RAWINPUTDEVICE {
        usUsagePage: 1, // 通用桌面设备
        usUsage: 2,     // 鼠标
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: hwnd,
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
        .map_err(|e| format!("RegisterRawInputDevices: {e}"))
}

static MAIN: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let got = unsafe {
            GetRawInputData(
                HRAWINPUT(lp.0 as *mut _),
                RID_INPUT,
                Some((&raw mut input).cast()),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if got != u32::MAX && got != 0 && input.header.dwType == RIM_TYPEMOUSE.0 {
            LAST.store(u64::from(unsafe { GetMessageTime() } as u32), Relaxed);
            let buttons = unsafe { input.data.mouse.Anonymous.Anonymous };
            let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
            let wake = COUNTS.record(buttons.usButtonFlags, buttons.usButtonData as i16, swapped);
            if wake {
                let main = HWND(MAIN.load(Relaxed) as *mut _);
                let _ = unsafe { PostMessageW(Some(main), WM_APP_TOUCH, WPARAM(0), LPARAM(0)) };
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_clicks_and_wheel_once_and_follows_swapped_buttons() {
        let c = Counts::new();
        assert!(!c.record(0, 0, false), "只是移动，不用叫醒");
        assert!(c.record(LEFT_DOWN, 0, false));
        assert!(c.record(WHEEL, -240, false));
        assert!(c.record(RIGHT_DOWN, 0, false));
        let t = c.take();
        assert_eq!((t.left, t.right, t.wheel, t.pressing), (1, 1, -2.0, true));
        c.record(LEFT_UP, 0, false);
        let t = c.take();
        assert_eq!((t.left, t.right, t.wheel, t.pressing), (0, 0, 0.0, false));

        c.record(RIGHT_DOWN, 0, true);
        let t = c.take();
        assert_eq!((t.left, t.right, t.pressing), (1, 0, true));
    }
}
