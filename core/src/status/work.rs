//! Looking at the due services (stage 26): fetch, read, compare, store.
//!
//! Every service has its own next time: 2 minutes while something is open
//! there, else 5, each ±20 % so not all ask at once. A failed look waits
//! longer each time (1, 2, 4 … at most 30 minutes); a `429`/`503` with
//! `Retry-After` waits as long as the page asks.

use super::events::{self, Change, Event};
use super::store::Service;
use super::{Level, detect};
use crate::db::Db;
use crate::fetch::FetchFn;
use crate::notify::{News, Prio, Source};

/// Between two looks while all is well.
pub const CALM_SECS: i64 = 5 * 60;
/// Between two looks while an incident is open.
pub const BUSY_SECS: i64 = 2 * 60;
/// Longest wait after errors.
pub const MAX_BACKOFF_SECS: i64 = 30 * 60;
/// How long the history is kept.
pub const KEEP_DAYS: i64 = 60;

/// `secs` ±20 %, the same for the same `seed`.
pub fn jitter(secs: i64, seed: u64) -> i64 {
    // splitmix64: enough for spreading, no extra crate.
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let spread = secs / 5;
    if spread == 0 {
        return secs;
    }
    secs - spread + (z % (2 * spread as u64 + 1)) as i64
}

/// When to look again after a good look.
pub fn next_ok(open: bool, now: i64, seed: u64) -> i64 {
    now + jitter(if open { BUSY_SECS } else { CALM_SECS }, seed)
}

/// When to look again after the `fails`-th error in a row (`error` as
/// [`crate::fetch::http_error`] writes it).
pub fn next_error(error: &str, fails: i64, now: i64, seed: u64) -> i64 {
    let mut words = error.split_whitespace();
    if words.next() == Some("HTTP")
        && let Some(retry) = words.find_map(|w| {
            w.strip_prefix("retry-after=")
                .and_then(|s| s.parse::<i64>().ok())
        })
    {
        return now + retry.clamp(30, MAX_BACKOFF_SECS);
    }
    let backoff = (60_i64 << fails.clamp(0, 5)).min(MAX_BACKOFF_SECS);
    now + jitter(backoff, seed)
}

/// What one round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub looked: usize,
    pub failed: usize,
    /// News for the ticker and notifications (muted left out).
    pub news: Vec<News>,
}

/// Looks at every due service (`all`: every one, Ctrl+R).
pub fn step(db: &mut Db, fetch: &FetchFn, now: i64, all: bool) -> Result<Report, String> {
    let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
    let services = if all {
        db.status_services().map_err(fail)?
    } else {
        db.status_due(now).map_err(fail)?
    };
    let answers = crate::parallel(&services, |s| {
        detect::fetch_all(s.platform, &s.url, fetch).map(|answers| {
            let unchanged = !answers.is_empty()
                && answers
                    .iter()
                    .all(|a| a.as_ref().is_some_and(|f| f.not_modified));
            (unchanged, answers)
        })
    });
    let mut report = Report::default();
    for (service, answer) in services.iter().zip(answers) {
        report.looked += 1;
        let seed = (service.id as u64) ^ (now as u64).rotate_left(17);
        let read = answer.and_then(|(unchanged, answers)| {
            if unchanged && service.seen {
                return Ok(None);
            }
            service
                .platform
                .adapter()
                .parse(&service.url, &answers)
                .map(Some)
        });
        match read {
            Ok(None) => {
                let open = service.level.is_some_and(|l| l > Level::Ok);
                db.status_unchanged(service.id, now, next_ok(open, now, seed))
                    .map_err(fail)?;
            }
            Ok(Some(snapshot)) => {
                let before = db.status_before(service.id).map_err(fail)?;
                let events = events::diff(before.as_ref(), &snapshot, &service.muted);
                let open = !snapshot.incidents.is_empty();
                db.store_status(
                    service.id,
                    &snapshot,
                    &events,
                    now,
                    next_ok(open, now, seed),
                )
                .map_err(fail)?;
                for event in events.iter().filter(|e| !e.muted) {
                    let news = news(service, event);
                    db.add_ticker(
                        &news,
                        now,
                        event.level,
                        event.url.as_deref(),
                        Some(service.id),
                    )
                    .map_err(fail)?;
                    report.news.push(news);
                }
            }
            Err(e) => {
                report.failed += 1;
                let at = next_error(&e, service.fails, now, seed);
                db.status_failed(service.id, &e, now, at).map_err(fail)?;
            }
        }
    }
    db.status_forget_before(now - KEEP_DAYS * 86_400)
        .map_err(fail)?;
    Ok(report)
}

/// The ticker news of a status event.
pub fn news(service: &Service, event: &Event) -> News {
    let what = match event.change {
        Change::Resolved => crate::t!("health.change.resolved"),
        Change::Message => crate::t!("health.change.message"),
        Change::Opened | Change::Worse if event.maintenance => {
            crate::t!("health.level.maintenance")
        }
        Change::Opened | Change::Worse => event.level.label(),
    };
    News {
        source: Source::Status,
        prio: event.prio(),
        from: format!("{} · {what}", service.name),
        title: event.title.clone(),
        detail: event.components.join(", "),
        target: format!("status:{}", service.id),
    }
}

/// The prio of news a status event makes (for tests and the app).
pub fn prio(event: &Event) -> Prio {
    event.prio()
}
