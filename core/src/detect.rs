//! Recognizing things in a feed entry without AI: an actively exploited
//! vulnerability and a revision of an older advisory.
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
}
