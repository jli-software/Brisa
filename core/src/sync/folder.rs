//! The sync folder as Brisa sees it: one interface for every access.
//!
//! On a desktop it is a folder of the file system that a cloud client keeps
//! in step ([`Folder`] from a path). On Android there are no paths into a
//! cloud folder, only another app's documents: the app hands in a
//! [`Store`], and [`Folder::far`] puts what those apps do not promise on top
//! (read in the source of the kDrive app, December 2026):
//!
//! - What is written goes up **later**; until then a read gives the old
//!   text. So a written file only counts once it was read back
//!   ([`Written::Later`]), and while one is on its way no second one is
//!   sent after it ([`WAIT_SECS`]).
//! - Appending may **replace** the file by the piece. So this device's own
//!   files (`gelesen/`, `ki/`, `farben/`) are kept whole in the data folder
//!   and go up whole ([`Folder::push`]).
//! - Without a network a folder may look **empty**. A folder that had files
//!   and has none now counts as out of reach, never as emptied.
//! - Every look costs a request: a folder is listed once per pass, and a
//!   file is loaded only when its size or time changed.
//!
//! Paths are whole ones (`root.join(…)`), so the callers are the same for
//! both.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::files;

/// So long a file sent may take to arrive before it is sent again.
pub const WAIT_SECS: i64 = 10 * 60;
/// Files older than this do not make an empty folder suspicious: other
/// devices delete old months.
const KNOWN_DAYS: i64 = 50;

/// A file or folder in a [`Store`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// 0 if the store does not know.
    pub len: u64,
    /// Unix seconds.
    pub modified: i64,
}

/// Another app's folder (Android). Names are relative to the `Brisa`
/// folder: `quellen.toml`, `gelesen/pixel-1a2b-2026-12.txt`; the folder
/// itself is `""`. Errors are texts for the user.
pub trait Store: Send + Sync {
    /// What is in a folder now; `None`: there is no such folder.
    fn list(&self, dir: &str) -> Result<Option<Vec<Entry>>, String>;
    fn read(&self, file: &str) -> Result<Vec<u8>, String>;
    /// The whole file, new or instead of the old one, with its folder. It
    /// may arrive later.
    fn write(&self, file: &str, bytes: &[u8]) -> Result<(), String>;
    /// Moves a file into the folder `dir`, as `name`.
    fn shift(&self, file: &str, dir: &str, name: &str) -> Result<(), String>;
    fn remove(&self, file: &str) -> Result<(), String>;
}

/// Whether a file is in the folder after writing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    There,
    /// On its way: what the folder has now is still the old one.
    Later,
}

/// A file of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub modified: i64,
}

/// The `Brisa` folder.
#[derive(Clone)]
pub struct Folder {
    root: PathBuf,
    far: Option<Arc<Far>>,
}

impl From<&Path> for Folder {
    fn from(root: &Path) -> Self {
        Folder {
            root: root.to_path_buf(),
            far: None,
        }
    }
}

impl From<&PathBuf> for Folder {
    fn from(root: &PathBuf) -> Self {
        root.as_path().into()
    }
}

impl From<&Folder> for Folder {
    fn from(folder: &Folder) -> Self {
        folder.clone()
    }
}

struct Far {
    store: Arc<dyn Store>,
    /// This device's own files, whole.
    own: PathBuf,
    /// The others' as loaded last.
    copies: PathBuf,
    memory_path: PathBuf,
    pass: Mutex<Pass>,
}

/// What one pass knows of the store.
#[derive(Default)]
struct Pass {
    lists: HashMap<String, Result<Option<Vec<Entry>>, String>>,
    memory: Memory,
    /// What went wrong first.
    trouble: Option<String>,
}

/// Kept in the data folder between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    copies: BTreeMap<String, Copy>,
    sent: BTreeMap<String, Sent>,
}

/// A loaded file, as it was listed then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Copy {
    len: u64,
    modified: i64,
    /// Loaded in the second it was written: it may have changed once more
    /// since without a sign, so it is loaded again.
    #[serde(default)]
    early: bool,
}

/// A file as written last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sent {
    at: i64,
    len: u64,
    hash: String,
}

impl Sent {
    fn new(bytes: &[u8]) -> Self {
        Sent {
            at: crate::now(),
            len: bytes.len() as u64,
            hash: hash(bytes),
        }
    }

    fn recent(&self) -> bool {
        (0..WAIT_SECS).contains(&(crate::now() - self.at))
    }
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `gelesen/x.txt` → (`gelesen`, `x.txt`).
fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

fn unreadable(path: &Path, e: impl std::fmt::Display) -> String {
    crate::t!("file.unreadable", file = files::name(path), error = e)
}

impl Far {
    fn pass(&self) -> MutexGuard<'_, Pass> {
        self.pass.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, pass: &Pass) {
        // Lost: a file is loaded or sent once more.
        let text = toml::to_string(&pass.memory).unwrap_or_default();
        let _ = files::write_atomic(&self.memory_path, &text);
    }

    fn list(&self, pass: &mut Pass, dir: &str) -> Result<Option<Vec<Entry>>, String> {
        if let Some(known) = pass.lists.get(dir) {
            return known.clone();
        }
        let in_dir = |rel: &String| split(rel).0 == dir;
        let listed = self.store.list(dir).and_then(|entries| {
            let empty = entries
                .as_ref()
                .is_none_or(|e| e.iter().all(|entry| entry.dir));
            let since = crate::now() - KNOWN_DAYS * 86_400;
            let had = pass
                .memory
                .copies
                .iter()
                .any(|(rel, copy)| in_dir(rel) && copy.modified > since);
            if empty && had {
                return Err(crate::t!("sync.no_answer").into());
            }
            Ok(entries)
        });
        match &listed {
            Err(e) => {
                pass.trouble.get_or_insert_with(|| e.clone());
            }
            Ok(entries) => {
                // Files that went: their copies, too.
                let there = |rel: &String| {
                    entries
                        .iter()
                        .flatten()
                        .any(|e| !e.dir && e.name == split(rel).1)
                };
                let gone: Vec<String> = pass
                    .memory
                    .copies
                    .keys()
                    .filter(|rel| in_dir(rel) && !there(rel))
                    .cloned()
                    .collect();
                for rel in &gone {
                    pass.memory.copies.remove(rel);
                    let _ = std::fs::remove_file(self.copies.join(rel));
                }
                if !gone.is_empty() {
                    self.save(pass);
                }
            }
        }
        pass.lists.insert(dir.to_string(), listed.clone());
        listed
    }

    fn entry(&self, pass: &mut Pass, rel: &str) -> Result<Option<Entry>, String> {
        let (dir, name) = split(rel);
        Ok(self
            .list(pass, dir)?
            .into_iter()
            .flatten()
            .find(|e| !e.dir && e.name == name))
    }

    /// The file on this device: its own whole one, or a copy loaded now if
    /// it changed. `None`: missing. Larger than `max`: its size.
    fn local(&self, rel: &str, max: u64) -> Result<Option<Result<PathBuf, u64>>, String> {
        let own = self.own.join(rel);
        if own.is_file() {
            return Ok(Some(Ok(own)));
        }
        let mut pass = self.pass();
        let Some(entry) = self.entry(&mut pass, rel)? else {
            return Ok(None);
        };
        if entry.len > max {
            return Ok(Some(Err(entry.len)));
        }
        let path = self.copies.join(rel);
        let now = Copy {
            len: entry.len,
            modified: entry.modified,
            early: false,
        };
        if pass.memory.copies.get(rel) == Some(&now) && path.is_file() {
            return Ok(Some(Ok(path)));
        }
        let bytes = self.store.read(rel)?;
        if (bytes.len() as u64) < entry.len {
            // Cut off on the way: half a list would look like deletions.
            return Err(crate::t!("sync.half", file = split(rel).1));
        }
        if bytes.len() as u64 > max {
            return Ok(Some(Err(bytes.len() as u64)));
        }
        files::write_bytes(&path, &bytes)?;
        let early = (crate::now() - entry.modified).abs() < 2;
        let copy = Copy { early, ..now };
        pass.memory.copies.insert(rel.to_string(), copy);
        self.save(&pass);
        Ok(Some(Ok(path)))
    }

    /// Writes a file into the store and remembers that it is on its way.
    fn send(&self, pass: &mut Pass, rel: &str, bytes: &[u8]) -> Result<(), String> {
        self.store.write(rel, bytes)?;
        pass.memory.sent.insert(rel.to_string(), Sent::new(bytes));
        self.save(pass);
        Ok(())
    }
}

impl Folder {
    /// The folder behind `store`; `id` names it (the address Android gave),
    /// `state` is this device's memory of it ([`super::state_dir`]).
    pub fn far(id: &str, store: Arc<dyn Store>, state: &Path) -> Folder {
        let memory_path = state.join("ordner.toml");
        let memory = std::fs::read_to_string(&memory_path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        Folder {
            root: PathBuf::from(id),
            far: Some(Arc::new(Far {
                store,
                own: state.join("eigene"),
                copies: state.join("ordner"),
                memory_path,
                pass: Mutex::new(Pass {
                    memory,
                    ..Pass::default()
                }),
            })),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_far(&self) -> bool {
        self.far.is_some()
    }

    /// A new pass: look at everything again.
    pub fn begin(&self) {
        if let Some(far) = &self.far {
            let mut pass = far.pass();
            pass.lists.clear();
            pass.trouble = None;
        }
    }

    /// What did not answer in this pass (never on a desktop).
    pub fn trouble(&self) -> Option<String> {
        self.far.as_ref().and_then(|far| far.pass().trouble.clone())
    }

    /// The name inside the folder, with `/`.
    fn rel(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// The folder can be used; else why not.
    pub fn check(&self) -> Result<(), String> {
        let there = match &self.far {
            None => self.root.is_dir(),
            Some(far) => far.list(&mut far.pass(), "")?.is_some(),
        };
        if there {
            Ok(())
        } else if self.is_far() {
            Err(crate::t!("sync.folder_gone").into())
        } else {
            Err(crate::t!(
                "sync.folder_missing",
                folder = self.root.display()
            ))
        }
    }

    /// The files in `dir` (a whole path); none if it is missing or does not
    /// answer (see [`Folder::trouble`]).
    pub fn list(&self, dir: &Path) -> Vec<Found> {
        let Some(far) = &self.far else {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return Vec::new();
            };
            return entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| Found {
                    modified: files::modified(&e.path()).unwrap_or(0),
                    path: e.path(),
                })
                .collect();
        };
        let rel = self.rel(dir);
        let entries = far.list(&mut far.pass(), &rel);
        let mut found: Vec<Found> = entries
            .ok()
            .flatten()
            .into_iter()
            .flatten()
            .filter(|e| !e.dir)
            .map(|e| Found {
                path: dir.join(e.name),
                modified: e.modified,
            })
            .collect();
        // Its own files, also before they arrived.
        for own in Folder::from(far.own.join(&rel).as_path()).list(&far.own.join(&rel)) {
            let path = dir.join(files::name(&own.path));
            match found.iter_mut().find(|f| f.path == path) {
                Some(there) => there.modified = own.modified,
                None => found.push(Found { path, ..own }),
            }
        }
        found
    }

    pub fn exists(&self, path: &Path) -> bool {
        match &self.far {
            None => path.exists(),
            Some(far) => {
                let rel = self.rel(path);
                far.own.join(&rel).is_file()
                    || far
                        .entry(&mut far.pass(), &rel)
                        .is_ok_and(|entry| entry.is_some())
            }
        }
    }

    /// Size of a file of a device; `None`: missing.
    pub fn len(&self, path: &Path) -> Result<Option<u64>, String> {
        let local = match &self.far {
            None => path.to_path_buf(),
            Some(far) => match far.local(&self.rel(path), files::MAX_LOG_BYTES)? {
                None => return Ok(None),
                Some(Err(len)) => return Ok(Some(len)),
                Some(Ok(local)) => local,
            },
        };
        match std::fs::metadata(local) {
            Ok(meta) => Ok(Some(meta.len())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(unreadable(path, e)),
        }
    }

    /// `len` bytes of a device's file from `start` on (fewer at its end).
    pub fn read_from(&self, path: &Path, start: u64, len: u64) -> Result<Vec<u8>, String> {
        let local = match &self.far {
            None => path.to_path_buf(),
            Some(far) => match far.local(&self.rel(path), files::MAX_LOG_BYTES)? {
                Some(Ok(local)) => local,
                _ => return Err(unreadable(path, std::io::ErrorKind::NotFound)),
            },
        };
        let mut bytes = Vec::new();
        std::fs::File::open(local)
            .and_then(|mut file| {
                file.seek(SeekFrom::Start(start))?;
                file.take(len).read_to_end(&mut bytes)
            })
            .map_err(|e| unreadable(path, e))?;
        Ok(bytes)
    }

    /// A shared file with its time; `None`: missing, or empty (just made,
    /// its text is on the way: nobody has emptied it on purpose).
    pub fn read_doc(&self, path: &Path) -> Result<Option<(String, i64)>, String> {
        let local = match &self.far {
            None => path.to_path_buf(),
            Some(far) => match far.local(&self.rel(path), files::MAX_DOC_BYTES)? {
                None => return Ok(None),
                Some(Err(len)) => return Err(files::too_large(path, len, files::MAX_DOC_BYTES)),
                Some(Ok(local)) => local,
            },
        };
        Ok(files::read_limited(&local, files::MAX_DOC_BYTES)?
            .filter(|text| !text.trim().is_empty())
            .map(|text| (text, self.modified(path).unwrap_or(0))))
    }

    /// Last change of a file as Unix seconds.
    pub fn modified(&self, path: &Path) -> Option<i64> {
        match &self.far {
            None => files::modified(path),
            Some(far) => far
                .entry(&mut far.pass(), &self.rel(path))
                .ok()
                .flatten()
                .map(|e| e.modified),
        }
    }

    /// `text` is what this device wrote there last: it arrived, and nobody
    /// has written since (a desktop has no need to ask).
    pub fn is_own_text(&self, path: &Path, text: &str) -> bool {
        self.far.as_ref().is_some_and(|far| {
            far.pass()
                .memory
                .sent
                .get(&self.rel(path))
                .is_some_and(|s| s.hash == hash(text.as_bytes()))
        })
    }

    /// This device wrote the file at some time.
    pub fn has_sent(&self, path: &Path) -> bool {
        self.far
            .as_ref()
            .is_some_and(|far| far.pass().memory.sent.contains_key(&self.rel(path)))
    }

    /// Writes a shared file. `seen`: what the folder has now.
    pub fn write_doc(
        &self,
        path: &Path,
        text: &str,
        seen: Option<&str>,
    ) -> Result<Written, String> {
        let Some(far) = &self.far else {
            return files::write_atomic(path, text).map(|()| Written::There);
        };
        let rel = self.rel(path);
        let mut pass = far.pass();
        let on_its_way = pass.memory.sent.get(&rel).is_some_and(|sent| {
            sent.recent() && seen.is_none_or(|seen| hash(seen.as_bytes()) != sent.hash)
        });
        if !on_its_way {
            far.send(&mut pass, &rel, text.as_bytes())?;
        }
        Ok(Written::Later)
    }

    /// Appends lines to a file of this device. Far away they go up with the
    /// next [`Folder::push`].
    pub fn append(&self, path: &Path, text: &str) -> Result<(), String> {
        let Some(far) = &self.far else {
            return files::append(path, text);
        };
        let rel = self.rel(path);
        let own = far.own.join(&rel);
        if !own.is_file()
            && let Some(before) = far.local(&rel, files::MAX_LOG_BYTES)?
        {
            // From an earlier time with this folder: go on with it.
            let before = before.map_err(|len| files::too_large(path, len, files::MAX_LOG_BYTES))?;
            let bytes = std::fs::read(before).map_err(|e| unreadable(path, e))?;
            files::write_bytes(&own, &bytes)?;
        }
        files::append(&own, text)
    }

    /// Sends this device's own files that the folder does not have as they
    /// are here. Returns problems.
    pub fn push(&self) -> Vec<String> {
        let Some(far) = &self.far else {
            return Vec::new();
        };
        let mut problems = Vec::new();
        let dirs = std::fs::read_dir(&far.own).into_iter().flatten().flatten();
        for dir in dirs.filter(|d| d.path().is_dir()) {
            for own in Folder::from(dir.path().as_path()).list(&dir.path()) {
                let name = files::name(&own.path);
                if name.starts_with('.') {
                    continue;
                }
                let rel = format!("{}/{name}", dir.file_name().to_string_lossy());
                if let Err(e) = far.push(&rel, &own.path) {
                    problems.push(e);
                }
            }
        }
        problems
    }

    /// Deletes a file; `false`: it is still there.
    pub fn remove(&self, path: &Path) -> bool {
        let Some(far) = &self.far else {
            return std::fs::remove_file(path).is_ok();
        };
        let rel = self.rel(path);
        let mut pass = far.pass();
        let there = far.entry(&mut pass, &rel);
        if !matches!(there, Ok(None)) && far.store.remove(&rel).is_err() {
            return false;
        }
        for local in [far.own.join(&rel), far.copies.join(&rel)] {
            let _ = std::fs::remove_file(local);
        }
        pass.memory.copies.remove(&rel);
        pass.memory.sent.remove(&rel);
        far.save(&pass);
        let (dir, name) = split(&rel);
        if let Some(Ok(Some(entries))) = pass.lists.get_mut(dir) {
            entries.retain(|e| e.name != name);
        }
        true
    }

    /// Moves a file into another folder of it, as `name`.
    pub fn shift(&self, path: &Path, dir: &Path, name: &str) -> Result<(), String> {
        let done = match &self.far {
            None => std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::rename(path, dir.join(name)))
                .map_err(|e| e.to_string()),
            Some(far) => {
                let (from, to) = (self.rel(path), self.rel(dir));
                let done = far.store.shift(&from, &to, name);
                // Both folders look different now.
                let mut pass = far.pass();
                pass.lists.remove(split(&from).0);
                pass.lists.remove(&to);
                done
            }
        };
        done.map_err(|e| crate::t!("file.unmovable", file = files::name(path), error = e))
    }
}

impl Far {
    fn push(&self, rel: &str, own: &Path) -> Result<(), String> {
        let bytes = std::fs::read(own).map_err(|e| unreadable(own, e))?;
        let mut pass = self.pass();
        let there = self.entry(&mut pass, rel)?.map(|e| e.len);
        if there == Some(bytes.len() as u64) {
            return Ok(());
        }
        let on_its_way = pass
            .memory
            .sent
            .get(rel)
            .is_some_and(|sent| sent.recent() && there != Some(sent.len));
        if on_its_way {
            return Ok(());
        }
        self.send(&mut pass, rel, &bytes)
    }
}
