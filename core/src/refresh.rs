//! A refresh: fetch every source, parse it, store new articles.
//!
//! Sources are fetched in parallel; one failing source only gets its error
//! noted (warning sign in the interface), the others go on.

use std::path::Path;

use crate::db::{Db, Source};
use crate::feed::Parsed;
use crate::fetch::{FetchFn, Kind};

/// Requests at the same time (sources, pages, images).
pub const PARALLEL: usize = 6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub sources: usize,
    pub failed: usize,
    pub new_articles: usize,
}

/// Refreshes all sources in the database at `db_path` (own connection).
pub fn refresh_file(db_path: &Path, fetch: &FetchFn, now: i64) -> Result<Summary, String> {
    let mut db = Db::open(db_path)?;
    refresh(&mut db, fetch, now)
}

/// Refreshes all sources in `db`.
pub fn refresh(db: &mut Db, fetch: &FetchFn, now: i64) -> Result<Summary, String> {
    let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
    let sources = db.sources().map_err(fail)?;
    let results = fetch_all(&sources, fetch);
    let mut summary = Summary {
        sources: sources.len(),
        ..Summary::default()
    };
    for (source_id, result) in results {
        match result {
            Ok(feed) => {
                summary.new_articles += db
                    .insert_articles(source_id, &feed.items, now)
                    .map_err(fail)?;
                db.record_fetch(source_id, now, Ok(())).map_err(fail)?;
                db.set_source_language(source_id, feed.language.as_deref())
                    .map_err(fail)?;
            }
            Err(e) => {
                summary.failed += 1;
                db.record_fetch(source_id, now, Err(&e)).map_err(fail)?;
            }
        }
    }
    Ok(summary)
}

type SourceResult = (i64, Result<Parsed, String>);

fn fetch_all(sources: &[Source], fetch: &FetchFn) -> Vec<SourceResult> {
    crate::parallel(sources, |source| {
        let result =
            fetch(&source.url, Kind::Feed).and_then(|f| crate::feed::parse(&f.body, &source.url));
        (source.id, result)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Filter, SeedCategory};

    const SEED: &[SeedCategory] = &[SeedCategory {
        name: "Test",
        sources: &[
            ("RSS", "https://rss.example/feed"),
            ("Atom", "https://atom.example/feed"),
            ("Kaputt", "https://kaputt.example/feed"),
            ("Weg", "https://weg.example/feed"),
        ],
    }];

    fn fake(url: &str, _: Kind) -> Result<crate::fetch::Fetched, String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdaten");
        let body = match url {
            "https://rss.example/feed" => std::fs::read(dir.join("rss2.xml")).unwrap(),
            "https://atom.example/feed" => std::fs::read(dir.join("atom.xml")).unwrap(),
            "https://kaputt.example/feed" => b"<html>keiner</html>".to_vec(),
            _ => return Err("HTTP 404".into()),
        };
        Ok(crate::fetch::Fetched {
            content_type: None,
            body,
        })
    }

    #[test]
    fn fehler_einer_quelle_bricht_nicht_ab() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        Db::open(&path).unwrap().seed(SEED).unwrap();
        let now = 1_800_000_000;
        let summary = refresh_file(&path, &fake, now).unwrap();
        assert_eq!(
            summary,
            Summary {
                sources: 4,
                failed: 2,
                new_articles: 5
            }
        );
        let db = Db::open(&path).unwrap();
        let sources = db.sources().unwrap();
        assert_eq!(sources[0].last_error, None);
        assert_eq!(sources[0].unread, 3);
        assert!(
            sources[2]
                .last_error
                .as_deref()
                .unwrap()
                .starts_with("Kein gültiger Feed")
        );
        assert_eq!(sources[3].last_error.as_deref(), Some("HTTP 404"));
        assert_eq!(db.articles(Filter::All, 100).unwrap().len(), 5);

        // Zweiter Lauf: nichts doppelt.
        let again = refresh_file(&path, &fake, now + 900).unwrap();
        assert_eq!(again.new_articles, 0);
        assert_eq!(db.articles(Filter::All, 100).unwrap().len(), 5);
    }
}
