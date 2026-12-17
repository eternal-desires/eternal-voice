//! Keeps the window in step with the background app without ever making it wait.

use crate::ipc::Client;
use crate::model::*;
use eframe::egui;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Mail {
    outgoing: Vec<Command>,
    config: Option<Config>,
    status: Option<Status>,
    notices: Vec<Notice>,
    typing: bool,
    /// The window changed something, so a config sent before that is out of date.
    stale: bool,
    slow: bool,
    gone: bool,
}

#[derive(Clone)]
pub struct Link(Arc<(Mutex<Mail>, Condvar)>);

/// What arrived since the last frame.
#[derive(Default)]
pub struct News {
    pub config: Option<Config>,
    pub status: Option<Status>,
    pub notices: Vec<Notice>,
    /// The background app quit.
    pub gone: bool,
}

impl Link {
    /// Connects and waits for the first answer, so that the first frame already has content.
    pub fn open(ctx: &egui::Context) -> Option<(Self, Config, Status)> {
        let mut client = Client::wait(Duration::from_secs(5))?;
        let first = client.ask(&Request { window: true, ..Default::default() }).ok()?;
        let seen_notice = first.notices.last().map_or(0, |n| n.id);
        let mail = Mail { notices: first.notices, ..Default::default() };
        let link = Self(Arc::new((Mutex::new(mail), Condvar::new())));
        let (worker, ctx) = (link.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("link".into())
            .spawn(move || worker.run(client, first.revision, seen_notice, ctx))
            .ok()?;
        Some((link, first.config?, first.status))
    }

    pub fn send(&self, command: Command) {
        let (mail, wake) = &*self.0;
        let mut m = mail.lock().unwrap();
        m.outgoing.push(command);
        m.config = None;
        m.stale = true;
        wake.notify_one();
    }

    pub fn news(&self, typing: bool, slow: bool) -> News {
        let mut m = self.0.0.lock().unwrap();
        (m.typing, m.slow) = (typing, slow);
        News {
            config: m.config.take(),
            status: m.status.take(),
            notices: std::mem::take(&mut m.notices),
            gone: m.gone,
        }
    }

    fn run(self, mut client: Client, mut seen: u64, mut seen_notice: u64, ctx: egui::Context) {
        let (mail, wake) = &*self.0;
        let mut last = Status::default();
        loop {
            let request = {
                let mut m = mail.lock().unwrap();
                if m.outgoing.is_empty() {
                    let pause = Duration::from_millis(if m.slow { 120 } else { 33 });
                    m = wake.wait_timeout(m, pause).unwrap().0;
                }
                if std::mem::take(&mut m.stale) {
                    seen = 0;
                }
                let commands = std::mem::take(&mut m.outgoing);
                Request { commands, window: true, typing: m.typing, seen, seen_notice }
            };
            let Ok(response) = client.ask(&request) else {
                mail.lock().unwrap().gone = true;
                return ctx.request_repaint();
            };
            let mut m = mail.lock().unwrap();
            let mut changed = !response.notices.is_empty() || response.status != last;
            // If the window has changed something since asking, this config predates it.
            if let Some(config) = response.config
                && !m.stale
            {
                m.config = Some(config);
                seen = response.revision;
                changed = true;
            }
            seen_notice = response.notices.last().map_or(seen_notice, |n| n.id);
            m.notices.extend(response.notices);
            m.status = Some(response.status.clone());
            last = response.status;
            drop(m);
            if changed {
                ctx.request_repaint();
            }
        }
    }
}
