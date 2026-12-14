//! Entwickler (stage 27): what changed at the makers of the user's tools
//! – OpenAI, Anthropic, Gemini, Mistral, GitHub, Microsoft Graph, Rust,
//! Apple … – and whether they must do something about it.
//!
//! Not a reading stream: every entry gets a [`Grade`] (breaking / new /
//! minor), and a shutdown date („läuft ab am …“) is kept as a deadline.
//!
//! - [`presets`]: the makers and their channels, one click adds them all;
//!   filters (only „Codex“, no alpha) are data there.
//! - [`parse`]: a channel's answer → [`Entry`]s. Three formats
//!   ([`Format`]): a feed (also GitHub `releases.atom`), a changelog page
//!   without a feed (Markdown or HTML, cut at its date headings) and a
//!   deprecation page (its tables with a shutdown date). Pure, tested.
//! - [`grade`]: the code's grade from words and dates; the AI only gets
//!   what stays unclear ([`ai`]), in the same request as a short title.
//! - [`store`], [`work`]: the database (schema 15) and the round.
//!
//! Everything a page sends is untrusted text: only plain text is stored,
//! never Markdown or HTML to render; links only `http`/`https`.

pub mod ai;
pub mod grade;
pub mod parse;
pub mod presets;
pub mod store;
pub mod work;

#[cfg(test)]
mod tests;

/// How a channel is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// RSS/Atom/JSON Feed.
    Feed,
    /// GitHub `releases.atom`: a feed whose titles are versions.
    Releases,
    /// A page without a feed (Markdown or HTML), cut at its dates.
    Changelog,
    /// A page with tables of shutdown dates.
    Deprecations,
}

impl Format {
    pub const ALL: [Format; 4] = [
        Format::Feed,
        Format::Releases,
        Format::Changelog,
        Format::Deprecations,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Format::Feed => "feed",
            Format::Releases => "releases",
            Format::Changelog => "changelog",
            Format::Deprecations => "deprecations",
        }
    }

    pub fn from_key(key: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.key() == key.trim())
    }
}

/// How much an entry matters to someone who builds on the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    /// „Nebensache“: a fix, a patch version, a detail.
    Minor,
    /// „Neu“: worth knowing, nothing to do.
    New,
    /// „Breaking“: something to do – a removal, a deprecation, a change
    /// with a date.
    Breaking,
}

impl Grade {
    pub const ALL: [Grade; 3] = [Grade::Breaking, Grade::New, Grade::Minor];

    pub fn key(self) -> &'static str {
        match self {
            Grade::Minor => "minor",
            Grade::New => "new",
            Grade::Breaking => "breaking",
        }
    }

    pub fn from_key(key: &str) -> Option<Grade> {
        Grade::ALL.into_iter().find(|g| g.key() == key.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Grade::Minor => crate::t!("dev.grade.minor"),
            Grade::New => crate::t!("dev.grade.new"),
            Grade::Breaking => crate::t!("dev.grade.breaking"),
        }
    }
}

/// The calendar day (UTC) of `ts`.
pub fn day_of(ts: i64) -> chrono::NaiveDate {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|t| t.date_naive())
        .unwrap_or_default()
}

/// The day of a deadline (stored as noon UTC): „06.01.27“.
pub fn due_label(due: i64) -> String {
    day_of(due)
        .format(crate::t!("time.format_day_year"))
        .to_string()
}

/// One change, as a channel's answer gives it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    /// Stable within its channel: from the date and the title (not the
    /// text – a reworded paragraph is the same entry).
    pub key: String,
    /// Unix seconds of its date; `None`: the page says none (Brisa takes
    /// the time it first saw it).
    pub at: Option<i64>,
    pub title: String,
    /// Plain text; links as `label (https://…)` like the reader shows them.
    pub text: String,
    /// What the page says about the kind („Feature · API: v1/responses“).
    pub tags: String,
    /// Where to read it: the feed's link, the page with its anchor, else
    /// the page.
    pub url: Option<String>,
    /// A shutdown date (unix seconds, noon UTC of the day).
    pub due: Option<i64>,
    /// What replaces it (deprecations).
    pub replacement: String,
    /// The title is the start of the text, not the page's own: the AI may
    /// give a better one.
    pub derived_title: bool,
}

/// Longest title Brisa keeps.
pub const TITLE_MAX: usize = 160;
/// Longest text Brisa keeps of one entry.
pub const TEXT_MAX: usize = 2_000;
/// From how many days before its date a deadline is „near“ (Jonas,
/// 14.12.2026: 30): orange, and high prio for ticker and notifications.
pub const NEAR_DAYS: i64 = 30;
/// Under this many days a deadline is red.
pub const URGENT_DAYS: i64 = 7;

/// How close a deadline is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Closeness {
    Far,
    Near,
    Urgent,
    /// The day has passed.
    Past,
}

/// Whole days from `now` until `due` (negative: passed), counted in the
/// days of the calendar (UTC).
pub fn days_left(due: i64, now: i64) -> i64 {
    due.div_euclid(86_400) - now.div_euclid(86_400)
}

/// How close `due` is at `now`.
pub fn closeness(due: i64, now: i64) -> Closeness {
    match days_left(due, now) {
        ..0 => Closeness::Past,
        d if d <= URGENT_DAYS => Closeness::Urgent,
        d if d <= NEAR_DAYS => Closeness::Near,
        _ => Closeness::Far,
    }
}

/// Unix seconds of noon UTC on `day` (a date stays the same day in every
/// zone around Europe).
pub fn noon(day: chrono::NaiveDate) -> i64 {
    day.and_hms_opt(12, 0, 0)
        .map(|t| t.and_utc().timestamp())
        .unwrap_or(0)
}

/// A short, stable key: FNV-1a of `parts`, hex.
pub fn key_of(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in part.bytes().chain([0x1f]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// Lower-case letters and digits, one space between words: what two
/// titles must share to be the same.
pub fn normalized(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Are two texts of the same day the same entry, reworded? Most of their
/// words shared (Jaccard ≥ 0.5 over words of three letters or more).
pub fn same_text(a: &str, b: &str) -> bool {
    use std::collections::HashSet;
    let words = |t: &str| -> HashSet<String> {
        normalized(t)
            .split(' ')
            .filter(|w| w.chars().count() >= 3)
            .map(str::to_string)
            .collect()
    };
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let shared = a.intersection(&b).count() as f64;
    let all = a.union(&b).count() as f64;
    shared / all >= 0.5
}
