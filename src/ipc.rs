//! The window talks to the background app over a named pipe, or a socket on Linux: one request, one
//! answer, repeat.

use crate::app::App;
use crate::model::{Command, Request, Response};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod pipe;
#[cfg(windows)]
use pipe as sys;
#[cfg(target_os = "linux")]
mod socket;
#[cfg(target_os = "linux")]
use socket as sys;

pub use sys::Server;
use sys::Pipe;

fn serve(mut pipe: Pipe, app: Arc<App>) {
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

fn send(pipe: &mut Pipe, message: &impl serde::Serialize) -> Result<()> {
    let body = serde_json::to_vec(message)?;
    let mut packet = Vec::with_capacity(body.len() + 4);
    packet.extend((body.len() as u32).to_le_bytes());
    packet.extend(body);
    pipe.write_all(&packet)
}

fn receive<T: serde::de::DeserializeOwned>(pipe: &mut Pipe) -> Result<T> {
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

pub struct Client(Pipe);

impl Client {
    /// `None` when Eternal Voice isn't running.
    pub fn connect() -> Option<Self> {
        sys::connect().map(Self)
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
