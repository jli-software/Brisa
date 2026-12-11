//! „Quelle hinzufügen“: from what the user typed to a feed.
//!
//! The address may be a feed or a normal web page. Brisa fetches it with
//! its own fetcher ([`Kind::Check`]) and parser – like `probe` – and, if it
//! is a page, looks in its head for `<link rel="alternate" type="…rss+xml|
//! atom+xml">` and tries those. The result names the feed's title as a
//! suggestion and keeps its entries, so the new source shows them at once.

use crate::db::{Db, InsertRules};
use crate::feed::Parsed;
use crate::fetch::{FetchFn, Kind};
use crate::{feed, html, links};

/// Feeds of a page Brisa tries at most.
const MAX_CANDIDATES: usize = 4;

/// A feed found for an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The feed's own URL (the page's feed, if a page was typed).
    pub url: String,
    /// Suggested name: the feed's title, else the page's link title, else
    /// the host.
    pub title: String,
    /// Found on a page (not typed directly).
    pub from_page: bool,
    pub feed: Parsed,
}

/// The typed address as a URL: `https://` added if there is no scheme.
pub fn normalize(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Bitte eine Adresse eingeben".into());
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    links::safe_link(&with_scheme).ok_or_else(|| "Nur http- und https-Adressen".into())
}

/// Finds the feed behind `input`.
pub fn probe(input: &str, fetch: &FetchFn) -> Result<Found, String> {
    let url = normalize(input)?;
    let fetched = fetch(&url, Kind::Check)?;
    let parse_error = match feed::parse(&fetched.body, &url) {
        Ok(parsed) => return Ok(found(url, None, false, parsed)),
        Err(e) => e,
    };
    let text = String::from_utf8_lossy(&fetched.body);
    if !html::looks_like_html(&text) {
        return Err(parse_error);
    }
    let candidates = html::feed_links(&text, &url);
    if candidates.is_empty() {
        return Err("Auf dieser Seite ist kein Feed (RSS/Atom) angegeben".into());
    }
    let mut last = String::new();
    for (candidate, title) in candidates.into_iter().take(MAX_CANDIDATES) {
        match fetch(&candidate, Kind::Check).and_then(|f| feed::parse(&f.body, &candidate)) {
            Ok(parsed) => return Ok(found(candidate, title, true, parsed)),
            Err(e) => last = e,
        }
    }
    Err(format!("Der Feed der Seite geht nicht: {last}"))
}

/// „Hinzufügen“: stores the found source in `category_id` under `title`
/// and its entries right away (by `rules`: on the first fetch older ones
/// count as read). Returns the new source's id and how many are new.
pub fn add(
    db: &mut Db,
    category_id: i64,
    title: &str,
    found: &Found,
    rules: InsertRules,
    now: i64,
) -> Result<(i64, usize), String> {
    let id = db.add_source(category_id, title, &found.url)?;
    let added = crate::refresh::store(db, id, &found.feed, now, rules)?;
    Ok((id, added))
}

fn found(url: String, link_title: Option<String>, from_page: bool, feed: Parsed) -> Found {
    let host = url::Url::parse(&url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        })
        .unwrap_or_default();
    let title = feed
        .title
        .clone()
        .or(link_title)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(host);
    Found {
        url,
        title,
        from_page,
        feed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::Fetched;

    fn testdaten(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../testdaten")
                .join(name),
        )
        .unwrap()
    }

    fn fake(url: &str, kind: Kind) -> Result<Fetched, String> {
        assert_eq!(kind, Kind::Check, "nie bedingt");
        let body = match url {
            "https://news.example/blog/" | "https://news.example/" => {
                testdaten("seite-mit-feeds.html")
            }
            "https://news.example/feed/" => testdaten("rss2.xml"),
            "https://direkt.example/atom" => testdaten("atom.xml"),
            "https://leer.example/" => b"<html><head></head><body>Hallo</body></html>".to_vec(),
            "https://kaputt.example/" => b"%PDF-1.4".to_vec(),
            _ => return Err("HTTP 404".into()),
        };
        Ok(Fetched {
            body,
            ..Default::default()
        })
    }

    #[test]
    fn adresse_ergaenzen() {
        assert_eq!(
            normalize(" news.example ").unwrap(),
            "https://news.example/"
        );
        assert_eq!(
            normalize("http://a.example/feed").unwrap(),
            "http://a.example/feed"
        );
        assert!(normalize("").is_err());
        assert!(normalize("ftp://a.example/").is_err());
        assert!(normalize("javascript:alert(1)").is_err());
    }

    #[test]
    fn feed_direkt_oder_ueber_die_seite() {
        let direct = probe("https://direkt.example/atom", &fake).unwrap();
        assert!(!direct.from_page);
        assert_eq!(direct.url, "https://direkt.example/atom");
        assert!(!direct.feed.items.is_empty());
        assert!(!direct.title.is_empty());

        let page = probe("news.example/blog/", &fake).unwrap();
        assert!(page.from_page);
        assert_eq!(page.url, "https://news.example/feed/");
        assert_eq!(page.feed.items.len(), 3);
        // Titel des Feeds (rss2.xml) als Vorschlag.
        assert_eq!(Some(page.title.clone()), page.feed.title);

        let none = probe("https://leer.example/", &fake).unwrap_err();
        assert!(none.contains("kein Feed"), "{none}");
        let broken = probe("https://kaputt.example/", &fake).unwrap_err();
        assert!(broken.contains("Kein gültiger Feed"), "{broken}");
        assert_eq!(
            probe("https://weg.example/", &fake).unwrap_err(),
            "HTTP 404"
        );
    }

    #[test]
    fn gefundene_quelle_speichern() {
        let mut db = Db::open_in_memory().unwrap();
        let security = db.add_category("Security").unwrap();
        let found = probe("news.example", &fake).unwrap();
        let now = 1_765_540_800; // 2025-12-12T12:00:00Z, rss2.xml: 10.–12.12.
        let rules = InsertRules {
            read_before_on_first: now - 86_400,
            skip_before: None,
        };
        let (id, added) = add(&mut db, security, "  Mein Feed ", &found, rules, now).unwrap();
        assert_eq!(added, found.feed.items.len());
        let source = db
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .unwrap();
        assert_eq!(source.title, "Mein Feed");
        assert_eq!(source.url, "https://news.example/feed/");
        assert!(source.last_success.is_some(), "gilt als abgerufen");
        let rows = db.articles(crate::db::Filter::Source(id), 10).unwrap();
        assert!(rows.iter().any(|r| r.read), "älter als ein Tag: gelesen");
        assert!(rows.iter().any(|r| !r.read));
        assert!(
            add(&mut db, security, "Nochmals", &found, rules, now)
                .unwrap_err()
                .contains("gibt es schon")
        );
    }
}
