//! Brisa's one theme (dark) mapped onto gpui-kit's theme.
//!
//! The palette below is the only place with color values. gpui-kit reads
//! its colors from a JSON theme (Zed format); this module builds one from
//! the palette, derives hover and pressed shades from it and sets it as the
//! dark theme. The interface then reads colors only via `cx.theme()`.

use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use serde_json::{Value, json};

/// Roles of the palette, as hex colors.
pub struct Palette {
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
}

/// „Brisa Dunkel“: cool blue-grey with a sea-green accent (a breeze).
pub const DARK: Palette = Palette {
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
};

pub const THEME_NAME: &str = "Brisa Dunkel";

/// The gpui-kit theme for a palette.
pub fn theme_config(p: &Palette) -> Value {
    let hover = mix(p.surface, "#ffffff", 0.05);
    let pressed = mix(p.surface, "#ffffff", 0.10);
    let accent_hover = mix(p.accent, "#ffffff", 0.08);
    let accent_pressed = mix(p.accent, "#ffffff", 0.16);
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
        ("overlay", with_alpha("#000000", 0.45)),
        ("list.background", s(p.surface)),
        ("list.hover.background", hover.clone()),
        ("list.active.background", with_alpha(p.accent, 0.16)),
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
        "name": THEME_NAME,
        "mode": "dark",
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

/// Sets Brisa's theme and switches to it.
pub fn init(cx: &mut App) {
    match serde_json::from_value::<ThemeConfig>(theme_config(&DARK)) {
        Ok(config) => Theme::global_mut(cx).dark_theme = Rc::new(config),
        Err(e) => eprintln!("Theme: {e}"),
    }
    Theme::change(ThemeMode::Dark, None, cx);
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
        let config: ThemeConfig = serde_json::from_value(theme_config(&DARK)).unwrap();
        assert_eq!(config.name.as_ref(), THEME_NAME);
        assert!(matches!(config.mode, ThemeMode::Dark));
        assert_eq!(config.font_family.as_deref(), Some(crate::fonts::FAMILY));
    }

    #[test]
    fn farben_rechnen() {
        assert_eq!(mix("#000000", "#ffffff", 0.5), "#808080");
        assert_eq!(with_alpha("#112233", 1.0), "#112233ff");
        assert_eq!(rgb("#zz0000"), None);
    }
}
