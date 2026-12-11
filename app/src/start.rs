//! The start view (stage 9): the articles in bands – as a wall of tiles,
//! a list of cards with the reader beside it, or one at a time (focus).
//! Which bands, what is bundled: `brisa_core::start`; here only drawing.
//!
//! Next to it the slim rail (the sidebar is hidden by default, one click
//! brings it in) and the priority of a source by right click.

use brisa_core::ai::Rating;
use brisa_core::db::{ArticleRow, Filter, ImageState};
use brisa_core::settings::StartView;
use brisa_core::sources::Priority;
use brisa_core::start::{Band, Bundle, BundleKey, Entry};
use brisa_core::{t, tn};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::view::{Brisa, topic_icon};

/// Width of the slim rail and of the full sidebar.
pub const RAIL: f32 = 56.;
pub const SIDEBAR: f32 = 250.;
/// The list of cards (view „Liste“).
pub const LIST_WIDTH: f32 = 420.;
/// The reader beside the wall or the focus.
pub const READER_PANEL: f32 = 620.;
/// Tiles of the wall: at least this wide, this far apart.
const TILE_MIN: f32 = 250.;
const GAP: f32 = 16.;
const PAD: f32 = 24.;

/// What a button of the rail does.
type RailAction = Box<dyn Fn(&mut Brisa, &mut Window, &mut Context<Brisa>)>;

/// One line of the virtual list: an entry (header, card, bundle) or, on
/// the wall, a line of tiles (articles and bundles).
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Entry(usize),
    Tiles(Vec<usize>),
}

/// The lines for `view`: on the wall the tiles of a band side by side,
/// `columns` per line; else one entry per line.
pub fn items_for(entries: &[Entry], view: StartView, columns: usize) -> Vec<Item> {
    if view != StartView::Wall {
        return (0..entries.len()).map(Item::Entry).collect();
    }
    let columns = columns.max(1);
    let mut out = Vec::new();
    let mut line: Vec<usize> = Vec::new();
    for (ix, e) in entries.iter().enumerate() {
        match e {
            Entry::Header { .. } => {
                if !line.is_empty() {
                    out.push(Item::Tiles(std::mem::take(&mut line)));
                }
                out.push(Item::Entry(ix));
            }
            _ => {
                line.push(ix);
                if line.len() == columns {
                    out.push(Item::Tiles(std::mem::take(&mut line)));
                }
            }
        }
    }
    if !line.is_empty() {
        out.push(Item::Tiles(line));
    }
    out
}

/// The width of a tile when `columns` share `width`.
pub fn tile_width(width: f32, columns: usize) -> f32 {
    let columns = columns.max(1) as f32;
    ((width - 2. * PAD - (columns - 1.) * GAP) / columns).max(120.)
}

/// The focus card: at most 680 wide, room for the arrows beside it and
/// for picture and text below the progress.
pub fn focus_width(width: f32, height: f32) -> f32 {
    let by_height = (height - 52. - 80. - 280.) * 16. / 9.;
    680f32.min(width - 200.).min(by_height).max(280.)
}

/// Tiles per line for a wall `width` pixels wide.
pub fn columns_for(width: f32) -> usize {
    (((width - 2. * PAD + GAP) / (TILE_MIN + GAP)).floor() as usize).max(1)
}

/// What kind of article it is, as a colored word: the most pressing
/// first (exploited, 🔴, 🟡, ⭐, a mark), else its topic.
struct Kind {
    label: SharedString,
    color: Hsla,
    /// Strong (solid on the picture) or quiet.
    strong: bool,
}

fn kind_of(row: &ArticleRow, category: Hsla, cx: &App) -> Kind {
    let theme = cx.theme();
    let strong = |label: &str, color| Kind {
        label: SharedString::from(label.to_string()),
        color,
        strong: true,
    };
    if row.exploited {
        return strong(t!("start.exploited"), theme.danger);
    }
    match row.rating {
        Some(Rating::Critical) => return strong(Rating::Critical.label(), theme.danger),
        Some(Rating::Relevant) => return strong(Rating::Relevant.label(), theme.warning),
        _ => {}
    }
    if row.important {
        return strong(t!("nav.important"), theme.warning);
    }
    if let Some(mark) = row.marks.first() {
        let color = if *mark == brisa_core::ai::Mark::NewModel {
            theme.primary
        } else {
            category
        };
        return strong(mark.label(), color);
    }
    if row.revised {
        return Kind {
            label: t!("start.revised").into(),
            color: theme.muted_foreground,
            strong: false,
        };
    }
    Kind {
        label: row.topic.label().into(),
        color: category,
        strong: false,
    }
}

/// The kind as a pill: solid where it presses, else quiet.
fn kind_pill(kind: &Kind, on_image: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let pill = div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(22.))
        .px_2()
        .rounded_full()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(kind.label.clone());
    if kind.strong {
        pill.bg(kind.color).text_color(theme.danger_foreground)
    } else if on_image {
        pill.bg(theme.background.opacity(0.85))
            .text_color(kind.color)
    } else {
        pill.bg(kind.color.opacity(0.14)).text_color(kind.color)
    }
}

/// The color of a band's dot.
fn band_color(band: Band, cx: &App) -> Hsla {
    let theme = cx.theme();
    match band {
        Band::Urgent => theme.danger,
        Band::Fresh => theme.primary,
        Band::Important => theme.warning,
        Band::Rest | Band::Older => theme.muted_foreground,
    }
}

impl Brisa {
    // ---- State --------------------------------------------------------------

    /// The lines of the list again (entries, view or width changed).
    pub(crate) fn rebuild_items(&mut self) {
        let items = items_for(&self.entries, self.view_mode, self.wall_columns);
        if items != self.items {
            let old = self.items.len();
            self.items = items;
            self.list_state.splice(0..old, self.items.len());
        }
    }

    /// Wand, Liste or Fokus (the switch above, the palette, the settings):
    /// stays on this device.
    pub(crate) fn set_view(&mut self, view: StartView, cx: &mut Context<Self>) {
        if view == self.view_mode {
            return;
        }
        self.view_mode = view;
        self.reader_open = false;
        let mut settings = self.settings.clone();
        settings.view.set_start_view(view);
        if let Err(e) = brisa_core::settings::save(&self.settings_path, &settings) {
            self.status = e.into();
        }
        self.settings = settings;
        let old = self.items.len();
        self.items = items_for(&self.entries, view, self.wall_columns);
        self.list_state.reset(self.items.len());
        let _ = old;
        self.fill_medium(cx);
        if view == StartView::Focus && self.current.is_none() {
            self.step(1, cx);
        }
        self.reveal_cursor();
        cx.notify();
    }

    /// Images stored before 0.10.0 get their tile size, in the background
    /// (once per start; new ones bring it along).
    pub(crate) fn fill_medium(&mut self, cx: &mut Context<Self>) {
        if self.medium_done || self.medium_task.is_some() || self.view_mode == StartView::List {
            return;
        }
        let urls: Vec<String> = self
            .articles
            .iter()
            .filter(|r| r.image_state == ImageState::Ok)
            .filter_map(|r| r.image_url.clone())
            .collect();
        if urls.is_empty() {
            return;
        }
        let cache = self.images.clone();
        self.medium_task = Some(cx.spawn(async move |this, cx| {
            let made = cx
                .background_spawn(async move {
                    urls.iter()
                        .filter(|u| brisa_core::images::ensure_medium(&cache, u) == Ok(true))
                        .count()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.medium_task = None;
                this.medium_done = true;
                if made > 0 {
                    // Tiles that fell back to the large image load anew.
                    this.tiles =
                        cx.new(|cx| crate::view::LruImages::new(crate::view::KEEP_TILES, cx));
                    cx.notify();
                }
            });
        }));
    }

    /// The full sidebar in or out (stays on this device).
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let mut settings = self.settings.clone();
        settings.view.sidebar = !settings.view.sidebar;
        if let Err(e) = brisa_core::settings::save(&self.settings_path, &settings) {
            self.status = e.into();
        }
        self.settings = settings;
        cx.notify();
    }

    pub(crate) fn toggle_band(&mut self, band: Band, cx: &mut Context<Self>) {
        self.start_open.toggle_band(band);
        self.reload();
        cx.notify();
    }

    /// Opens or closes a bundle; it becomes the cursor (Enter again closes).
    pub(crate) fn toggle_bundle(&mut self, key: BundleKey, cx: &mut Context<Self>) {
        self.start_open.toggle_bundle(key);
        self.bundle_cursor = Some(key);
        self.reload();
        self.reveal_cursor();
        cx.notify();
    }

    /// Right click „Prio dieser Quelle“, the palette: saved, synced, the
    /// view sorts again.
    pub(crate) fn set_priority(
        &mut self,
        source_id: i64,
        priority: Priority,
        cx: &mut Context<Self>,
    ) {
        let Some(db) = &self.db else {
            return;
        };
        if let Err(e) = db.set_priority(source_id, priority) {
            self.status = t!("error.database", error = e).into();
            cx.notify();
            return;
        }
        let source = self
            .sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.title.clone())
            .unwrap_or_default();
        self.status = t!(
            "priority.changed",
            source = source,
            priority = priority.label()
        )
        .into();
        self.reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    /// The priority of a source (normal if unknown).
    pub(crate) fn priority_of(&self, source_id: i64) -> Priority {
        self.sources
            .iter()
            .find(|s| s.id == source_id)
            .map(|s| s.priority)
            .unwrap_or_default()
    }

    /// Where the cursor stands among the entries: the bundle chosen with
    /// j/k, else the open article.
    pub(crate) fn cursor_entry(&self) -> Option<usize> {
        if let Some(key) = self.bundle_cursor {
            return self
                .entries
                .iter()
                .position(|e| matches!(e, Entry::Bundle(b) if b.key() == key));
        }
        let row = self.selected?;
        self.entries
            .iter()
            .position(|e| matches!(e, Entry::Article { row: r, .. } if *r == row))
    }

    /// j/k, ←/→: the next article or bundle (headers are skipped).
    pub(crate) fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let movable = |e: &Entry| !matches!(e, Entry::Header { .. });
        let next = match self.cursor_entry() {
            None => self.entries.iter().position(movable),
            Some(at) if delta > 0 => self.entries[at + 1..]
                .iter()
                .position(movable)
                .map(|p| at + 1 + p),
            Some(at) => self.entries[..at].iter().rposition(movable),
        };
        let Some(next) = next else {
            return;
        };
        match &self.entries[next] {
            Entry::Article { row, .. } => {
                let row = *row;
                self.open_index(row, cx);
            }
            Entry::Bundle(b) => {
                self.bundle_cursor = Some(b.key());
                self.reveal_cursor();
                cx.notify();
            }
            Entry::Header { .. } => {}
        }
    }

    /// Scrolls the list so the cursor shows.
    pub(crate) fn reveal_cursor(&mut self) {
        let Some(entry) = self.cursor_entry() else {
            return;
        };
        let line = self.items.iter().position(|item| match item {
            Item::Entry(ix) => *ix == entry,
            Item::Tiles(ixs) => ixs.contains(&entry),
        });
        if let Some(line) = line {
            self.list_state.scroll_to_reveal_item(line);
        }
    }

    /// Scrolls so the cursor's line is the top one (screenshots: before
    /// the lines are measured).
    #[cfg(feature = "screenshot")]
    pub(crate) fn scroll_cursor_to_top(&mut self) {
        let Some(entry) = self.cursor_entry() else {
            return;
        };
        let line = self.items.iter().position(|item| match item {
            Item::Entry(ix) => *ix == entry,
            Item::Tiles(ixs) => ixs.contains(&entry),
        });
        if let Some(line) = line {
            // One line earlier: the band's last articles above the bundle.
            self.list_state.scroll_to(ListOffset {
                item_ix: line.saturating_sub(1),
                offset_in_item: px(0.),
            });
        }
    }

    /// The article cards in the focus: its articles and bundles, in order.
    fn focus_cards(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !matches!(e, Entry::Header { .. }))
            .map(|(ix, _)| ix)
            .collect()
    }

    // ---- Pieces -------------------------------------------------------------

    /// Right click on a source (sidebar, card, tile, reader): its priority
    /// with a check mark.
    pub(crate) fn priority_menu(&self, source_id: i64, menu: PopupMenu) -> PopupMenu {
        let current = self.priority_of(source_id);
        let entity = self.weak.clone();
        let mut menu = menu.label(t!("priority.menu"));
        for priority in Priority::ALL {
            let label = match priority {
                Priority::High => t!("priority.menu_high"),
                Priority::Normal => t!("priority.menu_normal"),
                Priority::Low => t!("priority.menu_low"),
            };
            let entity = entity.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .checked(priority == current)
                    .on_click(move |_, _, cx| {
                        let _ = entity
                            .update(cx, |this, cx| this.set_priority(source_id, priority, cx));
                    }),
            );
        }
        menu
    }

    /// The picture of an article: its image (cut to the frame), else the
    /// topic picture.
    /// The picture of an article. Without one: small (list) the topic
    /// picture, large (wall, focus) the source's cover.
    fn picture(&self, row: &ArticleRow, color: Hsla, large: bool, cx: &App) -> AnyElement {
        let topic = row.topic;
        let fallback: std::rc::Rc<dyn Fn() -> AnyElement> = if large {
            let cover = self.source_cover(row, color, cx);
            std::rc::Rc::new(move || cover.element())
        } else {
            std::rc::Rc::new(move || topic_fill(topic, color))
        };
        match (row.image_state, &row.image_url) {
            // Tiles: the medium size; an image from before 0.10.0 without
            // it shows large until `fill_medium` made it.
            (ImageState::Ok, Some(url)) if large => {
                let large = self.images.large(url);
                img(self.images.medium(url))
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(move || {
                        let fallback = fallback.clone();
                        img(large.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(move || fallback())
                            .into_any_element()
                    })
                    .into_any_element()
            }
            (ImageState::Ok, Some(url)) => img(self.images.small(url))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || fallback())
                .into_any_element(),
            _ => fallback(),
        }
    }

    /// What a tile without picture shows: the source's icon on a white
    /// field, its name below, on a calm gradient.
    fn source_cover(&self, row: &ArticleRow, color: Hsla, cx: &App) -> Cover {
        let theme = cx.theme();
        let source = self.sources.iter().find(|s| s.id == row.source_id);
        Cover {
            icon: source.and_then(|s| match (s.icon_state, &s.icon_url) {
                (ImageState::Ok, Some(url)) => Some(self.images.icon(url)),
                _ => None,
            }),
            initials: brisa_core::sources::initials(&row.source_title),
            name: row.source_title.clone().into(),
            color,
            from: color.opacity(0.10),
            to: theme.secondary,
            name_color: theme.muted_foreground,
            edge: theme.border,
        }
    }

    /// Source icon, name and age, as on every card.
    fn meta_line(&self, row: &ArticleRow, color: Hsla, cx: &App) -> Div {
        let theme = cx.theme();
        let badge = self
            .sources
            .iter()
            .find(|s| s.id == row.source_id)
            .map(|s| self.source_badge(s, color, 14.));
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(theme.muted_foreground)
            .children(badge)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(row.source_title.clone()),
            )
            .child("·")
            .child(div().flex_none().child(brisa_core::time::age_label(
                row.published,
                brisa_core::now(),
            )))
            .when(!row.read, |d| {
                d.child(div().flex_1()).child(
                    div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(theme.primary),
                )
            })
    }

    /// A band's header: dot, name, how many; a click closes or opens it.
    fn band_header(&self, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let Entry::Header {
            band,
            articles,
            unread,
            open,
        } = *entry
        else {
            return div().into_any_element();
        };
        let wall = self.view_mode == StartView::Wall;
        let color = band_color(band, cx);
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!("band-{}", band.key())))
            .debug_selector(move || format!("band-{}", band.key()))
            .flex()
            .items_center()
            .gap_2()
            .px(px(if wall { PAD } else { 16. }))
            .pt(px(if wall { 22. } else { 14. }))
            .pb(px(if wall { 10. } else { 6. }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_band(band, cx)))
            .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
            .child(
                div()
                    .text_size(px(if wall { 17. } else { 14. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(band.label()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if unread > 0 {
                        t!("list.unread", n = unread)
                    } else {
                        articles.to_string()
                    }),
            )
            .child(div().flex_1())
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall()
                .text_color(theme.muted_foreground),
            )
            .into_any_element()
    }

    /// „+197 weitere von Cisco · davon 12 dringend“ as a line (list).
    fn bundle_line(&self, bundle: &Bundle, cx: &mut Context<Self>) -> AnyElement {
        let key = bundle.key();
        let chosen = self.bundle_cursor == Some(key);
        let color = crate::theme::category_color(
            self.sources
                .iter()
                .find(|s| s.id == bundle.source_id)
                .map_or(0, |s| self.category_position(s.category_id)),
            cx,
        );
        let badge = self
            .sources
            .iter()
            .find(|s| s.id == bundle.source_id)
            .map(|s| self.source_badge(s, color, 16.));
        let source_id = bundle.source_id;
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!(
                "bundle-{}-{}",
                bundle.band.key(),
                bundle.source_id
            )))
            .debug_selector({
                let (band, source) = (bundle.band.key(), bundle.source_id);
                move || format!("bundle-{band}-{source}")
            })
            .flex()
            .items_center()
            .gap_2()
            .mx_3()
            .my_1()
            .px_3()
            .h(px(40.))
            .rounded_lg()
            .border_1()
            .border_dashed()
            .border_color(if chosen { theme.primary } else { theme.border })
            .when(chosen, |d| d.bg(theme.list_active))
            .when(!chosen, |d| d.hover(|s| s.bg(theme.list_hover)))
            .cursor_pointer()
            .text_xs()
            .text_color(theme.muted_foreground)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_bundle(key, cx)))
            .children(badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(theme.foreground)
                    .child(tn!(
                        "bundle.more",
                        bundle.rows.len(),
                        source = bundle.source
                    )),
            )
            .when(bundle.urgent > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.danger)
                        .child(t!("bundle.urgent", n = bundle.urgent)),
                )
            })
            .child(div().flex_none().child(if bundle.open {
                t!("bundle.hide")
            } else {
                t!("bundle.show")
            }))
            .context_menu({
                let this = self.weak.clone();
                move |menu, _, cx| match this.upgrade() {
                    Some(b) => b.read(cx).priority_menu(source_id, menu),
                    None => menu,
                }
            })
            .into_any_element()
    }

    /// A card of the list: picture, title, one sentence, source.
    fn card(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.articles.get(ix) else {
            return div().into_any_element();
        };
        let selected = self.selected == Some(ix) && self.bundle_cursor.is_none();
        let color = crate::theme::category_color(self.category_position(row.category_id), cx);
        let kind = kind_of(row, color, cx);
        let picture = self.picture(row, color, false, cx);
        let meta = self.meta_line(row, color, cx);
        let sentence = row.gist.clone().unwrap_or_else(|| row.teaser.clone());
        let source_id = row.source_id;
        // News: ⭐ and the marks say the kind (without the separator).
        let news = row.important || !row.marks.is_empty();
        let mut marks = crate::view::news_marks(ix, row, cx);
        marks.pop();
        let theme = cx.theme();
        div()
            .id(("article", row.id as u64))
            .debug_selector(move || format!("article-{ix}"))
            .relative()
            .w_full()
            .flex()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .when(selected, |d| {
                d.bg(theme.list_active).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(3.))
                        .bg(theme.list_active_border),
                )
            })
            .when(!selected, |d| d.hover(|s| s.bg(theme.list_hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.open_index(ix, cx)))
            .child(
                div()
                    .debug_selector(move || {
                        format!(
                            "thumb-{ix}-{}",
                            if row_image(row) { "bild" } else { "thema" }
                        )
                    })
                    .flex_none()
                    .size(px(72.))
                    .rounded_lg()
                    .overflow_hidden()
                    .child(picture),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .children(super_marks(ix, row, cx))
                            .children(marks)
                            .when(!news, |d| {
                                d.child(kind_pill(&kind, false, cx).h(px(18.)).px(px(7.)))
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(19.))
                            .line_clamp(2)
                            .text_color(if row.read {
                                theme.muted_foreground
                            } else {
                                theme.foreground
                            })
                            .when(!row.read, |d| d.font_weight(FontWeight::BOLD))
                            .child(row.title.clone()),
                    )
                    .when(!sentence.is_empty(), |d| {
                        d.child(
                            div()
                                .debug_selector(move || format!("gist-{ix}"))
                                .text_xs()
                                .line_height(px(17.))
                                .line_clamp(2)
                                .text_color(theme.muted_foreground)
                                .child(sentence),
                        )
                    })
                    .child(meta.mt_0p5()),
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

    /// A tile of the wall: picture with its kind, title, source.
    fn tile(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.articles.get(ix) else {
            return div().flex_1().into_any_element();
        };
        let selected = self.selected == Some(ix) && self.bundle_cursor.is_none();
        let color = crate::theme::category_color(self.category_position(row.category_id), cx);
        let kind = kind_of(row, color, cx);
        let picture = self.picture(row, color, true, cx);
        let meta = self.meta_line(row, color, cx);
        let source_id = row.source_id;
        let read = row.read;
        let theme = cx.theme();
        div()
            .id(("tile", row.id as u64))
            .debug_selector(move || format!("article-{ix}"))
            .flex_none()
            .w(px(self.tile_width))
            .flex()
            .flex_col()
            .rounded_xl()
            .overflow_hidden()
            .bg(theme.secondary)
            .border_2()
            .border_color(if selected {
                theme.primary
            } else {
                theme.border.opacity(0.)
            })
            .cursor_pointer()
            .when(read && !selected, |d| d.opacity(0.62))
            .hover(|s| s.border_color(theme.border))
            .on_click(cx.listener(move |this, _, _, cx| this.open_index(ix, cx)))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px((self.tile_width - 4.) * 9. / 16.))
                    .overflow_hidden()
                    .child(picture)
                    .child(
                        div()
                            .absolute()
                            .top_2()
                            .left_2()
                            .child(kind_pill(&kind, true, cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .pt_2p5()
                    .pb_3()
                    .child(
                        div()
                            .h(px(63.))
                            .text_size(px(15.))
                            .line_height(px(21.))
                            .line_clamp(3)
                            .font_weight(if read {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::SEMIBOLD
                            })
                            .text_color(theme.foreground)
                            .child(row.title.clone()),
                    )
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

    /// A bundle as a tile: big number, source, how many are urgent.
    fn bundle_tile(&self, bundle: &Bundle, cx: &mut Context<Self>) -> AnyElement {
        let key = bundle.key();
        let chosen = self.bundle_cursor == Some(key);
        let source = self.sources.iter().find(|s| s.id == bundle.source_id);
        let color = crate::theme::category_color(
            source.map_or(0, |s| self.category_position(s.category_id)),
            cx,
        );
        let badge = source.map(|s| self.source_badge(s, color, 28.));
        let source_id = bundle.source_id;
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!(
                "bundle-{}-{}",
                bundle.band.key(),
                bundle.source_id
            )))
            .debug_selector({
                let (band, source) = (bundle.band.key(), bundle.source_id);
                move || format!("bundle-{band}-{source}")
            })
            .flex_none()
            .w(px(self.tile_width))
            .min_h(px(self.tile_width * 0.75))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .p_4()
            .rounded_xl()
            .border_2()
            .border_dashed()
            .border_color(if chosen { theme.primary } else { theme.border })
            .bg(color.opacity(0.06))
            .hover(|s| s.bg(color.opacity(0.12)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_bundle(key, cx)))
            .children(badge)
            .child(
                div()
                    .text_size(px(30.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(color)
                    .child(format!("+{}", bundle.rows.len())),
            )
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(theme.foreground)
                    .child(tn!(
                        "bundle.more",
                        bundle.rows.len(),
                        source = bundle.source
                    )),
            )
            .when(bundle.urgent > 0, |d| {
                d.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.danger)
                        .child(t!("bundle.urgent", n = bundle.urgent)),
                )
            })
            .child(
                div()
                    .mt_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if bundle.open {
                        t!("bundle.hide")
                    } else {
                        t!("bundle.show")
                    }),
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

    /// One line of the virtual list.
    pub(crate) fn render_item(&self, line: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.items.get(line) {
            Some(Item::Entry(ix)) => match self.entries.get(*ix) {
                Some(e @ Entry::Header { .. }) => self.band_header(e, cx),
                Some(Entry::Article { row, .. }) if self.view_mode == StartView::Wall => {
                    self.tile(*row, cx)
                }
                Some(Entry::Article { row, .. }) => self.card(*row, cx),
                Some(Entry::Bundle(b)) => self.bundle_line(b, cx),
                None => div().into_any_element(),
            },
            Some(Item::Tiles(ixs)) => {
                let tiles: Vec<AnyElement> = ixs
                    .iter()
                    .map(|ix| match &self.entries[*ix] {
                        Entry::Article { row, .. } => self.tile(*row, cx),
                        Entry::Bundle(b) => self.bundle_tile(b, cx),
                        Entry::Header { .. } => div().into_any_element(),
                    })
                    .collect();
                div()
                    .flex()
                    .items_stretch()
                    .gap(px(GAP))
                    .px(px(PAD))
                    .pb(px(GAP))
                    .children(tiles)
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    // ---- Views --------------------------------------------------------------

    /// The list (cards or tiles) with its scroll state.
    pub(crate) fn render_entries(&self, cx: &mut Context<Self>) -> AnyElement {
        list(
            self.list_state.clone(),
            cx.processor(|this, ix: usize, _, cx| this.render_item(ix, cx)),
        )
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    /// The focus: one article big, its neighbors at the edges, ← →.
    pub(crate) fn render_focus(&self, cx: &mut Context<Self>) -> AnyElement {
        let cards = self.focus_cards();
        let at = self
            .cursor_entry()
            .and_then(|e| cards.iter().position(|c| *c == e));
        let theme = cx.theme();
        let Some(at) = at else {
            return div()
                .flex_1()
                .min_w_0()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_color(theme.muted_foreground)
                .child(Icon::new(Lucide::Sparkles).large())
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(t!("start.done")),
                )
                .child(div().text_sm().child(t!("start.done_hint")))
                .into_any_element();
        };
        let entry = cards[at];
        // The band: its cards decide the progress.
        let band = match &self.entries[entry] {
            Entry::Article { band, .. } => *band,
            Entry::Bundle(b) => b.band,
            Entry::Header { band, .. } => *band,
        };
        let in_band: Vec<usize> = cards
            .iter()
            .copied()
            .filter(|&e| match &self.entries[e] {
                Entry::Article { band: b, .. } => *b == band,
                Entry::Bundle(b) => b.band == band,
                _ => false,
            })
            .collect();
        let pos = in_band.iter().position(|e| *e == entry).unwrap_or(0);
        let progress = focus_progress(band, pos, in_band.len(), self.focus_width, cx);
        let neighbor = |e: Option<&usize>| -> Option<AnyElement> {
            let e = *e?;
            match &self.entries[e] {
                Entry::Article { row, .. } => {
                    let row = self.articles.get(*row)?;
                    let color =
                        crate::theme::category_color(self.category_position(row.category_id), cx);
                    Some(self.picture(row, color, false, cx))
                }
                _ => None,
            }
        };
        let prev = neighbor(at.checked_sub(1).and_then(|p| cards.get(p)));
        let next = neighbor(cards.get(at + 1));
        let card = match &self.entries[entry] {
            Entry::Article { row, .. } => self.focus_card(*row, cx),
            Entry::Bundle(b) => self.bundle_tile(b, cx),
            Entry::Header { .. } => div().into_any_element(),
        };
        let background = match &self.entries[entry] {
            Entry::Article { row, .. } => self.articles.get(*row).and_then(|r| {
                (r.image_state == ImageState::Ok)
                    .then_some(r.image_url.as_ref())
                    .flatten()
                    .map(|url| {
                        img(self.images.small(url))
                            .absolute()
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    })
            }),
            _ => None,
        };
        let theme = cx.theme();
        let side = |el: Option<AnyElement>, left: bool| {
            div()
                .absolute()
                .top(relative(0.5))
                .mt(px(-150.))
                .h(px(300.))
                .w(px(120.))
                .when(left, |d| d.left(px(-40.)))
                .when(!left, |d| d.right(px(-40.)))
                .rounded_2xl()
                .overflow_hidden()
                .opacity(0.35)
                .children(el)
        };
        let arrow = |id: &'static str, icon: IconName, delta: isize, tip: &'static str| {
            div().debug_selector(move || id.into()).child(
                Button::new(id)
                    .ghost()
                    .icon(icon)
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, _, cx| this.step(delta, cx))),
            )
        };
        div()
            .debug_selector(|| "focus".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(theme.background)
            .children(background)
            // The picture as a veil: only its colors shine through.
            .child(
                div()
                    .absolute()
                    .size_full()
                    .bg(theme.background.opacity(0.86)),
            )
            .child(side(prev, true))
            .child(side(next, false))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px_16()
                    .pt_4()
                    .pb_6()
                    .gap_4()
                    .child(progress)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_4()
                            .child(arrow(
                                "focus-prev",
                                IconName::ChevronLeft,
                                -1,
                                t!("start.prev"),
                            ))
                            .child(div().flex_none().w(px(self.focus_width)).child(card))
                            .child(arrow(
                                "focus-next",
                                IconName::ChevronRight,
                                1,
                                t!("start.next"),
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The big card of the focus.
    fn focus_card(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.articles.get(ix) else {
            return div().into_any_element();
        };
        let color = crate::theme::category_color(self.category_position(row.category_id), cx);
        let kind = kind_of(row, color, cx);
        let picture = self.picture(row, color, true, cx);
        let meta = self.meta_line(row, color, cx);
        let sentence = row.gist.clone().unwrap_or_else(|| row.teaser.clone());
        let source_id = row.source_id;
        let ask = (!self.reader_open).then(|| self.render_ask(cx));
        let theme = cx.theme();
        div()
            .id(("focus-card", row.id as u64))
            .debug_selector(move || format!("focus-card-{ix}"))
            .w_full()
            .flex()
            .flex_col()
            .rounded_2xl()
            .overflow_hidden()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(self.focus_width * 9. / 16.))
                    .overflow_hidden()
                    .child(picture)
                    .child(
                        div()
                            .absolute()
                            .top_3()
                            .left_3()
                            .child(kind_pill(&kind, true, cx).h(px(26.)).px_3()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_6()
                    .pt_5()
                    .pb_6()
                    .child(
                        div()
                            .debug_selector(|| "focus-title".into())
                            .text_size(px(24.))
                            .line_height(relative(1.25))
                            .font_weight(FontWeight::BOLD)
                            .line_clamp(3)
                            .text_color(theme.foreground)
                            .child(row.title.clone()),
                    )
                    .when(!sentence.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(16.))
                                .line_height(relative(1.5))
                                .line_clamp(3)
                                .text_color(theme.foreground.opacity(0.8))
                                .child(sentence),
                        )
                    })
                    .child(meta)
                    .child(
                        div()
                            .mt_1()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div().debug_selector(|| "read-full".into()).child(
                                    Button::new("read-full")
                                        .primary()
                                        .small()
                                        .icon(Icon::new(Lucide::BookOpen))
                                        .label(t!("start.read_full"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reader_open = true;
                                            cx.notify();
                                        })),
                                ),
                            )
                            .children(ask),
                    ),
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

    /// The reader beside the wall or the focus, with a close button.
    pub(crate) fn render_reader_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let reader = self.render_reader(cx);
        let theme = cx.theme();
        div()
            .relative()
            .flex_none()
            .w(px(READER_PANEL))
            .h_full()
            .flex()
            .border_l_1()
            .border_color(theme.border)
            .child(reader)
            .child(
                div()
                    .absolute()
                    .top_3()
                    .right_3()
                    .debug_selector(|| "close-reader".into())
                    .child(
                        Button::new("close-reader")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip(t!("start.close_reader"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Wand · Liste · Fokus, as three symbols.
    pub(crate) fn render_view_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let views = StartView::ALL.into_iter().map(|view| {
            let active = view == self.view_mode;
            let icon = match view {
                StartView::Wall => Lucide::LayoutGrid,
                StartView::List => Lucide::List,
                StartView::Focus => Lucide::GalleryHorizontalEnd,
            };
            div()
                .debug_selector(move || format!("view-{}", view.key()))
                .child(
                    Button::new(SharedString::from(format!("view-{}", view.key())))
                        .ghost()
                        .small()
                        .when(active, |b| b.selected(true))
                        .icon(Icon::new(icon))
                        .tooltip(view.label())
                        .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx))),
                )
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_lg()
            .bg(theme.secondary)
            .children(views)
            .into_any_element()
    }

    /// The slim rail: sidebar in, the main filters, add, refresh, settings.
    pub(crate) fn render_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = |id: &'static str,
                      icon: Icon,
                      tip: String,
                      active: bool,
                      on: RailAction,
                      cx: &mut Context<Self>| {
            div().debug_selector(move || id.into()).child(
                Button::new(id)
                    .ghost()
                    .when(active, |b| b.selected(true))
                    .icon(icon)
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx))),
            )
        };
        let theme = cx.theme();
        let (danger, warning, muted) = (theme.danger, theme.warning, theme.muted_foreground);
        let (alarm, _) = (
            self.ai_status_text().1 || !self.sync.problems.is_empty(),
            (),
        );
        let filter = self.filter;
        let mut top: Vec<AnyElement> = vec![
            button(
                "show-sidebar",
                Icon::new(Lucide::PanelLeftOpen),
                t!("start.sidebar_show").into(),
                false,
                Box::new(|this, _, cx| this.toggle_sidebar(cx)),
                cx,
            )
            .into_any_element(),
            div().h(px(10.)).into_any_element(),
            button(
                "nav-all",
                Icon::new(IconName::Inbox),
                t!("nav.all").into(),
                filter == Filter::All,
                Box::new(|this, _, cx| this.select_filter(Filter::All, cx)),
                cx,
            )
            .into_any_element(),
            button(
                "nav-mine",
                Icon::new(Lucide::Flame).text_color(danger),
                t!("nav.mine").into(),
                filter == Filter::Mine,
                Box::new(|this, _, cx| this.select_filter(Filter::Mine, cx)),
                cx,
            )
            .into_any_element(),
        ];
        if self.has_news() {
            top.push(
                button(
                    "nav-important",
                    Icon::new(Lucide::Star).text_color(warning),
                    t!("nav.important").into(),
                    filter == Filter::Important,
                    Box::new(|this, _, cx| this.select_filter(Filter::Important, cx)),
                    cx,
                )
                .into_any_element(),
            );
        }
        let bottom: Vec<AnyElement> = vec![
            button(
                "add-source",
                Icon::new(Lucide::Plus),
                t!("nav.add_source", key = crate::shortcut("n")),
                false,
                Box::new(|this, window, cx| this.open_add_source(window, cx)),
                cx,
            )
            .into_any_element(),
            button(
                "open-manage",
                Icon::new(Lucide::Rss),
                t!("nav.manage_sources").into(),
                false,
                Box::new(|this, window, cx| this.open_manage(false, window, cx)),
                cx,
            )
            .into_any_element(),
            div()
                .debug_selector(|| "refresh".into())
                .child(
                    Button::new("refresh")
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .loading(self.refreshing)
                        .tooltip(t!("nav.refresh", key = crate::shortcut("r")))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                )
                .into_any_element(),
            button(
                "open-settings",
                Icon::new(Lucide::Settings).when(alarm, |i| i.text_color(warning)),
                if alarm {
                    self.ai_status_text().0.to_string()
                } else {
                    t!("nav.settings", key = crate::shortcut(","))
                },
                false,
                Box::new(|this, window, cx| this.open_settings(window, cx)),
                cx,
            )
            .into_any_element(),
        ];
        let theme = cx.theme();
        div()
            .debug_selector(|| "rail".into())
            .w(px(RAIL))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .py_2()
            .gap_1()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .text_color(muted)
            .children(top)
            .child(div().flex_1())
            .children(bottom)
            .into_any_element()
    }
}

/// The cover of a tile without picture (see [`Brisa::source_cover`]).
struct Cover {
    icon: Option<std::path::PathBuf>,
    initials: String,
    name: SharedString,
    color: Hsla,
    from: Hsla,
    to: Hsla,
    name_color: Hsla,
    edge: Hsla,
}

impl Cover {
    fn element(&self) -> AnyElement {
        const ICON: f32 = 40.;
        let (initials, color) = (self.initials.clone(), self.color);
        let initials = move || crate::view::initials_badge(&initials, color, ICON);
        let icon = match &self.icon {
            Some(path) => img(path.clone())
                .flex_none()
                .size(px(ICON))
                .rounded(px(4.))
                .object_fit(ObjectFit::Contain)
                .with_fallback(initials)
                .into_any_element(),
            None => initials(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(linear_gradient(
                160.,
                linear_color_stop(self.from, 0.),
                linear_color_stop(self.to, 1.),
            ))
            .child(
                div()
                    .size(px(64.))
                    .rounded_xl()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui_kit::white().opacity(0.94))
                    .border_1()
                    .border_color(self.edge.opacity(0.6))
                    .shadow_md()
                    .child(icon),
            )
            .child(
                div()
                    .max_w(px(220.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(self.name_color)
                    .child(self.name.clone()),
            )
            .into_any_element()
    }
}

/// The topic picture filling its frame.
fn topic_fill(topic: brisa_core::topic::Topic, color: Hsla) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.16))
        .child(Icon::new(topic_icon(topic)).size(px(36.)).text_color(color))
        .into_any_element()
}

/// The row has an image to show.
fn row_image(row: &ArticleRow) -> bool {
    row.image_state == ImageState::Ok && row.image_url.is_some()
}

/// Rating dots before the kind (kept for the tests of 0.3–0.8).
fn super_marks(ix: usize, row: &ArticleRow, cx: &App) -> Option<AnyElement> {
    let rating = row.rating?;
    let color = crate::view::rating_color(Some(rating), cx);
    Some(
        div()
            .debug_selector(move || format!("rating-{ix}-{}", rating.key()))
            .flex_none()
            .size(px(8.))
            .rounded_full()
            .when(rating.concerns_me(), |d| d.bg(color))
            .when(!rating.concerns_me(), |d| {
                d.border_1().border_color(color.opacity(0.7))
            })
            .into_any_element(),
    )
}

/// Story bars on top of the focus: one per card of the band (many: one
/// bar filled in part), with the band's name and the position.
fn focus_progress(band: Band, pos: usize, total: usize, width: f32, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let color = band_color(band, cx);
    let bars: Vec<AnyElement> = if total <= 24 {
        (0..total)
            .map(|i| {
                div()
                    .flex_1()
                    .h(px(4.))
                    .rounded_full()
                    .bg(if i <= pos {
                        color
                    } else {
                        theme.muted_foreground.opacity(0.25)
                    })
                    .into_any_element()
            })
            .collect()
    } else {
        let done = (pos + 1) as f32 / total as f32;
        vec![
            div()
                .flex_1()
                .h(px(4.))
                .rounded_full()
                .bg(theme.muted_foreground.opacity(0.25))
                .child(div().h_full().w(relative(done)).rounded_full().bg(color))
                .into_any_element(),
        ]
    };
    div()
        .debug_selector(|| "focus-progress".into())
        .w(px(width))
        .flex()
        .flex_col()
        .gap_2()
        .child(div().flex().gap_1().children(bars))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(div().size(px(7.)).rounded_full().bg(color))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(band.label()),
                )
                .child(t!("start.position", n = pos + 1, total = total)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Item, columns_for, items_for};
    use brisa_core::settings::StartView;
    use brisa_core::start::{Band, Entry};

    #[test]
    fn wand_zeilen_und_spalten() {
        let header = |band| Entry::Header {
            band,
            articles: 1,
            unread: 1,
            open: true,
        };
        let article = |row| Entry::Article {
            row,
            band: Band::Rest,
        };
        let entries = vec![
            header(Band::Fresh),
            article(0),
            header(Band::Rest),
            article(1),
            article(2),
            article(3),
            article(4),
        ];
        assert_eq!(
            items_for(&entries, StartView::Wall, 3),
            [
                Item::Entry(0),
                Item::Tiles(vec![1]),
                Item::Entry(2),
                Item::Tiles(vec![3, 4, 5]),
                Item::Tiles(vec![6]),
            ]
        );
        assert_eq!(items_for(&entries, StartView::List, 3).len(), 7);
        assert_eq!(columns_for(1000.), 3);
        assert_eq!(columns_for(100.), 1);
    }
}
