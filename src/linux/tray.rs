//! The tray icon. Desktops with a tray ask for its picture and its menu, and draw both themselves.

use super::open_window;
use crate::app::{App, Nudge};
use crate::icon;
use crate::model::Command;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{Icon, MenuItem, OfflineReason, ToolTip, current_xdg_activation_token};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

pub struct Tray {
    app: Arc<App>,
    nudge: Sender<Nudge>,
}

/// Puts the icon there. Starting with the desktop can mean starting before its tray, which then
/// shows it once it's ready.
pub fn show(app: Arc<App>, nudge: Sender<Nudge>) -> Option<Handle<Tray>> {
    match (Tray { app, nudge }).assume_sni_available(true).spawn() {
        Ok(tray) => Some(tray),
        Err(e) => {
            crate::log!("no tray icon: {e}");
            None
        }
    }
}

impl Tray {
    fn open(&self) {
        // The desktop's permission to take the focus can arrive a little after the click.
        let token = (0..20).find_map(|_| {
            let token = current_xdg_activation_token();
            if token.is_none() {
                std::thread::sleep(Duration::from_millis(1));
            }
            token
        });
        open_window(&self.app, token);
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        format!("eternal-voice{}", crate::instance())
    }

    fn title(&self) -> String {
        "Eternal Voice".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let (muted, _, style) = self.app.tray_state();
        let draw = |size: usize| {
            let mut pixels = icon::render_style(size, muted, style as usize);
            // It wants the transparency first.
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.rotate_right(1));
            Icon { width: size as i32, height: size as i32, data: pixels }
        };
        [16, 22, 24, 32, 48, 64].map(draw).into()
    }

    fn tool_tip(&self) -> ToolTip {
        let title = match self.app.tray_state() {
            (true, ..) => "Eternal Voice: your microphone is muted",
            (_, false, _) => "Eternal Voice: keybinds are off",
            _ => "Eternal Voice",
        };
        ToolTip { title: title.into(), ..Default::default() }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.open();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let (muted, binds_on, _) = self.app.tray_state();
        let item = |label: &str, run: fn(&mut Self)| {
            StandardItem { label: label.into(), activate: Box::new(run), ..Default::default() }.into()
        };
        let check = |label: &str, checked: bool, run: fn(&mut Self)| {
            CheckmarkItem { label: label.into(), checked, activate: Box::new(run), ..Default::default() }.into()
        };
        vec![
            item("Open Eternal Voice", |t| t.open()),
            MenuItem::Separator,
            item("Stop all sounds", |t| t.app.run(Command::StopAll)),
            check("Mute microphone", muted, |t| t.app.change_settings(|s| s.mic_muted = !s.mic_muted)),
            check("Keybinds", binds_on, |t| t.app.change_settings(|s| s.binds_on = !s.binds_on)),
            MenuItem::Separator,
            item("Quit", |t| {
                let _ = t.nudge.send(Nudge::Quit);
            }),
        ]
    }

    /// Without this, the icon would be given up on when the desktop's tray restarts.
    fn watcher_offline(&self, _reason: OfflineReason) -> bool {
        true
    }
}
