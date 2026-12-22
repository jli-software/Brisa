//! The sync folder (0.7.0): what the user sets up, as files in a folder of
//! their choice (kDrive, OneDrive, Dropbox, Nextcloud …), so every device
//! has the same state. The cloud moves the files; Brisa reads and writes
//! them.
//!
//! In the chosen place Brisa keeps a folder `Brisa/`:
//!
//! - `einstellungen.toml`: the settings as in `settings.toml` (only what
//!   differs from the defaults), without this device's own part (`[sync]`).
//! - `quellen.toml`: categories and sources (see [`list`]).
//! - `gelesen/<gerät>-JJJJ-MM.txt`, `ki/<gerät>-JJJJ-MM.jsonl`: read status
//!   and AI results, each device only its own files (see [`logs`]).
//! - `farben/<gerät>.txt`: the colors and their names, each device only
//!   its own file (stage 28, see [`colors`]).
//! - `konflikte/`: the cloud's conflict copies after Brisa merged them,
//!   kept [`CONFLICT_KEEP_DAYS`] days.
//!
//! Never in the folder: the AI key (system keyring), articles, images.
//!
//! The two shared files are merged three ways ([`merge`]): this device's
//! state, the folder's, and the state of the last sync, which each device
//! keeps in its data folder (`sync/`). A change on one side wins; the same
//! thing changed on both sides: the newer change, with a note. A file Brisa
//! cannot read (broken, too large, from a newer version) is left alone and
//! named as a problem; this device keeps its state.
//!
//! One sync runs in three steps, so the interface never waits for the
//! cloud folder: [`plan`] (background: read and merge), the interface
//! applies the result to its database and settings, [`commit`] and
//! [`Logs`] (background: write the files, read status and AI results).

pub mod colors;
pub mod files;
pub mod list;
pub mod logs;
pub mod merge;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use list::SourceList;
pub use logs::{LogReport, Logs, ReadEvent};
use merge::Flat;

use crate::db::Db;
use crate::settings::{self, AiSettings, Settings};

/// The folder Brisa creates in the chosen place.
pub const FOLDER_NAME: &str = "Brisa";
pub const SETTINGS_FILE: &str = "einstellungen.toml";
pub const SOURCES_FILE: &str = "quellen.toml";
/// Version of the files' format; a newer one is left alone.
pub const FORMAT: i64 = 1;
/// Brisa looks at the folder this often (and at the start, when the
/// window gets the focus, after each change).
pub const TICK: Duration = Duration::from_secs(120);
/// Merged conflict copies are kept this long.
pub const CONFLICT_KEEP_DAYS: i64 = 30;

/// A device name as it may stand in a file name: lower case letters,
/// digits and dashes, at most 32 characters.
pub fn clean_device(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-')
        .chars()
        .take(32)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

/// The computer's name as the system gives it.
#[cfg(feature = "desktop")]
fn host_name() -> String {
    let from_env = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|h| !h.trim().is_empty());
    let name = from_env.or_else(|| {
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("scutil");
            c.args(["--get", "LocalHostName"]);
            c
        } else {
            std::process::Command::new("hostname")
        };
        cmd.output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    });
    name.unwrap_or_default()
}

/// A device's name without the network part, as it may stand in a file
/// name (`Mac-mini.local` → `mac-mini`).
fn short_device(name: &str) -> String {
    let short = name.split('.').next().unwrap_or_default();
    let clean: String = clean_device(short).chars().take(24).collect();
    let clean = clean.trim_end_matches('-').to_string();
    if clean.is_empty() {
        "geraet".into()
    } else {
        clean
    }
}

/// A new name for this device, from the computer's name (see
/// [`new_device_named`]).
#[cfg(feature = "desktop")]
pub fn new_device() -> String {
    new_device_named(&host_name())
}

/// A new name for a device called `name` (on Android the app knows it):
/// the name and four random hex digits (`mac-mini-3f2a`), so two of the
/// same name stay apart.
pub fn new_device_named(name: &str) -> String {
    use sha2::Digest as _;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let seed = format!("{nanos}-{}-{:p}", std::process::id(), &nanos);
    let hash = sha2::Sha256::digest(seed.as_bytes());
    format!("{}-{:02x}{:02x}", short_device(name), hash[0], hash[1])
}

/// The `Brisa` folder for the place the user chose: the place itself if it
/// is one already (its name, or Brisa's files in it), else `Brisa` in it.
pub fn folder_for(chosen: &Path) -> PathBuf {
    let is_brisa = chosen
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(FOLDER_NAME));
    if is_brisa || has_data(chosen) {
        chosen.to_path_buf()
    } else {
        chosen.join(FOLDER_NAME)
    }
}

/// The folder has Brisa's files already (another device set it up).
pub fn has_data(root: &Path) -> bool {
    root.join(SETTINGS_FILE).is_file() || root.join(SOURCES_FILE).is_file()
}

/// How a sync merges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Against the state of the last sync (the first device: none).
    Normal,
    /// Setting up a further device, „Übernehmen“: this device gets what is
    /// in the folder; its own sources the folder lacks go.
    Adopt,
    /// Setting up, „Zusammenführen“: both together; where both have the
    /// same thing set differently, the folder's wins.
    Merge,
}

// ---- This device's memory of the last sync ------------------------------------

/// `<data folder>/sync/`: the files as they were after the last sync, and
/// [`Stand`].
pub fn state_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("sync")
}

/// What a device remembers about its sync folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stand {
    /// The folder the rest belongs to.
    pub folder: String,
    /// When the last sync finished.
    pub last: i64,
    /// AI results until this time are in the folder.
    pub ai_since: i64,
}

impl Stand {
    fn path(data_dir: &Path) -> PathBuf {
        state_dir(data_dir).join("stand.toml")
    }

    /// The memory for `root`; another folder (or none): empty.
    pub fn load(data_dir: &Path, root: &Path) -> Stand {
        std::fs::read_to_string(Self::path(data_dir))
            .ok()
            .and_then(|t| toml::from_str::<Stand>(&t).ok())
            .filter(|s| Path::new(&s.folder) == root)
            .unwrap_or_else(|| Stand {
                folder: root.display().to_string(),
                ..Stand::default()
            })
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let text = toml::to_string(self).unwrap_or_default();
        files::write_atomic(&Self::path(data_dir), &text)
    }
}

/// Sync switched off: this device forgets the last state (the files in the
/// folder stay).
pub fn forget(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(state_dir(data_dir));
}

/// The base of a file: as it was after the last sync with `root`.
fn base_path(data_dir: &Path, file: &str) -> PathBuf {
    state_dir(data_dir).join(format!("basis-{file}"))
}

fn read_base(data_dir: &Path, root: &Path, file: &str) -> Option<String> {
    let stand: Option<Stand> = std::fs::read_to_string(Stand::path(data_dir))
        .ok()
        .and_then(|t| toml::from_str(&t).ok());
    if stand.is_none_or(|s| Path::new(&s.folder) != root) {
        return None;
    }
    std::fs::read_to_string(base_path(data_dir, file)).ok()
}

// ---- The two shared files ---------------------------------------------------------

/// The table of a file: `format` checked and removed.
fn doc_table(text: &str, file: &str) -> Result<toml::Table, String> {
    let mut table: toml::Table = toml::from_str(text)
        .map_err(|e| crate::t!("file.broken", file = file, error = e.message().trim()))?;
    match table.remove("format") {
        None => {}
        Some(toml::Value::Integer(n)) if n <= FORMAT => {}
        Some(toml::Value::Integer(n)) => {
            return Err(crate::t!("sync.newer_format", file = file, format = n));
        }
        Some(_) => return Err(crate::t!("sync.format_not_number", file = file)),
    }
    Ok(table)
}

/// The synced part of the settings as a table: all but `[sync]`, the
/// interface language, start view and sidebar, and the AI provider with
/// its Codex model (this device's own).
fn settings_table(settings: &Settings) -> toml::Table {
    let mut s = settings.clone();
    s.sync = Default::default();
    s.view.language = String::new();
    s.view.start = String::new();
    s.view.sidebar = false;
    s.ai.provider = String::new();
    s.ai.codex_model = String::new();
    s.github.platforms = Vec::new();
    s.ticker.interval_min = settings::DEFAULT_TICKER_MIN;
    s.notify = Default::default();
    toml::from_str(&settings::to_toml(&s)).unwrap_or_default()
}

/// Keys per device, never merged (a folder written by hand may have
/// them): `view.language` (0.8.0), `ai.provider` and `ai.codex_model`
/// (0.9.0: not every device has Codex signed in), `view.start` and
/// `view.sidebar` (0.10.0: the screen decides), `github.platforms`
/// (0.18.0: a Mac wants Mac programs), `ticker.interval_min` and all of
/// `notify` (0.20.0: one device notifies, another stays quiet).
fn is_device_only(key: &[String]) -> bool {
    key.first().is_some_and(|a| a == "notify")
        || matches!(
            key,
            [a, b] if (a == "view" && (b == "language" || b == "start" || b == "sidebar"))
                || (a == "ai" && (b == "provider" || b == "codex_model"))
                || (a == "github" && b == "platforms")
                || (a == "ticker" && b == "interval_min")
        )
}

fn settings_flat(table: &toml::Table) -> Flat {
    let mut flat = merge::flatten(table);
    flat.retain(|k, _| k.first().is_none_or(|k| k != "sync") && !is_device_only(k));
    flat
}

/// A key this version does not know (or a default value): it stays in the
/// file as it is.
fn unknown(path: &[String], value: &toml::Value) -> bool {
    let mut one = Flat::new();
    one.insert(path.to_vec(), value.clone());
    let text = toml::to_string(&merge::unflatten(&one)).unwrap_or_default();
    match settings::parse(&text) {
        Ok(s) => !merge::flatten(&settings_table(&s)).contains_key(path),
        Err(_) => true,
    }
}

/// This device's settings as the merge sees them: with the keys of later
/// versions from the last sync.
fn local_flat(settings: &Settings, base: &Flat) -> Flat {
    let mut out = merge::flatten(&settings_table(settings));
    for (k, v) in base {
        if !out.contains_key(k) && unknown(k, v) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// Merged keys → checked settings, and the keys as they go into the file.
fn normalize(flat: &Flat) -> Result<(Settings, Flat), String> {
    let text = toml::to_string(&merge::unflatten(flat)).unwrap_or_default();
    let settings = settings::parse(&text)?;
    let mut out = merge::flatten(&settings_table(&settings));
    for (k, v) in flat {
        if !out.contains_key(k) && unknown(k, v) {
            out.insert(k.clone(), v.clone());
        }
    }
    Ok((settings, out))
}

fn settings_text(flat: &Flat) -> String {
    let body = toml::to_string(&merge::unflatten(flat)).unwrap_or_default();
    format!(
        "# Brisa: Einstellungen, die auf allen Geräten gelten (wie settings.toml,\n\
         # nur was vom Standard abweicht). Von Hand änderbar.\n\
         # Brisa: settings for every device (as settings.toml, only what differs\n\
         # from the defaults). May be edited by hand.\n\
         format = {FORMAT}\n\n{body}"
    )
}

/// Reads a shared file of the folder: `Ok(None)` missing, `Err` unusable.
fn read_remote(path: &Path) -> Result<Option<(String, i64)>, String> {
    Ok(files::read_limited(path, files::MAX_DOC_BYTES)?
        .map(|text| (text, files::modified(path).unwrap_or(0))))
}

/// A file to write into the folder and, once it is there, the base.
#[derive(Debug, Clone, Default)]
struct DocOut {
    write: Option<(PathBuf, String)>,
    base: Option<(PathBuf, String)>,
    /// Merged conflict copies: to `konflikte/` once written.
    copies: Vec<PathBuf>,
}

/// What a sync found, for the interface to apply, then [`commit`].
#[derive(Debug, Clone, Default)]
pub struct Plan {
    root: PathBuf,
    /// New settings for this device (its `[sync]` part unchanged).
    pub settings: Option<Settings>,
    /// The categories and sources as they should be ([`list::apply`]).
    pub sources: Option<SourceList>,
    /// What a conflict decided, in plain words.
    pub notes: Vec<String>,
    /// What went wrong; this device keeps its state there.
    pub problems: Vec<String>,
    docs: Vec<DocOut>,
}

/// What this device has now.
pub struct Local<'a> {
    pub settings: &'a Settings,
    /// When the settings last changed here.
    pub settings_at: i64,
    /// When categories or sources last changed here.
    pub sources_at: i64,
}

/// Reads the folder and merges it with this device's state (background).
pub fn plan(root: &Path, data_dir: &Path, db: &Db, local: &Local, mode: Mode) -> Plan {
    let mut plan = Plan {
        root: root.to_path_buf(),
        ..Plan::default()
    };
    if !root.is_dir() {
        plan.problems
            .push(crate::t!("sync.folder_missing", folder = root.display()));
        return plan;
    }
    let out = plan_settings(root, data_dir, local, mode, &mut plan);
    plan.docs.push(out);
    match plan_sources(root, data_dir, db, local, mode, &mut plan) {
        Ok(out) => plan.docs.push(out),
        Err(e) => plan.problems.push(e),
    }
    plan
}

fn winner(prefer_local: bool) -> &'static str {
    if prefer_local {
        crate::t!("sync.kept_here")
    } else {
        crate::t!("sync.taken_from_other")
    }
}

fn plan_settings(
    root: &Path,
    data_dir: &Path,
    local: &Local,
    mode: Mode,
    plan: &mut Plan,
) -> DocOut {
    let mut out = DocOut::default();
    let path = root.join(SETTINGS_FILE);
    let parse = |text: &str| -> Result<Flat, String> {
        let table = doc_table(text, SETTINGS_FILE)?;
        let text = toml::to_string(&table).unwrap_or_default();
        settings::parse(&text)
            .map_err(|e| crate::t!("file.broken", file = SETTINGS_FILE, error = e))?;
        Ok(settings_flat(&table))
    };
    let base: Option<Flat> = match mode {
        Mode::Normal => read_base(data_dir, root, SETTINGS_FILE).and_then(|t| parse(&t).ok()),
        _ => None,
    };
    let (remote, remote_at) = match read_remote(&path) {
        Ok(Some((text, at))) => match parse(&text) {
            Ok(flat) => (Some(flat), at),
            Err(e) => {
                plan.problems
                    .push(crate::t!("sync.yours_stays", problem = e));
                return out;
            }
        },
        Ok(None) => (None, 0),
        Err(e) => {
            plan.problems
                .push(crate::t!("sync.yours_stays", problem = e));
            return out;
        }
    };
    let base_flat = base.clone().unwrap_or_default();
    let mine = local_flat(local.settings, &base_flat);
    let mut merged = match (&remote, mode) {
        // Missing: nobody changed it there (it may not have arrived yet).
        (None, _) => mine.clone(),
        (Some(r), Mode::Adopt) => r.clone(),
        (Some(r), _) => {
            let prefer_local = mode == Mode::Normal && local.settings_at > remote_at;
            let (m, conflicts) = merge::merge_flat(&base_flat, &mine, r, prefer_local);
            for key in conflicts {
                plan.notes.push(crate::t!(
                    "sync.setting_note",
                    setting = key.join("."),
                    note = winner(prefer_local)
                ));
            }
            m
        }
    };
    for copy in files::conflict_copies(root, SETTINGS_FILE) {
        let parsed = files::read_limited(&copy, files::MAX_DOC_BYTES)
            .and_then(|t| parse(&t.unwrap_or_default()));
        match parsed {
            Ok(flat) => {
                let newer = files::modified(&copy).unwrap_or(0) > remote_at;
                let (m, conflicts) = merge::merge_flat(&base_flat, &merged, &flat, !newer);
                for key in conflicts {
                    plan.notes.push(crate::t!(
                        "sync.copy_setting_note",
                        setting = key.join("."),
                        note = if newer {
                            crate::t!("sync.from_copy")
                        } else {
                            crate::t!("sync.stays")
                        }
                    ));
                }
                merged = m;
                out.copies.push(copy);
            }
            Err(e) => plan.problems.push(crate::t!(
                "sync.copy_problem",
                file = files::name(&copy),
                error = e
            )),
        }
    }
    let (mut settings, merged) = match normalize(&merged) {
        Ok(v) => v,
        Err(e) => {
            plan.problems.push(crate::t!(
                "sync.yours_stays",
                problem = format!("{SETTINGS_FILE}: {e}")
            ));
            return DocOut::default();
        }
    };
    settings.sync = local.settings.sync.clone();
    settings.view.language = local.settings.view.language.clone();
    settings.ai.provider = local.settings.ai.provider.clone();
    settings.ai.codex_model = local.settings.ai.codex_model.clone();
    settings.github.platforms = local.settings.github.platforms.clone();
    settings.ticker.interval_min = local.settings.ticker.interval_min;
    settings.notify = local.settings.notify.clone();
    if settings != *local.settings {
        plan.settings = Some(settings);
    }
    let text = settings_text(&merged);
    if remote.as_ref() != Some(&merged) || !out.copies.is_empty() {
        out.write = Some((path, text.clone()));
    }
    out.base = Some((base_path(data_dir, SETTINGS_FILE), text));
    out
}

fn plan_sources(
    root: &Path,
    data_dir: &Path,
    db: &Db,
    local: &Local,
    mode: Mode,
    plan: &mut Plan,
) -> Result<DocOut, String> {
    let mut out = DocOut::default();
    let path = root.join(SOURCES_FILE);
    let parse = |text: &str, problems: &mut Vec<String>| -> Result<SourceList, String> {
        let table = doc_table(text, SOURCES_FILE)?;
        SourceList::from_table(table, problems)
            .map_err(|e| crate::t!("file.broken", file = SOURCES_FILE, error = e))
    };
    let base = match mode {
        Mode::Normal => {
            read_base(data_dir, root, SOURCES_FILE).and_then(|t| parse(&t, &mut Vec::new()).ok())
        }
        _ => None,
    }
    .unwrap_or_default();
    let mut problems = Vec::new();
    let remote = match read_remote(&path) {
        Ok(Some((text, at))) => match parse(&text, &mut problems) {
            Ok(list) => Some((list, at)),
            Err(e) => {
                plan.problems
                    .push(crate::t!("sync.yours_stays", problem = e));
                return Ok(out);
            }
        },
        Ok(None) => None,
        Err(e) => {
            plan.problems
                .push(crate::t!("sync.yours_stays", problem = e));
            return Ok(out);
        }
    };
    for p in problems {
        plan.problems.push(format!("{SOURCES_FILE}: {p}"));
    }
    let mine =
        SourceList::from_db(db, &base).map_err(|e| crate::t!("error.database", error = e))?;
    let remote_at = remote.as_ref().map(|(_, at)| *at).unwrap_or(0);
    let mut merged = match (&remote, mode) {
        (None, _) => mine.clone(),
        (Some((r, _)), Mode::Adopt) => r.clone(),
        (Some((r, at)), _) => {
            let prefer_local = mode == Mode::Normal && local.sources_at > *at;
            let (m, notes) = merge::merge_sources(&base, &mine, r, prefer_local);
            plan.notes.extend(notes);
            m
        }
    };
    for copy in files::conflict_copies(root, SOURCES_FILE) {
        let mut problems = Vec::new();
        let parsed = files::read_limited(&copy, files::MAX_DOC_BYTES)
            .and_then(|t| parse(&t.unwrap_or_default(), &mut problems));
        match parsed {
            Ok(list) => {
                let newer = files::modified(&copy).unwrap_or(0) > remote_at;
                let (m, notes) = merge::merge_sources(&base, &merged, &list, !newer);
                plan.notes.extend(
                    notes
                        .into_iter()
                        .map(|n| crate::t!("sync.copy_note", note = n)),
                );
                merged = m;
                out.copies.push(copy);
            }
            Err(e) => plan.problems.push(crate::t!(
                "sync.copy_problem",
                file = files::name(&copy),
                error = e
            )),
        }
    }
    let merged = merged.sanitized(&mut Vec::new());
    if merged.plain() != mine.plain() {
        plan.sources = Some(merged.clone());
    }
    let text = merged.to_text();
    if remote.as_ref().map(|(r, _)| r) != Some(&merged) || !out.copies.is_empty() {
        out.write = Some((path, text.clone()));
    }
    out.base = Some((base_path(data_dir, SOURCES_FILE), text));
    Ok(out)
}

/// Writes the merged files into the folder and remembers them as the base
/// (background, after the interface applied the plan). Returns problems.
pub fn commit(plan: &Plan, data_dir: &Path, now: i64) -> Vec<String> {
    let mut problems = Vec::new();
    let root = &plan.root;
    for doc in &plan.docs {
        if let Some((path, text)) = &doc.write
            && let Err(e) = files::write_atomic(path, text)
        {
            // Not in the folder: no new base, the next sync tries again.
            problems.push(e);
            continue;
        }
        if let Some((path, text)) = &doc.base
            && let Err(e) = files::write_atomic(path, text)
        {
            problems.push(e);
        }
        for copy in &doc.copies {
            if let Err(e) = files::move_to_conflicts(root, copy, now) {
                problems.push(e);
            }
        }
    }
    files::delete_older(
        &files::conflicts_dir(root),
        now - CONFLICT_KEEP_DAYS * 86_400,
        false,
    );
    files::delete_older(root, now - 86_400, true);
    let mut stand = Stand::load(data_dir, root);
    stand.last = now;
    if let Err(e) = stand.save(data_dir) {
        problems.push(e);
    }
    problems
}

/// What the device files need for one pass.
pub struct LogJob<'a> {
    pub root: &'a Path,
    pub data_dir: &'a Path,
    pub device: &'a str,
    /// Read changes on this device since the last pass.
    pub events: &'a [ReadEvent],
    /// Setting up: this device's read articles go into the folder too.
    pub initial: bool,
    pub ai: &'a AiSettings,
    pub now: i64,
}

/// Read status and AI results: this device's into the folder, the others'
/// out of it (background).
pub fn run_logs(logs: &mut Logs, db: &Db, job: &LogJob) -> LogReport {
    let mut report = LogReport::default();
    let root = job.root;
    if job.device.is_empty() {
        report.problems.push(crate::t!("sync.no_device").into());
        return report;
    }
    if job.initial
        && let Err(e) = logs.write_initial_reads(root, job.device, db, job.now)
    {
        report.problems.push(e);
    }
    if let Err(e) = logs.write_reads(root, job.device, db, job.events) {
        report.problems.push(e);
    }
    logs.scan(root, &mut report.problems);
    match logs.read_updates(db, job.now) {
        Ok(u) => report.read_updates = u,
        Err(e) => report.problems.push(e),
    }
    match logs.import_ai(db, job.ai, job.now) {
        Ok(n) => report.ai_imported = n,
        Err(e) => report.problems.push(e),
    }
    let mut stand = Stand::load(job.data_dir, root);
    let since = stand.ai_since.max(job.now - logs::KEEP_DAYS * 86_400);
    match logs.export_ai(root, job.device, db, since, job.now) {
        Ok((n, newest)) => {
            report.ai_exported = n;
            if newest > stand.ai_since {
                stand.ai_since = newest;
                if let Err(e) = stand.save(job.data_dir) {
                    report.problems.push(e);
                }
            }
        }
        Err(e) => report.problems.push(e),
    }
    logs.prune(root, job.now);
    report.colors_changed = logs
        .colors
        .run(root, job.device, db, &mut report.problems)
        .changed;
    report
}

/// What one whole sync did ([`run`]).
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub settings_changed: bool,
    pub sources: list::Applied,
    pub notes: Vec<String>,
    pub problems: Vec<String>,
    pub logs: LogReport,
}

/// One whole sync in one go: plan, apply, commit, device files. The app
/// runs the same steps split up (it applies on its own thread); tests and
/// tools use this.
#[allow(clippy::too_many_arguments)]
pub fn run(
    root: &Path,
    data_dir: &Path,
    settings_path: &Path,
    db: &mut Db,
    settings: &mut Settings,
    logs: &mut Logs,
    events: &[ReadEvent],
    times: (i64, i64),
    mode: Mode,
    initial: bool,
    now: i64,
) -> Report {
    let plan = plan(
        root,
        data_dir,
        db,
        &Local {
            settings,
            settings_at: times.0,
            sources_at: times.1,
        },
        mode,
    );
    let mut report = Report {
        notes: plan.notes.clone(),
        problems: plan.problems.clone(),
        ..Report::default()
    };
    if let Some(new) = &plan.settings {
        if let Err(e) = settings::save(settings_path, new) {
            report.problems.push(e);
            return report;
        }
        *settings = new.clone();
        report.settings_changed = true;
    }
    if let Some(list) = &plan.sources {
        match list::apply(db, list) {
            Ok(applied) => {
                follow_renames(settings, &applied.renamed);
                if !applied.renamed.is_empty()
                    && let Err(e) = settings::save(settings_path, settings)
                {
                    report.problems.push(e);
                }
                report.sources = applied;
            }
            Err(e) => {
                report.problems.push(e);
                return report;
            }
        }
    }
    report.problems.extend(commit(&plan, data_dir, now));
    let device = settings.sync.device.clone();
    let job = LogJob {
        root,
        data_dir,
        device: &device,
        events,
        initial,
        ai: &settings.ai,
        now,
    };
    let logs_report = run_logs(logs, db, &job);
    if let Err(e) = logs::apply_reads(db, &logs_report.read_updates) {
        report.problems.push(e);
    }
    report.problems.extend(logs_report.problems.clone());
    report.logs = logs_report;
    report
}

/// Categories renamed by the folder take their settings along (unless the
/// folder's settings did that already).
pub fn follow_renames(settings: &mut Settings, renamed: &[(String, String)]) -> bool {
    let mut changed = false;
    for (old, new) in renamed {
        let ai = &mut settings.ai;
        if ai.categories.contains_key(old) && !ai.categories.contains_key(new) {
            ai.rename_category(old, new);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests;
