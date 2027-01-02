//! Runs the real app against the sound server. These tests start a copy with a folder of its own, so
//! the user's own copy and its sounds stay out of it. Nothing of it can be heard.
//!
//! `cargo test --release e2e -- --ignored --nocapture --test-threads 1`

use crate::audio::clip::tests::wav;
use crate::ipc::Client;
use crate::model::*;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::{Child, Command as Run, Stdio};
use std::time::{Duration, Instant};

/// The app itself, which Cargo puts into one of the folders around the tests.
fn exe() -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    let exe = tests.ancestors().skip(1).map(|folder| folder.join("eternal-voice")).find(|exe| exe.is_file());
    exe.expect("build it first, with cargo build --release")
}

struct Copy {
    child: Child,
    dir: PathBuf,
}

impl Copy {
    fn start(name: &str) -> (Self, Client) {
        let dir = std::env::temp_dir().join(format!("eternal-voice-e2e-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Everything here looks the folder up whenever it's needed, and only one test runs at a time.
        unsafe { std::env::set_var("ETERNAL_VOICE_DATA", &dir) };
        let child = Run::new(exe()).arg("--background").spawn().unwrap();
        let client = Client::wait(Duration::from_secs(5)).expect("it runs");
        (Self { child, dir }, client)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // It gets the chance to take its virtual microphone along.
        unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        let start = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pactl(args: &[&str]) -> String {
    String::from_utf8_lossy(&Run::new("pactl").args(args).output().unwrap().stdout).into_owned()
}

fn own_name() -> String {
    format!("eternal_voice{}", crate::instance().replace('-', "_"))
}

fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(result) = ready() {
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn status(client: &mut Client) -> Status {
    client.ask(&Request::default()).unwrap().status
}

/// Records from the virtual microphone, like Discord would.
fn listen() -> Child {
    let mic = format!("--device={}_mic", own_name());
    let format = ["--format=float32le", "--rate=48000", "--channels=1", "--latency-msec=20", "--raw"];
    let mut parec = Run::new("parec");
    parec.arg(mic).args(format).stdout(Stdio::piped()).spawn().unwrap()
}

#[test]
#[ignore = "starts the real app"]
fn e2e_sounds_reach_the_virtual_microphone() {
    let (mut copy, mut client) = Copy::start("sounds");
    let mic = until("it has a virtual microphone", || status(&mut client).info.virtual_mic);
    assert!(mic.contains("Eternal Voice"), "{mic}");
    assert!(pactl(&["list", "short", "sources"]).contains(&format!("{}_mic", own_name())));

    let quiet = Settings { monitor_volume: 0.0, mic_muted: true, even_loudness: false, ..Default::default() };
    client.tell(Command::Settings(quiet)).unwrap();
    let file = copy.dir.join("tone.wav");
    let tone = |i: usize| [(i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5; 2];
    wav(&file, 48_000, &(0..96_000).map(tone).collect::<Vec<_>>());
    client.tell(Command::Import { board: 1, paths: vec![file] }).unwrap();
    until("the sound is in", || (client.ask(&Request::default()).unwrap().config?.boards[0].sounds.len() == 1).then_some(()));

    assert!(status(&mut client).info.listeners.is_empty());
    let mut app = listen();
    let listeners = until("it notices who listens", || Some(status(&mut client).info.listeners).filter(|l| !l.is_empty()));
    assert_eq!(listeners, ["Pacat"]);

    client.tell(Command::PlayNamed("tone".into())).unwrap();
    let mut heard = vec![0u8; 48_000 * 4 * 2];
    app.stdout.take().unwrap().read_exact(&mut heard).unwrap();
    let heard: Vec<f32> = heard.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let start = heard.iter().position(|v| v.abs() > 0.1).expect("the tone arrives");
    println!("heard after {} ms", start / 48);
    let part = &heard[start + 4800..start + 4800 + 24_000];
    let loudness = (part.iter().map(|v| v * v).sum::<f32>() / part.len() as f32).sqrt();
    assert!((loudness - 0.5 / 2f32.sqrt()).abs() < 0.02, "{loudness}");
    let turns = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    assert!((218..=222).contains(&turns), "{turns} turns in half a second instead of 220");

    app.kill().unwrap();
    app.wait().unwrap();
    until("it notices that nobody listens", || status(&mut client).info.listeners.is_empty().then_some(()));

    client.tell(Command::Quit).unwrap();
    let end = until("it quits", || copy.child.try_wait().unwrap());
    assert!(end.success());
    assert!(!pactl(&["list", "short", "modules"]).contains(&own_name()), "the virtual microphone is gone");
}

#[test]
#[ignore = "starts the real app"]
fn e2e_it_cleans_up_when_it_is_told_to_end_and_after_a_crash() {
    let (mut copy, mut client) = Copy::start("ends");
    let modules = || pactl(&["list", "short", "modules"]).lines().filter(|l| l.contains(&own_name())).count();
    until("it has a virtual microphone", || status(&mut client).info.virtual_mic);
    assert_eq!(modules(), 2);

    // What's left of a copy that crashed is used again.
    copy.child.kill().unwrap();
    copy.child.wait().unwrap();
    assert_eq!(modules(), 2);
    copy.child = Run::new(exe()).arg("--background").spawn().unwrap();
    let mut client = Client::wait(Duration::from_secs(5)).unwrap();
    until("it has one again", || status(&mut client).info.virtual_mic);
    assert_eq!(modules(), 2);

    unsafe { libc::kill(copy.child.id() as i32, libc::SIGTERM) };
    let end = until("it ends", || copy.child.try_wait().unwrap());
    assert!(end.success());
    assert_eq!(modules(), 0);
}

/// A keyboard that isn't there. Linux lets everyone read game controllers, so it's one of those too.
struct Keyboard(File);

impl Keyboard {
    const SHIFT: u16 = 42;
    /// A key that no desktop does anything with.
    const MACRO: u16 = 0x290;

    fn plug_in() -> Self {
        let file = File::options().write(true).open("/dev/uinput").expect("you may make input devices");
        let ask = |request: u64, value: u64| {
            assert!(unsafe { libc::ioctl(file.as_raw_fd(), request as _, value) } >= 0, "{request:x}");
        };
        let set = |what: u64, value: u16| ask(0x4004_5500 | what, value as u64);
        set(100, 1);
        set(100, 3);
        // Space, which says that it's a keyboard, and a controller's first buttons.
        for key in [Self::SHIFT, 57, Self::MACRO, 0x130, 0x131, 0x133, 0x134] {
            set(101, key);
        }
        for axis in [0, 1] {
            let about: [i32; 7] = [axis, 0, -100, 100, 0, 0, 0];
            ask(0x401C_5504, about.as_ptr() as u64);
        }
        let mut about = [0u8; 92];
        about[..8].copy_from_slice(&[3, 0, 0x34, 0x12, 0x78, 0x56, 1, 0]);
        about[8..21].copy_from_slice(b"Eternal Voice");
        ask(0x405C_5503, about.as_ptr() as u64);
        ask(0x5501, 0);
        Self(file)
    }

    fn send(&mut self, changes: &[(u16, bool)]) {
        for &(key, down) in changes {
            for (kind, code, value) in [(1u16, key, down as i32), (0, 0, 0)] {
                let mut event = vec![0u8; size_of::<libc::timeval>()];
                event.extend(kind.to_ne_bytes());
                event.extend(code.to_ne_bytes());
                event.extend(value.to_ne_bytes());
                self.0.write_all(&event).unwrap();
            }
        }
    }
}

#[test]
#[ignore = "starts the real app and makes an input device"]
fn e2e_keys_are_read_directly_where_that_is_allowed() {
    let mut keyboard = Keyboard::plug_in();
    // The system needs a moment to hand it over.
    std::thread::sleep(Duration::from_millis(700));
    let (copy, mut client) = Copy::start("keys");
    assert_eq!(status(&mut client).keys, Keys::Direct);
    let quiet = Settings { out_volume: 0.0, monitor_volume: 0.0, mic_muted: true, ..Default::default() };
    client.tell(Command::Settings(quiet)).unwrap();
    let file = copy.dir.join("tone.wav");
    wav(&file, 48_000, &vec![[0.1; 2]; 480_000]);
    client.tell(Command::Import { board: 1, paths: vec![file] }).unwrap();
    let mut sound = until("the sound is in", || client.ask(&Request::default()).unwrap().config?.boards[0].sounds.pop());
    sound.mode = Mode::Hold;
    client.tell(Command::EditSound(sound.clone())).unwrap();

    let (shift, key) = (Keyboard::SHIFT, Keyboard::MACRO);
    client.tell(Command::Learn(BindTarget::Sound(sound.id))).unwrap();
    keyboard.send(&[(shift, true), (key, true), (key, false), (shift, false)]);
    until("it learns the key", || status(&mut client).learning.is_none().then_some(()));
    let bind = client.ask(&Request::default()).unwrap().config.unwrap().boards[0].sounds[0].bind.unwrap();
    assert_eq!((bind.mods, bind.key), (crate::keys::SHIFT, 0xD290));

    let playing = |client: &mut Client| !status(client).playing.is_empty();
    // Without Shift, nothing happens.
    keyboard.send(&[(key, true), (key, false)]);
    std::thread::sleep(Duration::from_millis(100));
    assert!(!playing(&mut client));
    keyboard.send(&[(shift, true), (key, true), (shift, false)]);
    until("it plays", || playing(&mut client).then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    assert!(playing(&mut client), "for as long as the key is down");
    keyboard.send(&[(key, false)]);
    until("it stops", || (!playing(&mut client)).then_some(()));

    // Plugged out while a key is down, and in again.
    keyboard.send(&[(shift, true), (key, true)]);
    until("it plays once more", || playing(&mut client).then_some(()));
    drop(keyboard);
    until("it stops with the keyboard", || (!playing(&mut client)).then_some(()));
    std::thread::sleep(Duration::from_millis(200));
    let mut keyboard = Keyboard::plug_in();
    std::thread::sleep(Duration::from_millis(700));
    keyboard.send(&[(shift, true), (key, true)]);
    until("it plays again", || playing(&mut client).then_some(()));
    keyboard.send(&[(key, false), (shift, false)]);
    until("it stops again", || (!playing(&mut client)).then_some(()));
}
