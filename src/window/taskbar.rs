//! Makes the taskbar show the icon that the user chose.
//!
//! Windows recognises a window by its exe. If the Start menu has a shortcut to that exe, the taskbar
//! shows the shortcut's icon, whatever icon the window has. A window with an identity of its own
//! belongs to no shortcut, so it keeps its own icon.
//!
//! The taskbar looks at the icon once for each identity, and never again while the button is there.
//! That's why every style of the icon comes with its own.

use std::path::Path;
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, Result};

/// Gives the window the identity that belongs to this style of the icon. The window has to have the
/// icon already, because this is when the taskbar looks at it.
pub fn identify(window: HWND, style: usize) -> Result<()> {
    let exe = std::env::current_exe().unwrap_or_default();
    let roaming = std::env::var_os("APPDATA").unwrap_or_default();
    let pins = Path::new(&roaming).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let style = style % crate::icon::STYLES.len();
    let id = match pinned(&pins, &exe) {
        // With any other identity, the window would get a second button next to the pin.
        Some(id) if id.is_empty() => return Ok(()),
        Some(id) => id,
        None => format!("EternalDesires.EternalVoice{}.{style}", crate::instance()),
    };
    let icon = format!("{},-{}", exe.display(), crate::icon::RESOURCE + style);
    unsafe {
        // Dialogs go under the same button.
        SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(&id))?;
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window)?;
        let set = |key: PROPERTYKEY, text: &str| store.SetValue(&key, &PROPVARIANT::from(text));
        // This process is only the window, so a pin has to start the exe the way the shortcut does.
        set(PKEY_AppUserModel_RelaunchCommand, &format!("\"{}\"", exe.display()))?;
        set(PKEY_AppUserModel_RelaunchDisplayNameResource, "Eternal Voice")?;
        set(PKEY_AppUserModel_RelaunchIconResource, &icon)?;
        // Windows reads the others once this one is there.
        set(PKEY_AppUserModel_ID, &id)?;
        store.Commit()
    }
}

/// Takes it back. Windows asks for that before a window closes.
pub fn forget(window: HWND) -> Result<()> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window)?;
        for key in [
            PKEY_AppUserModel_RelaunchCommand,
            PKEY_AppUserModel_RelaunchDisplayNameResource,
            PKEY_AppUserModel_RelaunchIconResource,
            PKEY_AppUserModel_ID,
        ] {
            store.SetValue(&key, &PROPVARIANT::default())?;
        }
        store.Commit()
    }
}

/// The identity of the exe's pin on the taskbar, if it has one. A pin made from the window has the
/// window's identity, and one made from the Start menu has none.
fn pinned(pins: &Path, exe: &Path) -> Option<String> {
    let pins = std::fs::read_dir(pins).ok()?;
    pins.flatten().find_map(|pin| identity(&pin.path(), exe).ok()?)
}

/// The identity in a shortcut, if it leads to the exe.
fn identity(shortcut: &Path, exe: &Path) -> Result<Option<String>> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        link.cast::<IPersistFile>()?.Load(&HSTRING::from(shortcut), STGM_READ)?;
        let mut path = [0u16; 1024];
        link.GetPath(&mut path, std::ptr::null_mut(), 0)?;
        let path = String::from_utf16_lossy(path.split(|&c| c == 0).next().unwrap_or_default());
        if !path.eq_ignore_ascii_case(&exe.to_string_lossy()) {
            return Ok(None);
        }
        let id = link.cast::<IPropertyStore>()?.GetValue(&PKEY_AppUserModel_ID)?;
        Ok(Some(if id.is_empty() { String::new() } else { id.to_string() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_pin_that_leads_to_the_exe() {
        crate::audio::devices::init_com();
        let pins = std::env::temp_dir().join(format!("eternal-voice-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pins);
        assert_eq!(pinned(&pins, Path::new("")), None, "there's no such folder");
        std::fs::create_dir_all(&pins).unwrap();
        let me = std::env::current_exe().unwrap();
        let other = me.with_file_name("other.exe");
        let pin = |identity: Option<&str>| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).unwrap();
            link.SetPath(&HSTRING::from(me.as_path())).unwrap();
            if let Some(id) = identity {
                let store: IPropertyStore = link.cast().unwrap();
                store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(id)).unwrap();
                store.Commit().unwrap();
            }
            let file = HSTRING::from(pins.join("Eternal Voice.lnk").as_path());
            link.cast::<IPersistFile>().unwrap().Save(&file, true).unwrap();
        };
        std::fs::write(pins.join("broken.lnk"), "not a shortcut").unwrap();
        assert_eq!(pinned(&pins, &me), None);
        pin(None);
        assert_eq!((pinned(&pins, &me).as_deref(), pinned(&pins, &other)), (Some(""), None));
        pin(Some("EternalDesires.EternalVoice.9"));
        assert_eq!(pinned(&pins, &me).as_deref(), Some("EternalDesires.EternalVoice.9"));
        std::fs::remove_dir_all(&pins).unwrap();
    }
}
