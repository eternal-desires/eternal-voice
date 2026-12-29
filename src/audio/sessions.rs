//! Finds out which apps are using an audio device, so Eternal Voice can sleep when none are.

use super::devices;
use super::stream::Event;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering::*};
use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::core::{BOOL, GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

/// Wakes the watcher thread and tells it what to look at again.
pub struct Signal {
    pub event: Event,
    pub devices_changed: AtomicBool,
    pub sessions_changed: AtomicBool,
    /// Devices that came or went. One that did both looks the same, but whatever had it open lost it.
    pub restarted: Mutex<Vec<String>>,
}

impl Signal {
    pub fn new() -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            event: Event::new()?,
            devices_changed: AtomicBool::new(true),
            sessions_changed: AtomicBool::new(true),
            restarted: Mutex::default(),
        }))
    }
    pub fn devices(&self) {
        self.devices_changed.store(true, Release);
        self.event.set();
    }
}

#[implement(IMMNotificationClient)]
pub struct DeviceEvents(pub Arc<Signal>);

impl IMMNotificationClient_Impl for DeviceEvents_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        if let Ok(id) = unsafe { id.to_string() } {
            self.0.restarted.lock().unwrap().push(id);
        }
        self.0.devices();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.0.devices();
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.0.devices();
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        self.0.devices();
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[implement(IAudioSessionNotification)]
struct NewSession(Arc<Signal>);

impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.0.sessions_changed.store(true, Release);
        self.0.event.set();
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct SessionEvents(Arc<Signal>);

impl IAudioSessionEvents_Impl for SessionEvents_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        self.0.event.set();
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        self.0.sessions_changed.store(true, Release);
        self.0.event.set();
        Ok(())
    }
}

/// Follows every app that records from one device.
pub struct SessionWatch {
    manager: IAudioSessionManager2,
    created: IAudioSessionNotification,
    sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)>,
    signal: Arc<Signal>,
}

impl SessionWatch {
    pub fn new(e: &IMMDeviceEnumerator, id: &str, signal: Arc<Signal>) -> Result<Self> {
        unsafe {
            let manager = manager(e, id)?;
            let created: IAudioSessionNotification = NewSession(signal.clone()).into();
            manager.RegisterSessionNotification(&created)?;
            let mut watch = Self { manager, created, sessions: Vec::new(), signal };
            watch.refresh()?;
            Ok(watch)
        }
    }

    /// Subscribes to the sessions that exist now.
    pub fn refresh(&mut self) -> Result<()> {
        self.unsubscribe();
        for s in all(&self.manager)? {
            let events: IAudioSessionEvents = SessionEvents(self.signal.clone()).into();
            unsafe {
                if s.RegisterAudioSessionNotification(&events).is_ok() {
                    self.sessions.push((s, events));
                }
            }
        }
        Ok(())
    }

    pub fn active(&self) -> Vec<u32> {
        self.sessions.iter().filter_map(|(s, _)| active_pid(s)).collect()
    }

    fn unsubscribe(&mut self) {
        for (s, events) in self.sessions.drain(..) {
            unsafe {
                let _ = s.UnregisterAudioSessionNotification(&events);
            }
        }
    }
}

impl Drop for SessionWatch {
    fn drop(&mut self) {
        self.unsubscribe();
        unsafe {
            let _ = self.manager.UnregisterSessionNotification(&self.created);
        }
    }
}

/// What other apps do with a playback device at this moment.
#[derive(Default)]
pub struct Others {
    /// Everyone who has it open. Recorders count too, when they record what the device plays.
    pub open: Vec<u32>,
    /// The ones that certainly play something into it right now.
    pub playing: Vec<u32>,
}

pub fn others(e: &IMMDeviceEnumerator, id: &str) -> Result<Others> {
    let meter: IAudioMeterInformation = unsafe { devices::open(e, id)?.Activate(CLSCTX_ALL, None)? };
    let mut sessions = all(&manager(e, id)?)?;
    sessions.retain(is_active);
    let me = std::process::id();
    let read = || -> Result<(f32, Vec<(u32, f32)>)> {
        let level = |s: &IAudioSessionControl| unsafe {
            s.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0)
        };
        let total = unsafe { meter.GetPeakValue()? };
        Ok((total, sessions.iter().map(|s| (owner(s), level(s))).collect()))
    };
    let mut now = read()?;
    let mut found = Others::default();
    found.open = now.1.iter().map(|s| s.0).filter(|&pid| pid != me).collect();
    // Levels only compare within one audio period, so wait for two readings that agree.
    for _ in 0..5 {
        let again = read()?;
        if again == now {
            found.playing = players(now.0, me, &now.1);
            break;
        }
        now = again;
    }
    Ok(found)
}

/// Tells players from recorders. A player's level is its own. A recorder's is always a copy, either
/// of the whole device's or of another app's.
fn players(total: f32, me: u32, levels: &[(u32, f32)]) -> Vec<u32> {
    let same = |a: f32, b: f32| (a - b).abs() <= a.max(b) * 0.0005;
    let loud: Vec<(u32, f32)> = levels.iter().copied().filter(|l| l.1 > 0.0).collect();
    match loud[..] {
        // The sound has to come from somewhere, and nobody else is left.
        [(pid, _)] => Some(pid).filter(|&pid| pid != me).into_iter().collect(),
        _ => loud
            .iter()
            .filter(|(pid, level)| {
                let copied = loud.iter().any(|o| o.0 != *pid && same(o.1, *level));
                *pid != me && !copied && !same(*level, total)
            })
            .map(|l| l.0)
            .collect(),
    }
}

fn manager(e: &IMMDeviceEnumerator, id: &str) -> Result<IAudioSessionManager2> {
    unsafe { devices::open(e, id)?.Activate(CLSCTX_ALL, None) }
}

fn all(m: &IAudioSessionManager2) -> Result<Vec<IAudioSessionControl>> {
    unsafe {
        let list = m.GetSessionEnumerator()?;
        Ok((0..list.GetCount()?).filter_map(|i| list.GetSession(i).ok()).collect())
    }
}

fn is_active(s: &IAudioSessionControl) -> bool {
    unsafe { s.GetState() }.is_ok_and(|state| state == AudioSessionStateActive)
}

/// The process behind a session. It's 0 when several share one, which still counts as someone.
fn owner(s: &IAudioSessionControl) -> u32 {
    s.cast::<IAudioSessionControl2>().and_then(|s| unsafe { s.GetProcessId() }).unwrap_or(0)
}

fn active_pid(s: &IAudioSessionControl) -> Option<u32> {
    is_active(s).then(|| owner(s)).filter(|&pid| pid != std::process::id())
}

/// Looks for a process by its file name. If Windows won't say, assume that it's there.
pub fn is_running(exe: &str) -> bool {
    running(&[exe.to_lowercase()]).is_none_or(|found| !found.is_empty())
}

/// Which of these processes are running, by their file names in small letters. Nothing when Windows
/// won't say.
pub fn running(wanted: &[String]) -> Option<Vec<String>> {
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = vec![false; wanted.len()];
        let mut more = Process32FirstW(all, &mut p).is_ok();
        while more {
            let name = p.szExeFile.split(|&c| c == 0).next().unwrap_or_default();
            let name = String::from_utf16_lossy(name).to_lowercase();
            for (found, _) in found.iter_mut().zip(wanted).filter(|(_, w)| **w == name) {
                *found = true;
            }
            more = Process32NextW(all, &mut p).is_ok();
        }
        let _ = CloseHandle(all);
        Some(wanted.iter().zip(found).filter(|(_, f)| *f).map(|(w, _)| w.clone()).collect())
    }
}

/// "Discord" for Discord.exe, or nothing when Windows won't say.
pub fn process_name(pid: u32) -> Option<String> {
    let stem = process_path(pid)?.file_stem()?.to_string_lossy().into_owned();
    let mut chars = stem.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect())
}

pub fn process_path(pid: u32) -> Option<std::path::PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        found.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_running_programs() {
        let me = std::env::current_exe().unwrap();
        assert!(is_running(&me.file_name().unwrap().to_string_lossy().to_uppercase()));
        assert!(!is_running("no such program.exe"));
        let me = me.file_name().unwrap().to_string_lossy().to_lowercase();
        let wanted = ["no such program.exe".into(), me.clone()];
        assert_eq!(running(&wanted).unwrap(), [me]);
    }

    #[test]
    fn tells_players_from_recorders() {
        let (me, voicemod, rewind) = (1, 2, 3);
        let who = |total, levels: &[(u32, f32)]| players(total, me, levels);
        // Only Voicemod sounds, and nobody is recording.
        assert_eq!(who(0.2, &[(me, 0.0), (voicemod, 0.2)]), [voicemod]);
        // Eternal Voice and Voicemod both carry the voice. A recorder copies the sum, or the louder
        // one.
        assert_eq!(who(0.5, &[(me, 0.3), (voicemod, 0.28), (rewind, 0.5)]), [voicemod]);
        assert_eq!(who(0.5, &[(me, 0.3), (voicemod, 0.28), (rewind, 0.3)]), [voicemod]);
        // Only Eternal Voice sounds.
        assert!(who(0.3, &[(me, 0.3), (voicemod, 0.0), (rewind, 0.3)]).is_empty());
        assert!(who(0.3, &[(me, 0.3)]).is_empty());
        // Either of them could be the source, so it's too early to accuse anyone.
        assert!(who(0.2, &[(me, 0.0), (voicemod, 0.2), (rewind, 0.2)]).is_empty());
        assert!(who(0.5, &[(me, 0.3), (voicemod, 0.4), (rewind, 0.4)]).is_empty());
        assert!(who(0.0, &[(voicemod, 0.0)]).is_empty());
    }
}
