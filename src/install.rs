//! Puts Eternal Voice among the user's programs, or takes it away again. Neither needs an
//! administrator.

use crate::ipc::{Client, Server};
use crate::model::Command;
use crate::{autostart, cable, instance, update};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, IPersistFile};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, Result, w};

fn name() -> String {
    format!("Eternal Voice{}", instance())
}

pub fn folder() -> PathBuf {
    var("LOCALAPPDATA").join("Programs").join(name())
}

/// Where the installed copy is, if there is one.
pub fn exe() -> PathBuf {
    folder().join("EternalVoice.exe")
}

/// Whether this copy is the installed one.
pub fn is_installed() -> bool {
    let me = std::env::current_exe().unwrap_or_default();
    me.to_string_lossy().eq_ignore_ascii_case(&exe().to_string_lossy())
}

fn shortcut() -> PathBuf {
    let menu = r"Microsoft\Windows\Start Menu\Programs";
    var("APPDATA").join(menu).join(format!("{}.lnk", name()))
}

/// Where Windows' list of installed apps looks.
fn listing() -> HSTRING {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}", name()).into()
}

fn var(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_default().into()
}

/// Installs this copy, or updates the one that's there, and opens it. Also offers to install a
/// virtual microphone if there isn't one.
pub fn install() -> io::Result<()> {
    let me = std::env::current_exe()?;
    let exe = exe();
    quit_running()?;
    if me != exe {
        std::fs::create_dir_all(folder())?;
        patiently(|| std::fs::copy(&me, &exe))?;
    }
    add_shortcut(&exe)?;
    add_listing(&exe)?;
    autostart::set(&exe, true)?;
    // Keybinds already work while the user reads about the virtual microphone.
    std::process::Command::new(&exe).arg("--background").spawn()?;
    cable::offer(false);
    std::process::Command::new(&exe).spawn()?;
    Ok(())
}

/// Brings what Windows knows about the app up to date after an update.
pub fn refresh() -> Result<()> {
    if shortcut().exists() {
        add_shortcut(&exe())?;
    }
    add_listing(&exe())
}

/// Removes everything but the user's sounds and settings.
pub fn uninstall() -> io::Result<()> {
    quit_running()?;
    autostart::set(Path::new(""), false)?;
    let _ = std::fs::remove_file(shortcut());
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &listing()) };
    let folder = folder();
    if std::env::current_exe()?.starts_with(&folder) {
        // A running program can't delete itself, so leave that to someone who waits a moment.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd.exe")
            .raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", folder.display()))
            .current_dir(var("SystemRoot"))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
    } else if folder.exists() {
        patiently(|| std::fs::remove_dir_all(&folder))?;
    }
    Ok(())
}

pub fn quit_running() -> io::Result<()> {
    let Some(mut client) = Client::connect() else { return Ok(()) };
    let _ = client.tell(Command::Quit);
    drop(client);
    let start = Instant::now();
    while Server::claim().is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            return Err(io::Error::other("The copy that's running won't quit."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The old exe stays locked for a moment after it quits.
fn patiently<T>(work: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match work() {
            Err(_) if start.elapsed() < Duration::from_secs(5) => std::thread::sleep(Duration::from_millis(100)),
            result => return result,
        }
    }
}

fn add_shortcut(exe: &Path) -> Result<()> {
    crate::audio::devices::init_com();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetDescription(w!("A soundboard that plays into your microphone"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut().as_path()), true)
    }
}

fn add_listing(exe: &Path) -> Result<()> {
    let key = listing();
    let set = |name: &str, kind: REG_VALUE_TYPE, data: &[u8]| unsafe {
        let data = (Some(data.as_ptr().cast()), data.len() as u32);
        RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), kind.0, data.0, data.1).ok()
    };
    let text = |name: &str, value: &str| {
        let wide: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        set(name, REG_SZ, &wide)
    };
    let number = |name: &str, value: u32| set(name, REG_DWORD, &value.to_le_bytes());
    let size = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    text("DisplayName", &name())?;
    text("DisplayVersion", update::VERSION)?;
    text("DisplayIcon", &exe.display().to_string())?;
    text("InstallLocation", &folder().display().to_string())?;
    text("UninstallString", &format!("\"{}\" uninstall", exe.display()))?;
    number("EstimatedSize", size)?;
    number("NoModify", 1)?;
    number("NoRepair", 1)
}
