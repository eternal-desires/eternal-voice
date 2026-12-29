//! The controls that Eternal Voice draws itself.

use super::look::*;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Key, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, Role, pos2, vec2,
};
use egui::text::{LayoutJob, TextWrapping};
use std::ops::RangeInclusive;
use std::sync::Arc;

/// Lays out text that ends in "…" when it doesn't fit.
pub fn fitted(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap = TextWrapping { max_width: width, max_rows: rows, ..Default::default() };
    ui.painter().layout_job(job)
}

fn focus_ring(ui: &Ui, r: &Response, rect: Rect, look: &Look) {
    if r.has_focus() {
        let stroke = Stroke::new(2.0, look.ink);
        ui.painter().rect_stroke(rect.expand(2.0), 8.0, stroke, StrokeKind::Outside);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one thing to do here.
    Main,
    Plain,
    /// No background until hovered.
    Quiet,
    Danger,
}

pub struct Button<'a> {
    icon: Option<&'a str>,
    text: &'a str,
    kind: Kind,
    width: Option<f32>,
    enabled: bool,
    left: bool,
    compact: bool,
}

pub fn button<'a>(icon: Option<&'a str>, text: &'a str, kind: Kind) -> Button<'a> {
    Button { icon, text, kind, width: None, enabled: true, left: false, compact: false }
}

impl Button<'_> {
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Lines its contents up with the list of boards.
    pub fn left(mut self) -> Self {
        self.left = true;
        self
    }

    /// Shows only the icon, and moves the text to a tooltip.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn show(self, ui: &mut Ui, look: &Look) -> Response {
        let font = if self.kind == Kind::Main { bold(14.0) } else { regular(14.0) };
        let shown = if self.compact { "" } else { self.text };
        let text = ui.painter().layout_no_wrap(shown.to_owned(), font, Color32::PLACEHOLDER);
        let icon = self.icon.map(|i| {
            ui.painter().layout_no_wrap(i.to_owned(), icons(14.0), Color32::PLACEHOLDER)
        });
        let gap = if icon.is_some() && !self.compact { 8.0 } else { 0.0 };
        let content = text.size().x + gap + icon.as_ref().map_or(0.0, |i| i.size().x);
        let pad = if self.compact { 20.0 } else { 24.0 };
        let size = vec2(self.width.unwrap_or(content + pad), 32.0);
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(size, sense);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, self.enabled, self.text));

        let hover = r.hovered() && self.enabled;
        let (fill, ink) = match self.kind {
            Kind::Main if hover => (mix(look.accent, look.casing, 0.15), look.on_accent),
            Kind::Main => (look.accent, look.on_accent),
            Kind::Plain if hover => (look.well_hover, look.ink),
            Kind::Plain => (look.well, look.ink),
            Kind::Quiet if hover => (look.well, look.ink),
            Kind::Quiet => (Color32::TRANSPARENT, look.ink),
            Kind::Danger if hover => (look.alarm, look.casing),
            Kind::Danger => (Color32::TRANSPARENT, look.alarm),
        };
        let fade = if self.enabled { 1.0 } else { 0.4 };
        ui.painter().rect_filled(rect, RADIUS, fill.gamma_multiply(fade));
        let ink = ink.gamma_multiply(fade);
        let mut x = if self.left { rect.min.x + 11.0 } else { rect.center().x - content / 2.0 };
        if let Some(i) = icon {
            let size = i.size();
            ui.painter().galley(pos2(x, rect.center().y - size.y / 2.0), i, ink);
            x += size.x + gap;
        }
        let y = rect.center().y - text.size().y / 2.0;
        ui.painter().galley(pos2(x, y), text, ink);
        focus_ring(ui, &r, rect, look);
        let r = if self.compact { r.on_hover_text(self.text) } else { r };
        if self.enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
    }
}

/// A button that is only an icon, explained by its tooltip.
pub fn icon_button(ui: &mut Ui, look: &Look, icon: &str, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    paint_icon_button(ui, look, rect, &r, icon, tip);
    r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_icon_button(ui: &Ui, look: &Look, rect: Rect, r: &Response, icon: &str, tip: &str) {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    if r.hovered() {
        ui.painter().rect_filled(rect, RADIUS, look.well);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, icons(15.0), look.ink);
    focus_ring(ui, r, rect, look);
}

/// A switch with its label on the left and an optional explanation below.
pub fn switch(ui: &mut Ui, look: &Look, on: &mut bool, label: &str, why: &str) -> bool {
    let width = ui.available_width();
    let text = fitted(ui, label, regular(14.0), look.ink, width - 52.0, 2);
    let why = (!why.is_empty())
        .then(|| fitted(ui, why, regular(12.5), look.ink_soft, width - 52.0, 4));
    let height = text.size().y + why.as_ref().map_or(0.0, |w| w.size().y + 2.0);
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, height.max(20.0)), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, label));

    let top = rect.min.y + if why.is_some() { 0.0 } else { (rect.height() - text.size().y) / 2.0 };
    let below = top + text.size().y + 2.0;
    ui.painter().galley(pos2(rect.min.x, top), text, look.ink);
    if let Some(w) = why {
        ui.painter().galley(pos2(rect.min.x, below), w, look.ink_soft);
    }
    let track = Rect::from_min_size(pos2(rect.max.x - 36.0, rect.min.y), vec2(36.0, 20.0));
    paint_switch(ui, look, &r, track, *on);
    r.on_hover_cursor(CursorIcon::PointingHand).changed()
}

/// A switch on its own, for a row that already says what it's for.
pub fn toggle(ui: &mut Ui, look: &Look, on: &mut bool, label: &str) -> bool {
    let (rect, mut r) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, label));
    paint_switch(ui, look, &r, rect, *on);
    r.on_hover_cursor(CursorIcon::PointingHand).changed()
}

fn paint_switch(ui: &Ui, look: &Look, r: &Response, track: Rect, on: bool) {
    let t = ui.ctx().animate_bool_with_time(r.id, on, 0.1);
    let off = mix(look.well, look.ink_soft, if r.hovered() { 0.45 } else { 0.3 });
    ui.painter().rect_filled(track, 10.0, mix(off, look.accent, t));
    let knob = pos2(egui::lerp(track.min.x + 10.0..=track.max.x - 10.0, t), track.center().y);
    let face = if look.modern { mix(look.ink, look.on_accent, t) } else { look.casing };
    ui.painter().circle_filled(knob, 7.0, face);
    focus_ring(ui, r, track, look);
}

/// A row of choices where one is always picked.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, look: &Look, value: &mut T, options: &[(T, &str)]) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    ui.painter().rect_filled(rect, RADIUS, look.well);
    let each = width / options.len() as f32;
    let mut changed = false;
    for (i, (option, label)) in options.iter().enumerate() {
        let cell = Rect::from_min_size(rect.min + vec2(each * i as f32, 0.0), vec2(each, 32.0));
        let r = ui.interact(cell, ui.scope_id().with(("choice", *label, i)), Sense::click());
        if r.clicked() && *value != *option {
            *value = *option;
            changed = true;
        }
        let on = *value == *option;
        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *label));
        let ink = if on {
            ui.painter().rect_filled(cell.shrink(3.0), 4.0, look.accent);
            look.on_accent
        } else if r.hovered() {
            look.ink
        } else {
            look.ink_soft
        };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, label, regular(13.0), ink);
        focus_ring(ui, &r, cell.shrink(3.0), look);
        r.on_hover_cursor(CursorIcon::PointingHand);
    }
    changed
}

/// A volume fader. With a level, its track doubles as the meter, like the LEDs beside a real one.
pub fn fader(ui: &mut Ui, look: &Look, label: &str, value: &mut f32, level: Option<f32>) -> bool {
    const MAX: f32 = crate::model::MAX_VOLUME;
    let (rect, mut r) =
        ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 10.0, 10.0));
    let before = *value;
    if r.double_clicked() {
        *value = 1.0;
    } else if r.dragged() || r.clicked() {
        if let Some(p) = r.interact_pointer_pos() {
            let t = (p.x - track.min.x) / track.width();
            *value = (t * MAX).clamp(0.0, MAX);
            // Full volume is where people usually want to be, so make it easy to hit.
            if (*value - 1.0).abs() < 0.025 {
                *value = 1.0;
            }
        }
    }
    if r.has_focus() {
        let step = ui.input(|i| {
            i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32
        });
        *value = (*value + step * 0.05).clamp(0.0, MAX);
    }
    let changed = *value != before;
    if changed {
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::slider(true, *value as f64 * 100.0, label));

    let x = track.min.x + track.width() * *value / MAX;
    if look.modern {
        slim(ui, look, &r, track, x, Some(track.min.x + track.width() / MAX));
        if let Some(level) = level {
            let under = Rect::from_min_max(pos2(track.min.x, track.center().y + 6.0), pos2(track.max.x, track.center().y + 8.0));
            meter(ui, under, level, look);
        }
        r.on_hover_text(format!("{:.0}%", *value * 100.0)).on_hover_cursor(CursorIcon::ResizeHorizontal);
        return changed;
    }
    let p = ui.painter();
    p.rect_filled(track, 3.0, look.well);
    match level {
        Some(level) => leds(ui, track.shrink2(vec2(3.0, 2.0)), level, look),
        None => {
            let filled = Rect::from_min_max(track.min, pos2(x, track.max.y));
            p.rect_filled(filled, 3.0, look.ink_soft);
        }
    }
    let full = track.min.x + track.width() / MAX;
    p.vline(full, track.max.y + 2.0..=track.max.y + 5.0, Stroke::new(1.0, look.ink_soft));
    let cap = Rect::from_center_size(pos2(x, track.center().y), vec2(9.0, 22.0));
    let grip = if r.hovered() || r.dragged() { look.ink } else { mix(look.ink, look.casing, 0.12) };
    p.rect_filled(cap, 3.0, grip);
    p.vline(cap.center().x, cap.shrink(5.0).y_range(), Stroke::new(1.0, look.casing));
    focus_ring(ui, &r, cap, look);
    r.on_hover_text(format!("{:.0}%", *value * 100.0))
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    changed
}

/// A plain slider for a setting that isn't a volume. Moves in whole steps; a double click goes back
/// to `default`.
pub fn slider(ui: &mut Ui, look: &Look, label: &str, value: &mut f32, range: RangeInclusive<f32>, default: f32) -> bool {
    let (low, high) = (*range.start(), *range.end());
    let (rect, mut r) =
        ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 10.0, 6.0));
    let before = *value;
    if r.double_clicked() {
        *value = default;
    } else if (r.dragged() || r.clicked())
        && let Some(p) = r.interact_pointer_pos()
    {
        let t = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
        *value = (low + t * (high - low)).round();
    }
    if r.has_focus() {
        let step = ui.input(|i| {
            i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32
        });
        *value = (*value + step).clamp(low, high);
    }
    let changed = *value != before;
    if changed {
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::slider(true, *value as f64, label));

    let x = track.min.x + track.width() * (*value - low) / (high - low);
    if look.modern {
        slim(ui, look, &r, track, x, None);
        r.on_hover_cursor(CursorIcon::ResizeHorizontal);
        return changed;
    }
    let p = ui.painter();
    p.rect_filled(track, 3.0, look.well);
    p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.max.y)), 3.0, look.ink_soft);
    let cap = Rect::from_center_size(pos2(x, track.center().y), vec2(9.0, 22.0));
    let grip = if r.hovered() || r.dragged() { look.ink } else { mix(look.ink, look.casing, 0.12) };
    p.rect_filled(cap, 3.0, grip);
    p.vline(cap.center().x, cap.shrink(5.0).y_range(), Stroke::new(1.0, look.casing));
    focus_ring(ui, &r, cap, look);
    r.on_hover_cursor(CursorIcon::ResizeHorizontal);
    changed
}

/// The modern layout's fader: a thin track, filled up to a round knob. `mark` shows where full
/// volume is.
fn slim(ui: &Ui, look: &Look, r: &Response, track: Rect, x: f32, mark: Option<f32>) {
    let p = ui.painter();
    let line = Rect::from_center_size(track.center(), vec2(track.width(), 4.0));
    p.rect_filled(line, 2.0, look.well);
    p.rect_filled(Rect::from_min_max(line.min, pos2(x, line.max.y)), 2.0, look.accent);
    if let Some(m) = mark {
        p.vline(m, line.min.y - 5.0..=line.min.y - 2.0, Stroke::new(1.0, look.ink_soft));
    }
    let hot = r.hovered() || r.dragged();
    let knob = pos2(x, line.center().y);
    p.circle_filled(knob, if hot { 8.0 } else { 7.0 }, look.accent);
    p.circle_filled(knob, 2.5, look.on_accent);
    if r.has_focus() {
        p.circle_stroke(knob, 11.0, Stroke::new(2.0, look.ink));
    }
}

/// A thin level meter, coloured like the LEDs: green, then amber, then red near the top.
fn meter(ui: &Ui, rect: Rect, level: f32, look: &Look) {
    let db = 20.0 * level.max(1e-6).log10();
    let t = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
    let p = ui.painter();
    p.rect_filled(rect, 1.0, mix(look.well, look.casing, 0.4));
    let color = match db {
        d if d > -3.0 => LEDS[1].1,
        d if d > -12.0 => LEDS[0].1,
        _ if look.dark => LEDS[3].1,
        _ => Color32::from_rgb(24, 158, 128),
    };
    p.rect_filled(Rect::from_min_max(rect.min, pos2(rect.min.x + rect.width() * t, rect.max.y)), 1.0, color);
}

/// Green up to -12 dB, amber up to -3 dB, red above. The scale covers 54 dB.
fn leds(ui: &Ui, rect: Rect, level: f32, look: &Look) {
    const STEP: f32 = 5.0;
    let count = (rect.width() / STEP) as usize;
    let db = 20.0 * level.max(1e-6).log10();
    for i in 0..count {
        let at = (i as f32 + 0.5) / count as f32 * 54.0 - 54.0;
        let cell = Rect::from_min_size(
            pos2(rect.min.x + i as f32 * STEP, rect.min.y),
            vec2(STEP - 2.0, rect.height()),
        );
        let color = match at {
            a if a > db => mix(look.well, look.ink_soft, 0.22),
            a if a > -3.0 => LEDS[1].1,
            a if a > -12.0 => LEDS[0].1,
            _ if look.dark => LEDS[3].1,
            _ => Color32::from_rgb(24, 158, 128),
        };
        ui.painter().rect_filled(cell, 1.0, color);
    }
}

/// How wide `keycaps` will be.
pub fn keycaps_width(ui: &Ui, parts: &[String], size: f32) -> f32 {
    let widths = parts.iter().map(|p| {
        let w = ui.painter().layout_no_wrap(p.clone(), bold(size), Color32::WHITE).size().x;
        (w + 10.0).max(size + 8.0)
    });
    widths.sum::<f32>() + 3.0 * parts.len().saturating_sub(1) as f32
}

/// Draws a shortcut as little keys, starting at the left and centred on `at.y`.
pub fn keycaps(ui: &Ui, at: Pos2, parts: &[String], size: f32, face: Color32, ink: Color32) {
    let mut x = at.x;
    for part in parts {
        let text = ui.painter().layout_no_wrap(part.clone(), bold(size), ink);
        let w = (text.size().x + 10.0).max(size + 8.0);
        let key = Rect::from_min_size(pos2(x, at.y - size / 2.0 - 4.0), vec2(w, size + 7.0));
        // A darker lip below makes it read as a key.
        ui.painter().rect_filled(key.translate(vec2(0.0, 2.0)), 4.0, mix(face, Color32::BLACK, 0.4));
        ui.painter().rect_filled(key, 4.0, face);
        let pos = key.center() - text.size() / 2.0;
        ui.painter().galley(pos, text, ink);
        x += w + 3.0;
    }
}

/// Draws a sound's shape. `bar` decides the colour from how far along each bar is.
pub fn waveform(ui: &Ui, rect: Rect, peaks: &[u8], bar: impl Fn(f32) -> Color32) {
    const STEP: f32 = 4.0;
    let count = (rect.width() / STEP) as usize;
    if peaks.is_empty() || count == 0 {
        return;
    }
    let loudest = peaks.iter().copied().max().unwrap_or(1).max(1) as f32;
    for i in 0..count {
        let a = i * peaks.len() / count;
        let b = ((i + 1) * peaks.len()).div_ceil(count).clamp(a + 1, peaks.len());
        let peak = peaks[a..b].iter().copied().max().unwrap_or(0) as f32 / loudest;
        // Quiet parts would vanish on a straight scale.
        let h = (peak.powf(0.7) * rect.height()).max(2.0);
        let x = rect.min.x + (i as f32 + 0.5) * STEP;
        let body = Rect::from_center_size(pos2(x, rect.center().y), vec2(STEP - 1.5, h));
        ui.painter().rect_filled(body, 1.0, bar((i as f32 + 0.5) / count as f32));
    }
}

/// A one-line text field in the app's style.
pub fn text_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width)
            .margin(egui::Margin::symmetric(10, 7))
            .font(regular(14.0)),
    )
}

pub fn caption(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(egui::RichText::new(text).font(regular(12.5)).color(look.ink_soft));
}

/// The modern layout's switch: a small track with the label in capitals after it.
pub fn pill_switch(ui: &mut Ui, look: &Look, on: &mut bool, label: &str, tip: &str) -> bool {
    let text = ui.painter().layout_job(caps(label, 12.0, look.ink));
    let (rect, mut r) = ui.allocate_exact_size(vec2(36.0 + 10.0 + text.size().x, 26.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, label));
    let t = ui.ctx().animate_bool_with_time(r.id, *on, 0.1);
    let track = Rect::from_min_size(pos2(rect.min.x, rect.center().y - 10.0), vec2(36.0, 20.0));
    let off = if r.hovered() { look.well_hover } else { look.well };
    let p = ui.painter();
    p.rect_filled(track, 10.0, mix(off, look.accent, t));
    let knob = pos2(egui::lerp(track.min.x + 10.0..=track.max.x - 10.0, t), track.center().y);
    p.circle_filled(knob, 7.0, mix(look.ink, look.on_accent, t));
    let ink = if *on || r.hovered() { look.ink } else { look.ink_soft };
    p.galley(pos2(track.max.x + 10.0, rect.center().y - text.size().y / 2.0), text, ink);
    focus_ring(ui, &r, track, look);
    let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
    r.on_hover_cursor(CursorIcon::PointingHand).changed()
}

/// An icon button that stays lit while it's chosen.
pub fn icon_toggle(ui: &mut Ui, look: &Look, icon: &str, tip: &str, on: bool, size: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, tip));
    let p = ui.painter();
    if on {
        p.rect_filled(rect, RADIUS, look.well);
    } else if r.hovered() {
        p.rect_filled(rect, RADIUS, mix(look.well, look.casing, 0.5));
    }
    let ink = if on { look.accent } else if r.hovered() { look.ink } else { look.ink_soft };
    p.text(rect.center(), Align2::CENTER_CENTER, icon, icons(15.0), ink);
    focus_ring(ui, &r, rect, look);
    r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand)
}

/// A small dark box with a number in it, beside a slider.
pub fn badge(ui: &Ui, look: &Look, right_center: Pos2, text: &str) -> Rect {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), bold(12.0), look.accent);
    let size = vec2((galley.size().x + 12.0).max(34.0), 20.0);
    let rect = Rect::from_min_size(pos2(right_center.x - size.x, right_center.y - size.y / 2.0), size);
    ui.painter().rect_filled(rect, 4.0, look.deep);
    ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, look.line), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.accent);
    rect
}

/// A label on the left and a value badge on the right, above a slider.
pub fn slider_label(ui: &mut Ui, look: &Look, label: &str, value: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let text = fitted(ui, label, regular(13.5), look.ink_soft, rect.width() - 50.0, 1);
    ui.painter().galley(pos2(rect.min.x, rect.center().y - text.size().y / 2.0), text, look.ink_soft);
    badge(ui, look, pos2(rect.max.x - 4.0, rect.center().y), value);
}

/// Part of a circle, from `from` to `to` in turns, clockwise from the top.
pub fn arc(ui: &Ui, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let steps = ((to - from).abs() * 64.0).ceil().max(2.0) as usize;
    let points = (0..=steps)
        .map(|i| {
            let turn = from + (to - from) * i as f32 / steps as f32;
            let a = turn * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            center + radius * vec2(a.cos(), a.sin())
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, stroke));
}

/// Up to two letters that stand for a name: "Drum roll" is "DR", "Airhorn" is "AI".
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let first = |w: &str| w.chars().find(|c| c.is_alphanumeric());
    let letters: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().filter(|c| c.is_alphanumeric()).take(2).collect(),
        [a, b, ..] => first(a).into_iter().chain(first(b)).collect(),
    };
    letters.to_uppercase()
}

#[cfg(test)]
mod tests {
    #[test]
    fn initials_pick_two_letters() {
        let i = super::initials;
        assert_eq!([i("Drum roll"), i("Airhorn"), i("  "), i("Ba dum tss"), i("- x")], ["DR", "AI", "?", "BD", "X"]);
    }
}
