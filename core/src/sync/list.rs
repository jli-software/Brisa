//! `quellen.toml`: the categories in their order, each with its sources.
//!
//! ```toml
//! format = 1
//!
//! [[category]]
//! name = "Security"
//!
//! [[category.source]]
//! title = "heise Security"
//! url = "https://www.heise.de/security/rss/news-atom.xml"
//! interval_min = 30
//! priority = "high"
//! ```
//!
//! `priority` (stage 9) is left out when normal; a version without it
//! keeps it as an unknown field.
//!
//! Followed GitHub projects (stage 24), `level` left out when „Wichtige“:
//!
//! ```toml
//! [[github]]
//! repo = "zed-industries/zed"
//! level = "major"
//! ```
//!
//! The saved GitHub projects of stage 25 (`[[github_saved]]`) became the
//! color red (stage 28, synced in `farben/`, see `super::colors`). The list
//! stays in the file as one of an unknown version, for devices before
//! 0.21; a project there without any color history here becomes red
//! (as old as possible, so every real change wins).
//!
//! Status services (stage 26), `muted` left out when empty:
//!
//! ```toml
//! [[status]]
//! url = "https://www.githubstatus.com"
//! platform = "statuspage"
//! muted = ["Codespaces"]
//! ```
//!
//! A ticker source has `ticker = true` (stage 26).
//!
//! Followed makers of Entwickler (stage 27), `off` = switched off
//! channels, left out when empty; a page the user added has its address
//! in `vendor` and its `format`:
//!
//! ```toml
//! [[dev]]
//! vendor = "openai"
//! off = ["forum"]
//!
//! [[dev]]
//! vendor = "site:https://example.com/changelog.md"
//! name = "Example"
//! format = "changelog"
//! ```
//!
//! Lists of later versions at the top (`extra`) stay as they are, so a
//! new kind of list survives an older device (since stage 25; 0.18 and
//! older drop them).
//!
//! Style, „Worauf achten“ and „Nur Betroffenes zeigen“ of a category live
//! in `einstellungen.toml` (as in `settings.toml`). Fields this version does
//! not know stay as they are (`extra`). What comes from the folder is
//! foreign data: names are cleaned, only `http`/`https` feeds pass, the
//! counts are limited.

use std::collections::{HashMap, HashSet};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::{self, Db};
use crate::settings::{MAX_INTERVAL_MIN, MIN_INTERVAL_MIN};
use crate::sources::Priority;

/// Most categories and sources a `quellen.toml` may bring.
pub const MAX_CATEGORIES: usize = 200;
pub const MAX_SOURCES: usize = 2_000;
/// Most followed GitHub projects.
pub const MAX_GITHUB: usize = 500;
/// Most saved GitHub projects taken from an older device.
pub const MAX_SAVED: usize = 2_000;
/// Most status services.
pub const MAX_STATUS: usize = 200;
/// Most muted components of one service.
pub const MAX_MUTED: usize = 200;
/// Most followed makers (Entwickler).
pub const MAX_DEV: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceList {
    #[serde(default, rename = "category", skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<CategoryEntry>,
    /// Followed GitHub projects (stage 24).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub github: Vec<GithubEntry>,
    /// Status services (stage 26).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status: Vec<StatusEntry>,
    /// Followed makers (stage 27).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dev: Vec<DevEntry>,
    /// Lists of later versions.
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// A followed maker (Entwickler).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DevEntry {
    /// [`crate::dev::presets::Vendor::key`] or `site:<address>`.
    pub vendor: String,
    /// Its name as shown (a page the user added).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Keys of switched off channels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    /// [`crate::dev::Format::key`] of a page the user added.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub format: String,
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// A status service.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusEntry {
    /// `https://host` (for a feed: the feed).
    pub url: String,
    /// [`crate::status::Platform::key`].
    pub platform: String,
    /// Its name as shown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Muted component names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted: Vec<String>,
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// A followed GitHub project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GithubEntry {
    /// `owner/name`.
    pub repo: String,
    /// [`crate::github::Level::key`]; none: „Wichtige“.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl GithubEntry {
    pub fn level(&self) -> crate::github::Level {
        self.level
            .as_deref()
            .and_then(crate::github::Level::from_key)
            .unwrap_or_default()
    }
}

/// How a level is written: „Wichtige“ is left out.
pub fn level_entry(level: crate::github::Level) -> Option<String> {
    (level != crate::github::Level::default()).then(|| level.key().to_string())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CategoryEntry {
    pub name: String,
    #[serde(default, rename = "source", skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceEntry>,
    /// Fields of a later version.
    #[serde(flatten)]
    pub extra: toml::Table,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceEntry {
    pub title: String,
    pub url: String,
    /// Own refresh interval in minutes; none: the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_min: Option<i64>,
    /// Room on the start view: `"high"` or `"low"`; none: normal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// A ticker source (stage 26); left out when not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ticker: bool,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl SourceEntry {
    /// The priority; missing or unknown: normal.
    pub fn priority(&self) -> Priority {
        self.priority
            .as_deref()
            .and_then(Priority::from_key)
            .unwrap_or_default()
    }
}

/// How a priority is written: normal is left out.
pub fn priority_entry(priority: Priority) -> Option<String> {
    (priority != Priority::Normal).then(|| priority.key().to_string())
}

/// A category as this version compares it: name and (title, URL,
/// interval, priority, ticker) of each source.
pub type PlainCategory = (String, Vec<(String, String, Option<i64>, Priority, bool)>);

/// What this version compares: the categories, the followed projects
/// with their level, the status services (URL, platform, muted) and the
/// makers of Entwickler (key, switched-off channels).
pub type Plain = (
    Vec<PlainCategory>,
    Vec<(String, crate::github::Level)>,
    Vec<(String, String, Vec<String>)>,
    Vec<(String, Vec<String>)>,
);

impl SourceList {
    /// From the file's table (without `format`); unusable entries become
    /// problems, the rest stays.
    pub fn from_table(table: toml::Table, problems: &mut Vec<String>) -> Result<Self, String> {
        let list: SourceList = toml::Value::Table(table)
            .try_into()
            .map_err(|e: toml::de::Error| e.message().to_string())?;
        Ok(list.sanitized(problems))
    }

    /// Names cleaned, only http/https, no duplicates, limited counts.
    pub fn sanitized(self, problems: &mut Vec<String>) -> Self {
        let mut out: Vec<CategoryEntry> = Vec::new();
        let mut urls: HashSet<String> = HashSet::new();
        let mut sources = 0;
        for category in self.categories {
            let Ok(name) = db::clean_name(&category.name) else {
                problems.push(crate::t!("sync.category_without_name").into());
                continue;
            };
            let ix = match out
                .iter()
                .position(|c| c.name.to_lowercase() == name.to_lowercase())
            {
                Some(ix) => ix,
                None if out.len() >= MAX_CATEGORIES => {
                    problems.push(crate::t!("sync.too_many_categories", max = MAX_CATEGORIES));
                    break;
                }
                None => {
                    out.push(CategoryEntry {
                        name,
                        sources: Vec::new(),
                        extra: category.extra,
                    });
                    out.len() - 1
                }
            };
            for source in category.sources {
                let Some(url) = crate::links::safe_link(source.url.trim()) else {
                    problems.push(crate::t!(
                        "sync.source_not_http",
                        source = source.title.trim()
                    ));
                    continue;
                };
                if !urls.insert(url.clone()) {
                    continue;
                }
                if sources >= MAX_SOURCES {
                    problems.push(crate::t!("sync.too_many_sources", max = MAX_SOURCES));
                    break;
                }
                let title = db::clean_name(&source.title).unwrap_or_else(|_| {
                    url::Url::parse(&url)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_string))
                        .unwrap_or_else(|| url.clone())
                });
                let interval_min = source.interval_min.filter(|m| {
                    (i64::from(MIN_INTERVAL_MIN)..=i64::from(MAX_INTERVAL_MIN)).contains(m)
                });
                let priority = priority_entry(source.priority());
                out[ix].sources.push(SourceEntry {
                    title,
                    url,
                    interval_min,
                    priority,
                    ticker: source.ticker,
                    extra: source.extra,
                });
                sources += 1;
            }
        }
        let mut github: Vec<GithubEntry> = Vec::new();
        let mut repos: HashSet<String> = HashSet::new();
        for entry in self.github {
            let Some(repo) = crate::github::valid_name(entry.repo.trim()) else {
                problems.push(crate::t!("sync.github_not_repo", repo = entry.repo.trim()));
                continue;
            };
            if !repos.insert(repo.to_lowercase()) {
                continue;
            }
            if github.len() >= MAX_GITHUB {
                problems.push(crate::t!("sync.too_many_github", max = MAX_GITHUB));
                break;
            }
            let level = level_entry(entry.level());
            github.push(GithubEntry {
                repo,
                level,
                extra: entry.extra,
            });
        }
        let mut status: Vec<StatusEntry> = Vec::new();
        for entry in self.status {
            let platform = crate::status::Platform::from_key(entry.platform.trim());
            let url = crate::links::safe_link(entry.url.trim())
                .filter(|u| !crate::links::is_local(u))
                .map(|u| match platform {
                    Some(crate::status::Platform::Feed) | None => u,
                    Some(_) => crate::status::base_of(&u).unwrap_or(u),
                });
            let (Some(url), Some(platform)) = (url, platform) else {
                problems.push(crate::t!("sync.status_not_page", url = entry.url.trim()));
                continue;
            };
            if status.iter().any(|s| s.url == url) {
                continue;
            }
            if status.len() >= MAX_STATUS {
                problems.push(crate::t!("sync.too_many_status", max = MAX_STATUS));
                break;
            }
            let mut muted: Vec<String> = Vec::new();
            for m in entry.muted {
                let m = crate::status::clean(&m, crate::status::TITLE_MAX);
                if !m.is_empty()
                    && muted.len() < MAX_MUTED
                    && !muted.iter().any(|o| o.eq_ignore_ascii_case(&m))
                {
                    muted.push(m);
                }
            }
            muted.sort_by_key(|m| m.to_lowercase());
            status.push(StatusEntry {
                url,
                platform: platform.key().to_string(),
                name: crate::status::clean(&entry.name, crate::status::TITLE_MAX),
                muted,
                extra: entry.extra,
            });
        }
        let mut dev: Vec<DevEntry> = Vec::new();
        for entry in self.dev {
            let key = entry.vendor.trim().to_string();
            let known = crate::dev::presets::vendor(&key).is_some();
            let site = crate::dev::presets::custom_url(&key)
                .and_then(crate::links::safe_link)
                .filter(|u| !crate::links::is_local(u));
            let format = crate::dev::Format::from_key(&entry.format);
            let vendor = match (known, &site, format) {
                (true, _, _) => key,
                (false, Some(url), Some(_)) => crate::dev::presets::custom_key(url),
                _ => {
                    problems.push(crate::t!("sync.dev_unknown", vendor = key));
                    continue;
                }
            };
            if dev.iter().any(|d| d.vendor == vendor) {
                continue;
            }
            if dev.len() >= MAX_DEV {
                problems.push(crate::t!("sync.too_many_dev", max = MAX_DEV));
                break;
            }
            let mut off: Vec<String> = entry
                .off
                .iter()
                .map(|k| crate::status::clean(k, 60))
                .filter(|k| !k.is_empty())
                .collect();
            off.sort();
            off.dedup();
            off.truncate(50);
            dev.push(DevEntry {
                name: if known {
                    String::new()
                } else {
                    crate::status::clean(&entry.name, crate::status::TITLE_MAX)
                },
                format: if known {
                    String::new()
                } else {
                    format.map(|f| f.key().to_string()).unwrap_or_default()
                },
                vendor,
                off,
                extra: entry.extra,
            });
        }
        SourceList {
            categories: out,
            github,
            status,
            dev,
            // `format` is the file's own line.
            extra: self
                .extra
                .into_iter()
                .filter(|(k, _)| k != "format")
                .collect(),
        }
    }

    /// The file's text: `format` first, then the categories.
    pub fn to_text(&self) -> String {
        let body = toml::to_string(self).unwrap_or_default();
        format!(
            "# Brisa: Kategorien und Quellen, auf allen Geräten gleich.\n\
             # Brisa: categories and sources, the same on every device.\n\
             # Von Hand änderbar / may be edited by hand.\n\
             format = {}\n\n{body}",
            super::FORMAT
        )
    }

    /// Without the fields of later versions: what this version compares.
    pub fn plain(&self) -> Plain {
        let github = self
            .github
            .iter()
            .map(|g| (g.repo.to_lowercase(), g.level()))
            .collect();
        let categories = self
            .categories
            .iter()
            .map(|c| {
                (
                    c.name.clone(),
                    c.sources
                        .iter()
                        .map(|s| {
                            (
                                s.title.clone(),
                                s.url.clone(),
                                s.interval_min,
                                s.priority(),
                                s.ticker,
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        let status = self
            .status
            .iter()
            .map(|s| (s.url.clone(), s.platform.clone(), s.muted.clone()))
            .collect();
        let dev = self
            .dev
            .iter()
            .map(|d| {
                let mut off = d.off.clone();
                off.sort();
                (d.vendor.clone(), off)
            })
            .collect();
        (categories, github, status, dev)
    }

    /// The categories and sources in the database, in their order. Fields
    /// of later versions come from `keep` (the last synced list).
    pub fn from_db(db: &Db, keep: &SourceList) -> rusqlite::Result<SourceList> {
        let cat_extra: HashMap<String, &toml::Table> = keep
            .categories
            .iter()
            .map(|c| (c.name.to_lowercase(), &c.extra))
            .collect();
        let src_extra: HashMap<&str, &toml::Table> = keep
            .categories
            .iter()
            .flat_map(|c| c.sources.iter().map(|s| (s.url.as_str(), &s.extra)))
            .collect();
        let sources = db.sources()?;
        let categories = db
            .categories()?
            .into_iter()
            .map(|c| CategoryEntry {
                extra: cat_extra
                    .get(&c.name.to_lowercase())
                    .map(|t| (*t).clone())
                    .unwrap_or_default(),
                sources: sources
                    .iter()
                    .filter(|s| s.category_id == c.id)
                    .map(|s| SourceEntry {
                        title: s.title.clone(),
                        url: s.url.clone(),
                        interval_min: s.interval_min,
                        priority: priority_entry(s.priority),
                        ticker: s.ticker,
                        extra: src_extra
                            .get(s.url.as_str())
                            .map(|t| (*t).clone())
                            .unwrap_or_default(),
                    })
                    .collect(),
                name: c.name,
            })
            .collect();
        let gh_extra: HashMap<String, &toml::Table> = keep
            .github
            .iter()
            .map(|g| (g.repo.to_lowercase(), &g.extra))
            .collect();
        let github = db
            .gh_follows()?
            .into_iter()
            .map(|f| GithubEntry {
                level: level_entry(f.level),
                extra: gh_extra
                    .get(&f.name.to_lowercase())
                    .map(|t| (*t).clone())
                    .unwrap_or_default(),
                repo: f.name,
            })
            .collect();
        let status_extra: HashMap<&str, &toml::Table> = keep
            .status
            .iter()
            .map(|s| (s.url.as_str(), &s.extra))
            .collect();
        let status = db
            .status_services()?
            .into_iter()
            .map(|s| StatusEntry {
                extra: status_extra
                    .get(s.url.as_str())
                    .map(|t| (*t).clone())
                    .unwrap_or_default(),
                platform: s.platform.key().to_string(),
                name: s.name,
                muted: s.muted,
                url: s.url,
            })
            .collect();
        let dev_extra: HashMap<&str, &toml::Table> = keep
            .dev
            .iter()
            .map(|d| (d.vendor.as_str(), &d.extra))
            .collect();
        let channels = db.dev_channels()?;
        let dev = db
            .dev_vendors()?
            .into_iter()
            .map(|v| {
                let mine: Vec<&crate::dev::store::Channel> =
                    channels.iter().filter(|c| c.vendor_id == v.id).collect();
                let custom = v.custom_url().is_some();
                let mut off: Vec<String> = mine
                    .iter()
                    .filter(|c| c.off)
                    .map(|c| c.key.clone())
                    .collect();
                off.sort();
                DevEntry {
                    extra: dev_extra
                        .get(v.key.as_str())
                        .map(|t| (*t).clone())
                        .unwrap_or_default(),
                    name: if custom {
                        v.name.clone()
                    } else {
                        String::new()
                    },
                    format: if custom {
                        mine.first()
                            .map(|c| c.format.key().to_string())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    },
                    off,
                    vendor: v.key,
                }
            })
            .collect();
        Ok(SourceList {
            categories,
            github,
            status,
            dev,
            extra: keep.extra.clone(),
        })
    }
}

/// What applying a list to the database did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub changed: bool,
    /// Categories renamed (old, new): their settings follow.
    pub renamed: Vec<(String, String)>,
    /// Sources added (never fetched: due at once).
    pub added: usize,
}

/// Brings the database to `want`: new categories and sources, names,
/// categories, intervals, order; what is missing goes (with its articles).
/// A category that is gone while a new one has some of its sources was
/// renamed: it keeps its articles.
pub fn apply(db: &mut Db, want: &SourceList) -> Result<Applied, String> {
    let fail = |e: rusqlite::Error| crate::t!("error.database", error = e);
    let before = SourceList::from_db(db, &SourceList::default()).map_err(fail)?;
    let mut applied = Applied::default();
    let current = db.categories().map_err(fail)?;
    let sources = db.sources().map_err(fail)?;
    let by_url: HashMap<&str, &db::Source> = sources.iter().map(|s| (s.url.as_str(), s)).collect();
    let wanted: HashSet<String> = want
        .categories
        .iter()
        .map(|c| c.name.to_lowercase())
        .collect();
    let mut used: HashSet<i64> = HashSet::new();
    let mut ids: Vec<i64> = Vec::new();
    for category in &want.categories {
        let key = category.name.to_lowercase();
        let same = current
            .iter()
            .find(|c| c.name.to_lowercase() == key && !used.contains(&c.id));
        // Renamed: a category that is not wanted any more and has a source
        // of this one.
        let renamed = || {
            current.iter().find(|c| {
                !used.contains(&c.id)
                    && !wanted.contains(&c.name.to_lowercase())
                    && category.sources.iter().any(|s| {
                        by_url
                            .get(s.url.as_str())
                            .is_some_and(|src| src.category_id == c.id)
                    })
            })
        };
        let id = match same.or_else(renamed) {
            Some(c) => {
                if c.name != category.name {
                    let old = db.rename_category(c.id, &category.name)?;
                    if old.to_lowercase() != key {
                        applied.renamed.push((old, category.name.clone()));
                    }
                }
                c.id
            }
            None => db.add_category(&category.name)?,
        };
        used.insert(id);
        ids.push(id);
    }
    let mut keep_urls: HashSet<&str> = HashSet::new();
    for (category, &category_id) in want.categories.iter().zip(&ids) {
        for source in &category.sources {
            keep_urls.insert(&source.url);
            match by_url.get(source.url.as_str()) {
                Some(s) => {
                    if s.title != source.title {
                        db.rename_source(s.id, &source.title)?;
                    }
                    if s.category_id != category_id {
                        db.move_source(s.id, category_id).map_err(fail)?;
                    }
                    if s.interval_min != source.interval_min {
                        db.set_source_interval(s.id, source.interval_min)
                            .map_err(fail)?;
                    }
                    if s.priority != source.priority() {
                        db.set_priority(s.id, source.priority()).map_err(fail)?;
                    }
                    if s.ticker != source.ticker {
                        db.set_source_ticker(s.id, source.ticker).map_err(fail)?;
                    }
                }
                None => {
                    let id = db.add_source(category_id, &source.title, &source.url)?;
                    if source.interval_min.is_some() {
                        db.set_source_interval(id, source.interval_min)
                            .map_err(fail)?;
                    }
                    if source.priority() != Priority::Normal {
                        db.set_priority(id, source.priority()).map_err(fail)?;
                    }
                    if source.ticker {
                        db.set_source_ticker(id, true).map_err(fail)?;
                    }
                    applied.added += 1;
                }
            }
        }
    }
    for s in &sources {
        if !keep_urls.contains(s.url.as_str()) {
            db.delete_source(s.id).map_err(fail)?;
        }
    }
    for c in &current {
        if !used.contains(&c.id) {
            db.delete_category(c.id).map_err(fail)?;
        }
    }
    // The order of the list.
    let tx = db.conn_mut().transaction().map_err(fail)?;
    {
        let mut cat = tx
            .prepare("UPDATE categories SET position = ?2 WHERE id = ?1 AND position != ?2")
            .map_err(fail)?;
        let mut src = tx
            .prepare("UPDATE sources SET position = ?2 WHERE url = ?1 AND position != ?2")
            .map_err(fail)?;
        for (pos, (category, id)) in want.categories.iter().zip(&ids).enumerate() {
            cat.execute(params![id, pos as i64]).map_err(fail)?;
            for (pos, source) in category.sources.iter().enumerate() {
                src.execute(params![source.url, pos as i64]).map_err(fail)?;
            }
        }
    }
    tx.commit().map_err(fail)?;
    // Followed GitHub projects: new ones, their level; gone ones go.
    let follows = db.gh_follows().map_err(fail)?;
    let now = crate::now();
    for entry in &want.github {
        let have = follows
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(&entry.repo));
        if have.is_none_or(|f| f.level != entry.level()) {
            db.gh_follow(&entry.repo, entry.level(), now)
                .map_err(fail)?;
        }
    }
    for f in &follows {
        if !want
            .github
            .iter()
            .any(|g| g.repo.eq_ignore_ascii_case(&f.name))
        {
            db.gh_unfollow(&f.name).map_err(fail)?;
        }
    }
    // Saved projects of older devices: red, if no color history here.
    let imported = import_saved(db, &want.extra).map_err(fail)?;
    // Status services: new ones come (looked at at once), muted follows,
    // gone ones go with their history.
    let services = db.status_services().map_err(fail)?;
    for entry in &want.status {
        let Some(platform) = crate::status::Platform::from_key(&entry.platform) else {
            continue;
        };
        let id = match services.iter().find(|s| s.url == entry.url) {
            Some(s) => s.id,
            None => {
                let name = if entry.name.is_empty() {
                    crate::status::host_of(&entry.url)
                } else {
                    entry.name.clone()
                };
                db.add_status_service(&entry.url, platform, &name, now)
                    .map_err(fail)?
            }
        };
        let have = services.iter().find(|s| s.id == id).map(|s| &s.muted);
        if have != Some(&entry.muted) {
            db.set_status_muted(id, &entry.muted).map_err(fail)?;
        }
    }
    for s in &services {
        if !want.status.iter().any(|e| e.url == s.url) {
            db.delete_status_service(s.id).map_err(fail)?;
        }
    }
    // The order of the list.
    for (pos, entry) in want.status.iter().enumerate() {
        db.conn()
            .execute(
                "UPDATE status_services SET position = ?2 WHERE url = ?1 AND position != ?2",
                params![entry.url, pos as i64],
            )
            .map_err(fail)?;
    }
    // Followed makers: new ones come with their channels, switched off
    // channels follow, gone ones go with their entries.
    let vendors = db.dev_vendors().map_err(fail)?;
    for entry in &want.dev {
        let have = vendors.iter().find(|v| v.key == entry.vendor);
        let off_now = match have {
            Some(v) => {
                let mut off = db.dev_off(v.id).map_err(fail)?;
                off.sort();
                Some(off)
            }
            None => None,
        };
        if off_now.as_ref() == Some(&entry.off) {
            continue;
        }
        if let Some(preset) = crate::dev::presets::vendor(&entry.vendor) {
            db.dev_follow(preset, &entry.off, now).map_err(fail)?;
        } else if let (Some(url), Some(format)) = (
            crate::dev::presets::custom_url(&entry.vendor),
            crate::dev::Format::from_key(&entry.format),
        ) && have.is_none()
        {
            let name = if entry.name.is_empty() {
                crate::status::host_of(url)
            } else {
                entry.name.clone()
            };
            db.dev_follow_site(url, &name, format, now).map_err(fail)?;
        }
    }
    for v in &vendors {
        if !want.dev.iter().any(|e| e.vendor == v.key) {
            db.dev_unfollow(v.id).map_err(fail)?;
        }
    }
    for (pos, entry) in want.dev.iter().enumerate() {
        db.conn()
            .execute(
                "UPDATE dev_vendors SET position = ?2 WHERE key = ?1 AND position != ?2",
                params![entry.vendor, pos as i64],
            )
            .map_err(fail)?;
    }
    let after = SourceList::from_db(db, &SourceList::default()).map_err(fail)?;
    applied.changed = before.plain() != after.plain() || imported > 0;
    Ok(applied)
}

/// `[[github_saved]]` of devices before 0.21: each project without any
/// color history here becomes red, as old as possible (every real change,
/// here or on another device, wins). Returns how many.
fn import_saved(db: &mut Db, extra: &toml::Table) -> rusqlite::Result<usize> {
    let Some(toml::Value::Array(list)) = extra.get("github_saved") else {
        return Ok(0);
    };
    let mut n = 0;
    for entry in list.iter().take(MAX_SAVED) {
        let Some(repo) = entry
            .get("repo")
            .and_then(toml::Value::as_str)
            .and_then(|r| crate::github::valid_name(r.trim()))
        else {
            continue;
        };
        let row = crate::marks::MarkRow {
            kind: crate::marks::Kind::Repo,
            key: repo,
            color: crate::marks::Color::Red,
            at: 0,
            on: true,
        };
        if db.apply_mark(&row)? {
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> SourceList {
        let mut problems = Vec::new();
        let list = SourceList::from_table(toml::from_str(text).unwrap(), &mut problems).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        list
    }

    #[test]
    fn datei_hin_und_zurueck_mit_unbekannten_feldern() {
        let text = "[[category]]\nname = \"Security\"\nfarbe = \"rot\"\n\n\
                    [[category.source]]\ntitle = \"Eins\"\nurl = \"https://eins.example/feed\"\n\
                    interval_min = 30\nprio = \"hoch\"\n\n\
                    [[category]]\nname = \"KI\"\n";
        let l = list(text);
        assert_eq!(l.categories.len(), 2);
        assert_eq!(l.categories[0].extra["farbe"].as_str(), Some("rot"));
        assert_eq!(
            l.categories[0].sources[0].extra["prio"].as_str(),
            Some("hoch")
        );
        let out = l.to_text();
        assert!(out.starts_with("# Brisa"), "{out}");
        assert!(out.contains("format = 1"), "{out}");
        let mut t: toml::Table = toml::from_str(&out).unwrap();
        t.remove("format");
        assert_eq!(list(&toml::to_string(&t).unwrap()), l);
    }

    #[test]
    fn github_projekte_in_der_liste() {
        let text = "[[github]]\nrepo = \"zed-industries/zed\"\nlevel = \"major\"\n\n\
                    [[github]]\nrepo = \"localsend/localsend\"\nlevel = \"important\"\nnotiz = 1\n\n\
                    [[github]]\nrepo = \"Zed-Industries/zed\"\n\n\
                    [[github]]\nrepo = \"../../etc\"\n\n\
                    [[github]]\nrepo = \"https://github.com/a/b\"\n";
        let mut problems = Vec::new();
        let l = SourceList::from_table(toml::from_str(text).unwrap(), &mut problems).unwrap();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert_eq!(l.github.len(), 2, "doppelt nur einmal");
        assert_eq!(l.github[0].level(), crate::github::Level::Major);
        assert_eq!(l.github[1].level, None, "„Wichtige“ wird weggelassen");
        assert_eq!(l.github[1].extra["notiz"].as_integer(), Some(1));
        let out = l.to_text();
        assert!(out.contains("[[github]]"), "{out}");
        // Auf die Datenbank: folgen, Stufe ändern, entfolgen.
        let mut db = Db::open_in_memory().unwrap();
        db.gh_follow("weg/projekt", crate::github::Level::All, 1)
            .unwrap();
        db.gh_follow("zed-industries/zed", crate::github::Level::All, 1)
            .unwrap();
        let applied = apply(&mut db, &l).unwrap();
        assert!(applied.changed);
        let follows: Vec<(String, crate::github::Level)> = db
            .gh_follows()
            .unwrap()
            .into_iter()
            .map(|f| (f.name, f.level))
            .collect();
        assert_eq!(
            follows,
            [
                (
                    "zed-industries/zed".to_string(),
                    crate::github::Level::Major
                ),
                (
                    "localsend/localsend".to_string(),
                    crate::github::Level::Important
                ),
            ]
        );
        assert!(!apply(&mut db, &l).unwrap().changed);
        assert_eq!(SourceList::from_db(&db, &l).unwrap().plain(), l.plain());
    }

    #[test]
    fn alte_merkliste_bleibt_und_wird_rot() {
        let text = "[[github_saved]]\nrepo = \"obra/superpowers\"\nnotiz = \"später\"\n\n\
                    [[github_saved]]\nrepo = \"kein projekt\"\n\n\
                    [[github_saved]]\nrepo = \"localsend/localsend\"\n\n\
                    [[kuenftig]]\nwas = \"eine Liste von morgen\"\n";
        let mut problems = Vec::new();
        let l = SourceList::from_table(toml::from_str(text).unwrap(), &mut problems).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert!(l.extra.contains_key("kuenftig"), "unbekannte Liste bleibt");
        assert!(
            l.extra.contains_key("github_saved"),
            "alte Merkliste bleibt"
        );
        // Hin und zurück: alles bleibt, für Geräte vor 0.21.
        let out = l.to_text();
        assert!(
            out.contains("[[github_saved]]") && out.contains("[[kuenftig]]"),
            "{out}"
        );
        let mut t: toml::Table = toml::from_str(&out).unwrap();
        t.remove("format");
        assert_eq!(list(&toml::to_string(&t).unwrap()), l);
        // Auf die Datenbank: was hier keine Farbgeschichte hat, wird rot.
        let mut db = Db::open_in_memory().unwrap();
        use crate::marks::{Color, Item};
        let gone = Item::Repo("localsend/localsend".into());
        db.set_color(&gone, Color::Red, true, 50).unwrap();
        db.set_color(&gone, Color::Red, false, 60).unwrap();
        assert!(apply(&mut db, &l).unwrap().changed);
        let red: Vec<String> = db
            .gh_colored(Color::Red)
            .unwrap()
            .into_iter()
            .map(|(r, _)| r.name)
            .collect();
        assert_eq!(
            red,
            ["obra/superpowers".to_string()],
            "entfernt bleibt entfernt"
        );
        assert!(!apply(&mut db, &l).unwrap().changed);
        let back = SourceList::from_db(&db, &l).unwrap();
        assert_eq!(back, l, "Felder und Listen anderer Versionen bleiben");
        // Rot hier entfernt: die alte Liste bringt es nicht zurück.
        db.set_color(
            &Item::Repo("obra/superpowers".into()),
            Color::Red,
            false,
            70,
        )
        .unwrap();
        assert!(!apply(&mut db, &l).unwrap().changed);
        assert!(db.gh_colored(Color::Red).unwrap().is_empty());
    }

    #[test]
    fn statusdienste_und_ticker_in_der_liste() {
        let text = "[[category]]\nname = \"Security\"\n\n\
                    [[category.source]]\ntitle = \"Eins\"\nurl = \"https://eins.example/feed\"\n\
                    ticker = true\n\n\
                    [[status]]\nurl = \"https://www.githubstatus.com/api/v2/summary.json\"\n\
                    platform = \"statuspage\"\nmuted = [\"Codespaces\", \"codespaces\", \"Actions\"]\n\n\
                    [[status]]\nurl = \"https://status.openai.com\"\nplatform = \"incidentio\"\n\
                    kuenftig = 1\n\n\
                    [[status]]\nurl = \"http://127.0.0.1\"\nplatform = \"statuspage\"\n\n\
                    [[status]]\nurl = \"https://x.example\"\nplatform = \"unbekannt\"\n";
        let mut problems = Vec::new();
        let l = SourceList::from_table(toml::from_str(text).unwrap(), &mut problems).unwrap();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(l.categories[0].sources[0].ticker);
        assert_eq!(l.status.len(), 2);
        assert_eq!(
            l.status[0].url, "https://www.githubstatus.com",
            "nur die Basis"
        );
        assert_eq!(l.status[0].muted, ["Actions", "Codespaces"]);
        assert_eq!(l.status[1].extra["kuenftig"].as_integer(), Some(1));
        let out = l.to_text();
        assert!(
            out.contains("ticker = true") && out.contains("[[status]]"),
            "{out}"
        );
        // Auf die Datenbank und zurück.
        let mut db = Db::open_in_memory().unwrap();
        db.add_status_service(
            "https://weg.example",
            crate::status::Platform::Statuspage,
            "Weg",
            1,
        )
        .unwrap();
        assert!(apply(&mut db, &l).unwrap().changed);
        assert!(db.sources().unwrap()[0].ticker);
        let services = db.status_services().unwrap();
        let urls: Vec<&str> = services.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(
            urls,
            ["https://www.githubstatus.com", "https://status.openai.com"]
        );
        assert_eq!(services[0].muted, ["Actions", "Codespaces"]);
        assert!(!apply(&mut db, &l).unwrap().changed);
        let back = SourceList::from_db(&db, &l).unwrap();
        assert_eq!(back.plain(), l.plain());
        // Ticker aus: geht als Änderung durch.
        let mut off = l.clone();
        off.categories[0].sources[0].ticker = false;
        assert!(apply(&mut db, &off).unwrap().changed);
        assert!(!db.sources().unwrap()[0].ticker);
        assert!(!off.to_text().contains("ticker"));
    }

    #[test]
    fn entwickler_in_der_liste() {
        let text = "[[dev]]\nvendor = \"openai\"\noff = [\"forum\", \"codex\", \"forum\"]\n\n\
                    [[dev]]\nvendor = \"site:https://example.com/changelog.md\"\nname = \"Beispiel\"\n\
                    format = \"changelog\"\nkuenftig = 1\n\n\
                    [[dev]]\nvendor = \"site:http://127.0.0.1/x.md\"\nformat = \"changelog\"\n\n\
                    [[dev]]\nvendor = \"unbekannt\"\n\n\
                    [[dev]]\nvendor = \"rust\"\n";
        let mut problems = Vec::new();
        let l = SourceList::from_table(toml::from_str(text).unwrap(), &mut problems).unwrap();
        assert_eq!(problems.len(), 2, "{problems:?}");
        let vendors: Vec<&str> = l.dev.iter().map(|d| d.vendor.as_str()).collect();
        assert_eq!(
            vendors,
            ["openai", "site:https://example.com/changelog.md", "rust"]
        );
        assert_eq!(l.dev[0].off, ["codex", "forum"]);
        assert_eq!(l.dev[1].extra["kuenftig"].as_integer(), Some(1));
        assert!(l.to_text().contains("[[dev]]"));
        // Auf die Datenbank und zurück.
        let mut db = Db::open_in_memory().unwrap();
        db.dev_follow(crate::dev::presets::vendor("apple").unwrap(), &[], 1)
            .unwrap();
        assert!(apply(&mut db, &l).unwrap().changed);
        let names: Vec<String> = db
            .dev_vendors()
            .unwrap()
            .into_iter()
            .map(|v| v.name)
            .collect();
        assert_eq!(names, ["OpenAI", "Beispiel", "Rust"], "Apple ist weg");
        let openai = db.dev_vendors().unwrap()[0].id;
        assert_eq!(db.dev_off(openai).unwrap(), ["codex", "forum"]);
        assert!(!apply(&mut db, &l).unwrap().changed);
        let back = SourceList::from_db(&db, &l).unwrap();
        assert_eq!(back.plain(), l.plain());
        assert_eq!(back.dev[1].format, "changelog");
        // Ein Kanal wieder an: geht als Änderung durch.
        let mut on = l.clone();
        on.dev[0].off = vec!["forum".into()];
        assert!(apply(&mut db, &on).unwrap().changed);
        assert_eq!(db.dev_off(openai).unwrap(), ["forum"]);
    }

    #[test]
    fn fremde_daten_werden_geprueft() {
        let text = "[[category]]\nname = \"  \"\n\n\
                    [[category]]\nname = \"Security\"\n\n\
                    [[category.source]]\ntitle = \"Böse\"\nurl = \"file:///etc/passwd\"\n\n\
                    [[category.source]]\ntitle = \"\"\nurl = \"https://zwei.example/feed\"\n\
                    interval_min = 1\n\n\
                    [[category]]\nname = \"security\"\n\n\
                    [[category.source]]\ntitle = \"Doppelt\"\nurl = \"https://zwei.example/feed\"\n";
        let mut problems = Vec::new();
        let l = SourceList::from_table(toml::from_str(text).unwrap(), &mut problems).unwrap();
        assert_eq!(l.categories.len(), 1, "leer weg, gleiche zusammen");
        let s = &l.categories[0].sources;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].title, "zwei.example");
        assert_eq!(s[0].interval_min, None);
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn auf_die_datenbank_anwenden() {
        let mut db = Db::open_in_memory().unwrap();
        let sec = db.add_category("Security").unwrap();
        let ki = db.add_category("KI").unwrap();
        db.add_source(sec, "Eins", "https://eins.example/feed")
            .unwrap();
        let zwei = db
            .add_source(ki, "Zwei", "https://zwei.example/feed")
            .unwrap();
        db.insert_articles(
            zwei,
            &[db::NewArticle {
                guid: "a".into(),
                link: None,
                title: "Artikel".into(),
                content: String::new(),
                published: Some(1),
                image: None,
                revised: false,
            }],
            10,
        )
        .unwrap();
        // KI heisst jetzt „AI“ und steht zuerst; Eins weg, Drei neu.
        let want = list(
            "[[category]]\nname = \"AI\"\n\n\
             [[category.source]]\ntitle = \"Zwei neu\"\nurl = \"https://zwei.example/feed\"\n\
             interval_min = 60\n\n\
             [[category]]\nname = \"Security\"\n\n\
             [[category.source]]\ntitle = \"Drei\"\nurl = \"https://drei.example/feed\"\n",
        );
        let applied = apply(&mut db, &want).unwrap();
        assert!(applied.changed);
        assert_eq!(applied.renamed, [("KI".to_string(), "AI".to_string())]);
        assert_eq!(applied.added, 1);
        let now = SourceList::from_db(&db, &SourceList::default()).unwrap();
        assert_eq!(now.plain(), want.plain());
        assert_eq!(db.source_article_count(zwei).unwrap(), 1, "Artikel bleiben");
        assert_eq!(db.categories().unwrap()[0].id, ki, "umbenannt, nicht neu");
        // Nochmals: nichts mehr zu tun.
        assert!(!apply(&mut db, &want).unwrap().changed);
    }
}
