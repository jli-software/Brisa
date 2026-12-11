//! Known sites: feeds Brisa offers for a site that hides them
//! (`directory.toml`, built into the program).
//!
//! Most sites announce their feeds on the page; [`crate::discover`] finds
//! those. A few big ones do not (a cookie wall in front of everything, no
//! announcement, feeds spread over many hosts) – for them this list knows
//! the official feeds.

use std::sync::OnceLock;

use serde::Deserialize;

/// What a feed is mostly about: a hint for the category suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Security,
    Ai,
    Microsoft,
    Tech,
    News,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Feed {
    pub url: String,
    pub group: Option<Group>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Site {
    /// Hosts the site answers for, without `www.`.
    pub hosts: Vec<String>,
    pub name: String,
    pub feeds: Vec<Feed>,
    /// Services that need a sign-in (shown, not addable yet).
    #[serde(default)]
    pub login: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    site: Vec<Site>,
}

/// All known sites.
pub fn sites() -> &'static [Site] {
    static SITES: OnceLock<Vec<Site>> = OnceLock::new();
    SITES.get_or_init(|| {
        toml::from_str::<File>(include_str!("directory.toml"))
            .expect("directory.toml is valid")
            .site
    })
}

/// The known site for `host` (`www.` and other subdomains of a known host
/// count too).
pub fn lookup(host: &str) -> Option<&'static Site> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    // The longest matching host wins (msrc.microsoft.com before microsoft.com
    // would not matter here, but keep it exact).
    sites()
        .iter()
        .flat_map(|s| s.hosts.iter().map(move |h| (h, s)))
        .filter(|(h, _)| host == h.as_str() || host.ends_with(&format!(".{h}")))
        .max_by_key(|(h, _)| h.len())
        .map(|(_, s)| s)
}

/// The directory's group of a feed URL, if it lists it.
pub fn group_of(url: &str) -> Option<Group> {
    sites()
        .iter()
        .flat_map(|s| &s.feeds)
        .find(|f| f.url == url)
        .and_then(|f| f.group)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verzeichnis_ist_gueltig() {
        let sites = sites();
        assert!(sites.len() >= 3);
        for site in sites {
            assert!(!site.name.is_empty());
            assert!(
                !site.hosts.is_empty() && !site.feeds.is_empty(),
                "{}",
                site.name
            );
            for host in &site.hosts {
                assert!(!host.starts_with("www."), "{host}");
                assert_eq!(host, &host.to_ascii_lowercase());
            }
            for feed in &site.feeds {
                assert!(feed.url.starts_with("https://"), "{}", feed.url);
                assert!(crate::links::safe_link(&feed.url).is_some(), "{}", feed.url);
            }
        }
        // Keine Adresse doppelt.
        let mut urls: Vec<&str> = sites
            .iter()
            .flat_map(|s| s.feeds.iter().map(|f| f.url.as_str()))
            .collect();
        let n = urls.len();
        urls.sort_unstable();
        urls.dedup();
        assert_eq!(urls.len(), n);
    }

    #[test]
    fn seite_nach_host() {
        assert_eq!(lookup("www.golem.de").unwrap().name, "Golem.de");
        assert_eq!(lookup("golem.de").unwrap().name, "Golem.de");
        assert_eq!(lookup("rss.golem.de").unwrap().name, "Golem.de");
        assert_eq!(lookup("WWW.HEISE.DE.").unwrap().name, "heise online");
        assert_eq!(lookup("msrc.microsoft.com").unwrap().name, "Microsoft");
        assert!(lookup("notgolem.de").is_none());
        assert!(lookup("example.com").is_none());
        assert_eq!(
            group_of("https://rss.golem.de/rss.php?tp=sec&feed=RSS2.0"),
            Some(Group::Security)
        );
        assert!(!lookup("microsoft.com").unwrap().login.is_empty());
    }
}
