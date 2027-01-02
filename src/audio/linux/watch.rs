//! The engine's ties to Linux: the virtual microphone, noticing devices, and who's listening.

use super::super::server::Server;
use super::super::sessions;
pub(super) use super::super::stream::{INFINITE, wait_for_device};
use super::*;
use libpulse_binding::context::State;
use libpulse_binding::context::subscribe::{Facility, InterestMaskSet};

pub(super) fn describe(e: &Error) -> String {
    e.to_string()
}

/// Puts this thread, and any it starts, ahead of most others, as far as that's allowed.
pub(super) fn boost() {
    const PRIORITY: i32 = -11;
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        libc::getrlimit(libc::RLIMIT_NICE, &mut limit);
        // The limit counts upwards from 1 to 40, and the priority downwards from 19 to -20.
        let allowed = 20 - limit.rlim_cur.min(40) as i32;
        if allowed < 0 && libc::setpriority(libc::PRIO_PROCESS, 0, allowed.max(PRIORITY)) == 0 {
            return;
        }
    }
    // RealtimeKit does it for programs that can't do it themselves. Talking to it needs more room than
    // an audio thread has.
    let thread = unsafe { libc::gettid() } as u64;
    let asked = std::thread::spawn(move || {
        let patience = Duration::from_millis(500);
        let bus = zbus::blocking::connection::Builder::system()?.method_timeout(patience).build()?;
        let (name, path) = ("org.freedesktop.RealtimeKit1", "/org/freedesktop/RealtimeKit1");
        bus.call_method(Some(name), path, Some(name), "MakeThreadHighPriority", &(thread, PRIORITY)).map(drop)
    });
    if let Ok(Err(e)) = asked.join() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log!("audio: running at normal priority: {e}"));
    }
}

/// Takes the virtual microphone away. The watcher does it, because it may just be making it.
pub(super) fn leave(shared: &Shared) {
    shared.signal.event.set();
    shared.left.wait(2000);
}

/// Picks devices and notices who is listening.
pub(super) fn watch(shared: &Shared) {
    // Eternal Voice can start before the sound server does, and outlive it.
    let mut waited = Instant::now();
    while !shared.quitting.load(Acquire) {
        match Server::connect() {
            Ok(mut server) => {
                if let Err(e) = follow(shared, &mut server) {
                    crate::log!("audio: lost the sound server: {}", describe(&e));
                    // None of its devices are there any more.
                    choose(shared, DeviceList::default(), &[]);
                    shared.signal.devices_changed.store(true, Release);
                }
                waited = Instant::now();
            }
            Err(e) if waited.elapsed() > Duration::from_secs(10) => {
                crate::log!("audio: still waiting for the sound server: {}", describe(&e));
                waited = Instant::now();
            }
            Err(_) => {}
        }
        shared.signal.event.wait(200);
    }
    shared.left.set();
}

/// Goes on until the connection breaks or the app quits.
fn follow(shared: &Shared, server: &mut Server) -> Result<()> {
    let signal = &shared.signal;
    subscribe(server, signal);
    let mut ends: (Option<String>, Option<String>) = (None, None);
    let mut last_heard: Option<Instant> = None;
    loop {
        if shared.quitting.load(Acquire) {
            // Unit tests never made one.
            return if cfg!(test) { Ok(()) } else { devices::remove_cable(server) };
        }
        if signal.devices_changed.swap(false, AcqRel) {
            if !cfg!(test) {
                make_cable(shared, server)?;
            }
            let list = devices::list(server)?;
            let mic = choose(shared, list, &[]);
            ends = (shared.targets.lock().unwrap().cable.clone(), mic);
        }

        let (cable, mic) = &ends;
        let listeners = match mic {
            Some(mic) => sessions::listeners(server, mic)?,
            None => Vec::new(),
        };
        let players = match cable {
            Some(cable) => sessions::players(server, cable)?,
            None => Vec::new(),
        };
        // Without a virtual microphone there's no way to tell, so assume that someone is listening.
        let heard = mic.is_none() || !listeners.is_empty();
        if heard {
            last_heard = Some(Instant::now());
        }
        // Apps often close and reopen the mic when a setting changes. Ride that out.
        let listening = heard || last_heard.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        if shared.listening.swap(listening, Relaxed) != listening {
            shared.kick();
        }
        {
            let mut info = shared.info.lock().unwrap();
            info.listeners = listeners;
            info.rivals = players;
        }
        // The sound server announces every change. The long pause only covers one that got lost.
        signal.event.wait(if listening != heard { 1000 } else { 10_000 });
    }
}

/// Makes the virtual microphone if it isn't there. Other devices still work without it.
fn make_cable(shared: &Shared, server: &mut Server) -> Result<()> {
    match devices::make_cable(server) {
        Ok(true) => crate::log!("audio: made the virtual microphone"),
        Ok(false) => {}
        Err(e) if server.with(|c| c.get_state()) != State::Ready => return Err(e),
        Err(e) => {
            let text = format!("Your sound server can't make one: {e}");
            shared.set_error(|i| &mut i.cable_error, Some(&Error::new(text)));
        }
    }
    Ok(())
}

/// Has the sound server wake the watcher whenever something changes.
fn subscribe(server: &mut Server, signal: &Arc<Signal>) {
    let signal = signal.clone();
    server.with(|c| {
        if c.get_state() != State::Ready {
            return;
        }
        // If the connection breaks, the next question fails, so make that soon.
        let broken = signal.clone();
        c.set_state_callback(Some(Box::new(move || broken.event.set())));
        c.set_subscribe_callback(Some(Box::new(move |what, _, _| match what {
            Some(Facility::SinkInput | Facility::SourceOutput) => signal.event.set(),
            _ => signal.devices(),
        })));
        let interests = InterestMaskSet::SINK
            | InterestMaskSet::SOURCE
            | InterestMaskSet::SERVER
            | InterestMaskSet::SINK_INPUT
            | InterestMaskSet::SOURCE_OUTPUT;
        c.subscribe(interests, |_| {});
    });
}
