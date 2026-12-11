//! The spaces of stage 18: the row of buttons on top (Wichtigste, Leicht,
//! Dringend with its number, one per category), the lines of „Leicht“,
//! the cards of „Dringend“, „Jetzt abrufen“ at the end and in empty
//! spaces, and „Mischung“ (how many tiles, how much of which category,
//! three switches). What goes where: `brisa_core::mix`.
//!
//! Room is left in the row for the ticker of stage 12: it comes as one
//! more button.

use brisa_core::db::{ArticleRow, Filter};
use brisa_core::mix::{Amount, MixSettings, Space};
use brisa_core::settings::Style;
use brisa_core::{t, tn};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons::Ph;
use crate::view::Brisa;

/// The symbol of a category: by its name where it is clear, else by its
/// style.
pub fn category_icon(name: &str, style: Style) -> Ph {
    let lower = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["ki", "ai", "künstlich", "artificial", "llm"]) && !has(&["kino", "wiki"]) {
        Ph::Robot
    } else if has(&["security", "sicherheit", "cyber", "lücke"]) {
        Ph::ShieldCheck
    } else if has(&["microsoft", "windows", "m365", "azure"]) {
        Ph::WindowsLogo
    } else if has(&["technik", "tech", "hardware", "gadget"]) {
        Ph::Cpu
    } else if has(&["dev", "code", "entwickl", "programm", "software"]) {
        Ph::Code
    } else if has(&["wissen", "science", "forschung", "research"]) {
        Ph::Flask
    } else if has(&["news", "nachricht", "welt", "schweiz", "politik"]) {
        Ph::Newspaper
    } else {
        match style {
            Style::Security => Ph::ShieldCheck,
            Style::News => Ph::Hash,
        }
    }
}

/// What a button of the row shows.
struct Chip {
    id: String,
    icon: Ph,
    icon_color: Option<Hsla>,
    label: String,
    count: Option<usize>,
    active: bool,
}

/// „Mischung“ while it is open: a slider per value.
pub struct MixPanel {
    pub(crate) tiles: Entity<SliderState>,
    pub(crate) amounts: Vec<(String, Entity<SliderState>)>,
    _subscriptions: Vec<Subscription>,
}

fn amount_index(amount: Amount) -> f32 {
    Amount::ALL.iter().position(|a| *a == amount).unwrap_or(2) as f32
}

fn amount_at(value: f32) -> Amount {
    Amount::ALL[(value.round().max(0.) as usize).min(Amount::ALL.len() - 1)]
}

impl Brisa {
    // ---- State --------------------------------------------------------------

    /// A button of the row: the space, from the top, the search stays.
    pub(crate) fn select_space(&mut self, space: Space, cx: &mut Context<Self>) {
        match space {
            Space::Category(id) => self.filter = Filter::Category(id),
            other => {
                self.filter = Filter::All;
                self.cross = Some(other);
            }
        }
        self.focus_done = false;
        self.bundle_cursor = None;
        self.reload();
        self.list_state.scroll_to(ListOffset::default());
        if self.layout() == crate::start::Layout::Focus {
            self.step(1, cx);
        }
        cx.notify();
    }

    /// The name of what is looked at (focus, top bar).
    pub(crate) fn space_title(&self) -> String {
        match self.space() {
            Some(Space::Top) => t!("space.top_title").into(),
            Some(Space::Light) => t!("space.light").into(),
            Some(Space::Urgent) => t!("space.urgent").into(),
            _ => self.filter_title(),
        }
    }

    /// Changes „Mischung“: live in the view; `keep` saves it (and the sync
    /// folder gets it), when the slider is let go or a switch flips.
    pub(crate) fn change_mix(
        &mut self,
        keep: bool,
        change: impl FnOnce(&mut MixSettings),
        cx: &mut Context<Self>,
    ) {
        let before = self.settings.mix.clone();
        change(&mut self.settings.mix);
        if self.settings.mix != before {
            self.reload();
        }
        if keep {
            if let Err(e) = brisa_core::settings::save(&self.settings_path, &self.settings) {
                self.status = e.into();
            }
            self.sync_local_change(crate::sync::Doc::Settings, cx);
        }
        cx.notify();
    }

    /// „Mischung“ open or closed.
    pub(crate) fn toggle_mix(&mut self, cx: &mut Context<Self>) {
        if self.mix_panel.take().is_some() {
            cx.notify();
            return;
        }
        let mix = self.settings.mix.clone();
        let tiles = cx.new(|_| {
            SliderState::new()
                .min(brisa_core::mix::MIN_TILES as f32)
                .max(brisa_core::mix::MAX_TILES as f32)
                .step(1.)
                .default_value(mix.tiles as f32)
        });
        let mut subscriptions = vec![cx.subscribe(&tiles, |this, _, event: &SliderEvent, cx| {
            let (value, keep) = match event {
                SliderEvent::Change(v) => (v.start(), false),
                SliderEvent::Release(v) => (v.start(), true),
            };
            this.change_mix(keep, |m| m.tiles = value.round() as u32, cx);
        })];
        let mut amounts = Vec::new();
        for category in &self.categories {
            let name = category.name.clone();
            let state = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max((Amount::ALL.len() - 1) as f32)
                    .step(1.)
                    .default_value(amount_index(mix.amount(&name)))
            });
            let key = name.clone();
            subscriptions.push(
                cx.subscribe(&state, move |this, _, event: &SliderEvent, cx| {
                    let (value, keep) = match event {
                        SliderEvent::Change(v) => (v.start(), false),
                        SliderEvent::Release(v) => (v.start(), true),
                    };
                    let key = key.clone();
                    this.change_mix(keep, move |m| m.set_amount(&key, amount_at(value)), cx);
                }),
            );
            amounts.push((name, state));
        }
        self.mix_panel = Some(MixPanel {
            tiles,
            amounts,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    // ---- Pieces -------------------------------------------------------------

    /// One button of the row: symbol (filled when chosen), name, a number.
    fn space_chip(
        &self,
        chip: Chip,
        on: impl Fn(&mut Brisa, &mut Context<Brisa>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Chip {
            id,
            icon,
            icon_color,
            label,
            count,
            active,
        } = chip;
        let theme = cx.theme();
        let fg = if active {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let selector = id.clone();
        div()
            .id(SharedString::from(id))
            .debug_selector(move || selector.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(32.))
            .px_3()
            .rounded_full()
            .border_1()
            .border_color(if active {
                theme.primary.opacity(0.8)
            } else {
                theme.border
            })
            .bg(if active {
                theme.primary.opacity(0.16)
            } else {
                theme.secondary.opacity(0.6)
            })
            .text_color(fg)
            .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(!active, |d| d.hover(|s| s.bg(theme.list_hover)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| on(this, cx)))
            .child(
                Icon::new(icon.when_on(active))
                    .size(px(16.))
                    .text_color(icon_color.unwrap_or(fg)),
            )
            .child(div().whitespace_nowrap().child(label))
            .children(count.filter(|n| *n > 0).map(|n| {
                div()
                    .debug_selector(|| "urgent-count".into())
                    .flex_none()
                    .px(px(6.))
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .bg(theme.danger.opacity(0.18))
                    .text_color(theme.danger)
                    .child(n.to_string())
            }))
            .into_any_element()
    }

    /// The row of spaces: Wichtigste · Leicht · Dringend (number only when
    /// there is something) · one per category. Another filter of the
    /// sidebar shows first, chosen.
    pub(crate) fn render_spaces(&self, cx: &mut Context<Self>) -> AnyElement {
        let space = self.space();
        let danger = cx.theme().danger;
        let mut chips: Vec<AnyElement> = Vec::new();
        if space.is_none() {
            let title = self.filter_title();
            chips.push(self.space_chip(
                Chip {
                    id: "space-filter".into(),
                    icon: Ph::Funnel,
                    icon_color: None,
                    label: title,
                    count: None,
                    active: true,
                },
                |_, _| {},
                cx,
            ));
        }
        chips.push(self.space_chip(
            Chip {
                id: "space-top".into(),
                icon: Ph::Star,
                icon_color: None,
                label: t!("space.top").into(),
                count: None,
                active: space == Some(Space::Top),
            },
            |this, cx| this.select_space(Space::Top, cx),
            cx,
        ));
        chips.push(self.space_chip(
            Chip {
                id: "space-light".into(),
                icon: Ph::Coffee,
                icon_color: None,
                label: t!("space.light").into(),
                count: None,
                active: space == Some(Space::Light),
            },
            |this, cx| this.select_space(Space::Light, cx),
            cx,
        ));
        chips.push(self.space_chip(
            Chip {
                id: "space-urgent".into(),
                icon: Ph::Siren,
                icon_color: (self.urgent > 0).then_some(danger),
                label: t!("space.urgent").into(),
                count: Some(self.urgent),
                active: space == Some(Space::Urgent),
            },
            |this, cx| this.select_space(Space::Urgent, cx),
            cx,
        ));
        for category in &self.categories {
            let id = category.id;
            let icon = category_icon(&category.name, self.settings.ai.style(&category.name));
            chips.push(self.space_chip(
                Chip {
                    id: format!("space-cat-{id}"),
                    icon,
                    icon_color: None,
                    label: category.name.clone(),
                    count: None,
                    active: space == Some(Space::Category(id)),
                },
                move |this, cx| this.select_space(Space::Category(id), cx),
                cx,
            ));
        }
        div()
            .id("spaces")
            .debug_selector(|| "spaces".into())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .overflow_x_scroll()
            .children(chips)
            .into_any_element()
    }

    /// „Mischung“ in the top bar (only on „Das Wichtigste“).
    pub(crate) fn render_mix_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.space() != Some(Space::Top) || self.searching() {
            return None;
        }
        let open = self.mix_panel.is_some();
        Some(
            div()
                .debug_selector(|| "mix".into())
                .child(
                    Button::new("mix")
                        .ghost()
                        .small()
                        .when(open, |b| b.selected(true))
                        .icon(Ph::SlidersHorizontal.when_on(open))
                        .label(t!("mix.title"))
                        .tooltip(t!("mix.tip"))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_mix(cx))),
                )
                .into_any_element(),
        )
    }

    /// „N von M“ under the row on „Das Wichtigste“.
    pub(crate) fn top_note(&self) -> Option<String> {
        (self.space() == Some(Space::Top) && !self.searching() && !self.articles.is_empty())
            .then(|| t!("space.of", n = self.articles.len(), total = self.info.of))
    }

    /// „Leicht“: a day begins.
    pub(crate) fn day_header(&self, days: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .debug_selector(move || format!("day-{days}"))
            .px(px(28.))
            .pt(px(if days == 0 { 18. } else { 26. }))
            .pb(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.muted_foreground)
            .child(brisa_core::time::day_label(days, brisa_core::now()).to_uppercase())
            .into_any_element()
    }

    /// „Leicht“: one line – source symbol, short title, source · time.
    pub(crate) fn light_line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.articles.get(ix) else {
            return div().into_any_element();
        };
        let selected = self.selected == Some(ix);
        let color = crate::theme::category_color(self.category_position(row.category_id), cx);
        let badge = self
            .sources
            .iter()
            .find(|s| s.id == row.source_id)
            .map(|s| self.source_badge(s, color, 28.));
        let source_id = row.source_id;
        let read = row.read;
        let theme = cx.theme();
        div()
            .id(("light", row.id as u64))
            .debug_selector(move || format!("article-{ix}"))
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .h(px(52.))
            .px_3()
            .rounded_xl()
            .cursor_pointer()
            .when(selected, |d| d.bg(theme.list_active))
            .when(!selected && ix.is_multiple_of(2), |d| {
                d.bg(theme.secondary.opacity(0.7))
            })
            .when(!selected, |d| d.hover(|s| s.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.open_index(ix, cx)))
            .children(badge)
            .child(
                div()
                    .debug_selector(move || format!("light-title-{ix}"))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(15.))
                    .text_color(if read {
                        theme.muted_foreground
                    } else {
                        theme.foreground
                    })
                    .when(!read, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(row.short_title()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(px(220.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} · {}",
                        row.source_title,
                        brisa_core::time::age_label(row.published, brisa_core::now())
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .size(px(7.))
                    .rounded_full()
                    .when(!read, |d| d.bg(theme.primary)),
            )
            .context_menu({
                let this = self.weak.clone();
                move |menu, _, cx| match this.upgrade() {
                    Some(b) => b.read(cx).priority_menu(source_id, menu),
                    None => menu,
                }
            })
            .into_any_element()
    }

    /// „Dringend“: a card per message – short title, „Betrifft dich: … →
    /// tun“, the sources reporting it, age.
    pub(crate) fn urgent_card(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.articles.get(ix) else {
            return div().into_any_element();
        };
        let selected = self.selected == Some(ix);
        let reason = reason_parts(row);
        let sources = self
            .info
            .sources
            .get(&row.id)
            .cloned()
            .unwrap_or_else(|| vec![row.source_title.clone()]);
        let count = sources.len();
        let mut meta = sources.join(" · ");
        if count > 1 {
            meta.push_str(&format!(" · {}", tn!("space.sources", count)));
        }
        meta.push_str(&format!(
            " · {}",
            brisa_core::time::age_label(row.published, brisa_core::now())
        ));
        let read = row.read;
        let source_id = row.source_id;
        let theme = cx.theme();
        div()
            .id(("urgent", row.id as u64))
            .debug_selector(move || format!("article-{ix}"))
            .w_full()
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            .pl(px(26.))
            .pr_5()
            .py_4()
            .rounded_xl()
            .overflow_hidden()
            .border_1()
            .border_color(if selected {
                theme.primary
            } else {
                theme.border
            })
            .bg(if selected {
                theme.list_active
            } else {
                theme.secondary
            })
            .when(read && !selected, |d| d.opacity(0.7))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.open_index(ix, cx)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(4.))
                    .bg(theme.danger),
            )
            .child(
                div()
                    .debug_selector(move || format!("urgent-title-{ix}"))
                    .text_size(px(19.))
                    .line_height(px(25.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.foreground)
                    .child(row.short_title()),
            )
            .children(reason.map(|(label, rest)| {
                div()
                    .debug_selector(move || format!("urgent-reason-{ix}"))
                    .text_size(px(15.))
                    .line_height(px(21.))
                    .text_color(theme.foreground)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .when_some(label, |d, label| {
                                d.child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.warning)
                                        .child(label),
                                )
                            })
                            .child(rest),
                    )
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(meta),
            )
            .context_menu({
                let this = self.weak.clone();
                move |menu, _, cx| match this.upgrade() {
                    Some(b) => b.read(cx).priority_menu(source_id, menu),
                    None => menu,
                }
            })
            .into_any_element()
    }

    /// „Jetzt abrufen“: fetches every source now.
    pub(crate) fn fetch_now_button(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .debug_selector(move || id.into())
            .child(
                Button::new(id)
                    .primary()
                    .icon(Ph::ArrowsClockwise)
                    .label(t!("space.fetch_now"))
                    .loading(self.refreshing)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .into_any_element()
    }

    /// „N weitere ausgenutzte Lücken betreffen dich nicht → Security“.
    fn elsewhere_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.info.elsewhere;
        if n == 0 {
            return None;
        }
        let category = self
            .info
            .elsewhere_category
            .and_then(|id| self.categories.iter().find(|c| c.id == id))
            .map(|c| (c.id, c.name.clone()));
        let theme = cx.theme();
        Some(
            div()
                .id("urgent-elsewhere")
                .debug_selector(|| "urgent-elsewhere".into())
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_4()
                .h(px(48.))
                .rounded_xl()
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .text_color(theme.muted_foreground)
                .when(category.is_some(), |d| {
                    d.cursor_pointer().hover(|s| s.bg(theme.list_hover))
                })
                .when_some(category.clone(), |d, (id, _)| {
                    d.on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.select_space(Space::Category(id), cx)
                        }),
                    )
                })
                .child(Icon::new(Ph::ShieldWarning).size(px(16.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(tn!("space.elsewhere", n)),
                )
                .children(category.map(|(_, name)| {
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(theme.primary)
                        .child(Icon::new(Ph::ArrowRight).size(px(14.)))
                        .child(name)
                }))
                .into_any_element(),
        )
    }

    /// The last line of a space: what is done, and „Jetzt abrufen“.
    pub(crate) fn end_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let urgent = self.layout() == crate::start::Layout::Urgent;
        let elsewhere = urgent.then(|| self.elsewhere_line(cx)).flatten();
        let text = if urgent {
            t!("space.urgent_done")
        } else if self.layout() == crate::start::Layout::Light {
            t!("start.done")
        } else {
            t!("space.top_done")
        };
        let button = self.fetch_now_button("end-fetch", cx);
        let theme = cx.theme();
        div()
            .debug_selector(|| "space-end".into())
            .w_full()
            .px(px(if urgent { 24. } else { 16. }))
            .pt(px(14.))
            .pb(px(28.))
            .children(elsewhere)
            .child(
                div()
                    .pt(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .text_color(theme.muted_foreground)
                    .child(text)
                    .child(button),
            )
            .into_any_element()
    }

    /// A space without articles: what that means, and „Jetzt abrufen“.
    pub(crate) fn render_space_empty(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.searching() {
            return None;
        }
        let space = self.space()?;
        if !self.folded.is_empty() {
            return None;
        }
        let (icon, title, hint) = match space {
            Space::Top => (Ph::Star, t!("space.top_empty"), t!("start.done_hint")),
            Space::Light => (Ph::Coffee, t!("space.light_empty"), t!("start.done_hint")),
            Space::Urgent => (
                Ph::ShieldCheck,
                t!("space.urgent_empty"),
                t!("space.urgent_empty_hint"),
            ),
            Space::Category(_) => (Ph::Tray, t!("list.empty"), t!("start.done_hint")),
        };
        let elsewhere = (space == Space::Urgent)
            .then(|| self.elsewhere_line(cx))
            .flatten();
        let button = self.fetch_now_button("empty-fetch", cx);
        let theme = cx.theme();
        Some(
            div()
                .debug_selector(|| "space-empty".into())
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .text_color(theme.muted_foreground)
                .child(Icon::new(icon).size(px(32.)))
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(title),
                )
                .child(div().text_sm().text_center().child(hint))
                .child(div().mt_3().child(button))
                .children(elsewhere.map(|e| div().w(px(560.)).mt_4().child(e)))
                .into_any_element(),
        )
    }

    /// „Mischung“ as a panel at the top right, over the tiles.
    pub(crate) fn render_mix_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.mix_panel.as_ref()?;
        if self.space() != Some(Space::Top) {
            return None;
        }
        let mix = self.settings.mix.clone();
        let muted = cx.theme().muted_foreground;
        let row = |label: AnyElement, slider: AnyElement, value: String| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .h(px(34.))
                .child(div().w(px(130.)).flex_none().child(label))
                .child(div().flex_1().child(slider))
                .child(
                    div()
                        .w(px(52.))
                        .flex_none()
                        .text_right()
                        .text_xs()
                        .text_color(muted)
                        .child(value),
                )
        };
        let mut amounts: Vec<AnyElement> = Vec::new();
        for (ix, (name, state)) in panel.amounts.iter().enumerate() {
            let icon = category_icon(name, self.settings.ai.style(name));
            let label = div()
                .flex()
                .items_center()
                .gap_2()
                .overflow_hidden()
                .child(Icon::new(icon).size(px(15.)))
                .child(
                    div()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(name.clone()),
                )
                .into_any_element();
            let slider = div()
                .debug_selector(move || format!("mix-amount-{ix}"))
                .child(Slider::new(state))
                .into_any_element();
            amounts
                .push(row(label, slider, mix.amount(name).label().to_string()).into_any_element());
        }
        let switch = |id: &'static str,
                      label: &'static str,
                      on: bool,
                      set: fn(&mut MixSettings, bool),
                      cx: &mut Context<Self>| {
            div()
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .h(px(34.))
                .child(div().flex_1().child(label))
                .child(Switch::new(id).checked(on).on_click(cx.listener(
                    move |this, checked: &bool, _, cx| {
                        let checked = *checked;
                        this.change_mix(true, move |m| set(m, checked), cx)
                    },
                )))
        };
        let only_images = switch(
            "mix-only-images",
            t!("mix.only_images"),
            mix.only_images,
            |m, v| m.only_images = v,
            cx,
        );
        let same_once = switch(
            "mix-same-once",
            t!("mix.same_once"),
            mix.same_once,
            |m, v| m.same_once = v,
            cx,
        );
        let per_source = switch(
            "mix-two-per-source",
            t!("mix.two_per_source"),
            mix.two_per_source,
            |m, v| m.two_per_source = v,
            cx,
        );
        let theme = cx.theme();
        let tiles = div()
            .debug_selector(|| "mix-tiles".into())
            .child(Slider::new(&panel.tiles))
            .into_any_element();
        Some(
            div()
                .id("mix-panel")
                .debug_selector(|| "mix-panel".into())
                .absolute()
                .top(px(8.))
                .right(px(16.))
                .w(px(400.))
                .flex()
                .flex_col()
                .gap_1()
                .p_5()
                .rounded_2xl()
                .bg(theme.popover)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .text_color(theme.popover_foreground)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pb_2()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::new(Ph::SlidersHorizontal).size(px(16.)))
                        .child(t!("mix.title")),
                )
                .child(row(
                    div().child(t!("mix.tiles")).into_any_element(),
                    tiles,
                    mix.tiles.to_string(),
                ))
                .child(div().my_2().h(px(1.)).bg(theme.border))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .pb_1()
                        .child(t!("mix.how_much")),
                )
                .children(amounts)
                .child(div().my_2().h(px(1.)).bg(theme.border))
                .child(only_images)
                .child(same_once)
                .child(per_source)
                .into_any_element(),
        )
    }
}

/// The AI's reason split into its label („Betrifft dich:“) and the rest.
fn reason_parts(row: &ArticleRow) -> Option<(Option<String>, String)> {
    let reason = row.reason.as_deref()?.trim();
    if reason.is_empty() {
        return None;
    }
    match reason.split_once(':') {
        Some((label, rest)) if label.chars().count() <= 24 && !rest.trim().is_empty() => {
            Some((Some(format!("{}:", label.trim())), rest.trim().to_string()))
        }
        _ => Some((None, reason.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::{Amount, Ph, Style, amount_at, amount_index, category_icon};

    #[test]
    fn kategorie_symbole() {
        assert_eq!(category_icon("KI", Style::News), Ph::Robot);
        assert_eq!(category_icon("Security", Style::Security), Ph::ShieldCheck);
        assert_eq!(category_icon("Technik", Style::News), Ph::Cpu);
        assert_eq!(category_icon("Microsoft", Style::Security), Ph::WindowsLogo);
        assert_eq!(category_icon("News", Style::News), Ph::Newspaper);
        assert_eq!(
            category_icon("Hersteller", Style::Security),
            Ph::ShieldCheck
        );
        assert_eq!(category_icon("Kino", Style::News), Ph::Hash);
    }

    #[test]
    fn regler_stufen() {
        for a in Amount::ALL {
            assert_eq!(amount_at(amount_index(a)), a);
        }
        assert_eq!(amount_at(-3.), Amount::Barely);
        assert_eq!(amount_at(9.), Amount::Much);
    }
}
