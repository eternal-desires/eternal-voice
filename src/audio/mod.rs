pub mod clip;
pub mod decode;
pub mod devices;
pub mod engine;
pub mod mixer;
pub mod resample;
pub mod ring;
#[cfg(target_os = "linux")]
#[path = "linux/server.rs"]
mod server;
#[cfg_attr(target_os = "linux", path = "linux/sessions.rs")]
pub mod sessions;
#[cfg_attr(target_os = "linux", path = "linux/stream.rs")]
pub mod stream;

#[cfg(target_os = "linux")]
pub use server::{Error, Result};
#[cfg(windows)]
pub use windows::core::{Error, Result};
