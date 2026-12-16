//! The GitHub work in the background, one step at a time: lists, pages,
//! downloads, pictures and followed projects. Blocking: the app calls it
//! on a background thread with its own connection, and calls [`step`]
//! again while it reports `more`.
//!
//! Nothing runs before the user opens the GitHub area (Start must not get
//! slower); followed projects are checked with the normal refresh.

use super::browse::{self, Area};
use super::release::{self, Release};
use super::{Period, page, rate, search, trending};
use crate::db::Db;
use crate::fetch::{FetchFn, Kind};
use crate::images::Cache;

/// Projects whose page or downloads are read per step.
pub const PER_STEP: usize = 6;
/// Requests at the same time.
pub const PARALLEL: usize = 4;

/// What a step did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Something was stored: reload the area.
    pub changed: bool,
    /// More to do: call again.
    pub more: bool,
    /// No network: try again later.
    pub offline: bool,
    /// GitHub said „too many“: Brisa waits until then.
    pub paused_until: Option<i64>,
    /// „Stöbern“: the next search may go at this time (10 a minute); call
    /// [`browse_step`] again then.
    pub wait_until: Option<i64>,
    /// „Stöbern“: the search said „too many“ and waits until then (pages
    /// and pictures go on).
    pub search_paused_until: Option<i64>,
}

fn fail(e: rusqlite::Error) -> String {
    crate::t!("error.database", error = e)
}

/// Is Brisa waiting after a 403/429?
fn paused(db: &Db, now: i64) -> Result<Option<i64>, String> {
    Ok(db
        .gh_paused_until()
        .map_err(fail)?
        .filter(|until| *until > now))
}

/// Notes a failed request: a rate limit pauses everything, no network ends
/// the step. Returns `true` if the step must stop.
fn note_error(db: &mut Db, error: &str, now: i64, report: &mut Report) -> Result<bool, String> {
    if let Some(until) = rate::pause_until(error, now) {
        db.gh_pause(until).map_err(fail)?;
        report.paused_until = Some(until);
        return Ok(true);
    }
    if crate::fetch::is_offline(error) {
        report.offline = true;
        return Ok(true);
    }
    Ok(false)
}

/// Reads the list of `period` if it is due (or `force`): the trending
/// page; if that cannot be read, the search for new projects of the week.
pub fn refresh_list(
    db: &mut Db,
    fetch: &FetchFn,
    period: Period,
    now: i64,
    force: bool,
) -> Result<Report, String> {
    let mut report = Report::default();
    if let Some(until) = paused(db, now)? {
        report.paused_until = Some(until);
        return Ok(report);
    }
    let state = db.gh_list_state(period).map_err(fail)?;
    if !force && !rate::due(state.map(|s| s.0), rate::TRENDING_EVERY, now) {
        return Ok(report);
    }
    let listed = match fetch(&trending::url(period), Kind::Github) {
        Ok(page) => trending::parse(&String::from_utf8_lossy(&page.body)),
        Err(e) => {
            if note_error(db, &e, now, &mut report)? {
                return Ok(report);
            }
            Vec::new()
        }
    };
    if !listed.is_empty() {
        db.gh_store_list(period, &listed, false, now)
            .map_err(fail)?;
        report.changed = true;
        report.more = true;
        return Ok(report);
    }
    // The page broke (or is empty): quietly the projects new this week,
    // at most every six hours.
    let last_fallback = state.filter(|s| s.1).map(|s| s.0);
    if !rate::due(last_fallback, rate::SEARCH_EVERY, now) && state.is_some() {
        return Ok(report);
    }
    match fetch(&search::url(now), Kind::Github) {
        Ok(answer) => {
            let listed = search::parse(&answer.body)?;
            db.gh_store_list(period, &listed, true, now).map_err(fail)?;
            report.changed = true;
            report.more = true;
        }
        Err(e) => {
            note_error(db, &e, now, &mut report)?;
        }
    }
    Ok(report)
}

/// One search of „Stöbern“ if one is due: the topics of `prefer` first,
/// never two within `gap` seconds ([`browse::SEARCH_GAP`]; then
/// `wait_until` says when), nothing while the search is paused.
pub fn browse_step(
    db: &mut Db,
    fetch: &FetchFn,
    now: i64,
    prefer: Option<Area>,
    gap: i64,
) -> Result<Report, String> {
    let mut report = Report::default();
    if let Some(until) = db
        .gh_browse_paused_until()
        .map_err(fail)?
        .filter(|u| *u > now)
    {
        report.search_paused_until = Some(until);
        return Ok(report);
    }
    let Some((area, topic)) = db.gh_browse_next(now, prefer).map_err(fail)? else {
        return Ok(report);
    };
    if let Some(last) = db.gh_browse_last_asked().map_err(fail)?
        && last <= now
        && now < last + gap
    {
        report.wait_until = Some(last + gap);
        report.more = true;
        return Ok(report);
    }
    match fetch(&browse::url(topic, now), Kind::Github) {
        Ok(answer) => match browse::parse(&answer.body) {
            Ok(found) => {
                db.gh_store_found(topic, area, &found, now).map_err(fail)?;
                report.changed = true;
            }
            Err(_) => db.gh_browse_failed(topic, now).map_err(fail)?,
        },
        Err(e) => {
            if let Some(until) = rate::pause_until(&e, now) {
                db.gh_browse_pause(until).map_err(fail)?;
                db.gh_browse_failed(topic, now).map_err(fail)?;
                report.search_paused_until = Some(until);
                return Ok(report);
            }
            if crate::fetch::is_offline(&e) {
                report.offline = true;
                return Ok(report);
            }
            db.gh_browse_failed(topic, now).map_err(fail)?;
        }
    }
    report.more = db.gh_browse_next(now, prefer).map_err(fail)?.is_some();
    if report.more {
        report.wait_until = Some(now + gap);
    }
    Ok(report)
}

/// One round of work for projects in lists, followed, saved and found by
/// „Stöbern“: pictures still to load, else pages (description, pictures)
/// and newest versions with their downloads.
pub fn step(db: &mut Db, fetch: &FetchFn, cache: &Cache, now: i64) -> Result<Report, String> {
    step_for(db, fetch, cache, now, None)
}

/// Like [`step`], the projects of the area `prefer` of „Stöbern“ before
/// the other areas.
pub fn step_for(
    db: &mut Db,
    fetch: &FetchFn,
    cache: &Cache,
    now: i64,
    prefer: Option<Area>,
) -> Result<Report, String> {
    let mut report = Report::default();

    // 1. Pictures first, of projects, then of versions: they come from
    // CDNs and other hosts, not from github.com's pages, so they load
    // during a pause too, and a tile never waits for the details of all
    // the others. A refused picture (403, 429) is that picture's end,
    // never a pause of GitHub.
    let pictures = db.gh_picture_jobs(PER_STEP).map_err(fail)?;
    if !pictures.is_empty() {
        let loaded = crate::parallel_n(&pictures, PARALLEL, |(_, url)| {
            load_picture(fetch, cache, url)
        });
        for ((name, _), result) in pictures.iter().zip(loaded) {
            match result {
                Ok(fit) => db.gh_store_picture(name, fit).map_err(fail)?,
                Err(e) if crate::fetch::is_offline(&e) => {
                    report.offline = true;
                    return Ok(report);
                }
                Err(_) => db.gh_store_picture(name, None).map_err(fail)?,
            }
        }
        report.changed = true;
        report.more = true;
        return Ok(report);
    }
    let pictures = db.gh_release_picture_jobs(PER_STEP).map_err(fail)?;
    if !pictures.is_empty() {
        let loaded = crate::parallel_n(&pictures, PARALLEL, |(_, _, url)| {
            load_picture(fetch, cache, url)
        });
        for ((name, tag, _), result) in pictures.iter().zip(loaded) {
            if let Err(e) = &result
                && crate::fetch::is_offline(e)
            {
                report.offline = true;
                return Ok(report);
            }
            let ok = matches!(result, Ok(Some(_)));
            db.gh_store_release_picture(name, tag, ok).map_err(fail)?;
        }
        report.changed = true;
        report.more = true;
        return Ok(report);
    }

    if let Some(until) = paused(db, now)? {
        report.paused_until = Some(until);
        return Ok(report);
    }

    // 2. Details, in the order of the wall (followed ones first): the
    // page and the newest version with its downloads, each when due.
    let jobs = db
        .gh_detail_jobs(now, rate::PAGE_EVERY, rate::ASSETS_EVERY, PER_STEP, prefer)
        .map_err(fail)?;
    if !jobs.is_empty() {
        let fetched = crate::parallel_n(&jobs, PARALLEL, |job| {
            let page = job.page.then(|| {
                fetch(&super::repo_url(&job.name), Kind::Github)
                    .map(|f| page::parse(&String::from_utf8_lossy(&f.body), &job.name))
            });
            let assets = job.assets.then(|| latest_downloads(fetch, &job.name));
            (page, assets)
        });
        for (job, (page, assets)) in jobs.iter().zip(fetched) {
            let name = &job.name;
            match page {
                Some(Ok(Some(about))) => {
                    db.gh_store_about(name, &about, now).map_err(fail)?;
                    // Its topics say what the list did not.
                    if super::adult(&about.topics.join(" ")) {
                        db.gh_drop_from_lists(name).map_err(fail)?;
                    }
                }
                Some(Ok(None)) => db.gh_page_failed(name, now).map_err(fail)?,
                Some(Err(e)) => {
                    if note_error(db, &e, now, &mut report)? {
                        return Ok(report);
                    }
                    db.gh_page_failed(name, now).map_err(fail)?;
                }
                None => {}
            }
            match assets {
                Some(Ok(found)) => {
                    let (latest, names) = match &found {
                        Some((release, names)) => (
                            Some((release.tag.as_str(), release.published)),
                            names.as_slice(),
                        ),
                        None => (None, &[][..]),
                    };
                    let platforms = release::platforms(names);
                    db.gh_store_assets(name, latest, &platforms, names.len(), now)
                        .map_err(fail)?;
                }
                Some(Err(e)) => {
                    if note_error(db, &e, now, &mut report)? {
                        return Ok(report);
                    }
                    db.gh_assets_failed(name, now).map_err(fail)?;
                }
                None => {}
            }
        }
        report.changed = true;
        report.more = true;
        return Ok(report);
    }
    Ok(report)
}

/// Pictures marked loaded whose files left the cache (tidied away, or the
/// cache was emptied) load again. Cheap: one look per loaded picture.
pub fn reload_missing_pictures(db: &mut Db, cache: &Cache) -> Result<usize, String> {
    db.gh_reload_missing_pictures(|url| cache.medium(url).is_file() && cache.large(url).is_file())
        .map_err(fail)
}

/// The newest finished version of `name` and the names of its downloads;
/// `None` if it has none.
fn latest_downloads(fetch: &FetchFn, name: &str) -> Result<Option<(Release, Vec<String>)>, String> {
    // Not conditional: the followed projects' check asks the same feed
    // conditionally and would leave this one with a `304`.
    let feed = fetch(
        &format!("https://github.com/{name}/releases.atom"),
        Kind::Github,
    )?;
    let releases = release::from_feed(&feed.body, name)?;
    let Some(latest) = release::latest_stable(&releases).cloned() else {
        return Ok(None);
    };
    let list = fetch(&release::assets_url(name, &latest.tag), Kind::Github)?;
    let names = release::asset_names(&String::from_utf8_lossy(&list.body));
    Ok(Some((latest, names)))
}

/// Loads a picture into the cache: `Some(fit)` if it is worth showing.
fn load_picture(fetch: &FetchFn, cache: &Cache, url: &str) -> Result<Option<super::Fit>, String> {
    let fetched = fetch(url, Kind::Image)?;
    let image = match crate::images::decode(&fetched.body, false) {
        Ok(image) => image,
        Err(_) => return Ok(None),
    };
    let Some(fit) = super::fit(&image) else {
        return Ok(None);
    };
    match crate::images::store_article_image(cache, url, &image) {
        Ok(()) => Ok(Some(fit)),
        Err(_) => Ok(None),
    }
}

/// Checks followed projects whose release feed is due: new versions go
/// into the database. Runs with the normal refresh.
pub fn follow_step(db: &mut Db, fetch: &FetchFn, now: i64) -> Result<Report, String> {
    let mut report = Report::default();
    if let Some(until) = paused(db, now)? {
        report.paused_until = Some(until);
        return Ok(report);
    }
    let due = db.gh_follow_jobs(now, rate::FOLLOW_EVERY).map_err(fail)?;
    if due.is_empty() {
        return Ok(report);
    }
    let fetched = crate::parallel_n(&due, PARALLEL, |name| {
        fetch(
            &format!("https://github.com/{name}/releases.atom"),
            Kind::Feed,
        )
        .and_then(|f| {
            if f.not_modified {
                Ok(None)
            } else {
                release::from_feed(&f.body, name).map(Some)
            }
        })
    });
    for (name, result) in due.iter().zip(fetched) {
        match result {
            Ok(Some(releases)) => {
                if db.gh_store_releases(name, &releases, now).map_err(fail)? > 0 {
                    report.changed = true;
                }
                db.gh_follow_checked(name, now, None).map_err(fail)?;
            }
            Ok(None) => db.gh_follow_checked(name, now, None).map_err(fail)?,
            Err(e) => {
                if note_error(db, &e, now, &mut report)? {
                    return Ok(report);
                }
                db.gh_follow_checked(name, now, Some(&e)).map_err(fail)?;
            }
        }
    }
    Ok(report)
}
