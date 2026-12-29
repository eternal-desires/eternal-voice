//! Lists the programs that are open, so that the user can choose one for a profile.

use crate::audio::sessions::process_path;
use std::path::Path;
use windows::Win32::Foundation::{HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// What it calls itself, such as "Discord".
    pub name: String,
    /// "Discord.exe"
    pub file: String,
}

/// Parts of Windows that are always open, or that hold other apps' windows.
const NOT_PROGRAMS: &[&str] = &["explorer.exe", "applicationframehost.exe", "textinputhost.exe"];

impl Program {
    pub fn at(path: &Path) -> Option<Self> {
        let file = path.file_name()?.to_string_lossy().into_owned();
        let name = description(path).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into());
        Some(Self { name, file })
    }
}

/// Every program with a window on the screen or in the taskbar, by name.
pub fn open() -> Vec<Program> {
    let mut pids: Vec<u32> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut pids as isize));
    }
    pids.sort();
    pids.dedup();
    let others = pids.into_iter().filter(|&pid| pid != std::process::id());
    let mut paths: Vec<_> = others.filter_map(process_path).collect();
    // Looking up a name reads the file, so do it once for a program with several processes.
    paths.sort();
    paths.dedup();
    let mut all: Vec<Program> = paths.iter().filter_map(|p| Program::at(p)).collect();
    all.retain(|p| !NOT_PROGRAMS.contains(&p.file.to_lowercase().as_str()));
    all.sort_by_key(|p| (p.name.to_lowercase(), p.file.to_lowercase()));
    all.dedup_by_key(|p| p.file.to_lowercase());
    all
}

unsafe extern "system" fn each(hwnd: HWND, pids: LPARAM) -> BOOL {
    unsafe {
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        // Windows keeps the windows of sleeping Store apps around, visible by name only.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        if IsWindowVisible(hwnd).as_bool() && !owned && !tool && cloaked == 0 && GetWindowTextLengthW(hwnd) > 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            (*(pids.0 as *mut Vec<u32>)).push(pid);
        }
    }
    TRUE
}

/// The name that Task Manager shows for a program.
fn description(path: &Path) -> Option<String> {
    let path = HSTRING::from(path.as_os_str());
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        let found = VerQueryValueW(data.as_ptr().cast(), w!(r"\VarFileInfo\Translation"), &mut at, &mut len);
        if !found.as_bool() || len < 4 {
            return None;
        }
        let [language, page] = std::ptr::read_unaligned(at as *const [u16; 2]);
        let key = HSTRING::from(format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"));
        if !VerQueryValueW(data.as_ptr().cast(), &key, &mut at, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(at as *const u16, len as usize));
        let text = text.split('\0').next().unwrap_or_default().trim();
        (!text.is_empty()).then(|| text.chars().take(60).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_programs_the_way_windows_does() {
        let windows = std::env::var("SystemRoot").unwrap();
        let p = Program::at(&Path::new(&windows).join("explorer.exe")).unwrap();
        assert_eq!((p.name.as_str(), p.file.as_str()), ("Windows Explorer", "explorer.exe"));
        // One without a description goes by its file name.
        let p = Program::at(Path::new(r"C:\Games\Beat Thing.exe")).unwrap();
        assert_eq!((p.name.as_str(), p.file.as_str()), ("Beat Thing", "Beat Thing.exe"));
    }

    #[test]
    fn lists_each_open_program_once() {
        let all = open();
        let mut files: Vec<String> = all.iter().map(|p| p.file.to_lowercase()).collect();
        files.sort();
        let count = files.len();
        files.dedup();
        assert_eq!(files.len(), count);
        assert!(!files.contains(&"explorer.exe".to_string()));
    }
}
