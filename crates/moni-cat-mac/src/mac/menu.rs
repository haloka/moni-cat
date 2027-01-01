//! 菜单栏图标和菜单。点图标和在猫身上点右键打开的是同一个菜单。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSImage, NSMenu,
    NSMenuItem, NSSquareStatusItemLength, NSStatusBar, NSStatusItem,
};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGImageAlphaInfo;
use objc2_foundation::{NSString, ns_string};

use moni_core::skin::Skin;
use moni_core::sprite::icon;
use moni_core::text::text;

use super::Delegate;
use super::overlay::cg_image;
use crate::menu::{Action, Entry, Options, entries};
use crate::screen::Image;

/// 菜单栏图标的边长（点）。
const ICON: f64 = 18.0;
/// 图标按 Retina 的像素数准备，普通屏由系统缩小。
const ICON_PIXELS: u32 = 36;

pub struct Menu {
    root: Retained<NSMenu>,
    /// 能点的项目；菜单项的 `tag` 是这里的下标。
    items: Vec<(Retained<NSMenuItem>, Action)>,
    /// 图标跟着它一起消失，所以要留着。
    status: Retained<NSStatusItem>,
    has_icon: bool,
    /// 现在的项目是不是照在房间里的样子建的。
    in_room: bool,
}

impl Menu {
    pub fn install(mtm: MainThreadMarker, delegate: &Delegate, skin: Skin) -> Self {
        let root = empty(mtm);
        root.setDelegate(Some(ProtocolObject::from_ref(delegate)));

        let status = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
        status.setMenu(Some(&root));
        let mut menu = Self {
            root,
            items: Vec::new(),
            status,
            has_icon: false,
            in_room: false,
        };
        menu.set_skin(mtm, skin);
        menu.rebuild(mtm, delegate, false);
        menu
    }

    /// 菜单栏图标换成这个角色的。
    pub fn set_skin(&mut self, mtm: MainThreadMarker, skin: Skin) {
        let Some(button) = self.status.button(mtm) else {
            return;
        };
        match status_image(skin) {
            Ok(image) => {
                button.setImage(Some(&image));
                self.has_icon = true;
            }
            // 没有图标也得留个能点的地方；换角色失败时原来的图标还在。
            Err(err) => {
                eprintln!("{}: {err}", text().icon_failed);
                if !self.has_icon {
                    button.setTitle(&NSString::from_str(text().short_name));
                }
            }
        }
    }

    /// 按当前语言重建菜单项，并刷新菜单栏提示。
    pub fn rebuild(&mut self, mtm: MainThreadMarker, delegate: &Delegate, in_room: bool) {
        self.in_room = in_room;
        self.root.removeAllItems();
        self.items.clear();

        let mut item = |label: &str, action: Action| {
            let made = plain(mtm, label);
            made.setTag(self.items.len() as isize);
            // SAFETY: `Delegate` 实现了 `pick:`，而且和程序活得一样久。
            unsafe {
                made.setTarget(Some(AsRef::<AnyObject>::as_ref(delegate)));
                made.setAction(Some(sel!(pick:)));
            }
            self.items.push((made.clone(), action));
            made
        };

        let t = text();
        for entry in entries(t, in_room) {
            match entry {
                Entry::Header(label) => self.root.addItem(&NSMenuItem::sectionHeaderWithTitle(
                    &NSString::from_str(label),
                    mtm,
                )),
                Entry::Item(label, action) => self.root.addItem(&item(label, action)),
                Entry::Group(label, choices) => {
                    let group = empty(mtm);
                    for (label, action) in choices {
                        group.addItem(&item(label, action));
                    }
                    let parent = plain(mtm, label);
                    parent.setSubmenu(Some(&group));
                    self.root.addItem(&parent);
                }
                Entry::Separator => self.root.addItem(&NSMenuItem::separatorItem(mtm)),
            }
        }

        if let Some(button) = self.status.button(mtm) {
            if !self.has_icon {
                button.setTitle(&NSString::from_str(t.short_name));
            }
            button.setToolTip(Some(&NSString::from_str(t.tip)));
        }
    }

    pub fn in_room(&self) -> bool {
        self.in_room
    }

    pub fn root(&self) -> Retained<NSMenu> {
        self.root.clone()
    }

    pub fn action(&self, tag: isize) -> Option<Action> {
        let index = usize::try_from(tag).ok()?;
        self.items.get(index).map(|i| i.1)
    }

    /// 打开之前更新打勾的位置。
    pub fn refresh(&self, options: &Options) {
        for (item, action) in &self.items {
            item.setState(if options.is_on(*action) {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
    }
}

/// 让卡片和设置窗口里的 ⌘C、⌘V 这些有用：系统是从主菜单里找快捷键的。这个程序从不激活，菜单本身看不到。
pub fn install_shortcuts(mtm: MainThreadMarker, app: &NSApplication) {
    let edit = empty(mtm);
    for (action, key) in [
        (sel!(copy:), ns_string!("c")),
        (sel!(paste:), ns_string!("v")),
        (sel!(cut:), ns_string!("x")),
        (sel!(selectAll:), ns_string!("a")),
    ] {
        // SAFETY: 不指定目标，由选着字的那个控件自己处理。
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!(""),
                Some(action),
                key,
            )
        };
        edit.addItem(&item);
    }
    let main = empty(mtm);
    let parent = plain(mtm, "");
    parent.setSubmenu(Some(&edit));
    main.addItem(&parent);
    app.setMainMenu(Some(&main));
}

/// 在光标处打开，关上之后才返回；期间画面照常刷新，所以调用时不能借着 `App`。
pub fn pop_up(menu: &NSMenu) {
    menu.popUpMenuPositioningItem_atLocation_inView(None, NSEvent::mouseLocation(), None);
}

fn empty(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu
}

fn plain(mtm: MainThreadMarker, label: &str) -> Retained<NSMenuItem> {
    // SAFETY: 没有动作，不会发消息给任何对象。
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(label),
            None,
            ns_string!(""),
        )
    }
}

fn status_image(skin: Skin) -> Result<Retained<NSImage>, String> {
    let image = Image {
        width: ICON_PIXELS,
        height: ICON_PIXELS,
        bgra: icon(skin.tray_png(), ICON_PIXELS as usize)?,
    };
    let image = cg_image(&image, CGImageAlphaInfo::First)?;
    Ok(NSImage::initWithCGImage_size(
        NSImage::alloc(),
        &image,
        CGSize::new(ICON, ICON),
    ))
}
