//! Sources and categories: „Quelle hinzufügen“ (check the address, find
//! the feed, choose name and category), „Quellen verwalten“ (rename, move,
//! interval, order, delete) and OPML import and export.
//!
//! „Quellen verwalten“ acts at once, without „Speichern“ at the end: each
//! change goes to the database and the window reloads. Deleting asks first
//! and takes the articles with their AI results and images along.

use crate::icons::Ph;
use brisa_core::db::{Db, Filter};
use brisa_core::discover::{self, Found};
use brisa_core::opml;
use brisa_core::settings::Settings;
use brisa_core::sources::Priority;
use brisa_core::{t, tn};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::view::Brisa;

/// The intervals to choose per source: minutes, `None` the default.
pub const INTERVALS: [Option<i64>; 5] = [None, Some(5), Some(30), Some(60), Some(360)];

/// „5 min“, „1 Std.“.
fn duration_label(minutes: i64) -> String {
    if minutes > 0 && minutes % 60 == 0 {
        t!("manage.hours", n = minutes / 60)
    } else {
        t!("manage.minutes", n = minutes)
    }
}

/// A button of [`INTERVALS`].
fn interval_choice(minutes: Option<i64>) -> String {
    match minutes {
        None => t!("manage.standard").to_string(),
        Some(m) => duration_label(m),
    }
}

/// „alle 5 min“ for a source with its own interval.
fn interval_label(minutes: i64) -> String {
    t!("manage.every", interval = duration_label(minutes))
}

fn db_error(e: brisa_core::db::DbError) -> String {
    t!("error.database", error = e)
}

// ---- Data -------------------------------------------------------------------

impl Brisa {
    fn db_mut(&mut self) -> Result<&mut Db, String> {
        self.db
            .as_mut()
            .ok_or_else(|| t!("manage.no_db").to_string())
    }

    /// Changes the settings and saves them.
    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.settings.clone();
        change(&mut settings);
        brisa_core::settings::save(&self.settings_path, &settings)?;
        self.settings = settings;
        // Into the sync folder with the next sync (`sources_changed`).
        self.sync.changed(crate::sync::Doc::Settings);
        Ok(())
    }

    /// After a change to sources or categories: the open article, the
    /// filter and the list follow.
    pub(crate) fn sources_changed(&mut self, cx: &mut Context<Self>) {
        if let (Some(db), Some(current)) = (&self.db, &self.current) {
            self.current = db.article(current.id).ok().flatten();
        }
        self.reload();
        let gone = match self.filter {
            Filter::Category(id) => !self.categories.iter().any(|c| c.id == id),
            Filter::Source(id) => !self.sources.iter().any(|s| s.id == id),
            _ => false,
        };
        let categories = &self.categories;
        self.open_folds
            .retain(|id| categories.iter().any(|c| c.id == *id));
        if gone {
            self.filter = Filter::All;
            self.reload();
        }
        self.update_ai_status();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    /// Images no article needs any more go (in the background).
    fn prune_images(&self, cx: &mut Context<Self>) {
        let path = self.db_path.clone();
        let cache = self.images.clone();
        cx.background_executor()
            .spawn(async move {
                if let Ok(urls) =
                    Db::open(&path).and_then(|db| db.cached_image_urls().map_err(|e| e.to_string()))
                {
                    cache.prune(&urls);
                }
            })
            .detach();
    }

    pub(crate) fn add_category(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        let id = self.db_mut()?.add_category(name)?;
        self.sources_changed(cx);
        Ok(id)
    }

    /// Renames a category; its settings (style, „Worauf achten“, „Nur
    /// Betroffenes zeigen“) go along under the new name.
    pub(crate) fn rename_category(
        &mut self,
        id: i64,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let new = brisa_core::db::clean_name(name)?;
        let old = self.db_mut()?.rename_category(id, &new)?;
        if old != new {
            self.change_settings(|s| {
                s.ai.rename_category(&old, &new);
                s.mix.rename(&old, &new);
            })?;
        }
        self.sources_changed(cx);
        Ok(())
    }

    pub(crate) fn move_category(&mut self, id: i64, up: bool, cx: &mut Context<Self>) {
        let moved = self
            .db_mut()
            .and_then(|db| db.move_category(id, up).map_err(db_error));
        if let Err(e) = moved {
            self.status = e.into();
        }
        self.sources_changed(cx);
    }

    /// Deletes a category with its sources and articles.
    pub(crate) fn delete_category(
        &mut self,
        id: i64,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let name = self.db_mut()?.delete_category(id).map_err(db_error)?;
        if let Some(name) = name {
            self.change_settings(|s| s.ai.remove_category(&name))?;
            self.status = t!("manage.category_deleted", name = name).into();
        }
        self.sources_changed(cx);
        self.prune_images(cx);
        Ok(())
    }

    /// Name, category and interval of a source.
    pub(crate) fn update_source(
        &mut self,
        id: i64,
        name: &str,
        category_id: i64,
        interval: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let before = self.sources.iter().find(|s| s.id == id).cloned();
        let db = self.db_mut()?;
        db.rename_source(id, name)?;
        if before
            .as_ref()
            .is_some_and(|s| s.category_id != category_id)
        {
            db.move_source(id, category_id).map_err(db_error)?;
        }
        db.set_source_interval(id, interval).map_err(db_error)?;
        self.sources_changed(cx);
        Ok(())
    }

    /// Deletes a source with its articles.
    pub(crate) fn delete_source(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        let title = self
            .sources
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.title.clone())
            .unwrap_or_default();
        if self.db_mut()?.delete_source(id).map_err(db_error)? {
            self.status = t!("manage.source_deleted", title = title).into();
        }
        self.sources_changed(cx);
        self.prune_images(cx);
        Ok(())
    }

    /// „Hinzufügen“: the found source with its entries, then the list shows
    /// it and the AI and the images start.
    /// The read OPML file: new sources in, known ones skipped.
    pub(crate) fn finish_import(
        &mut self,
        folders: Result<Vec<opml::Folder>, String>,
        cx: &mut Context<Self>,
    ) -> Result<(usize, usize), String> {
        let result = folders.and_then(|f| self.db_mut()?.import(&f));
        self.status = match &result {
            Ok((new, known)) => t!("manage.imported", new = new, known = known),
            Err(e) => t!("manage.opml_error", error = e),
        }
        .into();
        self.sources_changed(cx);
        if matches!(result, Ok((new, _)) if new > 0) {
            // The new ones were never fetched: they are due.
            self.refresh_due(cx);
        }
        result
    }

    /// „OPML importieren“: a file from the system's file dialog.
    pub(crate) fn import_opml(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("manage.import").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let folders = cx
                .background_executor()
                .spawn(async move { opml::read_file(&path) })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_import(folders, cx));
        })
        .detach();
    }

    /// The sources as OPML text, by category.
    pub(crate) fn opml_text(&self) -> Result<String, String> {
        let db = self.db.as_ref().ok_or(t!("manage.no_db"))?;
        Ok(opml::write(&opml::from_db(db).map_err(db_error)?))
    }

    /// „OPML exportieren“: where to, from the system's file dialog.
    pub(crate) fn export_opml(&mut self, cx: &mut Context<Self>) {
        let text = match self.opml_text() {
            Ok(t) => t,
            Err(e) => {
                self.status = e.into();
                cx.notify();
                return;
            }
        };
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&home, Some(t!("manage.export_file")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, text);
            let _ = this.update(cx, |this, cx| {
                this.status = match written {
                    Ok(()) => t!(
                        "manage.exported",
                        file = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    ),
                    Err(e) => t!("manage.not_exported", error = e),
                }
                .into();
                cx.notify();
            });
        })
        .detach();
    }

    /// The category a new source goes to: the one looked at, else the first.
    pub(crate) fn default_category(&self) -> Option<i64> {
        match self.filter {
            Filter::Category(id) => Some(id),
            Filter::Source(id) => self
                .sources
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.category_id),
            _ => None,
        }
        .or_else(|| self.categories.first().map(|c| c.id))
    }
}

// ---- „Quelle hinzufügen“ ----------------------------------------------------

/// Where the search of the typed address stands.
enum Probe {
    Idle,
    Checking,
    Found(Box<discover::Site>),
    Failed(String),
}

/// One found feed in the sheet: ticked, its category, already a source.
#[derive(Clone)]
struct Choice {
    on: bool,
    category: Option<i64>,
    known: bool,
}

/// What „Quellen verwalten“ shows per source besides its state.
#[derive(Default)]
struct SourceStats {
    /// Articles of the last 7 days.
    per_week: std::collections::HashMap<i64, usize>,
    /// Sources that give only titles (`Db::title_only_sources`).
    title_only: std::collections::HashSet<i64>,
}

/// Entries per day from which a feed counts as a flood („viel“).
const FLOOD_PER_DAY: f64 = 40.0;

pub struct AddSourceView {
    brisa: WeakEntity<Brisa>,
    pub(crate) address: Entity<InputState>,
    choices: Vec<Choice>,
    probe: Probe,
    error: Option<SharedString>,
    _task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Brisa {
    pub(crate) fn open_add_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_add_source_with(None, window, cx);
    }

    /// „Quelle hinzufügen“; with `address`: typed in and searched.
    pub(crate) fn open_add_source_with(
        &mut self,
        address: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity().downgrade();
        let view = cx.new(|cx| AddSourceView::new(brisa, window, cx));
        if let Some(address) = address {
            let address = address.to_string();
            let view = view.clone();
            // After this update: the search reads Brisa.
            window.defer(cx, move |window, cx| {
                view.update(cx, |v, cx| {
                    v.address
                        .update(cx, |a, cx| a.set_value(address, window, cx));
                    v.check(window, cx);
                })
            });
        }
        let focus = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if focus.replace(false) {
                let address = view.read(cx).address.clone();
                address.update(cx, |s, cx| s.focus(window, cx));
            }
            let add = view.clone();
            let chosen = view.read(cx).chosen();
            let label = if chosen > 1 {
                t!("manage.add_n", n = chosen).to_string()
            } else {
                t!("manage.add").to_string()
            };
            dialog
                .w(px(600.))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Ph::Rss).size(px(18.)))
                        .child(t!("manage.add_source")),
                )
                .child(view.clone())
                .on_ok(move |_, window, cx| add.update(cx, |v, cx| v.confirm(window, cx)))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.ghost().label(t!("manage.cancel"))))
                        .child(
                            DialogAction::new().child(
                                div()
                                    .debug_selector(|| "add-source-ok".into())
                                    .child(Button::new("add-source-ok").primary().label(label)),
                            ),
                        ),
                )
        });
    }

    /// Adds the chosen feeds; the window then shows the new source (one)
    /// or its category (several).
    pub(crate) fn add_found_sources(
        &mut self,
        feeds: &[(i64, &Found)],
        cx: &mut Context<Self>,
    ) -> Result<usize, String> {
        let now = brisa_core::now();
        let rules = self.settings.feeds.rules(now);
        let mut ids = Vec::new();
        let mut articles = 0;
        let mut failed = None;
        for (category_id, found) in feeds {
            match discover::add(
                self.db_mut()?,
                *category_id,
                &found.title,
                found,
                rules,
                now,
            ) {
                Ok((id, added)) => {
                    ids.push((id, *category_id));
                    articles += added;
                }
                Err(e) => failed = Some(e),
            }
        }
        if ids.is_empty() {
            return Err(failed.unwrap_or_default());
        }
        match ids.as_slice() {
            [(id, _)] => {
                let title = feeds
                    .first()
                    .map(|(_, f)| f.title.clone())
                    .unwrap_or_default();
                self.status = tn!("manage.source_added", articles, title = title).into();
                self.filter = Filter::Source(*id);
            }
            [(_, category), rest @ ..] => {
                self.status = t!("manage.sources_added", n = ids.len(), articles = articles).into();
                if rest.iter().all(|(_, c)| c == category) {
                    self.filter = Filter::Category(*category);
                }
            }
            [] => {}
        }
        self.sources_changed(cx);
        self.load_images(cx);
        self.run_ai(cx);
        Ok(ids.len())
    }

    /// Cmd/Ctrl+V outside a text field: an address from the clipboard opens
    /// „Quelle hinzufügen“ and searches it.
    pub(crate) fn on_paste_address(
        &mut self,
        _: &crate::PasteAddress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default();
        match pasted_address(&text) {
            Some(address) => self.open_add_source_with(Some(&address), window, cx),
            None => self.open_add_source(window, cx),
        }
    }

    /// A file dropped on the window: an OPML file is imported.
    pub(crate) fn on_drop_files(
        &mut self,
        paths: &ExternalPaths,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = paths.paths().iter().find(|p| is_opml(p)).cloned() else {
            self.status = t!("manage.drop_opml_only").into();
            cx.notify();
            return;
        };
        cx.spawn(async move |this, cx| {
            let folders = cx
                .background_executor()
                .spawn(async move { opml::read_file(&path) })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_import(folders, cx));
        })
        .detach();
    }
}

/// The clipboard text as an address: one line, no spaces, a dot or a
/// scheme. Else `None` (a sentence, nothing).
pub(crate) fn pasted_address(text: &str) -> Option<String> {
    let text = text.trim();
    let one_word = !text.is_empty() && text.len() <= 2000 && !text.contains(char::is_whitespace);
    (one_word && (text.contains('.') || text.contains("://"))).then(|| text.to_string())
}

/// An OPML file by its name (`.opml`, also `.xml` as some readers save it).
fn is_opml(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("opml") || e.eq_ignore_ascii_case("xml"))
}

impl AddSourceView {
    fn new(brisa: WeakEntity<Brisa>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(t!("manage.address")));
        let subscriptions = vec![cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                // Another address: search again.
                InputEvent::Change => {
                    if !matches!(this.probe, Probe::Idle | Probe::Checking) {
                        this.probe = Probe::Idle;
                        this.choices.clear();
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm(window, cx);
                }
                _ => {}
            },
        )];
        Self {
            brisa,
            address,
            choices: Vec::new(),
            probe: Probe::Idle,
            error: None,
            _task: None,
            _subscriptions: subscriptions,
        }
    }

    /// How many feeds are ticked.
    fn chosen(&self) -> usize {
        self.choices.iter().filter(|c| c.on && !c.known).count()
    }

    /// Searches the typed address in the background.
    pub(crate) fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.address.read(cx).value().trim().to_string();
        if input.is_empty() {
            self.probe = Probe::Failed(t!("manage.enter_address").into());
            cx.notify();
            return;
        }
        let Ok(fetch) = self.brisa.read_with(cx, |b, _| b.fetch.clone()) else {
            return;
        };
        self.probe = Probe::Checking;
        self.choices.clear();
        self.error = None;
        cx.notify();
        let job = cx
            .background_executor()
            .spawn(async move { discover::discover(&input, &*fetch, brisa_core::now()) });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| this.checked(result, cx));
        }));
    }

    fn checked(&mut self, result: Result<discover::Site, String>, cx: &mut Context<Self>) {
        self.probe = match result {
            Ok(site) => {
                let address = site.address.clone();
                let (categories, fallback, known, same_site) = self
                    .brisa
                    .read_with(cx, |b, _| {
                        let categories: Vec<(i64, String)> = b
                            .categories
                            .iter()
                            .map(|c| (c.id, c.name.clone()))
                            .collect();
                        let known: Vec<String> =
                            b.sources.iter().map(|s| same_feed(&s.url)).collect();
                        // A source of this site already there: its category.
                        let same_site = b
                            .sources
                            .iter()
                            .find(|s| discover::same_site(&s.url, &address))
                            .map(|s| s.category_id);
                        (categories, b.default_category(), known, same_site)
                    })
                    .unwrap_or_default();
                self.choices = site
                    .feeds
                    .iter()
                    .map(|found| Choice {
                        on: false,
                        category: discover::suggest_category(
                            found,
                            &categories,
                            same_site,
                            fallback,
                        ),
                        known: known.contains(&same_feed(&found.url)),
                    })
                    .collect();
                if let Some(ix) = preselect(&site.feeds, &self.choices) {
                    self.choices[ix].on = true;
                }
                Probe::Found(Box::new(site))
            }
            Err(e) => Probe::Failed(e),
        };
        cx.notify();
    }

    /// Enter or „Hinzufügen“: searches first, adds the ticked feeds once
    /// found; `true` closes.
    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Probe::Found(site) = &self.probe else {
            if !matches!(self.probe, Probe::Checking) {
                self.check(window, cx);
            }
            return false;
        };
        let mut chosen = Vec::new();
        for (found, choice) in site.feeds.iter().zip(&self.choices) {
            if !choice.on || choice.known {
                continue;
            }
            let Some(category) = choice.category else {
                self.error = Some(t!("manage.category_first").into());
                cx.notify();
                return false;
            };
            chosen.push((category, found.clone()));
        }
        if chosen.is_empty() {
            self.error = Some(t!("manage.choose_feed").into());
            cx.notify();
            return false;
        }
        let feeds: Vec<(i64, &Found)> = chosen.iter().map(|(c, f)| (*c, f)).collect();
        let added = self
            .brisa
            .update(cx, |b, cx| b.add_found_sources(&feeds, cx));
        match added {
            Ok(Ok(_)) | Err(_) => true,
            Ok(Err(e)) => {
                self.error = Some(e.into());
                cx.notify();
                false
            }
        }
    }

    fn toggle(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(choice) = self.choices.get_mut(ix).filter(|c| !c.known) {
            choice.on = !choice.on;
            self.error = None;
            cx.notify();
        }
    }

    fn set_category(&mut self, ix: usize, category: i64, cx: &mut Context<Self>) {
        if let Some(choice) = self.choices.get_mut(ix) {
            choice.category = Some(category);
            choice.on = !choice.known;
            cx.notify();
        }
    }
}

/// The feed ticked for the user: the best news feed of the site, never a
/// side feed (videos, galleries, downloads, top lists, only titles), a
/// flood only when there is nothing else – and nothing when a feed of the
/// site is already a source (the user ticks what is missing). A feed they
/// typed themselves is ticked as long as it is new.
fn preselect(feeds: &[Found], choices: &[Choice]) -> Option<usize> {
    if choices.iter().any(|c| c.known) {
        return None;
    }
    if let [found] = feeds
        && found.origin == discover::Origin::Typed
    {
        return Some(0);
    }
    let pick = |flood: bool| {
        feeds.iter().position(|f| {
            discover::side(f).is_none() && flood == f.per_day.is_some_and(|d| d >= FLOOD_PER_DAY)
        })
    };
    pick(false).or_else(|| pick(true))
}

/// A feed address without scheme, `www.` and closing slash: `http://x/feed/`
/// and `https://www.x/feed` are the same source.
fn same_feed(url: &str) -> String {
    let url = url.trim();
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    url.strip_prefix("www.")
        .unwrap_or(url)
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// „≈ 3 pro Tag“, „1 pro Woche“, „ruhig“.
fn rate_label(per_day: Option<f64>) -> String {
    match per_day {
        Some(d) if d >= 1.0 => t!("manage.per_day", n = d.round() as i64).to_string(),
        Some(d) if d * 7.0 >= 1.0 => {
            t!("manage.per_week", n = (d * 7.0).round() as i64).to_string()
        }
        Some(_) => t!("manage.rare").to_string(),
        None => String::new(),
    }
}

impl Render for AddSourceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let categories: Vec<(i64, String)> = self
            .brisa
            .read_with(cx, |b, _| {
                b.categories
                    .iter()
                    .map(|c| (c.id, c.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let checking = matches!(self.probe, Probe::Checking);
        let address_row = div()
            .flex()
            .gap_2()
            .child(div().flex_1().child(Input::new(&self.address)))
            .child(
                div().debug_selector(|| "add-source-check".into()).child(
                    Button::new("add-source-check")
                        .icon(Ph::MagnifyingGlass)
                        .label(t!("manage.search"))
                        .loading(checking)
                        .on_click(cx.listener(|this, _, window, cx| this.check(window, cx))),
                ),
            );
        let note = |icon: Ph, color: Hsla, text: SharedString, selector: &'static str| {
            div()
                .debug_selector(move || selector.into())
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(color.opacity(0.10))
                .text_color(color)
                .text_xs()
                .child(div().flex_none().child(Icon::new(icon).size(px(14.))))
                .child(div().flex_1().min_w_0().child(text))
                .into_any_element()
        };
        let result = match &self.probe {
            Probe::Idle => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(t!("manage.search_hint"))
                .into_any_element(),
            Probe::Checking => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(t!("manage.searching"))
                .into_any_element(),
            Probe::Failed(e) => note(
                Ph::WarningCircle,
                theme.danger,
                e.clone().into(),
                "add-source-failed",
            ),
            Probe::Found(site) => {
                let rows =
                    site.feeds.iter().zip(&self.choices).enumerate().map(
                        |(ix, (found, choice))| self.feed_row(ix, found, choice, &categories, cx),
                    );
                let login = site.login.iter().map(|name| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .text_color(theme.muted_foreground)
                        .child(div().flex_none().child(Icon::new(Ph::Key).size(px(14.))))
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .child(div().flex_none().text_xs().child(t!("manage.login_soon")))
                });
                div()
                    .debug_selector(|| "add-source-found".into())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_2()
                            .pb_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(site.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tn!("manage.feeds_found", site.feeds.len())),
                            ),
                    )
                    .child(
                        div()
                            .id("add-source-feeds")
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .max_h(px(360.))
                            .overflow_y_scroll()
                            .children(rows)
                            .children(login),
                    )
                    .into_any_element()
            }
        };
        div()
            .debug_selector(|| "add-source".into())
            .flex()
            .flex_col()
            .gap_3()
            .text_sm()
            .child(address_row)
            .children(self.github_offer(cx))
            .child(result)
            .when_some(self.error.clone(), |d, e| {
                d.child(note(Ph::WarningCircle, theme.danger, e, "add-source-error"))
            })
    }
}

impl AddSourceView {
    /// A GitHub project's address (stage 24): offers to follow its
    /// important versions instead of its feed.
    fn github_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = brisa_core::github::repo_of(&self.address.read(cx).value())?;
        let theme = cx.theme().clone();
        let followed = self.brisa.upgrade().is_some_and(|b| {
            b.read(cx)
                .github_follows()
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case(&name))
        });
        let action: AnyElement = if followed {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(t!("github.followed"))
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "add-source-github-follow".into())
                .child(
                    Button::new("add-source-github-follow")
                        .small()
                        .primary()
                        .icon(Icon::new(Ph::Bell))
                        .label(t!("github.follow_important"))
                        .on_click(cx.listener({
                            let name = name.clone();
                            move |this, _, window, cx| {
                                if let Some(brisa) = this.brisa.upgrade() {
                                    brisa.update(cx, |b, cx| {
                                        b.github_follow(
                                            &name,
                                            brisa_core::github::Level::Important,
                                            cx,
                                        );
                                        b.status = t!("github.now_following", repo = name).into();
                                    });
                                }
                                window.close_dialog(cx);
                            }
                        })),
                )
                .into_any_element()
        };
        Some(
            div()
                .debug_selector(|| "add-source-github".into())
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(Icon::new(Ph::GithubLogo).size(px(20.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t!("github.offer_hint")),
                        ),
                )
                .child(action)
                .into_any_element(),
        )
    }

    /// A found feed: tick, title and address, rate, category.
    fn feed_row(
        &self,
        ix: usize,
        found: &Found,
        choice: &Choice,
        categories: &[(i64, String)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let flood = found.per_day.is_some_and(|d| d >= FLOOD_PER_DAY);
        let side = discover::side(found);
        let rate = rate_label(found.per_day);
        let position = choice
            .category
            .and_then(|id| categories.iter().position(|(c, _)| *c == id));
        let category_name = position
            .map(|p| categories[p].1.clone())
            .unwrap_or_else(|| t!("manage.category").to_string());
        let color = crate::theme::category_color(position.unwrap_or(0), cx);
        let view = cx.entity().downgrade();
        let menu_categories = categories.to_vec();
        let current = choice.category;
        let host = found
            .url
            .split_once("://")
            .map_or(found.url.as_str(), |(_, rest)| rest)
            .trim_end_matches('/')
            .to_string();
        let check = if choice.known {
            Icon::new(Ph::Check)
                .size(px(16.))
                .text_color(theme.muted_foreground)
                .into_any_element()
        } else {
            div()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(if choice.on {
                    theme.primary
                } else {
                    theme.border
                })
                .when(choice.on, |d| {
                    d.bg(theme.primary).child(
                        Icon::new(Ph::Check)
                            .size(px(12.))
                            .text_color(theme.primary_foreground),
                    )
                })
                .into_any_element()
        };
        div()
            .id(SharedString::from(format!("add-source-feed-{ix}")))
            .debug_selector(move || format!("add-source-feed-{ix}"))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1p5()
            .rounded_md()
            .when(choice.on && !choice.known, |d| {
                d.bg(theme.accent.opacity(0.5))
            })
            .when(!choice.known, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme.accent))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(ix, cx)))
            })
            .child(div().flex_none().child(check))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .when(choice.known, |d| d.text_color(theme.muted_foreground))
                            .child(found.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(host),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(if flood {
                        theme.warning
                    } else {
                        theme.muted_foreground
                    })
                    .when(flood, |d| d.child(Icon::new(Ph::Warning).size(px(12.))))
                    .when_some(side.filter(|_| !choice.known), |d, side| {
                        d.child(
                            div()
                                .debug_selector(move || format!("add-source-side-{ix}"))
                                .px_1p5()
                                .rounded(px(4.))
                                .bg(theme.muted)
                                .child(side.label()),
                        )
                    })
                    .child(if choice.known {
                        t!("manage.already_there").to_string()
                    } else {
                        rate
                    }),
            )
            .when(!choice.known, |d| {
                d.child(
                    div()
                        .flex_none()
                        .debug_selector(move || format!("add-source-category-{ix}"))
                        .child(
                            Button::new(SharedString::from(format!("add-source-category-{ix}")))
                                .xsmall()
                                .outline()
                                .text_color(color)
                                .label(category_name)
                                .dropdown_caret(true)
                                .dropdown_menu(move |menu, _, _| {
                                    let mut menu = menu;
                                    for (id, name) in &menu_categories {
                                        let id = *id;
                                        let view = view.clone();
                                        let name = name.clone();
                                        menu = menu.item(
                                            PopupMenuItem::element(move |_, _| {
                                                div()
                                                    .debug_selector(move || {
                                                        format!("add-source-pick-{ix}-{id}")
                                                    })
                                                    .child(name.clone())
                                            })
                                            .checked(current == Some(id))
                                            .on_click(move |_, _, cx| {
                                                let _ = view
                                                    .update(cx, |v, cx| v.set_category(ix, id, cx));
                                            }),
                                        );
                                    }
                                    menu
                                }),
                        ),
                )
            })
            .into_any_element()
    }
}

// ---- „Quellen verwalten“ ----------------------------------------------------

/// What is being edited or asked in „Quellen verwalten“ (one at a time).
enum Edit {
    None,
    NewCategory(Entity<InputState>),
    Category {
        id: i64,
        name: Entity<InputState>,
    },
    DeleteCategory {
        id: i64,
        name: String,
        sources: usize,
        articles: usize,
    },
    Source {
        id: i64,
        name: Entity<InputState>,
        category: i64,
        interval: Option<i64>,
    },
    DeleteSource {
        id: i64,
        name: String,
        articles: usize,
    },
}

pub struct ManageView {
    brisa: WeakEntity<Brisa>,
    edit: Edit,
    /// A new text field: focused when it is drawn (in the dialog).
    focus_next: Option<Entity<InputState>>,
    error: Option<SharedString>,
    scroll: ScrollHandle,
    /// The category on the right; `None`: the first.
    selected: Option<i64>,
    /// „Adresse einfügen“: Enter opens „Quelle hinzufügen“ with it.
    address: Entity<InputState>,
    _edit_subscription: Option<Subscription>,
    _address_subscription: Subscription,
    _observe: Subscription,
}

impl Brisa {
    /// „Quellen verwalten“; `new_category`: with the field for a new
    /// category open.
    pub(crate) fn open_manage(
        &mut self,
        new_category: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity();
        let selected = self.default_category();
        let view = cx.new(|cx| {
            let mut view = ManageView::new(&brisa, selected, window, cx);
            if new_category {
                view.start_new_category(window, cx);
            }
            view
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                // Enter applies the open field; only „Fertig“ closes.
                .on_ok(|_, _, _| false)
                .w(px(900.))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Ph::Rss).size(px(18.)))
                        .child(t!("manage.title")),
                )
                .child(view.clone())
                .footer(
                    DialogFooter::new().child(
                        DialogClose::new().trigger(|b| b.primary().label(t!("manage.done"))),
                    ),
                )
        });
    }
}

impl ManageView {
    fn new(
        brisa: &Entity<Brisa>,
        selected: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("manage.paste_address")));
        let address_subscription = cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.add_address(window, cx);
                }
            },
        );
        Self {
            brisa: brisa.downgrade(),
            edit: Edit::None,
            focus_next: None,
            error: None,
            scroll: ScrollHandle::new(),
            selected,
            address,
            _edit_subscription: None,
            _address_subscription: address_subscription,
            // A refresh or another change: draw again.
            _observe: cx.observe(brisa, |_, _, cx| cx.notify()),
        }
    }

    /// A text field that applies with Enter.
    fn field(
        &mut self,
        value: &str,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let value = value.to_string();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        });
        self._edit_subscription =
            Some(
                cx.subscribe_in(&state, window, |this, _, event: &InputEvent, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.apply(cx);
                    }
                }),
            );
        self.focus_next = Some(state.clone());
        state
    }

    fn select(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            self._edit_subscription = None;
            self.set_edit(Edit::None, cx);
        }
    }

    /// Enter in „Adresse einfügen“: „Quelle hinzufügen“ takes over.
    fn add_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.address.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        window.close_dialog(cx);
        let _ = self
            .brisa
            .update(cx, |b, cx| b.open_add_source_with(Some(&text), window, cx));
    }

    fn set_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        self.edit = edit;
        self.error = None;
        cx.notify();
    }

    pub(crate) fn start_new_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.field("", t!("manage.new_category"), window, cx);
        self.set_edit(Edit::NewCategory(name), cx);
    }

    pub(crate) fn start_rename_category(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .brisa
            .read_with(cx, |b, _| {
                b.categories
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.name.clone())
            })
            .ok()
            .flatten()
            .unwrap_or_default();
        let name = self.field(&current, t!("manage.name"), window, cx);
        self.set_edit(Edit::Category { id, name }, cx);
    }

    pub(crate) fn ask_delete_category(&mut self, id: i64, cx: &mut Context<Self>) {
        let Ok(edit) = self.brisa.read_with(cx, |b, _| {
            let name = b
                .categories
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            Edit::DeleteCategory {
                id,
                name,
                sources: b.sources.iter().filter(|s| s.category_id == id).count(),
                articles: b
                    .db
                    .as_ref()
                    .and_then(|db| db.category_article_count(id).ok())
                    .unwrap_or(0),
            }
        }) else {
            return;
        };
        self.set_edit(edit, cx);
    }

    pub(crate) fn start_edit_source(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self
            .brisa
            .read_with(cx, |b, _| b.sources.iter().find(|s| s.id == id).cloned())
            .ok()
            .flatten()
        else {
            return;
        };
        let name = self.field(&source.title, t!("manage.name"), window, cx);
        self.set_edit(
            Edit::Source {
                id,
                name,
                category: source.category_id,
                interval: source.interval_min,
            },
            cx,
        );
    }

    pub(crate) fn ask_delete_source(&mut self, id: i64, cx: &mut Context<Self>) {
        let Ok(edit) = self.brisa.read_with(cx, |b, _| Edit::DeleteSource {
            id,
            name: b
                .sources
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.title.clone())
                .unwrap_or_default(),
            articles: b
                .db
                .as_ref()
                .and_then(|db| db.source_article_count(id).ok())
                .unwrap_or(0),
        }) else {
            return;
        };
        self.set_edit(edit, cx);
    }

    /// „Anlegen“, „Umbenennen“, „Übernehmen“, „Löschen“: whatever is open.
    pub(crate) fn apply(&mut self, cx: &mut Context<Self>) {
        let edit = std::mem::replace(&mut self.edit, Edit::None);
        let result: Result<(), String> = match &edit {
            Edit::None => Ok(()),
            Edit::NewCategory(name) => {
                let name = name.read(cx).value().to_string();
                match self.brisa.update(cx, |b, cx| b.add_category(&name, cx)) {
                    Ok(Ok(id)) => {
                        self.selected = Some(id);
                        Ok(())
                    }
                    Ok(Err(e)) => Err(e),
                    Err(_) => Ok(()),
                }
            }
            Edit::Category { id, name } => {
                let (id, name) = (*id, name.read(cx).value().to_string());
                self.brisa
                    .update(cx, |b, cx| b.rename_category(id, &name, cx))
                    .unwrap_or(Ok(()))
            }
            Edit::DeleteCategory { id, .. } => {
                let id = *id;
                self.brisa
                    .update(cx, |b, cx| b.delete_category(id, cx))
                    .unwrap_or(Ok(()))
            }
            Edit::Source {
                id,
                name,
                category,
                interval,
            } => {
                let (id, category, interval) = (*id, *category, *interval);
                let name = name.read(cx).value().to_string();
                // Moved: its new category shows, with it.
                self.selected = Some(category);
                self.brisa
                    .update(cx, |b, cx| {
                        b.update_source(id, &name, category, interval, cx)
                    })
                    .unwrap_or(Ok(()))
            }
            Edit::DeleteSource { id, .. } => {
                let id = *id;
                self.brisa
                    .update(cx, |b, cx| b.delete_source(id, cx))
                    .unwrap_or(Ok(()))
            }
        };
        match result {
            Ok(()) => {
                self.error = None;
                self._edit_subscription = None;
            }
            Err(e) => {
                // Keep the field open with the message.
                self.edit = edit;
                self.error = Some(e.into());
            }
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self._edit_subscription = None;
        self.set_edit(Edit::None, cx);
    }

    fn move_category(&mut self, id: i64, up: bool, cx: &mut Context<Self>) {
        let _ = self.brisa.update(cx, |b, cx| b.move_category(id, up, cx));
        cx.notify();
    }

    /// „Abbrechen“ and the action button at the end of an edit row.
    fn edit_buttons(
        &self,
        key: &str,
        action: &'static str,
        danger: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let ok_id = format!("manage-{key}-ok");
        let cancel_id = format!("manage-{key}-cancel");
        div()
            .flex_none()
            .flex()
            .gap_1()
            .child(
                div().debug_selector(move || cancel_id.clone()).child(
                    Button::new(SharedString::from(format!("manage-{key}-cancel")))
                        .ghost()
                        .small()
                        .label(t!("manage.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                ),
            )
            .child(
                div().debug_selector(move || ok_id.clone()).child(
                    Button::new(SharedString::from(format!("manage-{key}-ok")))
                        .small()
                        .label(action)
                        .map(|b| if danger { b.danger() } else { b.primary() })
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                ),
            )
    }
}

/// A small icon button.
fn icon_button(
    id: String,
    icon: Ph,
    tooltip: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let selector = id.clone();
    div()
        .flex_none()
        .debug_selector(move || selector.clone())
        .child(
            Button::new(SharedString::from(id))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).size(px(14.)))
                .tooltip(tooltip)
                .disabled(!enabled)
                .on_click(on_click),
        )
}

impl Render for ManageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A new field: focused after this frame (the dialog sets its own
        // focus while it opens).
        if let Some(state) = self.focus_next.take() {
            window.defer(cx, move |window, cx| {
                state.update(cx, |s, cx| s.focus(window, cx))
            });
        }
        let now = brisa_core::now();
        let Ok((categories, sources, stats)) = self.brisa.read_with(cx, |b, _| {
            let per_week =
                b.db.as_ref()
                    .and_then(|db| db.articles_per_week(now).ok())
                    .unwrap_or_default();
            let thin =
                b.db.as_ref()
                    .and_then(|db| db.title_only_sources().ok())
                    .unwrap_or_default();
            let stats = SourceStats {
                per_week,
                title_only: thin,
            };
            (b.categories.clone(), b.sources.clone(), stats)
        }) else {
            return div();
        };
        let theme = cx.theme().clone();
        let selected = self
            .selected
            .filter(|id| categories.iter().any(|c| c.id == *id))
            .or_else(|| categories.first().map(|c| c.id));
        let left = self.render_categories(&categories, &sources, selected, cx);
        let right = self.render_sources(&categories, &sources, &stats, selected, now, cx);
        div()
            .debug_selector(|| "manage".into())
            .h(px(540.))
            .flex()
            .text_sm()
            .child(left)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl_4()
                    .border_l_1()
                    .border_color(theme.border)
                    .child(right),
            )
    }
}

impl ManageView {
    /// Left: the categories, „+ Kategorie“, OPML at the bottom.
    fn render_categories(
        &self,
        categories: &[brisa_core::db::Category],
        sources: &[brisa_core::db::Source],
        selected: Option<i64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let rows: Vec<AnyElement> = categories
            .iter()
            .enumerate()
            .map(|(position, category)| {
                let id = category.id;
                let color = crate::theme::category_color(position, cx);
                let count = sources.iter().filter(|s| s.category_id == id).count();
                let active = selected == Some(id);
                div()
                    .id(SharedString::from(format!("manage-category-{id}")))
                    .debug_selector(move || format!("manage-category-{id}"))
                    .h(px(34.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme.list_active))
                    .when(!active, |d| d.hover(|s| s.bg(theme.secondary)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(id, cx)))
                    .child(div().flex_none().size(px(9.)).rounded_full().bg(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child(category.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(count.to_string()),
                    )
                    .into_any_element()
            })
            .collect();
        let new_category = match &self.edit {
            Edit::NewCategory(name) => div()
                .debug_selector(|| "manage-new-category".into())
                .flex()
                .flex_col()
                .gap_1p5()
                .child(Input::new(name).small())
                .child(self.edit_buttons("new-category", t!("manage.create"), false, cx))
                .into_any_element(),
            _ => div()
                .id("manage-add-category")
                .debug_selector(|| "manage-add-category".into())
                .h(px(34.))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .rounded_md()
                .cursor_pointer()
                .text_color(theme.muted_foreground)
                .hover(|s| s.bg(theme.secondary))
                .on_click(cx.listener(|this, _, window, cx| this.start_new_category(window, cx)))
                .child(Icon::new(Ph::Plus).size(px(14.)))
                .child(t!("manage.add_category"))
                .into_any_element(),
        };
        div()
            .w(px(200.))
            .flex_none()
            .pr_3()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .id("manage-categories")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows)
                    .child(div().mt_1().child(new_category)),
            )
            .child(
                div()
                    .flex_none()
                    .pt_2()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("OPML"),
                    )
                    .child(icon_button(
                        "manage-import".into(),
                        Ph::FileArrowUp,
                        t!("manage.import_opml"),
                        true,
                        cx.listener(|this, _, window, cx| {
                            let _ = this.brisa.update(cx, |b, cx| b.import_opml(window, cx));
                        }),
                    ))
                    .child(icon_button(
                        "manage-export".into(),
                        Ph::FileArrowDown,
                        t!("manage.export_opml"),
                        true,
                        cx.listener(|this, _, _, cx| {
                            let _ = this.brisa.update(cx, |b, cx| b.export_opml(cx));
                        }),
                    )),
            )
            .into_any_element()
    }

    /// Right: „Adresse einfügen“, the chosen category and its sources as
    /// tiles, below the open edit.
    fn render_sources(
        &self,
        categories: &[brisa_core::db::Category],
        sources: &[brisa_core::db::Source],
        stats: &SourceStats,
        selected: Option<i64>,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let address = div()
            .debug_selector(|| "manage-address".into())
            .flex_none()
            .child(
                Input::new(&self.address)
                    .prefix(Icon::new(Ph::Plus).size(px(14.)))
                    .cleanable(false),
            );
        let Some((position, category)) = categories
            .iter()
            .enumerate()
            .find(|(_, c)| Some(c.id) == selected)
        else {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(address)
                .when_some(self.error.clone(), |d, e| d.child(error_box(e, &theme)))
                .into_any_element();
        };
        let id = category.id;
        let last = categories.len().saturating_sub(1);
        let own: Vec<&brisa_core::db::Source> =
            sources.iter().filter(|s| s.category_id == id).collect();
        let week: usize = own.iter().filter_map(|s| stats.per_week.get(&s.id)).sum();
        let header = match &self.edit {
            Edit::Category { id: editing, name } if *editing == id => div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(name).small()))
                .child(self.edit_buttons(&format!("category-{id}"), t!("manage.rename"), false, cx))
                .into_any_element(),
            _ => div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(category.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t!("manage.category_per_week", n = week)),
                )
                .child(icon_button(
                    format!("manage-up-{id}"),
                    Ph::ArrowUp,
                    t!("manage.up"),
                    position > 0,
                    cx.listener(move |this, _, _, cx| this.move_category(id, true, cx)),
                ))
                .child(icon_button(
                    format!("manage-down-{id}"),
                    Ph::ArrowDown,
                    t!("manage.down"),
                    position < last,
                    cx.listener(move |this, _, _, cx| this.move_category(id, false, cx)),
                ))
                .child(icon_button(
                    format!("manage-rename-{id}"),
                    Ph::PencilSimple,
                    t!("manage.rename"),
                    true,
                    cx.listener(move |this, _, window, cx| {
                        this.start_rename_category(id, window, cx)
                    }),
                ))
                .child(icon_button(
                    format!("manage-delete-{id}"),
                    Ph::Trash,
                    t!("manage.delete_ask"),
                    true,
                    cx.listener(move |this, _, _, cx| this.ask_delete_category(id, cx)),
                ))
                .into_any_element(),
        };
        let color = crate::theme::category_color(position, cx);
        let tiles: Vec<AnyElement> = own
            .iter()
            .map(|source| {
                let week = stats.per_week.get(&source.id).copied();
                let title_only = stats.title_only.contains(&source.id);
                self.tile(source, week, title_only, color, now, cx)
            })
            .collect();
        let empty = tiles.is_empty();
        let mut panel: Option<AnyElement> = self.edit_panel(categories, sources, cx);
        if let Edit::DeleteCategory {
            id: asked,
            name,
            sources: count,
            articles,
        } = &self.edit
            && *asked == id
        {
            let text = if *count == 0 {
                t!("manage.delete_empty_category", name = name)
            } else {
                tn!(
                    "manage.delete_category",
                    *count,
                    name = name,
                    articles = articles
                )
            };
            panel = Some(
                confirm_box(text, &theme)
                    .child(self.edit_buttons(
                        &format!("delete-category-{id}"),
                        t!("manage.delete"),
                        true,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(address)
            .child(div().flex_none().child(header))
            .child(
                div()
                    .id("manage-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .when(empty, |d| {
                        d.child(
                            div()
                                .pt_6()
                                .text_color(theme.muted_foreground)
                                .child(t!("manage.empty_category")),
                        )
                    })
                    .when(!empty, |d| {
                        d.child(div().grid().grid_cols(3).gap_2().children(tiles))
                    }),
            )
            .children(panel)
            .when_some(self.error.clone(), |d, e| d.child(error_box(e, &theme)))
            .into_any_element()
    }

    /// A source: icon, state, name, articles per week; on hover edit,
    /// priority, delete.
    fn tile(
        &self,
        source: &brisa_core::db::Source,
        week: Option<usize>,
        title_only: bool,
        color: Hsla,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let sid = source.id;
        let badge = self
            .brisa
            .read_with(cx, |b, _| b.source_badge(source, color, 28.))
            .unwrap_or_else(|_| div().into_any_element());
        let editing = matches!(&self.edit, Edit::Source { id, .. } if *id == sid)
            || matches!(&self.edit, Edit::DeleteSource { id, .. } if *id == sid);
        let (mut dot, mut state) = health(source, now, &theme);
        let mut line = t!("manage.per_week_short", n = week.unwrap_or(0)).to_string();
        // Only titles, no text (a gallery or video feed): yellow, said why.
        if title_only && source.last_error.is_none() {
            dot = theme.warning;
            state = t!("manage.state_title_only").into();
            line = format!("{line} · {}", t!("discover.side.title_only"));
        }
        if let Some(m) = source.interval_min {
            line = format!("{line} · {}", interval_label(m));
        }
        let priority = match source.priority {
            Priority::High => Some((Ph::ArrowUp, theme.warning)),
            Priority::Low => Some((Ph::ArrowDown, theme.muted_foreground)),
            Priority::Normal => None,
        };
        let group = SharedString::from(format!("manage-tile-{sid}"));
        let brisa = self.brisa.clone();
        let menu_brisa = self.brisa.clone();
        div()
            .id(SharedString::from(format!("manage-source-{sid}")))
            .debug_selector(move || format!("manage-source-{sid}"))
            .group(group.clone())
            .relative()
            .h(px(104.))
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .rounded_lg()
            .border_1()
            .border_color(if editing { theme.primary } else { theme.border })
            .bg(theme.secondary.opacity(0.5))
            .context_menu(move |menu, _, cx| match brisa.upgrade() {
                Some(b) => b.read(cx).priority_menu(sid, menu),
                None => menu,
            })
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(badge)
                    .child(div().flex_1())
                    .when(source.ticker, |d| {
                        d.child(
                            div()
                                .debug_selector(move || format!("manage-ticker-on-{sid}"))
                                .child(
                                    Icon::new(Ph::Broadcast)
                                        .size(px(13.))
                                        .text_color(theme.primary),
                                ),
                        )
                    })
                    .when_some(priority, |d, (icon, c)| {
                        d.child(Icon::new(icon).size(px(13.)).text_color(c))
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("manage-state-{sid}")))
                            .debug_selector(move || format!("manage-state-{sid}"))
                            .size(px(8.))
                            .mt_1()
                            .rounded_full()
                            .bg(dot)
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(state.clone())
                                    .build(window, cx)
                            }),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(source.title.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(line),
            )
            .child(
                div()
                    .absolute()
                    .right(px(6.))
                    .bottom(px(6.))
                    .flex()
                    .gap_0p5()
                    .rounded_md()
                    .bg(theme.background)
                    .opacity(if editing { 1. } else { 0. })
                    .group_hover(group, |s| s.opacity(1.))
                    .child(icon_button(
                        format!("manage-edit-{sid}"),
                        Ph::PencilSimple,
                        t!("manage.edit"),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.start_edit_source(sid, window, cx)
                        }),
                    ))
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(move || format!("manage-prio-{sid}"))
                            .child(
                                Button::new(SharedString::from(format!("manage-prio-{sid}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(Ph::ArrowsDownUp).size(px(14.)))
                                    .tooltip(t!("priority.menu"))
                                    .dropdown_menu(move |menu, _, cx| match menu_brisa.upgrade() {
                                        Some(b) => b.read(cx).priority_menu(sid, menu),
                                        None => menu,
                                    }),
                            ),
                    )
                    .child(icon_button(
                        format!("manage-ticker-{sid}"),
                        Ph::Broadcast,
                        if source.ticker {
                            t!("manage.ticker_off")
                        } else {
                            t!("manage.ticker_on")
                        },
                        true,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(b) = this.brisa.upgrade() {
                                b.update(cx, |b, cx| b.toggle_source_ticker(sid, cx));
                            }
                            cx.notify();
                        }),
                    ))
                    .child(icon_button(
                        format!("manage-remove-{sid}"),
                        Ph::Trash,
                        t!("manage.delete_ask"),
                        true,
                        cx.listener(move |this, _, _, cx| this.ask_delete_source(sid, cx)),
                    )),
            )
            .into_any_element()
    }

    /// The open edit of a source or the question before deleting it.
    fn edit_panel(
        &self,
        categories: &[brisa_core::db::Category],
        sources: &[brisa_core::db::Source],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        match &self.edit {
            Edit::DeleteSource { id, name, articles } => {
                let sid = *id;
                Some(
                    confirm_box(
                        t!("manage.delete_source", name = name, articles = articles),
                        &theme,
                    )
                    .child(self.edit_buttons(
                        &format!("delete-source-{sid}"),
                        t!("manage.delete"),
                        true,
                        cx,
                    ))
                    .into_any_element(),
                )
            }
            Edit::Source {
                id,
                name,
                category: chosen,
                interval,
            } => {
                let (sid, chosen, interval) = (*id, *chosen, *interval);
                let title = sources
                    .iter()
                    .find(|s| s.id == sid)
                    .map(|s| s.title.clone())
                    .unwrap_or_default();
                let category_buttons = categories.iter().map(|c| {
                    let cid = c.id;
                    div()
                        .debug_selector(move || format!("manage-move-{sid}-{cid}"))
                        .child(
                            Button::new(SharedString::from(format!("manage-move-{sid}-{cid}")))
                                .xsmall()
                                .label(c.name.clone())
                                .map(|b| {
                                    if chosen == cid {
                                        b.primary()
                                    } else {
                                        b.outline()
                                    }
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Edit::Source { category, .. } = &mut this.edit {
                                        *category = cid;
                                    }
                                    cx.notify();
                                })),
                        )
                });
                let interval_buttons = INTERVALS.iter().enumerate().map(|(i, minutes)| {
                    let minutes = *minutes;
                    div()
                        .debug_selector(move || format!("manage-interval-{sid}-{i}"))
                        .child(
                            Button::new(SharedString::from(format!("manage-interval-{sid}-{i}")))
                                .xsmall()
                                .label(interval_choice(minutes))
                                .map(|b| {
                                    if interval == minutes {
                                        b.primary()
                                    } else {
                                        b.outline()
                                    }
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Edit::Source { interval, .. } = &mut this.edit {
                                        *interval = minutes;
                                    }
                                    cx.notify();
                                })),
                        )
                });
                let label = |text: &'static str| {
                    div()
                        .w(px(80.))
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(text)
                };
                Some(
                    div()
                        .debug_selector(move || format!("manage-source-edit-{sid}"))
                        .flex_none()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.secondary)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t!("manage.edit_title", name = title)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(label(t!("manage.name")))
                                .child(div().flex_1().child(Input::new(name).small())),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(label(t!("manage.category")))
                                .child(div().flex().flex_wrap().gap_1().children(category_buttons)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(label(t!("manage.fetching")))
                                .child(div().flex().flex_wrap().gap_1().children(interval_buttons)),
                        )
                        .child(div().flex().justify_end().child(self.edit_buttons(
                            &format!("source-{sid}"),
                            t!("manage.apply"),
                            false,
                            cx,
                        )))
                        .into_any_element(),
                )
            }
            Edit::NewCategory(_)
            | Edit::None
            | Edit::Category { .. }
            | Edit::DeleteCategory { .. } => None,
        }
    }
}

/// Green: works; yellow: nothing new for three days or never fetched; red:
/// the last fetch failed. With the text for the tooltip.
fn health(
    source: &brisa_core::db::Source,
    now: i64,
    theme: &gpui_kit::component::Theme,
) -> (Hsla, SharedString) {
    let color = match health_level(source, now) {
        Health::Error => theme.danger,
        Health::Waiting => theme.warning,
        Health::Ok => theme.success,
    };
    (color, health_text(source, now).into())
}

enum Health {
    Ok,
    Waiting,
    Error,
}

/// Nothing new for this long: yellow.
const STALE: i64 = 3 * 86_400;

fn health_level(source: &brisa_core::db::Source, now: i64) -> Health {
    match (&source.last_error, source.last_success) {
        (Some(_), _) => Health::Error,
        (None, Some(t)) if t >= now - STALE => Health::Ok,
        _ => Health::Waiting,
    }
}

/// The tooltip of the state dot.
pub(crate) fn health_text(source: &brisa_core::db::Source, now: i64) -> String {
    if let Some(error) = &source.last_error {
        return t!("manage.state_error", error = error).to_string();
    }
    match source.last_success {
        None => t!("manage.state_never").to_string(),
        Some(t) if t < now - STALE => {
            t!("manage.state_stale", date = brisa_core::time::date_time(t)).to_string()
        }
        Some(t) => t!("manage.state_ok", date = brisa_core::time::date_time(t)).to_string(),
    }
}

fn error_box(e: SharedString, theme: &gpui_kit::component::Theme) -> Div {
    div()
        .debug_selector(|| "manage-error".into())
        .flex_none()
        .p_2()
        .rounded_md()
        .bg(theme.danger.opacity(0.12))
        .text_color(theme.danger)
        .child(e)
}

/// The question before deleting.
fn confirm_box(text: String, theme: &gpui_kit::component::Theme) -> Div {
    div()
        .ml_5()
        .p_2()
        .flex()
        .items_center()
        .gap_3()
        .rounded_md()
        .bg(theme.danger.opacity(0.10))
        .text_xs()
        .child(
            div()
                .flex_none()
                .text_color(theme.danger)
                .child(Icon::new(Ph::Warning).size(px(14.))),
        )
        .child(div().flex_1().min_w_0().child(text))
}

#[cfg(test)]
mod tests {
    #[test]
    fn intervall_als_text() {
        assert_eq!(super::interval_label(5), "alle 5 min");
        assert_eq!(super::interval_label(60), "alle 1 Std.");
        assert_eq!(super::interval_label(120), "alle 2 Std.");
        assert_eq!(super::interval_label(45), "alle 45 min");
    }
}
