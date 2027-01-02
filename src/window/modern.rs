//! The modern layout. Sections are listed on the left, boards are tabs above the sounds, the sound
//! or board that was picked stays open on the right, and the microphone's switches and the volumes
//! sit in a bar along the bottom. It shows the same things as the classic layout and sends the
//! background app the same commands.

use super::editor::section;
use super::look::*;
use super::widgets::*;
use super::{Dragged, Tiles, View, Window, list};
use crate::model::*;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Margin, Rect, RichText, Sense,
    Shadow, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

/// Below this window width the list of sections only shows icons.
const NARROW_BELOW: f32 = 1000.0;

impl Window {
    /// Returns where the sounds are.
    pub(super) fn modern(&mut self, ui: &mut Ui, look: &Look) -> Rect {
        // A name being typed is kept when Settings, a sound or another board takes the panel's place.
        let panel = self.view == View::Board && self.editing.is_none();
        if self.naming.as_ref().is_some_and(|(id, _)| !panel || *id != self.config.active) {
            self.finish_naming();
        }
        let fill = |color| Frame::new().fill(color);
        let width = ui.max_rect().width();
        let narrow = self.prefs.narrow || width < NARROW_BELOW;
        egui::Panel::bottom("bar")
            .exact_size(60.0)
            .show_separator_line(look.oled)
            .frame(fill(look.deep).inner_margin(Margin::symmetric(18, 0)))
            .show(ui, |ui| self.bar(ui, look));
        egui::Panel::left("nav")
            .exact_size(if narrow { 68.0 } else { 208.0 })
            .resizable(false)
            .show_separator_line(look.oled)
            .frame(fill(look.recess).inner_margin(Margin::symmetric(10, 14)))
            .show(ui, |ui| self.nav(ui, look, narrow, width < NARROW_BELOW));
        if self.view == View::Board {
            egui::Panel::right("side")
                .exact_size(if width < 1100.0 { 284.0 } else { 312.0 })
                .resizable(false)
                .show_separator_line(look.oled)
                .frame(fill(look.raised).inner_margin(Margin::same(18)))
                .show(ui, |ui| match self.editing {
                    Some(_) => self.editor(ui, look),
                    None => self.board_panel(ui, look),
                });
        }
        egui::CentralPanel::default()
            .frame(fill(look.casing).inner_margin(Margin { left: 22, right: 10, top: 18, bottom: 0 }))
            .show(ui, |ui| match self.view {
                View::Board => {
                    self.toolbar(ui, look);
                    self.banners(ui, look);
                    self.tiles(ui, look);
                }
                View::Settings => self.settings(ui, look),
            })
            .response
            .rect
    }

    /// A click anywhere but a keybind button stops waiting for a key, so that a stray click on
    /// "Add keybind" can't take the next key typed.
    pub(super) fn stop_learning_elsewhere(&mut self, ui: &Ui) {
        if self.status.learning.is_some() && !self.learn_touched && ui.input(|i| i.pointer.any_pressed()) {
            self.status.learning = None;
            self.link.send(Command::CancelLearn);
        }
    }

    /// Keeps the board name that was being typed when its field went away.
    fn finish_naming(&mut self) {
        let Some((id, typed)) = self.naming.take() else { return };
        let name = typed.trim().to_string();
        let Some(b) = self.config.board_mut(id) else { return };
        if !name.is_empty() && name != b.name {
            b.name = name.clone();
            let color = b.color;
            self.link.send(Command::EditBoard { id, name, color });
        }
    }

    fn select_board(&mut self, id: u64) {
        self.config.active = id;
        self.view = View::Board;
        self.search.clear();
        self.editing = None;
        self.link.send(Command::SelectBoard(id));
    }

    // --- The list of sections ---

    fn nav(&mut self, ui: &mut Ui, look: &Look, narrow: bool, forced: bool) {
        let area = ui.max_rect();
        let logo = self.logo(ui.ctx());
        let (top, _) = ui.allocate_exact_size(vec2(area.width(), 40.0), Sense::hover());
        let mark = if narrow {
            Rect::from_center_size(top.center(), Vec2::splat(30.0))
        } else {
            Rect::from_min_size(pos2(top.min.x + 8.0, top.center().y - 15.0), Vec2::splat(30.0))
        };
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(logo, mark, whole, Color32::WHITE);
        if !narrow {
            let name = ui.painter().layout_job(caps("Eternal Voice", 14.5, look.ink));
            let at = pos2(mark.max.x + 10.0, top.center().y - name.size().y / 2.0);
            ui.painter().galley(at, name, look.ink);
        }
        ui.add_space(22.0);
        if nav_item(ui, look, icon::BOLT, "Soundboard", self.view == View::Board, narrow) {
            self.view = View::Board;
        }

        let footer = 44.0 + if forced { 0.0 } else { 6.0 + 34.0 };
        let bottom = Rect::from_min_max(pos2(area.min.x, area.max.y - footer), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(bottom), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if nav_item(ui, look, icon::SETTINGS, "Settings", self.view == View::Settings, narrow) {
                self.view = View::Settings;
            }
            // A narrow window always gets the narrow list, so there's nothing to switch then.
            if forced {
                return;
            }
            let tip = if narrow { "Show names" } else { "Show only icons" };
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            if r.hovered() {
                ui.painter().rect_filled(rect, 8.0, mix(look.recess, look.ink, 0.06));
            }
            let glyph = if narrow { icon::RIGHT } else { icon::LEFT };
            let ink = if r.hovered() { look.ink } else { look.ink_soft };
            for dx in [-4.0, 4.0] {
                let at = rect.center() + vec2(dx, 0.0);
                ui.painter().text(at, Align2::CENTER_CENTER, glyph, icons(11.0), ink);
            }
            if r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.prefs.narrow = !self.prefs.narrow;
                self.prefs.save();
            }
        });
    }

    fn logo(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let style = self.config.settings.icon as usize;
        self.logo
            .get_or_insert_with(|| {
                let pixels = crate::icon::render_style(64, false, style);
                let image = egui::ColorImage::from_rgba_unmultiplied([64, 64], &pixels);
                ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
            })
            .id()
    }

    // --- Above the sounds ---

    fn toolbar(&mut self, ui: &mut Ui, look: &Look) {
        let active = self.config.active;
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            let room = ui.available_width() - 12.0;
            self.search_field(ui, look, (room - 132.0 - 12.0).max(120.0));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                if button(Some(icon::ADD), "Add sounds", Kind::Main).show(ui, look).clicked() {
                    self.pick_files(active);
                }
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            // Measured: the switches and view buttons take 373 points, Stop sounds 123.
            let compact = ui.available_width() < 520.0;
            let any = !self.status.playing.is_empty();
            let stop = button(Some(icon::STOP), "Stop sounds", Kind::Plain).compact(compact).enabled(any);
            if stop.show(ui, look).clicked() {
                self.link.send(Command::StopAll);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                for (tiles, glyph, tip) in [
                    (Tiles::List, icon::LIST, "List"),
                    (Tiles::Large, icon::LARGE_TILES, "Large tiles"),
                    (Tiles::Small, icon::SMALL_TILES, "Small tiles"),
                ] {
                    let on = self.prefs.tiles == tiles;
                    if icon_toggle(ui, look, glyph, tip, on, 30.0).clicked() && !on {
                        self.prefs.tiles = tiles;
                        self.prefs.save();
                    }
                }
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.x = 18.0;
                let mut muted = self.config.settings.monitor_volume <= 0.0;
                let tip = "Sounds still play for others, but not in your headphones.";
                if pill_switch(ui, look, &mut muted, "Mute for me", tip) {
                    let (s, prefs) = (&mut self.config.settings, &mut self.prefs);
                    if muted {
                        prefs.unmuted = Some(s.monitor_volume);
                        s.monitor_volume = 0.0;
                    } else {
                        let back = prefs.unmuted.take().filter(|v| *v > 0.0);
                        s.monitor_volume = back.unwrap_or(Settings::default().monitor_volume);
                    }
                    self.prefs.save();
                    self.change_settings();
                }
                let tip = "Turns every keybind on or off.";
                if pill_switch(ui, look, &mut self.config.settings.binds_on, "Keybinds", tip) {
                    self.change_settings();
                }
            });
        });
        ui.add_space(12.0);
        self.board_tabs(ui, look);
        ui.add_space(14.0);
        if self.status.importing > 0 {
            let n = self.status.importing;
            caption(ui, look, &format!("Adding {n} sound{}…", if n == 1 { "" } else { "s" }));
        }
    }

    fn search_field(&mut self, ui: &mut Ui, look: &Look, width: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let filled = !self.search.is_empty();
        let right = if filled { 40.0 } else { 16.0 };
        let field = Rect::from_min_max(pos2(rect.min.x + 42.0, rect.min.y), pos2(rect.max.x - right, rect.max.y));
        ui.painter().rect_filled(rect, 20.0, look.deep);
        let edit = egui::TextEdit::singleline(&mut self.search)
            .hint_text("Search all sounds")
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(regular(15.0))
            .desired_width(field.width())
            .min_size(field.size())
            .align(Align2::LEFT_CENTER);
        let r = ui.put(field, edit);
        let ring = if r.has_focus() { look.accent } else { look.line };
        ui.painter().rect_stroke(rect, 20.0, Stroke::new(1.0, ring), StrokeKind::Inside);
        let glass = pos2(rect.min.x + 22.0, rect.center().y);
        ui.painter().text(glass, Align2::CENTER_CENTER, icon::SEARCH, icons(15.0), look.ink_soft);
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search.clear();
        }
        if filled {
            let spot = Rect::from_center_size(pos2(rect.max.x - 22.0, rect.center().y), Vec2::splat(26.0));
            let x = ui.interact(spot, ui.scope_id().with("clear search"), Sense::click());
            x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear the search"));
            if x.hovered() {
                ui.painter().circle_filled(spot.center(), 13.0, look.well);
            }
            ui.painter().text(spot.center(), Align2::CENTER_CENTER, icon::CLOSE, icons(11.0), look.ink_soft);
            if x.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.search.clear();
            }
        }
    }

    // --- Boards ---

    fn board_tabs(&mut self, ui: &mut Ui, look: &Look) {
        const TOOL: f32 = 32.0;
        let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, 50.0), Sense::hover());
        ui.painter().rect_filled(strip, 10.0, look.raised);
        if look.oled {
            ui.painter().rect_stroke(strip, 10.0, Stroke::new(1.0, look.line), StrokeKind::Inside);
        }
        let tools = Rect::from_min_max(pos2(strip.max.x - 3.0 * TOOL - 22.0, strip.min.y), strip.max);
        let shelf = Rect::from_min_max(strip.min + vec2(6.0, 0.0), pos2(tools.min.x - 6.0, strip.max.y));
        let line = Stroke::new(1.0, look.line);
        ui.painter().vline(tools.min.x, strip.min.y + 13.0..=strip.max.y - 13.0, line);

        let searching = !self.search.trim().is_empty();
        let active = self.config.active;
        // A board picked from the menu, by keybind or just made may be past the edge of the strip.
        let reveal = !searching && self.tabs_shown != Some(active);
        let mut send = None;
        ui.scope_builder(UiBuilder::new().max_rect(shelf), |ui| {
            // There's no scroll bar, so the mouse wheel scrolls the tabs sideways.
            ui.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal()
                .id_salt("tabs")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (i, board) in self.config.boards.iter().enumerate() {
                            let selected = board.id == active && !searching;
                            if let Some(command) = tab(ui, look, board, i, selected, selected && reveal) {
                                send = Some(command);
                            }
                        }
                    });
                });
        });
        if reveal {
            self.tabs_shown = Some(active);
        }
        match send {
            Some(Command::SelectBoard(id)) => self.select_board(id),
            Some(command) => self.link.send(command),
            None => {}
        }

        ui.scope_builder(UiBuilder::new().max_rect(tools.shrink2(vec2(11.0, 9.0))), |ui| {
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let all = icon_button(ui, look, icon::DOWN, "All boards");
                self.board_menu(&all, look);
                let open = self.editing.is_none() && !searching;
                if icon_toggle(ui, look, icon::TUNE, "Board settings", open, TOOL).clicked() {
                    if searching {
                        self.select_board(self.config.active);
                    }
                    self.editing = None;
                }
                if icon_button(ui, look, icon::ADD, "New board").clicked() {
                    self.view = View::Board;
                    self.search.clear();
                    self.editing = None;
                    self.link.send(Command::AddBoard);
                }
            });
        });
    }

    /// Every board in a menu, for when there are more tabs than fit.
    fn board_menu(&mut self, button: &egui::Response, look: &Look) {
        let mut chosen = None;
        egui::Popup::menu(button).width(250.0).show(|ui| {
            ui.set_width(250.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            let room = (ui.ctx().content_rect().max.y - button.rect.max.y - 40.0).max(120.0);
            egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                for b in &self.config.boards {
                    let (rect, r) = ui.allocate_exact_size(vec2(250.0, 34.0), Sense::click());
                    let on = b.id == self.config.active;
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &b.name));
                    let p = ui.painter();
                    if r.hovered() || on {
                        p.rect_filled(rect, RADIUS, if r.hovered() { look.well_hover } else { look.well });
                    }
                    let chip = Rect::from_center_size(pos2(rect.min.x + 17.0, rect.center().y), Vec2::splat(16.0));
                    p.rect_filled(chip, 4.0, led(b.color));
                    let count = p.text(
                        pos2(rect.max.x - 10.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        b.sounds.len().to_string(),
                        regular(12.5),
                        look.ink_soft,
                    );
                    let font = if on { bold(14.0) } else { regular(14.0) };
                    let name = fitted(ui, &b.name, font, look.ink, count.min.x - rect.min.x - 44.0, 1);
                    p.galley(pos2(rect.min.x + 34.0, rect.center().y - name.size().y / 2.0), name, look.ink);
                    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        chosen = Some(b.id);
                        ui.close();
                    }
                }
            });
        });
        if let Some(id) = chosen {
            self.select_board(id);
        }
    }

    /// The right-hand panel while no sound is picked: the selected board's name, colour and keybind.
    fn board_panel(&mut self, ui: &mut Ui, look: &Look) {
        let b = self.active_board();
        let (id, color, bind, count, saved) = (b.id, b.color, b.bind, b.sounds.len(), b.name.clone());
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.label(caps("Board", 11.5, look.ink_soft));
        });
        let mut name = match &self.naming {
            Some((naming, typed)) if *naming == id => typed.clone(),
            _ => saved.clone(),
        };
        let field = egui::TextEdit::singleline(&mut name)
            .id_salt(("board name", id))
            .hint_text("Name")
            .font(bold(18.0))
            .char_limit(40)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 8));
        let r = ui.add(field);
        if r.changed() {
            self.naming = Some((id, name.clone()));
        }
        if r.lost_focus() {
            let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let name = name.trim().to_string();
            if !cancelled && !name.is_empty() && name != saved {
                if let Some(b) = self.config.board_mut(id) {
                    b.name = name.clone();
                }
                self.link.send(Command::EditBoard { id, name, color });
            }
            self.naming = None;
        }
        caption(ui, look, &format!("{count} sound{}", if count == 1 { "" } else { "s" }));
        ui.add_space(4.0);

        let room = ui.available_height() - 46.0;
        egui::ScrollArea::vertical().max_height(room).auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width() - 4.0);
            section(ui, look, "Color");
            self.colors(ui, look, id, color);
            section(ui, look, "Keybind to switch to this board");
            self.bind_button(ui, look, BindTarget::Board(id), bind);
            ui.add_space(20.0);
            Frame::new()
                .fill(mix(look.raised, look.ink, 0.04))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for line in [
                        "Click a sound to play it. Its settings open here.",
                        "Drag sounds to reorder them, or onto another tab to move them.",
                        if super::system::takes_files() {
                            "Drop files on the window to add them to this board."
                        } else {
                            "Choose several files at once to add them all to this board."
                        },
                    ] {
                        caption(ui, look, line);
                    }
                });
        });
        ui.add_space(10.0);
        let width = ui.available_width();
        let last = self.config.boards.len() < 2;
        let delete = button(Some(icon::DELETE), "Delete board", Kind::Danger).width(width).enabled(!last);
        if delete.show(ui, look).clicked() {
            self.link.send(Command::DeleteBoard(id));
        }
    }

    // --- The bar along the bottom ---

    fn bar(&mut self, ui: &mut Ui, look: &Look) {
        let area = ui.max_rect();
        let edge = Stroke::new(1.0, look.line);
        ui.painter().hline(area.min.x - 18.0..=area.max.x + 18.0, area.min.y, edge);
        let before = self.config.settings.clone();
        let whose = self.profile_in_use().map(|p| format!(" This is for the profile {}, which is in use.", p.name));
        let whose = whose.unwrap_or_default();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let s = &mut self.config.settings;
            let echo = "Hear your own voice in your headphones. Wear headphones, or it will echo.";
            pill_switch(ui, look, &mut s.hear_mic, "Hear myself", echo);
            divider(ui, look);
            let mut noise = self.noise_in_use();
            let tip = "Takes fans, hum and typing out of your microphone. Others hear you 30 ms later.";
            pill_switch(ui, look, &mut noise.reduction, "Noise reduction", &format!("{tip}{whose}"));
            divider(ui, look);
            let tip = "Silences your microphone while you aren't talking. Its level is under the volumes.";
            pill_switch(ui, look, &mut noise.gate, "Noise gate", &format!("{tip}{whose}"));
            self.set_noise_in_use(noise);

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let volumes = volume_button(ui, look);
                self.volumes(&volumes, look);
                self.mic_button(ui, look);
                ui.add_space(12.0);
                self.listening(ui, look);
            });
        });
        if self.config.settings != before {
            self.change_settings();
        }
    }

    fn mic_button(&mut self, ui: &mut Ui, look: &Look) {
        let muted = self.config.settings.mic_muted;
        let (glyph, tip) = if muted {
            (icon::MIC_OFF, "Unmute your microphone")
        } else {
            (icon::MIC, "Mute your microphone")
        };
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, !muted, "Microphone"));
        let p = ui.painter();
        if r.hovered() {
            p.rect_filled(rect, RADIUS, look.well);
        }
        let ink = if muted { look.alarm } else { look.ink };
        p.text(rect.center() - vec2(0.0, 3.0), Align2::CENTER_CENTER, glyph, icons(17.0), ink);
        // How loud the microphone is right now, as a short bar under it.
        let level = if muted { 0.0 } else { self.status.mic_level * gain(self.config.settings.mic_volume) };
        let db = 20.0 * level.max(1e-6).log10();
        let t = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
        let track = Rect::from_center_size(pos2(rect.center().x, rect.max.y - 7.0), vec2(18.0, 2.5));
        p.rect_filled(track, 1.0, look.well);
        p.rect_filled(Rect::from_min_max(track.min, pos2(track.min.x + track.width() * t, track.max.y)), 1.0, look.accent);
        if r.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.config.settings.mic_muted = !muted;
        }
    }

    /// Which apps hear the virtual microphone, and what it's called in their settings.
    fn listening(&mut self, ui: &mut Ui, look: &Look) {
        let info = &self.status.info;
        let green = if look.dark { LEDS[3].1 } else { Color32::from_rgb(24, 158, 128) };
        let (title, how, dot) = match &info.virtual_mic {
            None => (
                "No virtual microphone".to_string(),
                "Other apps can't hear Eternal Voice yet.".to_string(),
                look.alarm,
            ),
            Some(mic) => {
                let title = match info.listeners.len() {
                    0 => "No app is listening".to_string(),
                    1 => format!("{} is listening", info.listeners[0]),
                    _ => format!("{} are listening", list(&info.listeners)),
                };
                let dot = if info.listeners.is_empty() { look.ink_soft } else { green };
                (title, format!("Choose this microphone in other apps: {mic}"), dot)
            }
        };
        let room = (ui.available_width() - 20.0).min(380.0);
        if room < 60.0 {
            return;
        }
        let top = fitted(ui, &title, bold(13.0), look.ink, room, 1);
        let below = fitted(ui, &how, regular(11.5), look.ink_soft, room, 1);
        let width = top.size().x.max(below.size().x) + 18.0;
        let (rect, r) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let p = ui.painter();
        let y = rect.center().y - (top.size().y + below.size().y + 2.0) / 2.0;
        p.circle_filled(pos2(rect.min.x + 4.5, y + top.size().y / 2.0), 4.5, dot);
        let next = y + top.size().y + 2.0;
        p.galley(pos2(rect.min.x + 18.0, y), top, look.ink);
        p.galley(pos2(rect.min.x + 18.0, next), below, look.ink_soft);
        r.on_hover_text(how);
    }

    /// The volumes, in a panel that opens above the speaker button.
    fn volumes(&mut self, button: &egui::Response, look: &Look) {
        let shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(90) };
        let frame = Frame::new()
            .fill(look.raised)
            .stroke(Stroke::new(1.0, look.line))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(18))
            .shadow(shadow);
        let mut noise = self.noise_in_use();
        egui::Popup::from_toggle_button_response(button)
            .align(egui::RectAlign::TOP_END)
            .gap(10.0)
            .frame(frame)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(300.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                let info = &self.status.info;
                let s = &mut self.config.settings;
                heading(ui, look, icon::MIC, "Microphone");
                slider_label(ui, look, "Microphone volume", &percent(s.mic_volume));
                let level = if s.mic_muted { 0.0 } else { self.status.mic_level * gain(s.mic_volume) };
                fader(ui, look, "Microphone volume", &mut s.mic_volume, Some(level));
                caption(ui, look, info.mic.as_deref().unwrap_or("No microphone found"));
                if noise.reduction {
                    ui.add_space(6.0);
                    slider_label(ui, look, "Noise reduction strength", &format!("{:.0}%", noise.strength));
                    let strength = &mut noise.strength;
                    slider(ui, look, "Noise reduction strength", strength, STRENGTH_LOWEST..=100.0, 100.0);
                }
                if noise.gate {
                    ui.add_space(6.0);
                    slider_label(ui, look, "Noise gate level", &format!("{:.0} dB", noise.gate_level));
                    let default = denoise::gate::DEFAULT_THRESHOLD_DB;
                    slider(ui, look, "Noise gate level", &mut noise.gate_level, GATE_LOWEST..=0.0, default);
                }
                ui.add_space(14.0);
                heading(ui, look, icon::BOLT, "Soundboard");
                slider_label(ui, look, "Sounds for others", &percent(s.out_volume));
                fader(ui, look, "Sounds for others", &mut s.out_volume, None);
                ui.add_space(6.0);
                slider_label(ui, look, "Sounds for you", &percent(s.monitor_volume));
                fader(ui, look, "Sounds for you", &mut s.monitor_volume, None);
                caption(ui, look, info.monitor.as_deref().unwrap_or("No headphones found"));
            });
        self.set_noise_in_use(noise);
    }
}

fn percent(volume: f32) -> String {
    format!("{:.0}", volume * 100.0)
}

/// One entry in the list of sections.
fn nav_item(ui: &mut Ui, look: &Look, glyph: &str, label: &str, selected: bool, narrow: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    let hover = r.hovered();
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 8.0, mix(look.recess, look.accent, 0.12));
        let bar = Rect::from_min_size(pos2(rect.min.x, rect.min.y + 12.0), vec2(3.0, rect.height() - 24.0));
        p.rect_filled(bar, 1.5, look.accent);
    } else if hover {
        p.rect_filled(rect, 8.0, mix(look.recess, look.ink, 0.06));
    }
    if r.has_focus() {
        p.rect_stroke(rect, 8.0, Stroke::new(2.0, look.ink), StrokeKind::Inside);
    }
    let ink = if selected {
        look.accent
    } else if hover {
        look.ink
    } else {
        mix(look.ink, look.ink_soft, 0.4)
    };
    let x = if narrow { rect.center().x } else { rect.min.x + 23.0 };
    p.text(pos2(x, rect.center().y), Align2::CENTER_CENTER, glyph, icons(17.0), ink);
    if !narrow {
        let text = p.layout_job(caps(label, 13.0, ink));
        p.galley(pos2(rect.min.x + 46.0, rect.center().y - text.size().y / 2.0), text, ink);
    }
    let r = if narrow { r.on_hover_text(label) } else { r };
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// One board in the row of tabs. Returns what to tell the background app, if anything.
fn tab(ui: &mut Ui, look: &Look, board: &Board, index: usize, selected: bool, reveal: bool) -> Option<Command> {
    let font = if selected { bold(14.0) } else { regular(14.0) };
    let name = fitted(ui, &board.name, font, look.ink, 160.0, 1);
    let width = 12.0 + 22.0 + 9.0 + name.size().x + 14.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width, 50.0), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &board.name));
    if reveal {
        r.scroll_to_me(Some(Align::Center));
    }
    let pill = rect.shrink2(vec2(0.0, 7.0));
    let p = ui.painter();
    if selected {
        p.rect_filled(pill, 8.0, mix(look.raised, look.ink, 0.07));
        let under = Rect::from_min_max(pos2(pill.min.x + 10.0, rect.max.y - 3.0), pos2(pill.max.x - 10.0, rect.max.y));
        p.rect_filled(under, 1.5, look.accent);
    } else if r.hovered() {
        p.rect_filled(pill, 8.0, mix(look.raised, look.ink, 0.04));
    }
    if r.has_focus() {
        p.rect_stroke(pill, 8.0, Stroke::new(2.0, look.ink_soft), StrokeKind::Inside);
    }
    let chip = Rect::from_center_size(pos2(pill.min.x + 23.0, pill.center().y), Vec2::splat(22.0));
    p.rect_filled(chip, 6.0, led(board.color));
    let letter = board.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string());
    p.text(chip.center(), Align2::CENTER_CENTER, letter.unwrap_or_default(), bold(12.0), ON_LED);
    let ink = if selected || r.hovered() { look.ink } else { look.ink_soft };
    p.galley(pos2(chip.max.x + 9.0, pill.center().y - name.size().y / 2.0), name, ink);

    let mut send = None;
    if r.drag_started() {
        r.dnd_set_drag_payload(Dragged::Board(board.id));
    }
    if r.dnd_hover_payload::<Dragged>().is_some() {
        p.rect_stroke(pill, 8.0, Stroke::new(2.0, look.accent), StrokeKind::Inside);
    }
    if let Some(d) = r.dnd_release_payload::<Dragged>() {
        send = Some(match *d {
            Dragged::Sound(id) => Command::MoveSound { id, board: board.id, to: usize::MAX },
            Dragged::Board(id) => Command::MoveBoard { id, to: index },
        });
    }
    // The tip names the keybind, which looks up the key's name, so it's made only when shown.
    let r = r.on_hover_ui(|ui| {
        let n = board.sounds.len();
        let mut tip = format!("{n} sound{}", if n == 1 { "" } else { "s" });
        if let Some(bind) = board.bind {
            tip += &format!(". Keybind: {bind}");
        }
        ui.label(tip);
    });
    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        send = Some(Command::SelectBoard(board.id));
    }
    send
}

fn divider(ui: &mut Ui, look: &Look) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, look.line));
}

fn volume_button(ui: &mut Ui, look: &Look) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Volumes"));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
    let p = ui.painter();
    if open || r.hovered() {
        p.rect_filled(rect, RADIUS, look.well);
    }
    if open {
        p.rect_stroke(rect, RADIUS, Stroke::new(1.5, look.accent), StrokeKind::Inside);
    }
    let ink = if open { look.accent } else { look.ink };
    p.text(rect.center(), Align2::CENTER_CENTER, icon::VOLUME, icons(17.0), ink);
    r.on_hover_text("Volumes").on_hover_cursor(CursorIcon::PointingHand)
}

/// An icon and a title in capitals, at the top of a group of sliders.
fn heading(ui: &mut Ui, look: &Look, glyph: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).font(icons(15.0)).color(look.ink));
        ui.label(caps(title, 13.0, look.ink));
    });
    ui.add_space(2.0);
}
