//! A small log file, so that problems at startup leave a trace.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows::Win32::System::SystemInformation::GetLocalTime;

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
        let t = unsafe { GetLocalTime() };
        let _ = writeln!(
            file,
            "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}  {args}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        );
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(format_args!($($t)*)) };
}
