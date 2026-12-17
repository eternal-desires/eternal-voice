//! Colours and lettering. The window is modelled on sampler hardware: a plain casing with dark
//! rubber pads. Colour is kept for pads, so that anything bright means "this is sounding".

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, Vec2};
use egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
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
};

const DARK: Look = Look {
    dark: true,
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
};

pub const RADIUS: CornerRadius = CornerRadius::same(6);

pub fn look(ctx: &egui::Context) -> Look {
    if ctx.theme() == egui::Theme::Dark { DARK } else { LIGHT }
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

/// Glyphs in Windows' own icon font.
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
}

/// Uses the fonts that come with Windows. Bahnschrift is a DIN face, like the lettering on
/// audio gear, and it covers every weight in one file.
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
    for (theme, look) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] {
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
        ctx.set_visuals_of(theme, v);
    }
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

/// Mixes two colours. `t` runs from 0 (all `a`) to 1 (all `b`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}
