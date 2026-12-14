//! What changed between two looks at a status page – the decisions behind
//! the history, the ticker and the notifications. Pure functions.
//!
//! - A new incident or maintenance: [`Change::Opened`].
//! - An open incident that got worse (disturbed → outage):
//!   [`Change::Worse`]. Better is no message: the end counts.
//! - An incident that is gone: [`Change::Resolved`].
//! - A new entry of a history feed: [`Change::Message`].
//!
//! The first look at a page says nothing: what is open then is the state,
//! not news. An event whose components are all muted is kept for the
//! history but never reaches the ticker or a notification.

use super::{Incident, Level, Message, Snapshot};
use crate::notify::Prio;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Change {
    Opened,
    Worse,
    Resolved,
    Message,
}

impl Change {
    pub fn key(self) -> &'static str {
        match self {
            Change::Opened => "opened",
            Change::Worse => "worse",
            Change::Resolved => "resolved",
            Change::Message => "message",
        }
    }

    pub fn from_key(key: &str) -> Change {
        match key {
            "worse" => Change::Worse,
            "resolved" => Change::Resolved,
            "message" => Change::Message,
            _ => Change::Opened,
        }
    }
}

/// Something that happened at a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub change: Change,
    /// The incident's level (for [`Change::Resolved`]: the one it had).
    pub level: Level,
    pub maintenance: bool,
    /// Incident or message id.
    pub id: String,
    pub title: String,
    pub components: Vec<String>,
    pub url: Option<String>,
    /// All its components are muted.
    pub muted: bool,
}

impl Event {
    /// How much it matters (Jonas, 14.12.2026): an outage is high, a
    /// disturbance middle; maintenance, an end and a bare message low.
    pub fn prio(&self) -> Prio {
        match self.change {
            Change::Resolved => Prio::Low,
            Change::Message => Prio::Mid,
            Change::Opened | Change::Worse => match self.level {
                Level::Major => Prio::High,
                Level::Minor => Prio::Mid,
                Level::Maintenance | Level::Ok => Prio::Low,
            },
        }
    }
}

/// What Brisa remembers of the last look: the open incidents and the
/// message ids. `None`: never looked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Before {
    pub incidents: Vec<Incident>,
    pub messages: Vec<String>,
}

/// The events from `before` to `now`; `muted`: component names the user
/// does not want to hear about.
pub fn diff(before: Option<&Before>, now: &Snapshot, muted: &[String]) -> Vec<Event> {
    let Some(before) = before else {
        return Vec::new();
    };
    let is_muted = |components: &[String]| {
        !components.is_empty()
            && components
                .iter()
                .all(|c| muted.iter().any(|m| m.eq_ignore_ascii_case(c)))
    };
    let event = |change: Change, i: &Incident| Event {
        change,
        level: i.level,
        maintenance: i.maintenance,
        id: i.id.clone(),
        title: i.title.clone(),
        components: i.components.clone(),
        url: i.url.clone(),
        muted: is_muted(&i.components),
    };
    let mut out = Vec::new();
    for i in &now.incidents {
        match before.incidents.iter().find(|b| b.id == i.id) {
            None => out.push(event(Change::Opened, i)),
            Some(b) if !i.maintenance && i.level > b.level => out.push(event(Change::Worse, i)),
            Some(_) => {}
        }
    }
    for b in &before.incidents {
        if !now.incidents.iter().any(|i| i.id == b.id) {
            out.push(event(Change::Resolved, b));
        }
    }
    let known = &before.messages;
    out.extend(
        now.messages
            .iter()
            .filter(|m| !known.contains(&m.id))
            .map(|m: &Message| Event {
                change: Change::Message,
                level: Level::Minor,
                maintenance: false,
                id: m.id.clone(),
                title: m.title.clone(),
                components: Vec::new(),
                url: m.url.clone(),
                muted: false,
            }),
    );
    out
}
