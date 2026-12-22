//! Start sources: written into an empty database on the first start.
//!
//! Each URL was fetched and parsed with Brisa's own fetcher before it went
//! in here (`cargo run -p brisa-core --example probe`). Sources that did
//! not work are listed with the reason in the plan under „Startquellen“.

use crate::db::SeedCategory;

/// How much room a source gets on the start view (right click on it).
/// 🔴, 🟡 and ⭐ beat it: something urgent never disappears.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Bundled early: one article per band, the rest behind „+N weitere“.
    Low,
    #[default]
    Normal,
    /// Never bundled, and its articles count as „Wichtig für dich“.
    High,
}

impl Priority {
    pub const ALL: [Priority; 3] = [Priority::High, Priority::Normal, Priority::Low];

    /// The name in the sync folder (`quellen.toml`).
    pub fn key(self) -> &'static str {
        match self {
            Priority::Low => "low",
            Priority::Normal => "normal",
            Priority::High => "high",
        }
    }

    pub fn from_key(key: &str) -> Option<Priority> {
        Priority::ALL.into_iter().find(|p| p.key() == key.trim())
    }

    /// The value in the database (`sources.priority`).
    pub fn number(self) -> i64 {
        match self {
            Priority::Low => -1,
            Priority::Normal => 0,
            Priority::High => 1,
        }
    }

    pub fn from_number(n: i64) -> Priority {
        match n {
            n if n < 0 => Priority::Low,
            0 => Priority::Normal,
            _ => Priority::High,
        }
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => crate::t!("priority.low"),
            Priority::Normal => crate::t!("priority.normal"),
            Priority::High => crate::t!("priority.high"),
        }
    }
}

pub const START: &[SeedCategory] = &[
    SeedCategory {
        name: "Security",
        sources: &[
            (
                "heise Security",
                "https://www.heise.de/security/rss/news-atom.xml",
            ),
            (
                "golem Security",
                "https://rss.golem.de/rss.php?tp=sec&feed=RSS2.0",
            ),
            ("BleepingComputer", "https://www.bleepingcomputer.com/feed/"),
            (
                "The Hacker News",
                "https://feeds.feedburner.com/TheHackersNews",
            ),
            ("Krebs on Security", "https://krebsonsecurity.com/feed/"),
            (
                "CISA Advisories",
                "https://www.cisa.gov/cybersecurity-advisories/all.xml",
            ),
            ("SecurityWeek", "https://www.securityweek.com/feed/"),
            ("SANS ISC", "https://isc.sans.edu/rssfeed_full.xml"),
        ],
    },
    SeedCategory {
        name: "Microsoft",
        // Empty while Azure has no incident: that is the normal state.
        sources: &[(
            "Azure Status",
            "https://azure.status.microsoft/en-us/status/feed/",
        )],
    },
    SeedCategory {
        name: "KI",
        sources: &[
            ("The Decoder", "https://the-decoder.de/feed/"),
            (
                "heise KI",
                "https://www.heise.de/thema/Kuenstliche-Intelligenz.xml",
            ),
            ("OpenAI News", "https://openai.com/news/rss.xml"),
            (
                "Simon Willison",
                "https://simonwillison.net/atom/everything/",
            ),
        ],
    },
];

/// The picture language of categories; each interface has its icon for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Ai,
    Security,
    Microsoft,
    Tech,
    Code,
    Science,
    News,
    Other,
}

/// The symbol of a category: by its name where it is clear, else by its
/// style.
pub fn symbol(name: &str, style: crate::settings::Style) -> Symbol {
    use crate::settings::Style;
    let lower = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["ki", "ai", "künstlich", "artificial", "llm"]) && !has(&["kino", "wiki"]) {
        Symbol::Ai
    } else if has(&["security", "sicherheit", "cyber", "lücke"]) {
        Symbol::Security
    } else if has(&["microsoft", "windows", "m365", "azure"]) {
        Symbol::Microsoft
    } else if has(&["technik", "tech", "hardware", "gadget"]) {
        Symbol::Tech
    } else if has(&["dev", "code", "entwickl", "programm", "software"]) {
        Symbol::Code
    } else if has(&["wissen", "science", "forschung", "research"]) {
        Symbol::Science
    } else if has(&["news", "nachricht", "welt", "schweiz", "politik"]) {
        Symbol::News
    } else {
        match style {
            Style::Security => Symbol::Security,
            Style::News => Symbol::Other,
        }
    }
}

/// Up to two letters for a source without icon: the first letters of the
/// first two words („heise Security“ → „HS“), or of a word in CamelCase
/// („BleepingComputer“ → „BC“), else its first two letters. Small words
/// („The“, „on“) do not count.
pub fn initials(title: &str) -> String {
    const SMALL: &[&str] = &[
        "the", "a", "an", "on", "of", "and", "der", "die", "das", "und",
    ];
    let all: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut words: Vec<&str> = all
        .iter()
        .copied()
        .filter(|w| !SMALL.contains(&w.to_lowercase().as_str()))
        .collect();
    if words.is_empty() {
        words = all;
    }
    let first = |w: &str| w.chars().next().into_iter().flat_map(char::to_uppercase);
    match words.as_slice() {
        [] => String::new(),
        [word] => {
            let capitals: String = word.chars().filter(|c| c.is_uppercase()).take(2).collect();
            if capitals.chars().count() == 2 {
                capitals
            } else {
                word.chars().take(2).flat_map(char::to_uppercase).collect()
            }
        }
        [a, b, ..] => first(a).chain(first(b)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialen() {
        assert_eq!(initials("heise Security"), "HS");
        assert_eq!(initials("BleepingComputer"), "BC");
        assert_eq!(initials("The Hacker News"), "HN");
        assert_eq!(initials("The Decoder"), "DE");
        assert_eq!(initials("golem"), "GO");
        assert_eq!(initials("Krebs on Security"), "KS");
        assert_eq!(initials("The"), "TH");
        assert_eq!(initials("  "), "");
    }

    #[test]
    fn startquellen_sind_web_adressen_und_eindeutig() {
        let mut urls = Vec::new();
        for category in START {
            assert!(!category.sources.is_empty(), "{} leer", category.name);
            for (title, url) in category.sources {
                assert!(!title.is_empty());
                assert!(url.starts_with("https://"), "{url}");
                assert!(crate::links::safe_link(url).is_some(), "{url}");
                urls.push(*url);
            }
        }
        let count = urls.len();
        urls.sort();
        urls.dedup();
        assert_eq!(urls.len(), count, "doppelte URL");
    }
}
