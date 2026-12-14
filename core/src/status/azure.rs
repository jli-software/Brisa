//! Azure: `azure.status.microsoft/en-us/status/feed/` – an RSS feed whose
//! entries are the open incidents; empty when all is well.

use super::{Adapter, Incident, Level, Snapshot, clean};
use crate::fetch::Fetched;

pub struct Azure;

impl Adapter for Azure {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![format!("{base}/en-us/status/feed/")]
    }

    fn parse(&self, base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let fetched = answers
            .first()
            .and_then(Option::as_ref)
            .ok_or_else(|| crate::t!("health.error.no_answer").to_string())?;
        let url = &self.endpoints(base)[0];
        let feed = crate::feed::parse(&fetched.body, url)?;
        let incidents = feed
            .items
            .iter()
            .map(|item| {
                let title = clean(&item.title, super::TITLE_MAX);
                let lower = title.to_lowercase();
                Incident {
                    id: item.guid.clone(),
                    level: if lower.contains("outage") || lower.contains("unavailable") {
                        Level::Major
                    } else {
                        Level::Minor
                    },
                    maintenance: false,
                    update: clean(&item.content, super::UPDATE_MAX),
                    updated_at: item.published.unwrap_or(0),
                    started_at: item.published.unwrap_or(0),
                    url: item
                        .link
                        .clone()
                        .filter(|u| crate::links::safe_link(u).is_some()),
                    components: Vec::new(),
                    title,
                }
            })
            .collect();
        Ok(Snapshot {
            name: Some("Azure".into()),
            components: Vec::new(),
            incidents,
            messages: Vec::new(),
            has_light: true,
        })
    }
}
