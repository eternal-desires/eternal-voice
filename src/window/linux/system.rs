//! What the window asks the desktop for.

use crate::install::APP_ID;
use crate::portal;
use std::collections::HashMap;
use std::path::PathBuf;
use zbus::zvariant::Value;

const SOUNDS: &[&str] = &[
    "mp3", "wav", "ogg", "oga", "opus", "flac", "m4a", "aac", "wma", "aiff", "aif", "mp4", "webm", "mkv", "mov",
];

/// Lets the user choose sounds, and calls back if anything was chosen.
pub fn pick_sounds(done: impl FnOnce(Vec<PathBuf>) + Send + 'static) {
    pick_files("Add sounds", "Sounds and videos", SOUNDS, true, done);
}

/// Lets the user choose one program, and calls back if they did.
pub fn pick_program(done: impl FnOnce(PathBuf) + Send + 'static) {
    // Programs have no ending of their own here.
    pick_files("Choose a program", "", &[], false, |paths| {
        if let Some(path) = paths.into_iter().next() {
            done(path);
        }
    });
}

/// Opens the file picker without blocking the window, and calls back if anything was chosen.
fn pick_files(
    title: &'static str,
    kind: &'static str,
    endings: &'static [&'static str],
    many: bool,
    done: impl FnOnce(Vec<PathBuf>) + Send + 'static,
) {
    let _ = std::thread::Builder::new().name("picker".into()).spawn(move || {
        match portal::pick_files(title, kind, endings, many) {
            Ok(paths) if paths.is_empty() => {}
            Ok(paths) => done(paths),
            Err(e) => message(&format!("Your desktop can't show its file picker. {e}")),
        }
    });
}

/// Whether files can be dropped onto the window. On Wayland, its library can't receive them yet.
pub fn takes_files() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none_or(|display| display.is_empty())
}

pub fn open_url(url: &str) {
    if let Ok(mut child) = std::process::Command::new("xdg-open").arg(url).spawn() {
        // Until someone asks how it went, it stays on the list of processes.
        let _ = std::thread::Builder::new().name("browser".into()).spawn(move || child.wait());
    }
}

/// Says that something went wrong, both in the terminal and on the desktop.
pub fn message(text: &str) {
    eprintln!("{text}");
    let notify = || {
        let (name, path) = ("org.freedesktop.Notifications", "/org/freedesktop/Notifications");
        let hints = HashMap::from([("desktop-entry", Value::from(APP_ID))]);
        let body = ("Eternal Voice", 0u32, APP_ID, "Eternal Voice", text, [""; 0].as_slice(), hints, -1i32);
        zbus::blocking::Connection::session()?.call_method(Some(name), path, Some(name), "Notify", &body)
    };
    // Without a desktop to show it, the terminal has to do.
    let _ = notify();
}
