//! Lists the programs that are open, so that the user can choose one for a profile.
//!
//! Not every desktop says which windows there are. So this looks through the running programs for
//! those that are in the desktop's menu, and for games.

use crate::audio::sessions::{Process, pids};
use crate::install::user_folder;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// What it calls itself, such as "Discord".
    pub name: String,
    /// The program's file name, or a Windows program's, such as "game.exe".
    pub file: String,
}

/// Parts of Wine and Steam that run along with every Windows game.
const NOT_PROGRAMS: &[&str] = &[
    "conhost.exe", "explorer.exe", "iexplore.exe", "plugplay.exe", "rpcss.exe", "services.exe", "start.exe",
    "steam.exe", "svchost.exe", "tabtip.exe", "winedevice.exe", "winemenubuilder.exe", "xalia.exe", "wineboot.exe",
];

impl Program {
    pub fn at(path: &Path) -> Option<Self> {
        let file = path.file_name()?.to_string_lossy().into_owned();
        let menu = Menu::read();
        let name = match menu.by_command.get(&file.to_lowercase()) {
            Some(name) => name.clone(),
            None => path.file_stem().unwrap_or_default().to_string_lossy().into(),
        };
        Some(Self { name, file })
    }
}

/// Every program that's open, by name.
pub fn open() -> Vec<Program> {
    let menu = Menu::read();
    let mut all = Vec::new();
    // Programs that the desktop started, by the name of their entry: the process that came first.
    let mut groups: HashMap<String, (u32, String)> = HashMap::new();
    for pid in pids().into_iter().flatten().filter(|&pid| pid != std::process::id()) {
        // Other users' programs, and the system's, don't say where their file is.
        let Some(process) = Process::read(pid).filter(|p| p.exe.is_some()) else { continue };
        if let Some(program) = process.names().iter().rev().find_map(|n| menu.program(n)).or_else(|| game(&process)) {
            all.push(program);
        }
        let group = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
        if let (Some(name), Some(file)) = (menu.by_group(&group), process.file()) {
            let first = groups.entry(name).or_insert((pid, file.clone()));
            if pid < first.0 {
                *first = (pid, file);
            }
        }
    }
    for (name, (_, file)) in groups {
        // Whatever its menu entry names may be a script that starts something with another name.
        if !all.iter().any(|p| p.name == name) && !["sh", "bash"].contains(&file.as_str()) {
            all.push(Program { name, file });
        }
    }
    all.retain(|p| !NOT_PROGRAMS.contains(&p.file.to_lowercase().as_str()) && p.name != "Eternal Voice");
    all.sort_by_key(|p| (p.name.to_lowercase(), p.file.to_lowercase()));
    all.dedup_by_key(|p| p.file.to_lowercase());
    all
}

/// Recognises a game from Steam, and any program for Windows.
fn game(process: &Process) -> Option<Program> {
    let file = process.file()?;
    let path = process.path().replace('\\', "/");
    let folder = path.split_once("/common/").and_then(|(_, rest)| rest.split_once('/')).map(|(folder, _)| folder);
    // What Steam needs to run games is in the same place as the games.
    if folder.is_some_and(|f| f.starts_with("Proton") || f.starts_with("SteamLinuxRuntime")) {
        return None;
    }
    let stem = file.to_lowercase().ends_with(".exe").then(|| &file[..file.len() - 4]);
    let name = folder.or(stem)?.to_string();
    Some(Program { name, file })
}

/// The programs in the desktop's menu.
#[derive(Default)]
struct Menu {
    /// Their names by the file name of the command that starts them, in small letters.
    by_command: HashMap<String, String>,
    /// The same by the name of the menu entry.
    by_entry: HashMap<String, String>,
}

impl Menu {
    fn read() -> Self {
        let mut menu = Self::default();
        let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
        let mut folders = vec![user_folder("XDG_DATA_HOME", ".local/share")];
        folders.extend(shared.split(':').map(Into::into));
        for folder in folders {
            for entry in std::fs::read_dir(folder.join("applications")).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "desktop")
                    && let (Some(id), Ok(text)) = (path.file_stem(), std::fs::read_to_string(&path))
                {
                    menu.add(&id.to_string_lossy(), &text);
                }
            }
        }
        menu
    }

    fn add(&mut self, id: &str, text: &str) {
        // The parts after the first describe things like "Open a new window".
        let text = text.split("\n[").next().unwrap_or_default();
        let value = |key: &str| {
            let line = text.lines().find_map(|line| line.strip_prefix(key)?.trim_start().strip_prefix('='));
            line.map(|v| v.trim().to_string())
        };
        if value("NoDisplay").is_some_and(|v| v == "true") || value("Type").is_some_and(|v| v != "Application") {
            return;
        }
        let (Some(name), Some(exec)) = (value("Name"), value("Exec")) else { return };
        if let Some(command) = command(&exec) {
            self.by_command.entry(command.to_lowercase()).or_insert_with(|| name.clone());
        }
        self.by_entry.entry(id.to_string()).or_insert(name);
    }

    fn program(&self, file: &str) -> Option<Program> {
        let name = self.by_command.get(&file.to_lowercase())?.clone();
        Some(Program { name, file: file.to_string() })
    }

    /// Desktops put each program they start in a group, whose name has the menu entry's in it, such as
    /// "app-gnome-org.gnome.Nautilus-4311.scope" or "app-flatpak-com.discordapp.Discord-512.scope".
    fn by_group(&self, group: &str) -> Option<String> {
        let name = group.trim().rsplit('/').find(|part| part.starts_with("app-"))?.replace(r"\x2d", "-");
        let fits = |id: &&String| name.contains(&format!("-{id}-")) || name.contains(&format!("-{id}@"));
        let id = self.by_entry.keys().filter(fits).max_by_key(|id| id.len())?;
        self.by_entry.get(id).cloned()
    }
}

/// The file name of the program that a menu entry starts.
fn command(exec: &str) -> Option<String> {
    /// These start something else, which they don't always name.
    const STARTERS: &[&str] =
        &["sh", "bash", "flatpak", "gjs", "python", "python3", "java", "wine", "xdg-open", "gtk-launch"];
    // A shortcut to a game opens Steam too, but isn't Steam.
    if exec.contains("steam://") {
        return None;
    }
    let words = exec.split_whitespace().map(|w| w.trim_matches('"'));
    if let Some(inside) = words.clone().find_map(|w| w.strip_prefix("--command=")) {
        return Some(inside.rsplit('/').next()?.to_string());
    }
    let program = words.into_iter().find(|w| *w != "env" && !w.ends_with("/env") && !w.contains('='))?;
    let file = program.rsplit('/').next()?;
    (!STARTERS.contains(&file)).then(|| file.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_menu_entries_start() {
        let is = |name: &str| Some(name.to_string());
        assert_eq!(command("/usr/bin/discord"), is("discord"));
        assert_eq!(command("env GDK_BACKEND=x11 /opt/obs/obs --minimize %U"), is("obs"));
        let flatpak = "/usr/bin/flatpak run --branch=stable --command=com.discordapp.Discord com.discordapp.Discord";
        assert_eq!(command(flatpak), is("com.discordapp.Discord"));
        assert_eq!(command("steam steam://rungameid/620980"), None);
        assert_eq!(command("bash -c something"), None);
    }

    #[test]
    fn recognises_programs_by_their_menu_entry() {
        let mut menu = Menu::default();
        menu.add("google-chrome", "[Desktop Entry]\nType=Application\nName=Google Chrome\nExec=/usr/bin/google-chrome-stable %U\n\n[Desktop Action new]\nName=New Window\n");
        menu.add("hidden", "[Desktop Entry]\nName=Hidden\nExec=hidden\nNoDisplay=true\n");
        assert_eq!(menu.program("Google-Chrome-Stable").unwrap().name, "Google Chrome");
        assert_eq!(menu.program("hidden"), None);
        let group = r"0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-google\x2dchrome-4311.scope";
        assert_eq!(menu.by_group(group).as_deref(), Some("Google Chrome"));
        assert_eq!(menu.by_group("0::/user.slice/session.slice/org.gnome.Shell@wayland.service"), None);
    }

    #[test]
    fn lists_each_open_program_once() {
        let mut files: Vec<String> = open().iter().map(|p| p.file.to_lowercase()).collect();
        files.sort();
        let count = files.len();
        files.dedup();
        assert_eq!(files.len(), count);
    }
}
