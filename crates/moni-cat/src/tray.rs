use std::mem::size_of;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, GetSystemMetrics, HICON, ICONINFO, RegisterWindowMessageW,
    SM_CXSMICON,
};
use windows::core::w;

use moni_core::skin::Skin;

use crate::WM_APP_TRAY_ICON;

const TRAY_ICON_ID: u32 = 0x4D4E_5031;

/// Permanent system tray escape hatch (always reachable even during click-through viewing mode).
///
/// Removes the tray icon and destroys its procedural `HICON` cleanly in both `remove()` and `Drop`.
pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    added: bool,
    taskbar_created_msg: u32,
}

impl TrayIcon {
    pub fn install(hwnd: HWND, skin: Skin) -> Result<Self, String> {
        let hicon = create_icon(skin, unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16))
            .ok_or_else(|| "failed to create tray HICON".to_owned())?;
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let mut tray = Self {
            hwnd,
            hicon,
            added: false,
            taskbar_created_msg,
        };
        tray.add_to_shell()?;
        Ok(tray)
    }

    pub fn taskbar_created_message(&self) -> u32 {
        self.taskbar_created_msg
    }

    pub fn reinstall_after_explorer_restart(&mut self) {
        self.added = false;
        let _ = self.add_to_shell();
    }

    /// 换成这个角色的图标；做不出来就留着原来的。
    pub fn set_skin(&mut self, skin: Skin) {
        let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let Some(hicon) = create_icon(skin, side) else {
            eprintln!("{}", moni_core::text::text().icon_failed);
            return;
        };
        let old = std::mem::replace(&mut self.hicon, hicon);
        if self.added && !self.hwnd.is_invalid() {
            let mut nid = self.build_nid();
            nid.uFlags = NIF_ICON;
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
        }
        if !old.is_invalid() {
            let _ = unsafe { DestroyIcon(old) };
        }
    }

    /// 切换语言后更新托盘图标悬停提示。
    pub fn update_tip(&self) {
        if !self.added || self.hwnd.is_invalid() {
            return;
        }
        let mut nid = self.build_nid();
        nid.uFlags = NIF_TIP;
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    fn build_nid(&self) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY_ICON,
            hIcon: self.hicon,
            ..Default::default()
        };
        let tip = moni_core::text::text().tip;
        for (dst, ch) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *dst = ch;
        }
        nid
    }

    fn add_to_shell(&mut self) -> Result<(), String> {
        let nid = self.build_nid();
        if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
            self.added = true;
            Ok(())
        } else {
            Err("Shell_NotifyIconW(NIM_ADD) failed".to_owned())
        }
    }

    pub fn remove(&mut self) {
        if self.added && !self.hwnd.is_invalid() {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
            self.added = false;
        }
        if !self.hicon.is_invalid() {
            let _ = unsafe { DestroyIcon(self.hicon) };
            self.hicon = HICON::default();
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.remove();
    }
}

fn bitmap_info(side: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side, // 从上往下
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// 按系统要的尺寸从大图缩小，不让系统再缩一次。
fn create_icon(skin: Skin, side: i32) -> Option<HICON> {
    let image = moni_core::sprite::icon(skin.tray_png(), usize::try_from(side).ok()?).ok()?;
    let info = bitmap_info(side);
    let mut raw_bits = std::ptr::null_mut();
    let color_bmp =
        unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut raw_bits, None, 0) }.ok()?;
    if color_bmp.is_invalid() || raw_bits.is_null() {
        if !color_bmp.is_invalid() {
            let _ = unsafe { DeleteObject(HGDIOBJ(color_bmp.0)) };
        }
        return None;
    }

    unsafe { std::ptr::copy_nonoverlapping(image.as_ptr(), raw_bits.cast::<u8>(), image.len()) };

    // 透明度全在颜色图里，掩码留空；每行按 16 位对齐。
    let mask_bytes = vec![0u8; (side as usize).div_ceil(16) * 2 * side as usize];
    let mask_bmp = unsafe { CreateBitmap(side, side, 1, 1, Some(mask_bytes.as_ptr().cast())) };
    if mask_bmp.is_invalid() {
        let _ = unsafe { DeleteObject(HGDIOBJ(color_bmp.0)) };
        return None;
    }

    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let hicon = unsafe { CreateIconIndirect(&icon_info) }.ok();
    let _ = unsafe { DeleteObject(HGDIOBJ(color_bmp.0)) };
    let _ = unsafe { DeleteObject(HGDIOBJ(mask_bmp.0)) };
    hicon.filter(|h| !h.is_invalid())
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, GetPixel, HBRUSH, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};

    use super::*;

    fn render_icon(skin: Skin, side: i32) -> Vec<[u32; 3]> {
        let icon = create_icon(skin, side).unwrap();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = bitmap_info(side);
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            DrawIconEx(
                dc,
                0,
                0,
                icon,
                side,
                side,
                0,
                Some(HBRUSH::default()),
                DI_NORMAL,
            )
            .unwrap();
            let mut v = Vec::new();
            for y in 0..side {
                for x in 0..side {
                    let c = GetPixel(dc, x, y).0;
                    v.push([c & 255, c >> 8 & 255, c >> 16 & 255]);
                }
            }
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(icon);
            v
        }
    }

    /// 真的让系统画一遍图标，确认透明、颜色和尺寸都对。
    #[test]
    fn windows_draws_the_icon_with_eyes_ears_and_clear_corners() {
        for side in [16, 20, 24, 32, 48] {
            let colors = render_icon(Skin::Cat, side);
            // 底是黑的，四角没画到就还是黑。
            for i in [side * (side - 1), side * side - 1] {
                assert_eq!(colors[i as usize], [0, 0, 0], "{side}");
            }
            let half = (side * side / 2) as usize;
            let warm = |c: &&[u32; 3]| c[0] > 170 && c[1] > 70 && c[2] < 170;
            assert!(
                colors[..half].iter().filter(warm).count() >= 4,
                "{side} 没有耳朵"
            );
            assert!(
                colors[half..].iter().filter(warm).count() >= 2,
                "{side} 没有眼睛"
            );
        }
    }

    #[test]
    fn windows_draws_the_frog_icon_with_green_face_and_clear_corners() {
        for side in [16, 20, 24, 32, 48] {
            let colors = render_icon(Skin::Frog, side);
            // 底是黑的，四角没画到就还是黑。
            for i in [0, side - 1, side * (side - 1), side * side - 1] {
                assert_eq!(colors[i as usize], [0, 0, 0], "{side}");
            }
            let green = |c: &&[u32; 3]| c[1] > 180 && c[1] > c[0] + 40 && c[1] > c[2] + 40;
            assert!(
                colors.iter().filter(green).count() >= (side * side / 5) as usize,
                "{side} 没画出青蛙"
            );
        }
    }
    #[test]
    fn windows_draws_the_plush_icon_with_green_face_and_clear_corners() {
        for side in [16, 20, 24, 32, 48] {
            let colors = render_icon(Skin::Plush, side);
            // 底是黑的，四角没画到就还是黑。
            for i in [0, side - 1, side * (side - 1), side * side - 1] {
                assert_eq!(colors[i as usize], [0, 0, 0], "{side}");
            }
            let green = |c: &&[u32; 3]| c[1] > 100 && c[1] > c[0] + 40 && c[1] > c[2] + 40;
            assert!(
                colors.iter().filter(green).count() >= (side * side / 5) as usize,
                "{side} 没画出测试蛙"
            );
        }
    }

    #[test]
    fn windows_draws_the_rabbit_icon_with_cream_face_and_clear_corners() {
        for side in [16, 20, 24, 32, 48] {
            let colors = render_icon(Skin::Rabbit, side);
            // 底是黑的，四角没画到就还是黑。
            for i in [0, side - 1, side * (side - 1), side * side - 1] {
                assert_eq!(colors[i as usize], [0, 0, 0], "{side}");
            }
            let cream = |c: &&[u32; 3]| c[0] > 190 && c[1] > 170 && c[2] > 140;
            assert!(
                colors.iter().filter(cream).count() >= (side * side / 8) as usize,
                "{side} 没画出兔子"
            );
        }
    }
}
