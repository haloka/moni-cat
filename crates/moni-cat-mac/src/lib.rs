//! 墨霓的 macOS 程序，只面向 Apple 芯片和新版 macOS。
//!
//! `mac` 里是窗口、鼠标和菜单栏，只在 Mac 上编译；其余模块是纯计算，在别的系统上也能测试。

pub mod menu;
pub mod mouse;
pub mod pet;
pub mod screen;
pub mod trail;
pub mod trigger;

#[cfg(target_os = "macos")]
pub mod mac;
