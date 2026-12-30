//! The site's own colours (`crates/web/src/theme.rs`, whose tests check their contrast), light or
//! dark as the computer is set.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals, vec2};

pub struct Palette {
    pub bg: Color32,
    pub bg2: Color32,
    pub border: Color32,
    pub fg: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub ok: Color32,
    pub bad: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

const DARK: Palette = Palette {
    bg: hex(0x10_0d18),
    bg2: hex(0x0a_0812),
    border: hex(0x6b_5a8e),
    fg: hex(0xe2_d9f3),
    dim: hex(0x9a_8bb8),
    accent: hex(0xc0_84fc),
    ok: hex(0x6e_e7a0),
    bad: hex(0xf8_7171),
};

const LIGHT: Palette = Palette {
    bg: hex(0xfa_f8ff),
    bg2: hex(0xf0_ecfa),
    border: hex(0x8f_7fb5),
    fg: hex(0x1d_1530),
    dim: hex(0x55_476f),
    accent: hex(0x6d_28d9),
    ok: hex(0x16_6534),
    bad: hex(0xb9_1c1c),
};

pub fn of(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

fn visuals(p: &Palette, base: Visuals) -> Visuals {
    let mut v = base;
    v.override_text_color = Some(p.fg);
    v.weak_text_color = Some(p.dim);
    v.panel_fill = p.bg;
    v.window_fill = p.bg;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.extreme_bg_color = p.bg2;
    v.faint_bg_color = p.bg2;
    v.hyperlink_color = p.accent;
    v.error_fg_color = p.bad;
    v.selection.bg_fill = p.accent.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.0, p.fg);
    let round = CornerRadius::same(6);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = round;
        w.fg_stroke = Stroke::new(1.0, p.fg);
        w.bg_stroke = Stroke::new(1.0, p.border);
        w.weak_bg_fill = p.bg2;
        w.bg_fill = p.bg2;
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border.gamma_multiply(0.5));
    // What has the keyboard, or the pointer, is plain to see.
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.hovered.weak_bg_fill = p.accent.gamma_multiply(0.12);
    v.widgets.active.bg_stroke = Stroke::new(2.0, p.accent);
    v.widgets.active.weak_bg_fill = p.accent.gamma_multiply(0.2);
    v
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
