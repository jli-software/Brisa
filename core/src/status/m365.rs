//! Microsoft 365, public page: `status.cloud.microsoft/api/posts/mac`.
//! Microsoft only posts here when tenants cannot reach Service health
//! themselves – big outages. `Status: Available` and an empty title: all
//! well. Per-tenant health comes with Graph (stage 13).

use serde_json::Value;

use super::{Adapter, Incident, Level, Snapshot, clean, text, time};
use crate::fetch::Fetched;

pub struct Microsoft365;

impl Adapter for Microsoft365 {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![format!("{base}/api/posts/mac")]
    }

    fn parse(&self, base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let root = super::json(answers.first().and_then(Option::as_ref))?;
        // One post, or a list of posts.
        let posts: Vec<Value> = match root {
            Value::Array(list) => list,
            post @ Value::Object(_) => vec![post],
            _ => return Err(crate::t!("health.error.not_json").into()),
        };
        let incidents = posts
            .iter()
            .filter(|p| {
                let status = text(p, "Status");
                !text(p, "Title").is_empty()
                    && !matches!(status.as_str(), "" | "Available" | "Resolved")
            })
            .map(|p| Incident {
                id: text(p, "Id"),
                title: clean(&text(p, "Title"), super::TITLE_MAX),
                level: Level::Major,
                maintenance: false,
                update: clean(&text(p, "Message"), super::UPDATE_MAX),
                updated_at: time(p.get("LastUpdatedTime").unwrap_or(&Value::Null)),
                started_at: time(p.get("AuthoredDateTime").unwrap_or(&Value::Null)),
                url: Some(format!("{base}/")),
                components: Vec::new(),
            })
            .collect();
        Ok(Snapshot {
            name: Some("Microsoft 365".into()),
            components: Vec::new(),
            incidents,
            messages: Vec::new(),
            has_light: true,
        })
    }
}
