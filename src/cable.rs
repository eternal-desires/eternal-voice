//! The virtual microphone's driver: VB-CABLE by VB-Audio, which Eternal Voice carries and can
//! install.
//!
//! VB-Audio allows that as long as the package stays unmodified and people can see what it is and
//! where to donate. See vendor/vb-cable/README.md before changing any of the texts here.

use crate::audio::devices::{self, Defaults};
use crate::window::{Dialog, ask, busy, open_url, tell};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

const NAME: &str = "VBCABLE_Driver_Pack46.zip";
const PACKAGE: &[u8] = include_bytes!("../vendor/vb-cable/VBCABLE_Driver_Pack46.zip");
pub const HOME: &str = "https://www.vb-cable.com";

#[derive(Debug, PartialEq)]
enum State {
    Ready,
    /// Its setup has run, but Windows doesn't show the devices yet.
    NeedsRestart,
    Missing,
}

/// Offers to install VB-CABLE unless the PC has a cable already. Voicemod's doesn't count, because
/// it goes away together with Voicemod. Returns once the user is done with it.
/// `asked` means that the user wanted this, so they get an answer in any case.
pub fn offer(asked: bool) {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, AcqRel) {
        return;
    }
    crate::log::open(crate::data_dir().join("eternal-voice.log"));
    devices::init_com();
    match state() {
        State::Missing => install(),
        State::NeedsRestart => offer_restart(),
        State::Ready if asked => tell(
            "VB-CABLE is already installed",
            "If Eternal Voice can't find it, restart the PC, and check that it isn't disabled in Windows' sound settings.",
        ),
        State::Ready => {}
    }
    OPEN.store(false, Release);
}

/// Opens the offer without making the caller wait for the answer.
pub fn offer_in_background() {
    let _ = std::thread::Builder::new().name("cable".into()).spawn(|| offer(true));
}

/// What it means for the user if VB-CABLE doesn't get installed.
fn without() -> &'static str {
    let other = devices::enumerator().and_then(|e| devices::has_any_cable(&e)).unwrap_or(false);
    if other {
        "Eternal Voice keeps using Voicemod's virtual microphone."
    } else {
        "Eternal Voice still plays sounds to you, but other apps can't hear them without a virtual microphone."
    }
}

fn state() -> State {
    if fake().is_some() {
        State::Missing
    } else if devices::enumerator().and_then(|e| devices::has_lasting_cable(&e)).unwrap_or(false) {
        State::Ready
    } else if is_listed() {
        State::NeedsRestart
    } else {
        State::Missing
    }
}

/// Whether Windows' list of installed apps has it.
fn is_listed() -> bool {
    let path = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\VB:VBCABLE {87459874-1236-4469}");
    [KEY_WOW64_64KEY, KEY_WOW64_32KEY].into_iter().any(|view| unsafe {
        let mut key = HKEY::default();
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, None, KEY_READ | view, &mut key).is_ok();
        if found {
            let _ = RegCloseKey(key);
        }
        found
    })
}

fn install() {
    let failed = |e: io::Error| {
        crate::log!("cable: {e}");
        let text = format!("{e}\n\n{} You can also get VB-CABLE from its website.", without());
        let d = Dialog { heading: "VB-CABLE couldn't be installed", text: &text, yes: "Open the website", no: "Close", ..Default::default() };
        if ask(&d) {
            open_url(HOME);
        }
    };
    let package = match Package::unpack() {
        Ok(p) => p,
        Err(e) => return failed(e),
    };
    let readme = package.file("readme.txt");
    let wanted = ask(&Dialog {
        heading: "Install a virtual microphone?",
        text: "Eternal Voice reaches Discord, games and recorders through a virtual microphone. This installs VB-CABLE by VB-Audio.\n\n\
               Windows will ask for your permission, and the PC has to restart afterwards.",
        footer: "VB-CABLE comes from <a href=\"home\">www.vb-cable.com</a>. It is donationware, all participations are welcome. \
                 By installing it, you agree to its <a href=\"licence\">licence</a>.",
        yes: "Install VB-CABLE",
        no: "Skip",
        yes_first: true,
        link: Some(&|which| open_url(if which == "home" { HOME } else { &readme })),
    });
    if !wanted {
        return crate::log!("cable: skipped");
    }
    let work = |owner| package.run(owner);
    let result = busy("Installing VB-CABLE", "This can take a minute.", work);
    // Don't leave the files behind if the PC restarts with the next dialog still open.
    drop(package);
    match result {
        Ok(()) => {
            crate::log!("cable: installed");
            offer_restart();
        }
        Err(e) if e.raw_os_error() == Some(ERROR_CANCELLED.0 as i32) => {
            crate::log!("cable: Windows didn't get permission");
            tell(
                "VB-CABLE wasn't installed",
                &format!("Windows didn't get your permission. {}\n\nTo try again, choose Install VB-CABLE in Eternal Voice's settings.", without()),
            );
        }
        Err(e) => failed(e),
    }
}

fn offer_restart() {
    let now = ask(&Dialog {
        heading: "Restart the PC to finish",
        text: "VB-CABLE is installed, but it needs a restart before it works reliably.\n\n\
               After that, choose \"CABLE Output (VB-Audio Virtual Cable)\" as the microphone in Discord or your game.",
        yes: "Restart now",
        no: "Later",
        ..Default::default()
    });
    if now && fake().is_none() {
        // Without /f, apps with unsaved work can still hold it up.
        let _ = std::process::Command::new(system32("shutdown.exe")).args(["/r", "/t", "0"]).spawn();
    }
}

fn system32(exe: &str) -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join("System32").join(exe)
}

/// The unpacked package. The folder goes away when this does.
struct Package(PathBuf);

impl Package {
    fn unpack() -> io::Result<Self> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let folder = std::env::temp_dir().join(format!("EternalVoice-VB-CABLE-{}-{unique}", std::process::id()));
        // This fails if the folder exists, so nobody can have left other files in it.
        std::fs::create_dir(&folder)?;
        let package = Self(folder);
        std::fs::write(package.0.join(NAME), PACKAGE)?;
        let done = std::process::Command::new(system32("tar.exe"))
            .args(["-xf", NAME])
            .current_dir(&package.0)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !done.success() || !package.setup().exists() {
            return Err(io::Error::other("Its package couldn't be unpacked."));
        }
        Ok(package)
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    fn setup(&self) -> PathBuf {
        self.0.join("VBCABLE_Setup_x64.exe")
    }

    /// Runs VB-Audio's own setup without its window, and checks that it did something.
    fn run(&self, owner: HWND) -> io::Result<()> {
        unsafe {
            // ShellExecute wants this kind of thread.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        if let Some(outcome) = fake() {
            std::thread::sleep(Duration::from_secs(3));
            return match outcome.as_str() {
                "ok" => Ok(()),
                "declined" => Err(io::Error::from_raw_os_error(ERROR_CANCELLED.0 as i32)),
                _ => Err(io::Error::other("Its setup ended without installing anything (code 5).")),
            };
        }
        let defaults = Defaults::read();
        // Windows likes to switch to new devices, and then the whole PC plays into the microphone.
        // That starts while the setup is still running.
        let code = run_as_admin(&self.setup(), w!("-i -h"), owner, || defaults.restore())?;
        crate::log!("cable: the setup ended with code {code}");
        let start = Instant::now();
        while state() != State::Ready && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(250));
        }
        for _ in 0..6 {
            defaults.restore();
            std::thread::sleep(Duration::from_millis(500));
        }
        match state() {
            State::Missing => Err(io::Error::other(format!("Its setup ended without installing anything (code {code})."))),
            _ => Ok(()),
        }
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Asks Windows for permission, runs the program and waits for it. Calls `meanwhile` a few times a
/// second. Returns the program's exit code.
fn run_as_admin(exe: &std::path::Path, args: PCWSTR, owner: HWND, meanwhile: impl Fn()) -> io::Result<u32> {
    const PATIENCE: Duration = Duration::from_secs(300);
    let file = HSTRING::from(exe);
    let folder = HSTRING::from(exe.parent().unwrap_or(exe));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: args,
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))?;
        let start = Instant::now();
        let mut done = false;
        while !done && start.elapsed() < PATIENCE {
            done = WaitForSingleObject(info.hProcess, 250) == WAIT_OBJECT_0;
            meanwhile();
        }
        let mut code = 0;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if done { Ok(code) } else { Err(io::Error::other("Its setup is taking too long.")) }
    }
}

/// Stands in for the real setup in scripted tests, so they can't touch any drivers.
fn fake() -> Option<String> {
    if cfg!(feature = "drive") { std::env::var("ETERNAL_VOICE_FAKE_CABLE").ok() } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_unpacks_and_cleans_up() {
        let package = Package::unpack().unwrap();
        let folder = package.0.clone();
        for name in ["VBCABLE_Setup_x64.exe", "vbMmeCable64_win10.inf", "vbaudio_cable64_win10.sys", "readme.txt"] {
            assert!(folder.join(name).exists(), "{name} is missing");
        }
        drop(package);
        assert!(!folder.exists());
    }
}
