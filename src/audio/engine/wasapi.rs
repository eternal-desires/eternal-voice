//! The engine's ties to Windows: waiting for devices, and noticing them and who's listening.

use super::super::sessions::{self, DeviceEvents, Others, SessionWatch};
use super::*;
use std::collections::HashMap;
use windows::Win32::Foundation::{E_ACCESSDENIED, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, IMMNotificationClient};
pub(super) use windows::Win32::System::Threading::INFINITE;
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, WaitForMultipleObjects};
use windows::core::w;

pub(super) fn describe(e: &Error) -> String {
    if e.code() == E_ACCESSDENIED {
        "Windows is blocking it. Check Settings > Privacy & security > Microphone.".into()
    } else {
        format!("{} ({:#010x})", e.message().trim().trim_end_matches('.'), e.code().0)
    }
}

/// Puts this thread ahead of everything except other audio.
pub(super) fn boost() {
    unsafe {
        let mut index = 0;
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index);
    }
}

/// Waits for either event. True when it was the device asking for audio, or for too long.
pub(super) fn wait_for_device(device: &Event, kick: &Event) -> bool {
    let hit = unsafe { WaitForMultipleObjects(&[device.0, kick.0], false, 250) };
    hit != WAIT_EVENT(WAIT_OBJECT_0.0 + 1)
}

/// Turns Voicemod's cable off before Eternal Voice quits, as Voicemod does. While it's on,
/// Windows tends to make it the default microphone, and without Eternal Voice that one is
/// silent.
pub(super) fn leave(shared: &Shared) {
    let Some(cable) = shared.targets.lock().unwrap().cable.clone() else { return };
    let list = shared.info.lock().unwrap().devices.clone();
    // COM needs a thread that's set up for it.
    let work = std::thread::spawn(move || {
        devices::init_com();
        let_sleep(&list, &cable);
    });
    let _ = work.join();
}

/// Picks devices and notices who is listening.
pub(super) fn watch(shared: &Shared) {
    devices::init_com();
    let signal = &shared.signal;
    let events: IMMNotificationClient = DeviceEvents(signal.clone()).into();
    // Eternal Voice can start before Windows' audio service does, so keep asking until it answers.
    let mut waited = Instant::now();
    let enumerator = loop {
        let ready = devices::enumerator().and_then(|e| {
            devices::list(&e)?;
            unsafe { e.RegisterEndpointNotificationCallback(&events)? };
            Ok(e)
        });
        match ready {
            Ok(e) => break e,
            Err(e) if waited.elapsed() > Duration::from_secs(10) => {
                crate::log!("audio: still waiting for Windows audio: {}", describe(&e));
                waited = Instant::now();
            }
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let mut sessions: Option<(String, SessionWatch)> = None;
    let mut virtual_mic: Option<String> = None;
    let mut last_heard: Option<Instant> = None;
    let mut rivals: HashMap<u32, u32> = HashMap::new();
    let mut wakes: Vec<Instant> = Vec::new();
    loop {
        if signal.devices_changed.swap(false, AcqRel) {
            let restarted = std::mem::take(&mut *signal.restarted.lock().unwrap());
            if virtual_mic.as_ref().is_some_and(|id| restarted.contains(id)) {
                sessions = None;
            }
            match devices::list(&enumerator) {
                Ok(list) => {
                    let list = wake_cable(shared, &enumerator, list, &mut wakes);
                    let cable = || shared.targets.lock().unwrap().cable.clone();
                    let before = cable();
                    virtual_mic = choose(shared, list, &restarted);
                    if let Some(old) = before.filter(|id| Some(id) != cable().as_ref()) {
                        let_sleep(&shared.info.lock().unwrap().devices.clone(), &old);
                    }
                }
                Err(e) => {
                    crate::log!("audio: can't list devices: {}", describe(&e));
                    signal.restarted.lock().unwrap().extend(restarted);
                    signal.devices_changed.store(true, Release);
                    signal.event.wait(500);
                    continue;
                }
            }
        }

        if sessions.as_ref().map(|(id, _)| id) != virtual_mic.as_ref() {
            sessions = virtual_mic.as_ref().and_then(|id| {
                let watch = SessionWatch::new(&enumerator, id, signal.clone());
                watch.map(|w| (id.clone(), w)).ok()
            });
        } else if signal.sessions_changed.swap(false, AcqRel)
            && let Some((_, s)) = &mut sessions
        {
            let _ = s.refresh();
        }

        let window = shared.window_open.load(Relaxed);
        let pids = sessions.as_ref().map(|(_, s)| s.active());
        // Without a way to tell, assume that someone is listening.
        let heard = pids.as_ref().is_none_or(|p| !p.is_empty());
        if heard {
            last_heard = Some(Instant::now());
        }
        // Apps often close and reopen the mic when a setting changes. Ride that out.
        let listening = heard || last_heard.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        if shared.listening.swap(listening, Relaxed) != listening {
            shared.kick();
        }

        let cable = shared.targets.lock().unwrap().cable.clone();
        let others = match (&cable, window) {
            (Some(id), true) => sessions::others(&enumerator, id).unwrap_or_default(),
            _ => Others::default(),
        };
        // One odd reading isn't proof. After three, an app stays listed while it has the device open.
        rivals.retain(|pid, _| others.open.contains(pid));
        for pid in others.playing {
            *rivals.entry(pid).or_default() += 1;
        }
        let proven: Vec<u32> = rivals.iter().filter(|r| *r.1 >= 3).map(|r| *r.0).collect();
        {
            let mut info = shared.info.lock().unwrap();
            info.listeners = names(pids.as_deref().unwrap_or_default());
            info.rivals = names(&proven);
        }

        let pause = match (listening != heard, window) {
            (true, _) | (_, true) => 1000,
            // Windows announces every change. This only covers one that got lost.
            _ => 10_000,
        };
        signal.event.wait(pause);
    }
}

fn names(pids: &[u32]) -> Vec<String> {
    let mut names: Vec<String> = pids
        .iter()
        .map(|&p| sessions::process_name(p).unwrap_or_else(|| "Another app".into()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Turns Voicemod's cable off once Eternal Voice no longer plays into it. Any other cable is left
/// alone.
fn let_sleep(list: &DeviceList, cable: &str) {
    let ends = list.sleepy_cable(cable);
    if ends.is_empty() || cfg!(test) || sessions::is_running("Voicemod.exe") {
        return;
    }
    for d in ends {
        match devices::turn(&d.id, false) {
            Ok(()) => crate::log!("audio: turned {:?} off until Eternal Voice needs it", d.name),
            Err(e) => crate::log!("audio: can't turn {:?} off: {}", d.name, describe(&e)),
        }
    }
}

/// Turns Voicemod's cable back on if Eternal Voice needs it. Voicemod turns it off each time it
/// closes.
fn wake_cable(
    shared: &Shared,
    e: &IMMDeviceEnumerator,
    list: DeviceList,
    wakes: &mut Vec<Instant>,
) -> DeviceList {
    let chosen = shared.selection.lock().unwrap().cable.clone();
    let asleep = devices::asleep(e, &list, chosen.as_deref()).unwrap_or_default();
    // If something keeps turning it off, let it win instead of fighting over it forever.
    wakes.retain(|t| t.elapsed() < Duration::from_secs(60));
    // Unit tests run this too, and they have no business changing Windows' settings.
    if asleep.is_empty() || wakes.len() >= 10 || shared.quitting.load(Acquire) || cfg!(test) {
        return list;
    }
    wakes.push(Instant::now());
    for d in &asleep {
        match devices::turn(&d.id, true) {
            Ok(()) => crate::log!("audio: turned {:?} back on", d.name),
            Err(e) => crate::log!("audio: can't turn {:?} back on: {}", d.name, describe(&e)),
        }
    }
    devices::list(e).unwrap_or(list)
}
