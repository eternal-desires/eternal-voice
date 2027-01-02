//! The grid of sounds.

use super::look::*;
use super::widgets::*;
use super::{Dragged, Window, system};
use crate::model::*;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};

const GAP: f32 = 10.0;
const MIN_WIDTH: f32 = 152.0;
const HEIGHT: f32 = 112.0;

impl Window {
    pub(super) fn pads(&mut self, ui: &mut Ui, look: &Look) {
        self.let_go(ui);
        self.header(ui, look);
        ui.add_space(6.0);

        let query = self.search.trim().to_lowercase();
        // Searching looks through every board.
        let found: Vec<(u64, u8, usize, Sound)> = self
            .config
            .boards
            .iter()
            .filter(|b| !query.is_empty() || b.id == self.config.active)
            .flat_map(|b| b.sounds.iter().enumerate().map(move |(i, s)| (b.id, b.color, i, s)))
            .filter(|(.., s)| query.is_empty() || s.name.to_lowercase().contains(&query))
            .map(|(board, color, i, s)| (board, color, i, s.clone()))
            .collect();

        if found.is_empty() {
            return if query.is_empty() {
                self.empty_board(ui, look)
            } else {
                ui.add_space(24.0);
                let text = format!("No sound has \"{}\" in its name.", self.search.trim());
                ui.label(RichText::new(text).color(look.ink_soft));
            };
        }

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let width = ui.available_width() - 12.0;
            let columns = (((width + GAP) / (MIN_WIDTH + GAP)) as usize).max(1);
            let each = (width - GAP * (columns - 1) as f32) / columns as f32;
            let rows = found.len().div_ceil(columns);
            let size = vec2(width, rows as f32 * (HEIGHT + GAP) + 4.0);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            for (n, (board, color, index, sound)) in found.iter().enumerate() {
                let (col, row) = (n % columns, n / columns);
                let offset = vec2(col as f32 * (each + GAP), row as f32 * (HEIGHT + GAP) + 2.0);
                let rect = Rect::from_min_size(area.min + offset, vec2(each, HEIGHT));
                if ui.is_rect_visible(rect) {
                    self.pad(ui, look, rect, sound, *color, (*board, *index), query.is_empty());
                }
            }
        });
        self.drag_ghost(ui, look);
    }

    fn header(&mut self, ui: &mut Ui, look: &Look) {
        let board = self.active_board().clone();
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            let compact = ui.available_width() < 620.0;
            let search = if compact { (ui.available_width() - 260.0).clamp(84.0, 130.0) } else { 150.0 };
            let tools = search + if compact { 106.0 } else { 258.0 };
            let room = (ui.available_width() - tools).max(80.0);
            match &mut self.naming {
                Some((id, name)) if *id == board.id => {
                    let field = egui::TextEdit::singleline(name)
                        .font(bold(22.0))
                        .desired_width(room - 16.0)
                        .char_limit(40)
                        .margin(egui::Margin::symmetric(8, 4));
                    let r = ui.add(field);
                    if r.lost_focus() {
                        let name = name.trim().to_string();
                        self.naming = None;
                        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        if !name.is_empty() && name != board.name && !cancelled {
                            if let Some(b) = self.config.board_mut(board.id) {
                                b.name = name.clone();
                            }
                            let color = board.color;
                            self.link.send(Command::EditBoard { id: board.id, name, color });
                        }
                    } else if !r.has_focus() {
                        r.request_focus();
                    }
                }
                _ => {
                    let text = fitted(ui, &board.name, bold(24.0), look.ink, room - 44.0, 1);
                    let (rect, r) = ui.allocate_exact_size(text.size(), Sense::click());
                    ui.painter().galley(rect.min, text, look.ink);
                    if r.on_hover_text("Rename").on_hover_cursor(CursorIcon::Text).clicked() {
                        self.naming = Some((board.id, board.name.clone()));
                    }
                    let more = icon_button(ui, look, icon::MORE, "Board options");
                    self.board_options(&more, look, &board);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                let add = button(Some(icon::ADD), "Add sounds", Kind::Main).compact(compact);
                if add.show(ui, look).clicked() {
                    self.pick_files(board.id);
                }
                let any = !self.status.playing.is_empty();
                let stop = button(Some(icon::STOP), "Stop all", Kind::Plain).compact(compact);
                if stop.enabled(any).show(ui, look).clicked() {
                    self.link.send(Command::StopAll);
                }
                let field = text_field(ui, &mut self.search, if compact { "Search" } else { "Search all sounds" }, search);
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.search.clear();
                }
            });
        });
        if self.status.importing > 0 {
            let n = self.status.importing;
            let text = format!("Adding {n} sound{}…", if n == 1 { "" } else { "s" });
            caption(ui, look, &text);
        }
    }

    pub(super) fn board_options(&mut self, button_response: &egui::Response, look: &Look, board: &Board) {
        egui::Popup::menu(button_response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(268.0)
            .show(|ui| {
                ui.set_width(268.0);
                ui.label(RichText::new("Color").font(bold(13.5)));
                self.colors(ui, look, board.id, board.color);
                ui.add_space(6.0);
                ui.label(RichText::new("Keybind to switch to this board").font(bold(13.5)));
                self.bind_button(ui, look, BindTarget::Board(board.id), board.bind);
                ui.add_space(6.0);
                let last = self.config.boards.len() < 2;
                let width = ui.available_width();
                let delete = button(Some(icon::DELETE), "Delete board", Kind::Danger);
                if delete.width(width).enabled(!last).show(ui, look).clicked() {
                    self.link.send(Command::DeleteBoard(board.id));
                    ui.close();
                }
            });
    }

    /// The pad colours to choose from for a board.
    pub(super) fn colors(&mut self, ui: &mut Ui, look: &Look, board: u64, color: u8) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // Narrow panels get smaller swatches, so that all of them fit on one row.
            let size = ((ui.available_width() - 4.0 * (LEDS.len() - 1) as f32) / LEDS.len() as f32).clamp(22.0, 30.0);
            for (i, (name, swatch)) in LEDS.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
                ui.painter().rect_filled(rect.shrink(3.0), 5.0, *swatch);
                let chosen = color as usize % LEDS.len() == i;
                if chosen || r.hovered() {
                    let ink = if chosen { look.ink } else { look.ink_soft };
                    ui.painter().rect_stroke(rect, 7.0, Stroke::new(2.0, ink), StrokeKind::Inside);
                }
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, *name));
                if r.on_hover_text(*name).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    // The name as it is now: a rename may have been sent earlier in this frame.
                    let Some(b) = self.config.board_mut(board) else { continue };
                    b.color = i as u8;
                    let name = b.name.clone();
                    self.link.send(Command::EditBoard { id: board, name, color: i as u8 });
                }
            }
        });
    }

    pub(super) fn empty_board(&mut self, ui: &mut Ui, look: &Look) {
        let mut rect = ui.available_rect_before_wrap();
        rect.max -= vec2(12.0, 16.0);
        let r = ui.allocate_rect(rect, Sense::click());
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        let line = Stroke::new(1.5, if r.hovered() { look.ink } else { look.line });
        for side in [
            [rect.left_top(), rect.right_top()],
            [rect.right_top(), rect.right_bottom()],
            [rect.right_bottom(), rect.left_bottom()],
            [rect.left_bottom(), rect.left_top()],
        ] {
            ui.painter().extend(egui::Shape::dashed_line(&side, line, 8.0, 6.0));
        }
        let c = rect.center();
        let p = ui.painter();
        let text = if super::system::takes_files() { "Drop sound files here, or click to choose" } else { "Click to choose sound files" };
        p.text(c - vec2(0.0, 16.0), Align2::CENTER_CENTER, text, bold(18.0), look.ink);
        let formats = "MP3, WAV, OGG, FLAC, M4A, Opus and more. The sound of a video works too.";
        p.text(c + vec2(0.0, 12.0), Align2::CENTER_CENTER, formats, regular(13.5), look.ink_soft);
        if r.clicked() {
            self.pick_files(self.config.active);
        }
    }

    pub(super) fn pick_files(&self, board: u64) {
        let link = self.link.clone();
        system::pick_sounds(move |paths| link.send(Command::Import { board, paths }));
    }

    #[allow(clippy::too_many_arguments)]
    fn pad(&mut self, ui: &mut Ui, look: &Look, rect: Rect, sound: &Sound, color: u8, place: (u64, usize), can_move: bool) {
        let id = egui::Id::unique(("pad", sound.id));
        let r = ui.interact(rect, id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sound.name));
        let progress = self.progress(sound.id);
        let lit = ui.ctx().animate_bool_with_time(id.with("lit"), progress.is_some(), 0.08);
        let led = led(color);
        let hover = ui.rect_contains_pointer(rect);
        let idle = if hover { look.pad_hover } else { look.pad };
        let face = mix(idle, led, lit);
        let p = ui.painter();

        // The rubber stands a little proud of the casing, and sinks when pressed.
        let down = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
        let rect = if down { rect.translate(vec2(0.0, 1.0)) } else { rect };
        if !down {
            p.rect_filled(rect.translate(vec2(0.0, 2.0)), 9.0, mix(face, Color32::BLACK, 0.45));
        }
        p.rect_filled(rect, 9.0, face);
        if self.editing == Some(sound.id) {
            p.rect_stroke(rect.expand(1.0), 10.0, Stroke::new(2.0, look.ink), StrokeKind::Outside);
        }
        if r.has_focus() {
            p.rect_stroke(rect.expand(3.0), 12.0, Stroke::new(2.0, look.ink_soft), StrokeKind::Outside);
        }

        let ink = mix(look.pad_text, ON_LED, lit);
        let soft = mix(look.pad_soft, ON_LED, lit);
        let inner = rect.shrink2(vec2(11.0, 10.0));
        let name = fitted(ui, &sound.name, bold(14.0), ink, inner.width() - 22.0, 2);
        p.galley(inner.min, name, ink);

        let wave = Rect::from_min_max(pos2(inner.min.x, rect.min.y + 47.0), pos2(inner.max.x, rect.max.y - 33.0));
        let resting = mix(idle, led, 0.6);
        let at = progress.unwrap_or(1.0);
        waveform(ui, wave, &sound.peaks, |t| {
            if t < sound.from || t > sound.to {
                return mix(face, soft, 0.35);
            }
            let played = (t - sound.from) / (sound.to - sound.from) <= at;
            let live = if played { ON_LED } else { mix(led, ON_LED, 0.32) };
            mix(resting, live, lit)
        });

        let base = rect.max.y - 16.0;
        if let Some(bind) = sound.bind {
            let key = mix(mix(look.pad, Color32::WHITE, 0.16), ON_LED, lit);
            let text = mix(look.pad_text, led, lit);
            keycaps(ui, pos2(inner.min.x, base - 1.0), &bind.parts(), 11.0, key, text);
        }
        let length = sound.seconds() * (sound.to - sound.from);
        let time = p.text(pos2(inner.max.x, base), Align2::RIGHT_CENTER, duration(length), regular(12.0), soft);
        let mut x = time.min.x - 6.0;
        for (show, glyph) in [
            (sound.looping, icon::LOOP),
            (sound.heard_by == HeardBy::OnlyMe, icon::HEADPHONES),
            (sound.heard_by == HeardBy::OnlyOthers, icon::OTHERS),
        ] {
            if show {
                x = p.text(pos2(x, base), Align2::RIGHT_CENTER, glyph, icons(11.5), soft).min.x - 5.0;
            }
        }

        if hover || self.editing == Some(sound.id) {
            let corner = Rect::from_min_size(pos2(rect.max.x - 31.0, rect.min.y + 5.0), Vec2::splat(26.0));
            let e = ui.interact(corner, id.with("edit"), Sense::click());
            e.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Edit {}", sound.name))
            });
            if e.hovered() {
                p.rect_filled(corner, 6.0, mix(face, ink, 0.18));
            }
            p.text(corner.center(), Align2::CENTER_CENTER, icon::EDIT, icons(13.0), ink);
            if e.on_hover_text("Edit").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.editing = if self.editing == Some(sound.id) { None } else { Some(sound.id) };
                return;
            }
        }
        if r.secondary_clicked() {
            self.editing = Some(sound.id);
        }

        if sound.mode == Mode::Hold {
            if down && self.held.is_none() {
                self.held = Some(sound.id);
                self.link.send(Command::Press(sound.id));
            }
        } else if r.clicked() {
            self.link.send(Command::Press(sound.id));
        }

        if can_move {
            if r.drag_started() && sound.mode != Mode::Hold {
                r.dnd_set_drag_payload(Dragged::Sound(sound.id));
            }
            self.drop_target(ui, look, rect, &r, sound.id, place);
        }
        r.on_hover_cursor(CursorIcon::PointingHand);
    }

    /// Shows a line where a dragged sound would land, and moves it there.
    fn drop_target(&mut self, ui: &Ui, look: &Look, rect: Rect, r: &egui::Response, id: u64, (board, index): (u64, usize)) {
        let over = r.dnd_hover_payload::<Dragged>();
        let dropped = r.dnd_release_payload::<Dragged>();
        let Some(Dragged::Sound(moving)) = over.or(dropped.clone()).map(|d| *d) else { return };
        if moving == id {
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos()).unwrap_or(rect.center());
        let after = pointer.x > rect.center().x;
        let x = if after { rect.max.x + GAP / 2.0 } else { rect.min.x - GAP / 2.0 };
        ui.painter().vline(x, rect.y_range(), Stroke::new(3.0, look.ink));
        if dropped.is_some() {
            self.move_sound(moving, board, index + after as usize);
        }
    }

    /// Moves a sound in front of the one at `to` on a board.
    /// Stops a hold-to-play sound once the mouse button is up, even if its pad has scrolled away
    /// or another board is showing by then.
    pub(super) fn let_go(&mut self, ui: &Ui) {
        if let Some(id) = self.held
            && !ui.input(|i| i.pointer.primary_down())
        {
            self.held = None;
            self.link.send(Command::Release(id));
        }
    }

    pub(super) fn move_sound(&mut self, id: u64, board: u64, mut to: usize) {
        // Taking it out first shifts everything behind it.
        let from = self.config.board(board).and_then(|b| b.sounds.iter().position(|s| s.id == id));
        if from.is_some_and(|f| f < to) {
            to -= 1;
        }
        self.link.send(Command::MoveSound { id, board, to });
    }

    pub(super) fn drag_ghost(&self, ui: &Ui, look: &Look) {
        let ctx = ui.ctx();
        let Some(d) = egui::DragAndDrop::payload::<Dragged>(ctx) else { return };
        let (Dragged::Sound(id), Some(at)) = (*d, ctx.input(|i| i.pointer.latest_pos())) else { return };
        let Some(sound) = self.config.sound(id) else { return };
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("ghost"));
        let p = ctx.layer_painter(layer);
        let text = p.layout_no_wrap(sound.name.clone(), bold(13.5), look.pad_text);
        let rect = Rect::from_min_size(at + vec2(12.0, 8.0), text.size() + vec2(20.0, 12.0));
        p.rect_filled(rect, 7.0, look.pad);
        p.galley(rect.min + vec2(10.0, 6.0), text, look.pad_text);
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    }
}

/// "0.4 s", "12 s", "3:05".
pub fn duration(seconds: f32) -> String {
    match seconds {
        s if s < 9.95 => format!("{s:.1} s"),
        s if s < 59.5 => format!("{s:.0} s"),
        s => format!("{}:{:02}", s.round() as u32 / 60, s.round() as u32 % 60),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_naturally() {
        let d = super::duration;
        assert_eq!([d(0.42), d(9.96), d(59.4), d(59.6), d(185.0)], ["0.4 s", "10 s", "59 s", "1:00", "3:05"]);
    }
}
