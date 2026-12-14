//! incident.io (status.openai.com, status.tailscale.com): its
//! Statuspage-compatible answers are incomplete, so Brisa reads the page's
//! own data at `/proxy/<host>` (components, groups, affected components)
//! and the public widget API `/api/v1/summary` (open incidents and
//! maintenances with their last update). The widget API can be switched
//! off by the page (404); then the incidents come from the proxy answer.

use serde_json::Value;

use super::{Adapter, Component, Incident, Level, Snapshot, clean, text, time};
use crate::fetch::Fetched;

pub struct IncidentIo;

impl Adapter for IncidentIo {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![
            format!("{base}/proxy/{}", super::host_of(base)),
            format!("{base}/api/v1/summary"),
        ]
    }

    fn parse(&self, _base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let proxy = super::json(answers.first().and_then(Option::as_ref))?;
        let summary = proxy
            .get("summary")
            .ok_or_else(|| crate::t!("health.error.not_json").to_string())?;
        let widget = answers
            .get(1)
            .and_then(Option::as_ref)
            .and_then(|a| serde_json::from_slice::<Value>(&a.body).ok())
            .filter(|w| w.get("ongoing_incidents").is_some());
        Ok(read(summary, widget.as_ref()))
    }
}

/// The proxy's `summary` and, if there, the widget API's answer.
pub fn read(summary: &Value, widget: Option<&Value>) -> Snapshot {
    let empty = Vec::new();
    let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned();
    // Levels of the affected components (all others are fine).
    let affected: Vec<(String, Level)> = list(summary, "affected_components")
        .unwrap_or_default()
        .iter()
        .map(|a| (text(a, "component_id"), Level::parse(&text(a, "status"))))
        .collect();
    let level_of = |id: &str| {
        affected
            .iter()
            .filter(|(a, _)| a == id)
            .map(|(_, l)| *l)
            .max()
            .unwrap_or_default()
    };
    // Order and groups from the page's structure; hidden ones left out.
    let mut components: Vec<Component> = Vec::new();
    let items = summary
        .get("structure")
        .and_then(|s| s.get("items"))
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let mut push = |c: &Value, group: Option<String>| {
        if c.get("hidden").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let id = text(c, "component_id");
        let name = clean(&text(c, "name"), super::TITLE_MAX);
        if id.is_empty() || name.is_empty() || components.iter().any(|k| k.id == id) {
            return;
        }
        components.push(Component {
            level: level_of(&id),
            id,
            name,
            group,
        });
    };
    for item in items {
        if let Some(group) = item.get("group") {
            if group.get("hidden").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let name = clean(&text(group, "name"), super::TITLE_MAX);
            for c in group
                .get("components")
                .and_then(Value::as_array)
                .unwrap_or(&empty)
            {
                push(c, Some(name.clone()).filter(|n| !n.is_empty()));
            }
        } else if let Some(c) = item.get("component") {
            push(c, None);
        }
    }
    // Without a structure: the flat list.
    if components.is_empty() {
        for c in summary
            .get("components")
            .and_then(Value::as_array)
            .unwrap_or(&empty)
        {
            let id = text(c, "id");
            let name = clean(&text(c, "name"), super::TITLE_MAX);
            if !id.is_empty() && !name.is_empty() {
                components.push(Component {
                    level: level_of(&id),
                    id,
                    name,
                    group: None,
                });
            }
        }
    }
    let incidents = match widget {
        Some(w) => {
            let mut out: Vec<Incident> = list(w, "ongoing_incidents")
                .unwrap_or_default()
                .iter()
                .map(|i| incident(i, false))
                .collect();
            out.extend(
                list(w, "in_progress_maintenances")
                    .unwrap_or_default()
                    .iter()
                    .map(|m| incident(m, true)),
            );
            out
        }
        None => list(summary, "ongoing_incidents")
            .unwrap_or_default()
            .iter()
            .map(|i| incident(i, false))
            .collect(),
    };
    Snapshot {
        name: Some(clean(&text(summary, "name"), super::TITLE_MAX)).filter(|n| !n.is_empty()),
        components,
        incidents,
        messages: Vec::new(),
        has_light: true,
    }
}

fn incident(i: &Value, maintenance: bool) -> Incident {
    let comps = i
        .get("affected_components")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let worst = comps
        .iter()
        .map(|c| Level::parse(&text(c, "current_status")))
        .max()
        .unwrap_or_default();
    let impact = text(i, "current_worst_impact");
    let level = if maintenance {
        Level::Maintenance
    } else {
        let said = if impact.is_empty() {
            Level::Minor
        } else {
            Level::parse(&impact)
        };
        // „operational“ while monitoring: still open, shown as disturbed.
        said.max(worst).max(Level::Minor)
    };
    Incident {
        id: text(i, "id"),
        title: clean(&text(i, "name"), super::TITLE_MAX),
        level,
        maintenance,
        update: clean(&text(i, "last_update_message"), super::UPDATE_MAX),
        updated_at: time(i.get("last_update_at").unwrap_or(&Value::Null)),
        started_at: time(
            i.get("started_at")
                .or(i.get("published_at"))
                .unwrap_or(&Value::Null),
        ),
        url: Some(text(i, "url")).filter(|u| crate::links::safe_link(u).is_some()),
        components: comps
            .iter()
            .map(|c| clean(&text(c, "name"), super::TITLE_MAX))
            .filter(|n| !n.is_empty())
            .collect(),
    }
}
