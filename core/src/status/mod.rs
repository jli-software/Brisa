//! Status (stage 26): the health of the services the user depends on –
//! one traffic light per service, its open incidents with their last
//! update, and a short history.
//!
//! Status pages are structured data, so there is no AI here. Each platform
//! has an [`Adapter`] in its own file that names the addresses to fetch
//! and turns their answers into a [`Snapshot`]:
//!
//! - [`statuspage`]: Atlassian Statuspage (`/api/v2/summary.json`),
//! - [`incidentio`]: incident.io (`/proxy/<host>` for the components,
//!   `/api/v1/summary` for the incidents),
//! - [`instatus`]: Instatus (`/summary.json`, `/v2/components.json`),
//! - [`google`]: Google Cloud (`incidents.json`),
//! - [`azure`]: Azure (an RSS feed, empty when all is well),
//! - [`m365`]: Microsoft 365's public page (only big outages),
//! - [`feed`]: any other page with an RSS/Atom history – messages only,
//!   no light.
//!
//! More platforms (Better Stack, Statuspal, status.io, Cachet, AWS, Slack)
//! fit in as further adapters. [`detect`] finds the platform of a pasted
//! address, [`events`] decides what changed between two snapshots, and
//! [`work`] fetches the due services. Everything a page sends is untrusted
//! text: [`clean`] makes it plain and short before it is stored.

pub mod azure;
pub mod detect;
pub mod events;
pub mod feed;
pub mod google;
pub mod incidentio;
pub mod instatus;
pub mod m365;
pub mod presets;
pub mod statuspage;
pub mod store;
pub mod work;

#[cfg(test)]
mod tests;

use serde_json::Value;

use crate::fetch::Fetched;

/// The platform behind a status page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Statuspage,
    IncidentIo,
    Instatus,
    GoogleCloud,
    Azure,
    Microsoft365,
    /// Only an RSS/Atom history: messages, no light.
    Feed,
}

impl Platform {
    pub const ALL: [Platform; 7] = [
        Platform::Statuspage,
        Platform::IncidentIo,
        Platform::Instatus,
        Platform::GoogleCloud,
        Platform::Azure,
        Platform::Microsoft365,
        Platform::Feed,
    ];

    /// The name in the database and in `quellen.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Platform::Statuspage => "statuspage",
            Platform::IncidentIo => "incidentio",
            Platform::Instatus => "instatus",
            Platform::GoogleCloud => "google",
            Platform::Azure => "azure",
            Platform::Microsoft365 => "m365",
            Platform::Feed => "feed",
        }
    }

    pub fn from_key(key: &str) -> Option<Platform> {
        Platform::ALL.into_iter().find(|p| p.key() == key.trim())
    }

    /// Name for the interface (brand names).
    pub fn label(self) -> &'static str {
        match self {
            Platform::Statuspage => "Statuspage",
            Platform::IncidentIo => "incident.io",
            Platform::Instatus => "Instatus",
            Platform::GoogleCloud => "Google Cloud",
            Platform::Azure => "Azure",
            Platform::Microsoft365 => "Microsoft 365",
            Platform::Feed => "RSS/Atom",
        }
    }

    pub fn adapter(self) -> &'static dyn Adapter {
        match self {
            Platform::Statuspage => &statuspage::Statuspage,
            Platform::IncidentIo => &incidentio::IncidentIo,
            Platform::Instatus => &instatus::Instatus,
            Platform::GoogleCloud => &google::Google,
            Platform::Azure => &azure::Azure,
            Platform::Microsoft365 => &m365::Microsoft365,
            Platform::Feed => &feed::Feed,
        }
    }
}

/// How a service, a component or an incident is doing. Ordered by how bad
/// it is: a maintenance is better than a disturbance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Level {
    #[default]
    Ok,
    Maintenance,
    /// „Gestört“: slower, some errors.
    Minor,
    /// „Ausfall“: down, in part or in whole.
    Major,
}

impl Level {
    pub const ALL: [Level; 4] = [Level::Ok, Level::Maintenance, Level::Minor, Level::Major];

    pub fn key(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Maintenance => "maintenance",
            Level::Minor => "minor",
            Level::Major => "major",
        }
    }

    pub fn from_key(key: &str) -> Level {
        Level::ALL
            .into_iter()
            .find(|l| l.key() == key.trim())
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Ok => crate::t!("health.level.ok"),
            Level::Maintenance => crate::t!("health.level.maintenance"),
            Level::Minor => crate::t!("health.level.minor"),
            Level::Major => crate::t!("health.level.major"),
        }
    }

    /// A component or incident state as the platforms write it
    /// (`degraded_performance`, `PARTIALOUTAGE`, `major` …).
    pub fn parse(state: &str) -> Level {
        let s: String = state
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match s.as_str() {
            "" | "operational" | "none" | "up" | "ok" | "available" | "resolved" | "completed"
            | "postincidentreview" => Level::Ok,
            "undermaintenance"
            | "maintenance"
            | "maintenanceinprogress"
            | "inprogress"
            | "scheduled"
            | "maintenancescheduled"
            | "verifying" => Level::Maintenance,
            "degradedperformance"
            | "degraded"
            | "minor"
            | "low"
            | "hasissues"
            | "serviceinformation"
            | "notice"
            | "medium"
            | "servicedisruption"
            | "investigating"
            | "identified"
            | "monitoring" => Level::Minor,
            "partialoutage" | "majoroutage" | "fulloutage" | "major" | "critical" | "high"
            | "serviceoutage" | "outage" | "down" => Level::Major,
            _ => Level::Minor,
        }
    }
}

/// A part of a service (Statuspage calls it component: „Claude Code“,
/// „API Requests“).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Component {
    /// The platform's id; stays when the name changes.
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub level: Level,
}

/// An open incident or maintenance.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Incident {
    pub id: String,
    pub title: String,
    pub level: Level,
    /// A maintenance, not a disturbance.
    pub maintenance: bool,
    /// The newest update, plain and short.
    pub update: String,
    /// Unix seconds of the newest update.
    pub updated_at: i64,
    pub started_at: i64,
    pub url: Option<String>,
    /// Names of the affected components; empty: not said.
    pub components: Vec<String>,
}

/// An entry of a status history feed ([`feed`], Azure): a message without
/// a light.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub id: String,
    pub title: String,
    pub at: i64,
    pub url: Option<String>,
}

/// What a status page says right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    /// The page's own name, if it says (for a new service).
    pub name: Option<String>,
    pub components: Vec<Component>,
    /// Open incidents and maintenances in progress.
    pub incidents: Vec<Incident>,
    /// Only [`Platform::Feed`]: the newest entries.
    pub messages: Vec<Message>,
    /// The page has a light (not a bare feed).
    pub has_light: bool,
}

impl Snapshot {
    /// The service's light: the worst of its components and open incidents.
    pub fn level(&self) -> Level {
        let components = self.components.iter().map(|c| c.level);
        let incidents = self.incidents.iter().map(|i| {
            if i.maintenance {
                Level::Maintenance
            } else {
                i.level
            }
        });
        components.chain(incidents).max().unwrap_or_default()
    }
}

/// One platform: which addresses to fetch for a page, and how to read
/// their answers.
pub trait Adapter: Sync {
    /// The addresses to fetch for the page at `base` (`https://host`, for
    /// [`Platform::Feed`] the feed itself). The first is required; a later
    /// one may fail (then [`Adapter::parse`] gets `None` for it).
    fn endpoints(&self, base: &str) -> Vec<String>;

    /// Reads the answers, in the order of [`Adapter::endpoints`].
    fn parse(&self, base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String>;
}

/// `https://host` of an address (scheme and host, nothing else).
pub fn base_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    let host = u.host_str()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    Some(match u.port() {
        Some(port) => format!("{}://{host}:{port}", u.scheme()),
        None => format!("{}://{host}", u.scheme()),
    })
}

/// The host of `base`, for incident.io's `/proxy/<host>`.
pub fn host_of(base: &str) -> String {
    url::Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default()
}

/// Untrusted text of a page made plain: HTML to text, no control
/// characters, whitespace folded, at most `max` characters (with „…“).
pub fn clean(text: &str, max: usize) -> String {
    let plain = if text.contains('<') || text.contains("&") {
        crate::html::to_text(text)
    } else {
        text.to_string()
    };
    let folded: String = plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    if folded.chars().count() <= max {
        return folded;
    }
    let mut cut: String = folded.chars().take(max.saturating_sub(1)).collect();
    if let Some(space) = cut.rfind(' ').filter(|i| *i > max / 2) {
        cut.truncate(space);
    }
    format!("{}…", cut.trim_end_matches([',', '.', ':', ';', ' ']))
}

/// Unix seconds of an RFC 3339 time (`2026-12-14T17:27:34.103Z`).
pub fn time(value: &Value) -> i64 {
    value
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|t| t.timestamp())
        .unwrap_or(0)
}

/// A JSON answer, or an error that names the page.
pub(crate) fn json(answer: Option<&Fetched>) -> Result<Value, String> {
    let fetched = answer.ok_or_else(|| crate::t!("health.error.no_answer").to_string())?;
    serde_json::from_slice(&fetched.body)
        .map_err(|_| crate::t!("health.error.not_json").to_string())
}

/// A string field, trimmed; empty when missing.
pub(crate) fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Longest title Brisa keeps.
pub const TITLE_MAX: usize = 140;
/// Longest update text Brisa keeps.
pub const UPDATE_MAX: usize = 280;
