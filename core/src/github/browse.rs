//! „Stöbern“ (stage 25): many fresh, popular projects in areas – AI
//! agents, skills and MCP servers, frameworks and models, tools,
//! self-hosted services and apps – not only programs to install.
//!
//! The source is GitHub's search API without a key: one search per topic
//! (`topic:mcp created:>… stars:>…`, the most stars first). GitHub allows
//! 10 searches a minute without a key and no `OR` between topics, so
//! Brisa asks one topic at a time, at least [`SEARCH_GAP`] seconds apart,
//! each topic at most every [`BROWSE_EVERY`] seconds, and only while the
//! area is open. Only projects created in the last [`FRESH_DAYS`] days
//! with at least [`MIN_STARS`] stars come: new and popular, not the same
//! old giants every time.
//!
//! Which area a project belongs to is decided by code, from its topics
//! ([`area_of`]), else its description; the AI only for the unclear ones
//! (in the same request as its short title).

use serde::Deserialize;

use super::Listed;

/// Projects created at most this many days ago.
pub const FRESH_DAYS: i64 = 90;
/// Fewest stars a project needs.
pub const MIN_STARS: u32 = 100;
/// Results per search (GitHub's most).
pub const PER_PAGE: u32 = 100;
/// Seconds between two searches (10 a minute without a key).
pub const SEARCH_GAP: i64 = 7;
/// A topic is searched again after this long.
pub const BROWSE_EVERY: i64 = 12 * 3_600;
/// A project no search found for this long leaves „Stöbern“.
pub const FORGET_AFTER: i64 = 14 * 86_400;

/// An area of „Stöbern“.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Area {
    Agents,
    Skills,
    Frameworks,
    Tools,
    SelfHosted,
    Apps,
}

impl Area {
    pub const ALL: [Area; 6] = [
        Area::Agents,
        Area::Skills,
        Area::Frameworks,
        Area::Tools,
        Area::SelfHosted,
        Area::Apps,
    ];

    /// The name in the database, the settings and the AI's answer.
    pub fn key(self) -> &'static str {
        match self {
            Area::Agents => "agents",
            Area::Skills => "skills",
            Area::Frameworks => "frameworks",
            Area::Tools => "tools",
            Area::SelfHosted => "selfhosted",
            Area::Apps => "apps",
        }
    }

    pub fn from_key(key: &str) -> Option<Area> {
        Area::ALL.into_iter().find(|a| a.key() == key.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Area::Agents => crate::t!("github.area.agents"),
            Area::Skills => crate::t!("github.area.skills"),
            Area::Frameworks => crate::t!("github.area.frameworks"),
            Area::Tools => crate::t!("github.area.tools"),
            Area::SelfHosted => crate::t!("github.area.selfhosted"),
            Area::Apps => crate::t!("github.area.apps"),
        }
    }

    /// The topics that say „this area“ (GitHub's topic names).
    pub fn topics(self) -> &'static [&'static str] {
        match self {
            Area::Agents => &[
                "ai-agents",
                "ai-agent",
                "agents",
                "agent",
                "autonomous-agents",
                "llm-agent",
                "llm-agents",
                "agentic",
                "agentic-ai",
                "multi-agent",
                "coding-agent",
                "coding-agents",
                "ai-assistant",
                "computer-use",
                "browser-agent",
            ],
            Area::Skills => &[
                "mcp",
                "mcp-server",
                "mcp-servers",
                "model-context-protocol",
                "claude-skills",
                "agent-skills",
                "agent-skill",
                "skills",
                "skill",
                "claude-code-skills",
                "claude-code-plugin",
                "claude-code-plugins",
                "mcp-client",
            ],
            Area::Frameworks => &[
                "llm",
                "llms",
                "inference",
                "machine-learning",
                "deep-learning",
                "transformers",
                "transformer",
                "framework",
                "pytorch",
                "rag",
                "fine-tuning",
                "llm-inference",
                "diffusion",
                "reinforcement-learning",
                "sdk",
                "library",
                "model",
                "models",
            ],
            Area::Tools => &[
                "cli",
                "developer-tools",
                "devtools",
                "terminal",
                "tui",
                "command-line",
                "command-line-tool",
                "cli-tool",
                "productivity",
                "neovim",
                "vscode-extension",
                "git",
            ],
            Area::SelfHosted => &[
                "self-hosted",
                "selfhosted",
                "self-hosting",
                "homelab",
                "docker-compose",
            ],
            Area::Apps => &[
                "desktop-app",
                "desktop-application",
                "desktop",
                "tauri",
                "tauri-app",
                "electron",
                "electron-app",
                "android",
                "android-app",
                "ios",
                "ios-app",
                "macos",
                "macos-app",
                "mobile-app",
                "flutter",
                "swiftui",
            ],
        }
    }

    /// Words of a description that say „this area“ when no topic does.
    fn words(self) -> &'static [&'static str] {
        match self {
            Area::Agents => &["agent", "agents", "agentic", "assistant"],
            Area::Skills => &["mcp", "skill", "skills"],
            Area::Frameworks => &[
                "framework",
                "library",
                "sdk",
                "model",
                "models",
                "llm",
                "llms",
                "inference",
                "training",
            ],
            Area::Tools => &["cli", "terminal", "command-line", "tui", "tool"],
            Area::SelfHosted => &["self-hosted", "selfhosted", "homelab"],
            Area::Apps => &["app", "desktop", "android", "ios", "macos", "iphone"],
        }
    }
}

/// The searches, one topic each, the strongest topic of every area first
/// (so every area has projects after the first round). Measured
/// 14.12.2026: these 17 bring well over 60 fresh projects per area;
/// `framework`, `devtools`, `ios`, `tauri`, `agent`, `mcp-server` and
/// `claude-skills` added little beyond them.
pub const QUERIES: &[(Area, &str)] = &[
    (Area::Agents, "ai-agents"),
    (Area::Skills, "mcp"),
    (Area::Frameworks, "llm"),
    (Area::Tools, "cli"),
    (Area::SelfHosted, "self-hosted"),
    (Area::Apps, "desktop-app"),
    (Area::Skills, "agent-skills"),
    (Area::Agents, "ai-agent"),
    (Area::Frameworks, "machine-learning"),
    (Area::Tools, "developer-tools"),
    (Area::SelfHosted, "homelab"),
    (Area::Apps, "macos"),
    (Area::Frameworks, "inference"),
    (Area::Tools, "tui"),
    (Area::SelfHosted, "selfhosted"),
    (Area::Apps, "android"),
    (Area::Tools, "terminal"),
];

/// Most projects per area (the most stars stay): pictures and short
/// titles for more would take long and say little more.
pub const PER_AREA: usize = 60;

/// The search for `topic`: projects created in the last [`FRESH_DAYS`]
/// days with at least [`MIN_STARS`] stars, the most stars first.
pub fn url(topic: &str, now: i64) -> String {
    let since = chrono::DateTime::from_timestamp(now - FRESH_DAYS * 86_400, 0)
        .unwrap_or_default()
        .format("%Y-%m-%d");
    format!(
        "https://api.github.com/search/repositories?q=topic:{topic}+created:%3E{since}\
         +stars:%3E%3D{MIN_STARS}&sort=stars&order=desc&per_page={PER_PAGE}"
    )
}

/// A project a search found, with what the search already says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub listed: Listed,
    pub topics: Vec<String>,
    pub created: Option<i64>,
    pub website: Option<String>,
    pub license: Option<String>,
    /// The owner's avatar: the tile's picture until the page is read.
    pub avatar: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Owner {
    #[serde(default)]
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct License {
    #[serde(default)]
    spdx_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    full_name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    stargazers_count: u64,
    #[serde(default)]
    forks_count: u64,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    fork: bool,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    license: Option<License>,
    #[serde(default)]
    owner: Option<Owner>,
}

/// The projects of a search answer, in its order: no forks, nothing
/// archived, no adult content, valid names only.
pub fn parse(json: &[u8]) -> Result<Vec<Found>, String> {
    let answer: Answer =
        serde_json::from_slice(json).map_err(|e| crate::t!("github.bad_answer", error = e))?;
    Ok(answer
        .items
        .into_iter()
        .filter(|i| !i.archived && !i.fork && super::valid_name(&i.full_name).is_some())
        .filter_map(|i| {
            let topics: Vec<String> = i
                .topics
                .into_iter()
                .filter(|t| {
                    t.len() <= 50 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                })
                .take(12)
                .collect();
            let description = crate::html::to_line(i.description.as_deref().unwrap_or(""));
            if super::adult(&format!(
                "{} {} {}",
                i.full_name,
                description,
                topics.join(" ")
            )) {
                return None;
            }
            let avatar = i
                .owner
                .and_then(|o| o.avatar_url)
                .filter(|a| a.starts_with("https://avatars.githubusercontent.com/"));
            Some(Found {
                listed: Listed {
                    name: i.full_name,
                    description,
                    language: i.language.filter(|l| !l.is_empty()),
                    stars: i.stargazers_count,
                    forks: i.forks_count,
                    gained: 0,
                },
                topics,
                created: i
                    .created_at
                    .as_deref()
                    .and_then(|c| chrono::DateTime::parse_from_rfc3339(c).ok())
                    .map(|c| c.timestamp()),
                website: i
                    .homepage
                    .as_deref()
                    .map(str::trim)
                    .filter(|h| !h.is_empty())
                    .and_then(crate::links::safe_link),
                license: i
                    .license
                    .and_then(|l| {
                        l.spdx_id
                            .filter(|s| !s.is_empty() && s != "NOASSERTION")
                            .or(l.name)
                    })
                    .filter(|l| !l.is_empty()),
                avatar,
            })
        })
        .collect())
}

/// The area of a project, by code: the area with the most matching
/// topics (ties: the order of [`Area::ALL`] after skills and agents),
/// else words of its description and name. `None`: unclear – the AI
/// decides.
pub fn area_of(topics: &[String], description: &str, name: &str) -> Option<Area> {
    // Specific before general: an MCP server for agents is a skill, an
    // agent with a desktop app is an agent.
    const ORDER: [Area; 6] = [
        Area::Skills,
        Area::Agents,
        Area::SelfHosted,
        Area::Apps,
        Area::Tools,
        Area::Frameworks,
    ];
    let lower: Vec<String> = topics.iter().map(|t| t.to_ascii_lowercase()).collect();
    let mut best: Option<(Area, usize)> = None;
    for area in ORDER {
        let n = area
            .topics()
            .iter()
            .filter(|t| lower.iter().any(|l| l == *t))
            .count();
        if n > 0 && best.is_none_or(|(_, m)| n > m) {
            best = Some((area, n));
        }
    }
    if let Some((area, _)) = best {
        return Some(area);
    }
    let text = format!(
        "{} {}",
        name.rsplit('/').next().unwrap_or(name),
        description
    )
    .to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    if text.contains("model context protocol") {
        return Some(Area::Skills);
    }
    if text.contains("self-host") {
        return Some(Area::SelfHosted);
    }
    ORDER
        .into_iter()
        .find(|area| area.words().iter().any(|w| words.contains(w)))
}

/// Mixes `items` for the wall: a random order where popular projects
/// tend to come earlier (weighted by `weight`, ≥ 0), the same for the
/// same `seed`. Each item's place comes from its `name` and the seed, so
/// a project found later slots in without moving the others around.
/// „Neu mischen“ takes a new seed.
pub fn mix<T>(
    items: Vec<T>,
    name: impl Fn(&T) -> &str,
    weight: impl Fn(&T) -> f64,
    seed: u64,
) -> Vec<T> {
    let mut keyed: Vec<(f64, T)> = items
        .into_iter()
        .map(|item| {
            // FNV-1a of the name, then splitmix64 with the seed.
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in name(&item).to_lowercase().bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            let mut z = h ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let u = ((z >> 11) as f64 + 1.0) / ((1u64 << 53) as f64 + 1.0);
            let w = weight(&item).max(0.01);
            // Efraimidis–Spirakis: u^(1/w), the largest first.
            (u.powf(1.0 / w), item)
        })
        .collect();
    keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
    keyed.into_iter().map(|(_, item)| item).collect()
}

/// How much a project weighs in [`mix`]: grows slowly with its stars.
pub fn weight(stars: u64) -> f64 {
    ((stars.max(1) as f64).ln() - 3.0).max(1.0)
}
