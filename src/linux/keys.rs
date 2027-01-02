//! What Linux calls each key: the number it sends, and the name that shortcuts are written with.

use super::{ALT, Bind, CTRL, Key, MOUSE_4, MOUSE_5, MOUSE_MIDDLE, PAUSE, SHIFT, WIN};

struct Known {
    /// The number from linux/input-event-codes.h.
    code: u16,
    key: Key,
    name: &'static str,
    /// What the keyboard's layout calls it, as in xkbcommon-keysyms.h. Empty for modifiers, which
    /// can't be a shortcut on their own.
    symbol: &'static str,
}

const fn known(code: u16, key: Key, name: &'static str, symbol: &'static str) -> Known {
    Known { code, key, name, symbol }
}

/// A key whose number is the same on Windows, as all of the original PC keyboard's are.
const fn same(code: u16, name: &'static str, symbol: &'static str) -> Known {
    known(code, code, name, symbol)
}

const KEYS: &[Known] = &[
    same(1, "Esc", "Escape"),
    same(2, "1", "1"),
    same(3, "2", "2"),
    same(4, "3", "3"),
    same(5, "4", "4"),
    same(6, "5", "5"),
    same(7, "6", "6"),
    same(8, "7", "7"),
    same(9, "8", "8"),
    same(10, "9", "9"),
    same(11, "0", "0"),
    same(12, "-", "minus"),
    same(13, "=", "equal"),
    same(14, "Backspace", "BackSpace"),
    same(15, "Tab", "Tab"),
    same(16, "Q", "q"),
    same(17, "W", "w"),
    same(18, "E", "e"),
    same(19, "R", "r"),
    same(20, "T", "t"),
    same(21, "Y", "y"),
    same(22, "U", "u"),
    same(23, "I", "i"),
    same(24, "O", "o"),
    same(25, "P", "p"),
    same(26, "[", "bracketleft"),
    same(27, "]", "bracketright"),
    same(28, "Enter", "Return"),
    same(29, "Ctrl", ""),
    same(30, "A", "a"),
    same(31, "S", "s"),
    same(32, "D", "d"),
    same(33, "F", "f"),
    same(34, "G", "g"),
    same(35, "H", "h"),
    same(36, "J", "j"),
    same(37, "K", "k"),
    same(38, "L", "l"),
    same(39, ";", "semicolon"),
    same(40, "'", "apostrophe"),
    same(41, "`", "grave"),
    same(42, "Shift", ""),
    same(43, "\\", "backslash"),
    same(44, "Z", "z"),
    same(45, "X", "x"),
    same(46, "C", "c"),
    same(47, "V", "v"),
    same(48, "B", "b"),
    same(49, "N", "n"),
    same(50, "M", "m"),
    same(51, ",", "comma"),
    same(52, ".", "period"),
    same(53, "/", "slash"),
    same(54, "Right Shift", ""),
    same(55, "Num *", "KP_Multiply"),
    same(56, "Alt", ""),
    same(57, "Space", "space"),
    same(58, "Caps lock", "Caps_Lock"),
    same(59, "F1", "F1"),
    same(60, "F2", "F2"),
    same(61, "F3", "F3"),
    same(62, "F4", "F4"),
    same(63, "F5", "F5"),
    same(64, "F6", "F6"),
    same(65, "F7", "F7"),
    same(66, "F8", "F8"),
    same(67, "F9", "F9"),
    same(68, "F10", "F10"),
    same(69, "Num lock", "Num_Lock"),
    same(70, "Scroll lock", "Scroll_Lock"),
    same(71, "Num 7", "KP_7"),
    same(72, "Num 8", "KP_8"),
    same(73, "Num 9", "KP_9"),
    same(74, "Num -", "KP_Subtract"),
    same(75, "Num 4", "KP_4"),
    same(76, "Num 5", "KP_5"),
    same(77, "Num 6", "KP_6"),
    same(78, "Num +", "KP_Add"),
    same(79, "Num 1", "KP_1"),
    same(80, "Num 2", "KP_2"),
    same(81, "Num 3", "KP_3"),
    same(82, "Num 0", "KP_0"),
    same(83, "Num .", "KP_Decimal"),
    same(86, "<", "less"),
    same(87, "F11", "F11"),
    same(88, "F12", "F12"),
    // Keys that came later. On Windows, most of them have a prefix.
    known(89, 0x73, "Ro", "kana_RO"),
    known(92, 0x79, "Convert", "Henkan_Mode"),
    known(93, 0x70, "Kana", "Hiragana_Katakana"),
    known(94, 0x7B, "Non-convert", "Muhenkan"),
    known(96, 0xE01C, "Num Enter", "KP_Enter"),
    known(97, 0xE01D, "Right Ctrl", ""),
    known(98, 0xE035, "Num /", "KP_Divide"),
    known(99, 0xE037, "Print screen", "Print"),
    known(100, 0xE038, "Right Alt", ""),
    known(102, 0xE047, "Home", "Home"),
    known(103, 0xE048, "Up", "Up"),
    known(104, 0xE049, "Page up", "Page_Up"),
    known(105, 0xE04B, "Left", "Left"),
    known(106, 0xE04D, "Right", "Right"),
    known(107, 0xE04F, "End", "End"),
    known(108, 0xE050, "Down", "Down"),
    known(109, 0xE051, "Page down", "Page_Down"),
    known(110, 0xE052, "Insert", "Insert"),
    known(111, 0xE053, "Delete", "Delete"),
    known(113, 0xE020, "Mute", "XF86AudioMute"),
    known(114, 0xE02E, "Volume down", "XF86AudioLowerVolume"),
    known(115, 0xE030, "Volume up", "XF86AudioRaiseVolume"),
    known(117, 0x59, "Num =", "KP_Equal"),
    known(119, PAUSE, "Pause", "Pause"),
    known(121, 0x7E, "Num ,", "KP_Separator"),
    known(124, 0x7D, "Yen", "yen"),
    known(125, 0xE05B, "Super", ""),
    known(126, 0xE05C, "Right Super", ""),
    known(127, 0xE05D, "Menu", "Menu"),
    known(140, 0xE021, "Calculator", "XF86Calculator"),
    known(155, 0xE06C, "Mail", "XF86Mail"),
    known(163, 0xE019, "Next track", "XF86AudioNext"),
    known(164, 0xE022, "Play/Pause", "XF86AudioPlay"),
    known(165, 0xE010, "Previous track", "XF86AudioPrev"),
    known(166, 0xE024, "Stop", "XF86AudioStop"),
    known(172, 0xE032, "Browser", "XF86HomePage"),
    known(183, 0x64, "F13", "F13"),
    known(184, 0x65, "F14", "F14"),
    known(185, 0x66, "F15", "F15"),
    known(186, 0x67, "F16", "F16"),
    known(187, 0x68, "F17", "F17"),
    known(188, 0x69, "F18", "F18"),
    known(189, 0x6A, "F19", "F19"),
    known(190, 0x6B, "F20", "F20"),
    known(191, 0x6C, "F21", "F21"),
    known(192, 0x6D, "F22", "F22"),
    known(193, 0x6E, "F23", "F23"),
    known(194, 0x76, "F24", "F24"),
];

/// Where keys go that Windows has no number for, such as a keyboard's macro keys.
const OTHER: Key = 0xD000;

/// Turns the number that the kernel sends into the app's own. Buttons of game controllers, pens and
/// touchpads aren't keys, and neither are the mouse's two main buttons.
pub fn from_code(code: u16) -> Option<Key> {
    match code {
        0 => None,
        0x112 => Some(MOUSE_MIDDLE),
        0x113 => Some(MOUSE_4),
        0x114 => Some(MOUSE_5),
        0x100..=0x15F | 0x220..=0x223 | 0x2C0.. => None,
        _ => Some(KEYS.iter().find(|k| k.code == code).map_or(OTHER | code, |k| k.key)),
    }
}

/// What's printed on it, on a US keyboard.
pub fn name(key: Key) -> Option<&'static str> {
    KEYS.iter().find(|k| k.key == key).map(|k| k.name)
}

/// The key with this name.
pub fn named(name: &str) -> Option<Key> {
    KEYS.iter().find(|k| k.name == name).map(|k| k.key)
}

/// Writes a shortcut the way desktops want it, such as "CTRL+SHIFT+KP_1". Mouse buttons and unknown
/// keys have no such name.
pub fn trigger(bind: Bind) -> Option<String> {
    let symbol = KEYS.iter().find(|k| k.key == bind.key && !k.symbol.is_empty())?.symbol;
    let mut text = String::new();
    for (bit, name) in [(CTRL, "CTRL+"), (SHIFT, "SHIFT+"), (ALT, "ALT+"), (WIN, "LOGO+")] {
        if bind.mods & bit != 0 {
            text += name;
        }
    }
    Some(text + symbol)
}

/// Whether this is a key that people write with, without anything that makes it a shortcut.
pub fn is_for_typing(bind: Bind) -> bool {
    let arrows = [0xE048, 0xE04B, 0xE04D, 0xE050];
    let writes = matches!(bind.key, 0x02..=0x39 | 0x47..=0x53 | 0x56 | 0xE01C | 0xE035 | 0xE053);
    bind.mods & (CTRL | ALT | WIN) == 0 && (writes || arrows.contains(&bind.key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::modifier;

    #[test]
    fn every_key_is_listed_once() {
        for (i, a) in KEYS.iter().enumerate() {
            for b in &KEYS[i + 1..] {
                assert!(a.code != b.code && a.key != b.key && a.name != b.name, "{} and {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn modifiers_are_the_same_keys_everywhere() {
        for (m, codes) in [(CTRL, [29, 97]), (SHIFT, [42, 54]), (ALT, [56, 100]), (WIN, [125, 126])] {
            for code in codes {
                assert_eq!(modifier(from_code(code).unwrap()), Some(m));
            }
        }
        for k in KEYS {
            assert_eq!(modifier(k.key).is_some(), k.symbol.is_empty(), "{}", k.name);
        }
    }

    #[test]
    fn unknown_keys_still_work_and_buttons_do_not() {
        // KEY_MACRO1
        assert_eq!(from_code(0x290), Some(0xD290));
        assert_eq!(Bind { mods: 0, key: 0xD290 }.to_string(), "Key D290");
        assert_eq!(from_code(0x114), Some(MOUSE_5));
        // The left mouse button, a controller's A and a touchpad's touch.
        for code in [0x110, 0x130, 0x14A] {
            assert_eq!(from_code(code), None);
        }
    }

    #[test]
    fn shortcuts_are_written_the_way_desktops_read_them() {
        assert_eq!(trigger(Bind { mods: CTRL | SHIFT, key: 0x4F }).unwrap(), "CTRL+SHIFT+KP_1");
        assert_eq!(trigger(Bind { mods: WIN, key: 0x1E }).unwrap(), "LOGO+a");
        assert_eq!(trigger(Bind { mods: 0, key: MOUSE_4 }), None);
        assert_eq!(trigger(Bind { mods: 0, key: 0x1D }), None);
    }

    #[test]
    fn letters_need_company() {
        let typing = |mods, name| is_for_typing(Bind { mods, key: named(name).unwrap() });
        assert!(typing(0, "A") && typing(SHIFT, "1") && typing(0, "Num 1") && typing(0, "Left"));
        assert!(!typing(CTRL, "A") && !typing(0, "F5") && !typing(0, "Pause") && !typing(0, "Esc"));
    }
}
