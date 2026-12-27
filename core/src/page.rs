//! The whole article from its web page (0.26).
//!
//! Many feeds deliver only a teaser, so the reading help had nothing to
//! work with (about half of them said so). When an article is opened or
//! gets a reading help and its text is short, Brisa fetches its page once
//! and takes the article out of it ([`article_text`]).
//!
//! The page is untrusted: it is only turned into text
//! ([`crate::html::to_text`]), nothing in it is run or loaded, and it is
//! never fetched from the local network ([`Kind::Article`]). What was
//! found must fit the title and the teaser ([`fits`]), so a consent page or
//! an error page does not take the article's place. The text stays on this
//! device; the sync folder never holds it.

use std::collections::HashSet;
use std::ops::Range;

use crate::db::Db;
use crate::fetch::{FetchFn, Kind};
use crate::html;

/// A text shorter than this is taken for a teaser.
pub const TEASER_CHARS: usize = 1_200;
/// The page must have at least this much text.
const MIN_CHARS: usize = 400;
/// Deepest nesting followed; a deeper page is left alone.
const MAX_DEPTH: usize = 400;
/// Longest tag looked at (inline pictures sit in tags).
const MAX_TAG_BYTES: usize = 64 * 1024;
/// `<` without an end, after which a page is given up.
const MAX_BROKEN: usize = 200;

/// Elements without content.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr", "!", "?",
];
/// Elements whose content is no markup.
const RAW: &[&str] = &[
    "script", "style", "noscript", "template", "textarea", "title", "iframe",
];
/// Elements that are never part of the text.
const JUNK: &[&str] = &[
    "nav", "aside", "footer", "header", "form", "button", "figure", "svg", "h1", "dialog",
    "select", "video", "audio", "object",
];
/// Words in `class` or `id` of what stands around an article.
const JUNK_WORDS: &[&str] = &[
    "advert",
    "breadcrumb",
    "byline",
    "comment",
    "consent",
    "cookie",
    "newsletter",
    "paywall",
    "promo",
    "recommend",
    "related",
    "share",
    "sharing",
    "sidebar",
    "social",
    "sponsor",
    "subscribe",
    "toolbar",
];

/// The text is only a teaser: worth a look at the page.
pub fn is_teaser(content: &str) -> bool {
    content.chars().take(TEASER_CHARS).count() < TEASER_CHARS
}

/// Fetches the page of article `id` if its text is a teaser, and keeps the
/// longer text. Once per article: `Ok(true)` if the text changed. Without
/// network it is tried again another time.
pub fn fill(db: &Db, fetch: &FetchFn<'_>, id: i64) -> Result<bool, String> {
    let fail = |e: rusqlite::Error| crate::t!("error.database", error = e);
    let Some(job) = db.page_job(id).map_err(fail)? else {
        return Ok(false);
    };
    save(db, &job, load(fetch, &job)).map_err(fail)
}

/// An article whose page is worth a look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub link: String,
}

/// What the page brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Text(String),
    /// Nothing usable: not asked again.
    Nothing,
    /// No network: ask again.
    Offline,
}

/// Fetches and reads the page of `job` (no database: runs in parallel).
pub fn load(fetch: &FetchFn<'_>, job: &Job) -> Found {
    match fetch(&job.link, Kind::Article) {
        Ok(page) => {
            let text = article_text(&String::from_utf8_lossy(&page.body));
            match text.filter(|t| fits(t, &job.title, &job.content)) {
                Some(text) => Found::Text(text),
                None => Found::Nothing,
            }
        }
        Err(e) if crate::fetch::is_offline(&e) => Found::Offline,
        Err(_) => Found::Nothing,
    }
}

/// Keeps what [`load`] found. `true` if the text changed.
pub fn save(db: &Db, job: &Job, found: Found) -> rusqlite::Result<bool> {
    match found {
        Found::Text(text) => db.set_page_text(job.id, Some(&text)).map(|()| true),
        Found::Nothing => db.set_page_text(job.id, None).map(|()| false),
        Found::Offline => Ok(false),
    }
}

/// Is `text` the article of this title and teaser? Clearly longer than the
/// teaser, and with words of both.
pub fn fits(text: &str, title: &str, teaser: &str) -> bool {
    let chars = text.chars().count();
    if chars < MIN_CHARS || chars < teaser.chars().count() * 3 / 2 {
        return false;
    }
    let words = |s: &str| -> HashSet<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 5 && !w.starts_with("http"))
            .map(str::to_lowercase)
            .collect()
    };
    let wanted = words(&format!(
        "{} {}",
        html::to_line(title),
        html::to_line(teaser)
    ));
    if wanted.is_empty() {
        return true;
    }
    let have = words(text);
    let hits = wanted.iter().filter(|w| have.contains(*w)).count();
    hits * 3 >= wanted.len()
}

/// The article of a web page as Brisa's text with block marks, or `None`.
pub fn article_text(page: &str) -> Option<String> {
    let markup = Walk::run(page).and_then(|w| w.text(page));
    let data = json_body(page);
    match (markup, data) {
        // The page's own data has no paragraphs: only if the markup misses
        // a good part of it.
        (Some(m), Some(d)) if m.chars().count() * 10 < d.chars().count() * 6 => Some(d),
        (Some(m), _) => Some(m),
        (None, d) => d,
    }
    .map(|t| {
        without_ad_labels(&t)
            .chars()
            .take(html::MAX_CHARS)
            .collect()
    })
}

/// Lines that only point at an advertisement which is not there any more.
const AD_LABELS: &[&str] = &[
    "anzeige",
    "werbung",
    "weiterlesen nach der anzeige",
    "artikel wird nach der anzeige fortgesetzt",
    "advertisement",
    "article continues below advertisement",
    "continue reading below",
    "story continues below advertisement",
];

fn without_ad_labels(text: &str) -> String {
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            let words = line.trim_matches(|c: char| !c.is_alphanumeric());
            !AD_LABELS.contains(&words.to_lowercase().as_str())
        })
        .collect();
    kept.join("\n")
}

/// `articleBody` of the page's JSON-LD.
fn json_body(page: &str) -> Option<String> {
    let mut best: Option<String> = None;
    let mut rest = page;
    while let Some(at) = rest.find("application/ld+json") {
        rest = &rest[at..];
        let start = rest.find('>')? + 1;
        let end = start + rest[start..].find("</script").unwrap_or(rest.len() - start);
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(rest[start..end].trim()) {
            body_of(&value, &mut best);
        }
        rest = &rest[end..];
    }
    best.map(|b| html::to_text(&b))
        .filter(|b| b.chars().count() >= MIN_CHARS)
}

/// The longest `articleBody` in `value` (serde_json limits the nesting).
fn body_of(value: &serde_json::Value, best: &mut Option<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, v) in map {
                match v.as_str() {
                    Some(text) if key == "articleBody" => {
                        if best.as_ref().is_none_or(|b| b.len() < text.len()) {
                            *best = Some(text.to_string());
                        }
                    }
                    Some(_) => {}
                    None => body_of(v, best),
                }
            }
        }
        serde_json::Value::Array(list) => list.iter().for_each(|v| body_of(v, best)),
        _ => {}
    }
}

/// An open element.
struct Open {
    name: String,
    /// Where its content starts.
    start: usize,
    /// Characters of paragraphs in it (half of what its children hold).
    score: usize,
    /// Text characters directly under it or in inline elements.
    text: usize,
    /// Of these inside links.
    linked: usize,
    junk: bool,
}

/// One pass over a page: which element holds the most text in paragraphs,
/// and what in it does not belong to the article.
#[derive(Default)]
struct Walk {
    open: Vec<Open>,
    /// The best element's content.
    best: Option<(usize, Range<usize>)>,
    /// Subtrees and link tags to leave out, in page order of their end.
    junk: Vec<Range<usize>>,
}

impl Walk {
    fn run(page: &str) -> Option<Walk> {
        let mut w = Walk::default();
        let mut broken = 0;
        let mut i = 0;
        while i < page.len() {
            let rest = &page[i..];
            if rest.starts_with("<!--") {
                let end = rest.find("-->").map_or(rest.len(), |p| p + 3);
                w.junk.push(i..i + end);
                i += end;
                continue;
            }
            if rest.starts_with('<') {
                let mut cut = rest.len().min(MAX_TAG_BYTES);
                while !rest.is_char_boundary(cut) {
                    cut -= 1;
                }
                if let Some(tag) = html::parse_tag(&rest[..cut]) {
                    let raw = &rest[..tag.len];
                    let after = i + tag.len;
                    if tag.closing {
                        w.close(&tag.name, i, after);
                    } else if RAW.contains(&tag.name.as_str()) {
                        let end = end_of_raw(&page[after..], &tag.name);
                        w.junk.push(i..after + end);
                        i = after + end;
                        continue;
                    } else if !VOID.contains(&tag.name.as_str()) && !tag.self_closing {
                        w.start(&tag.name, raw, i, after)?;
                    }
                    if tag.name == "a" {
                        w.junk.push(i..after);
                    }
                    i = after;
                    continue;
                }
                broken += 1;
                if broken > MAX_BROKEN {
                    return None;
                }
            }
            let from = usize::from(rest.starts_with('<'));
            let end = rest[from..].find('<').map_or(rest.len(), |p| p + from);
            w.text_run(&rest[..end]);
            i += end;
        }
        while let Some(last) = w.open.last().map(|o| o.name.clone()) {
            w.close(&last, page.len(), page.len());
        }
        Some(w)
    }

    fn start(&mut self, name: &str, raw: &str, at: usize, after: usize) -> Option<()> {
        // A new paragraph or item ends the one before (HTML lets them open).
        if matches!(name, "p" | "li") && self.open.last().is_some_and(|o| o.name == name) {
            self.close(name, at, at);
        }
        if self.open.len() >= MAX_DEPTH {
            return None;
        }
        let words = |attribute| {
            html::attribute_of(raw, attribute)
                .unwrap_or_default()
                .to_ascii_lowercase()
        };
        let junk = JUNK.contains(&name)
            || (!matches!(name, "html" | "body" | "main" | "article") && {
                let names = format!("{} {}", words("class"), words("id"));
                JUNK_WORDS.iter().any(|w| names.contains(w))
            });
        self.open.push(Open {
            name: name.to_string(),
            // Junk goes with its own tags.
            start: if junk { at } else { after },
            score: 0,
            text: 0,
            linked: 0,
            junk,
        });
        Some(())
    }

    fn text_run(&mut self, text: &str) {
        let n: usize = text.split_whitespace().map(|w| w.chars().count() + 1).sum();
        let linked = self.open.iter().rev().take(4).any(|o| o.name == "a");
        // To the block around it, through inline elements.
        let block = self.open.iter_mut().rev().find(|o| {
            !matches!(
                o.name.as_str(),
                "a" | "b"
                    | "strong"
                    | "em"
                    | "i"
                    | "span"
                    | "code"
                    | "mark"
                    | "u"
                    | "small"
                    | "sup"
            )
        });
        if let Some(o) = block {
            o.text += n;
            if linked {
                o.linked += n;
            }
        }
    }

    /// Closes the innermost `name`, and what is still open in it.
    fn close(&mut self, name: &str, at: usize, after: usize) {
        let Some(ix) = self.open.iter().rposition(|o| o.name == name) else {
            return;
        };
        while self.open.len() > ix {
            let o = self.open.pop().expect("longer than ix");
            let inside_junk = o.junk || self.open.iter().any(|p| p.junk);
            if o.junk {
                let end = if self.open.len() == ix { after } else { at };
                self.junk.push(o.start..end);
            }
            if inside_junk {
                continue;
            }
            let paragraph = matches!(o.name.as_str(), "p" | "li" | "blockquote" | "pre")
                && o.text >= 40
                && o.linked * 2 < o.text;
            if self.best.as_ref().is_none_or(|(s, _)| *s < o.score) && o.score > 0 {
                self.best = Some((o.score, o.start..at));
            }
            if let Some(parent) = self.open.last_mut() {
                // Paragraphs count fully for their parent, then lose a
                // quarter per level: the closest element around all of them
                // wins, not the whole page.
                parent.score += o.score * 3 / 4 + if paragraph { o.text } else { 0 };
            }
        }
    }

    /// The best element without the junk in it, as text.
    fn text(mut self, page: &str) -> Option<String> {
        let (_, range) = self.best.take()?;
        self.junk
            .sort_by_key(|j| (j.start, std::cmp::Reverse(j.end)));
        let mut out = String::new();
        let mut at = range.start;
        for j in &self.junk {
            if j.end <= at || j.start >= range.end {
                continue;
            }
            if j.start > at {
                out.push_str(&page[at..j.start]);
            }
            at = j.end.min(range.end).max(at);
        }
        out.push_str(&page[at..range.end]);
        let text = html::to_text(&out);
        (text.chars().count() >= MIN_CHARS).then_some(text)
    }
}

/// Bytes up to and with `</name…>` in `rest`; without one all of it.
fn end_of_raw(rest: &str, name: &str) -> usize {
    let mut from = 0;
    while let Some(p) = rest[from..].find("</") {
        let at = from + p;
        let end = &rest.as_bytes()[at + 2..];
        if end.len() >= name.len() && end[..name.len()].eq_ignore_ascii_case(name.as_bytes()) {
            return rest[at..].find('>').map_or(rest.len(), |q| at + q + 1);
        }
        from = at + 2;
    }
    rest.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{NewArticle, SeedCategory};
    use crate::fetch::Fetched;

    #[test]
    fn hinweise_auf_werbung_fallen_weg() {
        let page = format!(
            "<article>{}<p>Weiterlesen nach der Anzeige</p>{}<div>Anzeige</div></article>",
            paragraph(1).repeat(3),
            "<p>Die Anzeige bei der Polizei ist erstattet, und das bleibt natürlich stehen.</p>"
        );
        let text = article_text(&page).unwrap();
        assert!(!text.contains("Weiterlesen"), "{text}");
        assert!(text.contains("Die Anzeige bei der Polizei"), "{text}");
    }

    const TITLE: &str = "Exchange: Lücke wird aktiv ausgenutzt";
    const TEASER: &str = "Angreifer übernehmen Exchange-Server über eine neue Lücke.";

    fn paragraph(n: usize) -> String {
        format!(
            "<p>Absatz {n}: Die Lücke in Exchange wird ausgenutzt, Angreifer übernehmen damit \
             Server im <a href=\"/netz\">Netz</a>, und Microsoft liefert den Patch dazu.</p>"
        )
    }

    fn article_page() -> String {
        let body: String = (0..6).map(paragraph).collect();
        format!(
            "<!DOCTYPE html><html><head><title>Seite</title><style>p{{}}</style></head><body>\
             <nav><ul><li>Start</li><li>Politik</li></ul></nav>\
             <div class=\"wrap\"><article><header><h1>{TITLE}</h1><p>Von einer Autorin</p></header>\
             <div class=\"text\">{body}<h2>Was tun</h2><!-- <p>Kommentar</p> -->\
             <script>var a = '<p>böse</p>';</script>\
             <div class=\"newsletter-box\"><p>Abonniere jetzt unseren wöchentlichen Newsletter, \
             er ist kostenlos und kommt am Freitag.</p></div>\
             <ul><li>Patch einspielen<li>Protokolle prüfen</ul>{}</div></article>\
             <aside><p>Andere lasen auch diesen langen Text über etwas ganz anderes, das hier \
             niemanden interessiert.</p></aside></div>\
             <footer><p>Impressum</p></footer></body></html>",
            paragraph(7)
        )
    }

    #[test]
    fn artikel_ohne_drumherum() {
        let text = article_text(&article_page()).unwrap();
        assert!(text.starts_with("Absatz 0: Die Lücke"), "{text}");
        assert!(text.contains("Server im Netz, und Microsoft"), "{text}");
        assert!(text.contains("\n\n## Was tun\n\n"), "{text}");
        assert!(
            text.contains("• Patch einspielen\n• Protokolle prüfen"),
            "{text}"
        );
        assert!(text.contains("Absatz 7"));
        for junk in [
            "Newsletter",
            "böse",
            "Andere lasen",
            "Impressum",
            "Politik",
            "Autorin",
            "http",
            "Kommentar",
        ] {
            assert!(!text.contains(junk), "{junk}: {text}");
        }
        assert!(fits(&text, TITLE, TEASER));
    }

    #[test]
    fn daten_der_seite_wenn_das_markup_nichts_hergibt() {
        let body = "Die Lücke in Exchange wird ausgenutzt. ".repeat(20);
        let page = format!(
            "<html><script type=\"application/ld+json\">{}</script><div id=\"app\"></div></html>",
            serde_json::json!({"@graph": [{"@type": "NewsArticle", "articleBody": body}]})
        );
        assert_eq!(article_text(&page).unwrap(), body.trim());
    }

    #[test]
    fn fremde_seite_zaehlt_nicht() {
        let consent = "Wir und unsere Partner verarbeiten Daten auf deinem Gerät. ".repeat(20);
        assert!(!fits(&consent, TITLE, TEASER));
        assert!(!fits("Lücke in Exchange", TITLE, TEASER), "zu kurz");
        assert_eq!(article_text("<html><body><p>kurz</p></body></html>"), None);
        assert_eq!(article_text(""), None);
    }

    /// Broken and hostile pages end quickly and without a panic.
    #[test]
    fn kaputte_seiten() {
        let started = std::time::Instant::now();
        for page in [
            "<".repeat(300_000),
            "<a ".repeat(200_000),
            "<div>".repeat(200_000),
            "</div>".repeat(200_000),
            "<p>ü".repeat(200_000),
            "<script>".repeat(50_000),
            "<!--".repeat(100_000),
            "<p title=\"".into(),
            "</".into(),
        ] {
            let _ = article_text(&page);
        }
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn einmal_holen_und_behalten() {
        let mut db = Db::open_in_memory().unwrap();
        db.seed(&[SeedCategory {
            name: "Security",
            sources: &[("Sec", "https://sec.example/feed")],
        }])
        .unwrap();
        let article = |n: usize, content: String| NewArticle {
            guid: format!("g{n}"),
            link: Some(format!("https://sec.example/{n}")),
            title: TITLE.into(),
            content,
            published: Some(1_000 + n as i64),
            image: None,
            revised: false,
        };
        db.insert_articles(
            1,
            &[
                article(1, TEASER.into()),
                article(2, "Langer Text. ".repeat(200)),
                article(3, TEASER.into()),
                article(4, TEASER.into()),
            ],
            2_000,
        )
        .unwrap();
        let id = |n: i64| {
            let rows = db.ai_rows(0).unwrap();
            rows.iter().find(|r| r.published == 1_000 + n).unwrap().id
        };
        let asked = std::sync::Mutex::new(Vec::new());
        let fetch = |url: &str, kind: Kind| {
            assert_eq!(kind, Kind::Article);
            asked.lock().unwrap().push(url.to_string());
            match url.rsplit('/').next() {
                Some("1") => Ok(Fetched {
                    body: article_page().into_bytes(),
                    ..Fetched::default()
                }),
                Some("3") => Err("HTTP 404".into()),
                _ => Err(crate::t!("fetch.timeout").to_string()),
            }
        };
        assert!(fill(&db, &fetch, id(1)).unwrap());
        let text = db.article(id(1)).unwrap().unwrap().content;
        assert!(text.contains("Absatz 7"), "{text}");
        assert!(!fill(&db, &fetch, id(1)).unwrap(), "nur einmal");
        assert!(!fill(&db, &fetch, id(2)).unwrap(), "schon ganz");
        for _ in 0..2 {
            assert!(!fill(&db, &fetch, id(3)).unwrap());
            assert!(!fill(&db, &fetch, id(4)).unwrap());
        }
        // 404: einmal; ohne Netz: wieder.
        let asked = asked.lock().unwrap();
        let count = |n: &str| asked.iter().filter(|u| u.ends_with(n)).count();
        assert_eq!(
            (count("/1"), count("/2"), count("/3"), count("/4")),
            (1, 0, 1, 2)
        );
        assert_eq!(db.article(id(3)).unwrap().unwrap().content, TEASER);
    }
}
