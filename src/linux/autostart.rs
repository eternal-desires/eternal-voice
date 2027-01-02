//! Starting when the user signs in. Desktops start everything that has a file in this folder.

use crate::install::{APP_ID, gone, quoted, replace, user_folder};
use crate::instance;
use std::io::Result;
use std::path::{Path, PathBuf};

fn file() -> PathBuf {
    user_folder("XDG_CONFIG_HOME", ".config").join("autostart").join(format!("{APP_ID}{}.desktop", instance()))
}

/// What the file says, if it counts. Desktops switch one off by writing that into it.
fn entry() -> Option<String> {
    let text = std::fs::read_to_string(file()).ok()?;
    let off = ["Hidden=true", "X-GNOME-Autostart-enabled=false"];
    (!text.lines().any(|line| off.contains(&line.trim()))).then_some(text)
}

pub fn is_on() -> bool {
    entry().is_some()
}

pub fn set(exe: &Path, on: bool) -> Result<()> {
    if !on {
        return gone(std::fs::remove_file(file()));
    }
    let text = format!(
        "[Desktop Entry]
Type=Application
Name=Eternal Voice
Comment=A soundboard that plays into your microphone
Exec={} --background
Icon={APP_ID}{}
Terminal=false
",
        quoted(exe),
        instance()
    );
    replace(&file(), |new| std::fs::write(new, text))
}

/// Points the file at this copy if the one it names is gone.
pub fn repair() {
    let Some(text) = entry() else { return };
    let named = text.lines().find_map(|line| line.strip_prefix("Exec=")?.strip_prefix('"')?.split_once('"'));
    // Only paths without special characters can be looked up like this. Those with some stay as
    // they are.
    let wrong = named.is_some_and(|(exe, _)| !exe.contains(['\\', '%']) && !Path::new(exe).exists());
    if wrong && let Err(e) = set(&std::env::current_exe().unwrap_or_default(), true) {
        crate::log!("autostart: couldn't update: {e}");
    }
}
