//! Thin, safe wrappers around one WASAPI shared-mode stream.

use super::devices;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Result;

pub const RATE: u32 = 48_000;

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

/// An auto-reset event that closes itself.
pub struct Event(pub HANDLE);

unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    pub fn new() -> Result<Self> {
        Ok(Self(unsafe { CreateEventW(None, false, false, None)? }))
    }
    pub fn set(&self) {
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(self.0);
        }
    }
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 32-bit float at 48 kHz. Windows converts to and from whatever the device really uses.
fn format(channels: u16) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: channels,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4 * channels as u32,
        nBlockAlign: 4 * channels,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

fn client(id: &str, channels: u16, ready: &Event) -> Result<IAudioClient> {
    unsafe {
        let device = devices::open(&devices::enumerator()?, id)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | AUDCLNT_STREAMFLAGS_NOPERSIST,
            0,
            0,
            &format(channels),
            None,
        )?;
        client.SetEventHandle(ready.0)?;
        Ok(client)
    }
}

/// Plays interleaved stereo to one device.
pub struct Playback {
    client: IAudioClient,
    render: IAudioRenderClient,
    pub ready: Event,
    frames: u32,
    running: bool,
}

impl Playback {
    pub fn open(id: &str) -> Result<Self> {
        let ready = Event::new()?;
        let client = client(id, 2, &ready)?;
        unsafe {
            let render = client.GetService()?;
            let frames = client.GetBufferSize()?;
            Ok(Self { client, render, ready, frames, running: false })
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn start(&mut self) -> Result<()> {
        if !self.running {
            unsafe { self.client.Start()? };
            self.running = true;
        }
        Ok(())
    }

    /// Stops the device, so it costs nothing and no longer keeps the PC awake.
    pub fn stop(&mut self) -> Result<()> {
        if self.running {
            self.running = false;
            unsafe {
                self.client.Stop()?;
                self.client.Reset()?;
            }
        }
        Ok(())
    }

    /// Lets `f` fill whatever room the device has right now.
    pub fn fill(&mut self, f: impl FnOnce(&mut [f32])) -> Result<()> {
        unsafe {
            let room = self.frames - self.client.GetCurrentPadding()?;
            if room == 0 {
                return Ok(());
            }
            let data = self.render.GetBuffer(room)? as *mut f32;
            let buf = std::slice::from_raw_parts_mut(data, room as usize * 2);
            buf.fill(0.0);
            f(buf);
            self.render.ReleaseBuffer(room, 0)
        }
    }
}

/// Records mono from one device.
pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    pub ready: Event,
}

impl Capture {
    pub fn open(id: &str) -> Result<Self> {
        let ready = Event::new()?;
        let client = client(id, 1, &ready)?;
        unsafe {
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, ready })
        }
    }

    /// Hands over everything recorded since the last call.
    pub fn read(&mut self, mut f: impl FnMut(&[f32])) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let frames_n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    const QUIET: [f32; 480] = [0.0; 480];
                    let mut left = frames_n;
                    while left > 0 {
                        let n = left.min(QUIET.len());
                        f(&QUIET[..n]);
                        left -= n;
                    }
                } else {
                    f(std::slice::from_raw_parts(data as *const f32, frames_n));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
            Ok(())
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
