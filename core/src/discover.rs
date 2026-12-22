//! „Quelle hinzufügen“: from what the user pasted to all feeds of a site.
//!
//! The address may be a feed or a normal web page. Brisa fetches it with
//! its own fetcher and parser and collects candidates, in this order:
//!
//! 1. a feed typed directly: just that one;
//! 2. the [`directory`] of known sites (those that hide their feeds);
//! 3. the page: `<link rel="alternate" type="…rss+xml|atom+xml|feed+json">`
//!    anywhere on it, links that look like feeds (`/rss`, `.xml` …);
//! 4. services recognised by the address (GitHub, YouTube, Bluesky,
//!    Mastodon, Medium, Substack);
//! 5. if all that finds nothing: the usual paths (`/feed`, `/rss`, …).
//!
//! Every candidate is fetched and parsed (in parallel, short timeout); a
//! candidate that is a page instead of a feed counts as a feed overview and
//! its feed links are tried once more. Nothing a page names may point into
//! the local network ([`links::is_local`]). The result lists every working
//! feed with its title, entries, rate and a category hint.

use std::collections::HashSet;

use crate::db::{Db, InsertRules, NewArticle};
use crate::directory::{self, Group};
use crate::feed::Parsed;
use crate::fetch::{FetchFn, Kind};
use crate::topic::Topic;
use crate::{feed, html, links};

/// Feeds Brisa tries for one address at most.
pub const MAX_CANDIDATES: usize = 30;
/// Links of one page Brisa looks at.
const MAX_ANCHORS: usize = 40;
/// Requests at the same time.
const THREADS: usize = 8;
/// Paths tried when nothing else names a feed.
pub const USUAL_PATHS: &[&str] = &[
    "/feed",
    "/rss",
    "/rss.xml",
    "/atom.xml",
    "/feed.xml",
    "/index.xml",
];

/// Where a feed was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// The address itself is the feed.
    Typed,
    /// From the [`directory`] of known sites.
    Directory,
    /// Announced on the page (`<link rel="alternate">`).
    Page,
    /// Known from the address of a service (GitHub, YouTube …).
    Service,
    /// A link on the page or a feed overview page.
    Link,
    /// One of the [`USUAL_PATHS`].
    Guess,
}

/// A feed found for an address.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The feed's own URL.
    pub url: String,
    /// Suggested name: the feed's title, else the link's title, else the
    /// host.
    pub title: String,
    pub origin: Origin,
    /// Entries per day, estimated from their dates.
    pub per_day: Option<f64>,
    pub feed: Parsed,
}

impl Found {
    /// Found somewhere else than at the typed address.
    pub fn from_page(&self) -> bool {
        self.origin != Origin::Typed
    }
}

/// Everything found for an address.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    /// The site's name (directory, `og:site_name`, else the host).
    pub name: String,
    /// The address as Brisa read it (`https://` added).
    pub address: String,
    /// Working feeds, best first.
    pub feeds: Vec<Found>,
    /// Services of the site that need a sign-in (not addable yet).
    pub login: Vec<String>,
}

/// The typed address as a URL: `https://` added if there is no scheme.
pub fn normalize(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(crate::t!("discover.no_address").into());
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    links::safe_link(&with_scheme).ok_or_else(|| crate::t!("error.only_http").into())
}

/// The first feed behind `input` (see [`discover`]).
pub fn probe(input: &str, fetch: &FetchFn) -> Result<Found, String> {
    let site = discover(input, fetch, crate::now())?;
    site.feeds
        .into_iter()
        .next()
        .ok_or_else(|| crate::t!("discover.no_feed").into())
}

/// A feed to try.
#[derive(Debug, Clone)]
struct Candidate {
    url: String,
    title: Option<String>,
    origin: Origin,
}

/// What trying a candidate gave.
enum Tried {
    Feed(String, Parsed),
    /// A page: its feed links (for an overview page).
    Page(Vec<Candidate>),
    Failed(String),
}

/// Finds all feeds behind `input`.
pub fn discover(input: &str, fetch: &FetchFn, now: i64) -> Result<Site, String> {
    let address = normalize(input)?;
    let host = host_of(&address);
    let typed_local = links::is_local(&address);
    let known = directory::lookup(&host);

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut name = known.map(|k| k.name.clone());
    let mut error: Option<String> = None;
    // The address answered with a web page (else: a feed, nothing, or
    // something that is neither).
    let mut page = false;
    // The server answered, only not with the page (a news site refusing
    // programs on its home page): its feed may still work.
    let mut refused = false;
    match fetch(&address, Kind::Check) {
        Ok(fetched) => {
            let base = fetched.final_url.clone().unwrap_or_else(|| address.clone());
            match feed::parse(&fetched.body, &base) {
                Ok(parsed) => {
                    // A feed typed directly: just that one.
                    let found = found(address.clone(), None, Origin::Typed, parsed, now);
                    return Ok(Site {
                        name: name.unwrap_or_else(|| found.title.clone()),
                        address,
                        feeds: vec![found],
                        login: Vec::new(),
                    });
                }
                Err(parse_error) => {
                    let text = String::from_utf8_lossy(&fetched.body);
                    if html::looks_like_html(&text) {
                        page = true;
                        if name.is_none() {
                            name = html::site_name(&text);
                        }
                        candidates.extend(page_candidates(&text, &base));
                    } else {
                        error = Some(parse_error);
                    }
                }
            }
        }
        Err(e) => {
            refused = e.starts_with("HTTP ");
            error = Some(e);
        }
    }
    if let Some(site) = known {
        let listed = site.feeds.iter().map(|f| Candidate {
            url: f.url.clone(),
            title: None,
            origin: Origin::Directory,
        });
        candidates.splice(0..0, listed);
    }
    candidates.extend(service_candidates(&address));
    if candidates.is_empty() && (page || refused) {
        candidates.extend(usual_paths(&address));
    }

    let mut seen: HashSet<String> = HashSet::from([address.clone()]);
    let mut tried = try_all(
        keep_new(candidates, &mut seen, typed_local),
        fetch,
        typed_local,
    );
    // Feed overview pages: their feeds once more.
    let more: Vec<Candidate> = tried
        .iter()
        .filter(|(c, _)| matches!(c.origin, Origin::Link | Origin::Guess))
        .flat_map(|(_, t)| match t {
            Tried::Page(links) => links.clone(),
            _ => Vec::new(),
        })
        .collect();
    tried.extend(try_all(
        keep_new(more, &mut seen, typed_local),
        fetch,
        typed_local,
    ));

    // A page whose links led nowhere: the usual paths after all.
    let guessed = tried.iter().any(|(c, _)| c.origin == Origin::Guess);
    if page && !guessed && !tried.iter().any(|(_, t)| matches!(t, Tried::Feed(..))) {
        let round = try_all(
            keep_new(usual_paths(&address), &mut seen, typed_local),
            fetch,
            typed_local,
        );
        let more: Vec<Candidate> = round
            .iter()
            .flat_map(|(_, t)| match t {
                Tried::Page(links) => links.clone(),
                _ => Vec::new(),
            })
            .collect();
        tried.extend(round);
        tried.extend(try_all(
            keep_new(more, &mut seen, typed_local),
            fetch,
            typed_local,
        ));
    }

    let mut feeds: Vec<Found> = Vec::new();
    let mut same: HashSet<(String, String)> = HashSet::new();
    for (candidate, result) in tried {
        match result {
            Tried::Feed(url, parsed) => {
                // The same feed under two addresses (`/feed` and `/rss`).
                let key = (
                    parsed.title.clone().unwrap_or_default(),
                    parsed
                        .items
                        .first()
                        .map(|i| i.guid.clone())
                        .unwrap_or_else(|| url.clone()),
                );
                if !same.insert(key) {
                    continue;
                }
                feeds.push(found(url, candidate.title, candidate.origin, parsed, now));
            }
            Tried::Failed(e) => {
                if candidate.origin != Origin::Guess {
                    error.get_or_insert(e);
                }
            }
            Tried::Page(_) => {}
        }
    }
    sort(&mut feeds);
    let login = known.map(|k| k.login.clone()).unwrap_or_default();
    if feeds.is_empty() && login.is_empty() {
        // Not a page: why the address itself failed (no connection, no
        // feed); a page without feeds: „no feed found“.
        return Err(match error {
            Some(e) if !page => e,
            _ => crate::t!("discover.no_feed").into(),
        });
    }
    Ok(Site {
        name: name.unwrap_or_else(|| host.trim_start_matches("www.").to_string()),
        address,
        feeds,
        login,
    })
}

/// Candidates not tried yet, at most [`MAX_CANDIDATES`] in all, none into
/// the local network unless the user typed a local address.
fn keep_new(
    candidates: Vec<Candidate>,
    seen: &mut HashSet<String>,
    typed_local: bool,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for c in candidates {
        // `seen` holds the typed address too.
        if seen.len() > MAX_CANDIDATES {
            break;
        }
        if links::safe_link(&c.url).is_none() || (!typed_local && links::is_local(&c.url)) {
            continue;
        }
        if seen.insert(c.url.clone()) {
            out.push(c);
        }
    }
    out
}

fn try_all(
    candidates: Vec<Candidate>,
    fetch: &FetchFn,
    typed_local: bool,
) -> Vec<(Candidate, Tried)> {
    let results = crate::parallel_n(&candidates, THREADS, |c| {
        // Only for a local address the user typed: the fetcher refuses
        // local candidates otherwise.
        let kind = if typed_local && links::is_local(&c.url) {
            Kind::Check
        } else {
            Kind::Candidate
        };
        match fetch(&c.url, kind) {
            Err(e) => Tried::Failed(e),
            Ok(fetched) => {
                let base = fetched.final_url.clone().unwrap_or_else(|| c.url.clone());
                match feed::parse(&fetched.body, &base) {
                    Ok(parsed) => Tried::Feed(c.url.clone(), parsed),
                    Err(e) => {
                        let text = String::from_utf8_lossy(&fetched.body);
                        if html::looks_like_html(&text) {
                            Tried::Page(
                                page_candidates(&text, &base)
                                    .into_iter()
                                    .map(|mut l| {
                                        l.origin = Origin::Link;
                                        l
                                    })
                                    .collect(),
                            )
                        } else {
                            Tried::Failed(e)
                        }
                    }
                }
            }
        }
    });
    candidates.into_iter().zip(results).collect()
}

/// Feeds a page names: announced ones, then links that look like feeds,
/// then a video channel's feed.
fn page_candidates(page: &str, base: &str) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = html::feed_links(page, base)
        .into_iter()
        .map(|(url, title)| Candidate {
            url,
            title,
            origin: Origin::Page,
        })
        .collect();
    out.extend(
        html::feed_anchors(page, base, MAX_ANCHORS)
            .into_iter()
            .map(|url| Candidate {
                url,
                title: None,
                origin: Origin::Link,
            }),
    );
    // A video channel page without an announced feed: its id. (With one,
    // other ids on the page belong to other channels.)
    if host_of(base).ends_with("youtube.com")
        && !out.iter().any(|c| c.origin == Origin::Page)
        && let Some(channel) = youtube_channel(page)
    {
        out.push(Candidate {
            url: format!("https://www.youtube.com/feeds/videos.xml?channel_id={channel}"),
            title: None,
            origin: Origin::Service,
        });
    }
    out
}

/// The channel id a video channel page names (`"channelId":"UC…"`).
fn youtube_channel(page: &str) -> Option<String> {
    for marker in ["\"externalId\":\"", "\"channelId\":\"", "channel_id="] {
        let mut rest = page;
        while let Some(at) = rest.find(marker) {
            rest = &rest[at + marker.len()..];
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if id.starts_with("UC") && id.len() == 24 {
                return Some(id);
            }
        }
    }
    None
}

/// Feeds known from the address of a service, without fetching it.
fn service_candidates(address: &str) -> Vec<Candidate> {
    let Ok(url) = url::Url::parse(address) else {
        return Vec::new();
    };
    let host = host_of(address);
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let parts: Vec<&str> = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    let service = |url: String| Candidate {
        url,
        title: None,
        origin: Origin::Service,
    };
    match (host, parts.as_slice()) {
        ("github.com", [owner, repo, ..]) => vec![
            service(format!("https://github.com/{owner}/{repo}/releases.atom")),
            service(format!("https://github.com/{owner}/{repo}/tags.atom")),
        ],
        ("youtube.com", ["channel", id, ..]) => vec![service(format!(
            "https://www.youtube.com/feeds/videos.xml?channel_id={id}"
        ))],
        // Reddit switched its feeds off in November 2026 (404): nothing to offer.
        ("bsky.app", ["profile", who, ..]) => {
            vec![service(format!("https://bsky.app/profile/{who}/rss"))]
        }
        ("medium.com", [user, ..]) if user.starts_with('@') => {
            vec![service(format!("https://medium.com/feed/{user}"))]
        }
        (h, _) if h.ends_with(".substack.com") => vec![service(format!("https://{h}/feed"))],
        // Mastodon and friends: `/@name` → `/@name.rss`.
        (h, [user]) if user.starts_with('@') && user.len() > 1 && !h.contains("youtube") => {
            vec![service(format!("https://{h}/{user}.rss"))]
        }
        _ => Vec::new(),
    }
}

/// The [`USUAL_PATHS`] on the address's host.
fn usual_paths(address: &str) -> Vec<Candidate> {
    let Ok(url) = url::Url::parse(address) else {
        return Vec::new();
    };
    let origin = url.origin().ascii_serialization();
    USUAL_PATHS
        .iter()
        .map(|p| Candidate {
            url: format!("{origin}{p}"),
            title: None,
            origin: Origin::Guess,
        })
        .collect()
}

/// Best first: feeds with entries before empty ones, side feeds
/// ([`side`]) last, else the directory's order, announced feeds, services,
/// links and guesses.
fn sort(feeds: &mut [Found]) {
    feeds.sort_by_key(|f| (f.feed.items.is_empty(), side(f).is_some(), f.origin));
}

/// What makes a feed a side feed of its site: not the news itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Videos,
    Pictures,
    Downloads,
    Comments,
    Podcast,
    /// „Top News“, „Downloads Top 20“, „Meistgelesen“: a pick from
    /// another feed of the site.
    Selection,
    Deals,
    /// The entries are only titles (see [`crate::detect::title_only`]).
    TitleOnly,
}

impl Side {
    /// Short name for the sheet („Videos“, „nur Titel“ …).
    pub fn label(self) -> String {
        match self {
            Side::Videos => crate::t!("discover.side.videos"),
            Side::Pictures => crate::t!("discover.side.pictures"),
            Side::Downloads => crate::t!("discover.side.downloads"),
            Side::Comments => crate::t!("discover.side.comments"),
            Side::Podcast => crate::t!("discover.side.podcast"),
            Side::Selection => crate::t!("discover.side.selection"),
            Side::Deals => crate::t!("discover.side.deals"),
            Side::TitleOnly => crate::t!("discover.side.title_only"),
        }
        .to_string()
    }
}

/// A feed of the site that is not its news: videos, picture galleries,
/// downloads, comments, podcasts, top lists, deals – by the words of its
/// title and address –, or one whose entries are only titles. A feed the
/// user typed or one of a service (a YouTube channel is videos) is what
/// they asked for: only „nur Titel“ counts there.
pub fn side(found: &Found) -> Option<Side> {
    if !matches!(found.origin, Origin::Typed | Origin::Service) {
        let words = format!("{} {}", found.title, found.url).to_lowercase();
        let tokens: Vec<&str> = words
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let starts = |list: &[&str]| tokens.iter().any(|t| list.iter().any(|w| t.starts_with(w)));
        let is = |list: &[&str]| tokens.iter().any(|t| list.contains(t));
        let kind = if starts(&["comment", "kommentar"]) {
            Some(Side::Comments)
        } else if starts(&["podcast", "audio"]) {
            Some(Side::Podcast)
        } else if starts(&["video"]) {
            Some(Side::Videos)
        } else if starts(&[
            "screenshot",
            "bilder",
            "galerie",
            "gallery",
            "galleries",
            "foto",
            "photo",
            "infografik",
        ]) {
            Some(Side::Pictures)
        } else if starts(&["download"]) {
            Some(Side::Downloads)
        } else if is(&["top", "charts", "popular", "beliebt", "beliebteste"])
            || starts(&["meistgelesen", "bestenliste"])
            || words.contains("most read")
            || words.contains("most-read")
        {
            Some(Side::Selection)
        } else if starts(&[
            "deal",
            "angebot",
            "schnäppchen",
            "gutschein",
            "preisvergleich",
        ]) {
            Some(Side::Deals)
        } else {
            None
        };
        if kind.is_some() {
            return kind;
        }
    }
    title_only(found).then_some(Side::TitleOnly)
}

/// Most entries (at least 3, four of five) are only titles.
fn title_only(found: &Found) -> bool {
    let items = &found.feed.items;
    let thin = items
        .iter()
        .filter(|i| crate::detect::title_only(&i.title, &i.content))
        .count();
    items.len() >= 3 && thin * 5 >= items.len() * 4
}

fn found(url: String, link_title: Option<String>, origin: Origin, feed: Parsed, now: i64) -> Found {
    let host = host_of(&url).trim_start_matches("www.").to_string();
    let title = feed
        .title
        .clone()
        .or(link_title)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(host);
    Found {
        per_day: per_day(&feed.items, now),
        url,
        title,
        origin,
        feed,
    }
}

fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// Entries per day: those of the seven days before the newest one, spread
/// over the time from the oldest of them to now (at least a day, at most
/// 30 days past the newest). `None` without dates.
pub fn per_day(items: &[NewArticle], now: i64) -> Option<f64> {
    const DAY: i64 = 86_400;
    let mut dates: Vec<i64> = items
        .iter()
        .filter_map(|i| i.published)
        .filter(|d| *d <= now + DAY)
        .collect();
    let newest = *dates.iter().max()?;
    dates.retain(|d| *d >= newest - 7 * DAY);
    let oldest = *dates.iter().min()?;
    let until = now.clamp(newest, newest + 30 * DAY);
    let span = ((until - oldest) as f64 / DAY as f64).max(1.0);
    Some(dates.len() as f64 / span)
}

/// The group a feed most likely belongs to: from the directory, else from
/// its title, address and the topics of its entries. `None` if nothing
/// stands out.
pub fn group(found: &Found) -> Option<Group> {
    if let Some(g) = directory::group_of(&found.url) {
        return Some(g);
    }
    let words = format!(" {} {} ", found.title, found.url).to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| words.contains(w));
    let mut score = [
        (Group::Security, 0.0f64),
        (Group::Ai, 0.0),
        (Group::Microsoft, 0.0),
        (Group::Tech, 0.0),
        (Group::News, 0.0),
    ];
    let mut add = |g: Group, n: f64| {
        if let Some(s) = score.iter_mut().find(|(k, _)| *k == g) {
            s.1 += n;
        }
    };
    if has(&[
        "security",
        "sicherheit",
        "cve",
        "advisor",
        "vulnerab",
        "threat",
        "msrc",
        "hacker",
        "exploit",
        "malware",
        "krebsonsecurity",
        "isc.sans",
        "cisa",
    ]) {
        add(Group::Security, 3.0);
    }
    if has(&[
        "künstliche intelligenz",
        "kuenstliche-intelligenz",
        "openai",
        "anthropic",
        "the-decoder",
        "the decoder",
        "machine learning",
        "llm",
        " ki ",
        "/ki/",
        " ai ",
        "/ai/",
    ]) {
        add(Group::Ai, 3.0);
    }
    if has(&["microsoft", "azure", "windows", "m365", "office 365"]) {
        add(Group::Microsoft, 2.5);
    }
    if has(&[
        "tech",
        "technik",
        "golem",
        "heise",
        "verge",
        "developer",
        "software",
        "linux",
        "github.com",
        "releases",
        "computer",
    ]) {
        add(Group::Tech, 1.5);
    }
    if has(&[
        "nachrichten",
        "schlagzeilen",
        "tagesschau",
        "spiegel",
        "nzz",
        "srf",
        "watson",
        "20min",
        "politik",
        "world",
        "zeitung",
    ]) {
        add(Group::News, 1.5);
    }
    // The entries: each counts a little, together they can decide.
    let items = &found.feed.items;
    let n = items.len().min(50) as f64;
    for item in items.iter().take(50) {
        match crate::topic::topic(&item.title, "") {
            Topic::Vulnerability
            | Topic::Ransomware
            | Topic::Phishing
            | Topic::Malware
            | Topic::Leak => add(Group::Security, 3.0 / n),
            Topic::Ai => add(Group::Ai, 3.0 / n),
            Topic::Hardware => add(Group::Tech, 1.5 / n),
            _ => {}
        }
    }
    score
        .into_iter()
        .filter(|(_, s)| *s >= 1.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(g, _)| g)
}

/// Category names that fit a group (lower case, both languages).
fn names_for(group: Group) -> &'static [&'static str] {
    match group {
        Group::Security => &["security", "sicherheit", "cyber", "it-sicherheit"],
        Group::Ai => &[
            "ki",
            "ai",
            "künstliche intelligenz",
            "artificial intelligence",
        ],
        Group::Microsoft => &["microsoft", "m365", "azure"],
        Group::Tech => &["technik", "tech", "technologie", "technology", "it"],
        Group::News => &[
            "news",
            "nachrichten",
            "allgemein",
            "general",
            "welt",
            "world",
        ],
    }
}

/// The category a new feed should go to: the one whose name fits its
/// group in the [`directory`], else the category of a source of the same
/// site (`same_site`), else the one whose name fits its [`group`], else
/// `fallback`. Only a suggestion; the user may change it.
pub fn suggest_category(
    found: &Found,
    categories: &[(i64, String)],
    same_site: Option<i64>,
    fallback: Option<i64>,
) -> Option<i64> {
    let fits = |group: Group| {
        categories.iter().find_map(|(id, name)| {
            let name = name.trim().to_lowercase();
            names_for(group)
                .iter()
                .any(|n| name == *n || name.split(|c: char| !c.is_alphanumeric()).any(|w| w == *n))
                .then_some(*id)
        })
    };
    directory::group_of(&found.url)
        .and_then(fits)
        .or(same_site)
        .or_else(|| group(found).and_then(fits))
        .or(fallback)
}

/// The host of a feed or page without `www.`: feeds of one site share it
/// (`static.winfuture.de` and `winfuture.de` do not, see [`same_site`]).
pub fn site_of(url: &str) -> String {
    host_of(url).trim_start_matches("www.").to_string()
}

/// Two addresses belong to the same site: the same host, or one host ends
/// in the other's last two labels (`static.winfuture.de`, `winfuture.de`).
pub fn same_site(a: &str, b: &str) -> bool {
    fn base(host: &str) -> String {
        let labels: Vec<&str> = host.split('.').collect();
        labels[labels.len().saturating_sub(2)..].join(".")
    }
    let (a, b) = (site_of(a), site_of(b));
    !a.is_empty() && base(&a) == base(&b)
}

/// A feed with this many entries per day drowns the others.
pub const FLOOD_PER_DAY: f64 = 40.0;

/// The feed ticked for the user: the best news feed of the site, never a
/// side feed (videos, galleries, downloads, top lists, only titles), a
/// flood only when there is nothing else – and nothing when a feed of the
/// site is already a source (`known`, one per feed; the user ticks what is
/// missing). A feed they typed themselves is ticked as long as it is new.
pub fn preselect(feeds: &[Found], known: &[bool]) -> Option<usize> {
    if known.contains(&true) {
        return None;
    }
    if let [found] = feeds
        && found.origin == Origin::Typed
    {
        return Some(0);
    }
    let pick = |flood: bool| {
        feeds.iter().position(|f| {
            side(f).is_none() && flood == f.per_day.is_some_and(|d| d >= FLOOD_PER_DAY)
        })
    };
    pick(false).or_else(|| pick(true))
}

/// A feed address without scheme, `www.` and closing slash: `http://x/feed/`
/// and `https://www.x/feed` are the same source.
pub fn same_feed(url: &str) -> String {
    let url = url.trim();
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    url.strip_prefix("www.")
        .unwrap_or(url)
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// „Hinzufügen“: stores the found source in `category_id` under `title`
/// and its entries right away (by `rules`: on the first fetch older ones
/// count as read). Returns the new source's id and how many are new.
pub fn add(
    db: &mut Db,
    category_id: i64,
    title: &str,
    found: &Found,
    rules: InsertRules,
    now: i64,
) -> Result<(i64, usize), String> {
    let id = db.add_source(category_id, title, &found.url)?;
    let added = crate::refresh::store(db, id, &found.feed, now, rules)?;
    Ok((id, added))
}

#[cfg(test)]
mod tests;
