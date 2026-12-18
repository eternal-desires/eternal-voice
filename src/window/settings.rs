//! The settings page.

use super::editor::section;
use super::look::*;
use super::widgets::*;
use super::{View, Window, apply_theme};
use crate::audio::devices::Device;
use crate::model::*;
use eframe::egui::{self, RichText, Ui};

impl Window {
    pub(super) fn settings(&mut self, ui: &mut Ui, look: &Look) {
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            if icon_button(ui, look, icon::BACK, "Back to your sounds").clicked() {
                self.view = View::Board;
            }
            ui.label(RichText::new("Settings").font(bold(24.0)));
        });
        let before = self.config.settings.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(520.0);
            let devices = self.status.info.devices.clone();
            let info = self.status.info.clone();
            let s = &mut self.config.settings;

            group(ui, "Sound devices");
            section(ui, "Your microphone");
            let mics: Vec<&Device> = devices.inputs.iter().filter(|d| !d.is_cable()).collect();
            pick(ui, "mic", &mut s.mic, &mics, info.mic.as_deref());
            ui.add_space(10.0);
            switch(
                ui,
                look,
                &mut s.noise_reduction,
                "Reduce background noise",
                "Takes fans, hum and typing out of your microphone. Others hear you 30 ms later.",
            );
            ui.add_space(6.0);
            switch(ui, look, &mut s.noise_gate, "Noise gate", "Silences your microphone while you aren't talking.");
            if s.noise_gate {
                ui.add_space(2.0);
                let default = denoise::gate::DEFAULT_THRESHOLD_DB;
                slider(ui, look, "Noise gate level", &mut s.gate_level, GATE_LOWEST..=0.0, default);
                let level = format!(
                    "{:.0} dB. Raise it if noise still gets through, lower it if the start of your words gets cut off.",
                    s.gate_level
                );
                caption(ui, look, &level);
            }
            section(ui, "Virtual microphone");
            // Cables come first. Real speakers are only here in case a cable isn't recognised.
            let mut outputs: Vec<&Device> = devices.outputs.iter().collect();
            outputs.sort_by_key(|d| !d.is_cable());
            pick(ui, "cable", &mut s.cable, &outputs, info.cable.as_deref());
            caption(ui, look, "Eternal Voice plays your voice and sounds into this. Other apps record from its other end.");
            if info.cable.as_ref().is_some_and(|name| name.contains("VB-Audio")) {
                let text = RichText::new("VB-CABLE by VB-Audio is donationware. Support it at www.vb-cable.com").font(regular(12.5));
                if ui.link(text).clicked() {
                    super::system::open_url(crate::cable::HOME);
                }
            } else if info.cable.as_ref().is_none_or(|name| name.contains("Voicemod")) {
                let about = "Voicemod turns its own off when it closes, and takes it along when you uninstall it. \
                             VB-CABLE by VB-Audio comes with Eternal Voice and stays.";
                if info.cable.is_some() {
                    caption(ui, look, about);
                }
                ui.add_space(4.0);
                if button(None, "Install VB-CABLE", Kind::Plain).show(ui, look).clicked() {
                    crate::cable::offer_in_background();
                }
            }
            section(ui, "Your headphones");
            let speakers: Vec<&Device> = devices.outputs.iter().filter(|d| !d.is_cable()).collect();
            pick(ui, "monitor", &mut s.monitor, &speakers, info.monitor.as_deref());
            ui.add_space(10.0);
            switch(ui, look, &mut s.hear_mic, "Hear your own voice", "Useful for checking how you sound. Wear headphones, or it will echo.");
            ui.add_space(6.0);
            switch(
                ui,
                look,
                &mut s.always_on,
                "Keep the microphone open all the time",
                "Normally Eternal Voice only opens it while an app is listening. Turn this on if an app can't hear you.",
            );
            ui.add_space(6.0);
            switch(
                ui,
                look,
                &mut s.even_loudness,
                "Even out loudness",
                "Makes quiet sounds louder and loud ones quieter, so they all play at about the same level.",
            );

            group(ui, "Keybinds");
            ui.add_space(6.0);
            switch(ui, look, &mut s.binds_on, "Use keybinds", "");
            ui.add_space(6.0);
            switch(
                ui,
                look,
                &mut s.binds_everywhere,
                "Use keybinds from every board",
                "Otherwise only the selected board's sounds respond, so boards can share the same keys.",
            );
            let (stop_all, mute_mic) = (s.stop_all, s.mute_mic);
            section(ui, "Stop all sounds");
            self.bind_button(ui, look, BindTarget::StopAll, stop_all);
            section(ui, "Mute your microphone");
            self.bind_button(ui, look, BindTarget::MuteMic, mute_mic);
            caption(ui, look, "Keybinds can't reach a game that runs as administrator unless Eternal Voice does too.");

            group(ui, "Starting up");
            ui.add_space(6.0);
            let mut on = self.status.start_with_windows;
            let took = format!("It was ready {:.0} ms after it launched this time.", self.status.ready_in);
            if switch(ui, look, &mut on, "Start with Windows", &took) {
                self.status.start_with_windows = on;
                self.link.send(Command::StartWithWindows(on));
            }

            group(ui, "Updates");
            ui.add_space(6.0);
            switch(
                ui,
                look,
                &mut self.config.settings.auto_update,
                "Update automatically",
                "Looks for a new version on GitHub once a day and installs it when no app is listening to you.",
            );
            ui.add_space(8.0);
            self.updates(ui, look);

            group(ui, "Appearance");
            ui.add_space(6.0);
            let options =
                [(Theme::System, "Match Windows"), (Theme::Light, "Light"), (Theme::Dark, "Dark")];
            if choice(ui, look, &mut self.config.settings.theme, &options) {
                apply_theme(ui.ctx(), self.config.settings.theme);
            }
            ui.add_space(24.0);
        });
        if self.config.settings != before {
            self.change_settings();
        }
    }

    /// Says what version this is, and offers to look for a newer one or to install it.
    fn updates(&mut self, ui: &mut Ui, look: &Look) {
        let current = crate::update::VERSION;
        let text = match &self.status.update {
            Update::Unknown => format!("This is version {current}."),
            Update::Checking => "Looking for a new version…".into(),
            Update::Newest => format!("Version {current} is the newest one."),
            Update::Available(new) => format!("Version {new} is out. You have {current}."),
            Update::Downloading(new, part) => format!("Downloading version {new}: {:.0}%", part * 100.0),
            Update::Ready(new) => format!(
                "Version {new} is downloaded. It goes in once this window is closed and no app is listening, \
                 or right now if you like."
            ),
            Update::Failed(why) => why.clone(),
        };
        ui.label(RichText::new(text).font(regular(14.0)));
        let offer = matches!(self.status.update, Update::Available(_) | Update::Ready(_));
        if offer {
            caption(ui, look, "Updating stops all sounds and cuts your voice off for about a second.");
        }
        let busy = matches!(self.status.update, Update::Checking | Update::Downloading(..));
        ui.add_space(4.0);
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                if offer {
                    if button(None, "Update now", Kind::Main).show(ui, look).clicked() {
                        self.link.send(Command::InstallUpdate);
                    }
                    if button(None, "What's new", Kind::Plain).show(ui, look).clicked() {
                        super::system::open_url(crate::update::PAGE);
                    }
                } else if button(None, "Check for updates", Kind::Plain).show(ui, look).clicked() {
                    self.link.send(Command::CheckForUpdates);
                }
            });
        });
    }
}

fn group(ui: &mut Ui, title: &str) {
    ui.add_space(20.0);
    ui.label(RichText::new(title).font(bold(18.0)));
}

/// A device menu. Its first entry leaves the choice to Eternal Voice and says what that comes to.
fn pick(ui: &mut Ui, id: &str, chosen: &mut Option<String>, devices: &[&Device], in_use: Option<&str>) {
    let automatic = match in_use {
        Some(name) if chosen.is_none() => format!("Automatic: {name}"),
        _ => "Automatic".to_string(),
    };
    let current = match chosen {
        None => automatic.clone(),
        Some(id) => match devices.iter().find(|d| d.id == *id) {
            Some(d) => d.name.clone(),
            None => "Unplugged, using the automatic choice for now".into(),
        },
    };
    let width = ui.available_width();
    egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(current).show_ui(ui, |ui| {
        ui.selectable_value(chosen, None, automatic);
        for d in devices {
            ui.selectable_value(chosen, Some(d.id.clone()), &d.name);
        }
    });
}
