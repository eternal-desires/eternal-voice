//! Thin, safe wrappers around one stream to or from the sound server.

use super::server::{Error, PATIENCE, Result, Server};
use libpulse_binding as pulse;
use pulse::def::BufferAttr;
use pulse::proplist::Proplist;
use pulse::sample::{Format, Spec};
use pulse::stream::{FlagSet, PeekResult, SeekMode, State, Stream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Instant;

pub const RATE: u32 = 48_000;

/// For waiting without an end.
pub const INFINITE: u32 = u32::MAX;

/// Something to wait for. Whoever notices it resets it.
pub struct Event(OwnedFd);

impl Event {
    pub fn new() -> Result<Self> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn set(&self) {
        let one = 1u64;
        unsafe { libc::write(self.0.as_raw_fd(), (&raw const one).cast(), 8) };
    }

    pub fn wait(&self, ms: u32) -> bool {
        wait_for([self], ms);
        self.take()
    }

    /// Whether it was set. It no longer is after this.
    fn take(&self) -> bool {
        let mut count = 0u64;
        unsafe { libc::read(self.0.as_raw_fd(), (&raw mut count).cast(), 8) == 8 }
    }
}

/// Returns once one of them is set, or after this many milliseconds.
fn wait_for<const N: usize>(events: [&Event; N], ms: u32) {
    let mut fds = events.map(|e| libc::pollfd { fd: e.0.as_raw_fd(), events: libc::POLLIN, revents: 0 });
    let start = Instant::now();
    loop {
        let left = (ms as u128).saturating_sub(start.elapsed().as_millis()).min(i32::MAX as u128) as i32;
        let left = if ms == INFINITE { -1 } else { left };
        let result = unsafe { libc::poll(fds.as_mut_ptr(), N as libc::nfds_t, left) };
        // A signal can end the wait early.
        if result >= 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return;
        }
    }
}

/// Waits for either event. True when it was the device asking for audio, or for too long.
pub fn wait_for_device(device: &Event, kick: &Event) -> bool {
    wait_for([device, kick], 250);
    device.take() || !kick.take()
}

/// Bytes in this many milliseconds.
const fn bytes(ms: u32, channels: u8) -> u32 {
    RATE / 1000 * ms * 4 * channels as u32
}

/// What both kinds of stream have in common.
struct Line {
    server: Server,
    /// Only empty while this is being dropped.
    stream: Option<Stream>,
    ready: Arc<Event>,
    samples: Vec<f32>,
}

impl Line {
    /// Opens a stream. 32-bit float at 48 kHz, which the sound server converts to and from whatever
    /// the device really uses.
    fn open(id: &str, name: &str, channels: u8, connect: impl FnOnce(&mut Stream) -> std::result::Result<(), pulse::error::PAErr>) -> Result<Self> {
        let mut server = Server::connect()?;
        let ready = Arc::new(Event::new()?);
        let spec = Spec { format: Format::FLOAT32NE, channels, rate: RATE };
        let stream = server.with(|context| {
            let failed = || Error::new("Can't make a stream");
            let mut about = Proplist::new().ok_or_else(failed)?;
            // The app has its own volumes and its own choice of devices.
            for key in ["state.restore-props", "state.restore-target"] {
                let _ = about.set_str(key, "false");
            }
            let mut stream = Stream::new_with_proplist(context, name, &spec, None, &mut about).ok_or_else(failed)?;
            let wake = || {
                let ready = ready.clone();
                move || ready.set()
            };
            let (wanted, arrived) = (wake(), wake());
            stream.set_state_callback(Some(Box::new(wake())));
            stream.set_write_callback(Some(Box::new(move |_| wanted())));
            stream.set_read_callback(Some(Box::new(move |_| arrived())));
            connect(&mut stream)?;
            Ok::<_, Error>(stream)
        })?;
        let mut line = Self { server, stream: Some(stream), ready, samples: Vec::new() };
        let start = Instant::now();
        loop {
            let (state, device, why) = line.with_any(|s| (s.get_state(), s.get_device_name()), |c| c.errno());
            match state {
                // If the device has just gone, the sound server may have picked another one. The
                // microphone must never end up in the speakers that way.
                State::Ready if device.as_deref() != Some(id) => return Err(Error::new("The device isn't there")),
                State::Ready => return Ok(line),
                State::Failed | State::Terminated => return Err(why.into()),
                _ if start.elapsed() > PATIENCE => return Err(Error::new("The device doesn't answer")),
                _ => line.ready.wait(100),
            };
        }
    }

    fn with_any<A, B, C>(&mut self, f: impl FnOnce(&mut Stream) -> (A, B), why: impl FnOnce(&pulse::context::Context) -> C) -> (A, B, C) {
        let stream = self.stream.as_mut().expect("it's only empty at the very end");
        self.server.with(|c| {
            let (a, b) = f(stream);
            (a, b, why(c))
        })
    }

    /// Lets `f` use the stream, unless it's broken. Nothing may be asked of a broken one.
    fn with<T>(&mut self, f: impl FnOnce(&mut Stream) -> Result<T>) -> Result<T> {
        let stream = self.stream.as_mut().expect("it's only empty at the very end");
        self.server.with(|c| match stream.get_state() {
            State::Ready => f(stream),
            _ if c.errno().0 != 0 => Err(c.errno().into()),
            _ => Err(Error::new("The device is gone")),
        })
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let stream = self.stream.take();
        self.server.with(|_| {
            if let Some(mut stream) = stream {
                stream.set_state_callback(None);
                stream.set_write_callback(None);
                stream.set_read_callback(None);
            }
        });
    }
}

/// Without `DONT_MOVE`, a stream whose device goes away would carry on in another one.
const FLAGS: FlagSet = FlagSet::DONT_MOVE.union(FlagSet::ADJUST_LATENCY);

/// Plays interleaved stereo to one device.
pub struct Playback {
    line: Line,
    pub ready: Arc<Event>,
    running: bool,
}

impl Playback {
    pub fn open(id: &str) -> Result<Self> {
        let buffer = BufferAttr {
            maxlength: u32::MAX,
            tlength: bytes(30, 2),
            prebuf: u32::MAX,
            minreq: bytes(10, 2),
            fragsize: u32::MAX,
        };
        let flags = FLAGS.union(FlagSet::START_CORKED);
        let line = Line::open(id, "Sounds", 2, |s| s.connect_playback(Some(id), Some(&buffer), flags, None, None))?;
        Ok(Self { ready: line.ready.clone(), line, running: false })
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn start(&mut self) -> Result<()> {
        if !self.running {
            self.line.with(|s| {
                s.uncork(None);
                Ok(())
            })?;
            self.running = true;
        }
        Ok(())
    }

    /// Stops the device, so it costs nothing.
    pub fn stop(&mut self) -> Result<()> {
        if self.running {
            self.running = false;
            self.line.with(|s| {
                s.cork(None);
                s.flush(None);
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Lets `f` fill whatever room the device has right now.
    pub fn fill(&mut self, f: impl FnOnce(&mut [f32])) -> Result<()> {
        let room = self.line.with(|s| Ok(s.writable_size().unwrap_or(0) / 8))?;
        if room == 0 {
            return Ok(());
        }
        let mut samples = std::mem::take(&mut self.line.samples);
        samples.clear();
        samples.resize(room * 2, 0.0);
        f(&mut samples);
        let data = unsafe { std::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), samples.len() * 4) };
        let written = self.line.with(|s| Ok(s.write_copy(data, 0, SeekMode::Relative)?));
        self.line.samples = samples;
        written
    }
}

/// Records mono from one device.
pub struct Capture {
    line: Line,
    pub ready: Arc<Event>,
}

impl Capture {
    pub fn open(id: &str) -> Result<Self> {
        let buffer = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: bytes(10, 1),
        };
        let line = Line::open(id, "Microphone", 1, |s| s.connect_record(Some(id), Some(&buffer), FLAGS))?;
        Ok(Self { ready: line.ready.clone(), line })
    }

    /// Hands over everything recorded since the last call.
    pub fn read(&mut self, mut f: impl FnMut(&[f32])) -> Result<()> {
        let mut samples = std::mem::take(&mut self.line.samples);
        let result = loop {
            samples.clear();
            let more = self.line.with(|s| {
                match s.peek()? {
                    PeekResult::Empty => return Ok(false),
                    PeekResult::Hole(len) => samples.resize(len / 4, 0.0),
                    PeekResult::Data(data) => {
                        samples.extend(data.as_chunks::<4>().0.iter().map(|b| f32::from_ne_bytes(*b)));
                    }
                }
                s.discard()?;
                Ok(true)
            });
            match more {
                Ok(true) => f(&samples),
                Ok(false) => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        self.line.samples = samples;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn events_wake_whoever_waits_and_only_once() {
        let event = Arc::new(Event::new().unwrap());
        assert!(!event.wait(1));
        event.set();
        event.set();
        assert!(event.wait(0));
        assert!(!event.wait(0), "it was noticed already");
        let other = event.clone();
        let waker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            other.set();
        });
        assert!(event.wait(INFINITE));
        waker.join().unwrap();
    }

    #[test]
    fn the_device_comes_before_the_kick() {
        let (device, kick) = (Event::new().unwrap(), Event::new().unwrap());
        kick.set();
        assert!(!wait_for_device(&device, &kick));
        device.set();
        kick.set();
        assert!(wait_for_device(&device, &kick));
        assert!(!wait_for_device(&device, &kick), "the kick is still waiting");
        assert!(wait_for_device(&device, &kick), "it took too long");
    }
}
