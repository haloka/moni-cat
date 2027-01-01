//! 墨霓的 macOS 程序入口。

use std::process::ExitCode;

#[cfg(target_os = "macos")]
use moni_core::{prefs::Prefs, skin, text};

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // 开发和测试动物园用的开关，要最先取走：多开时设置也分开放。
    let Some(args) = moni_cat_mac::mac::ZooOptions::take(&args) else {
        eprintln!("--zoo-…: docs/zoo/README.md");
        return ExitCode::from(2);
    };
    // 自检不看也不改用户的设置。
    let prefs = if args.contains(&"--self-test") {
        Prefs::default()
    } else {
        moni_cat_mac::mac::saved_prefs()
    };
    let lang = prefs.lang.unwrap_or_else(moni_cat_mac::mac::system_lang);
    let Some((skin, args)) =
        text::start(&args, lang).and_then(|args| skin::start(&args, prefs.skin))
    else {
        eprintln!(
            "{}: moni-cat-mac [--lang zh | en | ja] [--skin cat | frog | rabbit | plush] [--self-test]",
            text::text().usage
        );
        return ExitCode::from(2);
    };
    let t = text::text();
    let self_test = match args.as_slice() {
        [] => false,
        ["--self-test"] => true,
        _ => {
            eprintln!(
                "{}: moni-cat-mac [--lang zh | en | ja] [--skin cat | frog | rabbit | plush] [--self-test]",
                t.usage
            );
            return ExitCode::from(2);
        }
    };
    match moni_cat_mac::mac::run(self_test, skin, prefs) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("moni-cat-mac {}: {err}", t.failed);
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    eprintln!("moni-cat-mac only runs on macOS");
    ExitCode::from(1)
}
