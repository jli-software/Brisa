//! A channel's answer → [`Entry`]s. Pure functions, tested with real,
//! shortened answers (`testdaten/dev/`).
//!
//! Changelog pages (checked 14.12.2026):
//! - OpenAI `changelog.md`: `## December, 2026` / `### Dec 11`, then a
//!   line `Feature · Model: … · API: …` and the text – no title.
//! - Gemini `changelog.md.txt`: `## December 11, 2026 {% id="…" %}`, then
//!   bullets `*   **Title**: text` – one entry per bullet.
//! - Mistral: only HTML; as text a line „December 3, 2026“ before each
//!   entry, then its product, its title, „Learn more“.
//!
//! Deprecation pages: Markdown tables (OpenAI, Anthropic) or Markdoc
//! `{% table %}` with `* cell` lines (Gemini); the column with
//! „Shutdown“/„Retirement“ in its head gives the date.

use std::sync::OnceLock;

use chrono::{Datelike as _, NaiveDate};
use regex::Regex;

use super::{Entry, Format, TEXT_MAX, TITLE_MAX, key_of, noon, normalized};
use crate::fetch::Fetched;

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// The month of a word (`Dec`, `December`, `Sept.`), 1–12.
pub fn month(word: &str) -> Option<u32> {
    let w = word.trim_end_matches('.').to_lowercase();
    if w.chars().count() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| m.starts_with(&w))
        .map(|i| i as u32 + 1)
}

const MONTH_RE: &str = r"(Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|June?|July?|Aug(?:ust)?|Sept?(?:ember)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)\.?";

fn re(cell: &'static OnceLock<Regex>, pattern: impl FnOnce() -> String) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&pattern()).expect("valid pattern"))
}

/// A date at the start of `text` and where it ends: `2026-11-23`,
/// `December 11, 2026`, `Dec 11` (year from `year`), `11 December 2026`.
pub fn date_at_start(text: &str, year: Option<i32>) -> Option<(NaiveDate, usize)> {
    static ISO: OnceLock<Regex> = OnceLock::new();
    static MDY: OnceLock<Regex> = OnceLock::new();
    static DMY: OnceLock<Regex> = OnceLock::new();
    let iso = re(&ISO, || r"^(\d{4})-(\d{2})-(\d{2})\b".into());
    if let Some(c) = iso.captures(text) {
        let d =
            NaiveDate::from_ymd_opt(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?)?;
        return Some((d, c.get(0)?.end()));
    }
    let mdy = re(&MDY, || {
        format!(r"(?i)^{MONTH_RE}\s+(\d{{1,2}})(?:st|nd|rd|th)?\b(?:,?\s+(\d{{4}})\b)?")
    });
    if let Some(c) = mdy.captures(text) {
        let y = match c.get(3) {
            Some(y) => y.as_str().parse().ok()?,
            None => year?,
        };
        let d = NaiveDate::from_ymd_opt(y, month(&c[1])?, c[2].parse().ok()?)?;
        return Some((d, c.get(0)?.end()));
    }
    let dmy = re(&DMY, || {
        format!(r"(?i)^(\d{{1,2}})\.?\s+{MONTH_RE}(?:,?\s+(\d{{4}})\b)?")
    });
    if let Some(c) = dmy.captures(text) {
        let y = match c.get(3) {
            Some(y) => y.as_str().parse().ok()?,
            None => year?,
        };
        let d = NaiveDate::from_ymd_opt(y, month(&c[2])?, c[1].parse().ok()?)?;
        return Some((d, c.get(0)?.end()));
    }
    None
}

/// The year of a month heading without a day: `December, 2026`,
/// `December 2026`.
pub fn month_heading(text: &str) -> Option<i32> {
    static MY: OnceLock<Regex> = OnceLock::new();
    let my = re(&MY, || format!(r"(?i)^{MONTH_RE},?\s+(\d{{4}})$"));
    my.captures(text.trim()).and_then(|c| c[2].parse().ok())
}

/// All dates with a year anywhere in `text` (for „takes effect on …“).
pub fn dates_in(text: &str) -> Vec<NaiveDate> {
    static ANY: OnceLock<Regex> = OnceLock::new();
    let any = re(&ANY, || {
        format!(
            r"(?i)\b(?:(\d{{4}})-(\d{{2}})-(\d{{2}})|{MONTH_RE}\s+(\d{{1,2}})(?:st|nd|rd|th)?,?\s+(\d{{4}})|(\d{{1,2}})\.?\s+{MONTH_RE},?\s+(\d{{4}}))\b"
        )
    });
    any.captures_iter(text)
        .filter_map(|c| {
            let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<u32>().ok());
            if let (Some(y), Some(m), Some(d)) = (n(1), n(2), n(3)) {
                return NaiveDate::from_ymd_opt(y as i32, m, d);
            }
            if let (Some(m), Some(d), Some(y)) =
                (c.get(4).and_then(|m| month(m.as_str())), n(5), n(6))
            {
                return NaiveDate::from_ymd_opt(y as i32, m, d);
            }
            if let (Some(d), Some(m), Some(y)) =
                (n(7), c.get(8).and_then(|m| month(m.as_str())), n(9))
            {
                return NaiveDate::from_ymd_opt(y as i32, m, d);
            }
            None
        })
        .collect()
}

/// The page a person reads for a Markdown address (`…/changelog.md` →
/// `…/changelog`, `…/changelog.md.txt` → `…/changelog`).
pub fn human_page(url: &str) -> String {
    for end in [".md.txt", ".md"] {
        if let Some(base) = url.strip_suffix(end) {
            return base.to_string();
        }
    }
    url.to_string()
}

/// Markdoc tags (`{% id="12-11-2026" %}`, `{% callout %}`) out of a line.
fn without_markdoc(line: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    re(&TAG, || r"\{%.*?%\}".into())
        .replace_all(line, "")
        .trim_end()
        .to_string()
}

/// The `id` of a Markdoc tag in `line`, for the anchor.
fn markdoc_id(line: &str) -> Option<String> {
    static ID: OnceLock<Regex> = OnceLock::new();
    re(&ID, || r#"\{%\s*id="([A-Za-z0-9_-]+)"\s*%\}"#.into())
        .captures(line)
        .map(|c| c[1].to_string())
}

/// Markdown made plain: `[label](target)` → `label (https://…)` when the
/// target is a web address (relative ones resolved against `page`), else
/// `label`; emphasis and code marks gone; HTML tags gone.
pub fn plain(text: &str, page: &str) -> String {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let link = re(&LINK, || r"\[([^\]\n]*)\]\(([^)\s]*)\)".into());
    let linked = link.replace_all(text, |c: &regex::Captures| {
        let label = c[1].trim().to_string();
        let target = crate::links::absolute(&c[2], page).and_then(|u| crate::links::safe_link(&u));
        match target {
            Some(url) if !label.is_empty() => format!("{label} ({url})"),
            Some(url) => url,
            None => label,
        }
    });
    let unmarked = linked.replace("**", "").replace("__", "").replace('`', "");
    let text = if crate::html::looks_like_html(&unmarked) {
        crate::html::to_line(&unmarked)
    } else {
        unmarked
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Plain and short.
fn short(text: &str, max: usize) -> String {
    crate::status::clean(text, max)
}

/// The first sentence of `text` (for an entry without a title), without
/// link targets.
pub fn first_sentence(text: &str) -> String {
    static TARGET: OnceLock<Regex> = OnceLock::new();
    let bare = re(&TARGET, || r"\s*\(https?://[^)\s]*\)".into()).replace_all(text, "");
    let end = bare
        .match_indices(['.', '!', '?'])
        .map(|(i, _)| i)
        .find(|i| bare[i + 1..].chars().next().is_none_or(char::is_whitespace))
        .map(|i| i + 1)
        .unwrap_or(bare.len());
    short(bare[..end].trim().trim_end_matches('.'), TITLE_MAX)
}

/// Lines a page's chrome leaves in its text: icon names (`bellDot`,
/// `chevronRight`), „Learn more“.
fn is_noise(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    let lower = t.to_lowercase();
    if matches!(
        lower.as_str(),
        "learn more" | "read more" | "more" | "see more" | "plus" | "new"
    ) {
        return true;
    }
    // One ASCII word starting small with a capital inside: an icon name.
    !t.contains(' ')
        && t.chars().all(|c| c.is_ascii_alphanumeric())
        && t.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && t.chars().any(|c| c.is_ascii_uppercase())
}

/// Is `line` the kind line of an OpenAI entry (`Feature · Model: …`,
/// `Update`)?
fn is_tags(line: &str) -> bool {
    let t = line.trim();
    let first = t.split(" · ").next().unwrap_or("").trim();
    matches!(
        first.to_lowercase().as_str(),
        "feature" | "update" | "fix" | "announcement" | "deprecation" | "improvement" | "security"
    ) && (t.contains(" · ") || !t.contains(' '))
}

/// Marks an empty link of an HTML page (a whole card as link) in its
/// text: `\u{1}link:<href>`.
const LINK_MARK: &str = "\u{1}link:";

/// Empty links (`<a href="…"></a>` over a whole card) as marked lines, so
/// the entry they stand before can take them.
fn mark_card_links(html: &str) -> String {
    static EMPTY: OnceLock<Regex> = OnceLock::new();
    re(&EMPTY, || {
        r#"(?is)<a\b[^>]*?\bhref="([^"]+)"[^>]*>\s*</a>"#.into()
    })
    .replace_all(html, |c: &regex::Captures| {
        format!("<p>{LINK_MARK}{}</p>", &c[1])
    })
    .into_owned()
}

/// A part of a page under one date.
struct Section {
    /// The page's own link of this entry (an HTML card).
    link: Option<String>,
    day: NaiveDate,
    /// What the heading says after the date (`: Claude Opus 4.5 model`).
    title: String,
    anchor: Option<String>,
    /// The heading's level (`#` count); 0: a plain date line.
    level: usize,
    lines: Vec<String>,
}

/// The sections of a changelog page (Markdown, or the text of HTML).
fn sections(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut open = false;
    let mut year: Option<i32> = None;
    let mut pending: Option<String> = None;
    for raw in text.lines() {
        let line = without_markdoc(raw);
        let trimmed = line.trim();
        if let Some(href) = trimmed.strip_prefix(LINK_MARK) {
            pending = Some(href.trim().to_string());
            continue;
        }
        if is_noise(trimmed) && !trimmed.is_empty() {
            // Icons between a card's link and its date.
            if open && let Some(s) = out.last_mut() {
                s.lines.push(line);
            }
            continue;
        }
        let level = trimmed.chars().take_while(|c| *c == '#').count();
        let content = trimmed.trim_start_matches('#').trim();
        if let Some(y) = month_heading(content) {
            year = Some(y);
            open = false;
            continue;
        }
        let datable = level > 0 || content.chars().count() <= 40;
        if datable && let Some((day, end)) = date_at_start(content, year) {
            let rest = content[end..]
                .trim_start_matches([':', '-', '–', '—', ',', ' '])
                .trim();
            // A plain line is a date line only when it is nothing else.
            if level > 0 || rest.is_empty() {
                year = Some(day.year());
                out.push(Section {
                    link: pending.take(),
                    day,
                    title: rest.to_string(),
                    anchor: markdoc_id(raw),
                    level,
                    lines: Vec::new(),
                });
                open = true;
                continue;
            }
        }
        if !trimmed.is_empty() {
            pending = None;
        }
        if level > 0 && open {
            let own = out.last().map(|s| s.level).unwrap_or(0);
            if own > 0 && level <= own {
                open = false;
                continue;
            }
        }
        if open && let Some(s) = out.last_mut() {
            s.lines.push(line);
        }
    }
    out
}

/// Bullets at the start of a line (`*   **Title**: text`, `- text`),
/// each with the lines that continue it.
fn bullets(lines: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let starts = line.starts_with("* ") || line.starts_with("- ");
        if starts {
            out.push(line[2..].trim().to_string());
        } else if let Some(last) = out.last_mut()
            && !line.trim().is_empty()
        {
            last.push(' ');
            last.push_str(line.trim());
        }
    }
    out
}

/// A bullet's bold title (`**Title**: text` → (Title, text)).
fn bold_title(bullet: &str) -> Option<(String, String)> {
    let rest = bullet.strip_prefix("**")?;
    let end = rest.find("**")?;
    let title = rest[..end].trim().trim_end_matches(':').trim().to_string();
    let text = rest[end + 2..]
        .trim_start_matches([':', ' ', '-', '–'])
        .trim()
        .to_string();
    (!title.is_empty()).then_some((title, text))
}

fn entry(
    page: &str,
    section: &Section,
    title: String,
    text: String,
    tags: String,
    derived: bool,
) -> Entry {
    let at = noon(section.day);
    let title = short(&title, TITLE_MAX);
    let url = match (&section.link, &section.anchor) {
        (Some(link), _) => crate::links::absolute(link, page).unwrap_or_else(|| human_page(page)),
        (None, Some(anchor)) => format!("{}#{anchor}", human_page(page)),
        (None, None) => human_page(page),
    };
    Entry {
        key: key_of(&[&section.day.to_string(), &normalized(&title)]),
        at: Some(at),
        text: short(&text, TEXT_MAX),
        tags,
        url: crate::links::safe_link(&url),
        derived_title: derived,
        title,
        ..Entry::default()
    }
}

/// A changelog page cut at its dates. `html`: the answer is HTML (its
/// text is read).
pub fn changelog(body: &str, page: &str, html: bool) -> Vec<Entry> {
    let text = if html {
        // Tags side by side (`<span>Vibe Work</span><span>Vibe Code</span>`)
        // would run together.
        crate::html::to_text(&mark_card_links(body).replace("</span><span", "</span> · <span"))
    } else {
        body.to_string()
    };
    let mut out: Vec<Entry> = Vec::new();
    for section in sections(&text) {
        let lines: Vec<String> = section
            .lines
            .iter()
            .filter(|l| !(html && is_noise(l)))
            .cloned()
            .collect();
        let items = bullets(&lines);
        let titled: Vec<(String, String)> = items.iter().filter_map(|b| bold_title(b)).collect();
        if section.title.is_empty() && !titled.is_empty() && titled.len() == items.len() {
            for (title, text) in titled {
                let title = plain(&title, page);
                let text = plain(&text, page);
                out.push(entry(page, &section, title, text, String::new(), false));
            }
            continue;
        }
        let mut rest: Vec<String> = lines
            .iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        let mut tags = String::new();
        if rest.first().is_some_and(|l| is_tags(l)) {
            tags = rest.remove(0);
        }
        let (title, derived) = if !section.title.is_empty() {
            (plain(&section.title, page), false)
        } else if html {
            // Mistral: short lines (the product) before the title.
            match rest
                .iter()
                .position(|l| l.split_whitespace().count() >= 3 && !l.contains(" · "))
            {
                Some(i) => {
                    let before: Vec<String> = rest.drain(..i).collect();
                    if tags.is_empty() {
                        tags = before.join(" · ");
                    }
                    (rest.remove(0), false)
                }
                None if !rest.is_empty() => (rest.remove(0), false),
                None => continue,
            }
        } else {
            let text = plain(&rest.join("\n"), page);
            (first_sentence(&text), true)
        };
        let text = plain(&rest.join("\n"), page);
        if title.is_empty() && text.is_empty() {
            continue;
        }
        out.push(entry(page, &section, title, text, tags, derived));
    }
    // The same entry twice on a page (OpenAI repeats a day): once.
    let mut seen = std::collections::HashSet::new();
    out.retain(|e| seen.insert(e.key.clone()));
    out
}

/// The tables of a page: Markdown (`| a | b |`) and Markdoc
/// (`{% table %}` with `* cell` lines, rows split by `---`). Each table
/// is its rows of cells, the head first.
pub fn tables(text: &str) -> Vec<Vec<Vec<String>>> {
    let mut out: Vec<Vec<Vec<String>>> = Vec::new();
    let mut pipe: Vec<Vec<String>> = Vec::new();
    let mut doc: Option<Vec<Vec<String>>> = None;
    let flush = |pipe: &mut Vec<Vec<String>>, out: &mut Vec<Vec<Vec<String>>>| {
        if pipe.len() >= 2 {
            out.push(std::mem::take(pipe));
        }
        pipe.clear();
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("{% table") {
            doc = Some(vec![Vec::new()]);
            continue;
        }
        if t.starts_with("{% /table") {
            if let Some(mut rows) = doc.take() {
                rows.retain(|r| !r.is_empty());
                if rows.len() >= 2 {
                    out.push(rows);
                }
            }
            continue;
        }
        if let Some(rows) = doc.as_mut() {
            if t == "---" {
                rows.push(Vec::new());
            } else if let Some(cell) = t.strip_prefix('*') {
                if let Some(row) = rows.last_mut() {
                    row.push(cell.trim().to_string());
                }
            } else if !t.is_empty()
                && let Some(cell) = rows.last_mut().and_then(|r| r.last_mut())
            {
                cell.push(' ');
                cell.push_str(t);
            }
            continue;
        }
        if t.starts_with('|') {
            let cells: Vec<String> = t
                .trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect();
            // The line under the head (`| --- | :--- |`).
            if cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
            {
                continue;
            }
            pipe.push(cells);
        } else {
            flush(&mut pipe, &mut out);
        }
    }
    flush(&mut pipe, &mut out);
    out
}

/// A deprecation page: one entry per row with a shutdown date that has
/// not passed (`today`). The same model twice (a status table and the
/// history): once, the first.
pub fn deprecations(body: &str, page: &str, today: NaiveDate) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for table in tables(body) {
        let head: Vec<String> = table[0]
            .iter()
            .map(|h| plain(h, page).to_lowercase())
            .collect();
        let col = |words: &[&str], not: &[&str]| {
            head.iter().position(|h| {
                words.iter().any(|w| h.contains(w)) && !not.iter().any(|n| h.contains(n))
            })
        };
        let Some(date_col) = col(
            &["shutdown", "retirement", "retire", "sunset", "end of life"],
            &[],
        ) else {
            continue;
        };
        let what_col =
            col(&["model", "feature", "endpoint", "name"], &["replacement"]).unwrap_or(0);
        let repl_col = col(&["replacement"], &[]);
        let state_col = col(&["state", "status"], &[]);
        for row in &table[1..] {
            let cell = |i: usize| row.get(i).map(|c| plain(c, page)).unwrap_or_default();
            let date_text = cell(date_col);
            let lower = date_text.to_lowercase();
            if lower.contains("not sooner") || lower.contains("no shutdown") {
                continue;
            }
            if state_col.is_some_and(|i| cell(i).to_lowercase().starts_with("active")) {
                continue;
            }
            let Some((day, _)) = date_at_start(&date_text, None) else {
                continue;
            };
            if day < today {
                continue;
            }
            let what = short(&strip_targets(&cell(what_col)), TITLE_MAX);
            if what.is_empty() {
                continue;
            }
            let replacement = repl_col
                .map(|i| short(&strip_targets(&cell(i)), TITLE_MAX))
                .unwrap_or_default();
            let key = key_of(&["dep", &normalized(&what)]);
            if out.iter().any(|e| e.key == key) {
                continue;
            }
            out.push(Entry {
                key,
                at: None,
                text: if replacement.is_empty() {
                    String::new()
                } else {
                    format!("→ {replacement}")
                },
                tags: "deprecation".into(),
                url: crate::links::safe_link(&human_page(page)),
                due: Some(noon(day)),
                replacement,
                title: what,
                derived_title: false,
            });
        }
    }
    out.sort_by_key(|e| e.due);
    out
}

/// `label (https://…)` → `label`.
fn strip_targets(text: &str) -> String {
    static TARGET: OnceLock<Regex> = OnceLock::new();
    re(&TARGET, || r"\s*\(https?://[^)\s]*\)".into())
        .replace_all(text, "")
        .trim()
        .to_string()
}

/// A generic feed title that says nothing („Claude Platform release
/// notes — December 14, 2026“, „Release notes“).
fn generic_title(title: &str) -> bool {
    let lower = title.to_lowercase();
    (lower.contains("release notes") || lower.contains("changelog") || lower.contains("updates"))
        && (title.chars().any(|c| c.is_ascii_digit()) || title.split_whitespace().count() <= 3)
}

/// Does `title` pass the channel's filter? `only`: one of these words
/// (case ignored); `skip_pre`: no preview version.
pub fn passes(title: &str, only: &[String], skip_pre: bool) -> bool {
    let lower = title.to_lowercase();
    if !only.is_empty() && !only.iter().any(|w| lower.contains(&w.to_lowercase())) {
        return false;
    }
    if skip_pre && crate::github::release::level(title, false) == crate::github::release::Kind::Pre
    {
        return false;
    }
    true
}

/// A feed (also `releases.atom`, also one sent as `text/plain`).
pub fn feed(body: &[u8], url: &str) -> Result<Vec<Entry>, String> {
    let parsed = crate::feed::parse(body, url)?;
    Ok(parsed
        .items
        .into_iter()
        .map(|item| {
            let text = short(&item.content, TEXT_MAX);
            let (title, derived) = if generic_title(&item.title) && !text.is_empty() {
                (first_sentence(&text), true)
            } else {
                (short(&item.title, TITLE_MAX), false)
            };
            Entry {
                key: key_of(&["feed", item.guid.trim()]),
                at: item.published,
                text,
                tags: String::new(),
                url: item.link,
                due: None,
                replacement: String::new(),
                derived_title: derived,
                title,
            }
        })
        .collect())
}

/// Reads a channel's answer.
pub fn read(
    format: Format,
    fetched: &Fetched,
    url: &str,
    today: NaiveDate,
) -> Result<Vec<Entry>, String> {
    let body = String::from_utf8_lossy(&fetched.body);
    let html = fetched
        .content_type
        .as_deref()
        .is_some_and(|t| t.contains("html"))
        || body.trim_start().get(..15).is_some_and(|s| {
            let s = s.to_lowercase();
            s.starts_with("<!doctype html") || s.starts_with("<html")
        });
    match format {
        Format::Feed | Format::Releases => feed(&fetched.body, url),
        Format::Changelog => {
            let entries = changelog(&body, url, html);
            if entries.is_empty() {
                // Maybe a feed after all.
                feed(&fetched.body, url)
                    .ok()
                    .filter(|e| !e.is_empty())
                    .ok_or_else(|| crate::t!("dev.error.no_dates").to_string())
            } else {
                Ok(entries)
            }
        }
        Format::Deprecations => {
            if html {
                return Err(crate::t!("dev.error.no_dates").to_string());
            }
            Ok(deprecations(&body, url, today))
        }
    }
}

/// The format of an address the user pasted: a feed if it reads as one,
/// a deprecation page if it has tables with shutdown dates, else a
/// changelog page if it has dates; `None`: none of them.
pub fn sniff(fetched: &Fetched, url: &str, today: NaiveDate) -> Option<Format> {
    if crate::feed::parse(&fetched.body, url).is_ok_and(|p| !p.items.is_empty()) {
        return Some(if url.ends_with("releases.atom") {
            Format::Releases
        } else {
            Format::Feed
        });
    }
    let body = String::from_utf8_lossy(&fetched.body);
    if !read(Format::Deprecations, fetched, url, today)
        .unwrap_or_default()
        .is_empty()
        && !tables(&body).is_empty()
    {
        return Some(Format::Deprecations);
    }
    read(Format::Changelog, fetched, url, today)
        .ok()
        .filter(|e| !e.is_empty())
        .map(|_| Format::Changelog)
}
