//! Checks an answer of the AI before it reaches the database.
//!
//! The schema already fixes the shape; this checks what a schema cannot:
//! only ids that were asked for, each once, nothing empty, sensible
//! lengths. Whatever fails is dropped – the article stays open. The reading
//! version is untrusted text for the reader: no HTML, only the marks the
//! reader knows (`## `, `• `, `> `, empty line), Swiss spelling.
//!
//! Each answer is checked for the style it was asked in: „Sicherheit“
//! needs a rating, „News“ an importance and at most two known marks.
//! Since stage 20 the overview names the article's category (one of the
//! user's): its style decides which grade counts. An unknown category
//! falls back to the source's (the style the article was asked in).

use serde::Deserialize;

use super::{Mark, Rating, Style};
use crate::topic::Topic;

/// Longest title Brisa keeps.
pub const MAX_TITLE_CHARS: usize = 300;
/// Longest short title for a tile (the prompt asks for at most 8 words).
pub const MAX_SHORT_CHARS: usize = 120;
/// Words of a short title at most; longer ones are not used.
pub const MAX_SHORT_WORDS: usize = 12;
/// Longest reason (one sentence).
pub const MAX_REASON_CHARS: usize = 400;
/// Longest gist for a card (the prompt asks for at most 40 words).
pub const MAX_GIST_CHARS: usize = 400;
/// Longest „Für dich“ / „Kurz gesagt“ (at most 170 words with
/// `Depth::Long`, with room).
pub const MAX_ASSESSMENT_CHARS: usize = 1_600;
/// Longest „Technisch erklärt“ (the same).
pub const MAX_TECHNICAL_CHARS: usize = 1_600;
/// Terms in „Kurz erklärt“ at most; more are dropped.
pub const MAX_TERMS: usize = 5;
/// Longest term („RCE – Remote Code Execution“).
pub const MAX_TERM_CHARS: usize = 80;
/// Longest explanation of a term (one sentence).
pub const MAX_TERM_TEXT_CHARS: usize = 300;
/// Longest reading version (15 000 characters in, German is longer).
pub const MAX_READING_CHARS: usize = 30_000;

/// One checked overview entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    pub id: i64,
    pub title: String,
    /// The short title for tiles and „Leicht“ (stage 18); `None` if missing
    /// or too long – the interface shortens the title then.
    pub short: Option<String>,
    /// The category the AI put it in (stage 20), as the user named it;
    /// `None`: none or an unknown one – the source's category counts.
    pub category: Option<String>,
    /// How much it matters for a well-informed IT administrator with this
    /// profile: 1 (small), 2, 3 (must know today); `None` if missing.
    pub significance: Option<u8>,
    /// How the article was graded – depends on the style of its category.
    pub grade: Grade,
    pub reason: String,
    pub topic: Topic,
    /// One sentence for the cards (since stage 9); `None` if missing or
    /// unusable – the card shows the start of the text then.
    pub gist: Option<String>,
    /// Security: the text says the vulnerability is actively exploited.
    /// Always `false` for news.
    pub exploited: bool,
}

/// The grade of an article, by style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grade {
    /// „Sicherheit“: 🔴 / 🟡 / ⚪ against the profile.
    Security(Rating),
    /// „News“: important in itself or not, and up to two marks.
    News { important: bool, marks: Vec<Mark> },
}

impl Grade {
    /// The style this grade belongs to.
    pub fn style(&self) -> Style {
        match self {
            Grade::Security(_) => Style::Security,
            Grade::News { .. } => Style::News,
        }
    }
}

/// A term of „Kurz erklärt“.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Term {
    pub term: String,
    pub text: String,
}

/// A checked reading help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// „Für dich“ (🔴/🟡) or „Kurz gesagt“ (⚪ and news): the facts.
    pub assessment: String,
    /// „Kurz erklärt“, at most [`MAX_TERMS`].
    pub glossary: Vec<Term>,
    /// The reading version; `None` for sources in the target language, when
    /// the AI left it empty, cut it off or wrote something unusable – then
    /// the reader shows the original.
    pub reading: Option<String>,
    /// „Technisch erklärt“, only for news; `None` when the AI left it
    /// empty (nothing technical to say) or it is unusable.
    pub technical: Option<String>,
}

#[derive(Deserialize)]
struct RawItem {
    id: i64,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    significance: Option<i64>,
    title_de: String,
    #[serde(default)]
    short_de: Option<String>,
    #[serde(default)]
    rating: Option<String>,
    #[serde(default)]
    importance: Option<String>,
    #[serde(default)]
    marks: Vec<String>,
    reason_de: String,
    topic: String,
    #[serde(default)]
    gist_de: Option<String>,
    #[serde(default)]
    exploited: Option<bool>,
    #[serde(flatten)]
    help: RawHelp,
}

#[derive(Deserialize)]
struct RawOverview {
    articles: Vec<RawItem>,
}

#[derive(Deserialize, Default)]
struct RawHelp {
    #[serde(default)]
    assessment_de: Option<String>,
    #[serde(default)]
    facts_de: Option<String>,
    #[serde(default)]
    technical_de: Option<String>,
    #[serde(default)]
    glossary: Vec<Term>,
    #[serde(default)]
    reading_de: Option<String>,
}

/// The user's categories with their style: what the AI may choose from.
pub type Choices = [(String, Style)];

/// The checked entries of an overview answer for `asked` ids, asked in
/// `style` (the style of their sources' category), with the categories
/// in `choices`. `Err` if the answer is not the JSON of the schema at all.
pub fn overview(
    text: &str,
    asked: &[i64],
    style: Style,
    choices: &Choices,
) -> Result<Vec<Overview>, String> {
    let raw: RawOverview =
        serde_json::from_str(text).map_err(|_| crate::t!("ai_check.not_json").to_string())?;
    let mut out: Vec<Overview> = Vec::new();
    for item in raw.articles {
        if !asked.contains(&item.id) || out.iter().any(|o| o.id == item.id) {
            continue;
        }
        if let Some(entry) = entry(&item, style, choices) {
            out.push(entry);
        }
    }
    Ok(out)
}

/// The checked answer of a reading help. `translate`: a reading version was
/// asked for (otherwise one in the answer is ignored).
pub fn reading(text: &str, translate: bool, style: Style) -> Result<Reading, String> {
    let raw: RawHelp =
        serde_json::from_str(text).map_err(|_| crate::t!("ai_check.not_json").to_string())?;
    help(&raw, translate, style)
}

/// The checked answer of a full request (overview + reading help of one
/// article). The reading help is checked in `style` (asked for); the
/// overview may name a category of another style – then its grade is of
/// that style and the reading help does not fit (the caller asks again).
pub fn full(
    text: &str,
    id: i64,
    translate: bool,
    style: Style,
    choices: &Choices,
) -> Result<(Overview, Reading), String> {
    let raw: RawItem =
        serde_json::from_str(text).map_err(|_| crate::t!("ai_check.not_json").to_string())?;
    full_item(&raw, id, translate, style, choices)
}

/// What can be saved of an answer cut off at `max_tokens`: everything in
/// front of the reading version (the last field of the schema), without
/// the reading version. `id`: a full request for this article, else a
/// reading help. `None` if the cut came earlier.
pub fn salvage(
    partial: &str,
    id: Option<i64>,
    style: Style,
    choices: &Choices,
) -> Option<(Option<Overview>, Reading)> {
    let at = partial.rfind("\"reading_de\"")?;
    let head = partial[..at].trim_end().strip_suffix(',')?;
    let closed = format!("{head}}}");
    match id {
        Some(id) => {
            let raw: RawItem = serde_json::from_str(&closed).ok()?;
            full_item(&raw, id, false, style, choices)
                .ok()
                .map(|(overview, help)| (Some(overview), help))
        }
        None => reading(&closed, false, style).ok().map(|help| (None, help)),
    }
}

fn full_item(
    raw: &RawItem,
    id: i64,
    translate: bool,
    style: Style,
    choices: &Choices,
) -> Result<(Overview, Reading), String> {
    if raw.id != id {
        return Err(crate::t!("ai_check.other_article").into());
    }
    let overview = entry(raw, style, choices).ok_or(crate::t!("ai_check.overview_incomplete"))?;
    Ok((overview, help(&raw.help, translate, style)?))
}

/// „Für dich“ / „Kurz gesagt“ must be there; „Technisch erklärt“, „Kurz
/// erklärt“ and the reading version are kept as far as they are usable.
fn help(raw: &RawHelp, translate: bool, style: Style) -> Result<Reading, String> {
    let (assessment, technical) = match style {
        Style::Security => (raw.assessment_de.as_deref(), None),
        Style::News => (raw.facts_de.as_deref(), raw.technical_de.as_deref()),
    };
    let assessment = assessment
        .and_then(|s| line(s, MAX_ASSESSMENT_CHARS, false))
        .ok_or(crate::t!("ai_check.assessment_bad"))?;
    let technical = technical.and_then(|s| line(s, MAX_TECHNICAL_CHARS, false));
    let glossary = raw
        .glossary
        .iter()
        .filter_map(|t| {
            Some(Term {
                term: line(&t.term, MAX_TERM_CHARS, false)?,
                text: line(&t.text, MAX_TERM_TEXT_CHARS, false)?,
            })
        })
        .take(MAX_TERMS)
        .collect();
    let reading = raw
        .reading_de
        .as_deref()
        .filter(|_| translate)
        .and_then(reading_text);
    Ok(Reading {
        assessment,
        glossary,
        reading,
        technical,
    })
}

/// What a line of the reading version is, for its spacing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Heading,
    Quote,
    Text,
}

/// The reading version as the reader shows it (`html::blocks`), or `None`
/// if it is empty, too long or holds HTML. Markdown the AI might still
/// write is turned into the reader's marks: `#`-headings into `## `, `-`
/// and `*` items into `• `, `**` dropped. Headings and quotes stand apart
/// from the text around them (an empty line before and after).
pub fn reading_text(text: &str) -> Option<String> {
    if has_html(text) {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<Kind> = None;
    let mut gap = false;
    for raw in text.replace("\r\n", "\n").split('\n') {
        let cleaned: String = raw
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .replace("**", "");
        let words = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            gap = true;
            continue;
        }
        let (mark, line) = if let Some(rest) = heading(&words) {
            (Kind::Heading, format!("## {rest}"))
        } else if let Some(rest) = words.strip_prefix('>') {
            (Kind::Quote, format!("> {}", rest.trim_start()))
        } else if let Some(rest) = ["• ", "•", "- ", "* ", "– "]
            .iter()
            .find_map(|p| words.strip_prefix(p))
        {
            (Kind::Text, format!("• {}", rest.trim_start()))
        } else {
            (Kind::Text, words)
        };
        if let Some(prev) = last {
            let apart = mark == Kind::Heading || prev == Kind::Heading || mark != prev;
            if gap || apart {
                out.push(String::new());
            }
        }
        out.push(line);
        last = Some(mark);
        gap = false;
    }
    let text = out.join("\n").replace('ß', "ss");
    (!text.is_empty() && text.chars().count() <= MAX_READING_CHARS).then_some(text)
}

/// `# Titel`, `## Titel`, `### Titel` → `Titel`.
fn heading(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches('#');
    let hashes = line.len() - rest.len();
    (hashes > 0 && hashes <= 4 && rest.starts_with(' '))
        .then(|| rest.trim())
        .filter(|r| !r.is_empty())
}

/// A tag like `<p>`, `</a>`, `<!-- … -->`: `<`, a letter, `/` or `!`, and
/// a `>` on the same line before the next `<`. The reader never shows HTML;
/// a comparison like `a<b` is no tag.
fn has_html(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().any(|(i, &b)| {
        b == b'<'
            && bytes
                .get(i + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'/' || *c == b'!')
            && bytes[i + 1..]
                .iter()
                .take_while(|c| !matches!(c, b'<' | b'\n'))
                .any(|c| *c == b'>')
    })
}

/// The category the AI named, as the user wrote it (case does not
/// matter), with its style; `None` if it is none of `choices`.
pub fn category<'a>(named: Option<&str>, choices: &'a Choices) -> Option<&'a (String, Style)> {
    let named = named?.trim();
    choices.iter().find(|(name, _)| name == named).or_else(|| {
        choices
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(named))
    })
}

fn entry(item: &RawItem, fallback: Style, choices: &Choices) -> Option<Overview> {
    let chosen = category(item.category.as_deref(), choices);
    let style = chosen.map_or(fallback, |(_, style)| *style);
    let grade = match style {
        Style::Security => Grade::Security(Rating::from_key(item.rating.as_deref()?.trim())?),
        Style::News => Grade::News {
            important: match item.importance.as_deref()?.trim() {
                "high" => true,
                "normal" => false,
                _ => return None,
            },
            // Only known marks, each once, at most two.
            marks: Mark::parse(item.marks.iter().map(|m| m.trim())),
        },
    };
    Some(Overview {
        id: item.id,
        category: chosen.map(|(name, _)| name.clone()),
        significance: item
            .significance
            .filter(|s| (1..=3).contains(s))
            .map(|s| s as u8),
        title: line(&item.title_de, MAX_TITLE_CHARS, false)?,
        short: item.short_de.as_deref().and_then(short_line),
        grade,
        reason: line(&item.reason_de, MAX_REASON_CHARS, false)?,
        topic: Topic::ALL
            .iter()
            .copied()
            .find(|t| t.key() == item.topic.trim())?,
        gist: item
            .gist_de
            .as_deref()
            .and_then(|g| line(g, MAX_GIST_CHARS, false)),
        exploited: style == Style::Security && item.exploited == Some(true),
    })
}

/// The summary as the lead of the reader (stage 19): without a heading
/// the AI sometimes writes in front („Kurz gesagt:“, „Für dich:“, „In
/// short:“), the first letter upper case again.
pub fn lede(text: &str) -> String {
    const HEADS: [&str; 6] = [
        "kurz gesagt",
        "für dich",
        "fuer dich",
        "in short",
        "for you",
        "tl;dr",
    ];
    let mut rest = text.trim();
    loop {
        let lower = rest.to_lowercase();
        let Some(head) = HEADS.iter().find(|h| lower.starts_with(*h)) else {
            break;
        };
        // Same length in bytes: the heads are ASCII or keep their length
        // in lower case („Für“ / „für“).
        let after = rest[head.len()..].trim_start();
        match after.strip_prefix([':', '–', '-']) {
            Some(a) => rest = a.trim_start(),
            None => break,
        }
    }
    let mut chars = rest.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A short title: one line, at most [`MAX_SHORT_WORDS`] words.
pub fn short_line(text: &str) -> Option<String> {
    line(text, MAX_SHORT_CHARS, false).filter(|s| s.split_whitespace().count() <= MAX_SHORT_WORDS)
}

/// Text without control characters and doubled spaces; `None` if it is
/// empty or longer than `max` characters. `paragraphs` keeps line breaks.
fn line(text: &str, max: usize, paragraphs: bool) -> Option<String> {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c == '\n' && paragraphs {
                '\n'
            } else if c.is_control() || c.is_whitespace() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned
        .split('\n')
        .map(|l| {
            l.split(' ')
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    // German interface in Swiss spelling.
    let cleaned = cleaned.replace('ß', "ss");
    (!cleaned.is_empty() && cleaned.chars().count() <= max).then_some(cleaned)
}

#[cfg(test)]
mod tests {

    #[test]
    fn vorspann_ohne_kurz_gesagt() {
        assert_eq!(
            lede("Kurz gesagt: der Stardock Start11 Download passt an."),
            "Der Stardock Start11 Download passt an."
        );
        assert_eq!(lede("FÜR DICH – Patch einspielen."), "Patch einspielen.");
        assert_eq!(lede("Kurz gesagt: Kurz gesagt: doppelt."), "Doppelt.");
        assert_eq!(lede("In short: update now."), "Update now.");
        assert_eq!(lede("Kurz gesagt ist das gut."), "Kurz gesagt ist das gut.");
        assert_eq!(lede("  Nichts davor. "), "Nichts davor.");
        assert_eq!(lede(""), "");
    }

    use super::*;
    use crate::ai::Answer;
    use crate::ai::claude::parse_response;

    fn text_of(name: &str) -> String {
        let body = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../testdaten/ki")
                .join(name),
        )
        .unwrap();
        match parse_response(200, None, &body).unwrap().answer {
            Answer::Text(t) => t,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn gute_antwort() {
        let items = overview(&text_of("ok.json"), &[1, 2], Style::Security, &[]).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].grade, Grade::Security(Rating::Critical));
        assert_eq!(items[0].topic, Topic::Vulnerability);
        assert!(items[0].reason.starts_with("Betrifft dich:"));
        assert_eq!(items[1].grade, Grade::Security(Rating::Info));
        // Als News gefragt, als Sicherheit beantwortet: nichts gilt.
        assert!(
            overview(&text_of("ok.json"), &[1, 2], Style::News, &[])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn fremde_doppelte_und_leere_fliegen_raus() {
        let items = overview(&text_of("fremde-id.json"), &[1, 2], Style::Security, &[]).unwrap();
        // 99 nicht gefragt, 1 doppelt (erster gilt), 2 mit leerem Titel.
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 1);
        assert_eq!(items[0].title, "Exchange: Lücke wird aktiv ausgenutzt");
        // Nur Artikel 2 gefragt: nichts Brauchbares.
        assert!(
            overview(&text_of("fremde-id.json"), &[2], Style::Security, &[])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn kaputtes_json_ist_ein_fehler() {
        assert!(overview(&text_of("kaputt.json"), &[1, 2], Style::Security, &[]).is_err());
        assert!(reading("{\"assessment_de\":1}", true, Style::Security).is_err());
        assert!(full("[]", 1, true, Style::News, &[]).is_err());
    }

    #[test]
    fn laengen_und_werte() {
        let long = "x".repeat(MAX_TITLE_CHARS + 1);
        let json = format!(
            r#"{{"articles":[
              {{"id":1,"title_de":"{long}","rating":"info","reason_de":"r","topic":"ai"}},
              {{"id":2,"title_de":"t","rating":"urgent","reason_de":"r","topic":"ai"}},
              {{"id":3,"title_de":"t","rating":"info","reason_de":"r","topic":"weather"}},
              {{"id":4,"title_de":"  Grosse\n  Strasse ","rating":"relevant","reason_de":"Gross","topic":"news"}}
            ]}}"#
        );
        let items = overview(&json, &[1, 2, 3, 4], Style::Security, &[]).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Grosse Strasse");
        assert_eq!(items[0].reason, "Gross");
    }

    #[test]
    fn kurztitel_wird_geprueft() {
        let long = "ein ".repeat(MAX_SHORT_WORDS + 1);
        let json = format!(
            r#"{{"articles":[
              {{"id":1,"title_de":"t","short_de":"  OpenAI zeigt\n GPT-6.3 Astra ","rating":"info","reason_de":"r","topic":"ai"}},
              {{"id":2,"title_de":"t","short_de":"{long}","rating":"info","reason_de":"r","topic":"ai"}},
              {{"id":3,"title_de":"t","short_de":"","rating":"info","reason_de":"r","topic":"ai"}},
              {{"id":4,"title_de":"t","rating":"info","reason_de":"r","topic":"ai"}}
            ]}}"#
        );
        let items = overview(&json, &[1, 2, 3, 4], Style::Security, &[]).unwrap();
        assert_eq!(items.len(), 4, "ohne Kurztitel bleibt der Eintrag gültig");
        assert_eq!(
            items[0].short.as_deref(),
            Some("OpenAI zeigt GPT-6.3 Astra")
        );
        assert!(items[1..].iter().all(|i| i.short.is_none()));
    }

    #[test]
    fn lesehilfe_mit_denkblock_vorne() {
        let help = reading(&text_of("lesehilfe.json"), true, Style::Security).unwrap();
        assert!(help.assessment.starts_with("Betrifft dich direkt"));
        assert_eq!(help.glossary.len(), 2);
        assert_eq!(help.glossary[0].term, "RCE – Remote Code Execution");
        let text = help.reading.unwrap();
        assert!(text.starts_with("## Was passiert ist\n\n"), "{text}");
        assert!(text.contains("\n\n• CVE-2026-1234"));
        // Deutsche Quelle: eine Lesefassung in der Antwort zählt nicht.
        let help = reading(&text_of("lesehilfe.json"), false, Style::Security).unwrap();
        assert_eq!(help.reading, None);
    }

    #[test]
    fn lesehilfe_pruefung() {
        let json = |assessment: &str, terms: &str, reading_de: &str| {
            serde_json::json!({
                "assessment_de": assessment,
                "glossary": serde_json::from_str::<serde_json::Value>(terms).unwrap(),
                "reading_de": reading_de,
            })
            .to_string()
        };
        // Leere oder zu lange Einschätzung: unbrauchbar.
        assert!(reading(&json("  ", "[]", "Text"), true, Style::Security).is_err());
        let long = "Wort ".repeat(MAX_ASSESSMENT_CHARS / 4);
        assert!(reading(&json(&long, "[]", "Text"), true, Style::Security).is_err());
        // Zu viele Begriffe: die ersten fünf; leere und zu lange fliegen raus.
        let terms = r#"[{"term":"A","text":"a"},{"term":"","text":"leer"},
            {"term":"B","text":"b"},{"term":"C","text":"c"},{"term":"D","text":"d"},
            {"term":"E","text":"e"},{"term":"F","text":"f"}]"#;
        let help = reading(&json("Für dich.", terms, ""), true, Style::Security).unwrap();
        let names: Vec<&str> = help.glossary.iter().map(|t| t.term.as_str()).collect();
        assert_eq!(names, ["A", "B", "C", "D", "E"]);
        let too_long = format!(r#"[{{"term":"X","text":"{}"}}]"#, "x".repeat(301));
        assert!(
            reading(&json("Für dich.", &too_long, ""), true, Style::Security)
                .unwrap()
                .glossary
                .is_empty()
        );
        // Leere Lesefassung (Artikel schon deutsch): keine.
        assert_eq!(
            reading(&json("Für dich.", "[]", " \n "), true, Style::Security)
                .unwrap()
                .reading,
            None
        );
        // HTML: Lesefassung verworfen, „Für dich“ bleibt.
        let help = reading(
            &json("Grosse Strasse.", "[]", "<p>Text</p>"),
            true,
            Style::Security,
        )
        .unwrap();
        assert_eq!(help.reading, None);
        assert_eq!(help.assessment, "Grosse Strasse.");
        // Zu lang: verworfen.
        let huge = "x".repeat(MAX_READING_CHARS + 1);
        assert_eq!(
            reading(&json("F.", "[]", &huge), true, Style::Security)
                .unwrap()
                .reading,
            None
        );
        // Schweizer Schreibweise überall.
        let help = reading(
            &json("Gruss.", r#"[{"term":"Maß","text":"groß"}]"#, "Straße"),
            true,
            Style::Security,
        )
        .unwrap();
        assert_eq!(help.assessment, "Gruss.");
        assert_eq!(help.glossary[0].term, "Mass");
        assert_eq!(help.glossary[0].text, "gross");
        assert_eq!(help.reading.as_deref(), Some("Strasse"));
    }

    #[test]
    fn lesefassung_nur_bekannte_markierungen() {
        let text = reading_text(
            "# Titel\nErster **Absatz** mit  Leerraum.\n\n\n\n### Mehr\n- eins\n* zwei\n•drei\n>Zitat\n> weiter\nDanach.",
        )
        .unwrap();
        assert_eq!(
            text,
            "## Titel\n\nErster Absatz mit Leerraum.\n\n## Mehr\n\n• eins\n• zwei\n• drei\n\n> Zitat\n> weiter\n\nDanach."
        );
        // So, wie der Lesebereich es zerlegt.
        let blocks = crate::html::blocks(&text);
        assert_eq!(blocks.len(), 6, "{blocks:?}");
        assert!(matches!(&blocks[0], crate::html::Block::Heading(h) if h == "Titel"));
        assert!(matches!(&blocks[3], crate::html::Block::List(items) if items.len() == 3));
        assert!(matches!(&blocks[4], crate::html::Block::Quote(lines) if lines.len() == 2));
        // Vergleiche mit < bleiben, Tags nicht.
        assert!(reading_text("Versionen < 2.0 und a<b").is_some());
        for html in [
            "<script>x</script>",
            "Text </div>",
            "<!-- x -->",
            "<a href=x>",
        ] {
            assert_eq!(reading_text(html), None, "{html}");
        }
        assert_eq!(reading_text("#Kein Titel").as_deref(), Some("#Kein Titel"));
    }

    #[test]
    fn ganze_anfrage_und_abgeschnittene() {
        let one = r#"{"id":5,"title_de":"T","rating":"relevant","reason_de":"Betrifft dich: Intune.","topic":"microsoft","assessment_de":"Für dich.","glossary":[],"reading_de":"Satz eins.\n\nSatz zwei."}"#;
        let (o, help) = full(one, 5, true, Style::Security, &[]).unwrap();
        assert_eq!(o.grade, Grade::Security(Rating::Relevant));
        assert_eq!(help.assessment, "Für dich.");
        assert_eq!(help.reading.as_deref(), Some("Satz eins.\n\nSatz zwei."));
        assert!(
            full(one, 6, true, Style::Security, &[]).is_err(),
            "andere id"
        );
        let (_, help) = full(one, 5, false, Style::Security, &[]).unwrap();
        assert_eq!(help.reading, None, "deutsche Quelle");
        // Abgeschnitten in der Lesefassung: Überblick und „Für dich“ bleiben.
        let cut = &one[..one.find("Satz zwei").unwrap()];
        assert!(full(cut, 5, true, Style::Security, &[]).is_err());
        let (o, help) = salvage(cut, Some(5), Style::Security, &[]).unwrap();
        assert_eq!(o.unwrap().id, 5);
        assert_eq!(help.assessment, "Für dich.");
        assert_eq!(help.reading, None);
        assert!(
            salvage(cut, Some(6), Style::Security, &[]).is_none(),
            "andere id"
        );
        // Nur Lesehilfe, mit Leerraum.
        let cut =
            "{\"assessment_de\": \"Für dich.\",\n  \"glossary\": [],\n  \"reading_de\": \"## Was";
        let (o, help) = salvage(cut, None, Style::Security, &[]).unwrap();
        assert!(o.is_none());
        assert_eq!(help.assessment, "Für dich.");
        // Früher abgeschnitten: nichts zu retten.
        assert!(salvage("{\"assessment_de\": \"Für", None, Style::Security, &[]).is_none());
        assert!(
            salvage(
                "{\"articles\":[{\"id\":1,\"title_de\":\"Exch",
                None,
                Style::Security,
                &[]
            )
            .is_none()
        );
    }

    /// Stage 20: the category decides which grade counts; unknown → the
    /// style asked in (the source's); significance only 1–3.
    #[test]
    fn kategorie_bestimmt_die_art() {
        let choices = [
            ("Security".to_string(), Style::Security),
            ("Software".to_string(), Style::News),
        ];
        let item = |id: i64, category: &str, significance: i64| {
            format!(
                r#"{{"id":{id},"category":"{category}","title_de":"T","short_de":"K",
                "rating":"relevant","exploited":true,"importance":"high",
                "marks":["feature","kaputt"],"reason_de":"r","gist_de":"g",
                "significance":{significance},"topic":"news"}}"#
            )
        };
        let json = format!(
            r#"{{"articles":[{},{},{},{}]}}"#,
            item(1, "Software", 1),
            item(2, "Security", 3),
            item(3, "Gibt es nicht", 7),
            item(4, " software ", 2)
        );
        let items = overview(&json, &[1, 2, 3, 4], Style::Security, &choices).unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].category.as_deref(), Some("Software"));
        assert_eq!(
            items[0].grade,
            Grade::News {
                important: true,
                marks: vec![Mark::Feature]
            }
        );
        assert!(!items[0].exploited, "News: nie ausgenutzt");
        assert_eq!(items[0].significance, Some(1));
        assert_eq!(items[1].category.as_deref(), Some("Security"));
        assert_eq!(items[1].grade, Grade::Security(Rating::Relevant));
        assert!(items[1].exploited);
        assert_eq!(items[1].significance, Some(3));
        // Unbekannt: Rückfall auf die Art der Quelle, keine Kategorie.
        assert_eq!(items[2].category, None);
        assert_eq!(items[2].grade, Grade::Security(Rating::Relevant));
        assert_eq!(items[2].significance, None, "nur 1–3");
        // Gross/klein und Leerzeichen: der Name, wie der Nutzer ihn schrieb.
        assert_eq!(items[3].category.as_deref(), Some("Software"));
        // Alte Antwort ohne Kategorie: wie bisher.
        let old = overview(&text_of("ok.json"), &[1, 2], Style::Security, &choices).unwrap();
        assert_eq!(old.len(), 2);
        assert!(
            old.iter()
                .all(|o| o.category.is_none() && o.significance.is_none())
        );
    }

    #[test]
    fn news_mit_wichtigkeit_und_markierungen() {
        let json = r#"{"articles":[
          {"id":1,"title_de":"Neues Modell","importance":"high","reason_de":"Neues Frontier-Modell.","marks":["new_model","new_model","ticker","research","law"],"topic":"ai"},
          {"id":2,"title_de":"Studie","importance":"normal","reason_de":"Kleine Studie.","marks":[],"topic":"ai"},
          {"id":3,"title_de":"Ohne Wichtigkeit","reason_de":"r","marks":[],"topic":"ai"},
          {"id":4,"title_de":"Falsch","importance":"urgent","reason_de":"r","marks":[],"topic":"ai"},
          {"id":5,"title_de":"Als Sicherheit","rating":"critical","reason_de":"r","topic":"ai"}
        ]}"#;
        let items = overview(json, &[1, 2, 3, 4, 5], Style::News, &[]).unwrap();
        assert_eq!(items.len(), 2);
        // Unbekannte und doppelte fallen weg, höchstens zwei.
        assert_eq!(
            items[0].grade,
            Grade::News {
                important: true,
                marks: vec![Mark::NewModel, Mark::Research]
            }
        );
        assert_eq!(items[0].grade.style(), Style::News);
        assert_eq!(
            items[1].grade,
            Grade::News {
                important: false,
                marks: Vec::new()
            }
        );
        // Als Sicherheit gefragt: Wichtigkeit zählt nicht, Einstufung fehlt.
        let items = overview(json, &[1, 2, 3, 4, 5], Style::Security, &[]).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 5);
    }

    #[test]
    fn news_lesehilfe_kurz_gesagt_und_technisch() {
        let json = |facts: &str, technical: &str| {
            serde_json::json!({
                "facts_de": facts,
                "technical_de": technical,
                "glossary": [{"term": "MoE – Mixture of Experts", "text": "Nur ein Teil rechnet."}],
                "reading_de": "## Neu\n\nText.",
            })
            .to_string()
        };
        let help = reading(
            &json("Modell X ist da.", "Es nutzt MoE."),
            true,
            Style::News,
        )
        .unwrap();
        assert_eq!(help.assessment, "Modell X ist da.");
        assert_eq!(help.technical.as_deref(), Some("Es nutzt MoE."));
        assert_eq!(help.glossary.len(), 1);
        assert!(help.reading.is_some());
        // Nichts Technisches: leer erlaubt.
        let help = reading(&json("Modell X ist da.", " "), false, Style::News).unwrap();
        assert_eq!(help.technical, None);
        assert_eq!(help.reading, None);
        // Zu lang: „Technisch erklärt“ fällt weg, der Rest bleibt.
        let long = "Wort ".repeat(MAX_TECHNICAL_CHARS / 4);
        let help = reading(&json("Fakten.", &long), true, Style::News).unwrap();
        assert_eq!(help.technical, None);
        // Ohne „Kurz gesagt“ unbrauchbar.
        assert!(reading(&json("", "Technik."), true, Style::News).is_err());
        // Sicherheit kennt kein „Technisch erklärt“.
        let both =
            r#"{"assessment_de":"Für dich.","technical_de":"T.","glossary":[],"reading_de":""}"#;
        let help = reading(both, true, Style::Security).unwrap();
        assert_eq!(help.technical, None);
        assert!(reading(both, true, Style::News).is_err(), "facts_de fehlt");
        // Ganze Anfrage als News, abgeschnitten in der Lesefassung.
        let one = r#"{"id":7,"title_de":"T","importance":"high","reason_de":"Neu.","marks":["feature"],"topic":"ai","facts_de":"Fakten.","technical_de":"Technik.","glossary":[],"reading_de":"Satz eins. Satz"}"#;
        let (o, help) = full(one, 7, true, Style::News, &[]).unwrap();
        assert_eq!(
            o.grade,
            Grade::News {
                important: true,
                marks: vec![Mark::Feature]
            }
        );
        assert_eq!(help.technical.as_deref(), Some("Technik."));
        let cut = &one[..one.find("Satz eins. Satz").unwrap() + 5];
        let (o, help) = salvage(cut, Some(7), Style::News, &[]).unwrap();
        assert!(o.is_some());
        assert_eq!(help.assessment, "Fakten.");
        assert_eq!(help.technical.as_deref(), Some("Technik."));
        assert_eq!(help.reading, None);
    }
}
