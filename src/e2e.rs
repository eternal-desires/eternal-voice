//! Runs the real exe against real devices: `cargo test --release e2e -- --ignored --nocapture`.
//!
//! It needs a virtual cable. Its test tone is very quiet (-40 dB) and only goes to the virtual mic.

use crate::audio::clip::tests::wav;
use crate::audio::{devices, sessions, stream::*};
use crate::ipc::Client;
use crate::keys::Bind;
use crate::model::*;
use std::path::PathBuf;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

struct Running {
    process: Child,
    client: Client,
    dir: PathBuf,
}

impl Running {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("eternal-voice-e2e-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The client in this process has to look for the same copy.
        unsafe { std::env::set_var("ETERNAL_VOICE_DATA", &dir) };
        let exe = std::env::current_exe().unwrap();
        // Cargo has moved its test programs deeper over time, but the app stays at the top.
        let exe = exe.ancestors().map(|a| a.join("eternal-voice.exe")).find(|e| e.exists());
        let exe = exe.expect("build it first, with cargo build --release");
        let process = Process::new(exe).arg("--background").spawn().unwrap();
        let client = Client::wait(Duration::from_secs(5)).expect("it didn't start");
        Self { process, client, dir }
    }

    fn poll(&mut self) -> Response {
        self.client.ask(&Request::default()).unwrap()
    }

    fn until(&mut self, what: &str, ready: impl Fn(&Response) -> bool) -> Response {
        let start = Instant::now();
        loop {
            let r = self.poll();
            if ready(&r) {
                return r;
            }
            assert!(start.elapsed() < Duration::from_secs(8), "never happened: {what}: {:#?}", r.status);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.client.tell(Command::Quit);
        let start = Instant::now();
        while matches!(self.process.try_wait(), Ok(None)) {
            if start.elapsed() > Duration::from_secs(3) {
                let _ = self.process.kill();
                panic!("it didn't quit");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// F24 exists on no keyboard, so pressing it bothers nobody.
fn press_f24(up: bool) {
    let mut flags = KEYEVENTF_SCANCODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    let key = KEYBDINPUT { wScan: 0x76, dwFlags: flags, ..Default::default() };
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: key } };
    assert_eq!(unsafe { SendInput(&[input], size_of::<INPUT>() as i32) }, 1);
}

/// How much of a 1 kHz tone there is, as an amplitude.
fn tone_in(samples: &[f32]) -> f32 {
    let (mut a, mut b) = (0.0f32, 0.0f32);
    for (i, v) in samples.iter().enumerate() {
        let p = i as f32 * 1000.0 * std::f32::consts::TAU / RATE as f32;
        a += v * p.sin();
        b += v * p.cos();
    }
    a.hypot(b) * 2.0 / samples.len() as f32
}

/// Adds a quiet tone of one second that only others hear, and takes the real mic out of the way.
fn add_tone(app: &mut Running) -> u64 {
    let ready = app.until("devices found", |r| r.status.info.virtual_mic.is_some());
    println!("ready in {:.0} ms", ready.status.ready_in);
    let mut settings = ready.config.unwrap().settings;
    settings.mic_muted = true;
    settings.even_loudness = false;
    app.client.tell(Command::Settings(settings)).unwrap();
    let file = app.dir.join("tone.wav");
    let tone = |i| (i as f32 * 1000.0 * std::f32::consts::TAU / 44_100.0).sin() * 0.01;
    wav(&file, 44_100, &(0..44_100).map(|i| [tone(i); 2]).collect::<Vec<_>>());
    app.client.tell(Command::Import { board: 1, paths: vec![file] }).unwrap();
    let r = app.until("import", |r| !r.config.as_ref().unwrap().boards[0].sounds.is_empty());
    let mut sound = r.config.unwrap().boards[0].sounds[0].clone();
    let id = sound.id;
    sound.heard_by = HeardBy::OnlyOthers;
    app.client.tell(Command::EditSound(sound)).unwrap();
    id
}

#[test]
#[ignore = "uses real audio devices and the keyboard"]
fn e2e_a_key_press_reaches_the_virtual_microphone() {
    devices::init_com();
    let mut app = Running::start("key");
    let id = add_tone(&mut app);

    // Teach it F24 by pressing F24.
    app.client.tell(Command::Learn(BindTarget::Sound(id))).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    press_f24(false);
    press_f24(true);
    let bound = |r: &Response| r.config.as_ref().unwrap().sound(id).unwrap().bind;
    let r = app.until("keybind", |r| bound(r).is_some());
    assert_eq!(bound(&r), Some(Bind { mods: 0, key: 0x76 }));
    assert!(r.status.playing.is_empty());

    // Listen like Discord would, and time how long a press takes to arrive.
    let list = devices::list(&devices::enumerator().unwrap()).unwrap();
    let mic = list.cable_mic(list.resolve_cable(None).unwrap()).unwrap();
    let mut capture = Capture::open(&mic.id).unwrap();
    let mut delays = Vec::new();
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(1300));
        capture.read(|_| {}).unwrap();
        press_f24(false);
        let pressed = Instant::now();
        let (mut heard, mut delay) = (Vec::new(), None);
        while pressed.elapsed() < Duration::from_millis(500) {
            capture.ready.wait(20);
            capture.read(|s| heard.extend_from_slice(s)).unwrap();
            if delay.is_none() && heard.len() > 240 && tone_in(&heard[heard.len() - 240..]) > 0.004 {
                delay = Some(pressed.elapsed().as_secs_f32() * 1000.0);
            }
        }
        press_f24(true);
        delays.push(delay.expect("the sound never arrived"));
        let level = tone_in(&heard[heard.len() - 9600..]);
        assert!((level - 0.01).abs() < 0.0015, "wrong loudness: {level}");
    }
    println!("key press to virtual mic: {delays:.0?} ms");
    app.until("the sound ends by itself", |r| r.status.playing.is_empty());
}

#[test]
#[ignore = "uses real audio devices"]
fn e2e_notices_when_an_app_starts_and_stops_listening() {
    devices::init_com();
    let mut app = Running::start("listen");
    let r = app.until("devices found", |r| r.status.info.virtual_mic.is_some());
    let mine = std::env::current_exe().unwrap();
    let mine = mine.file_stem().unwrap().to_string_lossy()[1..].to_string();
    let listening = |r: &Response| r.status.info.listeners.iter().any(|l| l.ends_with(&mine));
    assert!(!listening(&r));
    let list = devices::list(&devices::enumerator().unwrap()).unwrap();
    let mic = list.cable_mic(list.resolve_cable(None).unwrap()).unwrap();

    let start = Instant::now();
    let capture = Capture::open(&mic.id).unwrap();
    app.until("listener appears", listening);
    println!("noticed a listener after {:.0} ms", start.elapsed().as_secs_f32() * 1000.0);
    let start = Instant::now();
    drop(capture);
    app.until("listener leaves", |r| !listening(r));
    println!("noticed it leave after {:.0} ms", start.elapsed().as_secs_f32() * 1000.0);
}

/// Uses a copy of ping.exe as the game.
#[test]
#[ignore = "switches between real audio devices"]
fn e2e_a_profile_follows_its_app() {
    use std::os::windows::process::CommandExt;
    let mut app = Running::start("profiles");
    let r = app.until("devices found", |r| r.status.info.monitor.is_some());
    let normal = r.status.info.monitor.clone();
    // Nobody who's listening should hear the microphone twice.
    let settings = Settings { mic_muted: true, ..r.config.unwrap().settings };
    app.client.tell(Command::Settings(settings)).unwrap();
    let speakers = r.status.info.devices.outputs.iter().filter(|d| !d.is_cable());
    let Some(other) = speakers.map(|d| d.name.clone()).find(|n| Some(n) != normal.as_ref()) else {
        println!("skipped: this PC has only one playback device");
        return;
    };
    let game = app.dir.join("Eternal Voice test game.exe");
    std::fs::copy(r"C:\Windows\System32\PING.EXE", &game).unwrap();
    let play = || {
        const NO_WINDOW: u32 = 0x0800_0000;
        Process::new(&game).args(["-n", "60", "127.0.0.1"]).creation_flags(NO_WINDOW).spawn().unwrap()
    };
    let file = "eternal voice TEST game.exe".to_string();
    app.client.tell(Command::AddProfile { name: "Game".into(), app: file }).unwrap();
    let r = app.until("profile", |r| !r.config.as_ref().unwrap().profiles.is_empty());
    let mut profile = r.config.unwrap().profiles[0].clone();
    // Windows gave it a new id since then, so only the name can find it.
    profile.monitor = Some(devices::KnownDevice { id: "an older id".into(), name: other.clone() });
    profile.noise = Noise { reduction: true, strength: 50.0, ..Default::default() };
    app.client.tell(Command::EditProfile(profile.clone())).unwrap();
    let uses = |r: &Response| (r.status.profile, r.status.info.monitor.clone());
    let before = (None, normal);
    assert_eq!(uses(&app.poll()), before);

    for _ in 0..2 {
        let start = Instant::now();
        let mut process = play();
        app.until("the profile is used", |r| uses(r) == (Some(profile.id), Some(other.clone())));
        println!("switched {:.0} ms after the game opened", start.elapsed().as_secs_f32() * 1000.0);
        let start = Instant::now();
        process.kill().unwrap();
        process.wait().unwrap();
        app.until("back to normal", |r| uses(r) == before);
        println!("back to normal {:.0} ms after it closed", start.elapsed().as_secs_f32() * 1000.0);
    }

    // Its headphones aren't there. Everything stays the way it is, without a word about it.
    profile.monitor = Some(devices::KnownDevice { id: "gone".into(), name: "Headset nobody has".into() });
    app.client.tell(Command::EditProfile(profile)).unwrap();
    let mut process = play();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        let r = app.poll();
        assert!(uses(&r) == before && r.notices.is_empty(), "{:#?} {:?}", r.status, r.notices);
        std::thread::sleep(Duration::from_millis(50));
    }
    process.kill().unwrap();
    process.wait().unwrap();
}

/// Does what Voicemod does when it closes, before Eternal Voice starts and then while it runs.
#[test]
#[ignore = "turns Voicemod's virtual microphone off and on"]
fn e2e_gets_the_virtual_microphone_back() {
    devices::init_com();
    let mut app = Running::start("wake-up");
    add_tone(&mut app);
    let e = devices::enumerator().unwrap();
    let list = devices::list(&e).unwrap();
    let line = list.resolve_cable(None).unwrap().clone();
    let mic = list.cable_mic(&line).unwrap().clone();
    if !line.name.contains("Voicemod") {
        println!("skipped: this PC uses {}", line.name);
        return;
    }
    let whole = || {
        let l = devices::list(&e).unwrap();
        l.outputs.contains(&line) && l.inputs.contains(&mic)
    };
    let turn_off = || [&line, &mic].iter().for_each(|d| devices::turn(&d.id, false).unwrap());

    // Nobody feeds it once Eternal Voice has quit, so other apps have to get the real microphone.
    assert!(!sessions::is_running("Voicemod.exe"), "quit Voicemod first");
    drop(app);
    let after = devices::list(&e).unwrap();
    assert!(!after.outputs.contains(&line) && !after.inputs.contains(&mic), "Eternal Voice left it on");
    println!("other apps now get {:?}", after.default_input.as_ref().and_then(|id| {
        after.inputs.iter().find(|d| d.id == *id).map(|d| d.name.clone())
    }));
    let mut app = Running::start("wake-up");
    add_tone(&mut app);
    assert!(whole());

    let mine = std::env::current_exe().unwrap();
    let mine = mine.file_stem().unwrap().to_string_lossy()[1..].to_string();
    let listening = |r: &Response| r.status.info.listeners.iter().any(|l| l.ends_with(&mine));
    for round in 1..=3 {
        // Leave Eternal Voice's streams open, since those are what breaks.
        let capture = Capture::open(&mic.id).unwrap();
        app.until("listener appears", listening);
        app.client.tell(Command::PlayNamed("tone".into())).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(capture);

        let start = Instant::now();
        turn_off();
        while !whole() {
            assert!(start.elapsed() < Duration::from_secs(5), "it stayed off");
            std::thread::sleep(Duration::from_millis(5));
        }
        let back = start.elapsed().as_secs_f32() * 1000.0;
        std::thread::sleep(Duration::from_millis(1500));
        assert!(whole(), "it came back, but not for long");

        let mut capture = Capture::open(&mic.id).unwrap();
        app.until("listener appears again", listening);
        app.client.tell(Command::StopAll).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        capture.read(|_| {}).unwrap();
        app.client.tell(Command::PlayNamed("tone".into())).unwrap();
        let mut heard = Vec::new();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(600) {
            capture.ready.wait(20);
            capture.read(|s| heard.extend_from_slice(s)).unwrap();
        }
        let level = tone_in(&heard[heard.len() - 9600..]);
        println!("round {round}: back after {back:.0} ms, tone at {level:.4}");
        assert!((level - 0.01).abs() < 0.0015, "wrong loudness: {level}");
        app.until("the sound ends by itself", |r| r.status.playing.is_empty());
    }
}

#[test]
#[ignore = "uses the real microphone"]
fn e2e_noise_reduction_and_the_gate_reach_the_virtual_microphone() {
    devices::init_com();
    let mut app = Running::start("clean");
    let r = app.until("devices found", |r| r.status.info.virtual_mic.is_some());
    let mut settings = r.config.unwrap().settings;
    let list = devices::list(&devices::enumerator().unwrap()).unwrap();
    let cable = list.resolve_cable(None).unwrap();
    let real = list.resolve_mic(None, Some(cable)).expect("no microphone");
    let (mut real, mut virt) =
        (Capture::open(&real.id).unwrap(), Capture::open(&list.cable_mic(cable).unwrap().id).unwrap());
    let mut record = |settings: &Settings| {
        app.client.tell(Command::Settings(settings.clone())).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let (mut a, mut b) = (Vec::new(), Vec::new());
        real.read(|_| {}).unwrap();
        virt.read(|_| {}).unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            std::thread::sleep(Duration::from_millis(3));
            real.read(|s| a.extend_from_slice(s)).unwrap();
            virt.read(|s| b.extend_from_slice(s)).unwrap();
        }
        (a, b)
    };
    let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt();
    let db = |v: f32| 20.0 * v.max(1e-9).log10();

    // What arrives has to be the microphone cleaned up as it would be here. The first second is left
    // out: the copy in the app had been listening before, this one starts from nothing.
    settings.noise.reduction = true;
    let (a, b) = record(&settings);
    let mut clean = a.clone();
    denoise::NoiseSuppressor::new().process(&mut clean);
    const SLICE: usize = 12_000;
    let n = a.len().min(b.len()) - LATEST;
    let slices = (4..n / SLICE).map(|i| i * SLICE..(i + 1) * SLICE + LATEST);
    let loud = slices.filter(|r| rms(&clean[r.start..r.start + SLICE]) > 1e-4);
    let found: Vec<_> = loud.map(|r| best_match(&clean[r.clone()], &b[r])).collect();
    println!("mic {:.1} dB, cleaned here {:.1} dB, arrived {:.1} dB", db(rms(&a)), db(rms(&clean)), db(rms(&b)));
    if found.len() < 5 {
        println!("noise reduction: too little gets through it to compare");
    } else {
        let good = found.iter().filter(|f| f.0 > 0.9 && (0.8..1.25).contains(&f.1)).count();
        let delays = || found.iter().map(|f| f.2);
        let (least, most) = (delays().fold(f32::MAX, f32::min), delays().fold(0.0, f32::max));
        println!("noise reduction: {good} of {} slices match, {least:.1} to {most:.1} ms behind", found.len());
        assert!(good * 4 >= found.len() * 3, "the cleaned microphone didn't come through");
    }

    // A gate at 0 dB turns everything down that isn't at full scale.
    settings.noise.reduction = false;
    settings.noise.gate = true;
    settings.noise.gate_level = 0.0;
    let (a, b) = record(&settings);
    println!("gate at 0 dB: mic {:.1} dB, arrived {:.1} dB", db(rms(&a)), db(rms(&b)));
    if rms(&a) > 1e-4 {
        assert!(rms(&b) < rms(&a) * 0.1, "the gate let the microphone through");
    }
}

/// 300 ms.
const LATEST: usize = 14_400;

/// Finds where `out` follows `input`, up to `LATEST` behind: (how alike they are, gain, delay in ms).
fn best_match(input: &[f32], out: &[f32]) -> (f32, f32, f32) {
    let n = input.len().min(out.len()) - LATEST;
    let power = |s: &[f32]| s.iter().map(|v| v * v).sum::<f32>();
    let a = &input[..n];
    let mut best = (0.0, 0.0, 0.0);
    for lag in 0..LATEST {
        let b = &out[lag..lag + n];
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        let alike = dot / (power(a) * power(b)).sqrt().max(1e-12);
        if alike > best.0 {
            best = (alike, dot / power(a), lag as f32 * 1000.0 / RATE as f32);
        }
    }
    best
}

/// Compares the real microphone with the virtual one. Nothing it records leaves memory.
#[test]
#[ignore = "uses the real microphone"]
fn e2e_the_microphone_reaches_the_virtual_microphone() {
    devices::init_com();
    let mut app = Running::start("mic");
    let r = app.until("devices found", |r| r.status.info.virtual_mic.is_some());
    let mut settings = r.config.unwrap().settings;
    let list = devices::list(&devices::enumerator().unwrap()).unwrap();
    let cable = list.resolve_cable(None).unwrap();
    let real = list.resolve_mic(None, Some(cable)).expect("no microphone");
    let (mut real, mut virt) =
        (Capture::open(&real.id).unwrap(), Capture::open(&list.cable_mic(cable).unwrap().id).unwrap());
    for muted in [true, false] {
        settings.mic_muted = muted;
        app.client.tell(Command::Settings(settings.clone())).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let (mut a, mut b) = (Vec::new(), Vec::new());
        real.read(|_| {}).unwrap();
        virt.read(|_| {}).unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(3));
            real.read(|s| a.extend_from_slice(s)).unwrap();
            virt.read(|s| b.extend_from_slice(s)).unwrap();
        }
        // Compare a quarter of a second at a time. The delay can shift by a few samples over a
        // longer time, and nobody hears that, but it would look like a different sound.
        const SLICE: usize = 12_000;
        let power = |s: &[f32]| s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32;
        let slices = (0..(a.len().min(b.len()) - LATEST) / SLICE).map(|i| i * SLICE..(i + 1) * SLICE + LATEST);
        let loud = slices.filter(|r| power(&a[r.start..r.start + SLICE]).sqrt() > 1e-4);
        let found: Vec<_> = loud.map(|r| best_match(&a[r.clone()], &b[r])).collect();
        if found.len() < 5 {
            println!("muted {muted}: the room is too quiet to compare anything");
            continue;
        }
        let good = found.iter().filter(|f| f.0 > 0.9 && (0.8..1.25).contains(&f.1)).count();
        let delays = || found.iter().map(|f| f.2);
        let (least, most) = (delays().fold(f32::MAX, f32::min), delays().fold(0.0, f32::max));
        println!("muted {muted}: {good} of {} slices match, {least:.1} to {most:.1} ms behind", found.len());
        if muted {
            assert_eq!(good, 0, "muting doesn't work");
        } else {
            assert!(good * 4 >= found.len() * 3, "the microphone didn't come through");
        }
    }
}
