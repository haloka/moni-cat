//! 蹭屁股留下的印子：单独一个点得穿的小窗口，垫在猫下面，几秒后淡掉。

use std::time::Instant;

use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use moni_core::brain::SCOOT_DIP;
use moni_core::smear::{HALF_HEIGHT, MARGIN, draw};

use crate::layered::LayeredSurface;

/// 印子留多久，再用多久淡掉。
const STAY_SEC: f64 = 4.0;
const FADE_SEC: f64 = 3.0;

pub struct Trail {
    hwnd: HWND,
    surface: LayeredSurface,
    /// 起点（像素）、朝向（右为 1）、缩放、已经拖了多长（DIP）。
    start: (f64, f64),
    dir: f64,
    scale: f64,
    length: f64,
    drawn: i32,
    last_push: Instant,
    opacity: u8,
    visible: bool,
}

impl Trail {
    pub fn create(instance: HINSTANCE) -> Result<Self, String> {
        // 系统自带的 Static 类就够用：窗口只显示一张图，不处理任何消息。
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW,
                w!("Static"),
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
        }
        .map_err(|e| format!("CreateWindowExW(印子): {e}"))?;
        Ok(Self {
            hwnd,
            surface: LayeredSurface::new(),
            start: (0.0, 0.0),
            dir: 1.0,
            scale: 1.0,
            length: 0.0,
            drawn: -1,
            last_push: Instant::now(),
            opacity: 255,
            visible: false,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// 屏幕上印子中间的一点。
    pub fn middle(&self) -> (i32, i32) {
        let x = self.start.0 + self.dir * self.length * 0.5 * self.scale;
        (x as i32, self.start.1 as i32)
    }

    /// 新的一次，从屁股所在的位置开始。
    pub fn begin(&mut self, at: (f64, f64), dir: f64, scale: f64) {
        self.hide();
        self.start = at;
        self.dir = dir;
        self.scale = scale;
        self.length = 0.0;
        self.drawn = -1;
        self.opacity = 255;
    }

    /// 屁股又往前拖了 `dip`。
    pub fn push(&mut self, dip: f64, above: HWND) -> Result<(), String> {
        self.length = (self.length + dip).min(SCOOT_DIP);
        self.last_push = Instant::now();
        let px = (self.length * self.scale) as i32;
        if px == self.drawn {
            return Ok(());
        }
        self.drawn = px;

        let (w, h, bgra) = draw(self.length, self.dir, self.scale);
        let left = if self.dir > 0.0 {
            self.start.0 - MARGIN * self.scale
        } else {
            self.start.0 - (self.length + MARGIN) * self.scale
        };
        let top = self.start.1 - HALF_HEIGHT * self.scale;
        let origin = (left.round() as i32, top.round() as i32);
        self.surface.present(self.hwnd, origin, (w, h), &bgra)?;
        if !self.visible {
            self.visible = true;
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    Some(above),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            }
            .map_err(|e| format!("SetWindowPos(印子): {e}"))?;
        }
        Ok(())
    }

    /// 到时间就淡掉。返回是否正在淡出，需要勤画。
    pub fn tick(&mut self) -> bool {
        if !self.visible {
            return false;
        }
        let age = self.last_push.elapsed().as_secs_f64();
        let left = 1.0 - (age - STAY_SEC) / FADE_SEC;
        if left <= 0.0 {
            self.hide();
            return false;
        }
        let opacity = (left.min(1.0) * 255.0) as u8;
        if opacity != self.opacity {
            self.opacity = opacity;
            let _ = self.surface.set_opacity(self.hwnd, opacity);
        }
        age > STAY_SEC
    }

    pub fn hide(&mut self) {
        if self.visible {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.visible = false;
        }
    }
}

impl Drop for Trail {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
