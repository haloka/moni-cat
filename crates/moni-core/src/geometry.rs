//! 菜单和窗口共用的小工具。

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RectI32 {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectI32 {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// 从 `LPARAM` 取带符号坐标，副屏的负坐标不会丢。
pub const fn unpack_signed_point(lparam: isize) -> (i32, i32) {
    let raw = lparam as u32;
    (
        (raw & 0xFFFF) as u16 as i16 as i32,
        (raw >> 16) as u16 as i16 as i32,
    )
}

pub fn scale_dip(dip: i32, dpi: u32) -> i32 {
    (f64::from(dip) * f64::from(dpi.max(48)) / 96.0).round() as i32
}
