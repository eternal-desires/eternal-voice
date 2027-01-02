//! Keyboard shortcuts: what they are, what they're called, and when one has been pressed.

#[cfg(target_os = "linux")]
#[path = "linux/keys.rs"]
pub mod linux;

use serde::{Deserialize, Serialize};

pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;
pub const WIN: u8 = 8;

/// Keys are identified by where they sit on the keyboard, not by what they type. That way the
/// number pad stays the number pad, whatever Num Lock or the language setting says.
/// The high byte holds the prefix that some keys send; mouse buttons use 0xF0.
/// These are the numbers that Windows uses. Linux has its own, which are turned into these, so that
/// the settings mean the same on both.
pub type Key = u16;

pub const MOUSE_MIDDLE: Key = 0xF003;
pub const MOUSE_4: Key = 0xF004;
pub const MOUSE_5: Key = 0xF005;
pub const ESCAPE: Key = 0x01;
pub const PAUSE: Key = 0xE11D;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Bind {
    pub mods: u8,
    pub key: Key,
}

#[cfg(windows)]
pub fn is_mouse(key: Key) -> bool {
    key >> 8 == 0xF0
}

pub fn modifier(key: Key) -> Option<u8> {
    match key {
        0x1D | 0xE01D => Some(CTRL),
        0x2A | 0x36 => Some(SHIFT),
        0x38 | 0xE038 => Some(ALT),
        0xE05B | 0xE05C => Some(WIN),
        _ => None,
    }
}

impl Bind {
    /// The parts of the shortcut as printed on the keys, e.g. ["Ctrl", "Num 1"].
    pub fn parts(self) -> Vec<String> {
        let mut parts = Vec::new();
        const WIN_KEY: &str = if cfg!(windows) { "Win" } else { "Super" };
        for (bit, name) in [(CTRL, "Ctrl"), (SHIFT, "Shift"), (ALT, "Alt"), (WIN, WIN_KEY)] {
            if self.mods & bit != 0 {
                parts.push(name.to_string());
            }
        }
        parts.push(key_name(self.key));
        parts
    }
}

impl std::fmt::Display for Bind {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.parts().join(" + "))
    }
}

fn key_name(key: Key) -> String {
    match key {
        MOUSE_MIDDLE => return "Middle click".into(),
        MOUSE_4 => return "Mouse 4".into(),
        MOUSE_5 => return "Mouse 5".into(),
        PAUSE => return "Pause".into(),
        _ => {}
    }
    printed(key).unwrap_or_else(|| format!("Key {key:X}"))
}

#[cfg(target_os = "linux")]
fn printed(key: Key) -> Option<String> {
    linux::name(key).map(Into::into)
}

/// What Windows calls the key.
#[cfg(windows)]
fn printed(key: Key) -> Option<String> {
    let extended = (key >> 8 == 0xE0) as i32;
    let mut buf = [0u16; 64];
    let n = unsafe {
        windows::Win32::UI::Input::KeyboardAndMouse::GetKeyNameTextW(
            ((key & 0xFF) as i32) << 16 | extended << 24,
            &mut buf,
        )
    };
    let name = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    if name.is_empty() {
        return None;
    }
    // Windows shouts some names ("NUM LOCK", "BACKSPACE"). Keep letters and F-keys as they are.
    if name.len() > 3 && name.chars().all(|c| !c.is_lowercase()) {
        let mut chars = name.chars();
        let first = chars.next().unwrap_or_default();
        return Some(first.to_string() + &chars.as_str().to_lowercase());
    }
    Some(name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    /// A key that isn't a modifier went down, along with the modifiers held at the time.
    Down(Bind),
    Up(Key),
}

/// Turns the raw stream of key messages into presses, ignoring auto-repeat.
#[derive(Default)]
pub struct Tracker {
    down: Vec<(Key, u64)>,
}

/// Windows repeats a held key after at most a second. If it says "down" again later than that,
/// then the "up" got lost, for example to the lock screen.
const REPEAT: u64 = 1200;

impl Tracker {
    /// `really_down` asks the system about a modifier, to catch one whose release was never seen.
    pub fn event(
        &mut self,
        key: Key,
        up: bool,
        now: u64,
        really_down: impl Fn(u8) -> bool,
    ) -> Option<KeyEvent> {
        let held = self.down.iter().position(|(k, _)| *k == key);
        if up {
            if let Some(i) = held {
                self.down.swap_remove(i);
            }
            return modifier(key).is_none().then_some(KeyEvent::Up(key));
        }
        let repeat = match held {
            Some(i) => {
                let last = std::mem::replace(&mut self.down[i].1, now);
                now.saturating_sub(last) < REPEAT
            }
            None => {
                self.down.push((key, now));
                false
            }
        };
        if repeat || modifier(key).is_some() {
            return None;
        }
        self.down.retain(|(k, _)| modifier(*k).is_none_or(&really_down));
        let mods = self.down.iter().filter_map(|(k, _)| modifier(*k)).fold(0, |a, m| a | m);
        Some(KeyEvent::Down(Bind { mods, key }))
    }
}

/// Which shortcuts a press sets off. Extra modifiers are fine, so that sounds still play while
/// Shift is held to sprint, but the closest match wins: Ctrl+1 doesn't also play 1.
pub fn matches<T: Copy>(binds: &[(Bind, T)], pressed: Bind) -> Vec<T> {
    let fits = |b: &Bind| b.key == pressed.key && b.mods & !pressed.mods == 0;
    let best = binds.iter().filter(|(b, _)| fits(b)).map(|(b, _)| b.mods.count_ones()).max();
    binds
        .iter()
        .filter(|(b, _)| fits(b) && Some(b.mods.count_ones()) == best)
        .map(|(_, t)| *t)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NUM1: Key = 0x4F;
    const LCTRL: Key = 0x1D;
    const LSHIFT: Key = 0x2A;

    #[test]
    fn holding_a_key_counts_once() {
        let mut t = Tracker::default();
        let bind = Bind { mods: 0, key: NUM1 };
        assert_eq!(t.event(NUM1, false, 0, |_| true), Some(KeyEvent::Down(bind)));
        for i in 1..50 {
            assert_eq!(t.event(NUM1, false, 500 + i * 30, |_| true), None);
        }
        assert_eq!(t.event(NUM1, true, 2100, |_| true), Some(KeyEvent::Up(NUM1)));
        assert_eq!(t.event(NUM1, false, 2200, |_| true), Some(KeyEvent::Down(bind)));
    }

    #[test]
    fn recovers_when_a_release_is_lost() {
        let mut t = Tracker::default();
        t.event(LCTRL, false, 0, |_| true);
        t.event(NUM1, false, 10, |_| true);
        // The lock screen swallowed both releases.
        let next = t.event(NUM1, false, 60_000, |_| false);
        assert_eq!(next, Some(KeyEvent::Down(Bind { mods: 0, key: NUM1 })));
    }

    #[test]
    fn modifiers_combine() {
        let mut t = Tracker::default();
        assert_eq!(t.event(LCTRL, false, 0, |_| true), None);
        assert_eq!(t.event(LSHIFT, false, 5, |_| true), None);
        let want = Bind { mods: CTRL | SHIFT, key: NUM1 };
        assert_eq!(t.event(NUM1, false, 9, |_| true), Some(KeyEvent::Down(want)));
    }

    #[test]
    fn closest_shortcut_wins() {
        let binds = [
            (Bind { mods: 0, key: NUM1 }, "plain"),
            (Bind { mods: CTRL, key: NUM1 }, "ctrl"),
            (Bind { mods: 0, key: NUM1 }, "plain too"),
        ];
        let press = |mods| matches(&binds, Bind { mods, key: NUM1 });
        assert_eq!(press(0), ["plain", "plain too"]);
        assert_eq!(press(CTRL), ["ctrl"]);
        // Sprinting with Shift shouldn't block a sound.
        assert_eq!(press(SHIFT), ["plain", "plain too"]);
        assert!(matches(&binds, Bind { mods: 0, key: 0x50 }).is_empty());
    }

    #[test]
    fn names_are_readable() {
        assert_eq!(Bind { mods: CTRL | ALT, key: 0x3B }.to_string(), "Ctrl + Alt + F1");
        assert_eq!(Bind { mods: 0, key: MOUSE_4 }.to_string(), "Mouse 4");
    }
}
