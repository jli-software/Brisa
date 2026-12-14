//! Google Cloud: `status.cloud.google.com/incidents.json`, every incident
//! of the last months; open ones have no `end`. No components: the light
//! comes from the open incidents, the affected products name what is hit.

use serde_json::Value;

use super::{Adapter, Incident, Level, Snapshot, clean, text, time};
use crate::fetch::Fetched;

pub struct Google;

impl Adapter for Google {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![format!("{base}/incidents.json")]
    }

    fn parse(&self, base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let root = super::json(answers.first().and_then(Option::as_ref))?;
        let list = root
            .as_array()
            .ok_or_else(|| crate::t!("health.error.not_json").to_string())?;
        let incidents = list
            .iter()
            .filter(|i| i.get("end").is_none_or(Value::is_null))
            .map(|i| incident(base, i))
            .collect();
        Ok(Snapshot {
            name: Some("Google Cloud".into()),
            components: Vec::new(),
            incidents,
            messages: Vec::new(),
            has_light: true,
        })
    }
}

fn incident(base: &str, i: &Value) -> Incident {
    let newest = i.get("most_recent_update");
    let level = match text(i, "status_impact").as_str() {
        "SERVICE_OUTAGE" => Level::Major,
        _ if text(i, "severity") == "high" => Level::Major,
        _ => Level::Minor,
    };
    let uri = text(i, "uri");
    Incident {
        id: text(i, "id"),
        title: clean(&text(i, "external_desc"), super::TITLE_MAX),
        level,
        maintenance: false,
        update: newest
            .map(|u| clean(&first_paragraph(&text(u, "text")), super::UPDATE_MAX))
            .unwrap_or_default(),
        updated_at: newest
            .map(|u| time(u.get("when").unwrap_or(&Value::Null)))
            .filter(|t| *t > 0)
            .unwrap_or_else(|| time(i.get("modified").unwrap_or(&Value::Null))),
        started_at: time(i.get("begin").unwrap_or(&Value::Null)),
        url: Some(format!("{base}/{uri}"))
            .filter(|_| !uri.is_empty() && !uri.contains(".."))
            .filter(|u| crate::links::safe_link(u).is_some()),
        components: i
            .get("affected_products")
            .and_then(Value::as_array)
            .map(|ps| {
                ps.iter()
                    .map(|p| clean(&text(p, "title"), super::TITLE_MAX))
                    .filter(|n| !n.is_empty())
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Google writes Markdown reports; the first real paragraph is enough.
fn first_paragraph(text: &str) -> String {
    text.split("\n\n")
        .map(|p| {
            p.lines()
                .filter(|l| !l.trim_start().starts_with('#'))
                .map(|l| l.trim().trim_start_matches(['*', '-', ' ']))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .find(|p| !p.trim().is_empty())
        .unwrap_or_default()
        .replace("**", "")
}
