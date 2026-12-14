//! The colors over the sync folder (stage 28): `farben/<gerät>.txt`.
//!
//! Each device only appends to its own file, the others read it (like
//! `gelesen/`). One line per change, the newest of any device wins (the
//! same time: colored):
//!
//! ```text
//! m→article→0123456789abcdef→1→1765456000→1
//! m→repo→zed-industries/zed→5→1765456100→0
//! n→1→1765456200→Beobachten
//! ```
//!
//! (→ = a tab.) `m`: kind, key (an article's [`super::logs::article_key`] or the
//! project), color 1–5, time, 1 = on / 0 = off. `n`: color, time, name
//! (empty: the color's own). The files are never pruned: a color stays
//! until the user takes it away. Devices before 0.21 do not look into the
//! folder, so they cannot lose anything here.
//!
//! One pass compares this device's database with what all files say:
//! newer here goes into the file, newer there into the database.

use std::collections::HashMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use super::files;
use crate::db::Db;
use crate::marks::{Color, Kind, MarkRow, clean_name};

pub const COLORS_DIR: &str = "farben";

/// This device's file.
pub fn own_file(root: &Path, device: &str) -> PathBuf {
    root.join(COLORS_DIR).join(format!("{device}.txt"))
}

/// What a pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ColorPass {
    /// Colors or names changed here (the interface reloads).
    pub changed: bool,
    /// Lines this device wrote.
    pub written: usize,
}

/// What Brisa knows of all devices' color files, kept between syncs.
#[derive(Debug, Default)]
pub struct ColorLog {
    files: HashMap<PathBuf, u64>,
    marks: HashMap<(Kind, String, Color), (i64, bool)>,
    names: HashMap<Color, (i64, String)>,
}

/// `a` replaces `b`: newer, or as new and on.
fn wins(a: (i64, bool), b: (i64, bool)) -> bool {
    a.0 > b.0 || (a.0 == b.0 && a.1 && !b.1)
}

fn valid_key(kind: Kind, key: &str) -> Option<String> {
    match kind {
        Kind::Article => (key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| key.to_ascii_lowercase()),
        Kind::Repo => crate::github::valid_name(key),
    }
}

impl ColorLog {
    fn note_mark(&mut self, key: (Kind, String, Color), at: i64, on: bool) {
        let entry = self.marks.entry(key).or_insert((i64::MIN, false));
        if wins((at, on), *entry) {
            *entry = (at, on);
        }
    }

    fn note_name(&mut self, color: Color, at: i64, name: String) {
        let entry = self.names.entry(color).or_insert((i64::MIN, String::new()));
        if at > entry.0 {
            *entry = (at, name);
        }
    }

    /// Reads what is new in every device's file.
    pub fn scan(&mut self, root: &Path, problems: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(root.join(COLORS_DIR)) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
            .filter(|p| !files::name(p).starts_with('.'))
            .collect();
        paths.sort();
        for path in paths {
            if let Err(e) = self.scan_file(&path) {
                problems.push(e);
            }
        }
    }

    fn scan_file(&mut self, path: &Path) -> Result<(), String> {
        let unreadable =
            |e: std::io::Error| crate::t!("file.unreadable", file = files::name(path), error = e);
        let len = std::fs::metadata(path).map_err(unreadable)?.len();
        if len > files::MAX_LOG_BYTES {
            return Err(crate::t!(
                "sync.log_too_large",
                file = files::name(path),
                mb = len >> 20
            ));
        }
        let offset = self.files.entry(path.to_path_buf()).or_default();
        if len < *offset {
            // Replaced by a shorter file: read it from the start.
            *offset = 0;
        }
        if len == *offset {
            return Ok(());
        }
        let start = *offset;
        let mut file = std::fs::File::open(path).map_err(unreadable)?;
        file.seek(SeekFrom::Start(start)).map_err(unreadable)?;
        let mut bytes = Vec::with_capacity((len - start) as usize);
        file.take(len - start)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        let Some(end) = bytes.iter().rposition(|b| *b == b'\n') else {
            return Ok(());
        };
        *offset = start + end as u64 + 1;
        for line in bytes[..end].split(|b| *b == b'\n') {
            if let Ok(line) = std::str::from_utf8(line) {
                self.line(line.trim_end_matches('\r'));
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &str) {
        let parts: Vec<&str> = line.splitn(6, '\t').collect();
        match parts.as_slice() {
            ["m", kind, key, color, at, on] => {
                let (Some(kind), Some(color), Ok(at)) = (
                    Kind::from_key(kind),
                    color.parse().ok().and_then(Color::from_number),
                    at.parse::<i64>(),
                ) else {
                    return;
                };
                let Some(key) = valid_key(kind, key) else {
                    return;
                };
                let on = match *on {
                    "1" => true,
                    "0" => false,
                    _ => return,
                };
                self.note_mark((kind, key, color), at, on);
            }
            ["n", color, at, name @ ..] => {
                let (Some(color), Ok(at)) = (
                    color.parse().ok().and_then(Color::from_number),
                    at.parse::<i64>(),
                ) else {
                    return;
                };
                let name = clean_name(&name.join("\t"));
                self.note_name(color, at, name);
            }
            _ => {}
        }
    }

    /// One pass: the files read, newer here into this device's file, newer
    /// there into the database.
    pub fn run(
        &mut self,
        root: &Path,
        device: &str,
        db: &Db,
        problems: &mut Vec<String>,
    ) -> ColorPass {
        let mut pass = ColorPass::default();
        self.scan(root, problems);
        let fail = |e: rusqlite::Error| crate::t!("error.database", error = e).to_string();
        let mut text = String::new();
        let result = (|| -> Result<(), String> {
            let local = db.mark_rows().map_err(fail)?;
            let mut seen = std::collections::HashSet::new();
            for row in &local {
                let key = (row.kind, row.key.clone(), row.color);
                seen.insert(key.clone());
                let here = (row.at, row.on);
                match self.marks.get(&key).copied() {
                    Some(there) if wins(there, here) => {
                        let row = MarkRow {
                            at: there.0,
                            on: there.1,
                            ..row.clone()
                        };
                        pass.changed |= db.apply_mark(&row).map_err(fail)?;
                    }
                    Some(there) if !wins(here, there) => {}
                    _ => {
                        text.push_str(&format!(
                            "m\t{}\t{}\t{}\t{}\t{}\n",
                            row.kind.key(),
                            row.key,
                            row.color.number(),
                            row.at,
                            u8::from(row.on)
                        ));
                        pass.written += 1;
                        self.note_mark(key, row.at, row.on);
                    }
                }
            }
            let new: Vec<MarkRow> = self
                .marks
                .iter()
                .filter(|(k, _)| !seen.contains(*k))
                .map(|((kind, key, color), (at, on))| MarkRow {
                    kind: *kind,
                    key: key.clone(),
                    color: *color,
                    at: *at,
                    on: *on,
                })
                .collect();
            for row in new {
                let changed = db.apply_mark(&row).map_err(fail)?;
                pass.changed |= changed && row.on;
            }
            let names = db.name_rows().map_err(fail)?;
            let mut named = std::collections::HashSet::new();
            for (color, name, at) in names {
                named.insert(color);
                match self.names.get(&color).cloned() {
                    Some((there_at, there)) if there_at > at => {
                        pass.changed |= db.apply_name(color, &there, there_at).map_err(fail)?;
                    }
                    Some((there_at, _)) if there_at == at => {}
                    _ => {
                        text.push_str(&format!("n\t{}\t{at}\t{name}\n", color.number()));
                        pass.written += 1;
                        self.note_name(color, at, name);
                    }
                }
            }
            let new: Vec<(Color, i64, String)> = self
                .names
                .iter()
                .filter(|(c, _)| !named.contains(*c))
                .map(|(c, (at, name))| (*c, *at, name.clone()))
                .collect();
            for (color, at, name) in new {
                pass.changed |= db.apply_name(color, &name, at).map_err(fail)?;
            }
            pass.changed |= db.link_marks().map_err(fail)? > 0;
            Ok(())
        })();
        if let Err(e) = result {
            problems.push(e);
        }
        if !text.is_empty() {
            let path = own_file(root, device);
            let before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            match files::append(&path, &text) {
                // Read back like any other file: already known.
                Ok(()) => {
                    let offset = self.files.entry(path).or_default();
                    if *offset == before {
                        *offset = before + text.len() as u64;
                    }
                }
                Err(e) => problems.push(e),
            }
        }
        pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::{Colors, Item};

    fn article(db: &Db, url: &str, guid: &str) -> i64 {
        db.conn()
            .execute(
                "INSERT OR IGNORE INTO categories (id, name) VALUES (1, 'Security')",
                [],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT OR IGNORE INTO sources (category_id, title, url) VALUES (1, 'Q', ?1)",
                [url],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO articles (source_id, guid, title, link, published, fetched)
                 VALUES ((SELECT id FROM sources WHERE url = ?1), ?2, 'T', 'https://x.example/a', 1, 1)",
                [url, guid],
            )
            .unwrap();
        db.conn().last_insert_rowid()
    }

    fn colors(db: &Db, item: &Item) -> Colors {
        db.colors_of(item).unwrap()
    }

    #[test]
    fn setzen_auf_a_entfernen_auf_b() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut a = Db::open_in_memory().unwrap();
        let b = Db::open_in_memory().unwrap();
        let ia = article(&a, "https://q.example/feed", "g1");
        let ib = article(&b, "https://q.example/feed", "g1");
        let (art_a, art_b) = (Item::Article(ia), Item::Article(ib));
        let zed = Item::Repo("zed-industries/zed".into());
        let (mut log_a, mut log_b) = (ColorLog::default(), ColorLog::default());
        let mut problems = Vec::new();
        a.set_color(&art_a, Color::Red, true, 100).unwrap();
        a.set_color(&art_a, Color::Blue, true, 101).unwrap();
        a.set_color(&zed, Color::Green, true, 102).unwrap();
        a.set_color_name(Color::Red, "Beobachten", 103).unwrap();
        let p = log_a.run(root, "a-1111", &a, &mut problems);
        assert_eq!((p.written, p.changed), (4, false));
        // B holt alles.
        let p = log_b.run(root, "b-2222", &b, &mut problems);
        assert!(p.changed && p.written == 0, "{p:?}");
        assert_eq!(
            colors(&b, &art_b),
            [Color::Red, Color::Blue].into_iter().collect()
        );
        assert!(colors(&b, &zed).contains(Color::Green));
        assert_eq!(b.color_names().unwrap().label(Color::Red), "Beobachten");
        assert!(
            b.gh_repo("zed-industries/zed").unwrap().is_some(),
            "Projekt angelegt"
        );
        // B nimmt Rot weg, A setzt später Gelb: beides kommt an.
        let mut b = b;
        b.set_color(&art_b, Color::Red, false, 200).unwrap();
        a.set_color(&art_a, Color::Yellow, true, 201).unwrap();
        log_b.run(root, "b-2222", &b, &mut problems);
        let p = log_a.run(root, "a-1111", &a, &mut problems);
        assert!(p.changed);
        log_b.run(root, "b-2222", &b, &mut problems);
        let want: Colors = [Color::Yellow, Color::Blue].into_iter().collect();
        assert_eq!(colors(&a, &art_a), want);
        assert_eq!(colors(&b, &art_b), want);
        // Ruhe: nichts mehr zu tun.
        let p = log_a.run(root, "a-1111", &a, &mut problems);
        assert_eq!(p, ColorPass::default());
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn farbnamen_der_neuere_gewinnt_leer_ist_zurueck() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut a = Db::open_in_memory().unwrap();
        let mut b = Db::open_in_memory().unwrap();
        let (mut la, mut lb) = (ColorLog::default(), ColorLog::default());
        let mut problems = Vec::new();
        a.set_color_name(Color::Green, "Arbeit", 10).unwrap();
        b.set_color_name(Color::Green, "Job", 20).unwrap();
        b.set_color_name(Color::Blue, "Ausprobieren", 5).unwrap();
        la.run(root, "a", &a, &mut problems);
        lb.run(root, "b", &b, &mut problems);
        la.run(root, "a", &a, &mut problems);
        for db in [&a, &b] {
            let names = db.color_names().unwrap();
            assert_eq!(names.label(Color::Green), "Job");
            assert_eq!(names.label(Color::Blue), "Ausprobieren");
        }
        a.set_color_name(Color::Green, "  ", 30).unwrap();
        la.run(root, "a", &a, &mut problems);
        lb.run(root, "b", &b, &mut problems);
        assert_eq!(b.color_names().unwrap().label(Color::Green), "Grün");
        assert!(problems.is_empty());
    }

    #[test]
    fn artikel_kommt_spaeter_und_fremde_zeilen() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let key = crate::sync::logs::article_key("https://q.example/feed", "spaet");
        files::append(
            &own_file(root, "anderes"),
            &format!(
                "m\tarticle\t{key}\t3\t50\t1\nm\tarticle\tkaputt\t1\t5\t1\n\
                 m\trepo\tkein projekt\t1\t5\t1\nm\tarticle\t{key}\t9\t5\t1\n\
                 quatsch\nn\t7\t1\tzu hoch\nm\tarticle\t{key}\t2\t60\t1"
            ),
        )
        .unwrap();
        let db = Db::open_in_memory().unwrap();
        let mut log = ColorLog::default();
        let mut problems = Vec::new();
        log.run(root, "hier", &db, &mut problems);
        assert_eq!(db.color_counts().unwrap(), [0; 5], "Artikel noch nicht da");
        let id = article(&db, "https://q.example/feed", "spaet");
        let p = log.run(root, "hier", &db, &mut problems);
        assert!(p.changed, "verknüpft");
        assert_eq!(
            colors(&db, &Item::Article(id)),
            [Color::Yellow].into_iter().collect(),
            "halbe letzte Zeile erst später"
        );
        assert!(problems.is_empty());
    }
}
