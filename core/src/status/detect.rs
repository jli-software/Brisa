//! Which platform is behind a pasted address (stage 26).
//!
//! In this order: a preset or a known host, the answer's headers
//! (`x-statuspage-version`, incident.io in the CSP), traces in the HTML,
//! the known API paths tried one by one, and last the ordinary feed search
//! (any page with an RSS/Atom history). Redirects are followed and the
//! final host is kept (status.anthropic.com → status.claude.com). The
//! decisions are pure functions; [`find`] does the fetching around them.

use super::{Platform, Snapshot, base_of, presets};
use crate::fetch::{FetchFn, Fetched, Kind};

/// A status page Brisa can follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub platform: Platform,
    /// `https://host`; for [`Platform::Feed`] the feed's address.
    pub base: String,
    pub name: String,
    pub snapshot: Snapshot,
}

/// Hosts whose platform Brisa knows without asking.
pub fn known_host(host: &str) -> Option<Platform> {
    let host = host.trim_start_matches("www.");
    Some(match host {
        "status.cloud.google.com" => Platform::GoogleCloud,
        "azure.status.microsoft" | "status.azure.com" | "azure.status.microsoft.com" => {
            Platform::Azure
        }
        "status.cloud.microsoft" => Platform::Microsoft365,
        _ => return None,
    })
}

/// The platform an answer gives away by its headers or its HTML.
pub fn from_answer(headers: &[(String, String)], body: &[u8]) -> Option<Platform> {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.to_ascii_lowercase())
    };
    if header("x-statuspage-version").is_some() {
        return Some(Platform::Statuspage);
    }
    if header("content-security-policy")
        .is_some_and(|csp| csp.contains("incident.io") || csp.contains("incident-io"))
    {
        return Some(Platform::IncidentIo);
    }
    // Only the head and a little more: enough for the traces.
    let start = &body[..body.len().min(400_000)];
    let html = String::from_utf8_lossy(start).to_ascii_lowercase();
    if html.contains("statuspage.incident.io")
        || html.contains("incident-io-status-page")
        || html.contains("<generator>incident.io</generator>")
    {
        return Some(Platform::IncidentIo);
    }
    if html.contains("cdn.statuspage.io") || html.contains("statuspage.io/") {
        return Some(Platform::Statuspage);
    }
    if html.contains("instatus.com") || html.contains("instatus-") {
        return Some(Platform::Instatus);
    }
    None
}

/// Paths tried when nothing gave the platform away, in this order.
pub const TRIED: [Platform; 3] = [
    Platform::IncidentIo,
    Platform::Statuspage,
    Platform::Instatus,
];

/// Fetches the page's endpoints and reads them; the first must answer.
pub fn load(platform: Platform, base: &str, fetch: &FetchFn) -> Result<Snapshot, String> {
    let answers = fetch_all(platform, base, fetch)?;
    platform.adapter().parse(base, &answers)
}

/// The answers of a page's endpoints; `Err` if the first failed.
pub fn fetch_all(
    platform: Platform,
    base: &str,
    fetch: &FetchFn,
) -> Result<Vec<Option<Fetched>>, String> {
    let mut out = Vec::new();
    for (i, url) in platform.adapter().endpoints(base).iter().enumerate() {
        match fetch(url, Kind::Status) {
            Ok(f) => out.push(Some(f)),
            Err(e) if i == 0 => return Err(e),
            Err(_) => out.push(None),
        }
    }
    Ok(out)
}

/// Is a snapshot something (components, incidents or messages)?
fn useful(s: &Snapshot) -> bool {
    !s.components.is_empty() || !s.incidents.is_empty() || !s.messages.is_empty()
}

/// Finds the status page behind `input`.
pub fn find(input: &str, fetch: &FetchFn) -> Result<Found, String> {
    let url = crate::discover::normalize(input)?;
    if crate::links::is_local(&url) {
        return Err(crate::t!("health.error.local").into());
    }
    let done = |platform: Platform, base: String, snapshot: Snapshot| {
        let name = presets::by_base(&base)
            .map(|p| p.name.to_string())
            .or_else(|| snapshot.name.clone())
            .unwrap_or_else(|| super::host_of(&base));
        Found {
            platform,
            base,
            name,
            snapshot,
        }
    };
    let typed_base = base_of(&url).ok_or_else(|| crate::t!("error.only_http").to_string())?;
    if let Some(p) = presets::by_base(&typed_base) {
        let snapshot = load(p.platform, p.base, fetch)?;
        return Ok(done(p.platform, p.base.to_string(), snapshot));
    }
    if let Some(platform) = known_host(&super::host_of(&typed_base)) {
        let snapshot = load(platform, &typed_base, fetch)?;
        return Ok(done(platform, typed_base, snapshot));
    }
    let page = fetch(&url, Kind::Status)?;
    let final_url = page.final_url.clone().unwrap_or_else(|| url.clone());
    let base = base_of(&final_url).unwrap_or(typed_base);
    if let Some(p) = presets::by_base(&base) {
        let snapshot = load(p.platform, p.base, fetch)?;
        return Ok(done(p.platform, p.base.to_string(), snapshot));
    }
    // A feed pasted directly.
    if let Ok(parsed) = crate::feed::parse(&page.body, &final_url)
        && !parsed.items.is_empty()
        && !looks_like_html(&page)
    {
        let snapshot = load(Platform::Feed, &final_url, fetch)?;
        return Ok(done(Platform::Feed, final_url, snapshot));
    }
    let mut order: Vec<Platform> = Vec::new();
    if let Some(p) = known_host(&super::host_of(&base)).or(from_answer(&page.headers, &page.body)) {
        order.push(p);
    }
    for p in TRIED {
        if !order.contains(&p) {
            order.push(p);
        }
    }
    for platform in order {
        if let Ok(snapshot) = load(platform, &base, fetch)
            && useful(&snapshot)
        {
            return Ok(done(platform, base, snapshot));
        }
    }
    // Last: the page's history feed.
    for path in ["/history.atom", "/history.rss", "/feed.rss", "/rss"] {
        let feed = format!("{base}{path}");
        if let Ok(snapshot) = load(Platform::Feed, &feed, fetch)
            && useful(&snapshot)
        {
            return Ok(done(Platform::Feed, feed, snapshot));
        }
    }
    let found = crate::discover::probe(&final_url, fetch)
        .map_err(|_| crate::t!("health.error.unknown_page").to_string())?;
    let snapshot = load(Platform::Feed, &found.url, fetch)?;
    Ok(done(Platform::Feed, found.url, snapshot))
}

fn looks_like_html(page: &Fetched) -> bool {
    page.content_type
        .as_deref()
        .is_some_and(|c| c.contains("html"))
}
