//! The panel for changing one sound.

use super::Window;
use super::look::*;
use super::widgets::*;
use crate::model::*;
use eframe::egui::{self, CursorIcon, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

impl Window {
    pub(super) fn editor(&mut self, ui: &mut Ui, look: &Look) {
        let Some(mut sound) = self.editing.and_then(|id| self.config.sound(id)).cloned() else {
            return;
        };
        let home = self.config.boards.iter().find(|b| b.sounds.iter().any(|s| s.id == sound.id));
        let color = home.map_or(0, |b| b.color);
        let home = home.map(|b| b.name.clone()).unwrap_or_default();
        let before = sound.clone();

        if look.modern {
            ui.horizontal(|ui| {
                ui.label(caps("Sound", 11.5, look.ink_soft));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, look, icon::CLOSE, "Close").clicked() {
                        self.editing = None;
                    }
                });
            });
            let name = egui::TextEdit::singleline(&mut sound.name)
                .id_salt(("sound name", sound.id))
                .hint_text("Name")
                .font(bold(18.0))
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(10, 8));
            ui.add(name);
            caption(ui, look, &format!("On {home}"));
        } else {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 44.0;
                text_field(ui, &mut sound.name, "Name", width);
                if icon_button(ui, look, icon::CLOSE, "Close").clicked() {
                    self.editing = None;
                }
            });
        }
        ui.add_space(4.0);

        // The modern layout keeps Delete at the bottom of the panel, out of the way.
        let room = if look.modern { ui.available_height() - 46.0 } else { f32::INFINITY };
        egui::ScrollArea::vertical().max_height(room).auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width() - 4.0);
            self.trimmer(ui, look, &mut sound, led(color));

            let playing = self.progress(sound.id).is_some();
            let (glyph, label) = if playing { (icon::STOP, "Stop") } else { (icon::PLAY, "Play") };
            let width = ui.available_width();
            let kind = if look.modern { Kind::Main } else { Kind::Plain };
            if button(Some(glyph), label, kind).width(width).show(ui, look).clicked() {
                self.link.send(if playing { Command::Stop(sound.id) } else { Command::Press(sound.id) });
            }

            section(ui, look, "Keybind");
            self.bind_button(ui, look, BindTarget::Sound(sound.id), sound.bind);

            section(ui, look, &format!("Volume: {:.0}%", sound.volume * 100.0));
            fader(ui, look, "Volume", &mut sound.volume, None);

            section(ui, look, "When you press it again");
            let options = [
                (Mode::Restart, "Restart"),
                (Mode::Toggle, "Stop"),
                (Mode::Overlap, "Overlap"),
                (Mode::Hold, "Hold"),
            ];
            choice(ui, look, &mut sound.mode, &options);
            caption(ui, look, match sound.mode {
                Mode::Restart => "It starts over from the beginning.",
                Mode::Toggle => "It stops. Press once more to play it again.",
                Mode::Overlap => "Another copy plays on top of the first.",
                Mode::Hold => "It only plays while you hold the key down.",
            });

            section(ui, look, "Who hears it");
            let options = [
                (HeardBy::Everyone, "Everyone"),
                (HeardBy::OnlyOthers, "Only others"),
                (HeardBy::OnlyMe, "Only me"),
            ];
            choice(ui, look, &mut sound.heard_by, &options);

            ui.add_space(8.0);
            switch(ui, look, &mut sound.looping, "Loop", "");
            ui.add_space(2.0);
            switch(ui, look, &mut sound.solo, "Stop other sounds first", "");

            if !look.modern {
                ui.add_space(12.0);
                self.delete_sound_button(ui, look, sound.id);
            }
        });
        if look.modern {
            ui.add_space(10.0);
            self.delete_sound_button(ui, look, sound.id);
        }

        if sound != before
            && let Some(slot) = self.config.sound_mut(sound.id)
        {
            *slot = sound.clone();
            // An empty name is fine while typing, but nobody could find the pad afterwards.
            if sound.name.trim().is_empty() {
                sound.name = "Untitled".into();
            }
            self.link.send(Command::EditSound(sound));
        }
    }

    fn delete_sound_button(&mut self, ui: &mut Ui, look: &Look, id: u64) {
        let width = ui.available_width();
        let delete = button(Some(icon::DELETE), "Delete sound", Kind::Danger);
        if delete.width(width).show(ui, look).clicked() {
            self.editing = None;
            self.link.send(Command::DeleteSound(id));
        }
    }

    /// The waveform, with a handle at each end to cut off what isn't wanted.
    fn trimmer(&mut self, ui: &mut Ui, look: &Look, sound: &mut Sound, led: egui::Color32) {
        let size = vec2(ui.available_width(), 84.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 9.0, look.pad);
        let wave = rect.shrink2(vec2(12.0, 14.0));
        let progress = self.progress(sound.id);
        waveform(ui, wave, &sound.peaks, |t| {
            if t < sound.from || t > sound.to {
                return mix(look.pad, look.pad_soft, 0.3);
            }
            let t = (t - sound.from) / (sound.to - sound.from);
            match progress {
                Some(at) if t > at => mix(look.pad, led, 0.5),
                _ => led,
            }
        });

        let x_of = |t: f32| wave.min.x + t * wave.width();
        for start in [true, false] {
            let t = if start { sound.from } else { sound.to };
            let grab = Rect::from_center_size(pos2(x_of(t), rect.center().y), vec2(16.0, rect.height()));
            let r = ui.interact(grab, ui.scope_id().with(("trim", start)), Sense::click_and_drag());
            let tip = if start { "Drag to change where it starts" } else { "Drag to change where it ends" };
            r.widget_info(|| egui::WidgetInfo::slider(true, t as f64, tip));
            if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged()) {
                let t = (p.x - wave.min.x) / wave.width();
                // Leave at least 50 ms, or there's nothing left to hear.
                let least = (0.05 / sound.seconds().max(0.05)).min(0.5);
                if start {
                    sound.from = t.clamp(0.0, sound.to - least);
                } else {
                    sound.to = t.clamp(sound.from + least, 1.0);
                }
            }
            let t = if start { sound.from } else { sound.to };
            let ink = if r.hovered() || r.dragged() { look.pad_text } else { look.pad_soft };
            let p = ui.painter();
            p.vline(x_of(t), rect.shrink2(vec2(0.0, 6.0)).y_range(), Stroke::new(2.0, ink));
            let knob = Rect::from_center_size(pos2(x_of(t), rect.max.y - 10.0), vec2(9.0, 12.0));
            p.rect_filled(knob, 3.0, ink);
            r.on_hover_text(tip).on_hover_cursor(CursorIcon::ResizeHorizontal);
        }

        let total = sound.seconds();
        let trimmed = sound.from > 0.0 || sound.to < 1.0;
        ui.horizontal(|ui| {
            let length = format!("{:.2} s", total * (sound.to - sound.from));
            let text = if trimmed { format!("{length} of {total:.2} s") } else { length };
            caption(ui, look, &text);
            if trimmed {
                let reset = RichText::new("Use all of it").font(regular(12.5)).underline();
                let reset = ui.add(egui::Label::new(reset).sense(Sense::click()));
                if reset.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    (sound.from, sound.to) = (0.0, 1.0);
                }
            }
        });
    }
}

pub fn section(ui: &mut Ui, look: &Look, title: &str) {
    if look.modern {
        ui.add_space(16.0);
        ui.label(caps(title, 11.5, look.ink_soft));
    } else {
        ui.add_space(10.0);
        ui.label(RichText::new(title).font(bold(13.5)));
    }
}
