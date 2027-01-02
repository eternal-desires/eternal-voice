//! Updates. Releases only carry a version for Windows so far, so on Linux this leads to their page
//! instead of installing anything.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The page of the newest release.
pub const PAGE: &str = "https://github.com/eternal-desires/eternal-voice/releases/latest";

#[derive(Clone, Copy)]
pub enum Ask {
    Check,
    Install,
}

pub fn ask(what: Ask) {
    match what {
        Ask::Check | Ask::Install => crate::window::open_url(PAGE),
    }
}
