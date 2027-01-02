//! Asks the desktop for what it keeps to itself: shortcuts that work in other apps, and its dialog
//! for picking files. All desktops understand these questions, which are known as portals.

use crate::app::App;
use crate::install::APP_ID;
use crate::keys::{Bind, KeyEvent, linux::trigger};
use crate::model::{Keys, NoticeKind};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value};
use zbus::{Error, Result};

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

type Options<'a> = HashMap<&'a str, Value<'a>>;
type Answers = HashMap<String, OwnedValue>;

/// Connects, and says which app this is. That part fails for an app that isn't installed.
fn connect() -> Result<(Connection, Result<()>)> {
    let bus = Connection::session()?;
    let registry = "org.freedesktop.host.portal.Registry";
    let named = bus.call_method(Some(DESKTOP), PATH, Some(registry), "Register", &(APP_ID, Options::new()));
    let named = match named {
        // Older desktops can't be told. They go by how the app was started.
        Err(Error::MethodError(problem, ..)) if problem.starts_with("org.freedesktop.DBus.Error.Unknown") => Ok(()),
        other => other.map(drop),
    };
    Ok((bus, named))
}

/// A name for a question that hasn't been used yet.
fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("eternal_voice_{}_{}", std::process::id(), NEXT.fetch_add(1, Relaxed))
}

/// Asks something and waits for the user's answer. Nothing means that the user said no. `ask` gets
/// the options to send, in which the question's name is filled in already.
fn answer<B: serde::Serialize + DynamicType>(
    bus: &Connection,
    portal: &Proxy,
    method: &str,
    ask: impl FnOnce(Options<'static>) -> B,
) -> Result<Option<Answers>> {
    let token = token();
    // The answer could come before the call returns, so listen for it first.
    let me = bus.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let path = format!("{PATH}/request/{me}/{token}");
    let request = Proxy::new(bus, DESKTOP, path, "org.freedesktop.portal.Request")?;
    let mut answers = request.receive_signal("Response")?;
    portal.call_method(method, &ask(HashMap::from([("handle_token", token.into())])))?;
    let answer = answers.next().ok_or(Error::InvalidReply)?;
    match answer.body().deserialize()? {
        (0u32, answers) => Ok(Some(answers)),
        (1, _) => Ok(None),
        _ => Err(Error::Failure("The desktop couldn't do it".into())),
    }
}

// --- Shortcuts ---

/// Has the desktop pass on the shortcuts, which the user gets to approve. Send something whenever
/// they may have changed.
pub fn follow_shortcuts(app: Arc<App>) -> Sender<()> {
    let (changed, changes) = channel();
    let _ = std::thread::Builder::new().name("shortcuts".into()).spawn(move || {
        if let Err(e) = follow(&app, &changes) {
            crate::log!("keybinds: the desktop won't pass them on: {e}");
            app.set_keys(Keys::Missing);
        }
    });
    changed
}

fn follow(app: &Arc<App>, changes: &Receiver<()>) -> Result<()> {
    let (bus, named) = connect()?;
    // Without a name of its own, the desktop would take it for the app that started it, and ask the
    // user about that one.
    named?;
    let portal = Proxy::new(&bus, DESKTOP, PATH, "org.freedesktop.portal.GlobalShortcuts")?;
    let _: u32 = portal.get_property("version")?;
    let pressed = portal.receive_all_signals()?;
    let presser = app.clone();
    let _ = std::thread::Builder::new().name("presses".into()).spawn(move || {
        for signal in pressed {
            if let Some(event) = read(&signal) {
                presser.key(event);
            }
        }
    });
    app.set_keys(Keys::Desktop);

    let mut session: Option<OwnedObjectPath> = None;
    let mut bound: Vec<Bind> = Vec::new();
    loop {
        let wanted = app.shortcuts();
        let binds: Vec<Bind> = wanted.iter().map(|(b, _)| *b).collect();
        if binds != bound {
            bound = binds;
            // Each session only takes shortcuts once, so every change needs a new one.
            if let Some(old) = session.take() {
                let old = Proxy::new(&bus, DESKTOP, old, "org.freedesktop.portal.Session")?;
                let _ = old.call_method("Close", &());
            }
            if !wanted.is_empty() {
                let new = open_session(&bus, &portal)?;
                if !bind(&bus, &portal, &new, &wanted)? {
                    let text = "Your desktop didn't get your permission for the keybinds, so they won't work.";
                    app.notify(NoticeKind::Problem, text.into());
                }
                session = Some(new);
            }
        }
        if changes.recv().is_err() {
            return Ok(());
        }
    }
}

fn open_session(bus: &Connection, portal: &Proxy) -> Result<OwnedObjectPath> {
    let answers = answer(bus, portal, "CreateSession", |mut options| {
        options.insert("session_handle_token", token().into());
        (options,)
    })?;
    let handle = answers.and_then(|mut a| a.remove("session_handle")).ok_or(Error::InvalidReply)?;
    Ok(OwnedObjectPath::try_from(String::try_from(handle)?)?)
}

/// Returns whether the user agreed.
fn bind(bus: &Connection, portal: &Proxy, session: &OwnedObjectPath, all: &[(Bind, String)]) -> Result<bool> {
    let all: Vec<(String, Options)> = all
        .iter()
        .map(|(bind, what)| {
            let mut about = Options::from([("description", what.as_str().into())]);
            // Without one, the user can pick a key in the desktop's dialog.
            if let Some(trigger) = trigger(*bind) {
                about.insert("preferred_trigger", trigger.into());
            }
            (name(*bind), about)
        })
        .collect();
    Ok(answer(bus, portal, "BindShortcuts", |options| (session, all, "", options))?.is_some())
}

/// What the desktop knows a shortcut by. It remembers the user's approval under this.
fn name(bind: Bind) -> String {
    format!("key-{:x}-{:x}", bind.mods, bind.key)
}

fn named(name: &str) -> Option<Bind> {
    let (mods, key) = name.strip_prefix("key-")?.split_once('-')?;
    Some(Bind { mods: u8::from_str_radix(mods, 16).ok()?, key: u16::from_str_radix(key, 16).ok()? })
}

fn read(signal: &zbus::Message) -> Option<KeyEvent> {
    let header = signal.header();
    let body = signal.body();
    let (_, which, _, _): (OwnedObjectPath, String, u64, Answers) = body.deserialize().ok()?;
    let bind = named(&which)?;
    match header.member()?.as_str() {
        "Activated" => Some(KeyEvent::Down(bind)),
        "Deactivated" => Some(KeyEvent::Up(bind.key)),
        _ => None,
    }
}

// --- Files ---

/// Lets the user pick files that end like this. Nothing if they changed their mind.
pub fn pick_files(title: &str, kind: &str, endings: &[&str], many: bool) -> Result<Vec<PathBuf>> {
    // The file picker works for anyone.
    let (bus, _) = connect()?;
    let portal = Proxy::new(&bus, DESKTOP, PATH, "org.freedesktop.portal.FileChooser")?;
    let answers = answer(&bus, &portal, "OpenFile", |mut options| {
        // 0 stands for patterns, as opposed to kinds of files. They tell big letters from small ones.
        let patterns = |each: &&str| -> String {
            each.chars().map(|c| format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())).collect()
        };
        let patterns: Vec<(u32, String)> = endings.iter().map(|e| (0, format!("*.{}", patterns(e)))).collect();
        if !patterns.is_empty() {
            let filters = vec![(kind.to_string(), patterns), ("All files".into(), vec![(0, "*".into())])];
            options.insert("filters", Value::new(filters));
        }
        options.insert("multiple", many.into());
        ("", title, options)
    })?;
    let Some(uris) = answers.and_then(|mut a| a.remove("uris")) else { return Ok(vec![]) };
    Ok(Vec::<String>::try_from(uris)?.iter().filter_map(|uri| local(uri)).collect())
}

/// Turns something like "file:///home/me/My%20sounds" into a path.
fn local(uri: &str) -> Option<PathBuf> {
    let mut rest = uri.strip_prefix("file://")?.bytes();
    let mut path = Vec::new();
    while let Some(byte) = rest.next() {
        path.push(match byte {
            b'%' => {
                let digit = |b: u8| (b as char).to_digit(16);
                (digit(rest.next()?)? * 16 + digit(rest.next()?)?) as u8
            }
            other => other,
        });
    }
    path.starts_with(b"/").then(|| OsString::from_vec(path).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_keep_their_names() {
        for bind in [Bind { mods: 0, key: 0x4F }, Bind { mods: 15, key: 0xE05D }] {
            assert_eq!(named(&name(bind)), Some(bind));
        }
        assert_eq!(named("something else"), None);
    }

    #[test]
    fn picked_files_become_paths() {
        assert_eq!(local("file:///home/me/My%20s%C3%BCund.mp3").unwrap(), PathBuf::from("/home/me/My süund.mp3"));
        assert_eq!(local("https://example.org/a.mp3"), None);
        assert_eq!(local("file:///broken%2"), None);
    }
}
