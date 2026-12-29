//! The threads that move audio: one for the microphone, one for each output, and one that
//! watches devices and listeners. All of them sleep when there's nothing to do.

use super::devices::{self, DeviceList};
use super::mixer::{AtomicF32, Mixer, Voice};
use super::ring::{MicReader, MicRing};
use super::sessions::{self, Others, DeviceEvents, SessionWatch, Signal};
use super::stream::{Capture, Event, Playback};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_ACCESSDENIED, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, IMMNotificationClient};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, INFINITE, WaitForMultipleObjects,
};
use windows::core::{Error, w};

/// What the user picked. `None` means "choose for me".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub mic: Option<String>,
    pub cable: Option<String>,
    pub monitor: Option<String>,
}

/// The devices in use and who is on the other end, for the window to show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub devices: DeviceList,
    pub mic: Option<String>,
    pub cable: Option<String>,
    pub monitor: Option<String>,
    /// The name other apps list the virtual microphone under.
    pub virtual_mic: Option<String>,
    /// Apps recording from the virtual microphone.
    pub listeners: Vec<String>,
    /// Other apps that also play into it, which makes people hear everything twice.
    pub rivals: Vec<String>,
    pub mic_error: Option<String>,
    pub cable_error: Option<String>,
    pub monitor_error: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Output {
    Cable,
    Monitor,
}

#[derive(Default)]
struct Targets {
    mic: Option<String>,
    cable: Option<String>,
    monitor: Option<String>,
}

pub struct Shared {
    pub mic_gain: AtomicF32,
    pub out_gain: AtomicF32,
    pub monitor_gain: AtomicF32,
    pub mic_muted: AtomicBool,
    pub hear_mic: AtomicBool,
    /// Keeps the mic open even when no app is listening.
    pub always_on: AtomicBool,
    /// The window is showing, so the level meters need to move.
    pub window_open: AtomicBool,
    pub mic_level: AtomicF32,
    pub out_level: AtomicF32,
    pub listening: AtomicBool,
    /// Background noise reduction on the microphone.
    pub denoise: AtomicBool,
    /// How much of the noise to take out, in percent.
    pub denoise_strength: AtomicF32,
    /// Noise gate on the microphone, after the noise reduction.
    pub gate: AtomicBool,
    /// Gate threshold in dB, -60 to 0.
    pub gate_db: AtomicF32,
    /// Tells whoever follows the profiles to look again: devices came or went, and `info` knows about
    /// it, or the profiles changed.
    pub devices_moved: Event,
    quitting: AtomicBool,
    ring: MicRing,
    selection: Mutex<Selection>,
    targets: Mutex<Targets>,
    /// Goes up whenever `targets` changes, so that audio threads rarely need the lock.
    generation: AtomicU64,
    info: Mutex<Info>,
    signal: Arc<Signal>,
    mic_kick: Event,
    cable_kick: Event,
    monitor_kick: Event,
}

impl Shared {
    fn wants_mic(&self, to: Output) -> bool {
        let wanted = match to {
            Output::Cable => self.listening.load(Relaxed) || self.always_on.load(Relaxed),
            Output::Monitor => self.hear_mic.load(Relaxed),
        };
        wanted && !self.mic_muted.load(Relaxed)
    }

    pub fn kick(&self) {
        self.mic_kick.set();
        self.cable_kick.set();
        self.monitor_kick.set();
    }

    fn set_error(&self, pick: impl Fn(&mut Info) -> &mut Option<String>, e: Option<&Error>) {
        let text = e.map(describe);
        let mut info = self.info.lock().unwrap();
        let slot = pick(&mut info);
        if *slot != text {
            if let Some(t) = &text {
                crate::log!("audio: {t}");
            }
            *slot = text;
        }
    }
}

fn describe(e: &Error) -> String {
    if e.code() == E_ACCESSDENIED {
        "Windows is blocking it. Check Settings > Privacy & security > Microphone.".into()
    } else {
        format!("{} ({:#010x})", e.message().trim().trim_end_matches('.'), e.code().0)
    }
}

pub struct Engine {
    pub shared: Arc<Shared>,
    cable: Sender<Start>,
    monitor: Sender<Start>,
}

/// A sound to play, and whether the window's playhead follows this output.
type Start = (Arc<Voice>, bool);

impl Engine {
    pub fn start(selection: Selection) -> windows::core::Result<Self> {
        let shared = Arc::new(Shared {
            mic_gain: AtomicF32::new(1.0),
            out_gain: AtomicF32::new(1.0),
            monitor_gain: AtomicF32::new(1.0),
            mic_muted: AtomicBool::new(false),
            hear_mic: AtomicBool::new(false),
            always_on: AtomicBool::new(false),
            window_open: AtomicBool::new(false),
            mic_level: AtomicF32::default(),
            out_level: AtomicF32::default(),
            listening: AtomicBool::new(false),
            denoise: AtomicBool::new(false),
            denoise_strength: AtomicF32::new(100.0),
            gate: AtomicBool::new(false),
            gate_db: AtomicF32::new(denoise::gate::DEFAULT_THRESHOLD_DB),
            devices_moved: Event::new()?,
            quitting: AtomicBool::new(false),
            ring: MicRing::new(),
            selection: Mutex::new(selection),
            targets: Mutex::default(),
            generation: AtomicU64::new(0),
            info: Mutex::default(),
            signal: Signal::new()?,
            mic_kick: Event::new()?,
            cable_kick: Event::new()?,
            monitor_kick: Event::new()?,
        });
        let (cable, cable_rx) = channel();
        let (monitor, monitor_rx) = channel();
        let s = shared.clone();
        spawn("watcher", move || watch(&s));
        let s = shared.clone();
        spawn("mic", move || record(&s));
        let s = shared.clone();
        spawn("cable", move || play(&s, Output::Cable, &s.cable_kick, cable_rx));
        let s = shared.clone();
        spawn("monitor", move || play(&s, Output::Monitor, &s.monitor_kick, monitor_rx));
        Ok(Self { shared, cable, monitor })
    }

    /// Starts a sound. `voice.outputs` must already match the number of outputs asked for here.
    pub fn play(&self, voice: Arc<Voice>, others: bool, me: bool) {
        // Devices run a little apart. The playhead should match what the user hears, if anything.
        let hears = me && self.shared.targets.lock().unwrap().monitor.is_some();
        if others {
            let _ = self.cable.send((voice.clone(), !hears));
            self.shared.cable_kick.set();
        }
        if me {
            let _ = self.monitor.send((voice, hears));
            self.shared.monitor_kick.set();
        }
    }

    pub fn select(&self, selection: Selection) {
        let mut current = self.shared.selection.lock().unwrap();
        if *current != selection {
            *current = selection;
            self.shared.signal.devices();
        }
    }

    pub fn info(&self) -> Info {
        self.shared.info.lock().unwrap().clone()
    }

    /// Goes on as if Windows had listed these devices.
    #[cfg(test)]
    pub fn pretend(&self, devices: DeviceList) -> Selection {
        choose(&self.shared, devices, &[]);
        self.shared.selection.lock().unwrap().clone()
    }

    pub fn set_window_open(&self, open: bool) {
        if self.shared.window_open.swap(open, Relaxed) != open {
            self.shared.mic_kick.set();
            self.shared.signal.event.set();
        }
    }

    /// Turns Voicemod's cable off before Eternal Voice quits, as Voicemod does. While it's on,
    /// Windows tends to make it the default microphone, and without Eternal Voice that one is
    /// silent.
    pub fn leave(&self) {
        self.shared.quitting.store(true, Release);
        let Some(cable) = self.shared.targets.lock().unwrap().cable.clone() else { return };
        let list = self.info().devices;
        // COM needs a thread that's set up for it.
        let work = std::thread::spawn(move || {
            devices::init_com();
            let_sleep(&list, &cable);
        });
        let _ = work.join();
    }

    /// After sleep, devices can come back under the same name but with dead streams.
    pub fn wake(&self) {
        self.shared.generation.fetch_add(1, Release);
        self.shared.signal.devices();
        self.shared.kick();
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).stack_size(256 << 10).spawn(f).expect("thread");
}

/// Puts this thread ahead of everything except other audio.
fn boost() {
    unsafe {
        let mut index = 0;
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index);
    }
}

/// Waits for either event. True when it was the device asking for audio, or for too long.
fn wait_for_device(device: &Event, kick: &Event) -> bool {
    let hit = unsafe { WaitForMultipleObjects(&[device.0, kick.0], false, 250) };
    hit != WAIT_EVENT(WAIT_OBJECT_0.0 + 1)
}

/// How long an output keeps running after it falls silent. Restarting takes a moment, and
/// Bluetooth headphones swallow the start of whatever comes next.
const LINGER: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_millis(700);

fn play(shared: &Shared, to: Output, kick: &Event, incoming: Receiver<Start>) {
    devices::init_com();
    boost();
    let report = |e: Option<&Error>| {
        shared.set_error(
            |i| match to {
                Output::Cable => &mut i.cable_error,
                Output::Monitor => &mut i.monitor_error,
            },
            e,
        )
    };
    let mut mixer = Mixer::new();
    let mut mic = MicReader::default();
    let mut mono = vec![0.0f32; 8192];
    let mut mic_gain = 0.0f32;
    let mut stream: Option<Playback> = None;
    let mut target: Option<String> = None;
    let mut generation = u64::MAX;
    let mut quiet_since: Option<Instant> = None;
    // Some devices take a second to open, so that's done before the first sound needs it.
    let mut warmed_up = false;

    loop {
        for (voice, leads) in incoming.try_iter() {
            mixer.add(voice, leads);
        }
        let now = shared.generation.load(Acquire);
        if now != generation {
            generation = now;
            let t = shared.targets.lock().unwrap();
            target = match to {
                Output::Cable => t.cable.clone(),
                Output::Monitor => t.monitor.clone(),
            };
            stream = None;
            warmed_up = false;
            report(None);
        }
        if generation == 0 {
            // Windows hasn't told us about any devices yet. Hold on to what was pressed.
            kick.wait(INFINITE);
            continue;
        }
        let Some(id) = &target else {
            // Nowhere to play. Let go of the sounds, so that they don't look stuck.
            mixer.clear();
            kick.wait(INFINITE);
            continue;
        };

        let active = !mixer.is_empty() || shared.wants_mic(to);
        if active {
            quiet_since = None;
        }
        let running = stream.as_ref().is_some_and(|s| s.is_running());
        if !active && !running && warmed_up {
            kick.wait(INFINITE);
            continue;
        }
        if !active && running && quiet_since.get_or_insert_with(Instant::now).elapsed() > LINGER {
            if stream.as_mut().is_some_and(|s| s.stop().is_err()) {
                stream = None;
            }
            continue;
        }

        warmed_up = true;
        if stream.is_none() {
            match Playback::open(id) {
                Ok(s) => {
                    stream = Some(s);
                    report(None);
                }
                Err(e) => {
                    report(Some(&e));
                    mixer.clear();
                    shared.signal.devices();
                    kick.wait(RETRY.as_millis() as u32);
                    continue;
                }
            }
        }
        if !active && !running {
            continue;
        }
        let s = stream.as_mut().expect("opened above");
        if s.is_running() && !wait_for_device(&s.ready, kick) {
            continue;
        }
        let filled = s.fill(|out| {
            let want = if shared.wants_mic(to) { shared.mic_gain.get() } else { 0.0 };
            if want > 0.0 || mic_gain > 0.0 {
                let frames = (out.len() / 2).min(mono.len());
                mic.read(&shared.ring, &mut mono[..frames]);
                let step = (want - mic_gain) / frames as f32;
                for (f, m) in out.chunks_exact_mut(2).zip(&mono[..frames]) {
                    mic_gain += step;
                    f[0] = m * mic_gain;
                    f[1] = f[0];
                }
                mic_gain = want;
            }
            let volume = match to {
                Output::Cable => &shared.out_gain,
                Output::Monitor => &shared.monitor_gain,
            };
            mixer.mix(out, volume.get());
            mixer.limit(out);
            if to == Output::Cable {
                raise(&shared.out_level, out);
            }
        });
        if let Err(e) = filled.and_then(|()| s.start()) {
            // Unplugged, or Windows restarted its audio service.
            crate::log!("audio: lost an output: {}", describe(&e));
            stream = None;
            shared.signal.devices();
            kick.wait(100);
        }
    }
}

/// Keeps the loudest sample since the window last looked.
fn raise(level: &AtomicF32, samples: &[f32]) {
    let peak = samples.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    if peak > level.get() {
        level.set(peak);
    }
}

/// Noise reduction and gate for the microphone, run on the mic thread before the ring.
struct Cleanup {
    /// Made the first time it's switched on: its model takes 4.6 MB.
    ns: Option<Box<denoise::NoiseSuppressor>>,
    gate: denoise::NoiseGate,
    gate_db: f32,
    was_on: (bool, bool),
    /// Room for what the mic delivers at once. The ring has to get each delivery whole, because it
    /// learns from their size how far ahead it has to stay.
    buf: Box<[f32]>,
}

impl Cleanup {
    fn new() -> Self {
        Self {
            ns: None,
            gate: denoise::NoiseGate::new(denoise::SAMPLE_RATE),
            gate_db: f32::NAN,
            was_on: (false, false),
            buf: vec![0.0; 9_600].into_boxed_slice(),
        }
    }

    fn reset(&mut self) {
        if let Some(ns) = &mut self.ns {
            ns.reset();
        }
        self.gate.reset();
    }

    /// Passes the samples on to `f`, with `denoise` percent of the noise taken out and gated below
    /// `gate` dB if asked. Allocates nothing, except the first time noise reduction is switched on.
    fn run(&mut self, denoise: Option<f32>, gate: Option<f32>, samples: &[f32], mut f: impl FnMut(&[f32])) {
        let on = (denoise.is_some(), gate.is_some());
        // Start each from silence when switched on, rather than playing out what was left in it.
        if on.0 && !self.was_on.0 {
            match &mut self.ns {
                Some(ns) => ns.reset(),
                None => self.ns = Some(Box::new(denoise::NoiseSuppressor::new())),
            }
        }
        if on.1 && !self.was_on.1 {
            self.gate.reset();
        }
        self.was_on = on;
        if !on.0 && !on.1 {
            return f(samples);
        }
        if let (Some(strength), Some(ns)) = (denoise, &mut self.ns) {
            ns.set_strength(strength);
        }
        if let Some(db) = gate
            && db != self.gate_db
        {
            self.gate_db = db;
            self.gate.set_threshold_db(db);
        }
        for chunk in samples.chunks(self.buf.len()) {
            let b = &mut self.buf[..chunk.len()];
            b.copy_from_slice(chunk);
            if on.0
                && let Some(ns) = &mut self.ns
            {
                ns.process(b);
            }
            if on.1 {
                self.gate.process(b);
            }
            f(b);
        }
    }
}

fn record(shared: &Shared) {
    devices::init_com();
    boost();
    let mut cleanup = Box::new(Cleanup::new());
    let mut stream: Option<Capture> = None;
    let mut target: Option<String> = None;
    let mut generation = u64::MAX;
    loop {
        let now = shared.generation.load(Acquire);
        if now != generation {
            generation = now;
            target = shared.targets.lock().unwrap().mic.clone();
            stream = None;
            shared.set_error(|i| &mut i.mic_error, None);
        }
        let wanted = shared.wants_mic(Output::Cable)
            || shared.wants_mic(Output::Monitor)
            || shared.window_open.load(Relaxed);
        let Some(id) = target.as_ref().filter(|_| wanted) else {
            stream = None;
            shared.mic_kick.wait(INFINITE);
            continue;
        };
        let s = match &mut stream {
            Some(s) => s,
            None => match Capture::open(id) {
                Ok(s) => {
                    shared.set_error(|i| &mut i.mic_error, None);
                    cleanup.reset();
                    stream.insert(s)
                }
                Err(e) => {
                    shared.set_error(|i| &mut i.mic_error, Some(&e));
                    shared.signal.devices();
                    shared.mic_kick.wait(RETRY.as_millis() as u32);
                    continue;
                }
            },
        };
        if !wait_for_device(&s.ready, &shared.mic_kick) {
            continue;
        }
        let read = s.read(|samples| {
            let denoise = shared.denoise.load(Relaxed).then(|| shared.denoise_strength.get());
            let gate = shared.gate.load(Relaxed).then(|| shared.gate_db.get());
            cleanup.run(denoise, gate, samples, |samples| {
                shared.ring.write(samples);
                raise(&shared.mic_level, samples);
            });
        });
        if let Err(e) = read {
            crate::log!("audio: lost the microphone: {}", describe(&e));
            stream = None;
            shared.signal.devices();
            shared.mic_kick.wait(100);
        }
    }
}

/// Picks devices and notices who is listening.
fn watch(shared: &Shared) {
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

/// Settles on devices, tells the audio threads, and returns the virtual microphone's id.
/// Anything in use that's also in `restarted` gets opened again.
fn choose(shared: &Shared, list: DeviceList, restarted: &[String]) -> Option<String> {
    let pick = shared.selection.lock().unwrap().clone();
    let cable = list.resolve_cable(pick.cable.as_deref());
    // A chosen device that's unplugged shouldn't mean silence, so fall back to the automatic one.
    let mic = list
        .resolve_mic(pick.mic.as_deref(), cable)
        .or_else(|| list.resolve_mic(None, cable));
    let monitor = list
        .resolve_monitor(pick.monitor.as_deref(), cable)
        .or_else(|| list.resolve_monitor(None, cable));
    let virtual_mic = cable.and_then(|c| list.cable_mic(c));

    let id = |d: Option<&devices::Device>| d.map(|d| d.id.clone());
    let name = |d: Option<&devices::Device>| d.map(|d| d.name.clone());
    let next = Targets { mic: id(mic), cable: id(cable), monitor: id(monitor) };
    {
        let mut info = shared.info.lock().unwrap();
        info.mic = name(mic);
        info.cable = name(cable);
        info.monitor = name(monitor);
        info.virtual_mic = name(virtual_mic);
    }
    let virtual_id = id(virtual_mic);
    let mut now = shared.targets.lock().unwrap();
    let first = shared.generation.load(Relaxed) == 0;
    let lost = [&now.mic, &now.cable, &now.monitor].into_iter().flatten().any(|id| restarted.contains(id));
    if first || lost || (&now.mic, &now.cable, &now.monitor) != (&next.mic, &next.cable, &next.monitor) {
        crate::log!(
            "audio: mic {:?}, virtual mic {:?}, headphones {:?}",
            name(mic).unwrap_or_default(),
            name(cable).unwrap_or_default(),
            name(monitor).unwrap_or_default()
        );
        *now = next;
        shared.generation.fetch_add(1, Release);
        drop(now);
        shared.kick();
    }
    let old = std::mem::replace(&mut shared.info.lock().unwrap().devices, list.clone());
    if old != list {
        shared.devices_moved.set();
    }
    virtual_id
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise with bursts of a buzzy tone, like a voice in a noisy room.
    fn room(n: usize) -> Vec<f32> {
        let mut seed = 7u32;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.02;
                let talking = (i / 12_000) % 2 == 0;
                let voice = if talking { (i as f32 * 0.0262).sin().signum() * 0.2 } else { 0.0 };
                noise + voice
            })
            .collect()
    }

    #[test]
    fn cleanup_hands_on_each_delivery_whole_and_in_order() {
        let input = room(96_000);
        let mut want = input.clone();
        let mut gate = denoise::NoiseGate::new(denoise::SAMPLE_RATE);
        gate.set_threshold_db(-30.0);
        denoise::NoiseSuppressor::new().process(&mut want);
        gate.process(&mut want);

        let mut cleanup = Cleanup::new();
        let (mut got, mut at) = (Vec::new(), 0);
        for size in [441, 480, 1056, 13, 9_600, 12_000].into_iter().cycle() {
            let delivery = &input[at..(at + size).min(input.len())];
            let mut calls = 0;
            cleanup.run(Some(100.0), Some(-30.0), delivery, |s| {
                calls += 1;
                got.extend_from_slice(s);
            });
            assert_eq!(calls, delivery.len().div_ceil(9_600), "{} samples came in {calls} parts", delivery.len());
            at += delivery.len();
            if at == input.len() {
                break;
            }
        }
        assert!(got == want, "the result differs from one long run");
    }

    #[test]
    fn cleanup_passes_the_mic_straight_on_when_off() {
        let input = room(4_800);
        let mut cleanup = Cleanup::new();
        cleanup.run(None, None, &input, |s| assert_eq!(s.as_ptr(), input.as_ptr()));
        // Switched on later, it starts afresh, as if new.
        let (mut got, mut want) = (Vec::new(), input.clone());
        cleanup.run(Some(100.0), None, &input, |s| got.extend_from_slice(s));
        denoise::NoiseSuppressor::new().process(&mut want);
        assert!(got == want);
    }

    #[test]
    fn a_lower_strength_leaves_more_of_the_noise() {
        let input = &room(96_000);
        let quiet = |strength| {
            let mut out = Vec::new();
            Cleanup::new().run(Some(strength), None, input, |s| out.extend_from_slice(s));
            // Nobody talks in the last quarter second.
            out[out.len() - 9_600..].iter().map(|v| v * v).sum::<f32>().sqrt()
        };
        let (full, half, least) = (quiet(100.0), quiet(50.0), quiet(10.0));
        assert!(full < half * 0.5 && half < least * 0.8, "{full} {half} {least}");
    }
}
