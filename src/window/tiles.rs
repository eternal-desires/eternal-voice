//! The modern layout's sounds, as large or small tiles or as a list. Clicking one plays it and opens
//! its settings on the right; the line under it sets its keybind.

use super::look::*;
use super::pads::duration;
use super::widgets::*;
use super::{Dragged, Tiles, Window};
use crate::model::*;
use eframe::egui::{self, Align2, Color32, CursorIcon, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use egui::text::{LayoutJob, TextWrapping};

/// Where a sound is: its board, its place on that board, and the board's colour.
#[derive(Clone, Copy)]
struct Place {
    board: u64,
    index: usize,
    color: u8,
}

impl Window {
    pub(super) fn tiles(&mut self, ui: &mut Ui, look: &Look) {
        self.let_go(ui);
        let query = self.search.trim().to_lowercase();
        let q = query.as_str();
        // Searching looks through every board. Only the sounds on screen are copied out, below.
        let found: Vec<Place> = self
            .config
            .boards
            .iter()
            .filter(|b| !q.is_empty() || b.id == self.config.active)
            .flat_map(|b| {
                b.sounds
                    .iter()
                    .enumerate()
                    .filter(move |(_, s)| q.is_empty() || s.name.to_lowercase().contains(q))
                    .map(move |(index, _)| Place { board: b.id, index, color: b.color })
            })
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

        let tiles = self.prefs.tiles;
        let can_move = query.is_empty();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let width = ui.available_width() - 12.0;
            let (least, height, gap) = match tiles {
                Tiles::Large => (128.0, 166.0, 14.0),
                Tiles::Small => (94.0, 116.0, 10.0),
                Tiles::List => (width, 56.0, 6.0),
            };
            let columns = (((width + gap) / (least + gap)) as usize).max(1);
            let each = (width - gap * (columns - 1) as f32) / columns as f32;
            let rows = found.len().div_ceil(columns);
            let size = vec2(width, rows as f32 * (height + gap) + 4.0);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            for (n, &place) in found.iter().enumerate() {
                let (col, row) = (n % columns, n / columns);
                let offset = vec2(col as f32 * (each + gap), row as f32 * (height + gap) + 2.0);
                let rect = Rect::from_min_size(area.min + offset, vec2(each, height));
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let at = self.config.board(place.board).and_then(|b| b.sounds.get(place.index));
                let Some(sound) = at.cloned() else { continue };
                match tiles {
                    Tiles::List => self.row(ui, look, rect, &sound, place, can_move, gap),
                    _ => self.tile(ui, look, rect, &sound, place, can_move, gap, tiles == Tiles::Small),
                }
            }
        });
        self.drag_ghost(ui, look);
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(&mut self, ui: &mut Ui, look: &Look, cell: Rect, sound: &Sound, place: Place, can_move: bool, gap: f32, small: bool) {
        let id = egui::Id::unique(("tile", sound.id));
        let (side, bind_height) = if small { (70.0, 18.0) } else { (100.0, 22.0) };
        // The keybind sits right under the name, however many lines the name takes.
        let font = if small { bold(12.5) } else { bold(13.5) };
        let name = centered(ui, &sound.name, font, look.ink, cell.width() - 6.0, if small { 1 } else { 2 });
        let name_top = cell.min.y + 4.0 + side + if small { 6.0 } else { 7.0 };
        let bind_top = name_top + name.size().y + 2.0;
        let line = Rect::from_min_max(pos2(cell.min.x, bind_top), pos2(cell.max.x, bind_top + bind_height));
        let hit = Rect::from_min_max(cell.min, pos2(cell.max.x, bind_top));
        let r = ui.interact(hit, id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sound.name));
        let progress = self.progress(sound.id);
        let lit = ui.ctx().animate_bool_with_time(id.with("lit"), progress.is_some(), 0.08);
        let hover = ui.rect_contains_pointer(hit);
        let down = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());

        let mut square = Rect::from_center_size(pos2(cell.center().x, cell.min.y + 4.0 + side / 2.0), Vec2::splat(side));
        if down {
            square = square.translate(vec2(0.0, 1.0));
        }
        art(ui, look, square, sound, led(place.color), lit, hover, progress);
        let corner = side * 0.22;
        let p = ui.painter();
        if self.editing == Some(sound.id) {
            p.rect_stroke(square.expand(3.0), corner + 3.0, Stroke::new(2.0, look.accent), StrokeKind::Outside);
        }
        if r.has_focus() {
            p.rect_stroke(square.expand(6.0), corner + 6.0, Stroke::new(2.0, look.ink_soft), StrokeKind::Outside);
        }
        marks(ui, look, sound, pos2(square.max.x + 2.0, square.min.y - 2.0), small);

        p.galley(pos2(cell.center().x, name_top), name, look.ink);
        self.bind_line(ui, look, line, sound, if small { 10.0 } else { 11.0 }, Align2::CENTER_CENTER);

        self.respond(&r, sound, down);
        if can_move {
            if r.drag_started() && sound.mode != Mode::Hold {
                r.dnd_set_drag_payload(Dragged::Sound(sound.id));
            }
            self.drop_line(ui, look, square.expand2(vec2((cell.width() - side) / 2.0, 0.0)), &r, sound.id, place, gap, true);
        }
        r.on_hover_cursor(CursorIcon::PointingHand);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, look: &Look, rect: Rect, sound: &Sound, place: Place, can_move: bool, gap: f32) {
        const BIND: f32 = 150.0;
        let id = egui::Id::unique(("row", sound.id));
        let hit = Rect::from_min_max(rect.min, pos2(rect.max.x - BIND, rect.max.y));
        let r = ui.interact(hit, id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sound.name));
        let progress = self.progress(sound.id);
        let lit = ui.ctx().animate_bool_with_time(id.with("lit"), progress.is_some(), 0.08);
        let led = led(place.color);
        let hover = ui.rect_contains_pointer(rect);
        let down = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());

        let p = ui.painter();
        let idle = if hover { mix(look.raised, look.ink, 0.05) } else { look.raised };
        p.rect_filled(rect, 10.0, mix(idle, mix(look.raised, led, 0.22), lit));
        if let Some(at) = progress {
            let bar = Rect::from_min_max(pos2(rect.min.x + 10.0, rect.max.y - 3.0), pos2(rect.max.x - 10.0, rect.max.y - 1.0));
            p.rect_filled(Rect::from_min_max(bar.min, pos2(bar.min.x + bar.width() * at.clamp(0.0, 1.0), bar.max.y)), 1.0, led);
        }
        if self.editing == Some(sound.id) {
            p.rect_stroke(rect, 10.0, Stroke::new(2.0, look.accent), StrokeKind::Inside);
        } else if r.has_focus() {
            p.rect_stroke(rect, 10.0, Stroke::new(2.0, look.ink_soft), StrokeKind::Inside);
        }

        let mut square = Rect::from_min_size(pos2(rect.min.x + 8.0, rect.center().y - 20.0), Vec2::splat(40.0));
        if down {
            square = square.translate(vec2(0.0, 1.0));
        }
        art(ui, look, square, sound, led, lit, hover, None);

        let length = sound.seconds() * (sound.to - sound.from);
        let right = rect.max.x - BIND - 8.0;
        let time = p.text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, duration(length), regular(12.5), look.ink_soft);
        let mut x = time.min.x - 10.0;
        for (show, glyph) in flags(sound) {
            if show {
                x = p.text(pos2(x, rect.center().y), Align2::RIGHT_CENTER, glyph, icons(12.0), look.ink_soft).min.x - 8.0;
            }
        }
        let name = fitted(ui, &sound.name, bold(14.0), look.ink, x - square.max.x - 20.0, 1);
        p.galley(pos2(square.max.x + 14.0, rect.center().y - name.size().y / 2.0), name, look.ink);

        let line = Rect::from_min_max(pos2(rect.max.x - BIND, rect.min.y), pos2(rect.max.x - 12.0, rect.max.y));
        self.bind_line(ui, look, line, sound, 11.0, Align2::RIGHT_CENTER);

        self.respond(&r, sound, down);
        if can_move {
            if r.drag_started() && sound.mode != Mode::Hold {
                r.dnd_set_drag_payload(Dragged::Sound(sound.id));
            }
            self.drop_line(ui, look, rect, &r, sound.id, place, gap, false);
        }
        r.on_hover_cursor(CursorIcon::PointingHand);
    }

    /// Plays a sound when it's clicked, and opens its settings on the right. A hold-to-play sound
    /// stops in `let_go`.
    fn respond(&mut self, r: &egui::Response, sound: &Sound, down: bool) {
        if r.secondary_clicked() {
            self.editing = Some(sound.id);
        }
        if sound.mode == Mode::Hold {
            if down && self.held.is_none() {
                self.held = Some(sound.id);
                self.editing = Some(sound.id);
                self.link.send(Command::Press(sound.id));
            }
        } else if r.clicked() {
            self.editing = Some(sound.id);
            self.link.send(Command::Press(sound.id));
        }
    }

    /// The sound's keybind, or "Add keybind". Clicking it waits for a key.
    fn bind_line(&mut self, ui: &mut Ui, look: &Look, rect: Rect, sound: &Sound, size: f32, align: Align2) {
        let target = BindTarget::Sound(sound.id);
        let learning = self.status.learning == Some(target);
        let room = rect.width() - 8.0;
        let parts = sound.bind.filter(|_| !learning).map(|b| b.parts());
        // Keys that don't fit as keycaps, such as Ctrl+Shift+Alt+F12 under a small tile, become text.
        let fits = parts.as_ref().map(|p| keycaps_width(ui, p, size)).filter(|w| *w <= room);
        let text = match (&parts, fits) {
            (_, Some(_)) => None,
            (Some(parts), None) => Some(fitted(ui, &parts.join("+"), regular(size + 1.5), look.ink, room, 1)),
            (None, _) => {
                let words = if learning { "Press a key…" } else { "Add keybind" };
                Some(ui.painter().layout_no_wrap(words.to_owned(), regular(size + 1.5), look.ink))
            }
        };
        let width = fits.or(text.as_ref().map(|g| g.size().x)).unwrap_or_default();
        let spot = align.align_size_within_rect(vec2(width, rect.height()), rect).expand2(vec2(4.0, 0.0)).intersect(rect);
        let r = ui.interact(spot, ui.scope_id().with(("bind", sound.id)), Sense::click());
        r.widget_info(|| {
            let label = match sound.bind {
                Some(b) => format!("Keybind for {}: {b}", sound.name),
                None => format!("Add a keybind to {}", sound.name),
            };
            egui::WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        if r.is_pointer_button_down_on() {
            self.learn_touched = true;
        }
        let at = pos2(spot.min.x + 4.0, spot.center().y);
        let ink = if learning {
            look.accent
        } else if parts.is_some() || r.hovered() {
            look.ink
        } else {
            look.ink_soft
        };
        match (text, &parts) {
            (Some(g), _) => ui.painter().galley_with_override_text_color(at - vec2(0.0, g.size().y / 2.0), g, ink),
            (None, Some(parts)) => {
                let face = if r.hovered() { look.well_hover } else { look.well };
                keycaps(ui, at - vec2(0.0, 1.0), parts, size, face, look.ink);
            }
            (None, None) => {}
        }
        if r.has_focus() {
            ui.painter().rect_stroke(spot, 4.0, Stroke::new(2.0, look.ink_soft), StrokeKind::Outside);
        }
        let tip = if learning { "Press a key, or Esc to cancel" } else { "Click, then press a key" };
        if r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            let command = if learning { Command::CancelLearn } else { Command::Learn(target) };
            self.status.learning = (!learning).then_some(target);
            self.link.send(command);
        }
    }

    /// Shows where a dragged sound would land, and moves it there. Tiles get a line between them,
    /// rows a line above or below.
    #[allow(clippy::too_many_arguments)]
    fn drop_line(&mut self, ui: &Ui, look: &Look, rect: Rect, r: &egui::Response, id: u64, place: Place, gap: f32, across: bool) {
        let over = r.dnd_hover_payload::<Dragged>();
        let dropped = r.dnd_release_payload::<Dragged>();
        let Some(Dragged::Sound(moving)) = over.or(dropped.clone()).map(|d| *d) else { return };
        if moving == id {
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos()).unwrap_or(rect.center());
        let line = Stroke::new(3.0, look.accent);
        let after = if across {
            let after = pointer.x > rect.center().x;
            let x = if after { rect.max.x + gap / 2.0 } else { rect.min.x - gap / 2.0 };
            ui.painter().vline(x, rect.y_range(), line);
            after
        } else {
            let after = pointer.y > rect.center().y;
            let y = if after { rect.max.y + gap / 2.0 } else { rect.min.y - gap / 2.0 };
            ui.painter().hline(rect.x_range(), y, line);
            after
        };
        if dropped.is_some() {
            self.move_sound(moving, place.board, place.index + after as usize);
        }
    }
}

/// A sound's picture: a square in its board's colour with a shaded disc in it, and the first
/// letters of its name. While it plays, everything brightens and a ring shows how far along it is.
#[allow(clippy::too_many_arguments)]
fn art(ui: &Ui, look: &Look, square: Rect, sound: &Sound, led: Color32, lit: f32, hover: bool, progress: Option<f32>) {
    let side = square.width();
    let p = ui.painter();
    let idle = mix(look.pad, led, if hover { 0.26 } else { 0.16 });
    let face = mix(idle, mix(look.pad, led, 0.42), lit);
    p.rect_filled(square, side * 0.22, face);
    let center = square.center();
    let radius = side * 0.34;
    let band = (side * 0.045).max(2.5);
    let inner = mix(mix(led, look.pad, 0.08), mix(led, Color32::WHITE, 0.35), lit);
    let outer = mix(mix(led, look.pad, 0.5), led, lit);
    disc(ui, center, radius + 0.5, inner, outer);
    // The ring also hides the disc's unsmoothed edge.
    p.circle_stroke(center, radius + band / 2.0, Stroke::new(band, mix(face, Color32::BLACK, 0.45)));
    p.text(center, Align2::CENTER_CENTER, initials(&sound.name), bold(side * 0.27), ON_LED);
    if let Some(at) = progress {
        arc(ui, center, radius + band / 2.0, 0.0, at.clamp(0.001, 1.0), Stroke::new(band, look.pad_text));
    }
}

/// A filled circle that is `inner` in the middle and `outer` at the edge.
fn disc(ui: &Ui, center: Pos2, radius: f32, inner: Color32, outer: Color32) {
    const STEPS: u32 = 48;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, inner);
    for i in 0..=STEPS {
        let a = i as f32 / STEPS as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(center + radius * vec2(a.cos(), a.sin()), outer);
    }
    for i in 1..=STEPS {
        mesh.add_triangle(0, i, i + 1);
    }
    ui.painter().add(mesh);
}

/// Which of a sound's options are worth a small mark.
fn flags(sound: &Sound) -> [(bool, &'static str); 3] {
    [
        (sound.looping, icon::LOOP),
        (sound.heard_by == HeardBy::OnlyMe, icon::HEADPHONES),
        (sound.heard_by == HeardBy::OnlyOthers, icon::OTHERS),
    ]
}

/// Small round marks at a tile's top right corner, for looping and who hears it.
fn marks(ui: &Ui, look: &Look, sound: &Sound, corner: Pos2, small: bool) {
    let radius = if small { 9.0 } else { 11.0 };
    let mut center = corner + vec2(-radius, radius);
    for (show, glyph) in flags(sound) {
        if show {
            ui.painter().circle_filled(center, radius, look.deep);
            ui.painter().circle_stroke(center, radius, Stroke::new(1.0, look.line));
            ui.painter().text(center, Align2::CENTER_CENTER, glyph, icons(radius), look.ink);
            center.x -= radius * 2.0 + 2.0;
        }
    }
}

/// Like `fitted`, with each line centred on the point it's painted at.
fn centered(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap = TextWrapping { max_width: width, max_rows: rows, ..Default::default() };
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}
