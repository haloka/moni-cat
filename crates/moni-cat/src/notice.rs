//! 检查更新的小窗口：有新版本时在角色旁边说一声，不抢焦点。

use windows::Win32::Foundation::HWND;

use crate::card::place;
use crate::panel::{BAR, Do, Event, Item, Look, MAIN, Panel};
use moni_core::follow::Monitor;
use moni_core::geometry::{RectI32, scale_dip};
use moni_core::text::{Text, text};
use moni_core::update::Notice;

const WIDTH: i32 = 330;
const MARGIN: i32 = 16;
const INNER: i32 = WIDTH - MARGIN * 2;

fn layout(notice: Notice, t: &Text) -> (Vec<Item>, i32) {
    let body = if notice.offer().is_some() { 128 } else { 60 };
    let top = BAR + 12;
    let rect = RectI32::new(MARGIN, top, MARGIN + INNER, top + body);
    let mut items = vec![Item::wrapped(rect, notice.message(t), 13, MAIN)];
    if notice.offer().is_none() {
        return (items, top + body + 8);
    }
    let y = top + body + 8;
    let half = (INNER - 8) / 2;
    let left = RectI32::new(MARGIN, y, MARGIN + half, y + 32);
    let right = RectI32::new(WIDTH - MARGIN - half, y, WIDTH - MARGIN, y + 32);
    items.push(Item::button(left, t.update_later, Look::Button, Do::Later));
    items.push(Item::button(
        right,
        t.update_get,
        Look::Primary,
        Do::Download,
    ));
    (items, y + 32 + 14)
}

pub struct NoticeWindow {
    panel: Panel,
    notice: Option<Notice>,
}

impl NoticeWindow {
    pub fn create() -> Result<Self, String> {
        Ok(Self {
            panel: Panel::create()?,
            notice: None,
        })
    }

    pub fn is_open(&self) -> bool {
        self.panel.is_open()
    }

    pub fn hwnd(&self) -> HWND {
        self.panel.hwnd()
    }

    /// 正在说的事；关着时为空。
    pub fn notice(&self) -> Option<Notice> {
        self.notice.filter(|_| self.is_open())
    }

    pub fn close(&self) {
        self.panel.close();
    }

    /// 按了哪个按钮。
    pub fn clicked(&self) -> Option<Do> {
        self.panel.take_events().into_iter().find_map(|e| match e {
            Event::Click(what) => Some(what),
            _ => None,
        })
    }

    /// 说这件事。已经开着就留在原地，只换内容。
    pub fn show(&mut self, notice: Notice, pet: (f64, f64), size: f64, monitor: Monitor) {
        self.notice = Some(notice);
        self.refresh();
        if self.is_open() {
            return;
        }
        let high = layout(notice, text()).1;
        let scale = monitor.scale();
        let px = |v: i32| f64::from(scale_dip(v, monitor.dpi));
        let at = place(pet, size * scale, (px(WIDTH), px(high)), monitor.work);
        self.panel.open((at.0 as i32, at.1 as i32), monitor.dpi);
    }

    /// 界面语言可能换了，照现在的重摆。
    pub fn refresh(&self) {
        let Some(notice) = self.notice else {
            return;
        };
        let (items, high) = layout(notice, text());
        self.panel.set_title(text().update_check);
        self.panel.resize((WIDTH, high));
        self.panel.set_items(items);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{Face, measure};
    use moni_core::text::{Lang, set_lang};
    use moni_core::update::Version;

    #[test]
    fn every_notice_fits_in_every_language() {
        let (old, new) = ("v10.20.30", "v10.20.31");
        let v = |s| Version::parse(s).unwrap();
        for lang in Lang::ALL {
            set_lang(lang);
            for notice in [
                Notice::Checking,
                Notice::Newer(v(new), v(old)),
                Notice::Newest(v(new)),
                Notice::Own(v(new)),
                Notice::Failed,
            ] {
                let (items, high) = layout(notice, lang.text());
                let style = (Face::Ui, 13, false);
                let line = measure("Ag", style, 96).1;
                // 换行会浪费一点宽度，按九成算。
                let rows: i32 = (items[0].label.split('\n'))
                    .map(|p| (measure(p, style, 96).0 * 10 / 9 / INNER) + 1)
                    .sum();
                let body = items[0].rect;
                assert!(
                    rows * line <= body.bottom - body.top,
                    "{lang:?} {notice:?} {rows}"
                );
                assert!(items.iter().all(|i| i.rect.bottom < high));
                assert_eq!(items.len(), if notice.offer().is_some() { 3 } else { 1 });
            }
        }
    }
}
