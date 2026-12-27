//! The AI work in the background, one step at a time.
//!
//! A step does one of these, in this order:
//!
//! 1. the article the user just opened (`priority`): overview and reading
//!    help in one request if it has no overview yet, else its reading help;
//! 2. the overview: articles of the last 7 days without one, what
//!    „Start“ shows first ([`by_need`]), in packets of one style of their
//!    source ([`packet`]), several at the same time ([`parallel`]). The AI chooses each article's category from the user's (stage
//!    20; the source's is a hint and the fallback). A declined packet is
//!    halved until the single article; a single declined article is
//!    marked and never asked again;
//! 3. reading help for 🔴, 🟡 and ⭐ (🔴 first), several at the same time: „Für
//!    dich“ or „Kurz gesagt“ (news: with „Technisch erklärt“), „Kurz
//!    erklärt“ and – unless the article is in the target language – the
//!    reading version. Cut off in the reading version, the rest is kept and
//!    the reader shows the original.
//!
//! Articles prepared in another style than their category has now (the
//! style was changed) are left as they are until the user agrees to
//! prepare them again ([`restyles`], `Db::restyle`) – never silently.
//!
//! Before a reading help the whole article is fetched when the feed has
//! only a teaser ([`crate::page`]; only with a fetcher, [`step_with`]).
//!
//! Before each step the monthly budget is checked. Every answer is counted
//! (tokens and francs per month) – declined and cut-off ones too, they are
//! billed. The app calls [`step`] again while it reports `more`, and waits
//! after a transient error (rate limit, overload, network).

use super::check::{self, Overview};
use super::prompt::{self, Input};
use super::{
    AiError, AiProvider, Answer, JobState, Provider, Rating, Style, Task, TaskKind, Usage, net,
};
use crate::db::{AiRow, Db};
use crate::fetch::FetchFn;
use crate::settings::AiSettings;

/// Articles per overview request: small with a key, so the first titles
/// are there within seconds (the rules are cached and cost next to
/// nothing); the subscription counts requests, so fewer and larger ones.
pub fn packet(provider: AiProvider) -> usize {
    if provider.has_key() { 10 } else { 25 }
}

/// Requests at the same time.
pub fn parallel(provider: AiProvider) -> usize {
    if provider.has_key() { 4 } else { 2 }
}

/// „Start“ shows articles of the last two days.
const START_SECS: i64 = 2 * 86_400;
/// So many of each source come first: „Start“ shows every source.
const FIRST_PER_SOURCE: usize = 2;
/// The overview covers this many days.
pub const DAYS: i64 = 7;
pub const WINDOW_SECS: i64 = DAYS * 86_400;

/// Why a step stopped early.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// The monthly budget is used up.
    Budget,
    /// No key in the keyring.
    NoKey,
    Error(AiError),
}

impl Stop {
    pub fn describe(&self) -> String {
        match self {
            Stop::Budget => crate::t!("ai.budget_used").into(),
            Stop::NoKey => crate::t!("ai.no_key").into(),
            Stop::Error(e) => e.describe(),
        }
    }

    /// Waiting and trying again may help.
    pub fn is_transient(&self) -> bool {
        matches!(self, Stop::Error(e) if e.is_transient())
    }
}

/// What a step did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StepReport {
    pub requests: usize,
    /// Articles with a new overview or reading help.
    pub saved: usize,
    /// Articles the AI declined.
    pub refused: usize,
    /// There is more to do: call [`step`] again.
    pub more: bool,
    pub stop: Option<Stop>,
}

/// The month an answer counts for: `2026-12` (local time).
pub fn month_key(now: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_opt(now, 0)
        .single()
        .map(|d| d.format("%Y-%m").to_string())
        .unwrap_or_default()
}

/// The AI's state for the status line.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Status {
    /// Overviews and automatic reading helps still to do.
    pub open: usize,
    /// What this month cost, Claude and DeepSeek together (Codex: 0).
    pub month_cost_chf: f64,
    /// Requests this month with the provider chosen now.
    pub month_requests: u64,
}

/// How much is open and what this month cost so far (with the provider
/// chosen now).
pub fn status(db: &Db, settings: &AiSettings, now: i64) -> Result<Status, String> {
    let rows = db.ai_rows(now - WINDOW_SECS).map_err(fail)?;
    let overviews = rows
        .iter()
        .filter(|r| r.overview == JobState::Pending)
        .count();
    let summaries = summary_jobs(&rows, settings, false).len();
    let month = db
        .month_usage(&super::usage_month(settings.provider(), now))
        .map_err(fail)?;
    Ok(Status {
        open: overviews + summaries,
        month_cost_chf: if settings.provider().has_key() {
            month_cost_chf(db, now)?
        } else {
            0.0
        },
        month_requests: month.requests,
    })
}

/// What the providers with a key cost together this month, in Swiss francs.
pub fn month_cost_chf(db: &Db, now: i64) -> Result<f64, String> {
    let mut sum = 0.0;
    for provider in super::AiProvider::WITH_KEY {
        let month = db.month_usage(&super::usage_month(provider, now));
        sum += month.map_err(fail)?.cost_chf;
    }
    Ok(sum)
}

/// The budget is used up. It holds for what the providers with a key cost
/// together (Claude and DeepSeek): the ChatGPT subscription
/// costs nothing per request and stops by its own limit (decided
/// 11.12.2026: no limit of Brisa's own).
pub fn budget_used_up(db: &Db, settings: &AiSettings, now: i64) -> Result<bool, String> {
    if !settings.provider().has_key() {
        return Ok(false);
    }
    Ok(month_cost_chf(db, now)? >= settings.budget_chf)
}

fn fail(e: rusqlite::Error) -> String {
    format!("Datenbank: {e}")
}

/// One step of AI work (see the module documentation).
pub fn step(
    db: &Db,
    provider: &dyn Provider,
    settings: &AiSettings,
    priority: Option<i64>,
    now: i64,
) -> Result<StepReport, String> {
    step_with(db, provider, settings, priority, None, now)
}

/// The order of the overview: first what „Start“ shows – of the last two
/// days everything about security and the newest of each source –, then the
/// rest of these days, then the older ones; in each part „Sicherheit“ first
/// (whatever the category is called), then the newest (`rows` is newest
/// first).
fn by_need<'a>(rows: &'a [AiRow], settings: &AiSettings, now: i64) -> Vec<&'a AiRow> {
    let mut seen: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    let mut pending: Vec<((u8, bool), &AiRow)> = Vec::new();
    for row in rows {
        // Articles that are done count too: their source is on „Start“.
        let nth = seen.entry(row.source_id).or_default();
        *nth += 1;
        if row.overview != JobState::Pending {
            continue;
        }
        let security = settings.style(&row.source_category) == Style::Security;
        let part = match row.published >= now - START_SECS {
            true if security || *nth <= FIRST_PER_SOURCE => 0,
            true => 1,
            false => 2,
        };
        pending.push(((part, !security), row));
    }
    pending.sort_by_key(|(rank, _)| *rank);
    pending.into_iter().map(|(_, row)| row).collect()
}

/// [`step`] with a fetcher: an article whose feed has only a teaser gets
/// its whole text before the reading help.
pub fn step_with(
    db: &Db,
    provider: &dyn Provider,
    settings: &AiSettings,
    priority: Option<i64>,
    fetch: Option<&FetchFn<'_>>,
    now: i64,
) -> Result<StepReport, String> {
    let mut report = StepReport::default();
    if budget_used_up(db, settings, now)? {
        report.stop = Some(Stop::Budget);
        return Ok(report);
    }
    let categories = category_names(db)?;
    let system = prompt::system(settings, &categories);
    let choices: Vec<(String, Style)> = categories
        .iter()
        .map(|name| (name.clone(), settings.style(name)))
        .collect();
    let ctx = Ctx {
        db,
        provider,
        settings,
        system: &system,
        categories: &categories,
        choices: &choices,
        now,
    };
    if let (Some(id), Some(fetch)) = (priority, fetch) {
        crate::page::fill(db, fetch, id)?;
    }
    if let Some(id) = priority
        && let Some(row) = db.ai_article(id).map_err(fail)?
        && ctx.priority(&row, &mut report)?
    {
        report.more = true;
        return Ok(report);
    }
    let rows = db.ai_rows(now - WINDOW_SECS).map_err(fail)?;
    let pending = by_need(&rows, settings, now);
    let (size, threads) = (packet(provider.kind()), parallel(provider.kind()));
    let ask = ctx.ask();
    // A packet holds one style of the sources: the fallback when the AI
    // names no known category.
    if !pending.is_empty() {
        let mut packets: Vec<Vec<Input>> = Vec::new();
        for row in pending {
            let input = ctx.overview_input(row);
            let fits = packets
                .last()
                .is_some_and(|last| last.len() < size && last[0].style == input.style);
            if fits {
                packets.last_mut().expect("checked").push(input);
            } else if packets.len() == threads {
                break;
            } else {
                packets.push(vec![input]);
            }
        }
        let outcomes = crate::parallel_n(&packets, threads, |inputs| {
            let mut out = PacketOutcome::default();
            run_packet(provider, &ask, inputs, &mut out);
            out
        });
        for out in outcomes {
            ctx.save_packet(out, &mut report)?;
        }
        report.more = report.stop.is_none();
        return Ok(report);
    }
    let jobs = summary_jobs(&rows, settings, fetch.is_some());
    if !jobs.is_empty() {
        let ids: Vec<i64> = jobs.iter().take(threads).map(|r| r.id).collect();
        if let Some(fetch) = fetch {
            let mut pages = Vec::new();
            for id in &ids {
                pages.extend(db.page_job(*id).map_err(fail)?);
            }
            let found = crate::parallel_n(&pages, threads, |job| crate::page::load(fetch, job));
            for (job, found) in pages.iter().zip(found) {
                crate::page::save(db, job, found).map_err(fail)?;
            }
        }
        let mut take: Vec<Input> = Vec::new();
        let mut waits = false;
        for id in &ids {
            let Some(row) = db.ai_article(*id).map_err(fail)? else {
                continue;
            };
            if crate::detect::title_only(&row.title, &row.content) {
                // Still only a title: without network the page is tried
                // again later, else the article drops out of the jobs.
                waits |= row.page_open;
            } else {
                take.push(ctx.input(&row));
            }
        }
        if take.is_empty() && waits {
            return Ok(report);
        }
        let replies = crate::parallel_n(&take, threads, |input| {
            let task = reading_task(&ask, input, false);
            (
                input.id,
                task.translate,
                input.style,
                provider.complete(&task),
            )
        });
        for (id, translate, style, reply) in replies {
            ctx.save_reading(id, translate, style, reply, &mut report)?;
        }
        report.more = report.stop.is_none();
    }
    Ok(report)
}

/// „Verbindung testen“: the smallest request. Counts like any other.
pub fn ping(db: &Db, provider: &dyn Provider, now: i64) -> Result<(), AiError> {
    let reply = provider.complete(&Task {
        kind: TaskKind::Ping,
        system: "Du antwortest knapp.".into(),
        user: prompt::PING.into(),
        ids: Vec::new(),
        translate: false,
        style: Style::Security,
        categories: Vec::new(),
    })?;
    let kind = provider.kind();
    let _ = db.add_usage(
        &super::usage_month(kind, now),
        reply.usage,
        super::provider_cost_chf(kind, reply.usage, now),
    );
    match reply.answer {
        Answer::Text(_) | Answer::Truncated(_) => Ok(()),
        Answer::Refused(_) => Err(AiError::BadResponse(crate::t!("ai.ping_refused").into())),
    }
}

/// The names of the categories as they are now.
fn category_names(db: &Db) -> Result<Vec<String>, String> {
    Ok(db
        .categories()
        .map_err(fail)?
        .into_iter()
        .map(|c| c.name)
        .collect())
}

/// What every request of a step carries: the system text and the
/// categories to choose from (with their style, for the check).
struct Ask<'a> {
    system: &'a str,
    categories: &'a [String],
    choices: &'a check::Choices,
}

/// A category whose articles of the last days were prepared in another
/// style than it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restyle {
    pub category_id: i64,
    pub category: String,
    /// The style it has now.
    pub style: Style,
    /// Articles of the window to prepare again.
    pub articles: usize,
}

/// Categories to ask about before preparing again (a style was changed,
/// or „KI“ on the first start with 0.3.5).
pub fn restyles(db: &Db, settings: &AiSettings, now: i64) -> Result<Vec<Restyle>, String> {
    let mut out: Vec<Restyle> = Vec::new();
    for count in db.style_counts(now - WINDOW_SECS).map_err(fail)? {
        let style = settings.style(&count.category);
        if count.style == Some(style) {
            continue;
        }
        match out.iter_mut().find(|r| r.category_id == count.category_id) {
            Some(r) => r.articles += count.articles,
            None => out.push(Restyle {
                category_id: count.category_id,
                category: count.category,
                style,
                articles: count.articles,
            }),
        }
    }
    Ok(out)
}

/// The request for the reading help of `input` (`full`: with its
/// overview). A source in the target language gets no reading version.
fn reading_task(ask: &Ask<'_>, input: &Input, full: bool) -> Task {
    Task {
        kind: if full {
            TaskKind::Full
        } else {
            TaskKind::Reading
        },
        system: ask.system.to_string(),
        user: prompt::reading(input, full, prompt::is_german(ask.system)),
        ids: vec![input.id],
        translate: !input.same_language,
        style: input.style,
        categories: ask.categories.to_vec(),
    }
}

/// Articles of the window whose reading help comes automatically: overview
/// done in the style their category has now, none yet; „Sicherheit“ 🔴 or
/// 🟡 (with the safety net), „News“ ⭐. 🔴 first, then 🟡 and ⭐.
///
/// `pages`: an article that is only a title counts too while its page was
/// not looked at.
fn summary_jobs<'a>(rows: &'a [AiRow], settings: &AiSettings, pages: bool) -> Vec<&'a AiRow> {
    let mut jobs: Vec<(u8, &AiRow)> = rows
        .iter()
        .filter(|r| r.overview == JobState::Done && r.summary == JobState::Pending)
        // Only a title: nothing to explain (the reader says so).
        .filter(|r| (pages && r.page_open) || !crate::detect::title_only(&r.title, &r.content))
        .filter_map(|r| {
            let style = settings.style(&r.category);
            if r.ai_style != Some(style) {
                return None;
            }
            let rank = match style {
                Style::Security => {
                    let (rating, _) = net::effective(
                        r.rating,
                        &r.title,
                        r.title_de.as_deref(),
                        &settings.watch_list(),
                    );
                    match rating? {
                        Rating::Critical => 0,
                        Rating::Relevant => 1,
                        Rating::Info => return None,
                    }
                }
                Style::News => {
                    if !r.important {
                        return None;
                    }
                    1
                }
            };
            Some((rank, r))
        })
        .collect();
    jobs.sort_by_key(|(rank, _)| *rank);
    jobs.into_iter().map(|(_, r)| r).collect()
}

/// Asks for an overview of `inputs`; halves on a refusal or a cut-off
/// answer down to the single article.
fn run_packet(provider: &dyn Provider, ask: &Ask<'_>, inputs: &[Input], out: &mut PacketOutcome) {
    if out.error.is_some() || inputs.is_empty() {
        return;
    }
    let ids: Vec<i64> = inputs.iter().map(|i| i.id).collect();
    let style = inputs[0].style;
    let task = Task {
        kind: TaskKind::Overview,
        system: ask.system.to_string(),
        user: prompt::overview(inputs, prompt::is_german(ask.system)),
        ids: ids.clone(),
        translate: false,
        style,
        categories: ask.categories.to_vec(),
    };
    let reply = match provider.complete(&task) {
        Ok(reply) => reply,
        Err(e) => {
            out.error = Some(e);
            return;
        }
    };
    out.usages.push(reply.usage);
    let refused = matches!(reply.answer, Answer::Refused(_));
    let checked = match reply.answer {
        Answer::Text(text) => check::overview(&text, &ids, style, ask.choices).ok(),
        Answer::Refused(_) | Answer::Truncated(_) => None,
    };
    match checked {
        Some(items) => {
            out.missing
                .extend(ids.iter().filter(|id| !items.iter().any(|i| i.id == **id)));
            out.items.extend(items);
        }
        None if inputs.len() == 1 => {
            if refused {
                out.refused.push(ids[0]);
            } else {
                out.failed.push(ids[0]);
            }
        }
        None => {
            let (left, right) = inputs.split_at(inputs.len().div_ceil(2));
            run_packet(provider, ask, left, out);
            run_packet(provider, ask, right, out);
        }
    }
}

/// What one packet (with its halves) brought.
#[derive(Default)]
struct PacketOutcome {
    usages: Vec<Usage>,
    items: Vec<Overview>,
    /// In an answer, but not (validly) for these.
    missing: Vec<i64>,
    refused: Vec<i64>,
    /// A single article whose answer was cut off or broken.
    failed: Vec<i64>,
    error: Option<AiError>,
}

struct Ctx<'a> {
    db: &'a Db,
    provider: &'a dyn Provider,
    settings: &'a AiSettings,
    system: &'a str,
    categories: &'a [String],
    choices: &'a check::Choices,
    now: i64,
}

impl Ctx<'_> {
    fn ask(&self) -> Ask<'_> {
        Ask {
            system: self.system,
            categories: self.categories,
            choices: self.choices,
        }
    }

    /// For the overview: the source's category (a hint for the AI) and
    /// its style (the fallback).
    fn overview_input(&self, row: &AiRow) -> Input {
        Input {
            category: row.source_category.clone(),
            style: self.settings.style(&row.source_category),
            ..self.input(row)
        }
    }

    /// For the reading help: the article's effective category and style.
    fn input(&self, row: &AiRow) -> Input {
        Input {
            id: row.id,
            title: row.title.clone(),
            content: row.content.clone(),
            source: row.source_title.clone(),
            category: row.category.clone(),
            same_language: self.same_language(row),
            style: self.settings.style(&row.category),
            rating: row.rating,
        }
    }

    /// The article is in the target language (as its feed says, or as
    /// guessed): keep its title, no reading version.
    fn same_language(&self, row: &AiRow) -> bool {
        super::same_language(
            self.settings,
            row.language.as_deref(),
            &row.title,
            &row.content,
        )
    }

    fn count(&self, usage: Usage) -> Result<(), String> {
        let kind = self.provider.kind();
        self.db
            .add_usage(
                &super::usage_month(kind, self.now),
                usage,
                super::provider_cost_chf(kind, usage, self.now),
            )
            .map_err(fail)
    }

    /// The opened article. `true` if it asked something. Prepared in
    /// another style and still without reading help: both again in the
    /// style it has now (the user opened it).
    fn priority(&self, row: &AiRow, report: &mut StepReport) -> Result<bool, String> {
        // Only a title: the overview comes with the others, a reading help
        // never (nothing to explain).
        if crate::detect::title_only(&row.title, &row.content) {
            return Ok(false);
        }
        let input = self.input(row);
        let other_style = row.ai_style != Some(input.style);
        match (row.overview, row.summary) {
            (JobState::Pending, _) | (JobState::Done, JobState::Pending) if other_style => {
                let task = reading_task(&self.ask(), &input, true);
                let reply = self.provider.complete(&task);
                self.save_full(row, task.translate, input.style, reply, report)?;
                Ok(true)
            }
            (JobState::Done, JobState::Pending) => {
                let task = reading_task(&self.ask(), &input, false);
                let reply = self.provider.complete(&task);
                self.save_reading(row.id, task.translate, input.style, reply, report)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn save_packet(&self, out: PacketOutcome, report: &mut StepReport) -> Result<(), String> {
        report.requests += out.usages.len();
        for usage in out.usages {
            self.count(usage)?;
        }
        for item in &out.items {
            let keep = self
                .db
                .ai_article(item.id)
                .map_err(fail)?
                .is_some_and(|row| self.same_language(&row));
            self.db.save_overview(item, keep, self.now).map_err(fail)?;
            report.saved += 1;
        }
        for id in out.missing.iter().chain(&out.failed) {
            self.db.missed_overview(*id, self.now).map_err(fail)?;
        }
        for id in &out.refused {
            self.db
                .set_overview_state(*id, JobState::Refused, self.now)
                .map_err(fail)?;
            report.refused += 1;
        }
        if let Some(e) = out.error {
            report.stop = Some(Stop::Error(e));
        }
        Ok(())
    }

    fn save_reading(
        &self,
        id: i64,
        translate: bool,
        style: Style,
        reply: Result<super::Reply, AiError>,
        report: &mut StepReport,
    ) -> Result<(), String> {
        let reply = match reply {
            Ok(reply) => reply,
            Err(e) => {
                report.stop = Some(Stop::Error(e));
                return Ok(());
            }
        };
        report.requests += 1;
        self.count(reply.usage)?;
        let help = match reply.answer {
            Answer::Text(text) => check::reading(&text, translate, style).ok(),
            // Cut off in the reading version: „Für dich“ stays, the reader
            // shows the original (not asked again: it would be cut again).
            Answer::Truncated(text) => text
                .as_deref()
                .and_then(|t| check::salvage(t, None, style, self.choices))
                .map(|(_, help)| help),
            Answer::Refused(_) => {
                report.refused += 1;
                return self
                    .db
                    .set_summary_state(id, JobState::Refused, self.now)
                    .map_err(fail);
            }
        };
        match help {
            Some(help) => {
                self.db.save_reading(id, &help, self.now).map_err(fail)?;
                report.saved += 1;
                Ok(())
            }
            // Unusable: once more, then it fails (see `missed_reading`).
            None => self
                .db
                .missed_reading(id, self.now)
                .map(|_| ())
                .map_err(fail),
        }
    }

    fn save_full(
        &self,
        row: &AiRow,
        translate: bool,
        style: Style,
        reply: Result<super::Reply, AiError>,
        report: &mut StepReport,
    ) -> Result<(), String> {
        let reply = match reply {
            Ok(reply) => reply,
            Err(e) => {
                report.stop = Some(Stop::Error(e));
                return Ok(());
            }
        };
        report.requests += 1;
        self.count(reply.usage)?;
        let checked = match reply.answer {
            Answer::Text(text) => check::full(&text, row.id, translate, style, self.choices).ok(),
            Answer::Truncated(text) => text
                .as_deref()
                .and_then(|t| check::salvage(t, Some(row.id), style, self.choices))
                .and_then(|(overview, help)| Some((overview?, help))),
            Answer::Refused(_) => {
                self.db
                    .set_overview_state(row.id, JobState::Refused, self.now)
                    .map_err(fail)?;
                self.db
                    .set_summary_state(row.id, JobState::Refused, self.now)
                    .map_err(fail)?;
                report.refused += 1;
                return Ok(());
            }
        };
        match checked {
            Some((overview, help)) => {
                self.db
                    .save_overview(&overview, self.same_language(row), self.now)
                    .map_err(fail)?;
                // The AI put it into a category of the other style: the
                // reading help was asked in the wrong one; it comes again
                // in the right one (the article is still open).
                if overview.grade.style() == style {
                    self.db
                        .save_reading(row.id, &help, self.now)
                        .map_err(fail)?;
                } else {
                    self.db
                        .set_summary_state(row.id, JobState::Pending, self.now)
                        .map_err(fail)?;
                }
                report.saved += 1;
            }
            None => {
                self.db.missed_overview(row.id, self.now).map_err(fail)?;
            }
        }
        Ok(())
    }
}

/// Runs [`step`] until nothing is left or it stops (tests, `ai_probe`).
pub fn run_all(
    db: &Db,
    provider: &dyn Provider,
    settings: &AiSettings,
    now: i64,
    max_steps: usize,
) -> Result<StepReport, String> {
    let mut total = StepReport::default();
    for _ in 0..max_steps {
        let r = step(db, provider, settings, None, now)?;
        total.requests += r.requests;
        total.saved += r.saved;
        total.refused += r.refused;
        total.stop = r.stop;
        total.more = r.more;
        if !r.more || total.stop.is_some() {
            break;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::fake::Fake;
    use crate::db::{NewArticle, SeedCategory};

    const SEED: &[SeedCategory] = &[
        SeedCategory {
            name: "KI",
            sources: &[("KI-Blog", "https://ki.example/feed")],
        },
        SeedCategory {
            name: "Security",
            sources: &[("Sec-News", "https://sec.example/feed")],
        },
    ];
    const NOW: i64 = 1_800_000_000;

    fn article(n: usize, title: &str, age_secs: i64) -> NewArticle {
        NewArticle {
            guid: format!("g{n}"),
            link: None,
            title: title.into(),
            content: format!("Text zu {title}. Zweiter Satz."),
            published: Some(NOW - age_secs),
            image: None,
            revised: false,
        }
    }

    /// `ki` articles in source 1 (KI), `sec` in source 2 (Security), all
    /// within the window, plus one old one.
    fn db_with(ki: usize, sec: usize) -> Db {
        let mut db = Db::open_in_memory().unwrap();
        db.seed(SEED).unwrap();
        let ki: Vec<_> = (0..ki)
            .map(|n| article(n, &format!("Modell {n}"), n as i64 * 60))
            .collect();
        let sec: Vec<_> = (0..sec)
            .map(|n| article(1000 + n, &format!("Lücke {n}"), 3600 + n as i64 * 60))
            .collect();
        db.insert_articles(1, &ki, NOW).unwrap();
        db.insert_articles(2, &sec, NOW).unwrap();
        db.insert_articles(1, &[article(9999, "Alt", WINDOW_SECS + 10)], NOW)
            .unwrap();
        db
    }

    fn settings() -> AiSettings {
        AiSettings {
            products: vec!["Exchange".into()],
            ..AiSettings::default()
        }
    }

    #[test]
    fn kleine_pakete_das_sichtbare_zuerst() {
        let db = db_with(40, 30);
        let fake = Fake::inventing();
        let report = step(&db, &fake, &settings(), None, NOW).unwrap();
        assert_eq!((report.requests, report.saved), (4, 40));
        let tasks = fake.tasks();
        let sizes: Vec<usize> = tasks.iter().map(|t| t.ids.len()).collect();
        assert_eq!(sizes, [10; 4]);
        // Security ganz, dazu die neuesten der anderen Quelle.
        let done = |category: &str| {
            let rows = db.ai_rows(0).unwrap();
            rows.iter()
                .filter(|r| r.category == category && r.overview == JobState::Done)
                .count()
        };
        assert_eq!((done("Security"), done("KI")), (30, 10));
        // Reihenfolge: jede Quelle zuerst mit zweien, Älteres zuletzt.
        let mut db = db_with(3, 0);
        let old = |n: usize, days: i64| article(n, &format!("Alt {n}"), days * 86_400 + n as i64);
        db.insert_articles(2, &[old(1, 3)], NOW).unwrap();
        let rows = db.ai_rows(NOW - WINDOW_SECS).unwrap();
        let order: Vec<&str> = by_need(&rows, &settings(), NOW)
            .iter()
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(order, ["Modell 0", "Modell 1", "Modell 2", "Alt 1"]);
    }

    #[test]
    fn ganzer_artikel_vor_der_lesehilfe() {
        use crate::fetch::{Fetched, Kind};
        let mut db = db_with(0, 0);
        let mut teaser = article(1, "Exchange: Lücke wird aktiv ausgenutzt", 60);
        teaser.link = Some("https://sec.example/1".into());
        teaser.content = "Angreifer nutzen die Lücke in Exchange.".into();
        db.insert_articles(2, &[teaser], NOW).unwrap();
        let body = "<p>Angreifer nutzen die Lücke in Exchange aktiv aus, der ganze Artikel \
                    steht nur auf der Seite.</p>"
            .repeat(8);
        let fetch = |_: &str, kind: Kind| {
            assert_eq!(kind, Kind::Article);
            Ok(Fetched {
                body: format!("<html><body><article>{body}</article></body></html>").into_bytes(),
                ..Fetched::default()
            })
        };
        let fake = Fake::inventing();
        for _ in 0..3 {
            step_with(&db, &fake, &settings(), None, Some(&fetch), NOW).unwrap();
        }
        let tasks = fake.tasks();
        assert_eq!(tasks.len(), 2, "Überblick und Lesehilfe");
        assert!(!tasks[0].user.contains("nur auf der Seite"));
        assert!(tasks[1].user.contains("nur auf der Seite"));
    }

    #[test]
    fn deepseek_und_claude_teilen_das_budget() {
        let db = db_with(2, 0);
        let mut s = settings();
        s.set_provider(AiProvider::DeepSeek);
        s.budget_chf = 1.0;
        for provider in AiProvider::WITH_KEY {
            assert!(!budget_used_up(&db, &s, NOW).unwrap());
            let month = super::super::usage_month(provider, NOW);
            db.add_usage(&month, Usage::default(), 0.6).unwrap();
        }
        assert!(budget_used_up(&db, &s, NOW).unwrap());
        s.set_provider(AiProvider::Codex);
        assert!(!budget_used_up(&db, &s, NOW).unwrap());
    }

    #[test]
    fn abo_pakete_zu_25_security_zuerst_nur_7_tage() {
        let db = db_with(40, 30);
        let fake = Fake::inventing().as_codex();
        let report = step(&db, &fake, &settings(), None, NOW).unwrap();
        assert!(report.more);
        assert_eq!(report.requests, 2);
        // Ein Paket hält nur eine Art: zuerst die 30 aus „Security“.
        assert_eq!(report.saved, 30);
        let tasks = fake.tasks();
        assert_eq!(tasks.len(), 2);
        assert!(tasks.iter().all(|t| t.kind == TaskKind::Overview));
        assert!(tasks.iter().all(|t| t.style == Style::Security));
        let mut sizes: Vec<usize> = tasks.iter().map(|t| t.ids.len()).collect();
        sizes.sort();
        assert_eq!(sizes, [5, 25]);
        let rows = db.ai_rows(0).unwrap();
        let sec_done = rows
            .iter()
            .filter(|r| r.category == "Security" && r.overview == JobState::Done)
            .count();
        assert_eq!(sec_done, 30);
        // Dann „KI“ als News: 25 + 15.
        step(&db, &fake, &settings(), None, NOW).unwrap();
        let tasks = fake.tasks();
        assert!(tasks[2..].iter().all(|t| t.style == Style::News));
        assert!(tasks[2].user.contains("source_category=\"KI\""));
        assert!(tasks.iter().all(|t| t.categories == ["KI", "Security"]));
        let mut sizes: Vec<usize> = tasks[2..].iter().map(|t| t.ids.len()).collect();
        sizes.sort();
        assert_eq!(sizes, [15, 25]);
        // Der Rest (auch die Lesehilfen für 40 ⭐), dann nichts mehr; der
        // alte Artikel bleibt offen.
        let total = run_all(&db, &fake, &settings(), NOW, 60).unwrap();
        assert!(!total.more);
        let rows = db.ai_rows(0).unwrap();
        let old = rows.iter().find(|r| r.title == "Alt").unwrap();
        assert_eq!(old.overview, JobState::Pending);
        assert!(
            rows.iter()
                .filter(|r| r.title != "Alt")
                .all(|r| r.overview == JobState::Done)
        );
        // Verbrauch gezählt.
        let month = super::super::usage_month(AiProvider::Codex, NOW);
        let month = db.month_usage(&month).unwrap();
        assert_eq!(month.requests as usize, fake.tasks().len());
    }

    #[test]
    fn ablehnung_halbiert_bis_zum_einzelnen() {
        let db = db_with(0, 8);
        let fake = Fake::inventing().refuse_titles("Lücke 5");
        let report = step(&db, &fake, &settings(), None, NOW).unwrap();
        // 8 → 4+4 → (2+2) → (1+1): 1 + 2 + 2 + 2 = 7 Anfragen.
        assert_eq!(report.requests, 7);
        assert_eq!(report.refused, 1);
        assert_eq!(report.saved, 7);
        let rows = db.ai_rows(0).unwrap();
        let refused = rows.iter().find(|r| r.title == "Lücke 5").unwrap();
        assert_eq!(refused.overview, JobState::Refused);
        // Wird nicht wiederholt.
        let before = fake.tasks().len();
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        assert!(
            fake.tasks()[before..]
                .iter()
                .all(|t| !t.ids.contains(&refused.id))
        );
    }

    #[test]
    fn lesehilfe_fuer_rot_und_gelb_rot_zuerst() {
        let mut db = db_with(0, 0);
        db.insert_articles(
            2,
            &[
                article(1, "Neue Funktion in Teams", 10),
                article(2, "Exchange: Lücke wird aktiv ausgenutzt", 20),
                article(3, "Patch für Exchange", 30),
                article(4, "Wetterbericht", 40),
            ],
            NOW,
        )
        .unwrap();
        let fake = Fake::inventing();
        // Nach dem Überblick: 🔴 vor 🟡 (zwei laufen gleichzeitig, die
        // Reihenfolge der Anfragen selbst ist daher offen).
        step(&db, &fake, &settings(), None, NOW).unwrap();
        let rows = db.ai_rows(0).unwrap();
        let jobs: Vec<&str> = summary_jobs(&rows, &settings(), false)
            .iter()
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(
            jobs,
            [
                "Exchange: Lücke wird aktiv ausgenutzt",
                "Patch für Exchange"
            ]
        );
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let tasks = fake.tasks();
        let summaries: Vec<&Task> = tasks
            .iter()
            .filter(|t| t.kind == TaskKind::Reading)
            .collect();
        assert_eq!(summaries.len(), 2, "nur 🔴 und 🟡");
        assert!(summaries.iter().all(|t| t.translate), "englische Quelle");
        let rows = db.ai_rows(0).unwrap();
        let by_title = |t: &str| rows.iter().find(|r| r.title == t).unwrap();
        let critical = by_title("Exchange: Lücke wird aktiv ausgenutzt");
        assert_eq!(critical.rating, Some(Rating::Critical));
        assert_eq!(critical.summary, JobState::Done);
        let a = db.article(critical.id).unwrap().unwrap();
        assert!(a.assessment_de.unwrap().starts_with("Betrifft dich"));
        assert!(a.reading_de.unwrap().starts_with("## "));
        assert_eq!(by_title("Patch für Exchange").summary, JobState::Done);
        assert_eq!(by_title("Wetterbericht").summary, JobState::Pending);
    }

    #[test]
    fn geoeffneter_artikel_zuerst_und_ganz() {
        let db = db_with(3, 0);
        let old = db
            .ai_rows(0)
            .unwrap()
            .into_iter()
            .find(|r| r.title == "Alt")
            .unwrap();
        let fake = Fake::inventing();
        let report = step(&db, &fake, &settings(), Some(old.id), NOW).unwrap();
        assert_eq!(report.requests, 1);
        assert!(report.more);
        assert_eq!(fake.tasks()[0].kind, TaskKind::Full);
        let a = db.article(old.id).unwrap().unwrap();
        assert_eq!(a.overview, JobState::Done);
        assert_eq!(a.summary, JobState::Done);
        assert!(a.assessment_de.is_some());
        assert!(a.reading_de.is_some());
        assert_eq!(a.summary_de, None, "keine Kurzfassung mehr");
        // Nochmals geöffnet: nichts mehr zu tun, es geht mit dem Rest weiter.
        let report = step(&db, &fake, &settings(), Some(old.id), NOW).unwrap();
        assert_eq!(fake.tasks()[1].kind, TaskKind::Overview);
        assert_eq!(report.saved, 3);
    }

    #[test]
    fn budget_aufgebraucht_keine_anfragen() {
        let db = db_with(5, 0);
        let fake = Fake::inventing();
        let mut s = settings();
        s.budget_chf = 0.0;
        let report = step(&db, &fake, &s, None, NOW).unwrap();
        assert_eq!(report.stop, Some(Stop::Budget));
        assert!(fake.tasks().is_empty());
        // Budget knapp: ein Schritt, dann Schluss.
        s.budget_chf = 0.000_001;
        run_all(&db, &fake, &s, NOW, 10).unwrap();
        assert_eq!(fake.tasks().len(), 1);
        // Neuer Monat: es geht weiter.
        let next_month = NOW + 31 * 86_400;
        assert!(!budget_used_up(&db, &s, next_month).unwrap());
    }

    #[test]
    fn fehler_stoppt_und_laesst_offen() {
        let db = db_with(5, 0);
        let fake = Fake::inventing();
        fake.fail_with(AiError::Unauthorized);
        let report = step(&db, &fake, &settings(), None, NOW).unwrap();
        assert_eq!(report.stop, Some(Stop::Error(AiError::Unauthorized)));
        assert!(!report.more);
        assert_eq!(status(&db, &settings(), NOW).unwrap().open, 5);
        assert_eq!(db.month_usage(&month_key(NOW)).unwrap().requests, 0);
    }

    #[test]
    fn fehlende_und_abgeschnittene_werden_wiederholt_dann_aufgegeben() {
        let db = db_with(1, 0);
        let fake = Fake::inventing().truncate_titles("Modell 0");
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let row = db
            .ai_rows(0)
            .unwrap()
            .into_iter()
            .find(|r| r.title == "Modell 0")
            .unwrap();
        assert_eq!(row.overview, JobState::Failed);
        assert_eq!(fake.tasks().len(), crate::db::MAX_TRIES as usize);
    }

    #[test]
    fn unbrauchbare_lesehilfe_einmal_wiederholt() {
        // „Modell 0“ is ⭐ (fake: every KI article is important): reading help.
        let db = db_with(1, 0);
        let fake = Fake::inventing().garbage_reading("Modell 0", 1);
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let id = db
            .ai_rows(0)
            .unwrap()
            .into_iter()
            .find(|r| r.title == "Modell 0")
            .unwrap()
            .id;
        let a = db.article(id).unwrap().unwrap();
        assert_eq!(a.summary, JobState::Done, "zweiter Versuch klappt");
        let readings = fake
            .tasks()
            .iter()
            .filter(|t| t.kind == TaskKind::Reading)
            .count();
        assert_eq!(readings, 2);

        // Twice unusable: it fails, no third request by itself.
        let db = db_with(1, 0);
        let fake = Fake::inventing().garbage_reading("Modell 0", 5);
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let a = db.article(id).unwrap().unwrap();
        assert_eq!(a.summary, JobState::Failed);
        let readings = fake
            .tasks()
            .iter()
            .filter(|t| t.kind == TaskKind::Reading)
            .count();
        assert_eq!(readings, crate::db::READING_TRIES as usize);
        // „Nochmal versuchen“: once more.
        db.retry_reading(id).unwrap();
        assert_eq!(db.article(id).unwrap().unwrap().summary, JobState::Pending);
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let readings = fake
            .tasks()
            .iter()
            .filter(|t| t.kind == TaskKind::Reading)
            .count();
        assert_eq!(readings, 2 * crate::db::READING_TRIES as usize);
    }

    #[test]
    fn nur_titel_ohne_lesehilfe() {
        let mut db = Db::open_in_memory().unwrap();
        db.seed(SEED).unwrap();
        let mut gallery = article(1, "iOS 27.3", 60);
        gallery.content =
            "iOS 27.3 (<a href=\"https://wf.example/screenshots/1.html\">Weiter lesen</a>)".into();
        db.insert_articles(1, &[gallery], NOW).unwrap();
        let fake = Fake::inventing();
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let row = db
            .ai_rows(0)
            .unwrap()
            .into_iter()
            .find(|r| r.title == "iOS 27.3")
            .unwrap();
        // Rated like every article, but no reading help asked – opened or not.
        assert_eq!(row.overview, JobState::Done);
        step(&db, &fake, &settings(), Some(row.id), NOW).unwrap();
        assert!(
            fake.tasks().iter().all(|t| t.kind == TaskKind::Overview),
            "{:?}",
            fake.tasks().iter().map(|t| t.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn deutsche_quelle_behaelt_titel() {
        let db = db_with(1, 0);
        db.set_source_language(1, Some("de")).unwrap();
        let fake = Fake::inventing();
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        assert!(fake.tasks()[0].user.contains("same_language=\"yes\""));
        let list = db.articles(crate::db::Filter::All, 10).unwrap();
        let row = list
            .iter()
            .find(|r| r.original_title == "Modell 0")
            .unwrap();
        assert_eq!(row.title_de, None);
        assert_eq!(row.title, "Modell 0");
    }

    #[test]
    fn deutsche_quelle_ohne_lesefassung() {
        let mut db = db_with(0, 0);
        db.set_source_language(2, Some("de")).unwrap();
        db.insert_articles(
            2,
            &[article(1, "Exchange: Lücke wird aktiv ausgenutzt", 10)],
            NOW,
        )
        .unwrap();
        let fake = Fake::inventing();
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let reading: Vec<Task> = fake
            .tasks()
            .into_iter()
            .filter(|t| t.kind == TaskKind::Reading)
            .collect();
        assert_eq!(reading.len(), 1);
        assert!(!reading[0].translate);
        assert!(reading[0].user.contains("ohne Lesefassung"));
        let id = reading[0].ids[0];
        let a = db.article(id).unwrap().unwrap();
        assert_eq!(a.summary, JobState::Done);
        assert!(a.assessment_de.is_some());
        assert_eq!(a.reading_de, None);
    }

    #[test]
    fn abgeschnittene_lesefassung_behaelt_einschaetzung() {
        let mut db = db_with(0, 0);
        db.insert_articles(
            2,
            &[
                article(1, "Exchange: Lücke wird aktiv ausgenutzt (lang)", 10),
                article(2, "Veraltet (lang)", WINDOW_SECS + 100),
            ],
            NOW,
        )
        .unwrap();
        let fake = Fake::inventing().truncate_reading("(lang)");
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let rows = db.ai_rows(0).unwrap();
        let row = rows
            .iter()
            .find(|r| r.title.starts_with("Exchange"))
            .unwrap();
        let a = db.article(row.id).unwrap().unwrap();
        assert_eq!(a.summary, JobState::Done, "nicht nochmals fragen");
        assert!(a.assessment_de.is_some());
        assert_eq!(a.reading_de, None, "Original zeigen");
        // Geöffnet (Überblick und Lesehilfe zusammen): genauso.
        let old = rows
            .iter()
            .find(|r| r.title.starts_with("Veraltet"))
            .unwrap();
        step(&db, &fake, &settings(), Some(old.id), NOW).unwrap();
        let a = db.article(old.id).unwrap().unwrap();
        assert_eq!(a.overview, JobState::Done);
        assert_eq!(a.summary, JobState::Done);
        assert!(a.assessment_de.is_some());
        assert_eq!(a.reading_de, None);
    }

    #[test]
    fn status_zaehlt_offenes_und_kosten() {
        let db = db_with(3, 2);
        let s = status(&db, &settings(), NOW).unwrap();
        assert_eq!(s.open, 5);
        assert_eq!(s.month_cost_chf, 0.0);
        let fake = Fake::inventing();
        ping(&db, &fake, NOW).unwrap();
        assert!(status(&db, &settings(), NOW).unwrap().month_cost_chf > 0.0);
        assert_eq!(month_key(NOW).len(), 7);
    }

    #[test]
    fn news_wichtige_bekommen_lesehilfe() {
        let mut db = db_with(0, 0);
        db.insert_articles(
            1,
            &[
                article(1, "Neues Modell Claude 9 ist da", 10),
                article(2, "Studie zu Chatbots", 20),
                article(3, "Exchange: Lücke wird aktiv ausgenutzt", 30),
            ],
            NOW,
        )
        .unwrap();
        let fake = Fake::inventing();
        run_all(&db, &fake, &settings(), NOW, 10).unwrap();
        let rows = db.ai_rows(0).unwrap();
        let by_title = |t: &str| rows.iter().find(|r| r.title == t).unwrap();
        let model = by_title("Neues Modell Claude 9 ist da");
        assert!(model.important);
        assert_eq!(model.ai_style, Some(Style::News));
        assert_eq!(model.summary, JobState::Done, "⭐ bekommt Lesehilfe");
        let a = db.article(model.id).unwrap().unwrap();
        assert!(a.marks.contains(&crate::ai::Mark::NewModel));
        assert!(a.technical_de.is_some());
        assert_eq!(a.rating, None);
        assert_eq!(by_title("Studie zu Chatbots").summary, JobState::Pending);
        // Eine Lücke aus einer News-Quelle legt die KI nach Security
        // (Etappe 20): dort gilt das Profil, 🔴 bekommt die Lesehilfe.
        let exchange = by_title("Exchange: Lücke wird aktiv ausgenutzt");
        assert_eq!(exchange.category, "Security");
        assert_eq!(exchange.source_category, "KI");
        assert_eq!(exchange.ai_style, Some(Style::Security));
        assert_eq!(exchange.rating, Some(Rating::Critical));
        assert_eq!(exchange.summary, JobState::Done);
        let readings: Vec<Task> = fake
            .tasks()
            .into_iter()
            .filter(|t| t.kind == TaskKind::Reading)
            .collect();
        assert_eq!(readings.len(), 2);
        let style_of = |id: i64| readings.iter().find(|t| t.ids == [id]).unwrap().style;
        assert_eq!(style_of(model.id), Style::News);
        assert_eq!(style_of(exchange.id), Style::Security);
    }

    #[test]
    fn wechsel_der_art_nur_nach_rueckfrage() {
        let db = db_with(3, 2);
        let fake = Fake::inventing();
        // Wie vor 0.3.5: alles als Sicherheit.
        let mut old = settings();
        old.set_category("KI", Style::Security, "");
        run_all(&db, &fake, &old, NOW, 10).unwrap();
        assert!(restyles(&db, &old, NOW).unwrap().is_empty());
        // Mit 0.3.5 ist „KI“ News: fragen, nicht still neu machen.
        let now_settings = settings();
        let asked = restyles(&db, &now_settings, NOW).unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].category, "KI");
        assert_eq!(asked[0].style, Style::News);
        assert_eq!(asked[0].articles, 3, "der alte zählt nicht");
        let before = fake.tasks().len();
        let report = run_all(&db, &fake, &now_settings, NOW, 10).unwrap();
        assert_eq!(report.requests, 0, "nichts ohne Rückfrage");
        assert_eq!(fake.tasks().len(), before);
        assert_eq!(status(&db, &now_settings, NOW).unwrap().open, 0);
        // Geöffnet: der Artikel kommt in der neuen Art, ganz.
        let rows = db.ai_rows(0).unwrap();
        let opened = rows
            .iter()
            .find(|r| r.title == "Modell 0" && r.summary == JobState::Pending)
            .unwrap();
        step(&db, &fake, &now_settings, Some(opened.id), NOW).unwrap();
        let last = fake.tasks().pop().unwrap();
        assert_eq!(last.kind, TaskKind::Full);
        assert_eq!(last.style, Style::News);
        let a = db.article(opened.id).unwrap().unwrap();
        assert_eq!(a.ai_style, Some(Style::News));
        assert_eq!(restyles(&db, &now_settings, NOW).unwrap()[0].articles, 2);
        // Ja gesagt: die übrigen kommen in der neuen Art.
        for r in restyles(&db, &now_settings, NOW).unwrap() {
            db.restyle(r.category_id, r.style, NOW - WINDOW_SECS)
                .unwrap();
        }
        run_all(&db, &fake, &now_settings, NOW, 10).unwrap();
        assert!(restyles(&db, &now_settings, NOW).unwrap().is_empty());
        let rows = db.ai_rows(0).unwrap();
        assert!(
            rows.iter()
                .filter(|r| r.category == "KI" && r.title != "Alt")
                .all(|r| r.ai_style == Some(Style::News))
        );
        assert!(
            rows.iter()
                .filter(|r| r.category == "Security")
                .all(|r| r.ai_style == Some(Style::Security))
        );
    }

    /// The lead case of stage 20: „Start11 Download – Startmenü von Windows
    /// 11 anpassen“ from a downloads feed filed under Security. The AI puts
    /// it into the news category „Software“: no rating, no „betrifft dich“,
    /// although „Windows 11“ is a product in use; a real vulnerability from
    /// the same feed stays in Security.
    #[test]
    fn start11_landet_in_news_ohne_betrifft_dich() {
        const SEED: &[SeedCategory] = &[
            SeedCategory {
                name: "Security",
                sources: &[("WinFuture Neueste Downloads", "https://wf.example/feed")],
            },
            SeedCategory {
                name: "Software",
                sources: &[("Software-Blog", "https://sw.example/feed")],
            },
        ];
        let mut db = Db::open_in_memory().unwrap();
        db.seed(SEED).unwrap();
        db.insert_articles(
            1,
            &[
                article(
                    1,
                    "Start11 Download – Startmenü von Windows 11 anpassen",
                    60,
                ),
                article(2, "Windows 11: Lücke wird aktiv ausgenutzt", 120),
            ],
            NOW,
        )
        .unwrap();
        let mut settings = AiSettings {
            products: vec!["Windows 11".into()],
            ..AiSettings::default()
        };
        settings.set_category("Software", Style::News, "");
        let fake = Fake::inventing();
        run_all(&db, &fake, &settings, NOW, 10).unwrap();
        // Die Anfrage: Kategorie als Auswahl, die der Quelle als Hinweis.
        let overview = fake
            .tasks()
            .into_iter()
            .find(|t| t.kind == TaskKind::Overview)
            .unwrap();
        assert_eq!(overview.categories, ["Security", "Software"]);
        assert!(overview.user.contains("source_category=\"Security\""));
        let mut rows = db.articles(crate::db::Filter::All, 10).unwrap();
        super::super::arrange(&mut rows, super::super::Keep::All, &settings, NOW);
        let by = |t: &str| {
            rows.iter()
                .find(|r| r.original_title.starts_with(t))
                .unwrap()
        };
        let start11 = by("Start11");
        assert_eq!(start11.category, "Software");
        assert_eq!(start11.source_title, "WinFuture Neueste Downloads");
        assert_eq!(start11.rating, None, "kein 🟡 durch „Windows 11“");
        assert!(!start11.important);
        assert_eq!(start11.significance, Some(1));
        let a = db.article(start11.id).unwrap().unwrap();
        assert_eq!(a.ai_style, Some(Style::News));
        assert_eq!(
            a.reason_de.as_deref(),
            Some("Kleinere Meldung ohne grosse Tragweite.")
        );
        // Keine Lesehilfe auf Vorrat (nicht ⭐, nicht 🔴/🟡).
        assert_eq!(a.summary, JobState::Pending);
        let mut mine = db.articles(crate::db::Filter::All, 10).unwrap();
        super::super::arrange(&mut mine, super::super::Keep::Mine, &settings, NOW);
        assert_eq!(mine.len(), 1);
        let lucke = by("Windows 11: Lücke");
        assert_eq!(mine[0].id, lucke.id);
        assert_eq!(lucke.category, "Security");
        assert_eq!(lucke.rating, Some(Rating::Critical));
        assert_eq!(lucke.significance, Some(3));
    }

    /// Without AI the source's category counts, and the safety net only
    /// raises titles about security.
    #[test]
    fn ohne_ki_gilt_die_quelle() {
        let mut db = db_with(0, 0);
        db.insert_articles(
            2,
            &[
                article(1, "Start11 Download für Windows 11", 60),
                article(2, "Exchange: kritische Lücke", 60),
            ],
            NOW,
        )
        .unwrap();
        let mut rows = db.articles(crate::db::Filter::All, 10).unwrap();
        super::super::arrange(&mut rows, super::super::Keep::All, &settings(), NOW);
        rows.retain(|r| r.title != "Alt");
        assert!(rows.iter().all(|r| r.category == "Security" && !r.rated));
        let rating = |t: &str| {
            rows.iter()
                .find(|r| r.original_title.starts_with(t))
                .unwrap()
                .rating
        };
        assert_eq!(rating("Exchange"), Some(Rating::Relevant));
        assert_eq!(rating("Start11"), None);
    }

    /// The AI moves an article into the other style in a full request (the
    /// user opened it before its overview): the reading help asked in the
    /// old style is dropped and comes again in the new one.
    #[test]
    fn ganze_anfrage_mit_anderer_art_fragt_die_lesehilfe_neu() {
        let mut db = db_with(0, 0);
        db.insert_articles(2, &[article(1, "Tool-Download: Editor 3.0", 60)], NOW)
            .unwrap();
        let id = db.articles(crate::db::Filter::All, 1).unwrap()[0].id;
        let fake = Fake::inventing();
        step(&db, &fake, &settings(), Some(id), NOW).unwrap();
        let a = db.article(id).unwrap().unwrap();
        assert_eq!(a.category_name, "KI");
        assert_eq!(a.ai_style, Some(Style::News));
        assert_eq!(a.summary, JobState::Pending);
        assert_eq!(fake.tasks()[0].kind, TaskKind::Full);
        assert_eq!(fake.tasks()[0].style, Style::Security);
        step(&db, &fake, &settings(), Some(id), NOW).unwrap();
        let tasks = fake.tasks();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[1].kind, TaskKind::Reading);
        assert_eq!(tasks[1].style, Style::News);
        let a = db.article(id).unwrap().unwrap();
        assert_eq!(a.summary, JobState::Done);
        assert!(a.assessment_de.is_some(), "Kurz gesagt");
    }
}
