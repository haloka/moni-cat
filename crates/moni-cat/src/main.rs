//! 墨霓：一只追着鼠标跑的霓虹小黑猫，有动作和表情。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod ai_window;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod arena;
#[cfg(windows)]
mod card;
#[cfg(windows)]
mod cardtest;
#[cfg(windows)]
mod layered;
#[cfg(windows)]
mod learn;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod mouse;
#[cfg(windows)]
mod notice;
#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod selftest;
#[cfg(windows)]
mod trail;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod typing;
#[cfg(windows)]
mod voice;
#[cfg(windows)]
mod web;
#[cfg(windows)]
mod zoo;
#[cfg(windows)]
mod zoo_window;

#[cfg(windows)]
use std::process::ExitCode;

#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

#[cfg(windows)]
use moni_core::prefs::Prefs;
#[cfg(windows)]
use moni_core::skin;
#[cfg(windows)]
use moni_core::text::{self, Lang};

#[cfg(windows)]
use selftest::Suite;

#[cfg(windows)]
pub const WM_APP_TRAY_ICON: u32 = WM_APP + 3;
#[cfg(windows)]
pub const WM_APP_MENU_ACTION: u32 = WM_APP + 4;
/// 有鼠标按键或滚轮，叫醒主循环。
#[cfg(windows)]
pub const WM_APP_TOUCH: u32 = WM_APP + 5;

#[cfg(windows)]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // 多开时设置也各放各的，所以先看是哪一份。自检不看也不改用户的设置。
    let args = zoo::Options::take(&args);
    let prefs = match &args {
        Some(args) if !args.contains(&"--self-test") => learn::saved_prefs(),
        _ => Prefs::default(),
    };
    let lang = prefs.lang.unwrap_or_else(system_lang);
    let started = args
        .and_then(|args| text::start(&args, lang))
        .and_then(|args| skin::start(&args, prefs.skin));
    let Some((skin, args)) = started else {
        eprintln!(
            "{}: moni-cat [--lang zh | en | ja] [--skin cat | frog | rabbit | plush] [--self-test [play | mood | cards]]",
            text::text().usage
        );
        return ExitCode::from(2);
    };
    let t = text::text();
    let self_test = match args.as_slice() {
        [] => None,
        ["--self-test"] => Some(Suite::Basic),
        ["--self-test", "play"] => Some(Suite::Play),
        ["--self-test", "mood"] => Some(Suite::Mood),
        ["--self-test", "cards"] => Some(Suite::Cards),
        _ => {
            eprintln!(
                "{}: moni-cat [--lang zh | en | ja] [--skin cat | frog | rabbit | plush] [--self-test [play | mood | cards]]",
                t.usage
            );
            return ExitCode::from(2);
        }
    };
    match app::run(self_test, skin, prefs) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(err) => {
            eprintln!("moni-cat {}: {err}", t.failed);
            ExitCode::from(1)
        }
    }
}

/// Windows 的首选显示语言列表，按优先级挑第一个受支持的语言。
#[cfg(windows)]
fn system_lang() -> Lang {
    const MUI_LANGUAGE_NAME: u32 = 0x8;
    // `windows` 库里它们和一大堆无关的功能放在一起，单独声明能少编不少东西。
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(
            flags: u32,
            num_languages: *mut u32,
            buffer: *mut u16,
            buffer_len: *mut u32,
        ) -> i32;
        safe fn GetUserDefaultUILanguage() -> u16;
    }

    let mut count = 0u32;
    let mut len = 0u32;
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if ok != 0 && len > 1 {
        let mut buf = vec![0u16; len as usize];
        let ok = unsafe {
            GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buf.as_mut_ptr(), &mut len)
        };
        if ok != 0 {
            let tags: Vec<String> = buf
                .split(|&ch| ch == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect();
            if !tags.is_empty() {
                return Lang::from_preferred(tags.iter().map(String::as_str));
            }
        }
    }

    // 低 10 位是语言，其余是地区。
    match GetUserDefaultUILanguage() & 0x3FF {
        0x04 => Lang::Zh,
        0x11 => Lang::Ja,
        _ => Lang::En,
    }
}

/// 只为了让整个工作区在别的系统上也能一起编译和测试。
#[cfg(not(windows))]
fn main() {
    eprintln!("moni-cat only runs on Windows");
}
