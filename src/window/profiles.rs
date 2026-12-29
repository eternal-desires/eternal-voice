//! The part of the settings page for profiles: which devices and noise settings each app gets.

use super::editor::section;
use super::look::*;
use super::programs::{self, Program};
use super::settings::noise_settings;
use super::widgets::*;
use super::{Window, system};
use crate::audio::devices::{Device, KnownDevice};
use crate::model::*;
use eframe::egui::{
    self, Align2, CornerRadius, CursorIcon, Frame, Margin, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

impl Window {
    /// The profile that's in use, if any.
    pub(super) fn profile_in_use(&self) -> Option<&Profile> {
        let id = self.status.profile?;
        self.config.profiles.iter().find(|p| p.id == id)
    }

    /// The noise settings that the microphone goes through at the moment.
    pub(super) fn noise_in_use(&self) -> Noise {
        self.profile_in_use().map_or(self.config.settings.noise, |p| p.noise)
    }

    /// Changes the noise settings where they come from: the profile in use, or else the normal ones.
    /// The caller sends the normal ones along with the other settings.
    pub(super) fn set_noise_in_use(&mut self, noise: Noise) {
        if noise == self.noise_in_use() {
            return;
        }
        let id = self.status.profile;
        match self.config.profiles.iter_mut().find(|p| Some(p.id) == id) {
            Some(p) => {
                p.noise = noise;
                self.link.send(Command::EditProfile(p.clone()));
            }
            None => self.config.settings.noise = noise,
        }
    }

    pub(super) fn profiles(&mut self, ui: &mut Ui, look: &Look) {
        ui.add_space(6.0);
        caption(
            ui,
            look,
            "A profile changes your microphone, your headphones and the noise settings while an app is open. \
             When the app closes, everything goes back to normal.",
        );
        for i in 0..self.config.profiles.len() {
            ui.add_space(4.0);
            let edge = if look.oled { Stroke::new(1.0, look.line) } else { Stroke::NONE };
            Frame::new()
                .fill(mix(look.raised, look.ink, 0.04))
                .stroke(edge)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| self.profile(ui, look, i));
        }
        if self.config.profiles.len() > 1 {
            caption(ui, look, "If several of these apps are open, the first profile in the list counts.");
        }
        ui.add_space(4.0);
        let add = button(Some(icon::ADD), "Add profile", Kind::Plain).show(ui, look);
        self.program_menu(&add, look, |p| Command::AddProfile { name: p.name, app: p.file });
    }

    fn profile(&mut self, ui: &mut Ui, look: &Look, index: usize) {
        let before = self.config.profiles[index].clone();
        let mut p = before.clone();
        let expanded = self.profile_shown == Some(p.id);
        if self.profile_header(ui, look, &mut p, expanded) {
            self.profile_shown = (!expanded).then_some(p.id);
            self.profile_name = None;
        }
        if expanded {
            self.profile_name_field(ui, &mut p);
            section(ui, look, "App");
            ui.horizontal(|ui| {
                let change = button(None, "Change", Kind::Plain).show(ui, look);
                ui.label(RichText::new(&p.app).font(regular(14.0)));
                let old = p.clone();
                self.program_menu(&change, look, move |new| {
                    Command::EditProfile(Profile { app: new.file, ..old.clone() })
                });
            });
            let devices = &self.status.info.devices;
            section(ui, look, "Microphone");
            let mics: Vec<Device> = devices.inputs.iter().filter(|d| !d.is_cable()).cloned().collect();
            pick_known(ui, ("profile mic", p.id), &mut p.mic, &mics);
            section(ui, look, "Headphones");
            let speakers: Vec<Device> = devices.outputs.iter().filter(|d| !d.is_cable()).cloned().collect();
            pick_known(ui, ("profile monitor", p.id), &mut p.monitor, &speakers);
            caption(ui, look, "While one of these isn't connected, everything stays normal. The profile starts once it is.");
            section(ui, look, "Noise");
            noise_settings(ui, look, &mut p.noise);
            ui.add_space(8.0);
            let delete = button(Some(icon::DELETE), "Delete profile", Kind::Danger);
            if delete.show(ui, look).clicked() {
                return self.link.send(Command::DeleteProfile(p.id));
            }
            ui.add_space(4.0);
        }
        if p != before {
            self.config.profiles[index] = p.clone();
            self.link.send(Command::EditProfile(p));
        }
    }

    /// The row that's always there: what the profile is for, and a switch. Returns whether it was
    /// clicked to show or hide the rest.
    fn profile_header(&self, ui: &mut Ui, look: &Look, p: &mut Profile, expanded: bool) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 44.0, 40.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, expanded, &p.name));
            let painter = ui.painter();
            if r.has_focus() {
                painter.rect_stroke(rect, RADIUS, Stroke::new(2.0, look.ink), StrokeKind::Inside);
            }
            let ink = if r.hovered() { look.ink } else { look.ink_soft };
            let glyph = if expanded { icon::DOWN } else { icon::RIGHT };
            painter.text(pos2(rect.min.x + 10.0, rect.center().y), Align2::CENTER_CENTER, glyph, icons(11.0), ink);
            let in_use = self.status.profile == Some(p.id);
            let state = match (p.on, in_use) {
                (false, _) => format!("{}, switched off", p.app),
                (true, true) => format!("{}, in use now", p.app),
                (true, false) => p.app.clone(),
            };
            let room = rect.width() - 28.0;
            let name = fitted(ui, &p.name, bold(14.5), look.ink, room, 1);
            let color = if in_use && p.on { look.accent } else { look.ink_soft };
            let state = fitted(ui, &state, regular(12.5), color, room, 1);
            let top = rect.center().y - (name.size().y + state.size().y + 1.0) / 2.0;
            let below = top + name.size().y + 1.0;
            painter.galley(pos2(rect.min.x + 26.0, top), name, look.ink);
            painter.galley(pos2(rect.min.x + 26.0, below), state, color);
            clicked = r.on_hover_cursor(CursorIcon::PointingHand).clicked();
            let label = format!("Use the profile {}", p.name);
            toggle(ui, look, &mut p.on, &label);
        });
        clicked
    }

    fn profile_name_field(&mut self, ui: &mut Ui, p: &mut Profile) {
        // The field can be empty while typing, but the profile keeps the last name it had.
        let mut typed = match &self.profile_name {
            Some((id, typed)) if *id == p.id => typed.clone(),
            _ => p.name.clone(),
        };
        let field = egui::TextEdit::singleline(&mut typed)
            .id_salt(("profile name", p.id))
            .hint_text("Name")
            .char_limit(60)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 7))
            .font(regular(14.0));
        let r = ui.add(field);
        if r.changed() {
            if !typed.trim().is_empty() {
                p.name = typed.trim().to_string();
            }
            self.profile_name = Some((p.id, typed));
        }
        if r.lost_focus() {
            self.profile_name = None;
        }
    }

    /// A menu of the programs that are open, with a way to choose any other. Sends what `then` makes
    /// of the choice.
    fn program_menu(&mut self, button: &egui::Response, look: &Look, then: impl Fn(Program) -> Command + Send + 'static) {
        const WIDTH: f32 = 340.0;
        if button.clicked() {
            self.programs = programs::open();
        }
        let mut chosen = None;
        let mut browse = false;
        egui::Popup::menu(button).width(WIDTH).show(|ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = 2.0;
            let row = |ui: &mut Ui, name: &str, file: &str| {
                let (rect, r) = ui.allocate_exact_size(vec2(WIDTH, 32.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if r.hovered() || r.has_focus() {
                    ui.painter().rect_filled(rect, RADIUS, look.well_hover);
                }
                let y = |g: &egui::Galley| rect.center().y - g.size().y / 2.0;
                let file = fitted(ui, file, regular(12.5), look.ink_soft, 130.0, 1);
                let left = rect.max.x - 10.0 - file.size().x;
                let name = fitted(ui, name, regular(14.0), look.ink, left - rect.min.x - 20.0, 1);
                ui.painter().galley(pos2(rect.min.x + 10.0, y(&name)), name, look.ink);
                ui.painter().galley(pos2(left, y(&file)), file, look.ink_soft);
                r.on_hover_cursor(CursorIcon::PointingHand).clicked()
            };
            if self.programs.is_empty() {
                caption(ui, look, "No other app is open.");
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for p in &self.programs {
                    if row(ui, &p.name, &p.file) {
                        chosen = Some(p.clone());
                    }
                }
            });
            ui.separator();
            browse = row(ui, "Choose another program…", "");
            if browse || chosen.is_some() {
                ui.close();
            }
        });
        if let Some(program) = chosen {
            self.link.send(then(program));
        } else if browse {
            let link = self.link.clone();
            system::pick_program(move |path| {
                if let Some(program) = Program::at(&path) {
                    link.send(then(program));
                }
            });
        }
    }
}

/// A device menu for a profile. A device stays chosen while it isn't connected.
fn pick_known(ui: &mut Ui, id: (&str, u64), chosen: &mut Option<KnownDevice>, devices: &[Device]) {
    let found = chosen.as_ref().and_then(|k| k.find(devices)).map(|d| d.id.clone());
    let missing = chosen.as_ref().filter(|_| found.is_none()).map(|k| format!("{} (not connected)", k.name));
    let current = match (chosen.as_ref(), &missing) {
        (None, _) => "Same as normal".to_string(),
        (_, Some(missing)) => missing.clone(),
        (Some(k), None) => k.find(devices).map_or(k.name.clone(), |d| d.name.clone()),
    };
    let width = ui.available_width();
    egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(current).show_ui(ui, |ui| {
        if ui.selectable_label(chosen.is_none(), "Same as normal").clicked() {
            *chosen = None;
        }
        if let Some(missing) = missing {
            let _ = ui.selectable_label(true, missing);
        }
        for d in devices {
            let on = found.as_ref() == Some(&d.id);
            if ui.selectable_label(on, &d.name).clicked() && !on {
                *chosen = Some(d.into());
            }
        }
    });
}
