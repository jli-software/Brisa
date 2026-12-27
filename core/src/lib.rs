//! Brisa core: sources, fetching, parsing, the database, settings and the
//! AI. No GUI code.
//!
//! The app (`brisa`) calls into this crate; everything here runs headless
//! and is tested without network access.

pub mod ai;
pub mod ask;
pub mod db;
pub mod detect;
pub mod dev;
pub mod directory;
pub mod discover;
pub mod feed;
pub mod fetch;
pub mod github;
pub mod html;
pub mod i18n;
pub mod images;
pub mod links;
pub mod marks;
pub mod mix;
pub mod net;
pub mod notify;
pub mod opml;
pub mod page;
pub mod paths;
pub mod refresh;
pub mod secret;
pub mod settings;
pub mod sources;
pub mod start;
pub mod status;
pub mod sync;
pub mod ticker;
pub mod time;
pub mod topic;
#[cfg(feature = "desktop")]
pub mod update;

/// Version from the root `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// User agent for every request: neutral, no personal data.
pub fn user_agent() -> String {
    format!("Brisa/{VERSION}")
}

/// Current time as Unix seconds.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Runs `f` for every item on up to [`refresh::PARALLEL`] threads; the
/// results come back in the order of `items`.
pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    parallel_n(items, refresh::PARALLEL, f)
}

/// Like [`parallel`], on up to `threads` threads.
pub fn parallel_n<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1).min(items.len()) {
            scope.spawn(|| {
                loop {
                    let ix = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(ix) else {
                        break;
                    };
                    let result = f(item);
                    if let Ok(mut r) = results.lock() {
                        r[ix] = Some(result);
                    }
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap_or_default()
        .into_iter()
        .map(|r| r.expect("every item ran"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parallel_behaelt_reihenfolge() {
        let items: Vec<u32> = (0..50).collect();
        let out = super::parallel(&items, |x| x * 2);
        assert_eq!(out, items.iter().map(|x| x * 2).collect::<Vec<_>>());
        assert!(super::parallel(&[] as &[u32], |x| *x).is_empty());
    }
}
