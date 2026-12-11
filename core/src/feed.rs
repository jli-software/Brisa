//! RSS/Atom (and JSON Feed) → [`NewArticle`]s, via `feed-rs`.

use std::borrow::Cow;
use std::sync::OnceLock;

use regex::bytes::Regex;

use crate::db::NewArticle;
use crate::{html, images, links};

/// Most entries Brisa takes from one feed.
pub const MAX_ITEMS: usize = 500;

/// A parsed feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub title: Option<String>,
    /// Language of the feed as its two-letter code (`de`, `en`): the one it
    /// names, else the one its entries are written in, if that is clear
    /// ([`guess_language`]; heise names none).
    pub language: Option<String>,
    pub items: Vec<NewArticle>,
}

/// Dates written as `2026-11-06 14:21:13.0` (no zone, maybe a space
/// instead of `T` – one vendor's advisory feed does this) become RFC 3339
/// in UTC; feed-rs would drop them and the entry would look brand new.
fn zoneless_dates(bytes: &[u8]) -> Cow<'_, [u8]> {
    static DATE: OnceLock<Regex> = OnceLock::new();
    DATE.get_or_init(|| {
        Regex::new(
            r"(<(?:pubDate|published|updated|dc:date|lastBuildDate)>)\s*(\d{4}-\d{2}-\d{2})[ T](\d{2}:\d{2}(?::\d{2})?)(?:\.\d+)?\s*(</)",
        )
        .expect("valid pattern")
    })
    .replace_all(bytes, &b"${1}${2}T${3}Z${4}"[..])
}

/// Guids of RSS entries the feed itself marks as a revision of an older
/// one: `<pubVersion>1.1</pubVersion>` (one vendor's advisories) or
/// `<item Revision="4.0">` (another one's update guide). feed-rs drops
/// both, so they are read from the raw feed. Such an entry comes with the
/// date of its last change as `pubDate` and would look brand new.
fn revised_guids(bytes: &[u8]) -> Vec<String> {
    static ITEM: OnceLock<Regex> = OnceLock::new();
    static GUID: OnceLock<Regex> = OnceLock::new();
    static VERSION: OnceLock<Regex> = OnceLock::new();
    let item =
        ITEM.get_or_init(|| Regex::new(r"(?s)<item\b([^>]*)>(.*?)</item>").expect("valid pattern"));
    let guid = GUID
        .get_or_init(|| Regex::new(r"(?s)<guid\b[^>]*>\s*(.*?)\s*</guid>").expect("valid pattern"));
    let version = VERSION.get_or_init(|| {
        Regex::new(r#"(?:\bRevision\s*=\s*"([\d.]+)"|<pubVersion>\s*([\d.]+)\s*</pubVersion>)"#)
            .expect("valid pattern")
    });
    item.captures_iter(bytes)
        .filter_map(|c| {
            let (attributes, body) = (c.get(1)?.as_bytes(), c.get(2)?.as_bytes());
            let revised = [attributes, body].into_iter().any(|part| {
                version.captures(part).is_some_and(|v| {
                    v.get(1)
                        .or(v.get(2))
                        .and_then(|m| std::str::from_utf8(m.as_bytes()).ok())
                        .is_some_and(crate::detect::later_version)
                })
            });
            if !revised {
                return None;
            }
            let id = guid.captures(body)?.get(1)?.as_bytes();
            Some(html::to_line(&String::from_utf8_lossy(id)))
        })
        .collect()
}

/// An element holding only an empty `<![CDATA[]]>` (one podcast plugin
/// writes `<itunes:summary><![CDATA[]]></itunes:summary>`) makes feed-rs
/// fail the whole feed („missing text“): drop the element.
fn empty_cdata(bytes: &[u8]) -> Cow<'_, [u8]> {
    static EMPTY: OnceLock<Regex> = OnceLock::new();
    EMPTY
        .get_or_init(|| {
            Regex::new(r"<[A-Za-z][\w:.-]*[^>]*>\s*<!\[CDATA\[\]\]>\s*</[A-Za-z][\w:.-]*\s*>")
                .expect("valid pattern")
        })
        .replace_all(bytes, &b""[..])
}

/// Parses a feed; `feed_url` resolves relative links.
pub fn parse(bytes: &[u8], feed_url: &str) -> Result<Parsed, String> {
    let revised = revised_guids(bytes);
    let feed = feed_rs::parser::parse(&*zoneless_dates(&empty_cdata(bytes)))
        .map_err(|e| crate::t!("feed.invalid", error = e))?;
    let title = feed
        .title
        .map(|t| html::to_line(&t.content))
        .filter(|t| !t.is_empty());
    let language = feed.language.as_deref().and_then(language_code);
    let items = feed
        .entries
        .into_iter()
        .take(MAX_ITEMS)
        .map(|entry| {
            let link = entry
                .links
                .iter()
                .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
                .or(entry.links.first())
                .and_then(|l| links::absolute(&l.href, feed_url))
                // Only web links: never `javascript:` or `file:` from a feed.
                .and_then(|u| links::safe_link(&u));
            let title = entry
                .title
                .as_ref()
                .map(|t| html::to_line(&t.content))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| crate::t!("feed.untitled").into());
            // Full text if there is one, else the summary.
            let summary = entry.summary.as_ref().map(|s| s.content.clone());
            let full = entry
                .content
                .as_ref()
                .and_then(|c| c.body.clone())
                .filter(|b| !b.trim().is_empty());
            // The image may hide in either of them.
            let all_html = [full.as_deref(), summary.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
            let image = images::from_entry(&entry, &all_html, link.as_deref(), feed_url);
            let body = full.or(summary).unwrap_or_default();
            let guid = Some(entry.id.trim().to_string())
                .filter(|id| !id.is_empty())
                .or_else(|| link.clone())
                .unwrap_or_else(|| title.clone());
            let published = entry
                .published
                .or(entry.updated)
                .map(|d| d.timestamp().as_second());
            let content = html::to_text(&body);
            let revised = revised.contains(&guid) || crate::detect::revised_text(&title, &content);
            NewArticle {
                guid,
                link,
                title,
                content,
                published,
                image,
                revised,
            }
        })
        .collect::<Vec<NewArticle>>();
    let language = language.or_else(|| {
        let sample: Vec<String> = items
            .iter()
            .take(20)
            .map(|i| {
                let start: String = i.content.chars().take(400).collect();
                format!("{}\n{start}", i.title)
            })
            .collect();
        guess_language(&sample.join("\n"))
    });
    Ok(Parsed {
        title,
        language,
        items,
    })
}

/// Frequent words that only German uses (no „in“, „was“, „will“, „die“:
/// English has them too).
const GERMAN: &[&str] = &[
    "der", "das", "und", "ist", "nicht", "mit", "für", "auf", "ein", "eine", "einen", "einem",
    "einer", "den", "dem", "des", "von", "zu", "sich", "auch", "wird", "werden", "wurde", "bei",
    "nach", "über", "wie", "noch", "im", "zum", "zur", "sind", "hat", "haben", "kann", "können",
    "oder", "aber", "dass", "aus", "vor", "gegen", "bis", "seit", "sie", "er", "wir", "neue",
    "neuen", "mehr", "durch", "unter",
];
/// Frequent words that only English uses.
const ENGLISH: &[&str] = &[
    "the", "and", "is", "are", "of", "to", "for", "with", "on", "that", "this", "from", "by", "be",
    "has", "have", "can", "were", "or", "but", "at", "it", "its", "not", "new", "which", "who",
    "how", "what", "their", "they", "you", "your", "been", "into", "more", "about",
];

/// `de` or `en` if `text` is clearly in that language: at least 5 of its
/// frequent words and twice as many as of the other one; else `None`.
pub fn guess_language(text: &str) -> Option<String> {
    let (mut de, mut en) = (0usize, 0usize);
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        let word = word.to_lowercase();
        if GERMAN.contains(&word.as_str()) {
            de += 1;
        } else if ENGLISH.contains(&word.as_str()) {
            en += 1;
        }
    }
    if de >= 5 && de >= 2 * en {
        Some("de".into())
    } else if en >= 5 && en >= 2 * de {
        Some("en".into())
    } else {
        None
    }
}

/// `de-CH`, `de_DE`, `DE` → `de`; anything else that is not two letters
/// → `None`.
pub fn language_code(tag: &str) -> Option<String> {
    let code = tag.trim().split(['-', '_']).next()?.to_ascii_lowercase();
    (code.len() == 2 && code.chars().all(|c| c.is_ascii_lowercase())).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testdaten(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn ueberarbeitete_meldungen_erkennen() {
        // Wie ein Hersteller-Feed mit `pubVersion` (Datum ohne Zone).
        let advisory = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>A</title>
          <item><title>Vulnerabilities in Node.js: October 2026</title>
            <link>https://vendor.example/sa/node?x=1</link>
            <description>On October 21, 2026, Node.js announced fixes.</description>
            <pubDate>2026-12-09 18:24:24.0</pubDate><pubVersion>1.15</pubVersion>
            <guid>https://vendor.example/sa/node</guid></item>
          <item><title>New SNMP vulnerability</title>
            <link>https://vendor.example/sa/snmp</link><description>First.</description>
            <pubDate>2026-12-10 22:30:25.0</pubDate><pubVersion>1.0</pubVersion>
            <guid>https://vendor.example/sa/snmp</guid></item>
        </channel></rss>"#;
        let parsed = parse(advisory, "https://vendor.example/rss").unwrap();
        assert_eq!(parsed.items.len(), 2);
        assert!(parsed.items[0].revised, "Version 1.15");
        assert!(!parsed.items[1].revised, "Version 1.0");
        assert!(
            parsed.items[1].published.is_some(),
            "Datum ohne Zone gelesen"
        );
        // Wie ein Update-Guide mit `Revision` am Eintrag.
        let guide =
            br#"<?xml version="1.0" encoding="utf-8"?><rss version="2.0"><channel><title>G</title>
          <item Revision="4.0000000000"><guid isPermaLink="false">CVE-2023-50387</guid>
            <title>CVE-2023-50387 DNSSEC</title><description>Information published.</description>
            <pubDate>Fri, 11 Dec 2026 01:06:13 -0800</pubDate></item>
          <item Revision="1.0000000000"><guid isPermaLink="false">CVE-2026-145713</guid>
            <title>CVE-2026-145713 AutoUpdate</title><description>Path traversal.</description>
            <pubDate>Thu, 10 Dec 2026 08:00:00 -0800</pubDate></item>
        </channel></rss>"#;
        let parsed = parse(guide, "https://guide.example/rss").unwrap();
        assert!(parsed.items[0].revised);
        assert!(!parsed.items[1].revised);
        // „Revised on“ im Text.
        let text = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>F</title>
          <item><title>Race condition in httpd</title><guid>FG-IR-26-291</guid>
            <description><![CDATA[<p>CVSSv3 7.5</p><p><em>Revised on 2026-12-10 00:00:00</em></p>]]></description>
            <pubDate>Wed, 09 Dec 2026 00:00:00 -0700</pubDate></item>
        </channel></rss>"#;
        assert!(parse(text, "https://f.example/rss").unwrap().items[0].revised);
    }

    #[test]
    fn rss_2_0() {
        let feed = parse(&testdaten("rss2.xml"), "https://news.example/feed/").unwrap();
        assert_eq!(feed.title.as_deref(), Some("Beispiel Security News"));
        assert_eq!(feed.items.len(), 3);
        let first = &feed.items[0];
        assert_eq!(first.title, "Exchange: Lücke wird aktiv ausgenutzt");
        assert_eq!(first.guid, "https://news.example/artikel/1");
        assert_eq!(
            first.link.as_deref(),
            Some("https://news.example/artikel/1")
        );
        // Volltext aus content:encoded, nicht die Beschreibung.
        assert!(
            first.content.starts_with("Microsoft warnt"),
            "{}",
            first.content
        );
        assert!(first.content.contains("\n\n"));
        assert!(
            first
                .content
                .contains("Advisory (https://msrc.example/adv)")
        );
        assert!(!first.content.contains("<"));
        assert!(!first.content.contains("alert"));
        assert_eq!(first.published, Some(1_765_360_800)); // Wed, 10 Dec 2025 10:00 GMT
        // Ohne guid: der Link; relativer Link wird absolut.
        let second = &feed.items[1];
        assert_eq!(
            second.link.as_deref(),
            Some("https://news.example/artikel/2")
        );
        assert_eq!(second.content, "Nur eine Beschreibung & mehr.");
        // Ohne Datum und Titel.
        let third = &feed.items[2];
        assert_eq!(third.published, None);
        assert_eq!(third.title, "(ohne Titel)");
    }

    #[test]
    fn datum_ohne_zeitzone() {
        let feed = parse(
            &testdaten("datum-ohne-zone.xml"),
            "https://vendor.example/feed",
        )
        .unwrap();
        let dates: Vec<_> = feed.items.iter().map(|i| i.published).collect();
        assert_eq!(
            dates,
            vec![
                Some(1_793_974_873), // 2026-11-06 14:21:13.0 → UTC
                Some(1_793_974_860), // 2026-11-06T14:21 → UTC
                Some(1_765_360_800), // RFC 2822 bleibt wie es ist
                None,                // Unsinn bleibt ohne Datum
            ]
        );
        // Im Text bleibt ein solches Datum unverändert.
        assert!(feed.items[0].content.contains("2026-11-06 14:21:13.0"));
    }

    #[test]
    fn atom() {
        let feed = parse(&testdaten("atom.xml"), "https://blog.example/atom").unwrap();
        assert_eq!(feed.title.as_deref(), Some("Beispiel KI Blog"));
        assert_eq!(feed.items.len(), 2);
        let first = &feed.items[0];
        assert_eq!(first.guid, "tag:blog.example,2025:1");
        assert_eq!(first.title, "Neues Modell & alte Fragen");
        assert_eq!(
            first.link.as_deref(),
            Some("https://blog.example/posts/neues-modell")
        );
        assert_eq!(
            first.content,
            "Absatz eins.\n\nAbsatz zwei mit Code: x < y."
        );
        assert_eq!(first.published, Some(1_765_447_200)); // 2025-12-11T10:00:00Z
        // Nur `updated`, Zusammenfassung als Text.
        let second = &feed.items[1];
        assert_eq!(second.published, Some(1_765_281_600)); // 2025-12-09T12:00:00Z
        assert_eq!(second.content, "Kurzer Text.");
    }

    #[test]
    fn bilder_aus_rss() {
        let feed = parse(&testdaten("bilder-rss.xml"), "https://bilder.example/feed").unwrap();
        let images: Vec<_> = feed.items.iter().map(|i| i.image.as_deref()).collect();
        assert_eq!(
            images,
            [
                // media:content vor media:thumbnail
                Some("https://cdn.example/gross.jpg"),
                Some("https://cdn.example/nur-klein.jpg"),
                // Enclosure mit Bildtyp
                Some("https://cdn.example/enclosure.jpg"),
                // Ton-Enclosure nicht, VG-Wort-Pixel nicht, relativ zum Artikel
                Some("https://bilder.example/artikel/bilder/im-text.png"),
                // Nur ein Zählpixel: keins
                None,
                Some("https://cdn.example/beschreibung.webp"),
            ]
        );
        // Bilder verschwinden aus dem Text.
        assert_eq!(feed.items[3].content, "Text");
    }

    #[test]
    fn bilder_aus_atom_und_bloecke() {
        let feed = parse(&testdaten("bilder-atom.xml"), "https://atom.example/feed").unwrap();
        assert_eq!(
            feed.items[0].image.as_deref(),
            Some("https://atom.example/media/thumb.png")
        );
        assert_eq!(
            feed.items[1].image.as_deref(),
            Some("https://atom.example/posts/2/bild.jpg")
        );
        assert_eq!(
            feed.items[1].content,
            "## Zwischentitel\n\n> Ein Zitat.\n\n• Punkt"
        );
        // Altes Beispiel: Zählpixel ohne Grösse, aber mit Namen.
        let rss = parse(&testdaten("rss2.xml"), "https://news.example/feed/").unwrap();
        assert!(rss.items.iter().all(|i| i.image.is_none()));
    }

    #[test]
    fn sprache_des_feeds() {
        let rss = parse(&testdaten("rss2.xml"), "https://news.example/feed/").unwrap();
        assert_eq!(rss.language.as_deref(), Some("de"));
        let atom = parse(&testdaten("atom.xml"), "https://blog.example/feed").unwrap();
        assert_eq!(atom.language, None);
        assert_eq!(language_code("en_US").as_deref(), Some("en"));
        assert_eq!(language_code("DE").as_deref(), Some("de"));
        assert_eq!(language_code("deutsch"), None);
        assert_eq!(language_code(""), None);
    }

    #[test]
    fn sprache_selbst_erkennen() {
        // Wie heise: deutsch, aber ohne <language>.
        let feed = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
          <title>heise</title><id>x</id><updated>2026-12-10T10:00:00Z</updated>
          <entry><title>Microsoft schliesst Lücke in Exchange</title><id>1</id>
            <updated>2026-12-10T10:00:00Z</updated>
            <summary>Die Lücke wird bereits ausgenutzt. Admins sollten das Update für den
            Server so schnell wie möglich einspielen, auch wenn es noch nicht alle
            Versionen gibt.</summary></entry></feed>"#;
        let parsed = parse(feed.as_bytes(), "https://heise.example/feed").unwrap();
        assert_eq!(parsed.language.as_deref(), Some("de"));
        let english = feed
            .replace("Microsoft schliesst Lücke in Exchange", "Microsoft fixes Exchange flaw")
            .replace(
                "Die Lücke wird bereits ausgenutzt. Admins sollten das Update für den\n            Server so schnell wie möglich einspielen, auch wenn es noch nicht alle\n            Versionen gibt.",
                "The flaw is exploited in the wild, and admins should install the update for their servers as soon as it is out.",
            );
        let parsed = parse(english.as_bytes(), "https://x.example/feed").unwrap();
        assert_eq!(parsed.language.as_deref(), Some("en"));
        // Zu wenig Text: keine Vermutung.
        assert_eq!(
            guess_language("Exchange: Lücke wird aktiv ausgenutzt"),
            None
        );
        assert_eq!(guess_language("Neues Modell & alte Fragen"), None);
        // Gemischt: keine Vermutung.
        assert_eq!(
            guess_language("the and of to for der die das und ist nicht mit"),
            None
        );
    }

    #[test]
    fn kaputter_feed_gibt_fehler() {
        let err = parse(b"<html><body>Kein Feed</body></html>", "https://x.example").unwrap_err();
        assert!(err.starts_with("Kein gültiger Feed"), "{err}");
        assert!(parse(b"", "https://x.example").is_err());
    }

    #[test]
    fn leeres_cdata_bricht_den_feed_nicht() {
        let xml = br#"<?xml version="1.0"?><rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>Blog</title>
<item><title>Eins</title><guid>1</guid><description><![CDATA[Text]]></description>
<itunes:summary>
  <![CDATA[]]>
</itunes:summary></item></channel></rss>"#;
        let parsed = parse(xml, "https://blog.example/feed/").unwrap();
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].title, "Eins");
    }
}
