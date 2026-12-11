//! Start sources: written into an empty database on the first start.
//!
//! Each URL was fetched and parsed with Brisa's own fetcher before it went
//! in here (`cargo run -p brisa-core --example probe`). Sources that did
//! not work are listed with the reason in the plan under „Startquellen“.

use crate::db::SeedCategory;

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
