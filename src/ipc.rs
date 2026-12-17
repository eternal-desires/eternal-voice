//! The window talks to the background app over a named pipe: one request, one answer, repeat.

use crate::app::App;
use crate::model::{Command, Request, Response};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::windows::io::FromRawHandle;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::*;
use windows::core::HSTRING;

fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!(r"\\.\pipe\eternal-voice-{user}{}", crate::instance())
}

/// The listening end. Holding it is also what makes this the only running copy.
pub struct Server(File);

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

fn create(first: bool) -> Result<File> {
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

fn accept(pipe: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    let h = windows::Win32::Foundation::HANDLE(pipe.as_raw_handle());
    match unsafe { ConnectNamedPipe(h, None) } {
        Ok(()) => true,
        // The client was faster than us, which is fine.
        Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
    }
}

fn serve(mut pipe: File, app: Arc<App>) {
    let mut window = false;
    while let Ok(request) = receive::<Request>(&mut pipe) {
        window |= request.window;
        if send(&mut pipe, &app.handle(request)).is_err() {
            break;
        }
    }
    if window {
        app.window_closed();
    }
}

fn send(pipe: &mut File, message: &impl serde::Serialize) -> Result<()> {
    let body = serde_json::to_vec(message)?;
    let mut packet = Vec::with_capacity(body.len() + 4);
    packet.extend((body.len() as u32).to_le_bytes());
    packet.extend(body);
    pipe.write_all(&packet)
}

fn receive<T: serde::de::DeserializeOwned>(pipe: &mut File) -> Result<T> {
    let mut len = [0; 4];
    pipe.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len);
    if len > 64 << 20 {
        return Err(Error::new(ErrorKind::InvalidData, "message too long"));
    }
    let mut body = vec![0; len as usize];
    pipe.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

pub struct Client(File);

impl Client {
    /// `None` when Eternal Voice isn't running.
    pub fn connect() -> Option<Self> {
        let name = pipe_name();
        loop {
            match File::options().read(true).write(true).open(&name) {
                Ok(pipe) => return Some(Self(pipe)),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return None,
            }
        }
    }

    /// Keeps trying for a while, for when Eternal Voice is only just starting.
    pub fn wait(limit: Duration) -> Option<Self> {
        let start = Instant::now();
        loop {
            match Self::connect() {
                None if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
                result => return result,
            }
        }
    }

    pub fn ask(&mut self, request: &Request) -> Result<Response> {
        send(&mut self.0, request)?;
        receive(&mut self.0)
    }

    pub fn tell(&mut self, command: Command) -> Result<Response> {
        // Asking only for news since the end of time keeps the answer small.
        let quiet = Request { seen_notice: u64::MAX, ..Default::default() };
        self.ask(&Request { commands: vec![command], ..quiet })
    }
}
