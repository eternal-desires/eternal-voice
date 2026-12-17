//! Lets a test script use the window without touching the real mouse. Only built with
//! `--features drive`. Lines in `drive.txt` next to the config are replayed one per frame:
//! `move X Y`, `down X Y`, `up X Y`, `rdown X Y`, `rup X Y`, `text ...`, `key NAME`, `gone`.

use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput, pos2};
use std::collections::VecDeque;
use std::sync::Mutex;

static QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn replay(input: &mut RawInput) {
    let file = crate::data_dir().join("drive.txt");
    let mut queue = QUEUE.lock().unwrap();
    if let Ok(text) = std::fs::read_to_string(&file)
        && std::fs::remove_file(&file).is_ok()
    {
        queue.extend(text.lines().map(str::to_owned));
    }
    // The real cursor is somewhere else and would keep interfering.
    input.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerGone));
    let Some(line) = queue.pop_front() else { return };
    input.focused = true;
    let (what, rest) = line.split_once(' ').unwrap_or((&line, ""));
    let mut n = rest.split(' ').map(|v| v.parse::<f32>().unwrap_or(0.0));
    let mut at = || pos2(n.next().unwrap_or(0.0), n.next().unwrap_or(0.0));
    let button = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    match what {
        "move" => input.events.push(Event::PointerMoved(at())),
        "down" => input.events.push(button(at(), PointerButton::Primary, true)),
        "up" => input.events.push(button(at(), PointerButton::Primary, false)),
        "rdown" => input.events.push(button(at(), PointerButton::Secondary, true)),
        "rup" => input.events.push(button(at(), PointerButton::Secondary, false)),
        "text" => input.events.push(Event::Text(rest.into())),
        "key" => {
            if let Some(k) = Key::from_name(rest) {
                input.events.extend([key(k, true), key(k, false)]);
            }
        }
        "gone" => input.events.push(Event::PointerGone),
        _ => {}
    }
}
