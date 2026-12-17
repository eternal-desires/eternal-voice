//! The strip along the bottom: where sound comes from, where it goes, and who is listening.

use super::look::*;
use super::widgets::*;
use super::{Window, list};
use eframe::egui::{self, Align2, Color32, CursorIcon, Rect, Sense, Ui, UiBuilder, pos2, vec2};

impl Window {
    pub(super) fn strip(&mut self, ui: &mut Ui, look: &Look) {
        const SHARES: [f32; 4] = [1.1, 1.0, 1.0, 1.35];
        const GAP: f32 = 26.0;
        let area = ui.max_rect();
        let unit = (area.width() - GAP * 3.0) / SHARES.iter().sum::<f32>();
        let mut x = area.min.x;
        let columns = SHARES.map(|share| {
            let rect = Rect::from_min_size(pos2(x, area.min.y), vec2(unit * share, area.height()));
            x = rect.max.x + GAP;
            rect
        });
        let before = self.config.settings.clone();
        let info = self.status.info.clone();

        column(ui, columns[0], |ui| {
            let muted = self.config.settings.mic_muted;
            let (glyph, title) = if muted {
                (icon::MIC_OFF, "Microphone muted")
            } else {
                (icon::MIC, "Your microphone")
            };
            let color = if muted { look.alarm } else { look.ink };
            let tip = if muted { "Unmute your microphone" } else { "Mute your microphone" };
            if title_row(ui, look, glyph, title, color, Some(tip)) {
                self.config.settings.mic_muted = !muted;
            }
            let level = if muted { 0.0 } else { self.status.mic_level };
            let scaled = level * crate::model::gain(self.config.settings.mic_volume);
            fader(ui, look, "Microphone volume", &mut self.config.settings.mic_volume, Some(scaled));
            device(ui, look, info.mic.as_deref().unwrap_or("No microphone found"));
        });

        column(ui, columns[1], |ui| {
            title_row(ui, look, icon::OTHERS, "Sounds for others", look.ink, None);
            fader(ui, look, "Sounds for others", &mut self.config.settings.out_volume, None);
            device(ui, look, &format!("{:.0}%", self.config.settings.out_volume * 100.0));
        });

        column(ui, columns[2], |ui| {
            title_row(ui, look, icon::HEADPHONES, "Sounds for you", look.ink, None);
            fader(ui, look, "Sounds for you", &mut self.config.settings.monitor_volume, None);
            device(ui, look, info.monitor.as_deref().unwrap_or("No headphones found"));
        });

        column(ui, columns[3], |ui| {
            let Some(mic) = &info.virtual_mic else {
                title_row(ui, look, icon::WARNING, "No virtual microphone", look.alarm, None);
                device(ui, look, "Other apps can't hear Eternal Voice yet.");
                return;
            };
            let heard = !info.listeners.is_empty();
            let title = match info.listeners.len() {
                0 => "No app is listening".to_string(),
                1 => format!("{} is listening", info.listeners[0]),
                _ => format!("{} are listening", list(&info.listeners)),
            };
            let (dot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            let green = if look.dark { LEDS[3].1 } else { Color32::from_rgb(24, 158, 128) };
            let color = if heard { green } else { look.line };
            ui.painter().circle_filled(pos2(dot.min.x + 8.0, dot.center().y), 4.5, color);
            let text = fitted(ui, &title, bold(13.5), look.ink, dot.width() - 24.0, 1);
            let y = dot.center().y - text.size().y / 2.0;
            ui.painter().galley(pos2(dot.min.x + 24.0, y), text, look.ink);
            let how = format!("In Discord or your game, choose this as the microphone: {mic}");
            let how = fitted(ui, &how, regular(12.5), look.ink_soft, ui.available_width() - 24.0, 3);
            let at = pos2(dot.min.x + 24.0, dot.max.y + 4.0);
            ui.painter().galley(at, how, look.ink_soft);
        });

        if self.config.settings != before {
            self.change_settings();
        }
    }
}

fn column(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        add(ui);
    });
}

/// An icon and a heading. With a tooltip, the whole row is a button.
fn title_row(ui: &mut Ui, look: &Look, glyph: &str, title: &str, color: Color32, tip: Option<&str>) -> bool {
    let sense = if tip.is_some() { Sense::click() } else { Sense::hover() };
    let text = fitted(ui, title, bold(13.5), color, ui.available_width() - 26.0, 1);
    let (rect, r) = ui.allocate_exact_size(vec2(26.0 + text.size().x + 6.0, 20.0), sense);
    if tip.is_some() && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(rect.expand2(vec2(5.0, 3.0)), RADIUS, look.casing);
    }
    ui.painter().text(pos2(rect.min.x + 8.0, rect.center().y), Align2::CENTER_CENTER, glyph, icons(15.0), color);
    let y = rect.center().y - text.size().y / 2.0;
    ui.painter().galley(pos2(rect.min.x + 24.0, y), text, color);
    let Some(tip) = tip else { return false };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn device(ui: &mut Ui, look: &Look, name: &str) {
    let text = fitted(ui, name, regular(12.5), look.ink_soft, ui.available_width() - 6.0, 1);
    let (rect, _) = ui.allocate_exact_size(text.size(), Sense::hover());
    ui.painter().galley(rect.min + vec2(5.0, 0.0), text, look.ink_soft);
}
