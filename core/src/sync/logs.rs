//! The files of each device: read status (`gelesen/<gerät>-JJJJ-MM.txt`)
//! and AI results (`ki/<gerät>-JJJJ-MM.jsonl`).
//!
//! Each device only ever appends to its own files, the others read them:
//! no cloud conflicts. An article is known everywhere by its key, a hash of
//! its feed address and its id in the feed ([`article_key`]).
//!
//! - Read status: one line `<key>\t<unix time>\t<1|0>`; the newest line of
//!   any device wins (same time: read).
//! - AI results: one JSON object per line ([`AiLine`]); an article this
//!   device has not prepared yet takes it, in the style its category has
//!   here. That costs nothing: the budget counts only own requests.
//!
//! Lines are read once (Brisa remembers how far it read each file); a
//! last line without its newline is read the next time. Files of months
//! that ended more than [`KEEP_DAYS`] ago go.

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::files;
use crate::ai::check::Term;
use crate::ai::{Mark, Rating, Style};
use crate::db::Db;
use crate::settings::AiSettings;
use crate::topic::Topic;

/// Read status and AI results older than this are not kept.
pub const KEEP_DAYS: i64 = 60;
/// Longest line of an AI file Brisa reads.
const MAX_LINE: usize = 512 * 1024;

pub const READ_DIR: &str = "gelesen";
pub const AI_DIR: &str = "ki";

/// The key of an article on every device: 16 hex digits of the SHA-256 of
/// feed address and id in the feed.
pub fn article_key(feed_url: &str, guid: &str) -> String {
    let hash = Sha256::digest(format!("{feed_url}\n{guid}").as_bytes());
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn valid_key(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `2026-12` for a time.
pub fn month(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|d| d.format("%Y-%m").to_string())
        .unwrap_or_else(|| "1970-01".into())
}

/// This device's file of the month of `at` in `dir` (`gelesen`, `ki`).
pub fn own_file(root: &Path, dir: &str, device: &str, at: i64) -> PathBuf {
    let ext = if dir == AI_DIR { "jsonl" } else { "txt" };
    root.join(dir)
        .join(format!("{device}-{}.{ext}", month(at.max(0))))
}

/// A change of the read status on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadEvent {
    pub article_id: i64,
    pub read: bool,
    pub at: i64,
}

/// An AI result as it goes into the folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiLine {
    /// [`article_key`].
    pub k: String,
    /// When it was made (the later of overview and reading help).
    pub t: i64,
    /// [`Style::key`].
    pub style: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_de: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_de: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<String>,
    /// The sentence for the card (stage 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gist_de: Option<String>,
    /// The short title for tiles (stage 18).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_de: Option<String>,
    /// The category the AI put it in, by name (stage 20); ids differ
    /// between devices. Unknown here: the source's category counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// How much it matters, 1–3 (stage 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub significance: Option<u8>,
    /// Actively exploited, by the AI or the words (stage 9).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exploited: bool,
    /// The reading help, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadingLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadingLine {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assessment_de: Option<String>,
    /// JSON list of terms, as in the database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glossary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_de: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub technical_de: Option<String>,
}

/// Text from the folder: at most `max` characters, `None` if empty.
fn limit(text: Option<String>, max: usize) -> Option<String> {
    let text = text?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(max).collect())
}

impl AiLine {
    /// Foreign data: known keys only, texts limited; `None`: unusable.
    pub fn checked(self) -> Option<AiLine> {
        if !valid_key(&self.k) {
            return None;
        }
        let style = Style::from_key(&self.style)?;
        let rating = self.rating.as_deref().and_then(Rating::from_key);
        if style == Style::Security && rating.is_none() {
            return None;
        }
        let reading = self.reading.map(|r| ReadingLine {
            assessment_de: limit(r.assessment_de, 6_000),
            glossary: r.glossary.and_then(|g| {
                let terms: Vec<Term> = serde_json::from_str(&g).ok()?;
                let terms: Vec<Term> = terms
                    .into_iter()
                    .take(20)
                    .map(|t| Term {
                        term: t.term.chars().take(200).collect(),
                        text: t.text.chars().take(1_000).collect(),
                    })
                    .collect();
                (!terms.is_empty()).then(|| serde_json::to_string(&terms).unwrap_or_default())
            }),
            reading_de: limit(r.reading_de, 300_000),
            technical_de: limit(r.technical_de, 12_000),
        });
        Some(AiLine {
            k: self.k,
            t: self.t,
            style: style.key().into(),
            title_de: limit(self.title_de, 1_000),
            rating: rating.map(|r| r.key().into()),
            reason_de: limit(self.reason_de, 2_000),
            gist_de: limit(self.gist_de, crate::ai::check::MAX_GIST_CHARS),
            short_de: self
                .short_de
                .as_deref()
                .and_then(crate::ai::check::short_line),
            exploited: self.exploited,
            category: limit(self.category, 200),
            significance: self.significance.filter(|s| (1..=3).contains(s)),
            topic: self.topic.map(|t| Topic::from_key(&t).key().into()),
            importance: match (style, self.importance.as_deref()) {
                (Style::News, Some("high")) => Some("high".into()),
                (Style::News, _) => Some("normal".into()),
                _ => None,
            },
            marks: match style {
                Style::News => Some(Mark::join(&Mark::split(
                    self.marks.as_deref().unwrap_or_default(),
                ))),
                Style::Security => None,
            },
            reading,
        })
    }
}

/// Where an AI result lies: read it again only when an article needs it.
#[derive(Debug, Clone)]
struct AiRef {
    path: PathBuf,
    start: u64,
    len: usize,
    t: i64,
    reading: bool,
}

/// How far a file was read.
#[derive(Debug, Clone, Copy, Default)]
struct FileMark {
    offset: u64,
}

/// What Brisa knows of all devices' files, kept between syncs.
#[derive(Debug, Default)]
pub struct Logs {
    files: HashMap<PathBuf, FileMark>,
    /// Read status: key → (time, read).
    pub read: HashMap<String, (i64, bool)>,
    ai: HashMap<String, AiRef>,
    /// The colors' files (`farben/`, stage 28).
    pub colors: super::colors::ColorLog,
}

/// What a pass over the device files did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogReport {
    /// Read status for the interface to apply (it skips articles the user
    /// touched meanwhile): (article, read).
    pub read_updates: Vec<(i64, bool)>,
    /// AI results taken from other devices.
    pub ai_imported: usize,
    /// AI results this device wrote into the folder.
    pub ai_exported: usize,
    /// Colors or their names changed here (stage 28).
    pub colors_changed: bool,
    pub problems: Vec<String>,
}

impl Logs {
    /// Notes a read status (newer wins, same time: read).
    fn note_read(&mut self, key: String, at: i64, read: bool) {
        let entry = self.read.entry(key).or_insert((i64::MIN, false));
        if at > entry.0 || (at == entry.0 && read && !entry.1) {
            *entry = (at, read);
        }
    }

    /// Reads what is new in every device file of the folder.
    pub fn scan(&mut self, root: &Path, problems: &mut Vec<String>) {
        for dir in [READ_DIR, AI_DIR] {
            let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .filter(|p| !files::name(p).starts_with('.'))
                .collect();
            paths.sort();
            for path in paths {
                if let Err(e) = self.scan_file(&path, dir == AI_DIR) {
                    problems.push(e);
                }
            }
        }
    }

    fn scan_file(&mut self, path: &Path, ai: bool) -> Result<(), String> {
        let len = std::fs::metadata(path)
            .map_err(|e| crate::t!("file.unreadable", file = files::name(path), error = e))?
            .len();
        if len > files::MAX_LOG_BYTES {
            return Err(crate::t!(
                "sync.log_too_large",
                file = files::name(path),
                mb = len >> 20
            ));
        }
        let mark = self.files.entry(path.to_path_buf()).or_default();
        if len < mark.offset {
            // Replaced by a shorter file: read it from the start.
            mark.offset = 0;
        }
        if len == mark.offset {
            return Ok(());
        }
        let mut file = std::fs::File::open(path)
            .map_err(|e| crate::t!("file.unreadable", file = files::name(path), error = e))?;
        file.seek(SeekFrom::Start(mark.offset))
            .map_err(|e| format!("{}: {e}", files::name(path)))?;
        let mut bytes = Vec::with_capacity((len - mark.offset) as usize);
        file.take(len - mark.offset)
            .read_to_end(&mut bytes)
            .map_err(|e| crate::t!("file.unreadable", file = files::name(path), error = e))?;
        let Some(end) = bytes.iter().rposition(|b| *b == b'\n') else {
            return Ok(());
        };
        let start = mark.offset;
        mark.offset += end as u64 + 1;
        let mut pos = 0usize;
        for line in bytes[..end].split(|b| *b == b'\n') {
            let at = start + pos as u64;
            pos += line.len() + 1;
            if ai {
                self.ai_line(path, at, line);
            } else {
                self.read_line(line);
            }
        }
        Ok(())
    }

    fn read_line(&mut self, line: &[u8]) {
        let Ok(line) = std::str::from_utf8(line) else {
            return;
        };
        let mut parts = line.trim_end_matches('\r').split('\t');
        let (Some(key), Some(at), Some(read)) = (parts.next(), parts.next(), parts.next()) else {
            return;
        };
        let (Ok(at), true) = (at.parse::<i64>(), valid_key(key)) else {
            return;
        };
        let read = match read {
            "1" => true,
            "0" => false,
            _ => return,
        };
        self.note_read(key.to_string(), at, read);
    }

    fn ai_line(&mut self, path: &Path, start: u64, line: &[u8]) {
        if line.len() > MAX_LINE {
            return;
        }
        let Ok(entry) = serde_json::from_slice::<AiLine>(line) else {
            return;
        };
        if !valid_key(&entry.k) {
            return;
        }
        let new = AiRef {
            path: path.to_path_buf(),
            start,
            len: line.len(),
            t: entry.t,
            reading: entry.reading.is_some(),
        };
        match self.ai.get(&entry.k) {
            // A newer one, or as new but with the reading help.
            Some(old) if old.t > new.t || (old.t == new.t && (old.reading || !new.reading)) => {}
            _ => {
                self.ai.insert(entry.k, new);
            }
        }
    }

    fn load_ai(r: &AiRef) -> Option<AiLine> {
        let mut file = std::fs::File::open(&r.path).ok()?;
        file.seek(SeekFrom::Start(r.start)).ok()?;
        let mut bytes = vec![0; r.len];
        file.read_exact(&mut bytes).ok()?;
        serde_json::from_slice::<AiLine>(&bytes).ok()?.checked()
    }

    /// This device's read changes into its file (and into what Brisa knows).
    pub fn write_reads(
        &mut self,
        root: &Path,
        device: &str,
        db: &Db,
        events: &[ReadEvent],
    ) -> Result<(), String> {
        let mut by_file: HashMap<PathBuf, String> = HashMap::new();
        for e in events {
            let Some(key) =
                key_of(db, e.article_id).map_err(|e| crate::t!("error.database", error = e))?
            else {
                continue;
            };
            self.note_read(key.clone(), e.at, e.read);
            by_file
                .entry(own_file(root, READ_DIR, device, e.at))
                .or_default()
                .push_str(&format!("{key}\t{}\t{}\n", e.at, u8::from(e.read)));
        }
        for (path, text) in by_file {
            files::append(&path, &text)?;
        }
        Ok(())
    }

    /// Setting up: what this device has read (last [`KEEP_DAYS`] days)
    /// goes into the folder, as old as possible, so a real change on another
    /// device wins.
    pub fn write_initial_reads(
        &mut self,
        root: &Path,
        device: &str,
        db: &Db,
        now: i64,
    ) -> Result<(), String> {
        let mut text = String::new();
        for (_, key, read) in keys(db, now - KEEP_DAYS * 86_400)? {
            if read && !self.read.contains_key(&key) {
                self.note_read(key.clone(), 0, true);
                text.push_str(&format!("{key}\t0\t1\n"));
            }
        }
        if text.is_empty() {
            return Ok(());
        }
        files::append(&own_file(root, READ_DIR, device, now), &text)
    }

    /// The read status of all devices, as far as it differs from here.
    pub fn read_updates(&self, db: &Db, now: i64) -> Result<Vec<(i64, bool)>, String> {
        Ok(keys(db, now - KEEP_DAYS * 86_400)?
            .into_iter()
            .filter_map(|(id, key, read)| {
                let (_, want) = self.read.get(&key)?;
                (*want != read).then_some((id, *want))
            })
            .collect())
    }

    /// AI results of other devices for articles that still need them here.
    pub fn import_ai(&self, db: &Db, ai: &AiSettings, now: i64) -> Result<usize, String> {
        if self.ai.is_empty() {
            return Ok(0);
        }
        let fail = |e: rusqlite::Error| crate::t!("error.database", error = e);
        let since = now - KEEP_DAYS * 86_400;
        let rows: Vec<AiNeed> = {
            let mut stmt = db
                .conn()
                .prepare(&format!(
                    "SELECT a.id, s.url, a.guid, c.name, a.overview_state, a.ai_style,
                                a.summary_state, sc.name
                         {}
                         WHERE MAX(a.published, a.fetched) >= ?1
                           AND (a.overview_state != 'done' OR a.summary_state != 'done')",
                    crate::db::ARTICLE_FROM
                ))
                .map_err(fail)?;
            stmt.query_map([since], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })
            .map_err(fail)?
            .collect::<rusqlite::Result<_>>()
            .map_err(fail)?
        };
        let mut imported = 0;
        let known: Vec<String> = db
            .categories()
            .map_err(fail)?
            .into_iter()
            .map(|c| c.name)
            .collect();
        for (id, url, guid, category, overview, style, summary, source_category) in rows {
            let Some(r) = self.ai.get(&article_key(&url, &guid)) else {
                continue;
            };
            let overview_done = overview == "done";
            // Done here: its category stands; in its style, nothing to
            // read: nothing to take.
            if overview_done && (!r.reading || style.as_deref() != Some(ai.style(&category).key()))
            {
                continue;
            }
            let Some(line) = Self::load_ai(r) else {
                continue;
            };
            // The category the other device's AI chose, if it is known
            // here; else the source's (stage 20).
            let chosen = line
                .category
                .as_deref()
                .and_then(|c| known.iter().find(|k| *k == c));
            let target = if overview_done {
                &category
            } else {
                chosen.unwrap_or(&source_category)
            };
            if line.style != ai.style(target).key() {
                continue;
            }
            if !overview_done {
                db.conn()
                    .execute(
                        "UPDATE articles SET title_de = ?2, rating = ?3, reason_de = ?4,
                                topic = COALESCE(?5, topic), importance = ?6, marks = ?7,
                                ai_style = ?8, overview_state = 'done', overview_at = ?9,
                                overview_tries = 0, gist_de = ?10,
                                exploited = exploited OR ?11, short_de = ?12,
                                ai_category_id = (SELECT id FROM categories WHERE name = ?13),
                                significance = ?14
                         WHERE id = ?1",
                        params![
                            id,
                            line.title_de,
                            line.rating,
                            line.reason_de,
                            line.topic,
                            line.importance,
                            line.marks,
                            line.style,
                            line.t,
                            line.gist_de,
                            line.exploited,
                            line.short_de,
                            chosen,
                            line.significance
                        ],
                    )
                    .map_err(fail)?;
            }
            if let Some(reading) = &line.reading
                && summary != "done"
            {
                db.conn()
                    .execute(
                        "UPDATE articles SET assessment_de = ?2, glossary = ?3, reading_de = ?4,
                                technical_de = ?5, summary_state = 'done', summary_at = ?6
                         WHERE id = ?1",
                        params![
                            id,
                            reading.assessment_de,
                            reading.glossary,
                            reading.reading_de,
                            reading.technical_de,
                            line.t
                        ],
                    )
                    .map_err(fail)?;
            }
            imported += 1;
        }
        Ok(imported)
    }

    /// This device's AI results since `since` that the folder does not
    /// have yet; returns how many and the newest time.
    pub fn export_ai(
        &mut self,
        root: &Path,
        device: &str,
        db: &Db,
        since: i64,
        now: i64,
    ) -> Result<(usize, i64), String> {
        let fail = |e: rusqlite::Error| crate::t!("error.database", error = e);
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT s.url, a.guid, a.ai_style, a.title_de, a.rating, a.reason_de, a.topic,
                        a.importance, a.marks, a.overview_at, a.summary_state, a.summary_at,
                        a.assessment_de, a.glossary, a.reading_de, a.technical_de,
                        a.gist_de, a.exploited, a.short_de, ac.name, a.significance
                 FROM articles a JOIN sources s ON s.id = a.source_id
                 LEFT JOIN categories ac ON ac.id = a.ai_category_id
                 WHERE a.overview_state = 'done' AND a.ai_style IS NOT NULL
                   AND (a.overview_at > ?1 OR (a.summary_state = 'done' AND a.summary_at > ?1))",
            )
            .map_err(fail)?;
        let lines: Vec<AiLine> = stmt
            .query_map([since], |r| {
                let summary_done = r.get::<_, String>(10)? == "done";
                let overview_at: Option<i64> = r.get(9)?;
                let summary_at: Option<i64> = r.get(11)?;
                Ok(AiLine {
                    k: article_key(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?),
                    t: overview_at.unwrap_or(0).max(if summary_done {
                        summary_at.unwrap_or(0)
                    } else {
                        0
                    }),
                    style: r.get(2)?,
                    title_de: r.get(3)?,
                    rating: r.get(4)?,
                    reason_de: r.get(5)?,
                    topic: r.get(6)?,
                    importance: r.get(7)?,
                    marks: r.get(8)?,
                    gist_de: r.get(16)?,
                    exploited: r.get(17)?,
                    short_de: r.get(18)?,
                    category: r.get(19)?,
                    significance: r
                        .get::<_, Option<i64>>(20)?
                        .filter(|s| (1..=3).contains(s))
                        .map(|s| s as u8),
                    reading: summary_done
                        .then(|| -> rusqlite::Result<ReadingLine> {
                            Ok(ReadingLine {
                                assessment_de: r.get(12)?,
                                glossary: r.get(13)?,
                                reading_de: r.get(14)?,
                                technical_de: r.get(15)?,
                            })
                        })
                        .transpose()?,
                })
            })
            .map_err(fail)?
            .collect::<rusqlite::Result<_>>()
            .map_err(fail)?;
        let mut text = String::new();
        let mut newest = since;
        let mut count = 0;
        let path = own_file(root, AI_DIR, device, now);
        let mut offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        for line in lines {
            newest = newest.max(line.t);
            let known = self
                .ai
                .get(&line.k)
                .is_some_and(|r| r.t >= line.t && (r.reading || line.reading.is_none()));
            if known {
                continue;
            }
            let Ok(json) = serde_json::to_string(&line) else {
                continue;
            };
            self.ai.insert(
                line.k.clone(),
                AiRef {
                    path: path.clone(),
                    start: offset,
                    len: json.len(),
                    t: line.t,
                    reading: line.reading.is_some(),
                },
            );
            offset += json.len() as u64 + 1;
            text.push_str(&json);
            text.push('\n');
            count += 1;
        }
        if !text.is_empty() {
            files::append(&path, &text)?;
            // Read back like any other file: already known.
            self.files.entry(path).or_default().offset = offset;
        }
        Ok((count, newest))
    }

    /// Files of months that ended more than [`KEEP_DAYS`] ago go (any
    /// device's); returns how many.
    pub fn prune(&mut self, root: &Path, now: i64) -> usize {
        let limit = month(now - KEEP_DAYS * 86_400);
        let mut n = 0;
        for dir in [READ_DIR, AI_DIR] {
            let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = files::name(&path);
                let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
                // `…-2026-12`: the last seven characters.
                let old = match stem.len().checked_sub(7).and_then(|i| stem.get(i..)) {
                    Some(m) if m.as_bytes().get(4) == Some(&b'-') => m < limit.as_str(),
                    _ => files::modified(&path).is_some_and(|t| t < now - 90 * 86_400),
                };
                if old && std::fs::remove_file(&path).is_ok() {
                    self.files.remove(&path);
                    n += 1;
                }
            }
        }
        self.ai.retain(|_, r| r.path.exists());
        n
    }
}

/// The key of one article.
pub(crate) fn key_of(db: &Db, id: i64) -> rusqlite::Result<Option<String>> {
    db.conn()
        .query_row(
            "SELECT s.url, a.guid FROM articles a JOIN sources s ON s.id = a.source_id
             WHERE a.id = ?1",
            [id],
            |r| {
                Ok(article_key(
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(1)?,
                ))
            },
        )
        .optional()
}

/// An article that still needs AI work here: id, feed URL, guid,
/// category, overview state, style, summary state.
type AiNeed = (
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    String,
);

/// Articles of the last days: published or fetched since `since` (a feed
/// may carry old dates; what was fetched recently still counts): (id, key, read).
fn keys(db: &Db, since: i64) -> Result<Vec<(i64, String, bool)>, String> {
    let fail = |e: rusqlite::Error| crate::t!("error.database", error = e);
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT a.id, s.url, a.guid, a.read FROM articles a
             JOIN sources s ON s.id = a.source_id WHERE MAX(a.published, a.fetched) >= ?1",
        )
        .map_err(fail)?;
    stmt.query_map([since], |r| {
        Ok((
            r.get(0)?,
            article_key(&r.get::<_, String>(1)?, &r.get::<_, String>(2)?),
            r.get(3)?,
        ))
    })
    .map_err(fail)?
    .collect::<rusqlite::Result<_>>()
    .map_err(fail)
}

/// Applies read status from the folder (in one go).
pub fn apply_reads(db: &mut Db, updates: &[(i64, bool)]) -> Result<(), String> {
    let fail = |e: rusqlite::Error| crate::t!("error.database", error = e);
    let tx = db.conn_mut().transaction().map_err(fail)?;
    {
        let mut stmt = tx
            .prepare("UPDATE articles SET read = ?2 WHERE id = ?1")
            .map_err(fail)?;
        for (id, read) in updates {
            stmt.execute(params![id, read]).map_err(fail)?;
        }
    }
    tx.commit().map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schluessel_und_monat() {
        let k = article_key("https://eins.example/feed", "a");
        assert_eq!(k.len(), 16);
        assert!(valid_key(&k));
        assert_ne!(k, article_key("https://eins.example/feed", "b"));
        assert_eq!(month(1_765_456_000), "2025-12");
        assert!(
            own_file(Path::new("/x"), AI_DIR, "mac-1a2b", 1_765_456_000)
                .ends_with("ki/mac-1a2b-2025-12.jsonl")
        );
    }

    #[test]
    fn halbe_zeile_wird_spaeter_gelesen_neuere_gewinnt() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let a = "0123456789abcdef";
        let path = root.join(READ_DIR).join("a-2026-12.txt");
        files::append(&path, &format!("{a}\t10\t1\n{a}\t20\t0")).unwrap();
        let mut logs = Logs::default();
        let mut problems = Vec::new();
        logs.scan(root, &mut problems);
        assert_eq!(logs.read[a], (10, true), "halbe Zeile noch nicht");
        files::append(&path, "\nkaputt\n").unwrap();
        files::append(
            &root.join(READ_DIR).join("b-2026-12.txt"),
            &format!("{a}\t15\t1\n"),
        )
        .unwrap();
        logs.scan(root, &mut problems);
        assert_eq!(logs.read[a], (20, false));
        assert!(problems.is_empty());
    }

    #[test]
    fn ki_zeile_wird_geprueft() {
        let line = AiLine {
            k: "0123456789abcdef".into(),
            t: 5,
            style: "news".into(),
            title_de: Some("x".repeat(5_000)),
            importance: Some("wichtig".into()),
            marks: Some("new_model,quatsch,law,feature".into()),
            topic: Some("unbekannt".into()),
            reading: Some(ReadingLine {
                glossary: Some("kein json".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let c = line.checked().unwrap();
        assert_eq!(c.title_de.unwrap().chars().count(), 1_000);
        assert_eq!(c.importance.as_deref(), Some("normal"));
        assert_eq!(c.marks.as_deref(), Some("new_model,law"));
        assert_eq!(c.topic.as_deref(), Some("news"));
        assert_eq!(c.reading.unwrap().glossary, None);
        let bad = AiLine {
            k: "zu-kurz".into(),
            style: "news".into(),
            ..Default::default()
        };
        assert!(bad.checked().is_none());
        let no_rating = AiLine {
            k: "0123456789abcdef".into(),
            style: "security".into(),
            ..Default::default()
        };
        assert!(no_rating.checked().is_none());
    }
}
