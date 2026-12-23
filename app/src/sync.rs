//! The sync folder in the window (see `brisa_core::sync`).
//!
//! One sync: read and merge in the background, apply here (the database
//! and the settings belong to this thread), then write the files and the
//! read status and AI results in the background. A local change while the
//! folder was read throws the result away and starts again: nothing that
//! happened meanwhile is lost.
//!
//! Brisa syncs at the start, every [`sync::TICK`], when the window gets the
//! focus, shortly after each change and after each refresh (before the AI
//! starts: what another device prepared costs nothing here).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use brisa_core::db::Db;
use brisa_core::sync::{self, LogJob, LogReport, Logs, Mode, Plan, ReadEvent};
use brisa_core::t;
use gpui_kit::*;

use crate::view::Brisa;

/// A change waits this long for more before Brisa syncs.
const SOON: Duration = Duration::from_secs(3);
/// The focus syncs at most this often.
const FOCUS_GAP_SECS: i64 = 30;
/// Notes kept for the settings.
const MAX_NOTES: usize = 8;

/// Where the sync stands, for the window and the settings.
#[derive(Default)]
pub struct SyncState {
    logs: Arc<Mutex<Logs>>,
    pub(crate) running: bool,
    /// Something asked for a sync while one ran.
    again: bool,
    /// After the sync, start the AI (a refresh asked).
    then_ai: bool,
    /// Counts local changes of settings and sources.
    generation: u64,
    /// Applying the folder's state: not a local change.
    applying: bool,
    pub(crate) settings_at: i64,
    pub(crate) sources_at: i64,
    events: Vec<ReadEvent>,
    /// Articles read or unread here since the device files were written.
    touched: HashSet<i64>,
    mode: Option<Mode>,
    initial: bool,
    /// The chosen folder has Brisa's data: „Übernehmen“ or
    /// „Zusammenführen“?
    pub(crate) asking: Option<PathBuf>,
    /// When the last sync finished.
    pub(crate) last: Option<i64>,
    pub(crate) problems: Vec<String>,
    pub(crate) notes: Vec<String>,
    last_focus: i64,
    task: Option<Task<()>>,
    soon: Option<Task<()>>,
    tick: Option<Task<()>>,
}

impl SyncState {
    /// Notes a local change (`false` while the folder's state is applied:
    /// that is no change of this device).
    pub(crate) fn changed(&mut self, doc: Doc) -> bool {
        if self.applying {
            return false;
        }
        self.generation += 1;
        let now = brisa_core::now();
        match doc {
            Doc::Settings => self.settings_at = now,
            Doc::Sources => self.sources_at = now,
        }
        true
    }
}

/// Which shared file a local change concerns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Doc {
    Settings,
    Sources,
}

impl Brisa {
    pub(crate) fn data_dir(&self) -> PathBuf {
        self.settings_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    /// The `Brisa` folder, if sync is on.
    pub(crate) fn sync_root(&self) -> Option<PathBuf> {
        let folder = self.settings.sync.folder.trim();
        (!folder.is_empty()).then(|| PathBuf::from(folder))
    }

    /// At the start: what the last sync left, then the first sync and the
    /// timer.
    pub(crate) fn start_sync(&mut self, cx: &mut Context<Self>) {
        self.sync.settings_at = brisa_core::sync::files::modified(&self.settings_path).unwrap_or(0);
        let Some(root) = self.sync_root() else {
            return;
        };
        let stand = sync::Stand::load(&self.data_dir(), &root);
        self.sync.last = (stand.last > 0).then_some(stand.last);
        self.sync.initial = stand.last == 0;
        self.sync_now(cx);
        self.start_tick(cx);
    }

    fn start_tick(&mut self, cx: &mut Context<Self>) {
        self.sync.tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(sync::TICK).await;
                if this.update(cx, |this, cx| this.sync_now(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Settings or sources changed here: into the folder soon.
    pub(crate) fn sync_local_change(&mut self, doc: Doc, cx: &mut Context<Self>) {
        if self.sync.changed(doc) {
            self.sync_soon(cx);
        }
    }

    /// An article was read or unread here.
    pub(crate) fn sync_read(&mut self, article_id: i64, read: bool, cx: &mut Context<Self>) {
        if self.sync_root().is_none() {
            return;
        }
        self.sync.events.push(ReadEvent {
            article_id,
            read,
            at: brisa_core::now(),
        });
        self.sync.touched.insert(article_id);
        self.sync_soon(cx);
    }

    /// A color or a color's name changed here (stage 28): into the folder
    /// soon.
    pub(crate) fn sync_colors(&mut self, cx: &mut Context<Self>) {
        self.sync_soon(cx);
    }

    fn sync_soon(&mut self, cx: &mut Context<Self>) {
        if self.sync_root().is_none() {
            return;
        }
        self.sync.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SOON).await;
            let _ = this.update(cx, |this, cx| this.sync_now(cx));
        }));
    }

    /// The window got the focus: look at the folder (at most every 30 s).
    pub(crate) fn sync_on_focus(&mut self, cx: &mut Context<Self>) {
        let now = brisa_core::now();
        if now - self.sync.last_focus >= FOCUS_GAP_SECS {
            self.sync.last_focus = now;
            self.sync_now(cx);
        }
    }

    /// After a refresh: sync first (AI results of other devices), then the
    /// AI. `false`: no sync, the caller starts the AI.
    pub(crate) fn sync_then_ai(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sync_root().is_none() {
            return false;
        }
        self.sync.then_ai = true;
        self.sync_now(cx);
        true
    }

    /// Syncs now (unless one runs: then once more afterwards).
    pub(crate) fn sync_now(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.sync_root() else {
            return;
        };
        if self.db.is_none() {
            return;
        }
        if self.sync.running {
            self.sync.again = true;
            return;
        }
        self.sync.running = true;
        self.sync.soon = None;
        let generation = self.sync.generation;
        let data_dir = self.data_dir();
        let db_path = self.db_path.clone();
        let settings = self.settings.clone();
        let times = (self.sync.settings_at, self.sync.sources_at);
        let mode = self.sync.mode.unwrap_or(Mode::Normal);
        let job = cx.background_executor().spawn(async move {
            let db = Db::open(&db_path)?;
            let local = sync::Local {
                settings: &settings,
                settings_at: times.0,
                sources_at: times.1,
            };
            Ok::<_, String>(sync::plan(&root, &data_dir, &db, &local, mode))
        });
        self.sync.task = Some(cx.spawn(async move |this, cx| {
            let plan = job.await;
            let _ = this.update(cx, |this, cx| this.sync_planned(plan, generation, cx));
        }));
    }

    /// Step 2: apply the folder's state here, then write in the background.
    fn sync_planned(
        &mut self,
        plan: Result<Plan, String>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let plan = match plan {
            Ok(p) => p,
            Err(e) => {
                self.sync_finished(Vec::new(), vec![e], None, cx);
                return;
            }
        };
        if generation != self.sync.generation {
            // Changed here meanwhile: once more with the new state.
            self.sync.running = false;
            self.sync_now(cx);
            return;
        }
        let mut problems = plan.problems.clone();
        let notes = plan.notes.clone();
        self.sync.applying = true;
        let applied = self.apply_plan(&plan, &mut problems, cx);
        self.sync.applying = false;
        if !applied {
            // Not here: nothing goes into the folder either.
            self.sync_finished(notes, problems, None, cx);
            return;
        }
        let Some(root) = self.sync_root() else {
            self.sync_finished(notes, problems, None, cx);
            return;
        };
        let events = std::mem::take(&mut self.sync.events);
        self.sync.touched.clear();
        let data_dir = self.data_dir();
        let db_path = self.db_path.clone();
        let device = self.settings.sync.device.clone();
        let ai = self.settings.ai.clone();
        let initial = std::mem::take(&mut self.sync.initial);
        let logs = self.sync.logs.clone();
        let job = cx.background_executor().spawn(async move {
            let now = brisa_core::now();
            let mut problems = sync::commit(&plan, &data_dir, now);
            let report = match Db::open(&db_path) {
                Ok(db) => {
                    let mut logs = logs.lock().unwrap_or_else(|e| e.into_inner());
                    sync::run_logs(
                        &mut logs,
                        &db,
                        &LogJob {
                            root: (&root).into(),
                            data_dir: &data_dir,
                            device: &device,
                            events: &events,
                            initial,
                            ai: &ai,
                            now,
                        },
                    )
                }
                Err(e) => {
                    problems.push(e);
                    LogReport::default()
                }
            };
            (problems, report)
        });
        self.sync.task = Some(cx.spawn(async move |this, cx| {
            let (more, report) = job.await;
            let _ = this.update(cx, |this, cx| {
                let mut problems = problems;
                problems.extend(more);
                this.sync_finished(notes, problems, Some(report), cx);
            });
        }));
    }

    /// The plan's settings and sources into this device. `false`: it could
    /// not (the folder is not written then).
    fn apply_plan(
        &mut self,
        plan: &Plan,
        problems: &mut Vec<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        if let Some(new) = &plan.settings {
            let mut new = new.clone();
            new.sync = self.settings.sync.clone();
            if let Err(e) = brisa_core::settings::save(&self.settings_path, &new) {
                problems.push(e);
                return false;
            }
            let theme = new.view.appearance() != self.settings.view.appearance();
            self.settings = new;
            self.restyle_later = false;
            if theme {
                self.apply_theme(cx);
            }
            changed = true;
        }
        let mut added = 0;
        if let Some(list) = &plan.sources {
            let Some(db) = self.db.as_mut() else {
                return false;
            };
            match sync::list::apply(db, list) {
                Ok(applied) => {
                    added = applied.added;
                    let mut settings = self.settings.clone();
                    if sync::follow_renames(&mut settings, &applied.renamed) {
                        match brisa_core::settings::save(&self.settings_path, &settings) {
                            Ok(()) => self.settings = settings,
                            Err(e) => problems.push(e),
                        }
                    }
                    changed |= applied.changed;
                }
                Err(e) => {
                    problems.push(e);
                    self.sources_changed(cx);
                    return false;
                }
            }
        }
        if changed {
            self.sources_changed(cx);
            // Saved projects of older devices may have become red.
            self.reload_colors();
            // Followed GitHub projects may have come or gone.
            self.github_reload();
            self.github_check_follows(cx);
        }
        if added > 0 {
            // New sources were never fetched: due at once.
            self.refresh_due(cx);
        }
        true
    }

    /// The theme from the folder, through the window (never in `render`).
    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let appearance = self.settings.view.appearance();
        if let Some(handle) = self.window {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    crate::theme::apply(appearance, window, cx);
                });
            });
        }
    }

    /// Step 3: what came back; next sync if one was asked for.
    fn sync_finished(
        &mut self,
        notes: Vec<String>,
        problems: Vec<String>,
        report: Option<LogReport>,
        cx: &mut Context<Self>,
    ) {
        let mut problems = problems;
        if let Some(report) = report {
            problems.extend(report.problems.clone());
            // Articles touched here meanwhile keep what the user did.
            let updates: Vec<(i64, bool)> = report
                .read_updates
                .into_iter()
                .filter(|(id, _)| !self.sync.touched.contains(id))
                .collect();
            if !updates.is_empty()
                && let Some(db) = self.db.as_mut()
            {
                match sync::logs::apply_reads(db, &updates) {
                    Ok(()) => {
                        if let Some(current) = self.current.as_mut()
                            && let Some((_, read)) =
                                updates.iter().find(|(id, _)| *id == current.id)
                        {
                            current.read = *read;
                        }
                    }
                    Err(e) => problems.push(e),
                }
            }
            if !updates.is_empty() || report.ai_imported > 0 {
                self.reload();
                self.reload_current_ai();
                self.update_ai_status();
            }
            if report.colors_changed {
                self.colors_changed(cx);
            }
            self.sync.last = Some(brisa_core::now());
        }
        let mut seen = HashSet::new();
        problems.retain(|p| seen.insert(p.clone()));
        self.sync.problems = problems;
        for note in notes {
            self.sync.notes.insert(0, note);
        }
        self.sync.notes.truncate(MAX_NOTES);
        self.sync.mode = None;
        self.sync.running = false;
        if std::mem::take(&mut self.sync.then_ai) {
            self.run_ai(cx);
        }
        if std::mem::take(&mut self.sync.again) {
            self.sync_now(cx);
        }
        cx.notify();
    }

    // ---- Setting up ---------------------------------------------------------

    /// „Ordner wählen …“: the system's folder dialog.
    pub(crate) fn choose_sync_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("sync_app.choose").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.sync_folder_chosen(&path, cx));
        })
        .detach();
    }

    /// A folder was chosen: set it up, or ask first if it has Brisa's data.
    pub(crate) fn sync_folder_chosen(&mut self, chosen: &Path, cx: &mut Context<Self>) {
        let root = sync::folder_for(chosen);
        if sync::has_data(&root) {
            self.sync.asking = Some(root);
            cx.notify();
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&root) {
            self.sync.problems = vec![t!(
                "sync_app.not_creatable",
                folder = root.display(),
                error = e
            )];
            cx.notify();
            return;
        }
        self.enable_sync(root, Mode::Normal, cx);
    }

    /// „Übernehmen“ / „Zusammenführen“ (`None`: „Nicht jetzt“).
    pub(crate) fn answer_sync(&mut self, mode: Option<Mode>, cx: &mut Context<Self>) {
        let Some(root) = self.sync.asking.take() else {
            return;
        };
        match mode {
            Some(mode) => self.enable_sync(root, mode, cx),
            None => cx.notify(),
        }
    }

    fn enable_sync(&mut self, root: PathBuf, mode: Mode, cx: &mut Context<Self>) {
        let mut settings = self.settings.clone();
        settings.sync.folder = root.display().to_string();
        if settings.sync.device.is_empty() {
            settings.sync.device = sync::new_device();
        }
        if let Err(e) = brisa_core::settings::save(&self.settings_path, &settings) {
            self.sync.problems = vec![e];
            cx.notify();
            return;
        }
        self.settings = settings;
        // Another folder: start from nothing.
        sync::forget(&self.data_dir());
        *self.sync.logs.lock().unwrap_or_else(|e| e.into_inner()) = Logs::default();
        self.sync.mode = Some(mode);
        self.sync.initial = true;
        self.sync.last = None;
        self.sync.problems.clear();
        self.sync.notes.clear();
        self.sync_now(cx);
        if self.sync.tick.is_none() {
            self.start_tick(cx);
        }
        cx.notify();
    }

    /// „Ausschalten“: this device stops; the files stay in the folder.
    pub(crate) fn disable_sync(&mut self, cx: &mut Context<Self>) {
        let mut settings = self.settings.clone();
        settings.sync.folder.clear();
        if let Err(e) = brisa_core::settings::save(&self.settings_path, &settings) {
            self.sync.problems = vec![e];
            cx.notify();
            return;
        }
        self.settings = settings;
        sync::forget(&self.data_dir());
        let logs = self.sync.logs.clone();
        *logs.lock().unwrap_or_else(|e| e.into_inner()) = Logs::default();
        self.sync = SyncState {
            logs,
            settings_at: self.sync.settings_at,
            sources_at: self.sync.sources_at,
            ..SyncState::default()
        };
        cx.notify();
    }

    /// Quitting: read changes not written yet go into the folder now.
    pub(crate) fn flush_sync(&mut self) {
        let (Some(root), false) = (self.sync_root(), self.sync.events.is_empty()) else {
            return;
        };
        let events = std::mem::take(&mut self.sync.events);
        if let Ok(db) = Db::open(&self.db_path) {
            let mut logs = self.sync.logs.lock().unwrap_or_else(|e| e.into_inner());
            let _ = logs.write_reads(&root, &self.settings.sync.device, &db, &events);
        }
    }

    /// „Zuletzt abgeglichen 12:05“ for the settings.
    pub(crate) fn sync_line(&self) -> SharedString {
        match (self.sync_root(), self.sync.last) {
            (None, _) => t!("sync_app.off").into(),
            (Some(_), _) if self.sync.running => t!("sync_app.running").into(),
            (Some(_), Some(at)) => t!("sync_app.last", time = brisa_core::time::clock(at)).into(),
            (Some(_), None) => t!("sync_app.never").into(),
        }
    }
}
