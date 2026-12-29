//! 看出有人在打字、光标是不是在文字上。
//!
//! 不装键盘钩子，也不登记键盘输入：系统会告诉任何程序“最后一次输入是什么时候”，那个时间附近
//! 没有鼠标事件的，就是键盘。按了哪个键无从得知。

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, GetCursorInfo, HCURSOR, IDC_IBEAM, LoadCursorW,
};

use crate::mouse;

/// 等这么久再下结论，鼠标线程可能还没来得及记下同一个事件。
const SETTLE: Duration = Duration::from_millis(40);
/// 系统计时一格最多约 16 毫秒，差得比这多才算两次不同的输入。
const SAME_EVENT_MS: u32 = 32;
/// 队列上限，防止异常时钟导致无限增长。
const MAX_PENDING: usize = 16;

pub struct Typing {
    seen: Option<u32>,
    pending: VecDeque<(u32, Instant)>,
    text_cursor: HCURSOR,
}

impl Typing {
    pub fn new() -> Self {
        Self {
            seen: None,
            pending: VecDeque::new(),
            text_cursor: unsafe { LoadCursorW(None, IDC_IBEAM) }.unwrap_or_default(),
        }
    }

    /// 上次之后新认出的按键次数，按下和抬起各算一次。
    pub fn keys(&mut self) -> u32 {
        // 先读鼠标再读总的：两次读取之间来的鼠标事件会让总的时间也变，下一轮再判断。
        let mouse = mouse::last_time();
        let mut info = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
            return 0;
        }
        self.judge(info.dwTime, mouse, Instant::now())
    }

    fn judge(&mut self, last: u32, mouse: Option<u32>, now: Instant) -> u32 {
        match self.seen.replace(last) {
            // 刚启动时的“最后一次输入”是以前的事。
            None => return 0,
            Some(seen) if seen != last => {
                if self.pending.len() >= MAX_PENDING {
                    self.pending.pop_front();
                }
                self.pending.push_back((last, now));
            }
            _ => {}
        }
        // 计时大约 49 天绕回零，按环上的距离算；能和当前鼠标时间对上的立刻剔除，
        // 避免鼠标持续移动把旧时间留在队列里超过 SETTLE 后误判成按键。
        if let Some(m) = mouse {
            self.pending.retain(|&(time, _)| {
                time.wrapping_sub(m).min(m.wrapping_sub(time)) > SAME_EVENT_MS
            });
        }
        let mut keys = 0;
        while let Some(&(_, since)) = self.pending.front() {
            if now.duration_since(since) < SETTLE {
                break;
            }
            self.pending.pop_front();
            keys += 1;
        }
        keys
    }

    /// 光标是不是“I”形；光标藏起来时为空。
    pub fn on_text(&self) -> Option<bool> {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetCursorInfo(&mut info) }.ok()?;
        (info.flags == CURSOR_SHOWING).then_some(info.hCursor == self.text_cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每 10 毫秒看一眼，`events` 是（时刻，是不是鼠标），返回认出几次按键。
    fn count(events: &[(u32, bool)], base: u32) -> u32 {
        let mut t = Typing {
            seen: None,
            pending: VecDeque::new(),
            text_cursor: HCURSOR::default(),
        };
        let start = Instant::now();
        let (mut last, mut mouse, mut keys) = (base, None, 0);
        for step in 0..200u32 {
            let at = step * 10;
            for &(time, is_mouse) in events.iter().filter(|e| e.0 / 10 == step) {
                last = base.wrapping_add(time);
                if is_mouse {
                    mouse = Some(last);
                }
            }
            keys += t.judge(last, mouse, start + Duration::from_millis(u64::from(at)));
        }
        keys
    }

    #[test]
    fn only_input_without_a_mouse_event_counts_as_a_key() {
        let typed = [(200, false), (280, false), (400, false), (490, false)];
        for base in [1_000, u32::MAX - 300] {
            assert_eq!(count(&typed, base), 4);
        }
        // 连续快速打字（间隔小于 SETTLE）不能把前一次按键覆盖掉。
        let fast = [
            (200, false),
            (220, false),
            (240, false),
            (260, false),
            (280, false),
        ];
        assert_eq!(count(&fast, 1_000), 5);
        let moving: Vec<(u32, bool)> = (10..150).map(|i| (i * 8, true)).collect();
        assert_eq!(count(&moving, 1_000), 0);
        assert_eq!(count(&[], 1_000), 0);
        let both = [(100, true), (300, false), (500, true)];
        assert_eq!(count(&both, 1_000), 1);

        // 鼠标线程比 GetLastInputInfo 晚 20ms 才上报时间戳，也不应误判为按键。
        let mut delayed = Typing {
            seen: None,
            pending: VecDeque::new(),
            text_cursor: HCURSOR::default(),
        };
        let t0 = Instant::now();
        assert_eq!(delayed.judge(1_000, None, t0), 0);
        assert_eq!(
            delayed.judge(1_100, None, t0 + Duration::from_millis(10)),
            0
        );
        assert_eq!(
            delayed.judge(1_100, Some(1_100), t0 + Duration::from_millis(30)),
            0
        );
        assert_eq!(
            delayed.judge(1_100, Some(1_100), t0 + Duration::from_millis(80)),
            0
        );
    }
}
