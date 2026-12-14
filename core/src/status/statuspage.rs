//! Atlassian Statuspage (status.claude.com, githubstatus.com, npm,
//! crates.io, Proton, Cloudflare …): one answer, `/api/v2/summary.json`,
//! with the components, the unresolved incidents and the maintenances.
//! It sends an `ETag`, so an unchanged page costs a `304`.

use serde_json::Value;

use super::{Adapter, Component, Incident, Level, Snapshot, clean, text, time};
use crate::fetch::Fetched;

pub struct Statuspage;

impl Adapter for Statuspage {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![format!("{base}/api/v2/summary.json")]
    }

    fn parse(&self, _base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let root = super::json(answers.first().and_then(Option::as_ref))?;
        if root.get("components").is_none() && root.get("status").is_none() {
            return Err(crate::t!("health.error.not_json").into());
        }
        Ok(read(&root))
    }
}

/// A summary (also the Statuspage-compatible answer of other platforms).
pub fn read(root: &Value) -> Snapshot {
    let empty = Vec::new();
    let list = |key: &str| root.get(key).and_then(Value::as_array).unwrap_or(&empty);
    let raw = list("components");
    // Groups only hold components; their names become the group of each.
    let groups: Vec<(String, String)> = raw
        .iter()
        .filter(|c| c.get("group").and_then(Value::as_bool) == Some(true))
        .map(|c| (text(c, "id"), text(c, "name")))
        .collect();
    let components = raw
        .iter()
        .filter(|c| c.get("group").and_then(Value::as_bool) != Some(true))
        .map(|c| {
            let group_id = text(c, "group_id");
            Component {
                id: text(c, "id"),
                name: clean(&text(c, "name"), super::TITLE_MAX),
                group: groups
                    .iter()
                    .find(|(id, _)| !group_id.is_empty() && *id == group_id)
                    .map(|(_, name)| clean(name, super::TITLE_MAX)),
                level: Level::parse(&text(c, "status")),
            }
        })
        .filter(|c| !c.id.is_empty() && !c.name.is_empty())
        .collect();
    let mut incidents: Vec<Incident> = list("incidents")
        .iter()
        .filter(|i| Level::parse(&text(i, "status")) != Level::Ok)
        .map(|i| incident(i, false))
        .collect();
    incidents.extend(
        list("scheduled_maintenances")
            .iter()
            // Only what runs now; a planned one is no disturbance yet.
            .filter(|m| matches!(text(m, "status").as_str(), "in_progress" | "verifying"))
            .map(|m| incident(m, true)),
    );
    Snapshot {
        name: root
            .get("page")
            .map(|p| clean(&text(p, "name"), super::TITLE_MAX))
            .filter(|n| !n.is_empty()),
        components,
        incidents,
        messages: Vec::new(),
        has_light: true,
    }
}

fn incident(i: &Value, maintenance: bool) -> Incident {
    let updates = i.get("incident_updates").and_then(Value::as_array);
    let newest = updates.and_then(|u| u.first());
    let impact = text(i, "impact");
    let level = if maintenance {
        Level::Maintenance
    } else {
        match impact.as_str() {
            "major" | "critical" => Level::Major,
            _ => Level::Minor,
        }
    };
    let components = i
        .get("components")
        .and_then(Value::as_array)
        .map(|cs| {
            cs.iter()
                .map(|c| clean(&text(c, "name"), super::TITLE_MAX))
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Incident {
        id: text(i, "id"),
        title: clean(&text(i, "name"), super::TITLE_MAX),
        level,
        maintenance,
        update: newest
            .map(|u| clean(&text(u, "body"), super::UPDATE_MAX))
            .unwrap_or_default(),
        updated_at: newest
            .map(|u| {
                time(
                    u.get("display_at")
                        .or(u.get("created_at"))
                        .unwrap_or(&Value::Null),
                )
            })
            .filter(|t| *t > 0)
            .unwrap_or_else(|| time(i.get("updated_at").unwrap_or(&Value::Null))),
        started_at: time(
            i.get("started_at")
                .or(i.get("created_at"))
                .unwrap_or(&Value::Null),
        ),
        url: Some(text(i, "shortlink")).filter(|u| crate::links::safe_link(u).is_some()),
        components,
    }
}
