//! The colors and text sizes of the website and the desktop app, once for both
//! (`docs/design/WEB-AND-APP.md`).
//!
//! Themes as token sets (`docs/design/THEMES.md` §2, `UX-OPTIONS.md` slice 1). A theme is only
//! the colour tokens every page already colours itself with, so it can't break a page or
//! hide a prompt. The presets are checked for contrast in this file's tests: change a colour and
//! a failing test says which pair fell below the line.

/// The tokens, in the order `templates/app/style.css` declares them: eleven for text and surfaces,
/// four for game pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: &'static str,
    pub bg2: &'static str,
    pub border: &'static str,
    /// The edge of a field to type in or a control, which people must be able to see (3:1).
    pub edge: &'static str,
    pub fg: &'static str,
    pub dim: &'static str,
    pub accent: &'static str,
    pub accent2: &'static str,
    /// A translucent wash behind hovered and selected things; not text, so not contrast-checked.
    pub glow: &'static str,
    pub ok: &'static str,
    pub bad: &'static str,
    /// Game pieces (`/games`): the first side's fill and edge, then the second's. Kept apart
    /// from the text tokens so a theme can't make a piece vanish into its board (tested below).
    pub piece_a: &'static str,
    pub piece_a_edge: &'static str,
    pub piece_b: &'static str,
    pub piece_b_edge: &'static str,
    /// What to tell the browser for its own controls and scrollbars.
    pub scheme: &'static str,
}

/// The violet the site has always had. Its border is decoration (1.3:1), which is why
/// `contrast` exists.
pub const DARK: Palette = Palette {
    bg: "#100d18",
    bg2: "#0a0812",
    border: "#2e1f4a",
    edge: "#6b5a8e",
    fg: "#e2d9f3",
    dim: "#9a8bb8",
    accent: "#c084fc",
    accent2: "#a855f7",
    glow: "rgba(192,132,252,.12)",
    ok: "#6ee7a0",
    bad: "#f87171",
    piece_a: "#c2410c",
    piece_a_edge: "#fed7aa",
    piece_b: "#e2d9f3",
    piece_b_edge: "#4c3a70",
    scheme: "dark",
};

/// The same violet on paper.
pub const LIGHT: Palette = Palette {
    bg: "#faf8ff",
    bg2: "#f0ecfa",
    border: "#8f7fb5",
    edge: "#8f7fb5",
    fg: "#1d1530",
    dim: "#55476f",
    accent: "#6d28d9",
    accent2: "#6b21c8",
    glow: "rgba(109,40,217,.10)",
    ok: "#166534",
    bad: "#b91c1c",
    piece_a: "#c2410c",
    piece_a_edge: "#431407",
    piece_b: "#ffffff",
    piece_b_edge: "#1d1530",
    scheme: "light",
};

/// White on black, every text pair past 7:1 (WCAG AAA) and borders past 3:1.
pub const CONTRAST: Palette = Palette {
    bg: "#000000",
    bg2: "#0d0d0d",
    border: "#9a9a9a",
    edge: "#9a9a9a",
    fg: "#ffffff",
    dim: "#d6d6d6",
    accent: "#e9d5ff",
    accent2: "#d8b4fe",
    glow: "rgba(255,255,255,.18)",
    ok: "#86efac",
    bad: "#fca5a5",
    piece_a: "#c2410c",
    piece_a_edge: "#000000",
    piece_b: "#ffffff",
    piece_b_edge: "#000000",
    scheme: "dark",
};

/// Winterfest, the season's look (Nova, 2026-12-16): a midnight sky, snow-white text, ice-cyan
/// links and candle-gold buttons, with holly and evergreen for bad and good. Opt-in from the
/// look picker. It's seasonal: to take it down, delete this constant and the `Winterfest`
/// variant. Members who picked it fall back to the site default, because `Theme::parse` turns
/// an unknown name into `Default`.
pub const WINTERFEST: Palette = Palette {
    bg: "#0b1220",
    bg2: "#060a14",
    border: "#22405e",
    edge: "#4f7396",
    fg: "#e8f4ff",
    dim: "#93adc9",
    accent: "#7dd3fc",
    accent2: "#fbbf24",
    glow: "rgba(125,211,252,.12)",
    ok: "#6ee7b7",
    bad: "#fb7185",
    piece_a: "#b91c1c",
    piece_a_edge: "#fecaca",
    piece_b: "#e8f4ff",
    piece_b_edge: "#22405e",
    scheme: "dark",
};

/// A member's choice, as stored in `users.theme`. `Default` is the empty string: whatever the
/// site uses, today `Dark`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Default,
    Dark,
    Light,
    Contrast,
    /// The seasonal Winterfest look ([`WINTERFEST`]).
    Winterfest,
    /// Light or dark, as the member's device asks (`prefers-color-scheme`), and the high-contrast
    /// palette when it asks for more contrast.
    System,
}

impl Theme {
    /// Every choice, in the order the settings page lists them, with its label.
    pub const ALL: [(Theme, &'static str); 6] = [
        (Theme::Default, "site default"),
        (Theme::Dark, "dark"),
        (Theme::Light, "light"),
        (Theme::Contrast, "high contrast"),
        (Theme::Winterfest, "winterfest (seasonal)"),
        (Theme::System, "follow my device"),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Default => "",
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::Contrast => "contrast",
            Theme::Winterfest => "winterfest",
            Theme::System => "system",
        }
    }

    /// The stored name back to a theme. Anything unknown is the default, so a preset removed
    /// later never breaks a page.
    pub fn parse(name: &str) -> Theme {
        Theme::ALL
            .iter()
            .map(|(t, _)| *t)
            .find(|t| t.name() == name)
            .unwrap_or(Theme::Default)
    }

    /// The stylesheet for this choice: one `:root` block, or for `System` the dark block with
    /// the others inside media queries. Only preset constants go in, never anything a member
    /// typed.
    pub fn css(self) -> String {
        match self {
            Theme::Default | Theme::Dark => root(&DARK),
            Theme::Light => root(&LIGHT),
            Theme::Contrast => root(&CONTRAST),
            Theme::Winterfest => root(&WINTERFEST),
            Theme::System => format!(
                "{}@media (prefers-color-scheme:light){{{}}}@media (prefers-contrast:more){{{}}}",
                root(&DARK),
                root(&LIGHT),
                root(&CONTRAST)
            ),
        }
    }
}

/// A member's text size (RS-106), stored in `users.text_size`. `Normal` is the empty string: the
/// stylesheet's own size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSize {
    Normal,
    Small,
    Large,
    Larger,
}

impl TextSize {
    /// Every choice, in the order the settings page lists them, with its label.
    pub const ALL: [(TextSize, &'static str); 4] = [
        (TextSize::Normal, "normal"),
        (TextSize::Small, "small"),
        (TextSize::Large, "large"),
        (TextSize::Larger, "larger"),
    ];

    pub fn name(self) -> &'static str {
        match self {
            TextSize::Normal => "",
            TextSize::Small => "s",
            TextSize::Large => "l",
            TextSize::Larger => "xl",
        }
    }

    /// The stored name back to a size. Anything unknown is normal, so a removed size never
    /// breaks a page.
    pub fn parse(name: &str) -> TextSize {
        TextSize::ALL
            .iter()
            .map(|(t, _)| *t)
            .find(|t| t.name() == name)
            .unwrap_or(TextSize::Normal)
    }

    /// How much larger than normal, for a window that has no stylesheet.
    pub fn scale(self) -> f32 {
        match self {
            TextSize::Normal => 1.0,
            TextSize::Small => 0.9,
            TextSize::Large => 1.15,
            TextSize::Larger => 1.3,
        }
    }

    /// The one rule that scales everything: the stylesheet sizes in `rem`.
    pub fn css(self) -> &'static str {
        match self {
            TextSize::Normal => "",
            TextSize::Small => "html{font-size:90%}",
            TextSize::Large => "html{font-size:115%}",
            TextSize::Larger => "html{font-size:130%}",
        }
    }
}

fn root(p: &Palette) -> String {
    format!(
        ":root{{--bg:{};--bg2:{};--border:{};--edge:{};--fg:{};--dim:{};--accent:{};--accent2:{};--glow:{};--ok:{};--bad:{};--piece-a:{};--piece-a-edge:{};--piece-b:{};--piece-b-edge:{};color-scheme:{}}}",
        p.bg,
        p.bg2,
        p.border,
        p.edge,
        p.fg,
        p.dim,
        p.accent,
        p.accent2,
        p.glow,
        p.ok,
        p.bad,
        p.piece_a,
        p.piece_a_edge,
        p.piece_b,
        p.piece_b_edge,
        p.scheme
    )
}

/// WCAG 2 contrast ratio between two `#rrggbb` colours, from 1.0 to 21.0. `None` if either isn't
/// six hex digits. Here for the presets' tests and, later, for checking a member's own theme
/// when it's saved (THEMES §5).
pub fn contrast(a: &str, b: &str) -> Option<f64> {
    fn luminance(hex: &str) -> Option<f64> {
        let h = hex.strip_prefix('#')?;
        if h.len() != 6 || !h.is_ascii() {
            return None;
        }
        let mut sum = 0.0;
        for (i, weight) in [0.2126, 0.7152, 0.0722].into_iter().enumerate() {
            let c = f64::from(u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()?) / 255.0;
            let linear = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            sum += weight * linear;
        }
        Some(sum)
    }
    let (la, lb) = (luminance(a)?, luminance(b)?);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    Some((hi + 0.05) / (lo + 0.05))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every colour text is drawn in, against both backgrounds it's drawn on.
    fn text_pairs(p: &Palette) -> Vec<(&'static str, f64)> {
        let mut out = Vec::new();
        for (name, colour) in [
            ("fg", p.fg),
            ("dim", p.dim),
            ("accent", p.accent),
            ("accent2", p.accent2),
            ("ok", p.ok),
            ("bad", p.bad),
        ] {
            for bg in [p.bg, p.bg2] {
                out.push((name, contrast(colour, bg).expect("presets are #rrggbb")));
            }
        }
        out
    }

    #[test]
    fn every_presets_text_meets_wcag_aa() {
        for (name, p) in [
            ("dark", DARK),
            ("light", LIGHT),
            ("contrast", CONTRAST),
            ("winterfest", WINTERFEST),
        ] {
            for (token, ratio) in text_pairs(&p) {
                assert!(ratio >= 4.5, "{name}: {token} is {ratio:.2}:1, under 4.5:1");
            }
        }
    }

    /// Checkers' squares are `bg2` (light) and `border` (dark). The two sides must differ from
    /// each other, and each piece must stand out on both squares by its fill or its edge (3:1,
    /// WCAG's line for things that aren't text).
    #[test]
    fn game_pieces_can_be_seen_in_every_preset() {
        for (name, p) in [
            ("dark", DARK),
            ("light", LIGHT),
            ("contrast", CONTRAST),
            ("winterfest", WINTERFEST),
        ] {
            let apart = contrast(p.piece_a, p.piece_b).unwrap();
            assert!(apart >= 3.0, "{name}: the two sides are {apart:.2}:1");
            for (side, fill, edge) in [
                ("a", p.piece_a, p.piece_a_edge),
                ("b", p.piece_b, p.piece_b_edge),
            ] {
                for square in [p.bg2, p.border] {
                    let seen = contrast(fill, square)
                        .unwrap()
                        .max(contrast(edge, square).unwrap());
                    assert!(
                        seen >= 3.0,
                        "{name}: piece {side} on {square} is {seen:.2}:1"
                    );
                }
            }
        }
    }

    /// The sign-in pages' filled buttons: page-colour text on `accent2`.
    #[test]
    fn filled_buttons_can_be_read_in_every_preset() {
        for (name, p) in [
            ("dark", DARK),
            ("light", LIGHT),
            ("contrast", CONTRAST),
            ("winterfest", WINTERFEST),
        ] {
            let ratio = contrast(p.bg, p.accent2).unwrap();
            assert!(ratio >= 4.5, "{name}: button text is {ratio:.2}:1");
        }
    }

    #[test]
    fn high_contrast_meets_aaa_and_its_borders_can_be_seen() {
        for (token, ratio) in text_pairs(&CONTRAST) {
            assert!(ratio >= 7.0, "contrast: {token} is {ratio:.2}:1, under 7:1");
        }
        for (name, p) in [("light", LIGHT), ("contrast", CONTRAST)] {
            for bg in [p.bg, p.bg2] {
                let ratio = contrast(p.border, bg).unwrap();
                assert!(ratio >= 3.0, "{name}: border is {ratio:.2}:1, under 3:1");
            }
        }
        for (name, p) in [("dark", DARK), ("winterfest", WINTERFEST)] {
            for bg in [p.bg, p.bg2] {
                let ratio = contrast(p.edge, bg).unwrap();
                assert!(ratio >= 3.0, "{name}: an edge is {ratio:.2}:1, under 3:1");
            }
        }
    }

    /// The homepage and members' pages have their own palette, outside the presets: every token
    /// that colours text must reach 4.5:1 on the page background (accessibility standard AX-03).
    #[test]
    fn the_homepage_palette_text_meets_wcag_aa() {
        for (page, src) in [
            (
                "home.html",
                include_str!("../../web/static-pages/home.html"),
            ),
            ("user_pages.rs", include_str!("../../web/src/user_pages.rs")),
        ] {
            let token = |name: &str| -> Option<String> {
                let at = src.find(&format!("--{name}:"))? + name.len() + 3;
                let v: String = src[at..]
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_hexdigit() || *c == '#')
                    .collect();
                Some(v)
            };
            let bg = token("ink").expect("--ink");
            let mut checked = 0;
            for (i, _) in src
                .match_indices("color:var(--")
                .chain(src.match_indices("color: var(--"))
            {
                let before = &src[i.saturating_sub(11)..i];
                if before.ends_with("background-") || before.ends_with("border-") {
                    continue;
                }
                let rest = &src[i..];
                let name: String = rest[rest.find("--").unwrap() + 2..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                let Some(hex) = token(&name).filter(|h| h.len() == 7) else {
                    continue;
                };
                let ratio = contrast(&hex, &bg).unwrap();
                assert!(
                    ratio >= 4.5,
                    "{page}: --{name} {hex} on --ink {bg} is {ratio:.2}:1, under 4.5:1"
                );
                checked += 1;
            }
            assert!(checked > 0, "{page}: found no text colours to check");
        }
    }

    /// The seasonal look is opt-in: nobody gets it without choosing it, and a stored choice
    /// still means something if the preset is taken down after the season.
    #[test]
    fn winterfest_is_opt_in() {
        assert_eq!(Theme::parse("winterfest"), Theme::Winterfest);
        assert_ne!(Theme::Default.css(), Theme::Winterfest.css());
        assert!(!Theme::System.css().contains(WINTERFEST.bg));
        assert_eq!(Theme::Winterfest.css(), root(&WINTERFEST));
    }

    #[test]
    fn the_ratio_is_the_wcag_one() {
        assert!((contrast("#000000", "#ffffff").unwrap() - 21.0).abs() < 1e-9);
        assert!((contrast("#ffffff", "#ffffff").unwrap() - 1.0).abs() < 1e-9);
        // WCAG's own worked example: #777 on white is just under 4.5.
        let grey = contrast("#777777", "#ffffff").unwrap();
        assert!((4.47..4.49).contains(&grey), "{grey}");
        assert_eq!(contrast("#fff", "#000000"), None);
        assert_eq!(contrast("red", "#000000"), None);
    }

    #[test]
    fn text_sizes_round_trip_and_unknown_ones_are_normal() {
        for (size, _) in TextSize::ALL {
            assert_eq!(TextSize::parse(size.name()), size);
        }
        assert_eq!(TextSize::parse("huge"), TextSize::Normal);
        assert_eq!(TextSize::Normal.css(), "");
        assert_eq!(TextSize::Larger.css(), "html{font-size:130%}");
        for (size, _) in TextSize::ALL.iter().skip(1) {
            let rule = format!("html{{font-size:{:.0}%}}", size.scale() * 100.0);
            assert_eq!(size.css(), rule);
        }
    }

    #[test]
    fn names_round_trip_and_unknown_ones_fall_back() {
        for (theme, _) in Theme::ALL {
            assert_eq!(Theme::parse(theme.name()), theme);
        }
        assert_eq!(Theme::parse("solarized"), Theme::Default);
        assert_eq!(Theme::Default.css(), Theme::Dark.css());
    }

    #[test]
    fn the_default_is_the_stylesheets_own_palette() {
        let css = include_str!("../../web/templates/app/style.css");
        let first = css.lines().find(|l| !l.is_empty()).unwrap();
        // The stylesheet's first line is the fallback when /theme.css can't load: keep them equal.
        let ours = Theme::Dark.css().replace(";color-scheme:dark}", "}");
        assert_eq!(first, ours);
    }

    #[test]
    fn following_the_device_carries_all_three() {
        let css = Theme::System.css();
        assert!(css.starts_with(&root(&DARK)));
        assert!(css.contains(&format!(
            "@media (prefers-color-scheme:light){{{}}}",
            root(&LIGHT)
        )));
        assert!(css.contains(&format!(
            "@media (prefers-contrast:more){{{}}}",
            root(&CONTRAST)
        )));
    }
}
