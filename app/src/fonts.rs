//! Brisa's own fonts, built into the binary (SIL Open Font License 1.1,
//! see `assets/fonts/*-LICENSE.txt`):
//!
//! - **Inter** for interface and reading text, so Brisa looks the same
//!   everywhere.
//! - **Noto Sans** (regular only) as anchor: GPUI resolves a missing family
//!   through a fixed list of system fonts and panics when none of them is
//!   installed – already in `gpui_kit::init`, which probes for a monospace
//!   font. Noto Sans is on that list, so Brisa starts on a Linux system
//!   without any of them (Debian without desktop fonts).

use std::borrow::Cow;

use gpui_kit::App;

/// Family name inside the font file (the variable font covers all weights).
pub const FAMILY: &str = "Inter Variable";

const INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");
const NOTO_SANS: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");

/// Registers the fonts with the text system. Call before `gpui_kit::init`.
pub fn init(cx: &mut App) {
    let fonts = vec![Cow::Borrowed(INTER), Cow::Borrowed(NOTO_SANS)];
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("Schriften: {e}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn inter_ist_eingebettet() {
        // A TrueType font with the variation table (one file, all weights).
        assert_eq!(&super::INTER[..4], &[0, 1, 0, 0]);
        assert!(super::INTER.windows(4).any(|w| w == b"fvar"));
        assert_eq!(&super::NOTO_SANS[..4], &[0, 1, 0, 0]);
    }
}
