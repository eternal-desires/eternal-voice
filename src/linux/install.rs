//! Puts Eternal Voice among the user's apps, or takes it away again. Everything goes into the
//! user's own folder, so neither needs an administrator.

use crate::ipc::{Client, Server};
use crate::model::Command;
use crate::{autostart, icon, instance};
use std::io::{self, Error, Result};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

/// How desktops tell apps apart. Files about the app, and its windows, carry this name.
pub const APP_ID: &str = "io.github.eternal_desires.EternalVoice";

/// One of the folders in the user's home that Linux programs share. They can be moved with a
/// variable.
pub fn user_folder(variable: &str, normal: &str) -> PathBuf {
    match std::env::var_os(variable).map(PathBuf::from) {
        Some(moved) if moved.is_absolute() => moved,
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(normal),
    }
}

fn data() -> PathBuf {
    user_folder("XDG_DATA_HOME", ".local/share")
}

/// Where the installed copy is, if there is one.
pub fn exe() -> PathBuf {
    user_folder("", ".local/bin").join(format!("eternal-voice{}", instance()))
}

fn entry() -> PathBuf {
    data().join("applications").join(format!("{APP_ID}{}.desktop", instance()))
}

/// Where desktops look for the pictures of apps.
fn pictures() -> PathBuf {
    data().join("icons/hicolor")
}

fn picture() -> PathBuf {
    pictures().join("scalable/apps").join(format!("{APP_ID}{}.svg", instance()))
}

/// Whether the desktop knows this app. It only passes keys on to apps that it knows.
pub fn is_known() -> bool {
    let all = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let file = format!("applications/{APP_ID}.desktop");
    data().join(&file).exists() || all.split(':').any(|folder| Path::new(folder).join(&file).exists())
}

/// Installs this copy, or updates the one that's there, and opens it.
pub fn install() -> Result<()> {
    let me = std::env::current_exe()?;
    let exe = exe();
    quit_running()?;
    if me != exe {
        replace(&exe, |new| {
            std::fs::copy(&me, new)?;
            std::fs::set_permissions(new, PermissionsExt::from_mode(0o755))
        })?;
    }
    replace(&picture(), |new| std::fs::write(new, icon::svg(0)))?;
    replace(&entry(), |new| std::fs::write(new, describe(&exe)))?;
    autostart::set(&exe, true)?;
    println!("Installed {}", exe.display());
    println!("You'll find Eternal Voice among your apps, and it starts when you sign in.");
    // It has to outlive the terminal that this runs in.
    let mut command = std::process::Command::new(&exe);
    command.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map(drop)
}

/// Removes everything but the user's sounds and settings.
pub fn uninstall() -> Result<()> {
    quit_running()?;
    autostart::set(Path::new(""), false)?;
    for file in [entry(), picture(), exe()] {
        gone(std::fs::remove_file(file))?;
    }
    println!("Removed Eternal Voice. Your sounds and settings are still in {}", crate::data_dir().display());
    Ok(())
}

/// Has the taskbar and the list of apps show this icon style. They know the picture by its name, so
/// it's swapped for another one. A copy that isn't installed has none.
pub fn show_icon(style: usize) -> Result<()> {
    let (picture, wanted) = (picture(), icon::svg(style));
    if !entry().exists() || std::fs::read_to_string(&picture).is_ok_and(|now| now == wanted) {
        return Ok(());
    }
    replace(&picture, |new| std::fs::write(new, wanted))?;
    // Desktops only look again once this folder has changed, and not just one deep inside of it. They
    // count in whole seconds, so two changes in the same one have to look further apart.
    let folder = std::fs::File::open(pictures())?;
    let before = folder.metadata()?.modified()?;
    folder.set_modified(SystemTime::now().max(before + Duration::from_secs(1)))?;
    // And GNOME only does so when it has a reason to draw icons, such as news about an app.
    let about = std::fs::read(entry())?;
    replace(&entry(), |new| std::fs::write(new, about))
}

/// It's fine if there was nothing to remove.
pub fn gone(removed: Result<()>) -> Result<()> {
    match removed {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Writes a file next to the one it replaces, and then swaps them. That also works for a program
/// that's running.
pub fn replace(file: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut new = file.as_os_str().to_owned();
    new.push(".new");
    write(Path::new(&new))?;
    std::fs::rename(new, file)
}

fn quit_running() -> Result<()> {
    let Some(mut client) = Client::connect() else { return Ok(()) };
    let _ = client.tell(Command::Quit);
    drop(client);
    let start = Instant::now();
    while Server::claim().is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            return Err(Error::other("The copy that's running won't quit."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// What desktops need to know to list the app.
fn describe(exe: &Path) -> String {
    let exe = quoted(exe);
    format!(
        "[Desktop Entry]
Type=Application
Name=Eternal Voice{0}
GenericName=Soundboard
Comment=A soundboard that plays into your microphone
Exec={exe}
Icon={APP_ID}{0}
Terminal=false
Categories=AudioVideo;Audio;
Keywords=soundboard;sounds;microphone;voice;
StartupWMClass={APP_ID}
StartupNotify=false
Actions=stop;

[Desktop Action stop]
Name=Stop all sounds
Exec={exe} stop
",
        instance()
    )
}

/// Writes a path the way these files want it.
pub fn quoted(exe: &Path) -> String {
    let mut text = String::from('"');
    for c in exe.to_string_lossy().chars() {
        match c {
            // Once for the quotes, and once for the file.
            '\\' => text += r"\\\\",
            '"' | '`' | '$' => text.extend([r"\\", c.encode_utf8(&mut [0; 4])]),
            '%' => text += "%%",
            _ => text.push(c),
        }
    }
    text + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_survive_being_quoted() {
        let quoted = |path: &str| quoted(Path::new(path));
        assert_eq!(quoted("/home/me/.local/bin/eternal-voice"), "\"/home/me/.local/bin/eternal-voice\"");
        assert_eq!(quoted("/my apps/100% $x"), r#""/my apps/100%% \\$x""#);
    }

    #[test]
    fn replacing_a_file_leaves_nothing_behind() {
        let folder = std::env::temp_dir().join(format!("eternal-voice-install-{}", std::process::id()));
        let file = folder.join("deep/file");
        for text in ["one", "two"] {
            replace(&file, |new| std::fs::write(new, text)).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        assert_eq!(std::fs::read_dir(folder.join("deep")).unwrap().count(), 1);
    }
}
