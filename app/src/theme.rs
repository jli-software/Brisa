//! Brisa's two themes (dark and light) mapped onto gpui-kit's theme.
//!
//! The palettes below are the only place with color values. gpui-kit reads
//! its colors from a JSON theme (Zed format); this module builds one per
//! palette, derives hover and pressed shades from it and sets them as the
//! dark and the light theme. The interface then reads colors only via
//! `cx.theme()`. Which one shows: the setting („Wie das System“, „Hell“,
//! „Dunkel“); `BRISA_APPEARANCE=hell|dunkel` overrides it (screenshots).

use std::rc::Rc;

use brisa_core::settings::Appearance;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, Window, WindowAppearance};
use serde_json::{Value, json};

/// Roles of the palette, as hex colors.
pub struct Palette {
    pub name: &'static str,
    pub dark: bool,
    /// Reader background.
    pub bg: &'static str,
    /// Side columns and bars.
    pub surface: &'static str,
    /// Popups, tooltips, lists.
    pub surface_raised: &'static str,
    pub border: &'static str,
    pub text: &'static str,
    /// Secondary text: source, age, counters.
    pub muted: &'static str,
    /// Accent: selection, unread marker, primary button.
    pub accent: &'static str,
    /// Text on the accent.
    pub accent_text: &'static str,
    pub selection: &'static str,
    /// Stage 4: 🔴 critical.
    pub danger: &'static str,
    /// Fetch errors, stage 4: 🟡 relevant.
    pub warning: &'static str,
    pub success: &'static str,
    pub link: &'static str,
    /// Category colors, in category order (gpui-kit `chart.1`–`chart.5`):
    /// topic pictures, dots, source initials. Kept away from `danger` and
    /// `warning`, which the rating (stage 5) and fetch errors use.
    pub categories: [&'static str; 5],
    /// The user's five colors (stage 28): red, orange, yellow, green, blue.
    /// On pictures they stand on a white ring.
    pub marks: [&'static str; 5],
}

/// „Brisa Dunkel“: cool blue-grey with a sea-green accent (a breeze).
pub const DARK: Palette = Palette {
    name: "Brisa Dunkel",
    dark: true,
    bg: "#14181d",
    surface: "#1a1f26",
    surface_raised: "#212730",
    border: "#2b323c",
    text: "#dce3ea",
    muted: "#8793a0",
    accent: "#5cb8c4",
    accent_text: "#0d1a1c",
    selection: "#26414a",
    danger: "#e5736b",
    warning: "#e3b45e",
    success: "#83c08f",
    link: "#82bfe0",
    categories: ["#e08a5f", "#5ea4e3", "#a98be6", "#6cc09b", "#d98cb6"],
    marks: ["#ef6461", "#f0a04b", "#e6cb45", "#5dc48a", "#5b9cf0"],
};

/// „Brisa Hell“: the same breeze by day. Darker accent and category colors,
/// so they carry text on white; `danger` and `warning` readable as text.
pub const LIGHT: Palette = Palette {
    name: "Brisa Hell",
    dark: false,
    bg: "#fbfcfd",
    surface: "#f1f4f7",
    surface_raised: "#ffffff",
    border: "#d8dee5",
    text: "#1c242c",
    muted: "#5d6976",
    accent: "#16808d",
    accent_text: "#ffffff",
    selection: "#c4e3e7",
    danger: "#c23b2e",
    warning: "#a66400",
    success: "#2c7d3f",
    link: "#1d68a3",
    categories: ["#c05d26", "#2b70bd", "#7552c4", "#23845b", "#b0467f"],
    marks: ["#d63c35", "#d9791a", "#c9a50a", "#25965a", "#2f74d0"],
};

/// The gpui-kit theme for a palette.
pub fn theme_config(p: &Palette) -> Value {
    // Hover and pressed: a little lighter on dark, a little darker on light.
    let toward = if p.dark { "#ffffff" } else { "#000000" };
    let hover = mix(p.surface, toward, 0.05);
    let pressed = mix(p.surface, toward, 0.10);
    let accent_hover = mix(p.accent, toward, 0.08);
    let accent_pressed = mix(p.accent, toward, 0.16);
    let s = |c: &str| c.to_string();

    // A list instead of `json!`: the macro hits the recursion limit with
    // this many entries (Rui's trap).
    let colors: Vec<(&str, String)> = vec![
        ("background", s(p.bg)),
        ("foreground", s(p.text)),
        ("border", s(p.border)),
        ("input.border", s(p.border)),
        ("ring", s(p.accent)),
        ("caret", s(p.accent)),
        ("selection.background", s(p.selection)),
        ("muted.background", s(p.surface)),
        ("muted.foreground", s(p.muted)),
        // In gpui-kit `accent` is the hover surface of lists and menus;
        // the accent color itself is `primary`.
        ("accent.background", hover.clone()),
        ("accent.foreground", s(p.text)),
        ("primary.background", s(p.accent)),
        ("primary.hover.background", accent_hover.clone()),
        ("primary.active.background", accent_pressed.clone()),
        ("primary.foreground", s(p.accent_text)),
        ("secondary.background", s(p.surface_raised)),
        ("secondary.hover.background", hover.clone()),
        ("secondary.active.background", pressed.clone()),
        ("secondary.foreground", s(p.text)),
        ("danger.background", s(p.danger)),
        ("danger.foreground", s(p.accent_text)),
        ("warning.background", s(p.warning)),
        ("warning.foreground", s(p.accent_text)),
        ("success.background", s(p.success)),
        ("success.foreground", s(p.accent_text)),
        ("info.background", s(p.link)),
        ("info.foreground", s(p.accent_text)),
        ("link", s(p.link)),
        ("link.hover", s(p.link)),
        ("link.active", s(p.link)),
        ("popover.background", s(p.surface_raised)),
        ("popover.foreground", s(p.text)),
        (
            "overlay",
            with_alpha("#000000", if p.dark { 0.45 } else { 0.25 }),
        ),
        ("list.background", s(p.surface)),
        ("list.hover.background", hover.clone()),
        (
            "list.active.background",
            with_alpha(p.accent, if p.dark { 0.16 } else { 0.12 }),
        ),
        ("list.active.border", s(p.accent)),
        ("list.even.background", s(p.surface)),
        ("list.head.background", s(p.surface)),
        ("title_bar.background", s(p.surface)),
        ("title_bar.border", s(p.border)),
        ("scrollbar.background", with_alpha(p.bg, 0.0)),
        ("scrollbar.thumb.background", with_alpha(p.muted, 0.45)),
        ("scrollbar.thumb.hover.background", with_alpha(p.muted, 0.7)),
        ("window.border", s(p.border)),
        ("sidebar.background", s(p.surface)),
        ("sidebar.foreground", s(p.text)),
        ("sidebar.border", s(p.border)),
        ("sidebar.accent.background", hover.clone()),
        ("sidebar.accent.foreground", s(p.text)),
        ("sidebar.primary.background", s(p.accent)),
        ("sidebar.primary.foreground", s(p.accent_text)),
        ("chart.1", s(p.categories[0])),
        ("chart.2", s(p.categories[1])),
        ("chart.3", s(p.categories[2])),
        ("chart.4", s(p.categories[3])),
        ("chart.5", s(p.categories[4])),
    ];
    let colors: serde_json::Map<String, Value> = colors
        .into_iter()
        .map(|(k, v)| (k.to_string(), Value::String(v)))
        .collect();
    // Brisa's own font for everything (see `fonts`); also as monospace
    // font, so gpui-kit never looks for one that is not installed.
    json!({
        "name": p.name,
        "mode": if p.dark { "dark" } else { "light" },
        "font.family": crate::fonts::FAMILY,
        "mono_font.family": crate::fonts::FAMILY,
        "colors": colors,
    })
}

/// Color of the category at position `index` (repeats after five).
pub fn category_color(index: usize, cx: &App) -> gpui_kit::Hsla {
    use gpui_kit::component::ActiveTheme as _;
    let theme = cx.theme();
    match index % 5 {
        0 => theme.chart_1,
        1 => theme.chart_2,
        2 => theme.chart_3,
        3 => theme.chart_4,
        _ => theme.chart_5,
    }
}

/// One of the user's colors (stage 28) in the current theme.
pub fn mark_color(color: brisa_core::marks::Color, cx: &App) -> gpui_kit::Hsla {
    use gpui_kit::component::ActiveTheme as _;
    let palette = if cx.theme().is_dark() { &DARK } else { &LIGHT };
    let [r, g, b] = rgb(palette.marks[color as usize]).unwrap_or([128, 128, 128]);
    gpui_kit::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).into()
}

/// Sets Brisa's two themes and starts dark (the window then chooses with
/// [`apply`]).
pub fn init(cx: &mut App) {
    for p in [&LIGHT, &DARK] {
        match serde_json::from_value::<ThemeConfig>(theme_config(p)) {
            Ok(config) if p.dark => Theme::global_mut(cx).dark_theme = Rc::new(config),
            Ok(config) => Theme::global_mut(cx).light_theme = Rc::new(config),
            Err(e) => eprintln!("Theme: {e}"),
        }
    }
    Theme::change(ThemeMode::Dark, None, cx);
}

/// Light or dark for the setting; „Wie das System“ follows the window.
pub fn mode(setting: Appearance, system: WindowAppearance) -> ThemeMode {
    let forced = std::env::var("BRISA_APPEARANCE").ok();
    match (forced.as_deref(), setting) {
        (Some("hell"), _) | (_, Appearance::Light) => ThemeMode::Light,
        (Some("dunkel"), _) | (_, Appearance::Dark) => ThemeMode::Dark,
        (_, Appearance::System) => match system {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
            _ => ThemeMode::Light,
        },
    }
}

/// Shows the theme for `setting` in `window`.
pub fn apply(setting: Appearance, window: &mut Window, cx: &mut App) {
    let wanted = mode(setting, window.appearance());
    if gpui_kit::component::ActiveTheme::theme(cx).mode != wanted {
        Theme::change(wanted, Some(window), cx);
    }
}

/// `t = 0` gives `a`, `t = 1` gives `b` (both `#rrggbb`).
fn mix(a: &str, b: &str, t: f32) -> String {
    let (Some(x), Some(y)) = (rgb(a), rgb(b)) else {
        return a.to_string();
    };
    let ch = |p: u8, q: u8| (p as f32 + (q as f32 - p as f32) * t).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        ch(x[0], y[0]),
        ch(x[1], y[1]),
        ch(x[2], y[2])
    )
}

/// The color with opacity `alpha` (0–1).
fn with_alpha(color: &str, alpha: f32) -> String {
    format!(
        "{}{:02x}",
        &color[..7.min(color.len())],
        (alpha.clamp(0., 1.) * 255.).round() as u8
    )
}

fn rgb(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_ist_gueltiges_gpui_kit_json() {
        for p in [&DARK, &LIGHT] {
            let config: ThemeConfig = serde_json::from_value(theme_config(p)).unwrap();
            assert_eq!(config.name.as_ref(), p.name);
            assert_eq!(matches!(config.mode, ThemeMode::Dark), p.dark);
            assert_eq!(config.font_family.as_deref(), Some(crate::fonts::FAMILY));
        }
    }

    /// Text in the rating and category colors stays readable on the
    /// theme's background (WCAG contrast at least 3:1 for these short
    /// labels, 4.5:1 for normal text).
    #[test]
    fn farben_lesbar_auf_dem_hintergrund() {
        for p in [&DARK, &LIGHT] {
            assert!(contrast(p.text, p.bg) >= 7.0, "{}: Text", p.name);
            assert!(contrast(p.muted, p.bg) >= 4.5, "{}: leise", p.name);
            assert!(contrast(p.muted, p.surface) >= 4.5, "{}: leise", p.name);
            assert!(
                contrast(p.accent_text, p.accent) >= 4.5,
                "{}: Akzent",
                p.name
            );
            for (role, c) in [
                ("danger", p.danger),
                ("warning", p.warning),
                ("link", p.link),
            ] {
                assert!(contrast(c, p.bg) >= 4.5, "{}: {role}", p.name);
            }
            for c in p.categories {
                assert!(contrast(c, p.bg) >= 3.0, "{}: Kategorie {c}", p.name);
            }
        }
    }

    #[test]
    fn hell_dunkel_oder_wie_das_system() {
        // Without `BRISA_APPEARANCE` in the test environment.
        if std::env::var_os("BRISA_APPEARANCE").is_some() {
            return;
        }
        assert_eq!(
            mode(Appearance::Light, WindowAppearance::Dark),
            ThemeMode::Light
        );
        assert_eq!(
            mode(Appearance::Dark, WindowAppearance::Light),
            ThemeMode::Dark
        );
        assert_eq!(
            mode(Appearance::System, WindowAppearance::VibrantDark),
            ThemeMode::Dark
        );
        assert_eq!(
            mode(Appearance::System, WindowAppearance::Light),
            ThemeMode::Light
        );
    }

    fn contrast(a: &str, b: &str) -> f32 {
        let lum = |hex: &str| {
            let c = rgb(hex).unwrap();
            let ch = |v: u8| {
                let v = v as f32 / 255.;
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn farben_rechnen() {
        assert_eq!(mix("#000000", "#ffffff", 0.5), "#808080");
        assert_eq!(with_alpha("#112233", 1.0), "#112233ff");
        assert_eq!(rgb("#zz0000"), None);
    }
}
