//! Instatus: `/summary.json` (page, open incidents and maintenances with
//! their last update) and `/v2/components.json` (components with group and
//! state). Both send an `ETag`.

use serde_json::Value;

use super::{Adapter, Component, Incident, Level, Snapshot, clean, text, time};
use crate::fetch::Fetched;

pub struct Instatus;

impl Adapter for Instatus {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![
            format!("{base}/summary.json"),
            format!("{base}/v2/components.json"),
        ]
    }

    fn parse(&self, _base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let summary = super::json(answers.first().and_then(Option::as_ref))?;
        if summary.get("page").is_none() {
            return Err(crate::t!("health.error.not_json").into());
        }
        let components = answers
            .get(1)
            .and_then(Option::as_ref)
            .and_then(|a| serde_json::from_slice::<Value>(&a.body).ok());
        Ok(read(&summary, components.as_ref()))
    }
}

pub fn read(summary: &Value, components: Option<&Value>) -> Snapshot {
    let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned();
    let raw = components
        .and_then(|c| list(c, "components"))
        .unwrap_or_default();
    let parts: Vec<Component> = raw
        .iter()
        .map(|c| Component {
            id: text(c, "id"),
            name: clean(&text(c, "name"), super::TITLE_MAX),
            group: c
                .get("group")
                .map(|g| clean(&text(g, "name"), super::TITLE_MAX))
                .filter(|n| !n.is_empty()),
            level: Level::parse(&text(c, "status")),
        })
        .filter(|c| !c.id.is_empty() && !c.name.is_empty())
        .collect();
    // Instatus names the incidents per component, not the other way round.
    let touched = |incident_id: &str| -> Vec<String> {
        raw.iter()
            .filter(|c| {
                ["activeIncidents", "activeMaintenances"].iter().any(|key| {
                    c.get(*key)
                        .and_then(Value::as_array)
                        .is_some_and(|l| l.iter().any(|i| text(i, "id") == incident_id))
                })
            })
            .map(|c| clean(&text(c, "name"), super::TITLE_MAX))
            .filter(|n| !n.is_empty())
            .collect()
    };
    let mut incidents: Vec<Incident> = list(summary, "activeIncidents")
        .unwrap_or_default()
        .iter()
        .map(|i| incident(i, false))
        .collect();
    incidents.extend(
        list(summary, "activeMaintenances")
            .unwrap_or_default()
            .iter()
            .map(|m| incident(m, true)),
    );
    for i in &mut incidents {
        i.components = touched(&i.id);
    }
    Snapshot {
        name: summary
            .get("page")
            .map(|p| clean(&text(p, "name"), super::TITLE_MAX))
            .filter(|n| !n.is_empty()),
        components: parts,
        incidents,
        messages: Vec::new(),
        has_light: true,
    }
}

fn incident(i: &Value, maintenance: bool) -> Incident {
    let last = i.get("lastUpdate");
    Incident {
        id: text(i, "id"),
        title: clean(&text(i, "name"), super::TITLE_MAX),
        level: if maintenance {
            Level::Maintenance
        } else {
            Level::parse(&text(i, "impact")).max(Level::Minor)
        },
        maintenance,
        update: last
            .map(|u| clean(&text(u, "message"), super::UPDATE_MAX))
            .unwrap_or_default(),
        updated_at: last
            .map(|u| time(u.get("createdAt").unwrap_or(&Value::Null)))
            .filter(|t| *t > 0)
            .unwrap_or_else(|| time(i.get("updatedAt").unwrap_or(&Value::Null))),
        started_at: time(i.get("started").or(i.get("start")).unwrap_or(&Value::Null)),
        url: Some(text(i, "url")).filter(|u| crate::links::safe_link(u).is_some()),
        components: Vec::new(),
    }
}
