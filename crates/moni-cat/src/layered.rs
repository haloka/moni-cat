use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush,
    HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindow, UpdateLayeredWindowIndirect,
};

use moni_core::geometry::RectI32;

/// Cached top-down 32-bit premultiplied BGRA DIB section for flicker-free `UpdateLayeredWindow`.
///
/// Reallocates GDI handles ONLY when viewport dimensions change and releases all handles in `Drop`.
pub struct LayeredSurface {
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
    /// 提交画面和位置时用的整体不透明度。
    pub opacity: u8,
}

impl LayeredSurface {
    pub fn new() -> Self {
        Self {
            mem_dc: HDC::default(),
            bitmap: HBITMAP::default(),
            old_bitmap: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
            opacity: 255,
        }
    }

    fn release_gdi(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_bitmap.is_invalid() {
                    let _ = SelectObject(self.mem_dc, self.old_bitmap);
                    self.old_bitmap = HGDIOBJ::default();
                }
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                    self.bitmap = HBITMAP::default();
                }
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            } else if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                self.bitmap = HBITMAP::default();
            }
        }
        self.bits = std::ptr::null_mut();
        self.width = 0;
        self.height = 0;
    }

    /// Ensures the cached top-down DIB matches `width x height`.
    pub fn ensure_size(&mut self, width: u32, height: u32) -> Result<(), String> {
        let w = i32::try_from(width).map_err(|_| "viewport width overflow".to_owned())?;
        let h = i32::try_from(height).map_err(|_| "viewport height overflow".to_owned())?;
        if w <= 0 || h <= 0 {
            return Err(format!("invalid layered surface dimensions {w}x{h}"));
        }
        if !self.mem_dc.is_invalid()
            && !self.bitmap.is_invalid()
            && !self.bits.is_null()
            && self.width == w
            && self.height == h
        {
            return Ok(());
        }

        self.release_gdi();

        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.is_invalid() {
                return Err("CreateCompatibleDC failed".to_owned());
            }

            // Negative `biHeight` creates a top-down 32-bit BGRA DIB (prevents vertical flip, A-02).
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut raw_bits = std::ptr::null_mut();
            let bitmap =
                match CreateDIBSection(Some(mem_dc), &info, DIB_RGB_COLORS, &mut raw_bits, None, 0)
                {
                    Ok(bmp) if !bmp.is_invalid() && !raw_bits.is_null() => bmp,
                    Ok(bmp) => {
                        if !bmp.is_invalid() {
                            let _ = DeleteObject(HGDIOBJ(bmp.0));
                        }
                        let _ = DeleteDC(mem_dc);
                        return Err("CreateDIBSection returned null buffer".to_owned());
                    }
                    Err(err) => {
                        let _ = DeleteDC(mem_dc);
                        return Err(format!("CreateDIBSection failed: {err}"));
                    }
                };

            let old_bitmap = SelectObject(mem_dc, HGDIOBJ(bitmap.0));
            self.mem_dc = mem_dc;
            self.bitmap = bitmap;
            self.old_bitmap = old_bitmap;
            self.bits = raw_bits.cast::<u8>();
            self.width = w;
            self.height = h;
        }

        Ok(())
    }

    /// 提交一帧预乘 BGRA 画面。
    pub fn present(
        &mut self,
        hwnd: HWND,
        origin: (i32, i32),
        (w, h): (u32, u32),
        bgra: &[u8],
    ) -> Result<(), String> {
        let expected = w as usize * h as usize * 4;
        if bgra.len() != expected {
            return Err(format!("画面长度不对: {} / {expected}", bgra.len()));
        }
        self.ensure_size(w, h)?;
        unsafe {
            let _ = GdiFlush();
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), self.bits, expected);
        }
        self.commit_position(hwnd, origin)
    }

    /// 直接在画布上画，画完再用 `commit_part` 提交。大小先用 `ensure_size` 定好。
    pub fn pixels(&mut self) -> &mut [u8] {
        if self.bits.is_null() {
            return &mut [];
        }
        // SAFETY: `bits` 指向这么大的画布，在换大小或销毁之前一直有效。
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(
                self.bits,
                self.width as usize * self.height as usize * 4,
            )
        }
    }

    /// 只更新其中一块，比整张提交省得多。
    pub fn commit_part(&self, hwnd: HWND, origin: (i32, i32), part: RectI32) -> Result<(), String> {
        if self.mem_dc.is_invalid() || part.left >= part.right || part.top >= part.bottom {
            return Ok(());
        }
        let at = POINT {
            x: origin.0,
            y: origin.1,
        };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let from = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: self.opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let dirty = RECT {
            left: part.left,
            top: part.top,
            right: part.right,
            bottom: part.bottom,
        };
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            pptDst: &at,
            psize: &size,
            hdcSrc: self.mem_dc,
            pptSrc: &from,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: &dirty,
            ..Default::default()
        };
        // SAFETY: 指针指到的都还活着。
        unsafe { UpdateLayeredWindowIndirect(hwnd, &info) }
            .ok()
            .map_err(|e| format!("UpdateLayeredWindowIndirect: {e}"))
    }

    /// Re-presents the current DIB at a new screen origin (e.g., smooth 1:1 dragging without waiting on GPU).
    pub fn commit_position(&self, hwnd: HWND, origin: (i32, i32)) -> Result<(), String> {
        if self.mem_dc.is_invalid() || self.width <= 0 || self.height <= 0 {
            return Ok(());
        }
        let dst_pt = POINT {
            x: origin.0,
            y: origin.1,
        };
        let src_pt = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: self.opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&dst_pt),
                Some(&size),
                Some(self.mem_dc),
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .map_err(|err| format!("UpdateLayeredWindow failed: {err}"))
        }
    }

    /// 只改整体透明度，画面和位置不变。
    pub fn set_opacity(&self, hwnd: HWND, opacity: u8) -> Result<(), String> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                None,
                None,
                None,
                None,
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
        .map_err(|err| format!("UpdateLayeredWindow: {err}"))
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.release_gdi();
    }
}

/// 写字用的小画布：黑底白字，读出来就是每个像素盖住多少。
pub struct TextCanvas {
    surface: LayeredSurface,
}

impl TextCanvas {
    pub fn new() -> Result<Self, String> {
        let mut surface = LayeredSurface::new();
        surface.ensure_size(64, 32)?;
        Ok(Self { surface })
    }

    pub fn dc(&self) -> HDC {
        self.surface.mem_dc
    }

    /// 换大小，擦干净。
    pub fn resize(&mut self, width: i32, height: i32) -> Result<(), String> {
        self.surface
            .ensure_size(width.max(1) as u32, height.max(1) as u32)?;
        self.surface.pixels().fill(0);
        Ok(())
    }

    pub fn coverage(&mut self, width: i32, height: i32) -> Vec<u8> {
        let n = (width * height) as usize;
        let px = self.surface.pixels();
        px.chunks_exact(4).take(n).map(|p| p[1]).collect()
    }
}
