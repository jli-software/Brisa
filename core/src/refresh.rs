//! A refresh: fetch every source, parse it, store new articles.
//!
//! Sources are fetched in parallel; one failing source only gets its error
//! noted (warning sign in the interface), the others go on.
//!
//! Since 0.5.0 each source has its own interval (else the one from the
//! settings): the automatic refresh fetches only the sources that are due
//! ([`Plan::only_due`]), Ctrl+R all of them. A refresh also deletes the
//! articles older than the time they are kept.

use std::path::Path;

use crate::db::{Db, InsertRules, Source};
use crate::feed::Parsed;
use crate::fetch::{FetchFn, Kind};

/// Requests at the same time (sources, pages, images).
pub const PARALLEL: usize = 6;

/// A source counts as due this much before its time (the timer of the
/// automatic refresh is not exact).
const SLACK_SECS: i64 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// Sources fetched.
    pub sources: usize,
    pub failed: usize,
    pub new_articles: usize,
    /// Articles deleted because they are older than the time they are kept.
    pub deleted: usize,
}

/// What one refresh does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Only the sources whose interval is over (automatic refresh).
    pub only_due: bool,
    /// Interval of sources without their own, in minutes.
    pub interval_min: u32,
    /// Interval of ticker sources, in minutes (stage 26).
    pub ticker_min: u32,
    pub rules: InsertRules,
    /// Delete articles published before this.
    pub keep_after: Option<i64>,
}

impl Plan {
    /// Every source, every entry, nothing deleted (tests, `probe`).
    pub const ALL: Plan = Plan {
        only_due: false,
        interval_min: crate::settings::DEFAULT_INTERVAL_MIN,
        ticker_min: crate::settings::DEFAULT_TICKER_MIN,
        rules: InsertRules::ALL,
        keep_after: None,
    };

    /// The plan the settings make, at `now`.
    pub fn from_settings(feeds: &crate::settings::FeedSettings, only_due: bool, now: i64) -> Plan {
        Plan {
            only_due,
            interval_min: feeds.interval_min,
            ticker_min: crate::settings::DEFAULT_TICKER_MIN,
            rules: feeds.rules(now),
            keep_after: feeds.keep_after(now),
        }
    }
}

/// Is `source` due at `now`? A ticker source comes every `ticker_min`
/// minutes, unless its own interval is shorter.
pub fn is_due(source: &Source, plan: &Plan, now: i64) -> bool {
    let own = source.interval_min.filter(|m| *m > 0);
    let minutes = if source.ticker {
        let ticker = i64::from(plan.ticker_min.max(1));
        own.map_or(ticker, |m| m.min(ticker))
    } else {
        own.unwrap_or(i64::from(plan.interval_min))
    };
    source
        .last_fetch
        .is_none_or(|last| now - last >= minutes * 60 - SLACK_SECS)
}

/// Refreshes the sources in the database at `db_path` (own connection).
pub fn refresh_file(
    db_path: &Path,
    fetch: &FetchFn,
    now: i64,
    plan: &Plan,
) -> Result<Summary, String> {
    let mut db = Db::open(db_path)?;
    refresh(&mut db, fetch, now, plan)
}

/// Refreshes the sources in `db`.
pub fn refresh(db: &mut Db, fetch: &FetchFn, now: i64, plan: &Plan) -> Result<Summary, String> {
    let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
    let mut sources = db.sources().map_err(fail)?;
    if plan.only_due {
        sources.retain(|s| is_due(s, plan, now));
    }
    let results = fetch_all(&sources, fetch);
    let mut summary = Summary {
        sources: sources.len(),
        ..Summary::default()
    };
    for (source_id, result) in results {
        match result {
            Ok(None) => db.touch_fetch(source_id, now).map_err(fail)?,
            Ok(Some(feed)) => {
                summary.new_articles += store(db, source_id, &feed, now, plan.rules)?;
            }
            Err(e) => {
                summary.failed += 1;
                db.record_fetch(source_id, now, Err(&e)).map_err(fail)?;
            }
        }
    }
    if let Some(before) = plan.keep_after {
        summary.deleted = db.delete_older_than(before).map_err(fail)?;
    }
    Ok(summary)
}

/// Stores a fetched feed of a source: new entries (by `rules`), the
/// success and the feed's language. Returns how many are new.
pub fn store(
    db: &mut Db,
    source_id: i64,
    feed: &Parsed,
    now: i64,
    rules: InsertRules,
) -> Result<usize, String> {
    let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
    let added = db
        .insert_articles_with(source_id, &feed.items, now, rules)
        .map_err(fail)?;
    db.record_fetch(source_id, now, Ok(())).map_err(fail)?;
    db.set_source_language(source_id, feed.language.as_deref())
        .map_err(fail)?;
    Ok(added)
}

/// Per source its feed; `None`: unchanged since the last fetch (304).
type SourceResult = (i64, Result<Option<Parsed>, String>);

fn fetch_all(sources: &[Source], fetch: &FetchFn) -> Vec<SourceResult> {
    crate::parallel(sources, |source| {
        let result = fetch(&source.url, Kind::Feed).and_then(|f| {
            if f.not_modified {
                Ok(None)
            } else {
                crate::feed::parse(&f.body, &source.url).map(Some)
            }
        });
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
            not_modified: false,
            ..Default::default()
        })
    }

    #[test]
    fn fehler_einer_quelle_bricht_nicht_ab() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        Db::open(&path).unwrap().seed(SEED).unwrap();
        let now = 1_800_000_000;
        let summary = refresh_file(&path, &fake, now, &Plan::ALL).unwrap();
        assert_eq!(
            summary,
            Summary {
                sources: 4,
                failed: 2,
                new_articles: 5,
                deleted: 0,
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
        let again = refresh_file(&path, &fake, now + 900, &Plan::ALL).unwrap();
        assert_eq!(again.new_articles, 0);
        assert_eq!(db.articles(Filter::All, 100).unwrap().len(), 5);
    }

    #[test]
    fn nur_faellige_quellen_und_eigenes_intervall() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        Db::open(&path).unwrap().seed(SEED).unwrap();
        let now = 1_800_000_000;
        let due = Plan {
            only_due: true,
            interval_min: 15,
            ..Plan::ALL
        };
        // Nie geholt: alle fällig.
        assert_eq!(refresh_file(&path, &fake, now, &due).unwrap().sources, 4);
        // 10 Minuten später: keine (hier 15 min).
        assert_eq!(
            refresh_file(&path, &fake, now + 600, &due).unwrap().sources,
            0
        );
        // Eigenes Intervall 5 min für eine Quelle.
        let db = Db::open(&path).unwrap();
        db.set_source_interval(1, Some(5)).unwrap();
        assert_eq!(
            refresh_file(&path, &fake, now + 600, &due).unwrap().sources,
            1
        );
        // Knapp vor der Zeit zählt auch (Timer ungenau): die drei mit
        // Standard und die mit 5 min (zuletzt vor 290 s).
        assert_eq!(
            refresh_file(&path, &fake, now + 15 * 60 - 10, &due)
                .unwrap()
                .sources,
            4
        );
        // Ctrl+R: alle.
        assert_eq!(
            refresh_file(&path, &fake, now + 960, &Plan::ALL)
                .unwrap()
                .sources,
            4
        );
    }

    #[test]
    fn erster_abruf_alte_gelesen_und_aufbewahrung() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        Db::open(&path).unwrap().seed(SEED).unwrap();
        // rss2.xml: drei Einträge vom 10.–12.12.2025; atom.xml: zwei.
        let feeds = crate::settings::FeedSettings {
            first_read_days: 3,
            keep_days: 0,
            ..Default::default()
        };
        let dec_12 = 1_765_540_800; // 2025-12-12T12:00:00Z
        let plan = Plan::from_settings(&feeds, false, dec_12);
        refresh_file(&path, &fake, dec_12, &plan).unwrap();
        let db = Db::open(&path).unwrap();
        let rows = db.articles(Filter::All, 100).unwrap();
        assert_eq!(rows.len(), 5);
        // Erster Abruf: Einträge älter als 3 Tage gelesen, neuere nicht.
        for row in &rows {
            assert_eq!(
                row.read,
                row.published < dec_12 - 3 * 86_400,
                "{}",
                row.title
            );
        }
        assert!(rows.iter().any(|r| !r.read));
        // Aufbewahrung: ab jetzt alles älter als 1 Tag weg.
        let keep = crate::settings::FeedSettings {
            keep_days: 1,
            ..feeds
        };
        let later = dec_12 + 86_400 / 2;
        let summary = refresh_file(
            &path,
            &fake,
            later,
            &Plan::from_settings(&keep, false, later),
        )
        .unwrap();
        let left = db.articles(Filter::All, 100).unwrap();
        assert_eq!(summary.deleted, 5 - left.len());
        assert!(left.iter().all(|r| r.published >= later - 86_400));
        // Gelöschtes kommt beim nächsten Abruf nicht wieder.
        let again = refresh_file(
            &path,
            &fake,
            later + 60,
            &Plan::from_settings(&keep, false, later + 60),
        )
        .unwrap();
        assert_eq!(again.new_articles, 0);
    }

    #[test]
    fn unveraendert_304_laesst_fehler_stehen() {
        let mut db = Db::open_in_memory().unwrap();
        db.seed(SEED).unwrap();
        db.record_fetch(1, 10, Err("HTTP 500")).unwrap();
        let unchanged = |_: &str, _: Kind| {
            Ok(crate::fetch::Fetched {
                not_modified: true,
                ..Default::default()
            })
        };
        let summary = refresh(&mut db, &unchanged, 100, &Plan::ALL).unwrap();
        assert_eq!(summary.failed, 0);
        assert_eq!(summary.new_articles, 0);
        let s = db.sources().unwrap();
        assert_eq!(s[0].last_fetch, Some(100));
        assert_eq!(s[0].last_error.as_deref(), Some("HTTP 500"));
    }
}
