//! The pipe on Windows.

use super::serve;
use crate::app::App;
use std::fs::File;
use std::io::{Error, Result};
use std::os::windows::io::FromRawHandle;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::*;
use windows::core::HSTRING;

pub type Pipe = File;

fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!(r"\\.\pipe\eternal-voice-{user}{}", crate::instance())
}

/// The listening end. Holding it is also what makes this the only running copy.
pub struct Server(Pipe);

impl Server {
    /// Fails when another copy of Eternal Voice is already running.
    pub fn claim() -> Option<Self> {
        create(true).ok().map(Self)
    }

    pub fn run(self, app: Arc<App>) {
        let mut next = Some(self.0);
        let _ = std::thread::Builder::new().name("pipe".into()).spawn(move || {
            loop {
                let pipe = match next.take().map_or_else(|| create(false), Ok) {
                    Ok(p) => p,
                    Err(e) => {
                        crate::log!("pipe: {e}");
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                };
                if !accept(&pipe) {
                    continue;
                }
                // Have the next one ready before talking to this client, so nobody finds it missing.
                next = create(false).ok();
                let app = app.clone();
                let _ = std::thread::Builder::new()
                    .name("client".into())
                    .spawn(move || serve(pipe, app));
            }
        });
    }
}

fn create(first: bool) -> Result<Pipe> {
    let mut access = PIPE_ACCESS_DUPLEX;
    if first {
        access |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    unsafe {
        let name = HSTRING::from(pipe_name());
        let h = CreateNamedPipeW(&name, access, mode, PIPE_UNLIMITED_INSTANCES, 65536, 65536, 0, None);
        if h == INVALID_HANDLE_VALUE {
            return Err(Error::last_os_error());
        }
        Ok(File::from_raw_handle(h.0))
    }
}

fn accept(pipe: &Pipe) -> bool {
    use std::os::windows::io::AsRawHandle;
    let h = windows::Win32::Foundation::HANDLE(pipe.as_raw_handle());
    match unsafe { ConnectNamedPipe(h, None) } {
        Ok(()) => true,
        // The client was faster than us, which is fine.
        Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
    }
}

pub fn connect() -> Option<Pipe> {
    let name = pipe_name();
    loop {
        match File::options().read(true).write(true).open(&name) {
            Ok(pipe) => return Some(pipe),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return None,
        }
    }
}
