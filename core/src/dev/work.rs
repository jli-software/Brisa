//! Looking at the due channels (stage 27): fetch, read, filter, grade,
//! store; then tell the ticker what is new.
//!
//! Changelogs change seldom: every channel has its own next time, 45
//! minutes ±20 %; errors wait longer each time (2, 4 … at most 3 hours),
//! `Retry-After` as the page asks.

use super::store::{Channel, Item};
use super::{Closeness, Grade, closeness, grade, parse};
use crate::db::Db;
use crate::fetch::{FetchFn, Kind};
use crate::notify::{News, Prio, Source};
use crate::status::work::jitter;

/// Between two looks.
pub const CALM_SECS: i64 = 45 * 60;
/// Longest wait after errors.
pub const MAX_BACKOFF_SECS: i64 = 3 * 60 * 60;
/// How long an entry waits for the AI before it goes to the ticker
/// ungraded.
pub const AI_WAIT_SECS: i64 = 15 * 60;

/// When to look again after a good look.
pub fn next_ok(now: i64, seed: u64) -> i64 {
    now + jitter(CALM_SECS, seed)
}

/// When to look again after the `fails`-th error in a row.
pub fn next_error(error: &str, fails: i64, now: i64, seed: u64) -> i64 {
    let mut words = error.split_whitespace();
    if words.next() == Some("HTTP")
        && let Some(retry) = words.find_map(|w| {
            w.strip_prefix("retry-after=")
                .and_then(|s| s.parse::<i64>().ok())
        })
    {
        return now + retry.clamp(60, MAX_BACKOFF_SECS);
    }
    let backoff = (120_i64 << fails.clamp(0, 7)).min(MAX_BACKOFF_SECS);
    now + jitter(backoff, seed)
}

/// What one round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub looked: usize,
    pub failed: usize,
    /// New entries stored.
    pub new: usize,
    /// News for the ticker and notifications.
    pub news: Vec<News>,
}

/// The entries of an answer, filtered and graded by the code.
pub fn entries(
    channel: &Channel,
    fetched: &crate::fetch::Fetched,
    now: i64,
) -> Result<Vec<(super::Entry, Option<Grade>)>, String> {
    let today = chrono::DateTime::from_timestamp(now, 0)
        .map(|t| t.date_naive())
        .unwrap_or_default();
    let list = parse::read(channel.format, fetched, &channel.url, today)?;
    Ok(list
        .into_iter()
        .filter(|e| parse::passes(&e.title, &channel.only, channel.skip_pre))
        .map(|e| {
            let g = grade::by_code(&e, channel.format, now);
            (e, g)
        })
        .collect())
}

/// Looks at every due channel (`all`: every one switched on).
pub fn step(db: &mut Db, fetch: &FetchFn, now: i64, all: bool) -> Result<Report, String> {
    let fail = |e: rusqlite::Error| crate::t!("error.database", error = e).to_string();
    let channels: Vec<Channel> = if all {
        db.dev_channels()
            .map_err(fail)?
            .into_iter()
            .filter(|c| !c.off)
            .collect()
    } else {
        db.dev_due(now).map_err(fail)?
    };
    let answers = crate::parallel(&channels, |c| fetch(&c.url, Kind::Changelog));
    let mut report = Report::default();
    for (channel, answer) in channels.iter().zip(answers) {
        report.looked += 1;
        let seed = (channel.id as u64) ^ (now as u64).rotate_left(23);
        let read = answer.and_then(|fetched| {
            if fetched.not_modified && channel.seen {
                return Ok(None);
            }
            entries(channel, &fetched, now).map(Some)
        });
        match read {
            Ok(None) => db
                .dev_unchanged(channel.id, now, next_ok(now, seed))
                .map_err(fail)?,
            Ok(Some(list)) => {
                report.new += db
                    .dev_store(channel, &list, now, next_ok(now, seed))
                    .map_err(fail)?;
            }
            Err(e) => {
                report.failed += 1;
                let at = next_error(&e, channel.fails, now, seed);
                db.dev_failed(channel.id, &e, now, at).map_err(fail)?;
            }
        }
    }
    report.news = tell(db, now)?;
    db.dev_forget(now).map_err(fail)?;
    Ok(report)
}

/// New graded entries and deadlines come near go to the ticker; their
/// news. Also after the AI graded some.
pub fn tell(db: &Db, now: i64) -> Result<Vec<News>, String> {
    let fail = |e: rusqlite::Error| crate::t!("error.database", error = e).to_string();
    let items = db.dev_untold(now, now - AI_WAIT_SECS).map_err(fail)?;
    let mut out = Vec::new();
    for item in items {
        let news = news(&item, now);
        db.add_ticker_with(
            &news,
            now,
            None,
            item.url.as_deref(),
            Some(item.vendor_id),
            None,
        )
        .map_err(fail)?;
        out.push(news);
    }
    Ok(out)
}

/// How much an entry matters (decided by Jonas, 14.12.2026): high =
/// breaking or a deadline near; middle = new or a deadline farther away;
/// low = minor.
pub fn prio(item: &Item, now: i64) -> Prio {
    if let Some(due) = item.due {
        return if closeness(due, now) >= Closeness::Near {
            Prio::High
        } else {
            Prio::Mid
        };
    }
    match item.shown_grade() {
        Grade::Breaking => Prio::High,
        Grade::New => Prio::Mid,
        Grade::Minor => Prio::Low,
    }
}

/// The ticker news of an entry.
pub fn news(item: &Item, now: i64) -> News {
    let (what, title) = match item.due {
        Some(due) => (
            crate::tn!("dev.deadline.short", super::days_left(due, now).max(0)).to_string(),
            crate::t!("dev.deadline.runs_out", what = item.title).to_string(),
        ),
        None => (item.shown_grade().label().to_string(), item.display_title()),
    };
    News {
        source: Source::Developer,
        prio: prio(item, now),
        from: format!("{} · {what}", item.vendor),
        title: crate::status::clean(&title, crate::status::TITLE_MAX),
        detail: if item.replacement.is_empty() {
            String::new()
        } else {
            format!("→ {}", item.replacement)
        },
        target: format!("dev:{}", item.id),
    }
}
