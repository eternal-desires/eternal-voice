//! The pipe on Linux, which is a socket in the folder that only this user can open.

use super::serve;
use crate::app::App;
use std::fs::File;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub type Pipe = UnixStream;

fn path(ending: &str) -> PathBuf {
    // Without a folder from the system, the one with the sounds is private as well.
    let folder = std::env::var_os("XDG_RUNTIME_DIR").filter(|f| !f.is_empty());
    let folder = folder.map_or_else(crate::data_dir, PathBuf::from);
    folder.join(format!("eternal-voice{}.{ending}", crate::instance()))
}

/// The listening end. Holding it is also what makes this the only running copy.
pub struct Server {
    socket: UnixListener,
    /// Linux lets go of it even if the app crashes. The socket's file would stay.
    lock: File,
}

impl Server {
    /// Fails when another copy of Eternal Voice is already running.
    pub fn claim() -> Option<Self> {
        let lock = path("lock");
        let _ = std::fs::create_dir_all(lock.parent()?);
        let lock = File::options().create(true).truncate(false).write(true).open(lock).ok()?;
        lock.try_lock().ok()?;
        let at = path("sock");
        let _ = std::fs::remove_file(&at);
        Some(Self { socket: UnixListener::bind(at).ok()?, lock })
    }

    pub fn run(self, app: Arc<App>) {
        let _ = std::thread::Builder::new().name("pipe".into()).spawn(move || {
            let Self { socket, lock: _lock } = self;
            loop {
                let pipe = match socket.accept() {
                    Ok((pipe, _)) => pipe,
                    Err(e) => {
                        crate::log!("pipe: {e}");
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                };
                let app = app.clone();
                let _ = std::thread::Builder::new()
                    .name("client".into())
                    .spawn(move || serve(pipe, app));
            }
        });
    }
}

pub fn connect() -> Option<Pipe> {
    UnixStream::connect(path("sock")).ok()
}
