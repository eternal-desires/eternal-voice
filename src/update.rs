//! Keeping Eternal Voice up to date.
//!
//! Every release on GitHub carries the installer and a small `update.json` that describes it. The
//! description is signed, so a download only counts if it comes from whoever has the release key.
//!
//! A running exe can't be overwritten, but it can be renamed. So the new one goes in right next to
//! the running one, which then steps aside. Its exe stays around until the new version has
//! answered, and goes back in if that doesn't happen.

use crate::app::App;
use crate::ipc::Client;
use crate::model::{Command, NoticeKind, Request, Update};
use crate::{install, log};
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::io::{Error, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;
use windows::core::{HSTRING, PCWSTR, w};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The page of the newest release.
pub const PAGE: &str = "https://github.com/eternal-desires/eternal-voice/releases/latest";
/// The public half of the key that `release.ps1` signs with.
const KEY: &str = "0c7715eb7ff76a3a250b22981e0211bdf16bc7e03ad4dcf692e2f8436e367e07cb20b5bdaa75ade97a266f286198bc8ccf481b6463471189bd32d45020630b51";

const SETUP: &str = "EternalVoice-Setup.exe";
const ABOUT: &str = "update.json";
const MINUTE: Duration = Duration::from_secs(if cfg!(feature = "drive") { 2 } else { 60 });
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What `update.json` says.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Release {
    version: String,
    size: usize,
    sha256: String,
    signature: String,
}

impl Release {
    fn read(json: &[u8]) -> Result<Self> {
        let release: Self = serde_json::from_slice(json)?;
        let signed = format!("eternal-voice {} {} {}", release.version, release.size, release.sha256);
        let key = test_setting("ETERNAL_VOICE_UPDATE_KEY", KEY);
        if !is_signed(signed.as_bytes(), &unhex(&release.signature), &unhex(&key)) {
            return Err(Error::other("The update isn't signed properly."));
        }
        Ok(release)
    }

    fn is_newer(&self) -> bool {
        numbers(&self.version) > numbers(VERSION)
    }

    fn matches(&self, setup: &[u8]) -> bool {
        setup.len() == self.size && hex(&sha256(setup)) == self.sha256
    }
}

fn numbers(version: &str) -> Vec<u32> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// Copies built for testing can get their updates from somewhere else.
fn test_setting(name: &str, normal: &str) -> String {
    let set = if cfg!(feature = "drive") { std::env::var(name).ok() } else { None };
    set.unwrap_or_else(|| normal.into())
}

// --- Looking for updates ---

#[derive(Clone, Copy)]
pub enum Ask {
    Check,
    Install,
}

static ASKS: OnceLock<Sender<Ask>> = OnceLock::new();

pub fn ask(what: Ask) {
    if let Some(asks) = ASKS.get() {
        let _ = asks.send(what);
    }
}

/// Looks for updates now and then, and whenever the user wants to.
pub fn watch(app: Arc<App>) {
    let (send, asks) = channel();
    let _ = ASKS.set(send);
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        Watcher { app, found: None, ready: false, wanted: false }.run(asks);
    });
}

struct Watcher {
    app: Arc<App>,
    /// A version that's newer than this one.
    found: Option<Release>,
    /// It's downloaded.
    ready: bool,
    /// The user asked for it.
    wanted: bool,
}

impl Watcher {
    fn run(mut self, asks: Receiver<Ask>) {
        // Leave the PC alone while it's still busy starting up.
        let mut next = Instant::now() + MINUTE;
        loop {
            // Waiting doesn't count the time the PC sleeps, so look at the clock more often.
            let pause = if self.ready { MINUTE } else { 30 * MINUTE };
            match asks.recv_timeout(pause.min(next.saturating_duration_since(Instant::now()))) {
                Ok(Ask::Check) => {
                    self.wanted = true;
                    self.look();
                }
                Ok(Ask::Install) if !install::is_installed() => crate::window::open_url(PAGE),
                Ok(Ask::Install) => {
                    self.wanted = true;
                    if self.found.is_none() {
                        self.look();
                    }
                    if self.fetch() && self.install(true) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    clean_up();
                    if self.app.updates_itself() && install::is_installed() {
                        if !self.ready && Instant::now() >= next {
                            self.wanted = false;
                            let reached = self.look();
                            next = Instant::now() + if reached { DAY } else { 60 * MINUTE };
                        }
                        if self.ready && self.app.is_idle() && self.install(false) {
                            return;
                        }
                    } else {
                        next = Instant::now() + 30 * MINUTE;
                        // The user switched this off after it was downloaded.
                        if self.ready {
                            self.forget();
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Finds out whether there's a newer version, and gets it if that should happen by itself.
    /// Returns whether there was an answer.
    fn look(&mut self) -> bool {
        self.app.set_update(Update::Checking);
        let from = test_setting("ETERNAL_VOICE_UPDATES", PAGE);
        let release = download(&format!("{from}/download/{ABOUT}"), 64 << 10, |_| {})
            .and_then(|json| Release::read(&json));
        let release = match release {
            Ok(release) => release,
            Err(e) => {
                self.failed("Couldn't look for updates", &e);
                return false;
            }
        };
        log!("update: the newest version is {}", release.version);
        if !release.is_newer() {
            self.forget();
            self.app.set_update(Update::Newest);
            return true;
        }
        if self.found.as_ref().is_none_or(|f| f.version != release.version) {
            self.ready = false;
        }
        self.app.set_update(Update::Available(release.version.clone()));
        // A version that went in before and had to go again needs the user to say so.
        let failed_before = std::fs::read_to_string(tried()).is_ok_and(|v| v == release.version);
        self.found = Some(release);
        if self.app.updates_itself() && install::is_installed() && !failed_before {
            self.fetch();
        }
        true
    }

    /// Downloads the version that was found. Returns whether it's here.
    fn fetch(&mut self) -> bool {
        let Some(release) = &self.found else { return false };
        let version = release.version.clone();
        if !self.ready {
            let from = test_setting("ETERNAL_VOICE_UPDATES", PAGE);
            let progress = |got: usize| {
                let part = got as f32 / release.size.max(1) as f32;
                self.app.set_update(Update::Downloading(version.clone(), part));
            };
            let saved = download(&format!("{from}/download/{SETUP}"), release.size, progress)
                .and_then(|setup| save(release, &setup));
            if let Err(e) = saved {
                self.failed("Couldn't download the update", &e);
                return false;
            }
            self.ready = true;
            log!("update: downloaded version {version}");
        }
        self.app.set_update(Update::Ready(version));
        true
    }

    /// Swaps the versions and makes this one quit. Returns whether that worked.
    fn install(&mut self, show_window: bool) -> bool {
        match swap(show_window) {
            Ok(()) => {
                self.app.run(Command::Quit);
                true
            }
            Err(e) => {
                self.forget();
                self.failed("Couldn't install the update", &e);
                false
            }
        }
    }

    fn failed(&self, what: &str, e: &Error) {
        log!("update: {what}: {e}");
        // Nobody needs to hear about a check that they didn't ask for.
        let news = if self.wanted { Update::Failed(format!("{what}. {e}")) } else { Update::Unknown };
        self.app.set_update(news);
    }

    fn forget(&mut self) {
        if self.found.take().is_some() {
            self.ready = false;
            self.app.set_update(Update::Unknown);
            let _ = std::fs::remove_dir_all(waiting());
        }
    }
}

// --- Installing them ---

/// Where an update waits until it can go in.
fn waiting() -> PathBuf {
    install::folder().join("update")
}

/// The exe of the version that was here before.
fn previous() -> PathBuf {
    install::folder().join("previous.exe")
}

/// Names the version that was last put in. If this one is still older than that, it didn't work.
fn tried() -> PathBuf {
    install::folder().join("last-update.txt")
}

fn save(release: &Release, setup: &[u8]) -> Result<()> {
    if !release.matches(setup) {
        return Err(Error::other("The download is damaged."));
    }
    let _ = std::fs::remove_dir_all(waiting());
    std::fs::create_dir_all(waiting())?;
    std::fs::write(waiting().join(SETUP), setup)?;
    // This one comes last. Without it, the other doesn't count.
    std::fs::write(waiting().join(ABOUT), serde_json::to_vec(release)?)
}

/// Installs an update that was still waiting when the app quit. Returns whether there was one.
pub fn install_waiting(show_window: bool) -> bool {
    if !waiting().join(ABOUT).exists() || !install::is_installed() {
        return false;
    }
    match swap(show_window) {
        Ok(()) => true,
        Err(e) => {
            log!("update: can't install the one that's waiting: {e}");
            let _ = std::fs::remove_dir_all(waiting());
            false
        }
    }
}

/// Puts the waiting version in this one's place and starts `hand_over`. This one has to quit then.
fn swap(show_window: bool) -> Result<()> {
    let (new, exe) = (waiting().join(SETUP), install::exe());
    let release = Release::read(&std::fs::read(waiting().join(ABOUT))?)?;
    if !release.is_newer() || !release.matches(&std::fs::read(&new)?) {
        return Err(Error::other("The download is damaged."));
    }
    log!("update: installing version {}", release.version);
    std::fs::write(tried(), &release.version)?;
    let _ = std::fs::remove_file(previous());
    std::fs::rename(&exe, previous())?;
    let started = std::fs::rename(&new, &exe).and_then(|_| {
        let mut command = std::process::Command::new(previous());
        command.arg("hand-over").args(show_window.then_some("--window")).spawn()
    });
    if let Err(e) = started {
        put_back()?;
        return Err(e);
    }
    let _ = std::fs::remove_file(waiting().join(ABOUT));
    Ok(())
}

fn put_back() -> Result<()> {
    let exe = install::exe();
    // An antivirus program may have locked the new one or taken it away, so this may fail.
    let _ = std::fs::create_dir_all(waiting());
    let _ = std::fs::rename(&exe, waiting().join("rejected.exe"));
    std::fs::rename(previous(), exe)
}

/// Runs in the old version's exe once the new one is in place. Starts that, and goes back to the
/// old version if it doesn't work.
pub fn hand_over(show_window: bool) -> Result<()> {
    install::quit_running()?;
    let exe = install::exe();
    let result = try_out(&exe);
    if let Err(e) = &result {
        log::open(crate::data_dir().join("eternal-voice.log"));
        log!("update: the new version doesn't work, so this one is back: {e}");
        put_back()?;
        std::process::Command::new(&exe).arg("--background").spawn()?;
    }
    if show_window {
        std::process::Command::new(&exe).spawn()?;
    }
    result
}

/// Starts the new version and waits until it answers.
fn try_out(exe: &Path) -> Result<()> {
    const PATIENCE: Duration = Duration::from_secs(30);
    // If the file is no good, Windows would show a message and wait until somebody closes it. That
    // would hold up the way back to the old version.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let mut child = std::process::Command::new(exe)
        .args(["--background", "--updated"])
        .creation_flags(CREATE_DEFAULT_ERROR_MODE.0)
        .spawn()?;
    let (send, answers) = channel();
    std::thread::spawn(move || {
        let quiet = Request { seen_notice: u64::MAX, ..Default::default() };
        if Client::wait(PATIENCE).is_some_and(|mut c| c.ask(&quiet).is_ok()) {
            let _ = send.send(());
        }
    });
    let start = Instant::now();
    loop {
        if answers.recv_timeout(Duration::from_millis(50)).is_ok() {
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            return Err(Error::other(format!("It ended with {status}.")));
        }
        if start.elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::other("It didn't answer."));
        }
    }
}

/// What the new version does when it first runs.
pub fn arrived(app: &App) {
    log!("update: this is version {VERSION} now");
    app.notify(NoticeKind::News, format!("Updated to version {VERSION}."));
    if let Err(e) = install::refresh() {
        log!("update: can't update the list of installed apps: {e}");
    }
}

/// Removes what an update leaves behind.
fn clean_up() {
    let _ = std::fs::remove_file(previous());
    if waiting().exists() && !waiting().join(ABOUT).exists() {
        let _ = std::fs::remove_dir_all(waiting());
    }
}

// --- Getting files ---

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> windows::core::Result<Self> {
        if handle.is_null() { Err(windows::core::Error::from_thread()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Gets a file that's at most `limit` bytes long. Reports how much of it has arrived.
fn download(url: &str, limit: usize, progress: impl FnMut(usize)) -> Result<Vec<u8>> {
    match request(url, limit, progress) {
        Ok((200, body)) if body.len() <= limit => Ok(body),
        Ok((200, _)) => Err(Error::other("The file is bigger than it should be.")),
        Ok((status, _)) => Err(Error::other(format!("GitHub answered with error {status}."))),
        Err(e) => {
            log!("update: {url}: {:#x}", e.code().0);
            Err(Error::other("There's no connection to GitHub."))
        }
    }
}

fn request(url: &str, limit: usize, mut progress: impl FnMut(usize)) -> windows::core::Result<(u32, Vec<u8>)> {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let secure = scheme == "https";
    let (host, port) = server.split_once(':').unwrap_or((server, if secure { "443" } else { "80" }));
    let (host, path) = (HSTRING::from(host), HSTRING::from(format!("/{path}")));
    let none = PCWSTR::null();
    unsafe {
        let session = WinHttpOpen(w!("EternalVoice"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0);
        let session = Handle::new(session)?;
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000)?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port.parse().unwrap_or(0), 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { Default::default() };
        let request = WinHttpOpenRequest(connection.0, w!("GET"), &path, none, none, std::ptr::null(), flags);
        let request = Handle::new(request)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;

        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let into = Some(&raw mut status as *mut c_void);
        WinHttpQueryHeaders(request.0, what, none, into, &mut size, std::ptr::null_mut())?;

        let mut body = Vec::new();
        let mut part = vec![0u8; 64 << 10];
        while body.len() <= limit {
            let mut got = 0;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got)?;
            if got == 0 {
                break;
            }
            body.extend_from_slice(&part[..got as usize]);
            progress(body.len());
        }
        Ok((status, body))
    }
}

// --- Checking them ---

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    let result = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    // All zeros wouldn't match anything.
    if result.is_ok() { hash } else { [0; 32] }
}

/// ECDSA on the P-256 curve. The key is its X and Y, the signature is its R and S.
fn is_signed(data: &[u8], signature: &[u8], key: &[u8]) -> bool {
    if key.len() != 64 || signature.len() != 64 {
        return false;
    }
    let mut blob = BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes().to_vec();
    blob.extend(32u32.to_le_bytes());
    blob.extend(key);
    unsafe {
        let mut key = BCRYPT_KEY_HANDLE::default();
        let alg = BCRYPT_ECDSA_P256_ALG_HANDLE;
        if BCryptImportKeyPair(alg, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, &blob, 0).is_err() {
            return false;
        }
        let result = BCryptVerifySignature(key, None, &sha256(data), signature, Default::default());
        let _ = BCryptDestroyKey(key);
        result.is_ok()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.chars().filter_map(|c| Some(c.to_digit(16)? as u8)).collect();
    digits.chunks_exact(2).map(|d| d[0] << 4 | d[1]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Describes a file that only contains "abc". Signed with the real key.
    const SAMPLE: &str = r#"{"version":"0.0.1","size":3,
        "sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        "signature":"d5a1bff63d592b0afccc6c247a88bf1cf88c98748ddb0e5071262c2e991a7eb0e6d0ecb3fbeecbbde898ab3bb5d05430e866ee0a802bc420c0943539b0001847"}"#;

    #[test]
    fn only_believes_what_the_release_key_signed() {
        let release = Release::read(SAMPLE.as_bytes()).unwrap();
        assert!(release.matches(b"abc") && !release.matches(b"abd") && !release.matches(b"abcd"));
        assert!(!release.is_newer());
        for (from, to) in [("0.0.1", "9.0.0"), ("\"size\":3", "\"size\":4"), ("ba78", "ba79")] {
            assert!(Release::read(SAMPLE.replacen(from, to, 1).as_bytes()).is_err(), "{to}");
        }
        let unsigned = r#"{"version":"9.0.0","size":3,"sha256":"","signature":""}"#;
        assert!(Release::read(unsigned.as_bytes()).is_err());
    }

    #[test]
    fn compares_versions_by_number() {
        assert!(numbers("1.10.0") > numbers("1.9.9"));
        assert!(numbers("2.0.0") > numbers("1.99.0"));
        assert!(numbers("1.2.0") <= numbers("1.2.0"));
    }

    #[test]
    fn downloads_files_and_notices_problems() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let home = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for client in server.incoming() {
                let mut client = client.unwrap();
                let mut asked = [0; 1024];
                let n = client.read(&mut asked).unwrap();
                let found = asked[..n].starts_with(b"GET /there ");
                let status = if found { "200 OK" } else { "404 Not Found" };
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: 200000\r\nConnection: close\r\n\r\n");
                let _ = client.write_all(head.as_bytes()).and_then(|_| client.write_all(&[7; 200_000]));
            }
        });
        let mut seen = 0;
        let file = download(&format!("{home}/there"), 200_000, |n| seen = n).unwrap();
        assert!(file.len() == 200_000 && seen == 200_000 && file.iter().all(|b| *b == 7));
        assert!(download(&format!("{home}/there"), 199_999, |_| {}).is_err());
        let missing = download(&format!("{home}/missing"), 200_000, |_| {}).unwrap_err();
        assert!(missing.to_string().contains("404"), "{missing}");
        assert!(download("http://127.0.0.1:1/nobody", 10, |_| {}).is_err());
    }
}
