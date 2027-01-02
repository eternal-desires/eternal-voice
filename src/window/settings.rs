//! The settings page.

use super::editor::section;
use super::look::*;
use super::widgets::*;
use super::{View, Window};
use crate::audio::devices::Device;
use crate::model::*;
use eframe::egui::{self, CornerRadius, CursorIcon, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

impl Window {
    pub(super) fn settings(&mut self, ui: &mut Ui, look: &Look) {
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            // The modern layout has its sections on the left, so it needs no way back.
            if !look.modern && icon_button(ui, look, icon::BACK, "Back to your sounds").clicked() {
                self.view = View::Board;
            }
            ui.label(RichText::new("Settings").font(bold(24.0)));
        });
        let before = self.config.settings.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(if look.modern { 640.0 } else { 520.0 });
            self.group(ui, look, icon::VOLUME, "Sound devices", Self::devices);
            self.group(ui, look, icon::APPS, "App profiles", Self::profiles);
            self.group(ui, look, icon::KEYBOARD, "Keybinds", Self::keybinds);
            self.group(ui, look, icon::POWER, "Starting up", |this, ui, look| {
                ui.add_space(6.0);
                let mut on = this.status.start_with_windows;
                let took = format!("It was ready {:.0} ms after it launched this time.", this.status.ready_in);
                if switch(ui, look, &mut on, if cfg!(windows) { "Start with Windows" } else { "Start when you sign in" }, &took) {
                    this.status.start_with_windows = on;
                    this.link.send(Command::StartWithWindows(on));
                }
            });
            self.group(ui, look, icon::UPDATE, "Updates", |this, ui, look| {
                ui.add_space(6.0);
                if cfg!(windows) {
                    switch(
                        ui,
                        look,
                        &mut this.config.settings.auto_update,
                        "Update automatically",
                        "Looks for a new version on GitHub once a day and installs it when no app is listening to you.",
                    );
                    ui.add_space(8.0);
                }
                this.updates(ui, look);
            });
            self.group(ui, look, icon::COLORS, "Appearance", Self::appearance);
            ui.add_space(24.0);
        });
        if self.config.settings != before {
            self.change_settings();
        }
    }

    /// A titled part of the settings page. The modern layout puts each one on a card.
    fn group(&mut self, ui: &mut Ui, look: &Look, glyph: &str, title: &str, add: impl FnOnce(&mut Self, &mut Ui, &Look)) {
        if !look.modern {
            ui.add_space(20.0);
            ui.label(RichText::new(title).font(bold(18.0)));
            return add(self, ui, look);
        }
        ui.add_space(14.0);
        let edge = if look.oled { Stroke::new(1.0, look.line) } else { Stroke::NONE };
        Frame::new()
            .fill(look.raised)
            .stroke(edge)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin { left: 20, right: 20, top: 16, bottom: 20 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).font(icons(16.0)).color(look.accent));
                    ui.add_space(2.0);
                    ui.label(caps(title, 13.0, look.ink));
                });
                add(self, ui, look);
            });
    }

    fn devices(&mut self, ui: &mut Ui, look: &Look) {
        let devices = self.status.info.devices.clone();
        let mut info = self.status.info.clone();
        let in_use = self.profile_in_use().map(|p| p.name.clone());
        if in_use.is_some() {
            // What's in use now says nothing about the normal devices.
            (info.mic, info.monitor) = (None, None);
        }
        if !self.config.profiles.is_empty() {
            ui.add_space(6.0);
            // There's always a line here, so that the page doesn't jump when a profile starts or ends.
            caption(ui, look, &match in_use {
                Some(name) => format!("The profile {name} is in use. These are the normal devices, for when its app closes."),
                None => "These are the normal devices. A profile can change them while its app is open.".into(),
            });
        }
        let s = &mut self.config.settings;
        section(ui, look, "Your microphone");
        let mics: Vec<&Device> = devices.inputs.iter().filter(|d| !d.is_cable()).collect();
        pick(ui, "mic", &mut s.mic, &mics, info.mic.as_deref());
        ui.add_space(10.0);
        noise_settings(ui, look, &mut s.noise);
        section(ui, look, "Virtual microphone");
        // Cables come first. Real speakers are only here in case a cable isn't recognised.
        let mut outputs: Vec<&Device> = devices.outputs.iter().collect();
        outputs.sort_by_key(|d| !d.is_cable());
        pick(ui, "cable", &mut s.cable, &outputs, info.cable.as_deref());
        caption(ui, look, "Eternal Voice plays your voice and sounds into this. Other apps record from its other end.");
        #[cfg(target_os = "linux")]
        caption(ui, look, "Eternal Voice makes its own while it runs, so there's nothing to install.");
        #[cfg(windows)]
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
        section(ui, look, "Your headphones");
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
    }

    fn keybinds(&mut self, ui: &mut Ui, look: &Look) {
        let s = &mut self.config.settings;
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
        section(ui, look, "Stop all sounds");
        self.bind_button(ui, look, BindTarget::StopAll, stop_all);
        section(ui, look, "Mute your microphone");
        self.bind_button(ui, look, BindTarget::MuteMic, mute_mic);
        #[cfg(windows)]
        caption(ui, look, "Keybinds can't reach a game that runs as administrator unless Eternal Voice does too.");
        #[cfg(target_os = "linux")]
        if self.status.keys == Keys::Desktop {
            caption(
                ui,
                look,
                "Your desktop asks you about each new keybind, and then keeps those keys from all other apps. \
                 To share them instead, and to use mouse buttons and the number pad, add yourself to the group \
                 \"input\" and sign in again. Every program you run could read the keyboard then.",
            );
        }
    }

    fn appearance(&mut self, ui: &mut Ui, look: &Look) {
        section(ui, look, "Colors");
        let options =
            [(Theme::System, if cfg!(windows) { "Match Windows" } else { "Match the system" }), (Theme::Light, "Light"), (Theme::Dark, "Dark"), (Theme::Oled, "OLED")];
        if choice(ui, look, &mut self.config.settings.theme, &options) {
            self.restyle(ui.ctx());
        }
        if self.config.settings.theme == Theme::Oled {
            let text = match self.config.settings.accent {
                None => "Black, with white text and highlights. Black pixels are switched off on OLED screens.",
                Some(_) => "Black, with white text. Black pixels are switched off on OLED screens.",
            };
            caption(ui, look, text);
        }
        section(ui, look, "Theme color");
        self.accent_picker(ui, look);
        section(ui, look, "Layout");
        let mut layout = self.prefs.layout;
        if choice(ui, look, &mut layout, &[(Layout::Modern, "Modern"), (Layout::Classic, "Classic")]) {
            self.switch_layout(ui.ctx(), layout);
        }
        caption(ui, look, match layout {
            Layout::Modern => "Boards are tabs above your sounds, and the sound or board you pick stays open on the right.",
            Layout::Classic => "The original layout: boards on the left, volumes along the bottom.",
        });
        section(ui, look, "App icon");
        self.icon_picker(ui, look);
        caption(ui, look, if cfg!(windows) {
            "Shown in the taskbar, the tray and the app. The Start menu, and a taskbar pin made from it, keep the original."
        } else {
            "Shown in the app, the tray, the taskbar and the list of apps. The last two can take ten seconds to follow."
        });
    }

    /// The theme's own highlight colour, or one of the pad colours instead.
    fn accent_picker(&mut self, ui: &mut Ui, look: &Look) {
        let theirs = self.config.settings.accent;
        // What the theme uses when nothing is picked, to show on the first swatch.
        let own = super::look::look(ui.ctx(), Scheme { accent: None, ..self.scheme() }).highlight;
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            let choices = std::iter::once((None, "Default", own))
                .chain(THEME_COLORS.iter().enumerate().map(|(i, (name, color))| (Some(i as u8), *name, *color)));
            for (value, name, color) in choices {
                let (cell, r) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                let on = theirs == value;
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
                let p = ui.painter();
                p.circle_filled(cell.center(), 13.0, color);
                if value.is_none() {
                    // The default is marked with a ring, as it changes with the theme.
                    p.circle_stroke(cell.center(), 7.0, Stroke::new(2.0, ON_LED));
                }
                if on || r.hovered() {
                    let ink = if on { look.ink } else { look.ink_soft };
                    p.circle_stroke(cell.center(), 17.0, Stroke::new(2.0, ink));
                }
                if r.has_focus() {
                    p.rect_stroke(cell, 8.0, Stroke::new(2.0, look.ink), StrokeKind::Inside);
                }
                let tip = if value.is_none() { "The theme's own color" } else { name };
                if r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
                    picked = Some(value);
                }
            }
        });
        if let Some(value) = picked {
            self.config.settings.accent = value;
            self.restyle(ui.ctx());
        }
        caption(ui, look, match look.modern {
            true => "Colors switches, buttons, sliders and the selected tab. Each board keeps its own color.",
            false => "Colors highlights, such as a keybind that's waiting for a key. Each board keeps its own color.",
        });
    }

    /// Every style of the icon, to pick one like in Discord's settings.
    fn icon_picker(&mut self, ui: &mut Ui, look: &Look) {
        if self.icon_styles.is_empty() {
            // Drawing every style takes a few milliseconds, so it waits until the picker is on screen.
            let width = ui.available_width();
            let rows = crate::icon::STYLES.len().div_ceil((((width + 6.0) / 62.0) as usize).max(1));
            let size = Vec2::new(width, rows as f32 * 62.0 - 6.0);
            if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, size)) {
                ui.allocate_space(size);
                return;
            }
            self.icon_styles = (0..crate::icon::STYLES.len())
                .map(|i| {
                    let pixels = crate::icon::render_style(96, false, i);
                    let image = egui::ColorImage::from_rgba_unmultiplied([96, 96], &pixels);
                    ui.ctx().load_texture(format!("icon style {i}"), image, egui::TextureOptions::LINEAR)
                })
                .collect();
        }
        let chosen = self.config.settings.icon as usize % crate::icon::STYLES.len();
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (i, texture) in self.icon_styles.iter().enumerate() {
                let name = crate::icon::STYLES[i].name;
                let (cell, r) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::click());
                let on = i == chosen;
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
                let p = ui.painter();
                if r.hovered() && !on {
                    p.rect_filled(cell, 12.0, look.well);
                }
                if on {
                    p.rect_stroke(cell, 12.0, Stroke::new(2.0, look.accent), StrokeKind::Inside);
                }
                if r.has_focus() {
                    p.rect_stroke(cell.expand(2.0), 14.0, Stroke::new(2.0, look.ink), StrokeKind::Outside);
                }
                let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                p.image(texture.id(), cell.shrink(8.0), whole, egui::Color32::WHITE);
                if r.on_hover_text(name).on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
                    picked = Some(i as u8);
                }
            }
        });
        if let Some(style) = picked {
            // Settings are sent once the page is done; the window shows it right away.
            self.config.settings.icon = style;
            self.show_icon();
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
                } else if button(None, if cfg!(windows) { "Check for updates" } else { "See the newest version" }, Kind::Plain)
                    .show(ui, look)
                    .clicked()
                {
                    self.link.send(Command::CheckForUpdates);
                }
            });
        });
    }
}

/// The switches and levels for noise reduction and the noise gate.
pub(super) fn noise_settings(ui: &mut Ui, look: &Look, noise: &mut Noise) {
    switch(
        ui,
        look,
        &mut noise.reduction,
        "Reduce background noise",
        "Takes fans, hum and typing out of your microphone. Others hear you 30 ms later.",
    );
    if noise.reduction {
        ui.add_space(2.0);
        slider(ui, look, "Noise reduction strength", &mut noise.strength, STRENGTH_LOWEST..=100.0, 100.0);
        let strength = format!("{:.0}%. Lower it if your voice sounds thin or parts of it go missing.", noise.strength);
        caption(ui, look, &strength);
    }
    ui.add_space(6.0);
    switch(ui, look, &mut noise.gate, "Noise gate", "Silences your microphone while you aren't talking.");
    if noise.gate {
        ui.add_space(2.0);
        let default = denoise::gate::DEFAULT_THRESHOLD_DB;
        slider(ui, look, "Noise gate level", &mut noise.gate_level, GATE_LOWEST..=0.0, default);
        let level = format!(
            "{:.0} dB. Raise it if noise still gets through, lower it if the start of your words gets cut off.",
            noise.gate_level
        );
        caption(ui, look, &level);
    }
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
