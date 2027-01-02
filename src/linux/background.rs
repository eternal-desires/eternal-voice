//! The part that's always running: keybinds, the tray icon, and opening the window.

mod keyboard;
mod tray;

use crate::app::{App, Nudge};
use crate::audio::Result;
use crate::ipc::Server;
use crate::model::Keys;
use crate::{autostart, install, portal};
use std::process::Child;
use std::sync::mpsc::{Sender, channel};
use std::sync::Mutex;

static WINDOW: Mutex<Option<Child>> = Mutex::new(None);

/// Runs until the user quits.
pub fn run(server: Server, show_window: bool, _updated: bool) -> Result<()> {
    // Before anything else, because every thread that starts from here on takes this over.
    let signals = hold_signals();
    let (nudge, nudges) = channel();
    let nudger = nudge.clone();
    let app = App::new(crate::data_dir(), move |nudge| {
        let _ = nudger.send(nudge);
    })?;
    quit_on(signals, nudge.clone());

    let mut shortcuts = None;
    if keyboard::listen(app.clone()) {
        app.set_keys(Keys::Direct);
        crate::log!("keybinds: reading the keyboard directly");
    } else {
        crate::log!("keybinds: not allowed to read the keyboard, so asking the desktop");
        shortcuts = Some(portal::follow_shortcuts(app.clone()));
    }
    server.run(app.clone());

    let ready = since_launch();
    app.set_ready(ready);
    crate::log!("ready in {ready:.0} ms");

    if show_window {
        open_window(&app, None);
    }
    let tray = tray::show(app.clone(), nudge);
    let starter = app.clone();
    let _ = std::thread::Builder::new().name("autostart".into()).spawn(move || {
        autostart::repair();
        starter.set_start_with_windows(autostart::is_on());
    });

    let mut style = None;
    let mut follow_icon = || {
        let (.., chosen) = app.tray_state();
        if style.replace(chosen) != Some(chosen)
            && let Err(e) = install::show_icon(chosen as usize)
        {
            crate::log!("can't change the icon in the taskbar: {e}");
        }
    };
    follow_icon();

    for nudge in nudges {
        match nudge {
            Nudge::Refresh => {
                follow_icon();
                if let Some(tray) = &tray {
                    tray.update(|_| {});
                }
                if let Some(shortcuts) = &shortcuts {
                    let _ = shortcuts.send(());
                }
            }
            Nudge::ShowWindow => open_window(&app, None),
            Nudge::Quit => break,
        }
    }
    app.leave();
    Ok(())
}

// --- Signals ---

/// What Linux sends to have a program end: at shutdown, from a terminal, or from a task manager.
fn hold_signals() -> libc::sigset_t {
    unsafe {
        let mut signals = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut signals, signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut());
        signals
    }
}

/// Quits the usual way when one arrives, which also puts the virtual microphone away.
fn quit_on(signals: libc::sigset_t, nudge: Sender<Nudge>) {
    let _ = std::thread::Builder::new().name("signals".into()).spawn(move || {
        let mut which = 0;
        while unsafe { libc::sigwait(&signals, &mut which) } != 0 {}
        let _ = nudge.send(Nudge::Quit);
    });
}

// --- Window ---

/// The window is a process of its own, so that closing it gives back all the memory it used.
/// `token` is the desktop's permission for it to take the focus.
fn open_window(app: &App, token: Option<String>) {
    let mut window = WINDOW.lock().unwrap();
    if let Some(child) = &mut *window
        && matches!(child.try_wait(), Ok(None))
    {
        return app.focus_window();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let mut command = std::process::Command::new(exe);
    command.arg("--window");
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    match command.spawn() {
        Ok(child) => *window = Some(child),
        Err(e) => crate::log!("can't open the window: {e}"),
    }
}

// --- Timing ---

/// Milliseconds since Linux created this process.
pub fn since_launch() -> f32 {
    let started = || {
        let about = std::fs::read_to_string("/proc/self/stat").ok()?;
        // The name comes second and can contain anything, but only it is in brackets.
        about.rsplit_once(") ")?.1.split(' ').nth(19)?.parse::<f64>().ok()
    };
    let Some(started) = started() else { return 0.0 };
    unsafe {
        let mut now: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now);
        let now = now.tv_sec as f64 + now.tv_nsec as f64 / 1e9;
        ((now - started / libc::sysconf(libc::_SC_CLK_TCK) as f64) * 1000.0).max(0.0) as f32
    }
}
