//! The ticker (stage 26): one list of what just happened, newest first –
//! news of feeds marked as ticker, status events and articles that contain
//! a watch word. What passes its threshold also becomes a notification
//! ([`crate::notify`]).
//!
//! „New“ means: an article id above the mark of the last round (ids
//! rise). The first round only sets the mark – what was there before is
//! no news. Entries older than a day (a feed's backlog on its first
//! fetch) never count.

use rusqlite::{OptionalExtension as _, params};

use crate::ai::Rating;
use crate::db::{ArticleRow, Db};
use crate::notify::{News, Prio, Source};
use crate::settings::AiSettings;
use crate::status::Level;

/// Older entries are no news.
pub const FRESH_SECS: i64 = 86_400;
/// Entries the ticker keeps.
pub const KEEP: usize = 500;
/// Longest watch word list.
pub const MAX_WORDS: usize = 50;

/// A line of the ticker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: i64,
    pub at: i64,
    pub source: Source,
    /// Feed, service (with what happened) or watch word.
    pub origin: String,
    pub title: String,
    pub detail: String,
    pub prio: Prio,
    /// Status news: the level.
    pub level: Option<Level>,
    pub url: Option<String>,
    pub article_id: Option<i64>,
    pub service_id: Option<i64>,
    pub seen: bool,
}

/// Does `text` contain `word` as a whole word (case and accents of ASCII
/// letters ignored; „Claude Code“ also matches across a line break)?
pub fn contains_word(text: &str, word: &str) -> bool {
    let word: String = word.split_whitespace().collect::<Vec<_>>().join(" ");
    if word.chars().count() < 2 {
        return false;
    }
    let hay: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let hay = hay.to_lowercase();
    let needle = word.to_lowercase();
    let mut from = 0;
    while let Some(pos) = hay[from..].find(&needle) {
        let start = from + pos;
        let end = start + needle.len();
        let before = hay[..start].chars().next_back();
        let after = hay[end..].chars().next();
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if edge(before) && edge(after) {
            return true;
        }
        from = start + needle.chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The watch word of `words` found first in `text`.
pub fn watched<'a>(text: &str, words: &'a [String]) -> Option<&'a String> {
    words.iter().find(|w| contains_word(text, w))
}

/// A watch word list cleaned: trimmed, no doubles (case ignored), at most
/// [`MAX_WORDS`].
pub fn clean_words(words: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words {
        let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
        if w.chars().count() >= 2 && !out.iter().any(|o| o.eq_ignore_ascii_case(&w)) {
            out.push(w);
        }
    }
    out.truncate(MAX_WORDS);
    out
}

/// How much an important article matters, if at all: 🔴 or exploited and
/// urgent is high; 🟡 or significance 3 is middle.
pub fn article_prio(row: &ArticleRow, ai: &AiSettings, now: i64) -> Option<Prio> {
    if crate::mix::alarm(row, ai, now) || row.rating == Some(Rating::Critical) {
        Some(Prio::High)
    } else if row.rating == Some(Rating::Relevant) || row.significance == Some(3) {
        Some(Prio::Mid)
    } else {
        None
    }
}

/// A new article (for [`collect`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fresh {
    pub id: i64,
    pub source: String,
    pub ticker: bool,
    pub title: String,
    /// Original title and the start of the text, for watch words.
    pub text: String,
    pub link: Option<String>,
    pub published: i64,
}

/// The news of new articles: from ticker feeds (prio low) and with a
/// watch word (prio middle – the user asked for exactly this). An article
/// that is both counts as a watch word hit.
pub fn news_of(fresh: &[Fresh], words: &[String], now: i64) -> Vec<(i64, News)> {
    fresh
        .iter()
        .filter(|f| now - f.published < FRESH_SECS)
        .filter_map(|f| {
            let hit = watched(&format!("{}\n{}", f.title, f.text), words);
            let (source, prio, from) = match hit {
                Some(word) => (Source::Watch, Prio::Mid, word.clone()),
                None if f.ticker => (Source::Ticker, Prio::Low, f.source.clone()),
                None => return None,
            };
            Some((
                f.id,
                News {
                    source,
                    prio,
                    from,
                    title: crate::status::clean(&f.title, crate::status::TITLE_MAX),
                    detail: if hit.is_some() {
                        f.source.clone()
                    } else {
                        String::new()
                    },
                    target: format!("article:{}", f.id),
                },
            ))
        })
        .collect()
}

impl Db {
    pub(crate) fn mark(&self, name: &str) -> rusqlite::Result<Option<i64>> {
        self.conn()
            .query_row(
                "SELECT value FROM notify_marks WHERE name = ?1",
                [name],
                |r| r.get(0),
            )
            .optional()
    }

    pub(crate) fn set_mark(&self, name: &str, value: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT INTO notify_marks (name, value) VALUES (?1, ?2)
             ON CONFLICT(name) DO UPDATE SET value = excluded.value",
            params![name, value],
        )?;
        Ok(())
    }

    fn newest_article(&self) -> rusqlite::Result<i64> {
        self.conn()
            .query_row("SELECT COALESCE(MAX(id), 0) FROM articles", [], |r| {
                r.get(0)
            })
    }

    /// Articles stored since the last round (the first round: none, it
    /// only sets the mark).
    pub fn fresh_articles(&self) -> rusqlite::Result<Vec<Fresh>> {
        let newest = self.newest_article()?;
        let Some(upto) = self.mark("ticker_upto")? else {
            self.set_mark("ticker_upto", newest)?;
            return Ok(Vec::new());
        };
        let mut stmt = self.conn().prepare(
            "SELECT a.id, s.title, s.ticker, COALESCE(a.title_de, a.title),
                    a.title || ' ' || substr(a.content, 1, 3000), a.link, a.published
             FROM articles a JOIN sources s ON s.id = a.source_id
             WHERE a.id > ?1 AND a.id <= ?2 AND a.twin_of IS NULL
             ORDER BY a.id",
        )?;
        let out = stmt
            .query_map(params![upto, newest], |r| {
                Ok(Fresh {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    ticker: r.get::<_, i64>(2)? != 0,
                    title: r.get(3)?,
                    text: r.get(4)?,
                    link: r.get(5)?,
                    published: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        self.set_mark("ticker_upto", newest)?;
        Ok(out)
    }

    /// One round for the feeds: new articles of ticker feeds and with a
    /// watch word go to the ticker; their news.
    pub fn collect_ticker(&self, words: &[String], now: i64) -> rusqlite::Result<Vec<News>> {
        let fresh = self.fresh_articles()?;
        let links: Vec<(i64, Option<String>)> =
            fresh.iter().map(|f| (f.id, f.link.clone())).collect();
        let mut out = Vec::new();
        for (article, news) in news_of(&fresh, words, now) {
            let url = links
                .iter()
                .find(|(id, _)| *id == article)
                .and_then(|(_, l)| l.clone());
            self.add_ticker_with(&news, now, None, url.as_deref(), None, Some(article))?;
            out.push(news);
        }
        Ok(out)
    }

    /// Adds news to the ticker (status: with its level and service).
    pub fn add_ticker(
        &self,
        news: &News,
        at: i64,
        level: Level,
        url: Option<&str>,
        service_id: Option<i64>,
    ) -> rusqlite::Result<i64> {
        self.add_ticker_with(news, at, Some(level), url, service_id, None)
    }

    /// Adds any news to the ticker.
    pub fn add_ticker_with(
        &self,
        news: &News,
        at: i64,
        level: Option<Level>,
        url: Option<&str>,
        service_id: Option<i64>,
        article_id: Option<i64>,
    ) -> rusqlite::Result<i64> {
        self.conn().execute(
            "INSERT INTO ticker (at, kind, origin, title, detail, prio, level, url, article_id,
                                 service_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                at,
                news.source.key(),
                news.from,
                news.title,
                news.detail,
                news.prio.number(),
                level.map(Level::key),
                url.filter(|u| crate::links::safe_link(u).is_some()),
                article_id,
                service_id
            ],
        )?;
        let id = self.conn().last_insert_rowid();
        // Keep the newest [`KEEP`].
        self.conn().execute(
            "DELETE FROM ticker WHERE id NOT IN (SELECT id FROM ticker ORDER BY id DESC LIMIT ?1)",
            [KEEP as i64],
        )?;
        Ok(id)
    }

    /// The ticker, newest first.
    pub fn ticker(&self, limit: usize) -> rusqlite::Result<Vec<Line>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, at, kind, origin, title, detail, prio, level, url, article_id,
                    service_id, seen
             FROM ticker ORDER BY at DESC, id DESC LIMIT ?1",
        )?;
        stmt.query_map([limit as i64], |r| {
            Ok(Line {
                id: r.get(0)?,
                at: r.get(1)?,
                source: Source::from_key(&r.get::<_, String>(2)?).unwrap_or(Source::Ticker),
                origin: r.get(3)?,
                title: r.get(4)?,
                detail: r.get(5)?,
                prio: Prio::from_number(r.get(6)?),
                level: r.get::<_, Option<String>>(7)?.map(|l| Level::from_key(&l)),
                url: r.get(8)?,
                article_id: r.get(9)?,
                service_id: r.get(10)?,
                seen: r.get::<_, i64>(11)? != 0,
            })
        })?
        .collect()
    }

    /// Ticker lines not seen yet.
    pub fn ticker_unseen(&self) -> rusqlite::Result<usize> {
        self.conn()
            .query_row("SELECT COUNT(*) FROM ticker WHERE seen = 0", [], |r| {
                r.get::<_, i64>(0)
            })
            .map(|n| n as usize)
    }

    pub fn ticker_seen(&self) -> rusqlite::Result<()> {
        self.conn()
            .execute("UPDATE ticker SET seen = 1 WHERE seen = 0", [])?;
        Ok(())
    }

    pub fn set_source_ticker(&self, id: i64, ticker: bool) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE sources SET ticker = ?2 WHERE id = ?1",
            params![id, ticker as i64],
        )?;
        Ok(())
    }

    /// Important articles of `rows` not notified yet; each is noted, so it
    /// comes only once. The first round only notes them all.
    pub fn important_news(
        &self,
        rows: &[ArticleRow],
        ai: &AiSettings,
        now: i64,
    ) -> rusqlite::Result<Vec<News>> {
        let first = self.mark("articles_seen")?.is_none();
        let mut out = Vec::new();
        for row in rows {
            let Some(prio) = article_prio(row, ai, now) else {
                continue;
            };
            if now - row.published > 2 * FRESH_SECS {
                continue;
            }
            let added = self.conn().execute(
                "INSERT OR IGNORE INTO notified_articles (article_id) VALUES (?1)",
                [row.id],
            )?;
            if added == 0 || first {
                continue;
            }
            out.push(News {
                source: Source::Articles,
                prio,
                from: row.source_title.clone(),
                title: crate::status::clean(
                    row.short.as_deref().unwrap_or(&row.title),
                    crate::status::TITLE_MAX,
                ),
                detail: String::new(),
                target: format!("article:{}", row.id),
            });
        }
        if first {
            self.set_mark("articles_seen", now)?;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waechter_findet_ganze_woerter() {
        assert!(contains_word("Neue Lücke in Exchange Server", "exchange"));
        assert!(contains_word("Patch für\nClaude  Code da", "Claude Code"));
        assert!(!contains_word("Exchanger-Update", "Exchange"));
        assert!(!contains_word("Microsoft", "soft"));
        assert!(contains_word("Fehler in Ivanti.", "Ivanti"));
        assert!(!contains_word("kurz", "k"), "zu kurz");
        let words = clean_words(&[
            " Exchange ".into(),
            "exchange".into(),
            "x".into(),
            "Claude   Code".into(),
        ]);
        assert_eq!(words, ["Exchange", "Claude Code"]);
    }

    fn fresh(id: i64, ticker: bool, title: &str, published: i64) -> Fresh {
        Fresh {
            id,
            source: format!("Quelle {id}"),
            ticker,
            title: title.into(),
            text: String::new(),
            link: None,
            published,
        }
    }

    #[test]
    fn ticker_und_waechter_meldungen() {
        let now = 100_000;
        let words = vec!["Exchange".to_string()];
        let list = [
            fresh(1, true, "Neues aus dem Ticker", now - 60),
            fresh(2, false, "Gewöhnlicher Artikel", now - 60),
            fresh(3, false, "Lücke in Exchange", now - 60),
            fresh(4, true, "Exchange im Ticker", now - 60),
            fresh(5, true, "Alt, vom ersten Abruf", now - 3 * FRESH_SECS),
        ];
        let got: Vec<(i64, Source, Prio)> = news_of(&list, &words, now)
            .into_iter()
            .map(|(id, n)| (id, n.source, n.prio))
            .collect();
        assert_eq!(
            got,
            [
                (1, Source::Ticker, Prio::Low),
                (3, Source::Watch, Prio::Mid),
                (4, Source::Watch, Prio::Mid),
            ]
        );
    }

    #[test]
    fn erste_runde_setzt_nur_die_marke() {
        use crate::db::{Db, NewArticle};
        let mut db = Db::open_in_memory().unwrap();
        let cat = db.add_category("News").unwrap();
        let src = db
            .add_source(cat, "Schnell", "https://s.example/feed")
            .unwrap();
        db.set_source_ticker(src, true).unwrap();
        let now = crate::now();
        let art = |guid: &str| NewArticle {
            guid: guid.into(),
            link: Some(format!("https://s.example/{guid}")),
            title: format!("Artikel {guid}"),
            content: String::new(),
            published: Some(now - 60),
            image: None,
            revised: false,
        };
        db.insert_articles(src, &[art("a")], now).unwrap();
        assert!(
            db.collect_ticker(&[], now).unwrap().is_empty(),
            "erste Runde"
        );
        db.insert_articles(src, &[art("b")], now).unwrap();
        let news = db.collect_ticker(&[], now).unwrap();
        assert_eq!(news.len(), 1);
        assert_eq!(news[0].from, "Schnell");
        let lines = db.ticker(10).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].url.as_deref(), Some("https://s.example/b"));
        assert_eq!(db.ticker_unseen().unwrap(), 1);
        db.ticker_seen().unwrap();
        assert_eq!(db.ticker_unseen().unwrap(), 0);
        assert!(
            db.collect_ticker(&[], now).unwrap().is_empty(),
            "nur einmal"
        );
    }
}
