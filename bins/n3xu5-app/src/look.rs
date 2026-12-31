//! The website's own colors (`n3xu5_core::look`), light or dark as the computer is set.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals, vec2};
use n3xu5_core::look;

pub struct Palette {
    pub bg: Color32,
    pub bg2: Color32,
    pub border: Color32,
    pub edge: Color32,
    pub fg: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent2: Color32,
    pub ok: Color32,
    pub bad: Color32,
}

/// `#rrggbb`, which each preset is (its tests say so). Anything else doesn't compile.
const fn rgb(text: &str) -> Color32 {
    const fn digit(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a hex digit"),
        }
    }
    let t = text.as_bytes();
    assert!(t.len() == 7 && t[0] == b'#');
    Color32::from_rgb(
        digit(t[1]) * 16 + digit(t[2]),
        digit(t[3]) * 16 + digit(t[4]),
        digit(t[5]) * 16 + digit(t[6]),
    )
}

const fn palette(p: look::Palette) -> Palette {
    Palette {
        bg: rgb(p.bg),
        bg2: rgb(p.bg2),
        border: rgb(p.border),
        edge: rgb(p.edge),
        fg: rgb(p.fg),
        dim: rgb(p.dim),
        accent: rgb(p.accent),
        accent2: rgb(p.accent2),
        ok: rgb(p.ok),
        bad: rgb(p.bad),
    }
}

const DARK: Palette = palette(look::DARK);
const LIGHT: Palette = palette(look::LIGHT);
const CONTRAST: Palette = palette(look::CONTRAST);
const WINTERFEST: Palette = palette(look::WINTERFEST);

pub fn of(ui: &egui::Ui) -> &'static Palette {
    let chosen = ui.data(|d| d.get_temp::<look::Theme>(egui::Id::unique("look")));
    match chosen {
        Some(look::Theme::Contrast) => &CONTRAST,
        Some(look::Theme::Winterfest) => &WINTERFEST,
        _ if ui.visuals().dark_mode => &DARK,
        _ => &LIGHT,
    }
}

fn visuals(p: &Palette, base: Visuals) -> Visuals {
    let mut v = base;
    v.weak_text_color = Some(p.dim);
    v.panel_fill = p.bg;
    v.window_fill = p.bg;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.extreme_bg_color = p.bg;
    v.faint_bg_color = p.bg2;
    v.hyperlink_color = p.accent;
    v.error_fg_color = p.bad;
    v.selection.bg_fill = p.accent.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.0, p.fg);
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    // A button is an edge and a word, as on the website.
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::ZERO;
        w.fg_stroke = Stroke::new(1.0, p.accent);
        w.bg_stroke = Stroke::new(1.0, p.accent2);
        w.weak_bg_fill = Color32::TRANSPARENT;
        w.bg_fill = p.bg2;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.fg);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    // What has the keyboard, or the pointer, is plain to see.
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.fg);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.hovered.weak_bg_fill = p.accent.gamma_multiply(0.12);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.fg);
    v.widgets.active.bg_stroke = Stroke::new(2.0, p.accent);
    v.widgets.active.weak_bg_fill = p.accent.gamma_multiply(0.2);
    v
}

/// The look that the member chose in the website's settings. Until then, and with "follow my device",
/// it is dark or light as the computer is set.
pub fn choose(ctx: &egui::Context, theme: look::Theme) {
    let dark = match theme {
        look::Theme::Contrast => &CONTRAST,
        look::Theme::Winterfest => &WINTERFEST,
        _ => &DARK,
    };
    ctx.set_visuals_of(Theme::Dark, visuals(dark, Visuals::dark()));
    ctx.set_theme(match theme {
        look::Theme::System => egui::ThemePreference::System,
        look::Theme::Light => egui::ThemePreference::Light,
        _ => egui::ThemePreference::Dark,
    });
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("look"), theme));
}

pub fn install(ctx: &egui::Context) {
    ctx.set_visuals_of(Theme::Dark, visuals(&DARK, Visuals::dark()));
    ctx.set_visuals_of(Theme::Light, visuals(&LIGHT, Visuals::light()));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.text_styles = [
            (TextStyle::Small, 12.5),
            (TextStyle::Body, 15.0),
            (TextStyle::Button, 15.0),
            (TextStyle::Heading, 22.0),
        ]
        .into_iter()
        .map(|(t, size)| (t, FontId::new(size, FontFamily::Proportional)))
        .chain([(
            TextStyle::Monospace,
            FontId::new(14.0, FontFamily::Monospace),
        )])
        .collect();
    });
}
