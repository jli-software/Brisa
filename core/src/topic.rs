//! The topic of an article, for the picture Brisa draws itself when an
//! article has no image: category color plus a large symbol.
//!
//! [`topic`] looks for keywords in the title (German and English); without
//! a hit the category decides. From stage 5 on the AI may set the topic.

/// What an article is about. The interface maps each topic to a symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Topic {
    /// Ransomware, extortion: a lock.
    Ransomware,
    /// Phishing, scam mails: a letter.
    Phishing,
    /// Malware, trojans, botnets: a bug.
    Malware,
    /// Data leaks: a database.
    Leak,
    /// Outages, incidents: a cloud.
    Outage,
    /// Vulnerabilities, patches, CVEs: a shield.
    Vulnerability,
    /// AI, models: a spark.
    Ai,
    /// Chips, hardware: a processor.
    Hardware,
    /// Fallback for the category „Security“.
    Security,
    /// Fallback for the category „Microsoft“.
    Microsoft,
    /// Fallback for everything else.
    News,
}

/// Keywords per topic, checked in this order (the first hit wins).
/// `contains`: anywhere in the lower-case title, so German compounds match
/// („Sicherheitslücke“). `words`: short ones, only as a whole word („KI“
/// must not match „Kiosk“).
struct Rule {
    topic: Topic,
    contains: &'static [&'static str],
    words: &'static [&'static str],
}

const RULES: &[Rule] = &[
    Rule {
        topic: Topic::Ransomware,
        contains: &[
            "ransomware",
            "erpress",
            "extortion",
            "lockbit",
            "lösegeld",
            "ransom",
        ],
        words: &[],
    },
    Rule {
        topic: Topic::Phishing,
        contains: &["phishing", "smishing", "spam", "e-mail", "email"],
        words: &[],
    },
    Rule {
        topic: Topic::Malware,
        contains: &[
            "malware",
            "trojaner",
            "trojan",
            "botnet",
            "backdoor",
            "hintertür",
            "spyware",
            "infostealer",
            "stealer",
            "wurm",
            "virus",
            "rootkit",
        ],
        words: &["rat", "worm"],
    },
    Rule {
        topic: Topic::Leak,
        contains: &[
            "datenleck",
            "data breach",
            "breach",
            "leak",
            "datendiebstahl",
            "gestohlen",
            "stolen",
            "exposed",
        ],
        words: &[],
    },
    Rule {
        topic: Topic::Outage,
        contains: &[
            "ausfall",
            "störung",
            "outage",
            "downtime",
            "degraded",
            "unterbrech",
            "disruption",
        ],
        words: &["down"],
    },
    Rule {
        topic: Topic::Vulnerability,
        contains: &[
            "lücke",
            "schwachstelle",
            "patch",
            "vulnerab",
            "zero-day",
            "zero day",
            "0-day",
            "exploit",
            "sicherheitsupdate",
            "security update",
            "advisory",
            "flaw",
            "cve-",
        ],
        words: &["cve", "bug", "bugs", "kev", "ics"],
    },
    Rule {
        topic: Topic::Ai,
        contains: &[
            "künstliche intelligenz",
            "artificial intelligence",
            "sprachmodell",
            "modell",
            "model",
            "chatgpt",
            "openai",
            "anthropic",
            "claude",
            "gemini",
            "copilot",
            "llama",
            "mistral",
            "deepseek",
            "chatbot",
        ],
        words: &["ki", "ai", "llm", "llms", "gpt", "agent", "agents", "agi"],
    },
    Rule {
        topic: Topic::Hardware,
        contains: &[
            "prozessor",
            "processor",
            "chip",
            "nvidia",
            "halbleiter",
            "semiconductor",
            "firmware",
        ],
        words: &["cpu", "gpu", "intel", "amd", "arm", "tpu", "npu"],
    },
];

impl Topic {
    /// Every topic, for tests and the interface.
    pub const ALL: &'static [Topic] = &[
        Topic::Ransomware,
        Topic::Phishing,
        Topic::Malware,
        Topic::Leak,
        Topic::Outage,
        Topic::Vulnerability,
        Topic::Ai,
        Topic::Hardware,
        Topic::Security,
        Topic::Microsoft,
        Topic::News,
    ];

    /// The name stored in the database.
    pub fn key(self) -> &'static str {
        match self {
            Topic::Ransomware => "ransomware",
            Topic::Phishing => "phishing",
            Topic::Malware => "malware",
            Topic::Leak => "leak",
            Topic::Outage => "outage",
            Topic::Vulnerability => "vulnerability",
            Topic::Ai => "ai",
            Topic::Hardware => "hardware",
            Topic::Security => "security",
            Topic::Microsoft => "microsoft",
            Topic::News => "news",
        }
    }

    /// Reads [`Topic::key`] back; unknown names are `News`.
    pub fn from_key(key: &str) -> Topic {
        Topic::ALL
            .iter()
            .copied()
            .find(|t| t.key() == key)
            .unwrap_or(Topic::News)
    }

    /// Name for tooltips.
    pub fn label(self) -> &'static str {
        match self {
            Topic::Ransomware => crate::t!("topic.ransomware"),
            Topic::Phishing => crate::t!("topic.phishing"),
            Topic::Malware => crate::t!("topic.malware"),
            Topic::Leak => crate::t!("topic.leak"),
            Topic::Outage => crate::t!("topic.outage"),
            Topic::Vulnerability => crate::t!("topic.vulnerability"),
            Topic::Ai => crate::t!("topic.ai"),
            Topic::Hardware => crate::t!("topic.hardware"),
            Topic::Security => crate::t!("topic.security"),
            Topic::Microsoft => crate::t!("topic.microsoft"),
            Topic::News => crate::t!("topic.news"),
        }
    }
}

/// The topic for an article: keywords in the title first, then the
/// category („Security“, „Microsoft“, „KI“/„AI“), else `News`.
pub fn topic(title: &str, category: &str) -> Topic {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for rule in RULES {
        if rule.contains.iter().any(|k| lower.contains(k))
            || rule.words.iter().any(|k| words.contains(k))
        {
            return rule.topic;
        }
    }
    from_category(category)
}

/// The fallback topic of a category.
pub fn from_category(category: &str) -> Topic {
    let lower = category.trim().to_lowercase();
    match lower.as_str() {
        "security" | "sicherheit" | "it-sicherheit" => Topic::Security,
        "microsoft" | "m365" | "azure" => Topic::Microsoft,
        "ki" | "ai" | "künstliche intelligenz" => Topic::Ai,
        _ => Topic::News,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stichwoerter_deutsch_und_englisch() {
        let cases = [
            (
                "Exchange: Lücke wird aktiv ausgenutzt",
                Topic::Vulnerability,
            ),
            (
                "Patchday: Microsoft schliesst 60 Lücken",
                Topic::Vulnerability,
            ),
            (
                "Critical flaw in Fortinet FortiOS (CVE-2026-1234)",
                Topic::Vulnerability,
            ),
            ("CISA adds two KEV entries", Topic::Vulnerability),
            ("Ransomware-Gruppe erpresst Spital", Topic::Ransomware),
            ("LockBit is back with a new leak site", Topic::Ransomware),
            ("Azure Front Door: Störung in Westeuropa", Topic::Outage),
            ("Microsoft 365 outage hits Outlook", Topic::Outage),
            ("Neues Sprachmodell von OpenAI", Topic::Ai),
            ("KI im Unterricht: was Schulen tun", Topic::Ai),
            ("Claude gets a new agent mode", Topic::Ai),
            ("Phishing-Welle mit falschen Rechnungen", Topic::Phishing),
            ("Neue E-Mail-Masche zielt auf Banken", Topic::Phishing),
            ("Trojaner in gefälschten Apps", Topic::Malware),
            ("Botnet takes over routers", Topic::Malware),
            ("Datenleck bei Versandhändler", Topic::Leak),
            ("Nvidia stellt neuen Chip vor", Topic::Hardware),
        ];
        for (title, expected) in cases {
            assert_eq!(topic(title, "Security"), expected, "{title}");
        }
    }

    #[test]
    fn kurze_woerter_nur_als_ganzes_wort() {
        // „ki“ in „Kiosk“, „ai“ in „Mainz“, „arm“ in „Alarm“: kein Treffer.
        assert_eq!(
            topic("Neuer Kiosk in Mainz schlägt Alarm", "News"),
            Topic::News
        );
        assert_eq!(topic("Was die KI heute kann", "News"), Topic::Ai);
    }

    #[test]
    fn ohne_stichwort_entscheidet_die_kategorie() {
        assert_eq!(topic("Wochenrückblick", "Security"), Topic::Security);
        assert_eq!(topic("Wochenrückblick", "Microsoft"), Topic::Microsoft);
        assert_eq!(topic("Wochenrückblick", "KI"), Topic::Ai);
        assert_eq!(topic("Wochenrückblick", "Eigene"), Topic::News);
    }

    #[test]
    fn schluessel_hin_und_zurueck() {
        for t in Topic::ALL {
            assert_eq!(Topic::from_key(t.key()), *t);
            assert!(!t.label().is_empty());
        }
        assert_eq!(Topic::from_key("unbekannt"), Topic::News);
    }
}
