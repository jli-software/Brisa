//! A provider without network for tests and screenshots: it reads the
//! articles out of the request and invents plausible answers.
//!
//! „Sicherheit“: a product from the profile plus „aktiv ausgenutzt“/
//! „zero-day“ (or such words alone) → 🔴; a product or a security word →
//! 🟡; else ⚪. „News“: a model word in the title → ⭐, marks by keywords.
//! The title stays as it is. The reading help: „Für dich“ from the rating
//! (⚪ and news: „Kurz gesagt“ with the facts, news also „Technisch
//! erklärt“), „Kurz erklärt“ from a few known terms in the text, and as the
//! reading version the article's own text under German headings (the fake
//! cannot translate). Titles can be set to be declined or cut off (the
//! whole answer, or in the reading version), and an error can be set for
//! every request.

use std::sync::Mutex;

use serde_json::json;

use super::{AiError, Answer, Mark, Provider, Rating, Reply, Style, Task, TaskKind, Usage};
use crate::topic;

#[derive(Default)]
pub struct Fake {
    refuse: Vec<String>,
    truncate: Vec<String>,
    truncate_reading: Vec<String>,
    busy_on_reading: bool,
    error: Mutex<Option<AiError>>,
    tasks: Mutex<Vec<Task>>,
}

/// An article as the fake reads it back out of the request.
struct Seen {
    id: i64,
    title: String,
    text: String,
    category: String,
}

const URGENT: &[&str] = &[
    "aktiv ausgenutzt",
    "actively exploited",
    "zero-day",
    "0-day",
    "notfall",
    "emergency",
];
const SECURITY: &[&str] = &[
    "lücke",
    "schwachstelle",
    "vulnerab",
    "patch",
    "cve-",
    "exploit",
    "ransomware",
    "phishing",
    "malware",
    "angriff",
    "attack",
    "breach",
];
/// A news article about one of these is ⭐.
const IMPORTANT: &[&str] = &[
    "modell", "model", "gpt", "claude", "gemini", "llama", "mistral", "release",
];
/// News marks by keywords in the title (lower case).
const MARKS: &[(Mark, &[&str])] = &[
    (
        Mark::NewModel,
        &[
            "modell", "model", "gpt", "claude", "gemini", "llama", "mistral",
        ],
    ),
    (Mark::Feature, &["funktion", "feature", "update", "app"]),
    (
        Mark::Research,
        &["studie", "paper", "forschung", "research", "benchmark"],
    ),
    (Mark::Security, SECURITY),
    (
        Mark::Business,
        &[
            "milliard",
            "billion",
            "übernahme",
            "acquire",
            "finanzierung",
            "funding",
        ],
    ),
    (
        Mark::Law,
        &[
            "gesetz", "law", "regul", "gericht", "court", "klage", "lawsuit",
        ],
    ),
];
/// Words that make „Technisch erklärt“ worth writing.
const TECHNICAL: &[&str] = &[
    "parameter",
    "token",
    "kontext",
    "context",
    "benchmark",
    "architektur",
    "architecture",
    "gpu",
    "open weights",
    "modell",
    "model",
];

impl Fake {
    /// Answers everything.
    pub fn inventing() -> Self {
        Self::default()
    }

    /// Declines every request with an article whose title contains `part`.
    pub fn refuse_titles(mut self, part: &str) -> Self {
        self.refuse.push(part.to_lowercase());
        self
    }

    /// Cuts off every answer with an article whose title contains `part`.
    pub fn truncate_titles(mut self, part: &str) -> Self {
        self.truncate.push(part.to_lowercase());
        self
    }

    /// Cuts off the reading help of an article whose title contains `part`
    /// in its reading version („Für dich“ is complete).
    pub fn truncate_reading(mut self, part: &str) -> Self {
        self.truncate_reading.push(part.to_lowercase());
        self
    }

    /// Every reading help fails with „overloaded“ (529): the overview comes,
    /// the reading help stays open (screenshots of the reader meanwhile).
    pub fn busy_on_reading(mut self) -> Self {
        self.busy_on_reading = true;
        self
    }

    /// From now on every request fails with `error`.
    pub fn fail_with(&self, error: AiError) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(error);
        }
    }

    /// Every request so far.
    pub fn tasks(&self) -> Vec<Task> {
        self.tasks.lock().map(|t| t.clone()).unwrap_or_default()
    }

    fn rate(&self, title: &str, products: &[String]) -> (Rating, String) {
        let lower = title.to_lowercase();
        let product = super::net::hit(title, products);
        let urgent = URGENT.iter().any(|w| lower.contains(w));
        let security = SECURITY.iter().any(|w| lower.contains(w));
        match (product, urgent, security) {
            (Some(p), true, _) => (
                Rating::Critical,
                format!("Betrifft dich: {p}, wird aktiv ausgenutzt."),
            ),
            (None, true, _) => (
                Rating::Critical,
                "Betrifft dich: aktiv ausgenutzte Lücke, sofort prüfen.".into(),
            ),
            (Some(p), false, _) => (
                Rating::Relevant,
                format!("Betrifft dich: {p}, wichtig für deine Arbeit."),
            ),
            (None, false, true) => (
                Rating::Relevant,
                "Betrifft dich: verbreitete Sicherheitslücke, im Auge behalten.".into(),
            ),
            (None, false, false) => (
                Rating::Info,
                "Allgemeine Meldung ohne Bezug zum Profil.".into(),
            ),
        }
    }

    /// Adds an invented reading help for `a` to `out` (in schema order).
    fn help(
        &self,
        out: &mut serde_json::Value,
        a: Option<&Seen>,
        products: &[String],
        translate: bool,
        style: Style,
    ) {
        let Some(a) = a else {
            return;
        };
        if style == Style::News {
            out["facts_de"] = json!(facts_of(a));
            let lower = format!("{} {}", a.title, a.text).to_lowercase();
            out["technical_de"] = json!(if TECHNICAL.iter().any(|w| lower.contains(w)) {
                "Das Modell arbeitet mit einem grösseren Kontextfenster und wurde auf                  öffentlichen Benchmarks gemessen. Gewichte und Architektur nennt der Text                  nicht; die Zahlen stammen vom Hersteller."
            } else {
                ""
            });
            out["glossary"] = json!(glossary_of(&format!("{} {}", a.title, a.text)));
            if translate {
                out["reading_de"] = json!(reading_of(a));
            }
            return;
        }
        let (rating, _) = self.rate(&a.title, products);
        let product = super::net::hit(&a.title, products);
        let assessment = match (rating, product) {
            (Rating::Critical, Some(p)) => format!(
                "Betrifft dich direkt: Du setzt {p} ein, und die Lücke wird aktiv \
                 ausgenutzt. Heikel sind vor allem Server, die vom Internet erreichbar \
                 sind. Der Text nennt keine betroffenen Versionen; prüfe deine Systeme \
                 und spiele den Patch sofort ein."
            ),
            (Rating::Critical, None) => "Eine aktiv ausgenutzte Lücke. Der Text nennt \
                 nicht, ob Server oder Clients betroffen sind; prüfe, ob du das Produkt \
                 einsetzt."
                .into(),
            (Rating::Relevant, Some(p)) => format!(
                "Betrifft {p}, das du einsetzt, ist aber nicht dringend. Lies nach, ob \
                 deine Version betroffen ist, und plane das Update ein."
            ),
            (Rating::Relevant, None) => "Eine verbreitete Sicherheitslücke, die dein \
                 Umfeld treffen kann. Im Auge behalten."
                .into(),
            // „Kurz gesagt“: the facts, no „du“.
            (Rating::Info, _) => facts_of(a),
        };
        out["assessment_de"] = json!(assessment);
        out["glossary"] = json!(glossary_of(&format!("{} {}", a.title, a.text)));
        if translate {
            out["reading_de"] = json!(reading_of(a));
        }
    }

    fn item(&self, a: &Seen, products: &[String], style: Style) -> serde_json::Value {
        if style == Style::News {
            let lower = a.title.to_lowercase();
            let important = IMPORTANT.iter().any(|w| lower.contains(w));
            let marks: Vec<&str> = MARKS
                .iter()
                .filter(|(_, words)| words.iter().any(|w| lower.contains(w)))
                .map(|(mark, _)| mark.key())
                .take(2)
                .collect();
            let reason = if important {
                "Neues grosses Modell, wichtig für alle, die KI einsetzen."
            } else {
                "Kleinere Meldung ohne grosse Tragweite."
            };
            return json!({
                "id": a.id,
                "title_de": a.title,
                "importance": if important { "high" } else { "normal" },
                "reason_de": reason,
                "marks": marks,
                "topic": topic::topic(&a.title, &a.category).key(),
            });
        }
        let (rating, reason) = self.rate(&a.title, products);
        json!({
            "id": a.id,
            "title_de": a.title,
            "rating": rating.key(),
            "reason_de": reason,
            "topic": topic::topic(&a.title, &a.category).key(),
        })
    }
}

impl Provider for Fake {
    fn complete(&self, task: &Task) -> Result<Reply, AiError> {
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.push(task.clone());
        }
        if let Some(e) = self.error.lock().ok().and_then(|e| e.clone()) {
            return Err(e);
        }
        if self.busy_on_reading && matches!(task.kind, TaskKind::Reading | TaskKind::Full) {
            return Err(AiError::Busy {
                status: 529,
                retry_after: None,
            });
        }
        let seen = read_articles(&task.user);
        let usage = Usage {
            input_tokens: (task.user.len() / 4) as u64,
            output_tokens: 60 * seen.len().max(1) as u64,
            cache_read_tokens: (task.system.len() / 4) as u64,
            cache_write_tokens: 0,
        };
        let matches = |list: &[String]| {
            seen.iter()
                .any(|a| list.iter().any(|p| a.title.to_lowercase().contains(p)))
        };
        let products = profile_products(&task.system);
        let text = match task.kind {
            TaskKind::Ping => "OK".to_string(),
            TaskKind::Overview => json!({
                "articles": seen
                    .iter()
                    .map(|a| self.item(a, &products, task.style))
                    .collect::<Vec<_>>()
            })
            .to_string(),
            TaskKind::Reading => {
                let mut help = json!({});
                self.help(
                    &mut help,
                    seen.first(),
                    &products,
                    task.translate,
                    task.style,
                );
                help.to_string()
            }
            TaskKind::Full => {
                let mut item = seen
                    .first()
                    .map(|a| self.item(a, &products, task.style))
                    .unwrap_or_default();
                self.help(
                    &mut item,
                    seen.first(),
                    &products,
                    task.translate,
                    task.style,
                );
                item.to_string()
            }
        };
        let answer = if matches(&self.refuse) {
            Answer::Refused(Some("cyber".into()))
        } else if matches(&self.truncate) {
            let cut: String = text.chars().take(text.chars().count() / 3).collect();
            Answer::Truncated(Some(cut))
        } else if matches(&self.truncate_reading) && task.translate {
            // Cut a few characters into the reading version.
            let at = text.find("\"reading_de\"").map_or(text.len(), |i| i + 20);
            Answer::Truncated(Some(text[..text.floor_char_boundary(at)].to_string()))
        } else {
            Answer::Text(text)
        };
        Ok(Reply { usage, answer })
    }
}

/// Terms the fake explains, by a part to look for.
const TERMS: &[(&str, &str, &str)] = &[
    (
        "remote code",
        "RCE – Remote Code Execution",
        "Ein Angreifer kann über das Netz eigenen Code auf dem Gerät ausführen.",
    ),
    (
        "zero-day",
        "Zero-Day",
        "Eine Lücke, die Angreifer ausnutzen, bevor es einen Patch dafür gibt.",
    ),
    (
        "cve-",
        "CVE",
        "Die weltweit eindeutige Nummer einer bekannten Sicherheitslücke.",
    ),
    (
        "ransomware",
        "Ransomware",
        "Schadsoftware, die Daten verschlüsselt und für den Schlüssel Lösegeld verlangt.",
    ),
    (
        "phishing",
        "Phishing",
        "Gefälschte Nachrichten, die zur Eingabe von Passwörtern verleiten sollen.",
    ),
];

/// Up to three known terms in `text`.
fn glossary_of(text: &str) -> Vec<serde_json::Value> {
    let lower = text.to_lowercase();
    TERMS
        .iter()
        .filter(|(part, _, _)| lower.contains(part))
        .take(3)
        .map(|(_, term, text)| json!({ "term": term, "text": text }))
        .collect()
}

/// „Kurz gesagt“: the title and the first sentence of the text (the fake
/// cannot translate).
fn facts_of(a: &Seen) -> String {
    let text = a.text.trim();
    let first = text
        .split_inclusive(['.', '!', '?'])
        .next()
        .unwrap_or("")
        .trim();
    let first: String = first.chars().take(300).collect();
    let title = a.title.trim().trim_end_matches('.');
    if first.is_empty() {
        format!("{title}. Mehr nennt der Feed nicht.")
    } else {
        format!("{title}. {first}")
    }
}

/// The article's own text under German headings: the first paragraph,
/// then the rest.
fn reading_of(a: &Seen) -> String {
    let text = a.text.trim();
    if text.is_empty() {
        return "Der Feed liefert nur den Titel.".into();
    }
    let (first, rest) = text.split_once("\n\n").unwrap_or((text, ""));
    let mut out = format!("## Das Wichtigste\n\n{first}");
    if !rest.trim().is_empty() {
        out.push_str("\n\n## Die Einzelheiten\n\n");
        out.push_str(rest.trim());
    }
    out
}

/// The products under „Was ich einsetze:“ in the system text.
fn profile_products(system: &str) -> Vec<String> {
    let Some((_, rest)) = system.split_once("Was ich einsetze:\n") else {
        return Vec::new();
    };
    rest.lines()
        .take_while(|l| l.starts_with("- "))
        .map(|l| l[2..].trim().to_string())
        .collect()
}

/// The `<article>` blocks of a request (see `prompt.rs`).
fn read_articles(user: &str) -> Vec<Seen> {
    user.split("<article id=\"")
        .skip(1)
        .filter_map(|block| {
            let (id, rest) = block.split_once('"')?;
            let category = rest
                .split_once("category=\"")
                .and_then(|(_, r)| r.split_once('"'))
                .map(|(c, _)| c.to_string())
                .unwrap_or_default();
            let between = |open: &str, close: &str| {
                rest.split_once(open)
                    .and_then(|(_, r)| r.split_once(close))
                    .map(|(t, _)| t.to_string())
                    .unwrap_or_default()
            };
            Some(Seen {
                id: id.parse().ok()?,
                title: between("<title>", "</title>"),
                text: between("<text>", "</text>"),
                category,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::check::Grade;
    use crate::ai::prompt::{self, Input};
    use crate::settings::AiSettings;

    #[test]
    fn liest_anfrage_und_erfindet_antwort() {
        let settings = AiSettings {
            products: vec!["Exchange".into()],
            ..AiSettings::default()
        };
        let input = |id, title: &str| Input {
            id,
            title: title.into(),
            content: "Erster Satz. Zweiter Satz. Dritter Satz.".into(),
            source: "Q".into(),
            category: "Security".into(),
            same_language: false,
            style: Style::Security,
            rating: None,
        };
        let task = Task {
            kind: TaskKind::Overview,
            system: prompt::system(&settings, &["Security".into()]),
            user: prompt::overview(&[
                input(1, "Exchange: Lücke wird aktiv ausgenutzt"),
                input(2, "Neues aus der Forschung"),
            ]),
            ids: vec![1, 2],
            translate: false,
            style: Style::Security,
        };
        let fake = Fake::inventing();
        let Answer::Text(text) = fake.complete(&task).unwrap().answer else {
            panic!()
        };
        let items = crate::ai::check::overview(&text, &[1, 2], Style::Security).unwrap();
        assert_eq!(items[0].grade, Grade::Security(Rating::Critical));
        assert_eq!(items[1].grade, Grade::Security(Rating::Info));
        assert_eq!(fake.tasks().len(), 1);
        // Lesehilfe mit allen drei Teilen, gültig nach der Prüfung.
        let mut article = input(3, "Exchange: Zero-Day wird aktiv ausgenutzt");
        article.content = "Erster Absatz.\n\nZweiter Absatz zu CVE-2026-1.".into();
        let task = Task {
            kind: TaskKind::Reading,
            system: prompt::system(&settings, &["Security".into()]),
            user: prompt::reading(&article, false),
            ids: vec![3],
            translate: true,
            style: Style::Security,
        };
        let Answer::Text(text) = fake.complete(&task).unwrap().answer else {
            panic!()
        };
        let help = crate::ai::check::reading(&text, true, Style::Security).unwrap();
        assert!(help.assessment.contains("Exchange"));
        assert_eq!(help.glossary.len(), 2);
        assert_eq!(
            help.reading.as_deref(),
            Some(
                "## Das Wichtigste\n\nErster Absatz.\n\n## Die Einzelheiten\n\nZweiter Absatz zu CVE-2026-1."
            )
        );
    }

    #[test]
    fn news_und_kurz_gesagt() {
        let settings = AiSettings::default();
        let system = prompt::system(&settings, &["KI".into()]);
        let input = |id, title: &str, style| Input {
            id,
            title: title.into(),
            content: "Das Modell hat ein Kontextfenster von 1 Mio. Tokens. Mehr folgt.".into(),
            source: "Q".into(),
            category: "KI".into(),
            same_language: false,
            style,
            rating: None,
        };
        let fake = Fake::inventing();
        let news = [
            input(1, "Neues Modell: GPT-9 ist da", Style::News),
            input(2, "Gericht stoppt Klage gegen Startup", Style::News),
        ];
        let task = Task {
            kind: TaskKind::Overview,
            system: system.clone(),
            user: prompt::overview(&news),
            ids: vec![1, 2],
            translate: false,
            style: Style::News,
        };
        let Answer::Text(text) = fake.complete(&task).unwrap().answer else {
            panic!()
        };
        let items = crate::ai::check::overview(&text, &[1, 2], Style::News).unwrap();
        assert_eq!(
            items[0].grade,
            Grade::News {
                important: true,
                marks: vec![Mark::NewModel]
            }
        );
        assert_eq!(
            items[1].grade,
            Grade::News {
                important: false,
                marks: vec![Mark::Law]
            }
        );
        assert!(!items[0].reason.contains("dich"));
        // Lesehilfe als News: Kurz gesagt und Technisch erklärt.
        let task = Task {
            kind: TaskKind::Full,
            system: system.clone(),
            user: prompt::reading(&news[0], true),
            ids: vec![1],
            translate: true,
            style: Style::News,
        };
        let Answer::Text(text) = fake.complete(&task).unwrap().answer else {
            panic!()
        };
        let (_, help) = crate::ai::check::full(&text, 1, true, Style::News).unwrap();
        assert!(
            help.assessment
                .starts_with("Neues Modell: GPT-9 ist da. Das Modell")
        );
        assert!(help.technical.is_some());
        // ⚪ Sicherheit: Kurz gesagt, ohne „du“.
        let mut info = input(3, "Neues aus der Forschung", Style::Security);
        info.rating = Some(Rating::Info);
        let task = Task {
            kind: TaskKind::Reading,
            system,
            user: prompt::reading(&info, false),
            ids: vec![3],
            translate: false,
            style: Style::Security,
        };
        let Answer::Text(text) = fake.complete(&task).unwrap().answer else {
            panic!()
        };
        let help = crate::ai::check::reading(&text, false, Style::Security).unwrap();
        assert!(!help.assessment.contains("dich"), "{}", help.assessment);
        assert!(help.assessment.starts_with("Neues aus der Forschung."));
    }
}
