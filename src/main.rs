//! Eternal Voice: a small soundboard that plays into your microphone.
//!
//! One exe, two roles. `--background` is the part that always runs: audio, keybinds and the tray.
//! `--window` is the interface, which only exists while it's open.

#![windows_subsystem = "windows"]

mod app;
mod audio;
#[cfg_attr(target_os = "linux", path = "linux/autostart.rs")]
mod autostart;
#[cfg_attr(target_os = "linux", path = "linux/background.rs")]
mod background;
#[cfg(windows)]
mod cable;
#[cfg(test)]
#[cfg_attr(target_os = "linux", path = "linux/e2e.rs")]
mod e2e;
mod icon;
#[cfg_attr(target_os = "linux", path = "linux/install.rs")]
mod install;
mod ipc;
mod keys;
mod log;
mod model;
#[cfg(target_os = "linux")]
#[path = "linux/portal.rs"]
mod portal;
#[cfg_attr(target_os = "linux", path = "linux/update.rs")]
mod update;
mod window;

use ipc::{Client, Server};
use model::Command;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] if is_setup() => report(install::install(), "Eternal Voice couldn't be installed."),
        ["install"] => report(install::install(), "Eternal Voice couldn't be installed."),
        ["uninstall"] => report(install::uninstall(), "Eternal Voice couldn't be removed completely."),
        [] => start(true, false),
        ["--background"] => start(false, false),
        ["--background", "--updated"] => start(false, true),
        ["--background", "--backup"] => {
            // Started from the Run list. Mostly the logon task was quicker and this copy just ends.
            start(false, false);
        }
        #[cfg(windows)]
        ["hand-over", ref rest @ ..] => {
            let shown = rest.contains(&"--window");
            let result = update::hand_over(shown);
            // Nobody needs to hear about an update that they didn't ask for.
            if shown {
                report(result, "The update didn't work, so you still have the version you had.");
            }
        }
        ["--window"] => window::run(),
        ["play", ref name @ ..] if !name.is_empty() => tell(Command::PlayNamed(name.join(" "))),
        ["stop"] => tell(Command::StopAll),
        ["quit"] => {
            if let Some(mut client) = Client::connect() {
                let _ = client.tell(Command::Quit);
            }
        }
        _ => {}
    }
}

/// A copy called something like "EternalVoice-Setup.exe" installs itself when it's opened. Linux has
/// no such habit, so there it takes the word "install".
fn is_setup() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("setup"))
}

fn report(result: std::io::Result<()>, failed: &str) {
    if let Err(e) = result {
        window::message(&format!("{failed}\n\n{e}"));
    }
}

/// Becomes the background app, or hands over to the one that's already running.
fn start(show_window: bool, updated: bool) {
    let Some(server) = Server::claim() else {
        if show_window && let Some(mut client) = Client::wait(Duration::from_secs(3)) {
            // The user clicked this copy, so it has to pass on the right to take focus.
            #[cfg(windows)]
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            let _ = client.tell(Command::ShowWindow);
        }
        return;
    };
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    log::open(dir.join("eternal-voice.log"));
    if std::env::args().any(|a| a == "--backup") {
        log!("started by the Run list, not by the logon task");
    }
    #[cfg(windows)]
    if update::install_waiting(show_window) {
        return;
    }
    if let Err(e) = background::run(server, show_window, updated) {
        log!("stopped: {e}");
    }
}

/// Sends one command, starting Eternal Voice first if needed.
fn tell(command: Command) {
    let client = Client::connect().or_else(|| {
        let exe = std::env::current_exe().ok()?;
        std::process::Command::new(exe).arg("--background").spawn().ok()?;
        Client::wait(Duration::from_secs(5))
    });
    if let Some(mut client) = client {
        let _ = client.tell(command);
    }
}

/// Where sounds and settings live. `ETERNAL_VOICE_DATA` moves them, for testing next to the real thing.
fn data_dir() -> PathBuf {
    match std::env::var_os("ETERNAL_VOICE_DATA") {
        Some(dir) => dir.into(),
        None => own_folder(),
    }
}

#[cfg(windows)]
fn own_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Eternal Voice")
}

#[cfg(target_os = "linux")]
fn own_folder() -> PathBuf {
    install::user_folder("XDG_DATA_HOME", ".local/share").join("eternal-voice")
}

/// Keeps a copy that uses `ETERNAL_VOICE_DATA` apart from the user's own.
fn instance() -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    match std::env::var_os("ETERNAL_VOICE_DATA") {
        Some(dir) => {
            let mut h = DefaultHasher::new();
            dir.hash(&mut h);
            format!("-{:08x}", h.finish() as u32)
        }
        None => String::new(),
    }
}
