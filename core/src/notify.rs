//! Notifications (stage 26): which news become a system notification.
//!
//! Decided by Jonas (14.12.2026): **everything off by default**. Each kind
//! of news – ticker sources, status services, watch words, important
//! articles – has its own threshold *Off / only high / from middle / all*,
//! and every piece of news has one [`Prio`]:
//!
//! - high: 🔴 urgent, a status outage,
//! - middle: 🟡 concerns you, significance 3, a status disturbance,
//! - low: everything else new (a ticker entry, an end, a maintenance).
//!
//! Below the threshold the news only arrives in the app (ticker, counter
//! on the button). The decision and the wording are pure functions; the
//! app shows the [`Note`]s through a [`Notifier`] (in tests one that only
//! writes them down).

use serde::{Deserialize, Serialize};

/// How much a piece of news matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prio {
    Low = 1,
    Mid = 2,
    High = 3,
}

impl Prio {
    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(n: i64) -> Prio {
        match n {
            3.. => Prio::High,
            2 => Prio::Mid,
            _ => Prio::Low,
        }
    }
}

/// From which prio on a kind of news notifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Threshold {
    #[default]
    Off,
    High,
    Mid,
    All,
}

impl Threshold {
    pub const ALL: [Threshold; 4] = [
        Threshold::Off,
        Threshold::High,
        Threshold::Mid,
        Threshold::All,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Threshold::Off => "off",
            Threshold::High => "high",
            Threshold::Mid => "mid",
            Threshold::All => "all",
        }
    }

    pub fn from_key(key: &str) -> Option<Threshold> {
        Threshold::ALL.into_iter().find(|t| t.key() == key.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Threshold::Off => crate::t!("notify.threshold.off"),
            Threshold::High => crate::t!("notify.threshold.high"),
            Threshold::Mid => crate::t!("notify.threshold.mid"),
            Threshold::All => crate::t!("notify.threshold.all"),
        }
    }

    /// Does news of `prio` pass?
    pub fn passes(self, prio: Prio) -> bool {
        match self {
            Threshold::Off => false,
            Threshold::High => prio >= Prio::High,
            Threshold::Mid => prio >= Prio::Mid,
            Threshold::All => true,
        }
    }
}

/// The kinds of news that can notify.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// A feed marked as ticker.
    Ticker,
    /// A status service.
    Status,
    /// A watch word in any source.
    Watch,
    /// Important articles (🔴/🟡 of the rating).
    Articles,
    /// Entwickler (stage 27): breaking changes and near deadlines.
    Developer,
}

impl Source {
    pub const ALL: [Source; 5] = [
        Source::Status,
        Source::Developer,
        Source::Ticker,
        Source::Watch,
        Source::Articles,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Source::Ticker => "ticker",
            Source::Status => "status",
            Source::Watch => "watch",
            Source::Articles => "articles",
            Source::Developer => "developer",
        }
    }

    pub fn from_key(key: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|s| s.key() == key.trim())
    }

    /// What counts as high and middle for this kind (the settings line).
    pub fn hint(self) -> &'static str {
        match self {
            Source::Ticker => crate::t!("notify.hint.ticker"),
            Source::Status => crate::t!("notify.hint.status"),
            Source::Watch => crate::t!("notify.hint.watch"),
            Source::Articles => crate::t!("notify.hint.articles"),
            Source::Developer => crate::t!("notify.hint.developer"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Ticker => crate::t!("notify.source.ticker"),
            Source::Status => crate::t!("notify.source.status"),
            Source::Watch => crate::t!("notify.source.watch"),
            Source::Articles => crate::t!("notify.source.articles"),
            Source::Developer => crate::t!("notify.source.developer"),
        }
    }
}

/// `[notify]` in the settings – per device (a desk may want to be quiet,
/// a laptop not). Only what differs from the defaults is written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifySettings {
    /// Main switch (default off).
    pub enabled: bool,
    pub status: String,
    pub ticker: String,
    pub watch: String,
    pub articles: String,
    pub developer: String,
}

impl NotifySettings {
    /// The threshold of a kind; unset: its default (once the main switch
    /// is on, status from middle, ticker and watch words all, articles
    /// only high).
    pub fn threshold(&self, source: Source) -> Threshold {
        let (stored, default) = match source {
            Source::Status => (&self.status, Threshold::Mid),
            Source::Ticker => (&self.ticker, Threshold::All),
            Source::Watch => (&self.watch, Threshold::All),
            Source::Articles => (&self.articles, Threshold::High),
            Source::Developer => (&self.developer, Threshold::High),
        };
        Threshold::from_key(stored).unwrap_or(default)
    }

    pub fn set_threshold(&mut self, source: Source, threshold: Threshold) {
        let default = NotifySettings::default().threshold(source);
        let value = if threshold == default {
            String::new()
        } else {
            threshold.key().to_string()
        };
        match source {
            Source::Status => self.status = value,
            Source::Ticker => self.ticker = value,
            Source::Watch => self.watch = value,
            Source::Articles => self.articles = value,
            Source::Developer => self.developer = value,
        }
    }

    /// Does news of this kind and prio become a notification?
    pub fn notifies(&self, source: Source, prio: Prio) -> bool {
        self.enabled && self.threshold(source).passes(prio)
    }

    /// For `settings.toml`: `None` when all is default.
    pub fn to_toml(&self) -> Option<toml::Value> {
        if *self == NotifySettings::default() {
            return None;
        }
        let mut t = toml::Table::new();
        if self.enabled {
            t.insert("enabled".into(), true.into());
        }
        for s in Source::ALL {
            let default = NotifySettings::default().threshold(s);
            let now = self.threshold(s);
            if now != default {
                t.insert(s.key().into(), now.key().into());
            }
        }
        Some(toml::Value::Table(t))
    }
}

/// One piece of news that may notify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    pub source: Source,
    pub prio: Prio,
    /// Who says it: the feed, the service, the watch word.
    pub from: String,
    pub title: String,
    /// A second line (status: the components; feed: nothing).
    pub detail: String,
    /// What a click opens (`ticker:<id>`, `article:<id>`).
    pub target: String,
}

/// A system notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Same tag: replaces the earlier one. What a click opens.
    pub tag: String,
    pub title: String,
    pub body: String,
}

/// Shows notifications. The app's posts to the system, the tests' writes
/// them down.
pub trait Notifier {
    fn show(&self, note: &Note);
}

/// A [`Notifier`] that only remembers (tests, screenshots).
#[derive(Debug, Default)]
pub struct Recorder {
    pub notes: std::sync::Mutex<Vec<Note>>,
}

impl Notifier for Recorder {
    fn show(&self, note: &Note) {
        if let Ok(mut n) = self.notes.lock() {
            n.push(note.clone());
        }
    }
}

/// Most notifications from one round; the rest is one summary.
pub const MAX_NOTES: usize = 3;
/// Longest title and body of a notification.
pub const TITLE_MAX: usize = 70;
pub const BODY_MAX: usize = 140;

/// The notifications for `news` under `settings`: only what passes its
/// threshold; several from the same feed or watch word become one
/// („3 neu bei CISA KEV“); status events stay single (each is its own
/// incident); at most [`MAX_NOTES`], the rest in one last note.
pub fn notes(settings: &NotifySettings, news: &[News]) -> Vec<Note> {
    let passing: Vec<&News> = news
        .iter()
        .filter(|n| settings.notifies(n.source, n.prio))
        .collect();
    // Groups in the order they first appear; status never bundled.
    let mut groups: Vec<Vec<&News>> = Vec::new();
    for n in passing {
        let bundled = n.source != Source::Status;
        match groups
            .iter_mut()
            .find(|g| bundled && g[0].source == n.source && g[0].from == n.from)
        {
            Some(group) => group.push(n),
            None => groups.push(vec![n]),
        }
    }
    // The most important first.
    groups.sort_by_key(|g| std::cmp::Reverse(g.iter().map(|n| n.prio).max()));
    let mut out: Vec<Note> = Vec::new();
    let shown = if groups.len() > MAX_NOTES {
        MAX_NOTES - 1
    } else {
        groups.len()
    };
    for group in &groups[..shown] {
        let first = group[0];
        let note = if group.len() == 1 {
            Note {
                tag: first.target.clone(),
                title: crate::status::clean(&first.from, TITLE_MAX),
                body: crate::status::clean(
                    &if first.detail.is_empty() {
                        first.title.clone()
                    } else {
                        format!("{} · {}", first.title, first.detail)
                    },
                    BODY_MAX,
                ),
            }
        } else {
            Note {
                tag: first.target.clone(),
                title: crate::status::clean(
                    &crate::tn!("notify.bundle", group.len(), from = first.from),
                    TITLE_MAX,
                ),
                body: crate::status::clean(
                    &crate::tn!("notify.bundle_body", group.len() - 1, title = first.title),
                    BODY_MAX,
                ),
            }
        };
        out.push(note);
    }
    if groups.len() > shown {
        let rest: usize = groups[shown..].iter().map(Vec::len).sum();
        out.push(Note {
            tag: "ticker".into(),
            title: "Brisa".into(),
            body: crate::tn!("notify.more", rest).to_string(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news(source: Source, prio: Prio, from: &str, title: &str) -> News {
        News {
            source,
            prio,
            from: from.into(),
            title: title.into(),
            detail: String::new(),
            target: String::new(),
        }
    }

    fn on() -> NotifySettings {
        NotifySettings {
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn hauptschalter_aus_heisst_still() {
        let all = [news(Source::Status, Prio::High, "GitHub", "Ausfall")];
        assert!(notes(&NotifySettings::default(), &all).is_empty());
        assert_eq!(notes(&on(), &all).len(), 1);
    }

    #[test]
    fn schwellen_je_art() {
        let mut s = on();
        assert!(s.notifies(Source::Status, Prio::Mid));
        assert!(!s.notifies(Source::Status, Prio::Low));
        assert!(!s.notifies(Source::Articles, Prio::Mid));
        assert!(s.notifies(Source::Ticker, Prio::Low));
        s.set_threshold(Source::Ticker, Threshold::Off);
        assert!(!s.notifies(Source::Ticker, Prio::High));
        s.set_threshold(Source::Status, Threshold::Mid);
        assert!(s.status.is_empty(), "Vorgabe wird nicht gespeichert");
        assert_eq!(
            s.to_toml().unwrap().to_string(),
            "{ enabled = true, ticker = \"off\" }"
        );
        assert_eq!(NotifySettings::default().to_toml(), None);
    }

    #[test]
    fn buendeln_und_hoechstens_drei() {
        let rec = Recorder::default();
        let list: Vec<News> = (0..5)
            .map(|i| news(Source::Ticker, Prio::Low, "Feed A", &format!("Eintrag {i}")))
            .chain([
                news(Source::Status, Prio::High, "Claude", "Ausfall API"),
                news(Source::Status, Prio::Mid, "GitHub", "Gestört"),
                news(Source::Watch, Prio::Mid, "Exchange", "Lücke"),
                news(Source::Ticker, Prio::Low, "Feed B", "Allein"),
            ])
            .collect();
        let out = notes(&on(), &list);
        assert_eq!(out.len(), MAX_NOTES);
        // Das Wichtigste zuerst, Status nie gebündelt.
        assert_eq!(
            (out[0].title.as_str(), out[0].body.as_str()),
            ("Claude", "Ausfall API")
        );
        assert_eq!(out[1].title, "GitHub");
        // Der Rest in einer: Exchange 1, Feed A 5, Feed B 1.
        assert!(out[2].body.contains('7'), "{:?}", out[2]);
        // Ohne Begrenzung: Feed A gebündelt.
        let few = notes(&on(), &list[..5]);
        assert_eq!(few.len(), 1);
        assert!(few[0].title.contains('5') && few[0].title.contains("Feed A"));
        for n in &out {
            rec.show(n);
            assert!(n.title.chars().count() <= TITLE_MAX);
            assert!(n.body.chars().count() <= BODY_MAX);
        }
        assert_eq!(rec.notes.lock().unwrap().len(), MAX_NOTES);
    }
}
