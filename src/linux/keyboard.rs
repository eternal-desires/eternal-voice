//! Reads the keyboards and the mouse straight from Linux. That sees every key without holding any
//! of them up, whichever app has the focus, but only those in the group "input" may do it.

use crate::app::App;
use crate::keys::linux::from_code;
use crate::keys::Tracker;
use std::ffi::{OsString, c_int, c_ulong};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const FOLDER: &str = "/dev/input";
/// The kind of event that says a key or button went down or up.
const KEYS: u16 = 1;
/// One bit for every key there is.
type Bits = [u8; 0x300 / 8];

fn has(bits: &Bits, code: u16) -> bool {
    bits[code as usize / 8] & 1 << (code % 8) != 0
}

/// Starts following every key. Returns whether that's allowed.
pub fn listen(app: Arc<App>) -> bool {
    let Ok(news) = Changes::watch() else { return false };
    let mut all = Keyboards { open: vec![], refused: false };
    all.look();
    // Some devices, such as game controllers, are open to everyone. One real keyboard is enough to
    // tell, though, and with none plugged in nothing was refused either.
    if all.refused && !all.open.iter().any(|d| d.is_keyboard) {
        return false;
    }
    let follow = move || all.follow(&app, &news);
    std::thread::Builder::new().name("keyboard".into()).spawn(follow).is_ok()
}

struct Device {
    file: File,
    name: OsString,
    is_keyboard: bool,
    /// The keys that are down.
    held: Vec<u16>,
}

impl Device {
    /// Every key that went down or up since the last time, and which of the two it was. Repeats of a
    /// held key don't count. Fails once the device is unplugged.
    fn read(&mut self) -> std::io::Result<Vec<(u16, bool)>> {
        const SIZE: usize = size_of::<libc::input_event>();
        const SOME_ARE_LOST: (u16, u16) = (0, 3);
        let mut bytes = [0u8; SIZE * 64];
        let count = match self.file.read(&mut bytes) {
            Ok(count) => count,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => 0,
            Err(e) => return Err(e),
        };
        let mut changes = Vec::new();
        for event in bytes[..count].as_chunks::<SIZE>().0 {
            let event = unsafe { event.as_ptr().cast::<libc::input_event>().read_unaligned() };
            if event.type_ == KEYS && event.value != 2 {
                self.held.retain(|&code| code != event.code);
                if event.value != 0 {
                    self.held.push(event.code);
                }
                changes.push((event.code, event.value == 0));
            } else if (event.type_, event.code) == SOME_ARE_LOST {
                // Asking which keys are down also throws away what's left to read, so this is the only
                // time to do it.
                let mut down: Bits = [0; _];
                ask(&self.file, 0x18, &mut down);
                let (still, up) = self.held.iter().partition(|&&code| has(&down, code));
                self.held = still;
                changes.extend(up.into_iter().map(|code: u16| (code, true)));
                break;
            }
        }
        Ok(changes)
    }
}

struct Keyboards {
    open: Vec<Device>,
    /// At least one device may not be read.
    refused: bool,
}

impl Keyboards {
    /// Opens the devices that aren't open yet.
    fn look(&mut self) {
        let Ok(entries) = std::fs::read_dir(FOLDER) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.as_encoded_bytes().starts_with(b"event") && !self.open.iter().any(|d| d.name == name) {
                self.add(name, &entry.path());
            }
        }
    }

    fn add(&mut self, name: OsString, path: &Path) {
        let flags = libc::O_NONBLOCK | libc::O_CLOEXEC;
        let file = match File::options().read(true).custom_flags(flags).open(path) {
            Ok(file) => file,
            Err(e) => {
                self.refused |= e.kind() == ErrorKind::PermissionDenied;
                return;
            }
        };
        let mut keys: Bits = [0; _];
        ask(&file, 0x20 + KEYS as u8, &mut keys);
        let useful = (1..0x300).any(|code| has(&keys, code) && from_code(code).is_some());
        if useful {
            only_keys(&file);
            // Its space bar tells a keyboard from, say, a power button.
            self.open.push(Device { file, name, is_keyboard: has(&keys, 57), held: vec![] });
        }
    }

    fn follow(&mut self, app: &App, news: &Changes) {
        let mut tracker = Tracker::default();
        let begun = Instant::now();
        loop {
            let wait = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let devices = self.open.iter().map(|d| wait(d.file.as_raw_fd()));
            let mut fds: Vec<_> = std::iter::once(wait(news.0.as_raw_fd())).chain(devices).collect();
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };

            let ready: Vec<bool> = fds[1..].iter().map(|fd| fd.revents != 0).collect();
            let mut ready = ready.into_iter();
            self.open.retain_mut(|device| {
                if !ready.next().unwrap_or(false) {
                    return true;
                }
                let news = device.read();
                let plugged_in = news.is_ok();
                // Nobody can let go of a key on a keyboard that's gone.
                let changes = news.unwrap_or_else(|_| device.held.iter().map(|&code| (code, true)).collect());
                for (code, up) in changes {
                    let Some(key) = from_code(code) else { continue };
                    let now = begun.elapsed().as_millis() as u64;
                    if let Some(event) = tracker.event(key, up, now, |_| true) {
                        app.key(event);
                    }
                }
                plugged_in
            });
            if fds[0].revents != 0 {
                news.take();
                self.look();
            }
        }
    }
}

/// Asks a device about its keys: with 0x21 which ones it has, with 0x18 which ones are down.
fn ask(device: &File, what: u8, bits: &mut Bits) {
    let request = 2 << 30 | size_of::<Bits>() << 16 | (b'E' as usize) << 8 | what as usize;
    unsafe { libc::ioctl(device.as_raw_fd(), request as c_ulong as _, bits.as_mut_ptr()) };
}

/// Keeps a mouse from waking us with every movement.
fn only_keys(device: &File) {
    #[repr(C)]
    struct Mask {
        kind: u32,
        size: u32,
        bits: u64,
    }
    let wanted = 1u64 << KEYS;
    // Kind 0 stands for the kinds themselves.
    let mask = Mask { kind: 0, size: 8, bits: &raw const wanted as u64 };
    let request = 1 << 30 | size_of::<Mask>() << 16 | (b'E' as usize) << 8 | 0x93;
    unsafe { libc::ioctl(device.as_raw_fd(), request as c_ulong as _, &raw const mask) };
}

/// Notices devices that are plugged in.
struct Changes(OwnedFd);

impl Changes {
    fn watch() -> std::io::Result<Self> {
        let check = |result: c_int| if result < 0 { Err(std::io::Error::last_os_error()) } else { Ok(result) };
        let folder = std::ffi::CString::new(FOLDER)?;
        unsafe {
            let fd = check(libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC))?;
            let changes = Self(OwnedFd::from_raw_fd(fd));
            // A new device belongs to the administrator at first, and to the group a moment later.
            check(libc::inotify_add_watch(fd, folder.as_ptr(), libc::IN_CREATE | libc::IN_ATTRIB))?;
            Ok(changes)
        }
    }

    fn take(&self) {
        let mut buffer = [0u8; 4096];
        unsafe { while libc::read(self.0.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) > 0 {} }
    }
}
