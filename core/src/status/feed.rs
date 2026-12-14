//! Any other status page with an RSS/Atom history (`/history.atom`,
//! `/feed.rss` …): Brisa shows its newest entries as messages, without a
//! light – an entry does not say whether it is over.

use super::{Adapter, Message, Snapshot, clean};
use crate::fetch::Fetched;

pub struct Feed;

/// Entries Brisa keeps of a status feed.
pub const KEEP: usize = 20;

impl Adapter for Feed {
    fn endpoints(&self, base: &str) -> Vec<String> {
        vec![base.to_string()]
    }

    fn parse(&self, base: &str, answers: &[Option<Fetched>]) -> Result<Snapshot, String> {
        let fetched = answers
            .first()
            .and_then(Option::as_ref)
            .ok_or_else(|| crate::t!("health.error.no_answer").to_string())?;
        let feed = crate::feed::parse(&fetched.body, base)?;
        let mut messages: Vec<Message> = feed
            .items
            .iter()
            .map(|item| Message {
                id: item.guid.clone(),
                title: clean(&item.title, super::TITLE_MAX),
                at: item.published.unwrap_or(0),
                url: item
                    .link
                    .clone()
                    .filter(|u| crate::links::safe_link(u).is_some()),
            })
            .filter(|m| !m.title.is_empty())
            .collect();
        messages.sort_by_key(|m| std::cmp::Reverse(m.at));
        messages.truncate(KEEP);
        Ok(Snapshot {
            name: feed
                .title
                .map(|t| clean(&t, super::TITLE_MAX))
                .filter(|t| !t.is_empty()),
            components: Vec::new(),
            incidents: Vec::new(),
            messages,
            has_light: false,
        })
    }
}
