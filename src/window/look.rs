//! Colours and lettering. The classic window is modelled on sampler hardware: a plain casing with
//! dark rubber pads. Colour is kept for pads, so that anything bright means "this is sounding".
//! The modern layout keeps the pads' colours, and adds one accent for switches and the selection.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, Vec2};
use egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
use std::sync::Arc;

/// How the window is arranged. Both show the same things and do the same things.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Layout {
    /// Sections on the left, boards as tabs, and the selected sound or board on the right.
    #[default]
    Modern,
    /// The original: boards on the left and the controls in a strip along the bottom.
    Classic,
}

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub modern: bool,
    /// Black for OLED screens. Panels are told apart by thin lines instead of shades.
    pub oled: bool,
    pub casing: Color32,
    /// The boards list and the signal strip sit slightly lower than the casing.
    pub recess: Color32,
    /// Text fields, slider tracks and quiet buttons.
    pub well: Color32,
    pub well_hover: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub ink_soft: Color32,
    pub pad: Color32,
    pub pad_hover: Color32,
    pub pad_text: Color32,
    pub pad_soft: Color32,
    pub alarm: Color32,
    /// Switches that are on, the selected section and the main button.
    pub accent: Color32,
    /// The theme colour at full strength, for highlights such as a keybind waiting for a key. Dark
    /// text goes on it.
    pub highlight: Color32,
    /// Text and knobs on the accent.
    pub on_accent: Color32,
    /// The side panels and cards of the modern layout.
    pub raised: Color32,
    /// The bar along the bottom and the search field of the modern layout.
    pub deep: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Text on a lit pad, whatever its colour.
pub const ON_LED: Color32 = rgb(0x1b1e21);

/// Pad colours, like the LEDs under a controller's pads. A board stores an index into this list.
pub const LEDS: [(&str, Color32); 8] = [
    ("Amber", rgb(0xffbe26)),
    ("Coral", rgb(0xff7361)),
    ("Lime", rgb(0xb4dc4c)),
    ("Teal", rgb(0x45d3b4)),
    ("Sky", rgb(0x62bdf8)),
    ("Violet", rgb(0xb09bff)),
    ("Pink", rgb(0xff8fc4)),
    ("White", rgb(0xe4eaed)),
];

pub fn led(index: u8) -> Color32 {
    LEDS[index as usize % LEDS.len()].1
}

const LIGHT: Look = Look {
    dark: false,
    modern: false,
    oled: false,
    casing: rgb(0xd5dadd),
    recess: rgb(0xc7cdd1),
    well: rgb(0xe8ebed),
    well_hover: rgb(0xf4f6f7),
    line: rgb(0xaab3b9),
    ink: rgb(0x1f2327),
    ink_soft: rgb(0x4e5962),
    pad: rgb(0x33383d),
    pad_hover: rgb(0x41474d),
    pad_text: rgb(0xf1f3f4),
    pad_soft: rgb(0xa9b2b9),
    alarm: rgb(0xc22e2a),
    accent: rgb(0x1f2327),
    highlight: rgb(0xffbe26),
    on_accent: rgb(0xd5dadd),
    raised: rgb(0xd5dadd),
    deep: rgb(0xc7cdd1),
};

const DARK: Look = Look {
    dark: true,
    modern: false,
    oled: false,
    casing: rgb(0x1f2326),
    recess: rgb(0x181b1e),
    well: rgb(0x2d3236),
    well_hover: rgb(0x383e43),
    line: rgb(0x3b4247),
    ink: rgb(0xe8ecee),
    ink_soft: rgb(0x9ba5ad),
    pad: rgb(0x30363a),
    pad_hover: rgb(0x3c4348),
    pad_text: rgb(0xf1f3f4),
    pad_soft: rgb(0xa0a9b0),
    alarm: rgb(0xff7a70),
    accent: rgb(0xe8ecee),
    highlight: rgb(0xffbe26),
    on_accent: rgb(0x1f2326),
    raised: rgb(0x1f2326),
    deep: rgb(0x181b1e),
};

const MODERN_LIGHT: Look = Look {
    dark: false,
    modern: true,
    oled: false,
    casing: rgb(0xf3f4f6),
    recess: rgb(0xe4e7ea),
    well: rgb(0xe2e5e9),
    well_hover: rgb(0xd6dade),
    line: rgb(0xcfd4d9),
    ink: rgb(0x15181b),
    ink_soft: rgb(0x58616a),
    pad: rgb(0x2b2f34),
    pad_hover: rgb(0x383d43),
    pad_text: rgb(0xf1f3f4),
    pad_soft: rgb(0xa9b2b9),
    alarm: rgb(0xd23431),
    accent: rgb(0x0898a8),
    highlight: rgb(0x1ee0ec),
    on_accent: rgb(0xffffff),
    raised: rgb(0xffffff),
    deep: rgb(0xffffff),
};

const MODERN_DARK: Look = Look {
    dark: true,
    modern: true,
    oled: false,
    casing: rgb(0x1a1b1e),
    recess: rgb(0x26282c),
    well: rgb(0x32353a),
    well_hover: rgb(0x3d4046),
    line: rgb(0x34373c),
    ink: rgb(0xf1f3f5),
    ink_soft: rgb(0xa1a8b0),
    pad: rgb(0x2c2f33),
    pad_hover: rgb(0x363a3f),
    pad_text: rgb(0xf1f3f5),
    pad_soft: rgb(0xa1a8b0),
    alarm: rgb(0xff6f69),
    accent: rgb(0x1ee0ec),
    highlight: rgb(0x1ee0ec),
    on_accent: rgb(0x0b0c0e),
    raised: rgb(0x232529),
    deep: rgb(0x0c0d0f),
};

pub const RADIUS: CornerRadius = CornerRadius::same(6);

/// Black with white text and white highlights, for OLED screens.
const OLED: Look = Look {
    dark: true,
    modern: false,
    oled: true,
    casing: rgb(0x000000),
    recess: rgb(0x0b0b0b),
    well: rgb(0x1a1a1a),
    well_hover: rgb(0x262626),
    line: rgb(0x2a2a2a),
    ink: rgb(0xffffff),
    ink_soft: rgb(0xa3a3a3),
    pad: rgb(0x151515),
    pad_hover: rgb(0x202020),
    pad_text: rgb(0xffffff),
    pad_soft: rgb(0xa3a3a3),
    alarm: rgb(0xff5c5c),
    accent: rgb(0xffffff),
    highlight: rgb(0xffffff),
    on_accent: rgb(0x000000),
    raised: rgb(0x000000),
    deep: rgb(0x0b0b0b),
};

const MODERN_OLED: Look = Look {
    modern: true,
    recess: rgb(0x000000),
    well: rgb(0x1c1c1c),
    well_hover: rgb(0x2a2a2a),
    line: rgb(0x262626),
    raised: rgb(0x0a0a0a),
    deep: rgb(0x000000),
    ..OLED
};

/// Colours that can stand in for the theme's own highlight: the pad colours, and the modern
/// layout's cyan.
pub const THEME_COLORS: [(&str, Color32); 9] = [
    LEDS[0],
    LEDS[1],
    LEDS[2],
    LEDS[3],
    LEDS[4],
    LEDS[5],
    LEDS[6],
    LEDS[7],
    ("Cyan", rgb(0x1ee0ec)),
];

/// Everything that decides the window's colours.
#[derive(Clone, Copy)]
pub struct Scheme {
    pub layout: Layout,
    pub oled: bool,
    /// One of `THEME_COLORS` instead of the theme's own highlight.
    pub accent: Option<u8>,
}

pub fn look(ctx: &egui::Context, scheme: Scheme) -> Look {
    palette(ctx.theme(), scheme)
}

fn palette(theme: egui::Theme, scheme: Scheme) -> Look {
    let mut look = base(theme, scheme.layout, scheme.oled);
    if let Some(i) = scheme.accent {
        let color = THEME_COLORS[i as usize % THEME_COLORS.len()].1;
        look.highlight = color;
        // The classic layout keeps its plain buttons and switches; only its highlights change.
        if look.modern && look.dark {
            look.accent = color;
            look.on_accent = rgb(0x0b0c0e);
        } else if look.modern {
            // Pale colours would be hard to read on a light background.
            look.accent = mix(color, Color32::BLACK, 0.4);
            look.on_accent = Color32::WHITE;
        }
    }
    look
}

fn base(theme: egui::Theme, layout: Layout, oled: bool) -> Look {
    match (layout, theme) {
        (Layout::Classic, egui::Theme::Light) => LIGHT,
        (Layout::Classic, egui::Theme::Dark) if oled => OLED,
        (Layout::Classic, egui::Theme::Dark) => DARK,
        (Layout::Modern, egui::Theme::Light) => MODERN_LIGHT,
        (Layout::Modern, egui::Theme::Dark) if oled => MODERN_OLED,
        (Layout::Modern, egui::Theme::Dark) => MODERN_DARK,
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Glyphs in the icon font. On Linux, that's Lucide, which comes with the app.
#[cfg(target_os = "linux")]
pub mod icon {
    pub const ADD: &str = "\u{E13D}";
    pub const CLOSE: &str = "\u{E1B2}";
    pub const SETTINGS: &str = "\u{E154}";
    pub const MIC: &str = "\u{E118}";
    pub const MIC_OFF: &str = "\u{E119}";
    pub const EDIT: &str = "\u{E1F9}";
    pub const DELETE: &str = "\u{E18E}";
    pub const PLAY: &str = "\u{E13C}";
    pub const STOP: &str = "\u{E167}";
    pub const LOOP: &str = "\u{E146}";
    pub const MORE: &str = "\u{E0B6}";
    pub const OTHERS: &str = "\u{E1A4}";
    pub const HEADPHONES: &str = "\u{E0F1}";
    pub const WARNING: &str = "\u{E193}";
    pub const BACK: &str = "\u{E048}";
    pub const BOLT: &str = "\u{E1B4}";
    pub const SEARCH: &str = "\u{E151}";
    pub const VOLUME: &str = "\u{E1AB}";
    pub const DOWN: &str = "\u{E06D}";
    pub const LEFT: &str = "\u{E06E}";
    pub const RIGHT: &str = "\u{E06F}";
    pub const TUNE: &str = "\u{E29A}";
    pub const SMALL_TILES: &str = "\u{E0E9}";
    pub const LARGE_TILES: &str = "\u{E4FF}";
    pub const LIST: &str = "\u{E106}";
    pub const APPS: &str = "\u{E426}";
    pub const KEYBOARD: &str = "\u{E284}";
    pub const POWER: &str = "\u{E140}";
    pub const UPDATE: &str = "\u{E145}";
    pub const COLORS: &str = "\u{E1DD}";
}

/// Glyphs in Windows' own icon font.
#[cfg(windows)]
pub mod icon {
    pub const ADD: &str = "\u{E710}";
    pub const CLOSE: &str = "\u{E711}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const MIC: &str = "\u{E720}";
    pub const MIC_OFF: &str = "\u{EC54}";
    pub const EDIT: &str = "\u{E70F}";
    pub const DELETE: &str = "\u{E74D}";
    pub const PLAY: &str = "\u{E768}";
    pub const STOP: &str = "\u{E71A}";
    pub const LOOP: &str = "\u{E8EE}";
    pub const MORE: &str = "\u{E712}";
    pub const OTHERS: &str = "\u{E716}";
    pub const HEADPHONES: &str = "\u{E7F6}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const BACK: &str = "\u{E72B}";
    pub const BOLT: &str = "\u{E945}";
    pub const SEARCH: &str = "\u{E721}";
    pub const VOLUME: &str = "\u{E767}";
    pub const DOWN: &str = "\u{E70D}";
    pub const LEFT: &str = "\u{E76B}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const TUNE: &str = "\u{E9E9}";
    pub const SMALL_TILES: &str = "\u{E80A}";
    pub const LARGE_TILES: &str = "\u{F0E2}";
    pub const LIST: &str = "\u{E8FD}";
    pub const APPS: &str = "\u{ECAA}";
    pub const KEYBOARD: &str = "\u{E765}";
    pub const POWER: &str = "\u{E7E8}";
    pub const UPDATE: &str = "\u{E895}";
    pub const COLORS: &str = "\u{E790}";
}

/// Uses the desktop's own font, and icons that come with the app.
#[cfg(target_os = "linux")]
fn fonts() -> FontDefinitions {
    // egui's fonts stay as the last resort, in case the system has none.
    let mut fonts = FontDefinitions::default();
    let spare = fonts.families[&FontFamily::Proportional].clone();
    let bold = FontFamily::Name("bold".into());
    let icons = FontFamily::Name("icons".into());
    fonts.families.insert(bold.clone(), spare.clone());
    fonts.families.insert(icons.clone(), spare);
    let mut add = |name: &str, data: FontData, family: FontFamily| {
        fonts.font_data.insert(name.into(), Arc::new(data));
        fonts.families.entry(family).or_default().insert(0, name.into());
    };
    let (normal, heavy) = (system_font("regular"), system_font("bold"));
    // One file that covers every weight looks better with the bold text not quite that bold.
    let in_one = normal.is_some() && normal.as_ref().map(|f| &f.0) == heavy.as_ref().map(|f| &f.0);
    for (name, font, weight, family) in
        [("system", normal, 400.0, FontFamily::Proportional), ("system-bold", heavy, 620.0, bold)]
    {
        let Some((file, index)) = font else { continue };
        let Ok(bytes) = std::fs::read(file) else { continue };
        let coords = if in_one { VariationCoords::new([(b"wght", weight)]) } else { VariationCoords::default() };
        let data = FontData { index, ..FontData::from_owned(bytes) };
        add(name, data.tweak(FontTweak { coords, ..Default::default() }), family);
    }
    add("lucide", FontData::from_static(lucide_icons::LUCIDE_FONT_BYTES), icons);
    fonts
}

/// Finds the file of a font that suits the desktop, and which of the fonts in it that is.
#[cfg(target_os = "linux")]
fn system_font(weight: &str) -> Option<(std::path::PathBuf, u32)> {
    let wanted = format!("Adwaita Sans,Inter,Cantarell,Noto Sans,sans-serif:{weight}");
    let found = std::process::Command::new("fc-match").args(["-f", "%{file}\n%{index}", &wanted]).output().ok()?;
    let found = String::from_utf8(found.stdout).ok()?;
    let (file, index) = found.split_once('\n')?;
    // The upper half says which weight of a font that has them all in one.
    Some((file.into(), index.trim().parse::<u32>().ok()? & 0xFFFF))
}

/// Uses the fonts that come with Windows. Bahnschrift is a DIN face, like the lettering on
/// audio gear, and it covers every weight in one file.
#[cfg(windows)]
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let read = |file: &str| std::fs::read(format!(r"{windows}\Fonts\{file}")).ok();
    let mut add = |name: &str, bytes: Vec<u8>, tweak: FontTweak, family: FontFamily| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes).tweak(tweak)));
        fonts.families.entry(family).or_default().push(name.into());
    };
    let weight = |w: f32| FontTweak {
        coords: VariationCoords::new([(b"wght", w)]),
        ..Default::default()
    };
    let bold = || FontFamily::Name("bold".into());
    let icons = || FontFamily::Name("icons".into());
    if let Some(din) = read("bahnschrift.ttf") {
        add("din", din.clone(), weight(400.0), FontFamily::Proportional);
        add("din-bold", din, weight(620.0), bold());
    }
    // Segoe fills in whatever Bahnschrift lacks, and stands in for it on older systems.
    if let Some(segoe) = read("segoeui.ttf") {
        for (name, family) in [
            ("segoe", FontFamily::Proportional),
            ("segoe-bold", bold()),
            ("segoe-mono", FontFamily::Monospace),
            ("segoe-icons", icons()),
        ] {
            add(name, segoe.clone(), FontTweak::default(), family);
        }
    }
    if let Some(symbols) = read("SegoeIcons.ttf").or_else(|| read("segmdl2.ttf")) {
        add("symbols", symbols, FontTweak::default(), icons());
        if let Some(list) = fonts.families.get_mut(&icons()) {
            list.reverse();
        }
    }
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, regular(12.0)),
            (Body, regular(14.0)),
            (Button, regular(14.0)),
            (Heading, bold(24.0)),
            (Monospace, regular(13.0)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(10.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.menu_margin = egui::Margin::same(8);
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.4;
    });
}

/// Sets egui's own colours, for the menus, tooltips and text fields it draws itself.
pub fn set_palette(ctx: &egui::Context, scheme: Scheme) {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let look = palette(theme, scheme);
        let mut v = if look.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = look.casing;
        v.window_fill = look.casing;
        v.window_stroke = Stroke::new(1.0, look.line);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(60) };
        v.override_text_color = Some(look.ink);
        v.weak_text_color = Some(look.ink_soft);
        v.extreme_bg_color = look.well;
        v.text_edit_bg_color = Some(look.well);
        v.selection.bg_fill = if look.dark { rgb(0x57636c) } else { rgb(0xa5b3bd) };
        v.selection.stroke = Stroke::new(1.0, look.ink);
        v.text_cursor.stroke = Stroke::new(1.5, look.ink);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = RADIUS;
            w.bg_fill = look.well;
            w.weak_bg_fill = look.well;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.0, look.ink);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, look.line);
        v.widgets.hovered.weak_bg_fill = look.well_hover;
        v.widgets.hovered.bg_fill = look.well_hover;
        if look.modern {
            v.window_fill = look.raised;
            v.window_corner_radius = CornerRadius::same(12);
            v.menu_corner_radius = CornerRadius::same(10);
            v.popup_shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(90) };
            v.selection.bg_fill = mix(look.raised, look.accent, 0.45);
            v.selection.stroke = Stroke::new(1.0, look.accent);
            v.text_cursor.stroke = Stroke::new(1.5, look.accent);
            v.hyperlink_color = look.accent;
        }
        if look.oled {
            v.selection.bg_fill = rgb(0x4a4a4a);
            v.selection.stroke = Stroke::new(1.0, look.ink);
            v.text_cursor.stroke = Stroke::new(1.5, look.ink);
            v.window_fill = if look.modern { look.raised } else { rgb(0x0b0b0b) };
            v.window_stroke = Stroke::new(1.0, rgb(0x3a3a3a));
        }
        ctx.set_visuals_of(theme, v);
    }
}

/// Mixes two colours. `t` runs from 0 (all `a`) to 1 (all `b`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// Small capitals for the modern layout's headings, spaced a little apart.
pub fn caps(text: &str, size: f32, color: Color32) -> egui::text::LayoutJob {
    let format = egui::TextFormat { font_id: bold(size), color, extra_letter_spacing: 0.6, ..Default::default() };
    egui::text::LayoutJob::single_section(text.to_uppercase(), format)
}
