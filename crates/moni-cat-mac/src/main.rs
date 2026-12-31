//! 墨霓的 macOS 程序入口。

use std::process::ExitCode;

#[cfg(target_os = "macos")]
use moni_core::{skin, text};

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some((skin, args)) =
        text::start(&args, moni_cat_mac::mac::system_lang()).and_then(|args| skin::start(&args))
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
    match moni_cat_mac::mac::run(self_test, skin) {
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
