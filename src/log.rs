//! A small log file, so that problems at startup leave a trace.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();

pub fn open(path: PathBuf) {
    // Start over once it passes 256 KB.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 << 10) {
        let _ = std::fs::remove_file(&path);
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
    let _ = FILE.set(file.map(Mutex::new));
    std::panic::set_hook(Box::new(|info| write(format_args!("crashed: {info}"))));
}

pub fn write(args: std::fmt::Arguments) {
    if let Some(Some(file)) = FILE.get()
        && let Ok(mut file) = file.lock()
    {
        let _ = writeln!(file, "{}  {args}", now());
    }
}

#[cfg(windows)]
fn now() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

#[cfg(target_os = "linux")]
fn now() -> String {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let t = unsafe {
        let mut t = std::mem::zeroed();
        libc::localtime_r(&(since.as_secs() as libc::time_t), &mut t);
        t
    };
    format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec, since.subsec_millis()
    )
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(format_args!($($t)*)) };
}
