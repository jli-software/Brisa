//! Recognizing things in a feed entry without AI: an actively exploited
//! vulnerability, a revision of an older advisory and an entry that is
//! only a title.
//!
//! Both are pure functions over text, tested here; the AI may add its own
//! verdict on top (`exploited` in the security overview), never take one
//! away.

use std::sync::OnceLock;

use regex::Regex;

/// How much of the text counts for „aktiv ausgenutzt“: the title and the
/// start. Deeper in, the words often belong to a side note (plan, „Stand
/// Etappe 9“: 25 hits in 7 days with 1000 characters, 27 with 3000 – the
/// extra two were wrong).
pub const EXPLOITED_CHARS: usize = 1_000;

/// The text says a vulnerability is already being exploited: „actively
/// exploited“, „exploited in attacks“, „zero-day“, „Known Exploited“,
/// „aktiv ausgenutzt“ … „attack“ or „Angriff“ alone do not count (too
/// broad: every article about attacks would hit).
pub fn exploited(title: &str, content: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:actively\s+exploited|exploited\s+in\s+(?:the\s+wild|attacks)|known\s+exploited|zero[- ]?days?|0[- ]days?|under\s+active\s+(?:exploitation|attack)|being\s+(?:actively\s+)?exploited|exploitation\s+(?:has\s+been\s+)?detected|aktiv\s+ausgenutzt\w*|wird\s+(?:bereits\s+)?ausgenutzt|werden\s+(?:bereits\s+)?ausgenutzt|in\s+freier\s+wildbahn)\b",
        )
        .expect("valid pattern")
    });
    if pattern.is_match(title) {
        return true;
    }
    let start = match content.char_indices().nth(EXPLOITED_CHARS) {
        Some((at, _)) => &content[..at],
        None => content,
    };
    pattern.is_match(start)
}

/// The text of an entry says it is a revision: „Revised on 2026-12-10“
/// (one vendor's advisories), „Updated: …“ / „Update:“ at the start,
/// „Aktualisiert am …“.
pub fn revised_text(title: &str, content: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\brevised\s+on\s+\d|^\s*\[?updated?\]?\s*[:\-–]|\baktualisiert\s+am\s+\d)",
        )
        .expect("valid pattern")
    });
    pattern.is_match(title) || pattern.is_match(content)
}

/// A version number from a feed (`1.0`, `1.15`, `4.0000000000`) above the
/// first one: the entry is a revision.
pub fn later_version(version: &str) -> bool {
    let version = version.trim();
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    let major: u64 = major.parse().unwrap_or(1);
    let minor_is_zero = minor.trim().chars().all(|c| c == '0');
    major > 1 || (major == 1 && !minor_is_zero)
}

/// Letters and digits an entry needs beyond its title to have something
/// to read: a short sentence. Low on purpose – only an entry with next to
/// nothing counts as a title alone, a short teaser is text.
pub const MIN_TEXT_CHARS: usize = 15;

/// The entry is only its title: besides the title, a „Weiter lesen“ and
/// links there is next to nothing (WinFuture's picture galleries: „iOS
/// 27.3 (Weiter lesen)“). Nothing for the AI to explain – Brisa does not
/// ask it for a reading help.
pub fn title_only(title: &str, content: &str) -> bool {
    static LINK: OnceLock<Regex> = OnceLock::new();
    static MORE: OnceLock<Regex> = OnceLock::new();
    let link = LINK.get_or_init(|| Regex::new(r"\(?https?://\S*").expect("valid pattern"));
    let more = MORE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:weiter\s*lesen|weiterlesen|mehr\s+lesen|zum\s+artikel|read\s+more|continue\s+reading|read\s+the\s+full\s+(?:article|story)|comments?|kommentare?|mehr|more)\b",
        )
        .expect("valid pattern")
    });
    let text = crate::html::to_line(content);
    let text = link.replace_all(&text, " ");
    let mut text = more.replace_all(&text, " ").to_lowercase();
    let title = crate::html::to_line(title).to_lowercase();
    if !title.trim().is_empty() {
        text = text.replace(title.trim(), " ");
    }
    text.chars().filter(|c| c.is_alphanumeric()).count() < MIN_TEXT_CHARS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aktiv_ausgenutzt_treffer() {
        for title in [
            "F5 warns of BIG-IP APM, AI security zero-days exploited in attacks",
            "Microsoft Issues Emergency Patch for Another Actively Exploited IIS RCE Vulnerability",
            "Critical Fortinet Flaw Allowing Unauthenticated Code Execution Under Active Exploitation",
            "CISA Adds Four Known Exploited Vulnerabilities to Catalog",
            "Neben NemesIIS: Weitere aktiv ausgenutzte IIS-Lücke gefährdet Windows-Server",
            "Microsoft warnt: Kritische Exchange-Lücke wird aktiv ausgenutzt",
            "New Microsoft Exchange Zero-Day Under Active Attack",
            "SharePoint 0-Day Exploited 2 Months Pre-Patch",
        ] {
            assert!(exploited(title, ""), "{title}");
        }
        // Im Text, nahe am Anfang.
        assert!(exploited(
            "Authentication bypass in administrative interface",
            "Fortinet is aware of this vulnerability being exploited in the wild."
        ));
    }

    #[test]
    fn aktiv_ausgenutzt_kein_treffer() {
        for title in [
            "Hackers attack water utilities with new ICS malware",
            "Angriff auf Behörde: Daten abgeflossen",
            "Samba-Sicherheitsupdate stopft gravierende Sicherheitslücken",
            "Exploit code published for old router flaw",
            "The new model is a day zero release",
        ] {
            assert!(!exploited(title, ""), "{title}");
        }
        // Zu tief im Text: zählt nicht.
        let deep = format!("{} actively exploited", "x ".repeat(EXPLOITED_CHARS));
        assert!(!exploited("Patch day", &deep));
    }

    #[test]
    fn ueberarbeitung_erkennen() {
        assert!(later_version("1.1"));
        assert!(later_version("1.15"));
        assert!(later_version("2.0"));
        assert!(later_version("4.0000000000"));
        assert!(!later_version("1.0"));
        assert!(!later_version("1"));
        assert!(!later_version("1.0000000000"));
        assert!(!later_version("kaputt"));
        assert!(revised_text(
            "x",
            "CVSSv3 Score: 7.5 … Revised on 2026-12-10 00:00:00"
        ));
        assert!(revised_text("Updated: Chrome fix for CVE-2026-1", ""));
        assert!(revised_text(
            "x",
            "Aktualisiert am 10.12.2026: neue Versionen"
        ));
        assert!(!revised_text(
            "Chrome update for Android",
            "We updated the docs."
        ));
    }

    #[test]
    fn nur_titel_erkannt() {
        // WinFuture „Neueste Screenshots“: title, „Weiter lesen“, link.
        assert!(title_only(
            "iOS 27.3",
            "iOS 27.3\t\t\t(<a href=\"https://winfuture.de/screenshots/iOS-27.3-32564-1.html\">Weiter lesen</a>)"
        ));
        assert!(title_only(
            "Show HN: a tool",
            "<a href=\"https://news.example/item?id=1\">Comments</a>"
        ));
        assert!(title_only("Nur ein Titel", ""));
        // A short teaser is text.
        assert!(!title_only(
            "GPT-6.3 Astra",
            "OpenAI stellt sein neues Spitzenmodell vor, es soll pro Aufgabe weniger kosten."
        ));
        assert!(!title_only(
            "iOS 27.3 kommt",
            "<p>Adaptiver Dunkelmodus und Gesichtsentsperrung: Apple will iOS 27.3 am 14. Dezember veröffentlichen.</p> <a href=\"https://winfuture.de/news,163255.html\">Weiter lesen</a>"
        ));
    }
}
