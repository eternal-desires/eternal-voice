//! Lets the window hear the key for a new keybind, for when the background app can't.

use crate::keys::{ALT, Bind, CTRL, SHIFT, linux::named};
use eframe::egui::{Event, Key};

/// The shortcut in this event, if it's one.
pub fn pressed(event: &Event) -> Option<Bind> {
    let Event::Key { key, pressed: true, repeat: false, modifiers, .. } = event else { return None };
    let name = match key {
        Key::Escape => "Esc",
        Key::PageUp => "Page up",
        Key::PageDown => "Page down",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Minus => "-",
        Key::Equals | Key::Plus => "=",
        Key::Semicolon | Key::Colon => ";",
        Key::Slash | Key::Questionmark => "/",
        Key::Backslash | Key::Pipe => "\\",
        Key::OpenBracket | Key::OpenCurlyBracket => "[",
        Key::CloseBracket | Key::CloseCurlyBracket => "]",
        Key::Backtick => "`",
        Key::Quote => "'",
        Key::Exclamationmark => "1",
        Key::IntlBackslash => "<",
        Key::CapsLock => "Caps lock",
        Key::NumLock => "Num lock",
        Key::ScrollLock => "Scroll lock",
        Key::PrintScreen => "Print screen",
        Key::MediaPlayPause => "Play/Pause",
        Key::MediaTrackNext => "Next track",
        Key::MediaTrackPrevious => "Previous track",
        Key::MediaStop => "Stop",
        Key::AudioVolumeMute => "Mute",
        Key::AudioVolumeDown => "Volume down",
        Key::AudioVolumeUp => "Volume up",
        Key::BrowserHome => "Browser",
        Key::LaunchMail => "Mail",
        other => other.name(),
    };
    let held = [(modifiers.ctrl, CTRL), (modifiers.shift, SHIFT), (modifiers.alt, ALT)];
    let mods = held.iter().filter(|(down, _)| *down).fold(0, |all, (_, bit)| all | bit);
    Some(Bind { mods, key: named(name)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    #[test]
    fn nearly_every_key_can_be_learned() {
        let press = |key| {
            let modifiers = Modifiers { ctrl: true, ..Modifiers::NONE };
            pressed(&Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers })
        };
        assert_eq!(press(Key::F5), Some(Bind { mods: CTRL, key: 0x3F }));
        // All keys that send text or have a fixed place on a PC keyboard, up to F24.
        let learned = Key::ALL.iter().filter(|k| press(**k).is_some()).count();
        assert!(learned > 100, "only {learned}");
        for key in [Key::A, Key::Num0, Key::Space, Key::Enter, Key::Tab, Key::Quote, Key::ArrowUp, Key::End, Key::F24] {
            assert!(press(key).is_some(), "{}", key.name());
        }
        // Holding Shift down isn't a shortcut yet.
        assert_eq!(press(Key::ShiftLeft), None);
    }
}
