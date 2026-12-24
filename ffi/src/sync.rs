//! The sync folder on Android: another app's folder, chosen by the user.
//! The rules are the core's (`brisa_core::sync`); the app hands in how to
//! reach the files ([`SyncStore`]) and says when to sync.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use brisa_core::db::Db;
use brisa_core::settings;
use brisa_core::sync::folder::Entry;
use brisa_core::sync::{self, Folder, LogJob, Logs, Mode, ReadEvent, Store, files};
use brisa_core::t;
use serde::{Deserialize, Serialize};

use crate::{Brisa, Result, lock};

/// Changes here while the folder was read: so often it is read again.
const TRIES: usize = 3;

/// Why the folder's app did not do it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum StoreError {
    /// The permission is gone.
    Denied,
    /// The folder is gone.
    Gone,
    /// No answer, or a refusal without a reason: mostly no network.
    NoAnswer,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            StoreError::Denied => t!("sync.denied"),
            StoreError::Gone => t!("sync.folder_gone"),
            StoreError::NoAnswer => t!("sync.no_answer"),
        })
    }
}

impl std::error::Error for StoreError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for StoreError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        StoreError::NoAnswer
    }
}

/// A file or folder in the chosen folder.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StoreEntry {
    pub name: String,
    pub dir: bool,
    /// 0: not known.
    pub len: u64,
    /// Unix seconds.
    pub modified: i64,
}

/// The chosen folder. Paths are relative to it, with `/`; `""` is itself.
#[uniffi::export(with_foreign)]
pub trait SyncStore: Send + Sync {
    /// What is in a folder now, complete; `None`: there is no such folder.
    /// That the chosen folder itself is gone only [`StoreError::Gone`] says:
    /// nothing in its place counts as no answer.
    fn list(&self, dir: String) -> std::result::Result<Option<Vec<StoreEntry>>, StoreError>;
    fn read(&self, file: String) -> std::result::Result<Vec<u8>, StoreError>;
    /// The whole file, new or instead of the old one; missing folders are
    /// made.
    fn write(&self, file: String, bytes: Vec<u8>) -> std::result::Result<(), StoreError>;
    /// Makes a folder, with those above it; fine if it is there.
    fn make_dir(&self, dir: String) -> std::result::Result<(), StoreError>;
    fn shift(&self, file: String, dir: String, name: String)
    -> std::result::Result<(), StoreError>;
    fn remove(&self, file: String) -> std::result::Result<(), StoreError>;
}

/// The `Brisa` folder in the chosen one, or the chosen one itself.
struct Inside {
    store: Arc<dyn SyncStore>,
    /// Empty, or `Brisa`.
    sub: &'static str,
}

impl Inside {
    fn path(&self, rel: &str) -> String {
        match (self.sub, rel) {
            ("", rel) => rel.into(),
            (sub, "") => sub.into(),
            (sub, rel) => format!("{sub}/{rel}"),
        }
    }
}

impl Store for Inside {
    fn list(&self, dir: &str) -> std::result::Result<Option<Vec<Entry>>, String> {
        let path = self.path(dir);
        let chosen = path.is_empty();
        let entries = self.store.list(path).map_err(|e| e.to_string())?;
        if entries.is_none() && chosen {
            return Err(StoreError::NoAnswer.to_string());
        }
        Ok(entries.map(|entries| {
            entries
                .into_iter()
                .map(|e| Entry {
                    name: e.name,
                    dir: e.dir,
                    len: e.len,
                    modified: e.modified,
                })
                .collect()
        }))
    }

    fn read(&self, file: &str) -> std::result::Result<Vec<u8>, String> {
        self.store.read(self.path(file)).map_err(|e| e.to_string())
    }

    fn write(&self, file: &str, bytes: &[u8]) -> std::result::Result<(), String> {
        self.store
            .write(self.path(file), bytes.to_vec())
            .map_err(|e| e.to_string())
    }

    fn shift(&self, file: &str, dir: &str, name: &str) -> std::result::Result<(), String> {
        self.store
            .shift(self.path(file), self.path(dir), name.into())
            .map_err(|e| e.to_string())
    }

    fn remove(&self, file: &str) -> std::result::Result<(), String> {
        self.store
            .remove(self.path(file))
            .map_err(|e| e.to_string())
    }
}

/// What came of choosing a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Chosen {
    /// It is the sync folder now: sync.
    On,
    /// It has another device's data: „Übernehmen“ or „Zusammenführen“
    /// ([`Brisa::sync_answer`]).
    Ask,
}

/// The sync folder for the settings.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncInfo {
    pub on: bool,
    /// The chosen folder has data already; the user has to answer.
    pub asking: bool,
    /// The chosen folder's name.
    pub place: String,
    /// This device's name, as the user gave it.
    pub device: String,
    /// „Zuletzt abgeglichen 14:32“.
    pub last: String,
    /// What is wrong, in one sentence.
    pub problem: Option<String>,
}

/// What a sync brought.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct Synced {
    /// Something on the walls, in the colors or the settings changed.
    pub changed: bool,
    /// New sources: fetch.
    pub new_sources: bool,
}

/// What this device knows of its folder beside the core's memory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Link {
    name: String,
    /// The answer still to be carried out: `adopt`, `merge`.
    mode: String,
    /// What was read here before has to go into the folder.
    initial: bool,
}

impl Link {
    fn path(data_dir: &Path) -> PathBuf {
        sync::state_dir(data_dir).join("verbindung.toml")
    }

    fn save(&self, data_dir: &Path) -> std::result::Result<(), String> {
        let text = toml::to_string(self).unwrap_or_default();
        files::write_atomic(&Self::path(data_dir), &text)
    }

    fn mode(&self) -> Mode {
        match self.mode.as_str() {
            "adopt" => Mode::Adopt,
            "merge" => Mode::Merge,
            _ => Mode::Normal,
        }
    }
}

/// A folder the user chose, until it is the sync folder.
struct Choice {
    store: Arc<Inside>,
    id: String,
    name: String,
    device: String,
}

/// The sync's part of what one thread may touch at a time.
pub(crate) struct State {
    data_dir: PathBuf,
    store: Option<Arc<Inside>>,
    folder: Option<Folder>,
    link: Link,
    asking: Option<Choice>,
    /// When settings and sources last changed here.
    settings_at: i64,
    sources_at: i64,
    /// Counts their changes.
    generation: u64,
    /// Read or unread here since the last pass began.
    touched: HashSet<i64>,
    last: i64,
    problem: Option<String>,
}

impl State {
    pub fn load(data_dir: &Path, settings_path: &Path) -> Self {
        let link = std::fs::read_to_string(Link::path(data_dir))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        State {
            data_dir: data_dir.to_path_buf(),
            store: None,
            folder: None,
            link,
            asking: None,
            settings_at: files::modified(settings_path).unwrap_or(0),
            sources_at: 0,
            generation: 0,
            touched: HashSet::new(),
            last: 0,
            problem: None,
        }
    }

    pub fn settings_changed(&mut self) {
        self.generation += 1;
        self.settings_at = brisa_core::now();
    }

    pub fn sources_changed(&mut self) {
        self.generation += 1;
        self.sources_at = brisa_core::now();
    }

    /// Read changes not in the folder yet: a file, for the system may end
    /// the app at any time.
    fn queue(&self) -> PathBuf {
        sync::state_dir(&self.data_dir).join("offen.txt")
    }

    pub fn note_read(&mut self, id: i64, read: bool) -> Result<()> {
        if self.folder.is_none() {
            return Ok(());
        }
        self.touched.insert(id);
        let line = format!("{id}\t{}\t{}\n", u8::from(read), brisa_core::now());
        Ok(files::append(&self.queue(), &line)?)
    }

    /// The waiting changes, and how many bytes they are.
    fn waiting(&self) -> (Vec<ReadEvent>, usize) {
        let text = std::fs::read_to_string(self.queue()).unwrap_or_default();
        let events = text
            .lines()
            .filter_map(|line| {
                let mut parts = line.split('\t');
                Some(ReadEvent {
                    article_id: parts.next()?.parse().ok()?,
                    read: parts.next()? == "1",
                    at: parts.next()?.parse().ok()?,
                })
            })
            .collect();
        (events, text.len())
    }

    /// The first `len` bytes of the waiting changes are in the folder's file.
    fn done(&self, len: usize) -> std::result::Result<(), String> {
        let text = std::fs::read_to_string(self.queue()).unwrap_or_default();
        match text.get(len..) {
            Some(rest) if len > 0 => files::write_atomic(&self.queue(), rest),
            _ => Ok(()),
        }
    }
}

/// The tree's address and the folder in it, from `settings.toml`.
fn parts(id: &str) -> (&str, &'static str) {
    match id.strip_suffix("#Brisa") {
        Some(tree) => (tree, sync::FOLDER_NAME),
        None => (id, ""),
    }
}

/// `pixel-9-1a2b` → `pixel-9`.
fn without_suffix(device: &str) -> &str {
    device.rsplit_once('-').map_or(device, |(name, _)| name)
}

fn is_doc(entry: &StoreEntry) -> bool {
    !entry.dir && (entry.name == sync::SETTINGS_FILE || entry.name == sync::SOURCES_FILE)
}

/// Where Brisa's files are or go: in the chosen folder itself, or in
/// `Brisa` in it; and whether there are any.
fn look(
    store: &dyn SyncStore,
    name: &str,
) -> std::result::Result<(&'static str, bool), StoreError> {
    let top = store.list(String::new())?.ok_or(StoreError::NoAnswer)?;
    if top.iter().any(is_doc) {
        return Ok(("", true));
    }
    if name.eq_ignore_ascii_case(sync::FOLDER_NAME) {
        return Ok(("", false));
    }
    let sub = sync::FOLDER_NAME;
    let there = top.iter().any(|e| e.dir && e.name == sub);
    let inside = if there { store.list(sub.into())? } else { None };
    Ok((sub, inside.iter().flatten().any(is_doc)))
}

#[uniffi::export]
impl Brisa {
    pub fn sync_info(&self) -> SyncInfo {
        let state = self.state();
        let sync = &state.sync;
        let on = !state.settings.sync.folder.is_empty();
        SyncInfo {
            on,
            asking: sync.asking.is_some(),
            place: sync
                .asking
                .as_ref()
                .map_or(&sync.link.name, |c| &c.name)
                .clone(),
            device: without_suffix(&state.settings.sync.device).into(),
            last: match sync.last {
                0 => t!("sync_app.never").into(),
                at => t!("sync_app.last", time = brisa_core::time::clock(at)),
            },
            problem: sync.problem.clone(),
        }
    }

    /// The address of the chosen folder, to reach it again after a start
    /// ([`Brisa::sync_attach`]).
    pub fn sync_address(&self) -> Option<String> {
        let state = self.state();
        let id = &state.settings.sync.folder;
        (!id.is_empty()).then(|| parts(id).0.to_string())
    }

    /// After a start: how to reach the sync folder.
    pub fn sync_attach(&self, store: Arc<dyn SyncStore>) {
        let mut state = self.state();
        let id = state.settings.sync.folder.clone();
        if id.is_empty() {
            return;
        }
        let state_dir = sync::state_dir(&state.sync.data_dir);
        let sub = parts(&id).1;
        let store = Arc::new(Inside { store, sub });
        let folder = Folder::far(&id, store.clone(), &state_dir);
        state.sync.store = Some(store);
        state.sync.last = sync::Stand::load(&state.sync.data_dir, folder.root()).last;
        state.sync.folder = Some(folder);
    }

    /// The user chose a folder: `address` as Android gave it, `name` as it
    /// shows, `device` the phone's name.
    pub fn sync_choose(
        &self,
        store: Arc<dyn SyncStore>,
        address: String,
        name: String,
        device: String,
    ) -> Result<Chosen> {
        let mut logs = lock(&self.syncing);
        let fail = |e: StoreError| e.to_string();
        let (mut sub, mut has_data) = look(&*store, &name).map_err(fail)?;
        if !has_data {
            // Empty – or without a network. Making a folder tells which;
            // then look once more.
            let dir = Inside {
                store: store.clone(),
                sub,
            }
            .path(sync::logs::READ_DIR);
            store.make_dir(dir).map_err(fail)?;
            (sub, has_data) = look(&*store, &name).map_err(fail)?;
        }
        let id = if sub.is_empty() {
            address
        } else {
            format!("{address}#{sub}")
        };
        let mut state = self.state();
        let choice = Choice {
            store: Arc::new(Inside { store, sub }),
            id,
            name,
            device,
        };
        state.sync.problem = None;
        if has_data {
            state.sync.asking = Some(choice);
            return Ok(Chosen::Ask);
        }
        drop(state);
        self.connect(&mut logs, choice, "")?;
        Ok(Chosen::On)
    }

    /// „Übernehmen“ (`adopt`) or „Zusammenführen“; then sync.
    pub fn sync_answer(&self, adopt: bool) -> Result<()> {
        let mut logs = lock(&self.syncing);
        let Some(choice) = self.state().sync.asking.take() else {
            return Ok(());
        };
        self.connect(&mut logs, choice, if adopt { "adopt" } else { "merge" })
    }

    /// „Nicht jetzt“, or off: the files stay in the folder.
    pub fn sync_off(&self) -> Result<()> {
        // A pass that runs ends first; it would write its memory again.
        let mut logs = lock(&self.syncing);
        if self.state().sync.asking.take().is_some() {
            return Ok(());
        }
        self.keep(|s| s.sync.folder.clear())?;
        *logs = Logs::default();
        let mut state = self.state();
        let sync = &mut state.sync;
        sync::forget(&sync.data_dir);
        sync.store = None;
        sync.folder = None;
        sync.link = Link::default();
        sync.touched.clear();
        sync.last = 0;
        sync.problem = None;
        Ok(())
    }

    /// Another name for this device, for its files from now on.
    pub fn sync_rename(&self, device: String) -> Result<()> {
        let _one = lock(&self.syncing);
        let name = sync::clean_device(&device);
        if name.is_empty() || name == without_suffix(&self.state().settings.sync.device) {
            return Ok(());
        }
        self.keep(|s| s.sync.device = sync::new_device_named(&name))
    }

    /// One sync with the folder; nothing if there is none. What is wrong
    /// with it stands in [`Brisa::sync_info`].
    pub fn sync_now(&self) -> Result<Synced> {
        let mut logs = lock(&self.syncing);
        let mut synced = Synced::default();
        match self.sync_pass(&mut logs, &mut synced) {
            Ok(problem) => self.state().sync.problem = problem,
            Err(e) => self.state().sync.problem = Some(e),
        }
        Ok(synced)
    }
}

impl Brisa {
    /// The chosen folder becomes the sync folder.
    fn connect(&self, logs: &mut Logs, choice: Choice, mode: &str) -> Result<()> {
        self.keep(|s| {
            s.sync.folder = choice.id.clone();
            if s.sync.device.is_empty() {
                s.sync.device = sync::new_device_named(&choice.device);
            }
        })?;
        let mut state = self.state();
        let sync = &mut state.sync;
        // Another folder: start from nothing.
        sync::forget(&sync.data_dir);
        sync.link = Link {
            name: choice.name,
            mode: mode.into(),
            // „Übernehmen“: the folder's state counts. What a new app marked
            // as read by itself (old articles at the first fetch) must not
            // become read on every device.
            initial: mode != "adopt",
        };
        sync.link.save(&sync.data_dir)?;
        let state_dir = sync::state_dir(&sync.data_dir);
        sync.folder = Some(Folder::far(&choice.id, choice.store.clone(), &state_dir));
        sync.store = Some(choice.store);
        *logs = Logs::default();
        sync.touched.clear();
        sync.last = 0;
        sync.problem = None;
        Ok(())
    }

    /// The first problem, if any; `Err`: nothing was done.
    fn sync_pass(
        &self,
        logs: &mut Logs,
        synced: &mut Synced,
    ) -> std::result::Result<Option<String>, String> {
        let mut db = Db::open(&self.db_path)?;
        for _ in 0..TRIES {
            let (folder, data_dir, link, local, times, generation) = {
                let state = self.state();
                let sync = &state.sync;
                let Some(folder) = sync.folder.clone() else {
                    return Ok(None);
                };
                (
                    folder,
                    sync.data_dir.clone(),
                    sync.link.clone(),
                    state.settings.clone(),
                    (sync.settings_at, sync.sources_at),
                    sync.generation,
                )
            };
            let mode = link.mode();
            let plan = sync::plan(
                &folder,
                &data_dir,
                &db,
                &sync::Local {
                    settings: &local,
                    settings_at: times.0,
                    sources_at: times.1,
                },
                mode,
            );
            if !plan.reached() {
                return Ok(plan.problems.first().cloned());
            }
            if mode == Mode::Normal && sync::is_unknown(&folder, &data_dir) {
                self.ask_again();
                return Ok(None);
            }
            // From here on this device has the folder's state.
            {
                let mut state = self.state();
                if state.sync.generation != generation {
                    // Changed here meanwhile: once more with the new state.
                    continue;
                }
                let state = &mut *state;
                if let Some(new) = &plan.settings {
                    settings::save(&self.settings_path, new)?;
                    state.settings = new.clone();
                    synced.changed = true;
                }
                if let Some(list) = &plan.sources {
                    let applied = sync::list::apply(&mut db, list)?;
                    let mut renamed = state.settings.clone();
                    if sync::follow_renames(&mut renamed, &applied.renamed) {
                        settings::save(&self.settings_path, &renamed)?;
                        state.settings = renamed;
                    }
                    synced.changed |= applied.changed;
                    synced.new_sources |= applied.added > 0;
                }
            }
            return self.sync_files(logs, synced, &mut db, &folder, &data_dir, &plan, link);
        }
        // The user is busy; the next sync comes soon.
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_files(
        &self,
        logs: &mut Logs,
        synced: &mut Synced,
        db: &mut Db,
        folder: &Folder,
        data_dir: &Path,
        plan: &sync::Plan,
        mut link: Link,
    ) -> std::result::Result<Option<String>, String> {
        let now = brisa_core::now();
        let mut problems = plan.problems.clone();
        problems.extend(sync::commit(plan, data_dir, now));
        let (events, waiting, device, ai) = {
            let mut state = self.state();
            state.sync.touched.clear();
            let (events, waiting) = state.sync.waiting();
            let settings = &state.settings;
            (
                events,
                waiting,
                settings.sync.device.clone(),
                settings.ai.clone(),
            )
        };
        let report = sync::run_logs(
            logs,
            db,
            &LogJob {
                root: folder.clone(),
                data_dir,
                device: &device,
                events: &events,
                initial: link.initial,
                ai: &ai,
                now,
            },
        );
        let mut state = self.state();
        // Articles touched here meanwhile keep what the user did.
        let updates: Vec<(i64, bool)> = report
            .read_updates
            .into_iter()
            .filter(|(id, _)| !state.sync.touched.contains(id))
            .collect();
        sync::logs::apply_reads(db, &updates)?;
        synced.changed |= !updates.is_empty() || report.ai_imported > 0 || report.colors_changed;
        if report.ai_imported > 0 && state.empty {
            // As after a refresh: an empty wall has nothing to hold still.
            let state = &mut *state;
            state.hold.renew(now, &state.settings.mix, true);
        }
        if !report.events_lost {
            state.sync.done(waiting)?;
        }
        problems.extend(report.problems);
        // An answer counts until it was carried out, and not once more: that
        // would undo what changes here from now on.
        if plan.complete() {
            link.mode.clear();
        }
        if !report.events_lost {
            link.initial = false;
        }
        if link != state.sync.link {
            link.save(data_dir)?;
            state.sync.link = link;
        }
        if folder.trouble().is_none() {
            state.sync.last = now;
        }
        Ok(problems.into_iter().next())
    }

    /// The folder was taken for a new one and is not: the user has to say.
    fn ask_again(&self) {
        let mut state = self.state();
        let Some(store) = state.sync.store.clone() else {
            return;
        };
        state.sync.asking = Some(Choice {
            store,
            id: state.settings.sync.folder.clone(),
            name: state.sync.link.name.clone(),
            device: String::new(),
        });
    }
}
