//! The card over the wall (stage 19): a click on a tile opens the article
//! as a card in the middle, the wall stays behind it, dimmed, at the same
//! place. ← → pages in the order of the wall (the big one first), past
//! the last one „Du bist durch“ with „Jetzt abrufen“. Esc, × or a click
//! beside it: back to the wall, the read tile marked.
//!
//! The card's content is the reader's (`Brisa::reader_parts`): the same
//! in the card and in the reader beside „Leicht“ and „Dringend“.

use crate::icons::Ph;
use crate::start::Layout;
use crate::view::Brisa;
use brisa_core::start::Entry;
use brisa_core::t;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::*;

/// The card at most this wide (a readable column).
pub const CARD_MAX: f32 = 760.;
/// Room beside the card for the arrows.
const CARD_SIDE: f32 = 88.;

/// The card's width in a content area `width` wide.
pub fn card_width(width: f32) -> f32 {
    (width - 2. * CARD_SIDE).clamp(320., CARD_MAX)
}

impl Brisa {
    /// A click opens the card: on the wall (not in „Leicht“, „Dringend“,
    /// the list or the focus).
    pub(crate) fn card_open(&self) -> bool {
        self.reader_open && self.layout() == Layout::Wall
    }

    /// Back to the wall: the tile of the article stays marked, the wall
    /// where it was.
    pub(crate) fn close_card(&mut self, cx: &mut Context<Self>) {
        self.reader_open = false;
        self.focus_done = false;
        self.ask_menu.open = false;
        cx.notify();
    }

    /// Where the card stands: „3 / 40“ (articles only, in wall order).
    fn card_position(&self) -> Option<(usize, usize)> {
        let articles: Vec<usize> = self
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article { row } => Some(*row),
                _ => None,
            })
            .collect();
        let total = articles.len();
        if self.focus_done {
            return Some((total, total));
        }
        let at = articles.iter().position(|r| Some(*r) == self.selected)?;
        Some((at + 1, total))
    }

    /// The card over the wall, if one is open.
    pub(crate) fn render_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.card_open() || (self.current.is_none() && !self.focus_done) {
            return None;
        }
        let width = self.card_width;
        let body = if self.focus_done {
            self.card_done(cx)
        } else {
            let (hero, column) = self.reader_parts(true, cx)?;
            let theme = cx.theme();
            div()
                .id("card-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.reader_scroll)
                .child(hero)
                .child(
                    div()
                        .px(px(28.))
                        .pt(px(18.))
                        .pb(px(26.))
                        .flex()
                        .flex_col()
                        .text_color(theme.foreground)
                        .children(column),
                )
                .context_menu(self.copy_menu())
                .into_any_element()
        };
        let position = self.card_position();
        let theme = cx.theme();
        let card = div()
            .image_cache(self.large.clone())
            .id("card")
            .debug_selector(|| "card".into())
            .occlude()
            .flex_none()
            .w(px(width))
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_2xl()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .shadow(vec![BoxShadow {
                color: gpui_kit::black().opacity(0.45),
                offset: point(px(0.), px(18.)),
                blur_radius: px(56.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(body);
        let arrow = |id: &'static str, icon: Ph, delta: isize, tip: &'static str| {
            div().debug_selector(move || id.into()).occlude().child(
                Button::new(id)
                    .icon(Icon::new(icon))
                    .large()
                    .rounded(px(999.))
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, _, cx| this.step(delta, cx))),
            )
        };
        let hint = position.map(|(at, total)| {
            div()
                .debug_selector(|| "card-hint".into())
                .absolute()
                .bottom(px(10.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    // A pill: the hint stays readable over the tiles.
                    div()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(gpui_kit::black().opacity(0.55))
                        .text_xs()
                        .text_color(gpui_kit::white().opacity(0.9))
                        .child(t!("read.hint", at = at, total = total)),
                )
        });
        let dim = if theme.is_dark() { 0.62 } else { 0.38 };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // Behind: the wall, dimmed; a click there goes back.
                .child(
                    div()
                        .id("card-backdrop")
                        .debug_selector(|| "card-backdrop".into())
                        .absolute()
                        .size_full()
                        .occlude()
                        .bg(gpui_kit::black().opacity(dim))
                        .on_click(cx.listener(|this, _, _, cx| this.close_card(cx))),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .pt(px(18.))
                        .pb(px(34.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_5()
                        .child(arrow("card-prev", Ph::CaretLeft, -1, t!("start.prev")))
                        .child(div().h_full().flex().items_center().child(card))
                        .child(arrow("card-next", Ph::CaretRight, 1, t!("start.next"))),
                )
                .children(hint)
                .into_any_element(),
        )
    }

    /// Past the last article: „Du bist durch“ and right there „Jetzt
    /// abrufen“.
    fn card_done(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .debug_selector(|| "card-done".into())
            .w_full()
            .py(px(56.))
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_color(theme.muted_foreground)
            .child(Icon::new(Ph::Sparkle).large())
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("start.done")),
            )
            .child(div().text_sm().child(t!("start.done_hint")))
            .child(div().mt_3().child(self.fetch_now_button("card-fetch", cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn breite_der_karte() {
        assert_eq!(super::card_width(1600.), super::CARD_MAX);
        assert_eq!(super::card_width(900.), 900. - 2. * 88.);
        assert_eq!(super::card_width(300.), 320.);
    }
}
