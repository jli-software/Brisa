//! How often Brisa asks GitHub, and how long it waits when GitHub says
//! „too many“ (403 or 429).
//!
//! Pages and release feeds do not count against the API quota, but GitHub
//! still slows down clients that ask too much. Brisa asks little: a
//! trending list once an hour, a project page once a week, its downloads
//! once a day, a followed project's feed once an hour (conditional: an
//! unchanged feed is a `304`).

/// A trending list is read again after an hour.
pub const TRENDING_EVERY: i64 = 3_600;
/// The search fallback at most every six hours.
pub const SEARCH_EVERY: i64 = 6 * 3_600;
/// A project's page (description, picture) once a week.
pub const PAGE_EVERY: i64 = 7 * 86_400;
/// A project's newest version and downloads once a day.
pub const ASSETS_EVERY: i64 = 86_400;
/// A followed project's release feed once an hour.
pub const FOLLOW_EVERY: i64 = 3_600;
/// Without a time from GitHub: wait this long after a 403 or 429.
pub const DEFAULT_PAUSE: i64 = 15 * 60;
/// Never wait longer than this (a broken header must not stop Brisa for
/// days).
pub const MAX_PAUSE: i64 = 6 * 3_600;

/// Until when Brisa waits after a failed request, from its error text
/// (`HTTP 429`, `HTTP 403 retry-after=60`, `HTTP 403 reset=1797000000`,
/// as [`crate::fetch::Fetcher`] writes them). `None`: no rate limit.
pub fn pause_until(error: &str, now: i64) -> Option<i64> {
    let mut words = error.split_whitespace();
    if words.next() != Some("HTTP") {
        return None;
    }
    let status = words.next()?;
    if status != "429" && status != "403" {
        return None;
    }
    let mut until = None;
    for word in words {
        if let Some(seconds) = word
            .strip_prefix("retry-after=")
            .and_then(|s| s.parse::<i64>().ok())
        {
            until = Some(now + seconds.max(1));
        } else if let Some(reset) = word
            .strip_prefix("reset=")
            .and_then(|s| s.parse::<i64>().ok())
        {
            until = until.or(Some(reset.max(now + 1)));
        }
    }
    let until = until.unwrap_or(now + DEFAULT_PAUSE);
    Some(until.min(now + MAX_PAUSE))
}

/// Is something read at `last` (or never) due again at `now`?
pub fn due(last: Option<i64>, every: i64, now: i64) -> bool {
    last.is_none_or(|at| now - at >= every || at > now)
}
