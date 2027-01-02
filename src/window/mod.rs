//! The interface. It runs as its own process and only shows and edits what the background app knows.

#[cfg(feature = "drive")]
mod drive;
mod editor;
#[cfg(target_os = "linux")]
#[path = "linux/learn.rs"]
mod learn;
mod link;
mod look;
mod modern;
mod pads;
mod profiles;
#[cfg_attr(target_os = "linux", path = "linux/programs.rs")]
mod programs;
mod settings;
mod strip;
#[cfg_attr(target_os = "linux", path = "linux/system.rs")]
mod system;
#[cfg(windows)]
mod taskbar;
mod tiles;
mod widgets;

use crate::keys::Bind;
use crate::model::*;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Frame, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use link::Link;
use look::*;
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::{Duration, Instant};
use widgets::*;
#[cfg(windows)]
use windows::Win32::Foundation::HWND;

#[cfg(windows)]
pub use system::{Dialog, ask, busy, tell};
pub use system::{message, open_url};

#[derive(Clone, Copy, PartialEq)]
enum View {
    Board,
    Settings,
}

pub struct Window {
    link: Link,
    config: Config,
    status: Status,
    view: View,
    editing: Option<u64>,
    search: String,
    /// The board being renamed, and what's been typed so far.
    naming: Option<(u64, String)>,
    toasts: Vec<(Notice, Instant)>,
    /// A hold-to-play pad under the mouse button.
    held: Option<u64>,
    focus: u64,
    prefs: Prefs,
    /// The board whose tab was last scrolled into view.
    tabs_shown: Option<u64>,
    /// The profile whose settings are unfolded.
    profile_shown: Option<u64>,
    /// The profile being renamed, and what's been typed so far.
    profile_name: Option<(u64, String)>,
    /// The programs that were open when a menu asked for them.
    programs: Vec<programs::Program>,
    /// A click this frame landed on something that sets a keybind.
    learn_touched: bool,
    logo: Option<egui::TextureHandle>,
    /// Every icon style, for choosing one in the settings.
    icon_styles: Vec<egui::TextureHandle>,
    /// The taskbar still shows another icon style than the one chosen.
    icon_pending: bool,
    /// This window, as Windows knows it.
    #[cfg(windows)]
    handle: Option<HWND>,
}

/// What's being dragged to a new place.
#[derive(Clone, Copy, PartialEq)]
enum Dragged {
    Sound(u64),
    Board(u64),
}

/// How sounds are shown in the modern layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Tiles {
    #[default]
    Large,
    Small,
    List,
}

/// What the window remembers about itself: its size, and how its contents are arranged.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Prefs {
    width: f32,
    height: f32,
    maximized: bool,
    layout: Layout,
    tiles: Tiles,
    /// The modern layout's list of sections shows only icons.
    narrow: bool,
    /// The icon style last shown, so the taskbar has the right one before the settings arrive.
    icon: u8,
    /// What "Sounds for you" was before "Mute for me" turned it down.
    unmuted: Option<f32>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            width: 1180.0,
            height: 720.0,
            maximized: false,
            layout: Layout::default(),
            tiles: Tiles::default(),
            narrow: false,
            icon: 0,
            unmuted: None,
        }
    }
}

impl Prefs {
    fn load() -> Option<Self> {
        serde_json::from_slice(&std::fs::read(geometry_file()).ok()?).ok()
    }
    fn save(&self) {
        let _ = std::fs::write(geometry_file(), serde_json::to_vec(self).unwrap_or_default());
    }
}

fn geometry_file() -> std::path::PathBuf {
    crate::data_dir().join("window.json")
}

pub fn run() {
    let g = Prefs::load().unwrap_or_default();
    let icon = icon_data(g.icon);
    let viewport = egui::ViewportBuilder::default()
        .with_title("Eternal Voice")
        .with_inner_size([g.width, g.height])
        .with_min_inner_size([880.0, 560.0])
        .with_maximized(g.maximized)
        .with_icon(std::sync::Arc::new(icon));
    // This is how the desktop knows which of its apps the window belongs to.
    #[cfg(target_os = "linux")]
    let viewport = viewport.with_app_id(crate::install::APP_ID);
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        "Eternal Voice",
        options,
        Box::new(move |cc| {
            install(&cc.egui_ctx);
            let (link, config, status) =
                Link::open(&cc.egui_ctx).ok_or("Eternal Voice isn't running in the background.")?;
            let mut window = Window {
                link,
                config,
                focus: status.focus,
                status,
                view: View::Board,
                editing: None,
                search: String::new(),
                naming: None,
                toasts: vec![],
                held: None,
                prefs: g,
                tabs_shown: None,
                profile_shown: None,
                profile_name: None,
                programs: vec![],
                learn_touched: false,
                logo: None,
                icon_styles: vec![],
                icon_pending: false,
                #[cfg(windows)]
                handle: match cc.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(h)) => Some(HWND(h.hwnd.get() as *mut _)),
                    _ => None,
                },
            };
            window.restyle(&cc.egui_ctx);
            // The one that the window was just made with.
            #[cfg(windows)]
            window.identify(window.prefs.icon);
            window.show_icon();
            Ok(Box::new(window))
        }),
    );
    if let Err(e) = result {
        system::message(&format!("Eternal Voice couldn't open its window.\n\n{e}"));
    }
}

fn icon_data(style: u8) -> egui::IconData {
    egui::IconData { rgba: crate::icon::render_style(64, false, style as usize), width: 64, height: 64 }
}

impl eframe::App for Window {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        #[cfg(feature = "drive")]
        {
            drive::replay(input);
            ctx.request_repaint();
        }
        let _ = ctx;
        // A key that's being bound shouldn't also press whatever button has focus.
        if self.status.learning.is_some() {
            #[cfg(target_os = "linux")]
            if self.status.keys != Keys::Direct {
                for bind in input.events.iter().filter_map(learn::pressed) {
                    self.link.send(Command::Learned(bind));
                }
            }
            input.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (focused, minimized, closing) = ctx.input(|i| {
            let v = i.viewport();
            (i.focused, v.minimized == Some(true), v.close_requested())
        });
        if closing {
            self.remember_size(ctx);
            #[cfg(windows)]
            let _ = self.handle.map(taskbar::forget);
        }
        // A text box keeps its cursor when the user switches to a game, where keybinds must work.
        let news = self.link.news(focused && ctx.text_edit_focused(), !focused || minimized);
        if news.gone {
            return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if let Some(config) = news.config {
            let (theme, icon, accent) = (self.config.settings.theme, self.config.settings.icon, self.config.settings.accent);
            let old = std::mem::replace(&mut self.config, config);
            // One that was just added opens, so that it can be set up right away.
            let known = |id| old.profiles.iter().any(|p| p.id == id);
            if let Some(new) = self.config.profiles.iter().find(|p| !known(p.id)) {
                self.profile_shown = Some(new.id);
            }
            if self.config.settings.theme != theme || self.config.settings.accent != accent {
                self.restyle(ctx);
            }
            if self.config.settings.icon != icon {
                self.show_icon();
            }
            if self.editing.is_some_and(|id| self.config.sound(id).is_none()) {
                self.editing = None;
            }
        }
        if let Some(status) = news.status {
            self.status = status;
        }
        #[cfg(target_os = "linux")]
        if std::mem::take(&mut self.icon_pending) {
            let icon = std::sync::Arc::new(icon_data(self.config.settings.icon));
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(icon)));
        }
        // eframe gives the window its first icon once it's active, so ours has to come after that.
        #[cfg(windows)]
        if self.icon_pending && focused && system::set_window_icon(self.config.settings.icon as usize) {
            self.icon_pending = false;
            self.identify(self.config.settings.icon);
        }
        if self.status.focus != self.focus {
            self.focus = self.status.focus;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            // Linux desktops may only point out the window instead of bringing it forward.
            #[cfg(target_os = "linux")]
            {
                let notice = egui::UserAttentionType::Informational;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(notice));
            }
        }
        for n in news.notices {
            // Undo always brings back the latest thing deleted, so only offer it once.
            if n.kind == NoticeKind::Deleted {
                self.toasts.retain(|(t, _)| t.kind != NoticeKind::Deleted);
            }
            self.toasts.push((n, Instant::now()));
        }
        self.toasts.retain(|(_, t)| t.elapsed() < TOAST);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let look = look(ui.ctx(), self.scheme());
        let main = match self.prefs.layout {
            Layout::Classic => self.classic(ui, &look),
            Layout::Modern => self.modern(ui, &look),
        };
        if self.prefs.layout == Layout::Modern {
            self.stop_learning_elsewhere(ui);
        }
        self.learn_touched = false;
        self.file_drop(ui, main);
        self.show_toasts(ui.ctx(), &look, main);
    }

    fn clear_color(&self, v: &egui::Visuals) -> [f32; 4] {
        v.panel_fill.to_normalized_gamma_f32()
    }
}

const TOAST: Duration = Duration::from_secs(8);

impl Window {
    /// The original layout. Returns where the sounds are.
    fn classic(&mut self, ui: &mut Ui, look: &Look) -> Rect {
        let look = *look;
        let fill = |color| Frame::new().fill(color);
        egui::Panel::bottom("strip")
            .exact_size(104.0)
            .frame(fill(look.recess).inner_margin(Margin::symmetric(18, 12)))
            .show(ui, |ui| self.strip(ui, &look));
        egui::Panel::left("boards")
            .exact_size(214.0)
            .resizable(false)
            .frame(fill(look.recess).inner_margin(Margin::symmetric(10, 12)))
            .show(ui, |ui| self.boards(ui, &look));
        if self.view == View::Board && self.editing.is_some() {
            egui::Panel::right("editor")
                .exact_size(316.0)
                .resizable(false)
                .frame(fill(look.casing).inner_margin(Margin::same(18)))
                .show(ui, |ui| self.editor(ui, &look));
        }
        egui::CentralPanel::default()
            .frame(fill(look.casing).inner_margin(Margin { left: 20, right: 8, top: 16, bottom: 0 }))
            .show(ui, |ui| {
                self.banners(ui, &look);
                match self.view {
                    View::Board => self.pads(ui, &look),
                    View::Settings => self.settings(ui, &look),
                }
            })
            .response
            .rect
    }

    /// Where the window remembers its size for next time.
    fn remember_size(&mut self, ctx: &egui::Context) {
        let (rect, maximized) =
            ctx.input(|i| (i.viewport().inner_rect, i.viewport().maximized == Some(true)));
        // Maximized, keep the size it had before, so that restoring it still makes sense.
        if let Some(r) = rect.filter(|_| !maximized) {
            (self.prefs.width, self.prefs.height) = (r.width(), r.height());
        }
        self.prefs.maximized = maximized;
        self.prefs.save();
    }

    fn switch_layout(&mut self, ctx: &egui::Context, layout: Layout) {
        self.prefs.layout = layout;
        self.prefs.save();
        self.naming = None;
        self.restyle(ctx);
    }

    /// Applies the chosen colours to egui's own widgets as well.
    fn restyle(&self, ctx: &egui::Context) {
        let theme = self.config.settings.theme;
        ctx.set_theme(match theme {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark | Theme::Oled => egui::ThemePreference::Dark,
        });
        set_palette(ctx, self.scheme());
        ctx.request_repaint();
    }

    fn scheme(&self) -> Scheme {
        let s = &self.config.settings;
        Scheme { layout: self.prefs.layout, oled: s.theme == Theme::Oled, accent: s.accent }
    }

    /// Shows the chosen icon style in the taskbar and at the top of the modern layout.
    fn show_icon(&mut self) {
        let style = self.config.settings.icon;
        self.logo = None;
        // The window was made with the style it showed last time, so only a change needs this.
        if self.prefs.icon != style {
            self.icon_pending = true;
            self.prefs.icon = style;
            self.prefs.save();
        }
    }

    /// Has the taskbar show the icon that the window has now, which is this style.
    #[cfg(windows)]
    fn identify(&self, style: u8) {
        let _ = self.handle.map(|h| taskbar::identify(h, style as usize));
    }

    fn change_settings(&mut self) {
        self.link.send(Command::Settings(self.config.settings.clone()));
    }

    fn active_board(&self) -> &Board {
        self.config.board(self.config.active).unwrap_or(&self.config.boards[0])
    }

    /// How far along a sound is, if it's playing.
    fn progress(&self, id: u64) -> Option<f32> {
        self.status.playing.iter().filter(|p| p.0 == id).map(|p| p.1).reduce(f32::max)
    }

    // --- Boards ---

    fn boards(&mut self, ui: &mut Ui, look: &Look) {
        let footer = 2.0 * 36.0 + 8.0;
        let height = ui.available_height() - footer;
        let mut send = None;
        egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (i, board) in self.config.boards.iter().enumerate() {
                let selected = self.view == View::Board && board.id == self.config.active;
                let size = vec2(ui.available_width(), 38.0);
                let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &board.name)
                });
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, RADIUS, look.casing);
                } else if r.hovered() {
                    p.rect_filled(rect, RADIUS, mix(look.recess, look.casing, 0.5));
                }
                let chip = Rect::from_center_size(pos2(rect.min.x + 18.0, rect.center().y), Vec2::splat(14.0));
                p.rect_filled(chip, 4.0, led(board.color));
                p.rect_stroke(chip, 4.0, Stroke::new(1.0, Color32::from_black_alpha(70)), StrokeKind::Inside);

                let mut right = rect.max.x - 10.0;
                if let Some(bind) = board.bind {
                    let parts = bind.parts();
                    right -= keycaps_width(ui, &parts, 11.0);
                    keycaps(ui, pos2(right, rect.center().y - 1.0), &parts, 11.0, look.well, look.ink);
                } else {
                    let count = board.sounds.len().to_string();
                    right -= p
                        .text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, count, regular(12.5), look.ink_soft)
                        .width();
                }
                let font = if selected { bold(14.5) } else { regular(14.5) };
                let name = fitted(ui, &board.name, font, look.ink, right - rect.min.x - 46.0, 1);
                let y = rect.center().y - name.size().y / 2.0;
                p.galley(pos2(rect.min.x + 35.0, y), name, look.ink);

                if r.clicked() {
                    send = Some((Command::SelectBoard(board.id), true));
                }
                if r.drag_started() {
                    r.dnd_set_drag_payload(Dragged::Board(board.id));
                }
                if r.dnd_hover_payload::<Dragged>().is_some() {
                    let ring = Stroke::new(2.0, look.ink);
                    p.rect_stroke(rect, RADIUS, ring, StrokeKind::Inside);
                }
                if let Some(d) = r.dnd_release_payload::<Dragged>() {
                    let moved = match *d {
                        Dragged::Sound(id) => {
                            Command::MoveSound { id, board: board.id, to: usize::MAX }
                        }
                        Dragged::Board(id) => Command::MoveBoard { id, to: i },
                    };
                    send = Some((moved, false));
                }
            }
        });
        if let Some((command, select)) = send {
            if let Command::SelectBoard(id) = command {
                self.config.active = id;
            }
            if select {
                self.view = View::Board;
                self.search.clear();
                self.editing = None;
            }
            self.link.send(command);
        }

        let bottom = ui.max_rect().max.y - footer + 8.0;
        let area = Rect::from_min_max(pos2(ui.max_rect().min.x, bottom), ui.max_rect().max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let width = ui.available_width();
            if button(Some(icon::ADD), "New board", Kind::Quiet).left().width(width).show(ui, look).clicked() {
                self.view = View::Board;
                self.editing = None;
                self.link.send(Command::AddBoard);
            }
            let kind = if self.view == View::Settings { Kind::Plain } else { Kind::Quiet };
            if button(Some(icon::SETTINGS), "Settings", kind).left().width(width).show(ui, look).clicked() {
                self.view = if self.view == View::Settings { View::Board } else { View::Settings };
            }
        });
    }

    // --- Keybind buttons ---

    /// Shows a keybind and lets the user press a new one.
    fn bind_button(&mut self, ui: &mut Ui, look: &Look, target: BindTarget, bind: Option<Bind>) {
        let learning = self.status.learning == Some(target);
        ui.horizontal(|ui| {
            let clear = if bind.is_some() && !learning { 40.0 } else { 0.0 };
            let size = vec2(ui.available_width() - clear, 38.0);
            let (rect, r) = ui.allocate_exact_size(size, Sense::click());
            let label = bind.map_or("Set a keybind".to_string(), |b| format!("Keybind: {b}"));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if r.is_pointer_button_down_on() {
                self.learn_touched = true;
            }
            let p = ui.painter();
            if learning {
                let (fill, ink) = if look.modern { (look.accent, look.on_accent) } else { (look.highlight, ON_LED) };
                p.rect_filled(rect, RADIUS, fill);
                let text = "Press a key, or Esc to cancel";
                p.text(rect.center(), Align2::CENTER_CENTER, text, bold(13.5), ink);
            } else {
                p.rect_filled(rect, RADIUS, if r.hovered() { look.well_hover } else { look.well });
                match bind {
                    Some(b) => {
                        let parts = b.parts();
                        let x = rect.center().x - keycaps_width(ui, &parts, 13.0) / 2.0;
                        let at = pos2(x, rect.center().y - 1.0);
                        keycaps(ui, at, &parts, 13.0, look.pad, look.pad_text);
                    }
                    None => {
                        let text = "Set a keybind";
                        p.text(rect.center(), Align2::CENTER_CENTER, text, regular(14.0), look.ink);
                    }
                }
            }
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                let command = if learning { Command::CancelLearn } else { Command::Learn(target) };
                self.status.learning = (!learning).then_some(target);
                self.link.send(command);
            }
            if clear > 0.0 && icon_button(ui, look, icon::CLOSE, "Remove this keybind").clicked() {
                self.link.send(Command::ClearBind(target));
            }
        });
        if let Some(others) = bind.and_then(|b| self.also_bound(target, b)) {
            caption(ui, look, &format!("This key also works for {others}."));
        }
    }

    /// Names whatever else the same shortcut sets off.
    fn also_bound(&self, target: BindTarget, bind: Bind) -> Option<String> {
        let s = &self.config.settings;
        let mut names = Vec::new();
        let mut check = |t: BindTarget, b: Option<Bind>, name: &str| {
            if t != target && b == Some(bind) {
                names.push(name.to_string());
            }
        };
        check(BindTarget::StopAll, s.stop_all, "stopping all sounds");
        check(BindTarget::MuteMic, s.mute_mic, "muting your microphone");
        // Sounds on separate boards can share a key when only the selected board listens.
        let home = |id| {
            self.config.boards.iter().find(|b| b.sounds.iter().any(|x| x.id == id)).map(|b| b.id)
        };
        for b in &self.config.boards {
            check(BindTarget::Board(b.id), b.bind, &b.name);
            let shared = match target {
                BindTarget::Sound(id) => s.binds_everywhere || home(id) == Some(b.id),
                _ => true,
            };
            for x in b.sounds.iter().filter(|_| shared) {
                check(BindTarget::Sound(x.id), x.bind, &x.name);
            }
        }
        (!names.is_empty()).then(|| names.join(" and "))
    }

    // --- Things that need attention ---

    fn banners(&mut self, ui: &mut Ui, look: &Look) {
        let info = &self.status.info;
        // Some of them come with a button for installing VB-CABLE.
        let mut rows: Vec<(String, bool)> = Vec::new();
        if info.cable.is_none() && !info.devices.outputs.is_empty() {
            let (text, install) = if cfg!(windows) {
                ("Eternal Voice needs a virtual microphone before other apps can hear it. It comes with VB-CABLE by VB-Audio, which is donationware.", true)
            } else {
                ("Other apps can't hear Eternal Voice, because your sound server didn't make a virtual microphone. It works with PipeWire and PulseAudio.", false)
            };
            rows.push((text.into(), install));
        }
        #[cfg(target_os = "linux")]
        if self.status.keys == Keys::Missing && self.config.settings.binds_on {
            let text = if crate::install::is_known() {
                "Keybinds don't work, because your desktop can't pass them on. Eternal Voice can read the keyboard itself once you add yourself to the group \"input\" and sign in again."
            } else {
                "Keybinds don't work until Eternal Voice is among your apps. To put it there, run it from a terminal with the word \"install\"."
            };
            rows.push((text.into(), false));
        }
        if !info.rivals.is_empty() {
            let (who, verb) = (list(&info.rivals), if info.rivals.len() == 1 { "is" } else { "are" });
            rows.push((
                format!("{who} {verb} also playing into the virtual microphone, so people may hear you twice. Quit {} while you use Eternal Voice.", if info.rivals.len() == 1 { "it" } else { "them" }),
                false,
            ));
        }
        for (what, error) in [
            ("your microphone", &info.mic_error),
            ("the virtual microphone", &info.cable_error),
            ("your headphones", &info.monitor_error),
        ] {
            if let Some(e) = error {
                rows.push((format!("Eternal Voice can't use {what}. {e}"), false));
            }
        }
        for (text, install) in rows {
            Frame::new()
                .fill(look.well)
                .corner_radius(RADIUS)
                .inner_margin(Margin::symmetric(12, 8))
                .outer_margin(Margin { right: 12, bottom: 8, ..Margin::ZERO })
                .show(ui, |ui| {
                    let room = if install { 152.0 } else { 0.0 };
                    let width = ui.available_width();
                    let text = fitted(ui, &text, regular(13.5), look.ink, width - 26.0 - room, 6);
                    let height = text.size().y.max(if install { 32.0 } else { 22.0 });
                    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                    let p = ui.painter();
                    let at = pos2(rect.min.x + 7.0, rect.center().y);
                    p.text(at, Align2::CENTER_CENTER, icon::WARNING, icons(15.0), look.alarm);
                    let y = rect.center().y - text.size().y / 2.0;
                    p.galley(pos2(rect.min.x + 26.0, y), text, look.ink);
                    if install {
                        let spot = Rect::from_min_max(pos2(rect.max.x - 140.0, rect.min.y), rect.max);
                        let open = ui.scope_builder(egui::UiBuilder::new().max_rect(spot), |ui| {
                            button(None, "Install VB-CABLE", Kind::Main).width(spot.width()).show(ui, look).clicked()
                        });
                        if open.inner {
                            #[cfg(windows)]
                            crate::cable::offer_in_background();
                        }
                    }
                });
        }
    }

    // --- Files dropped onto the window ---

    fn file_drop(&mut self, ui: &Ui, over: Rect) {
        let (hovering, dropped) = ui.ctx().input(|i| {
            let dropped = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf());
            (!i.raw.hovered_files.is_empty(), dropped.collect::<Vec<_>>())
        });
        let board = self.active_board();
        if hovering {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop"));
            let p = ui.ctx().layer_painter(layer);
            let rect = over.shrink(10.0);
            p.rect_filled(rect, 12.0, led(board.color).gamma_multiply(0.94));
            let text = format!("Drop to add to {}", board.name);
            p.text(rect.center(), Align2::CENTER_CENTER, text, bold(24.0), ON_LED);
        }
        if !dropped.is_empty() {
            let id = board.id;
            self.view = View::Board;
            self.link.send(Command::Import { board: id, paths: dropped });
        }
    }

    // --- Messages at the bottom ---

    fn show_toasts(&mut self, ctx: &egui::Context, look: &Look, over: Rect) {
        let mut close = None;
        for (i, (notice, _)) in self.toasts.iter().rev().take(3).enumerate() {
            let at = pos2(over.center().x, over.max.y - 14.0 - i as f32 * 48.0);
            egui::Area::new(egui::Id::unique(("toast", notice.id)))
                .order(egui::Order::Foreground)
                .pivot(Align2::CENTER_BOTTOM)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(look.pad)
                        .stroke(Stroke::new(1.0, Color32::from_black_alpha(90)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(14, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let text = RichText::new(&notice.text).color(look.pad_text);
                                ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                                if notice.kind == NoticeKind::Deleted {
                                    let undo = RichText::new("Undo").font(bold(14.0)).color(look.highlight);
                                    let undo = egui::Label::new(undo).sense(Sense::click());
                                    if ui.add(undo).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        close = Some((notice.id, true));
                                    }
                                }
                                let x = RichText::new(icon::CLOSE).font(icons(11.0)).color(look.pad_soft);
                                let x = egui::Label::new(x).sense(Sense::click());
                                if ui.add(x).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    close = Some((notice.id, false));
                                }
                            });
                        });
                });
        }
        if let Some((id, undo)) = close {
            self.toasts.retain(|(n, _)| n.id != id);
            if undo {
                self.link.send(Command::Undo);
            }
        }
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

/// "Discord", "Discord and OBS", "Discord, OBS and Steam".
fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}
