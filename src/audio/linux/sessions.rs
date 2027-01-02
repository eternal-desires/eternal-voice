//! Finds out which apps are using an audio device, so Eternal Voice can sleep when none are, and
//! which programs are running.

use super::Result;
use super::server::Server;
use libpulse_binding::context::introspect::{SinkInputInfo, SourceOutputInfo};
use libpulse_binding::proplist::{Proplist, properties};
use std::path::{Path, PathBuf};

/// The apps that record from this microphone at the moment.
pub fn listeners(server: &mut Server, mic: &str) -> Result<Vec<String>> {
    let index = server.list(|i, each| i.get_source_info_by_name(mic, move |s| each.add(s, |s| Some(s.index))));
    // It can go away just now.
    let Ok(Some(&index)) = index.as_deref().map(|i| i.first()) else { return Ok(Vec::new()) };
    let apps = server.list(|i, each| {
        let uses = move |s: &SourceOutputInfo| if s.source == index && !s.corked { app(&s.proplist) } else { None };
        i.get_source_output_info_list(move |s| each.add(s, uses))
    })?;
    Ok(tidy(apps))
}

/// The other apps that play into these speakers at the moment.
pub fn players(server: &mut Server, speakers: &str) -> Result<Vec<String>> {
    let index = server.list(|i, each| i.get_sink_info_by_name(speakers, move |s| each.add(s, |s| Some(s.index))));
    let Ok(Some(&index)) = index.as_deref().map(|i| i.first()) else { return Ok(Vec::new()) };
    let apps = server.list(|i, each| {
        let uses = move |s: &SinkInputInfo| if s.sink == index && !s.corked { app(&s.proplist) } else { None };
        i.get_sink_input_info_list(move |s| each.add(s, uses))
    })?;
    Ok(tidy(apps))
}

fn tidy(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
}

/// What to call the app behind a stream, unless it's this one.
fn app(about: &Proplist) -> Option<String> {
    let get = |key: &str| about.get_str(key).filter(|v| !v.is_empty());
    if get(properties::APPLICATION_PROCESS_ID).is_some_and(|pid| pid == std::process::id().to_string()) {
        return None;
    }
    let (program, name) = (get(properties::APPLICATION_PROCESS_BINARY), get(properties::APPLICATION_NAME));
    Some(app_name(program.as_deref(), name.as_deref()))
}

/// Apps that use Chromium's audio all call themselves the same, so the program's name says more,
/// unless it only runs other programs.
fn app_name(program: Option<&str>, name: Option<&str>) -> String {
    const RUNNERS: &[&str] = &["wine", "python", "electron", "java", "gjs", "node", "bwrap"];
    let telling = program.filter(|p| !RUNNERS.iter().any(|r| p.to_lowercase().starts_with(r)));
    let Some(best) = telling.or(name).or(program) else { return "Another app".into() };
    let best = best.strip_suffix(".exe").unwrap_or(best);
    let mut chars = best.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

// --- Programs ---

/// Which of these programs are running, by their file names in small letters. Nothing when Linux
/// won't say.
pub fn running(wanted: &[String]) -> Option<Vec<String>> {
    let mut found = vec![false; wanted.len()];
    for pid in pids()? {
        let Some(process) = Process::read(pid) else { continue };
        for name in process.names() {
            let name = name.to_lowercase();
            for (found, _) in found.iter_mut().zip(wanted).filter(|(_, w)| **w == name) {
                *found = true;
            }
        }
    }
    Some(wanted.iter().zip(found).filter(|(_, f)| *f).map(|(w, _)| w.clone()).collect())
}

/// The numbers of all processes.
pub fn pids() -> Option<impl Iterator<Item = u32>> {
    let all = std::fs::read_dir("/proc").ok()?;
    Some(all.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()))
}

pub struct Process {
    /// Unknown for other users' processes.
    pub exe: Option<PathBuf>,
    /// The command that started it, without most of its arguments.
    command: Vec<String>,
}

impl Process {
    /// Nothing for the kernel's own, or if it's gone already.
    pub fn read(pid: u32) -> Option<Self> {
        let command = std::fs::read(format!("/proc/{pid}/cmdline")).ok().filter(|c| !c.is_empty())?;
        let words = command.split(|&b| b == 0).take(2).filter(|w| !w.is_empty());
        let command = words.map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        Some(Self { exe: std::fs::read_link(format!("/proc/{pid}/exe")).ok(), command })
    }

    /// The file name that stands for this program.
    pub fn file(&self) -> Option<String> {
        self.names().pop()
    }

    /// Where its file is, or a Windows program's, the way Wine writes it.
    pub fn path(&self) -> String {
        let exe = self.exe.as_deref().map(Path::to_string_lossy).unwrap_or_default();
        match self.command.first() {
            Some(started) if is_wine(&exe) => started.clone(),
            _ => exe.into_owned(),
        }
    }

    /// Every file name that it goes by, the most fitting one last: its own, the one it was started
    /// under, and the script's or Windows program's if it only runs that.
    pub fn names(&self) -> Vec<String> {
        const RUNNERS: &[&str] = &["python", "bash", "sh", "node", "perl", "ruby", "gjs", "java"];
        let mut names = Vec::new();
        let mut add = |path: &str| {
            // Wine shows Windows' own paths.
            let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
            // This is how Linux marks a program whose file was replaced by an update.
            let name = name.strip_suffix(" (deleted)").unwrap_or(name);
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        };
        let exe = self.exe.as_deref().map(Path::to_string_lossy).unwrap_or_default();
        if let Some(started) = self.command.first() {
            // Some programs write a whole sentence here.
            add(if started.contains(": ") { "" } else { started });
        }
        // A program in Wine is known by its own name, any other by the file that really runs.
        if !is_wine(&exe) {
            add(&exe);
            let name = exe.rsplit('/').next().unwrap_or_default();
            if RUNNERS.iter().any(|r| name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.') == *r)
                && let Some(script) = self.command.get(1).filter(|s| !s.starts_with('-'))
            {
                add(script);
            }
        }
        names
    }
}

fn is_wine(exe: &str) -> bool {
    exe.rsplit('/').next().is_some_and(|name| name.starts_with("wine"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_running_programs() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().to_lowercase();
        let wanted = ["no such program.exe".into(), me.clone()];
        assert_eq!(running(&wanted).unwrap(), [me]);
    }

    #[test]
    fn knows_programs_by_the_name_that_fits_best() {
        let file = |exe: &str, command: &[&str]| {
            let command = command.iter().map(|w| w.to_string()).collect();
            Process { exe: (!exe.is_empty()).then(|| exe.into()), command }.file()
        };
        let is = |name: &str| Some(name.to_string());
        assert_eq!(file("/opt/discord/Discord", &["/opt/discord/Discord", "--type=renderer"]), is("Discord"));
        // Firefox' exe has another name than the command that starts it.
        assert_eq!(file("/usr/lib/firefox/firefox-bin", &["/usr/bin/firefox"]), is("firefox-bin"));
        let wine = "/usr/lib/wine/x86_64-unix/wine64-preloader";
        assert_eq!(file(wine, &[r"Z:\home\me\games\Beat Thing.exe", "-fullscreen"]), is("Beat Thing.exe"));
        assert_eq!(file("/usr/bin/python3.14", &["/usr/bin/python3", "/usr/bin/lutris"]), is("lutris"));
        assert_eq!(file("/usr/bin/python3.14", &["python3", "-c"]), is("python3.14"));
        assert_eq!(file("/usr/bin/obs (deleted)", &["obs"]), is("obs"));
        assert_eq!(file("", &["sshd: me [priv]"]), None);
    }

    #[test]
    fn names_apps_the_way_people_do() {
        assert_eq!(app_name(Some("Discord"), Some("WEBRTC VoiceEngine")), "Discord");
        assert_eq!(app_name(Some("firefox"), Some("Firefox")), "Firefox");
        assert_eq!(app_name(Some("wine64-preloader"), Some("game.exe")), "Game");
        assert_eq!(app_name(Some("python3.14"), None), "Python3.14");
        assert_eq!(app_name(None, None), "Another app");
    }
}
