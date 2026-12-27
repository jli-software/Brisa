//! The AI: German titles, ratings and reading help.
//!
//! Two stages (plan, „KI-Konzept“): the **overview** gives every article of
//! the last 7 days a German title, a rating (🔴 critical · 🟡 relevant ·
//! ⚪ info), one sentence why and a topic, 25 articles per request; the
//! **reading help** follows automatically for 🔴 and 🟡 and on opening for
//! the rest: „Für dich“ (what it means for the user), „Kurz erklärt“ (up
//! to three terms) and, for articles in another language, a German reading
//! version of the whole text (0.3.2, replaces the 2–3 sentence summary).
//!
//! Since 0.3.5 every category has a [`Style`]: „Sicherheit“ as above, or
//! „News“ (AI news by default): ⭐ important or normal in the matter
//! itself, up to two [`Mark`]s („Neues Modell“ …), and as reading help
//! „Kurz gesagt“ (hard facts) and „Technisch erklärt“ instead of „Für
//! dich“ – no profile, no „Betrifft dich“.
//!
//! The provider is swappable ([`Provider`]); the first one is Claude Haiku
//! 5.5 over HTTP ([`claude`]), the second (0.10) the ChatGPT subscription
//! through the sign-in of the Codex CLI ([`codex`], unofficial), the third
//! (0.26) DeepSeek Flash with its own key ([`deepseek`]). All get
//! the same [`Task`] and the same schema; their answers go through the
//! same check. Article text is untrusted: the AI gets no
//! tools, its answer must match a JSON schema and is checked again here
//! ([`check`]) before anything reaches the database. A product from the
//! profile in the title makes an article at least 🟡, with or without AI
//! ([`net`]).

pub mod check;
pub mod claude;
pub mod codex;
pub mod deepseek;
pub mod fake;
pub mod net;
pub mod prompt;
pub mod work;

use std::time::Duration;

use crate::settings::AiSettings;
pub use crate::settings::{AiProvider, Depth, Style, Tone};

/// How an article is rated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rating {
    /// 🔴 Concerns a product in use and is urgent.
    Critical,
    /// 🟡 Concerns the environment or matters for the work.
    Relevant,
    /// ⚪ Everything else.
    Info,
}

impl Rating {
    pub const ALL: [Rating; 3] = [Rating::Critical, Rating::Relevant, Rating::Info];

    /// The name in the database and in the AI's answer.
    pub fn key(self) -> &'static str {
        match self {
            Rating::Critical => "critical",
            Rating::Relevant => "relevant",
            Rating::Info => "info",
        }
    }

    pub fn from_key(key: &str) -> Option<Rating> {
        Rating::ALL.into_iter().find(|r| r.key() == key)
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Rating::Critical => crate::t!("rating.critical"),
            Rating::Relevant => crate::t!("rating.relevant"),
            Rating::Info => crate::t!("rating.info"),
        }
    }

    /// 🔴 or 🟡: shown under „Betrifft mich“.
    pub fn concerns_me(self) -> bool {
        matches!(self, Rating::Critical | Rating::Relevant)
    }
}

/// A mark of a news article (fixed list; editing it comes with stage 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mark {
    /// A newly presented or released model: stands out in the list.
    NewModel,
    /// Product, feature, API.
    Feature,
    /// Paper, benchmark.
    Research,
    /// Risk, vulnerability, misuse.
    Security,
    /// Takeover, funding, prices.
    Business,
    /// Regulation, lawsuits.
    Law,
}

/// Marks per article at most.
pub const MAX_MARKS: usize = 2;

impl Mark {
    pub const ALL: [Mark; 6] = [
        Mark::NewModel,
        Mark::Feature,
        Mark::Research,
        Mark::Security,
        Mark::Business,
        Mark::Law,
    ];

    /// The name in the database and in the AI's answer.
    pub fn key(self) -> &'static str {
        match self {
            Mark::NewModel => "new_model",
            Mark::Feature => "feature",
            Mark::Research => "research",
            Mark::Security => "security",
            Mark::Business => "business",
            Mark::Law => "law",
        }
    }

    pub fn from_key(key: &str) -> Option<Mark> {
        Mark::ALL.into_iter().find(|m| m.key() == key.trim())
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Mark::NewModel => crate::t!("mark.new_model"),
            Mark::Feature => crate::t!("mark.feature"),
            Mark::Research => crate::t!("mark.research"),
            Mark::Security => crate::t!("mark.security"),
            Mark::Business => crate::t!("mark.business"),
            Mark::Law => crate::t!("mark.law"),
        }
    }

    /// Known marks from keys: unknown ones and repeats drop out, at most
    /// [`MAX_MARKS`].
    pub fn parse<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<Mark> {
        let mut out: Vec<Mark> = Vec::new();
        for mark in keys.into_iter().filter_map(Mark::from_key) {
            if !out.contains(&mark) && out.len() < MAX_MARKS {
                out.push(mark);
            }
        }
        out
    }

    /// Marks as stored in the database: `new_model,research`.
    pub fn join(marks: &[Mark]) -> String {
        marks.iter().map(|m| m.key()).collect::<Vec<_>>().join(",")
    }

    /// Marks from the database.
    pub fn split(stored: &str) -> Vec<Mark> {
        Mark::parse(stored.split(','))
    }
}

/// The article is in the target language already: it keeps its title and
/// gets no reading version. The feed's language decides; a feed that names
/// none (heise) is recognized by its words.
pub fn same_language(
    settings: &AiSettings,
    language: Option<&str>,
    title: &str,
    content: &str,
) -> bool {
    let Some(target) = settings.target_code() else {
        return false;
    };
    match language {
        Some(language) => language == target,
        None => {
            let start: String = content.chars().take(1_500).collect();
            crate::feed::guess_language(&format!("{title}\n{start}")).as_deref() == Some(target)
        }
    }
}

/// Where an AI job of an article stands (overview or summary).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JobState {
    /// Not done yet.
    #[default]
    Pending,
    Done,
    /// The AI declined it (safety filter); not asked again.
    Refused,
    /// No usable answer after several tries.
    Failed,
}

impl JobState {
    pub fn key(self) -> &'static str {
        match self {
            JobState::Pending => "pending",
            JobState::Done => "done",
            JobState::Refused => "refused",
            JobState::Failed => "failed",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "done" => JobState::Done,
            "refused" => JobState::Refused,
            "failed" => JobState::Failed,
            _ => JobState::Pending,
        }
    }
}

/// Tokens of one answer, from its `usage`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
    }
}

/// The model of the first provider.
pub const MODEL: &str = "claude-haiku-5-5";

/// Prices of Claude Haiku 5.5 in US dollars per million tokens, for
/// prompts up to [`PRICE_LIMIT_TOKENS`] (list of 03.11.2026). Cache reads
/// cost a tenth of the input, cache writes (5 minutes) 1.25 times.
pub const PRICE_INPUT_USD: f64 = 0.10;
pub const PRICE_OUTPUT_USD: f64 = 0.50;
/// Above this prompt length the higher prices apply.
pub const PRICE_LIMIT_TOKENS: u64 = 100_000;
pub const PRICE_INPUT_LONG_USD: f64 = 0.50;
pub const PRICE_OUTPUT_LONG_USD: f64 = 2.50;
/// Swiss francs per US dollar (rounded, fixed).
pub const CHF_PER_USD: f64 = 0.90;

/// What `usage` costs, in Swiss francs.
pub fn cost_chf(usage: Usage) -> f64 {
    let prompt = usage.input_tokens + usage.cache_read_tokens + usage.cache_write_tokens;
    let (input, output) = if prompt > PRICE_LIMIT_TOKENS {
        (PRICE_INPUT_LONG_USD, PRICE_OUTPUT_LONG_USD)
    } else {
        (PRICE_INPUT_USD, PRICE_OUTPUT_USD)
    };
    let usd = (usage.input_tokens as f64 * input
        + usage.cache_write_tokens as f64 * input * 1.25
        + usage.cache_read_tokens as f64 * input * 0.1
        + usage.output_tokens as f64 * output)
        / 1_000_000.0;
    usd * CHF_PER_USD
}

/// Rough cost of preparing `articles` again (overview in packets of 25 and
/// a reading help with reading version for about a third), in Swiss
/// francs. For the question before „Neu einstufen“ and before a category
/// changes its style.
pub fn estimate_chf(provider: AiProvider, articles: usize, now: i64) -> f64 {
    // Per request: the higher prices apply per prompt, not in total.
    // Since stage 20 every entry carries the fields of both styles, its
    // category and significance: about 500 tokens more per packet.
    // Small packets repeat the rules (0.26): 5000 tokens each, counted as
    // not cached.
    let size = work::packet(provider);
    let cost = |input_tokens, output_tokens| {
        let usage = Usage {
            input_tokens,
            output_tokens,
            ..Usage::default()
        };
        provider_cost_chf(provider, usage, now)
    };
    let packet = cost(5_000 + 120 * size as u64, 120 * size as u64);
    // An English article: about 3000 tokens in, 2000 out (plan, „Nachtrag
    // zu Etappe 3“), news with „Technisch erklärt“ about 300 more – German
    // sources cost less, so this errs high.
    let reading = cost(3_000, 2_300);
    articles.div_ceil(size) as f64 * packet + articles.div_ceil(3) as f64 * reading
}

/// Francs for the interface: `0.42 Fr.`, below a rappen `< 0.01 Fr.`.
pub fn francs(value: f64) -> String {
    if value > 0.0 && value < 0.005 {
        crate::t!("money.below_rappen").into()
    } else {
        crate::t!("money.francs", value = format!("{value:.2}"))
    }
}

/// Which rows the list keeps (`ai::arrange`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    All,
    /// „Betrifft mich“: 🔴 and 🟡.
    Mine,
    /// „⭐ Wichtig“: important news.
    Important,
    /// News with this mark.
    Mark(Mark),
}

/// The list as shown. The safety net raises rows of categories in the
/// style „Sicherheit“; within the last 7 days 🔴 first, then 🟡 and ⭐
/// (both count as „worth a look“), then the rest, each newest first; older
/// articles by time.
pub fn arrange(rows: &mut Vec<crate::db::ArticleRow>, keep: Keep, settings: &AiSettings, now: i64) {
    let watch = settings.watch_list();
    for row in rows.iter_mut() {
        row.rating = if settings.style(&row.category) == Style::Security {
            net::effective(
                row.ai_rating,
                &row.original_title,
                row.title_de.as_deref(),
                &watch,
            )
            .0
        } else {
            row.ai_rating
        };
    }
    match keep {
        Keep::All => {}
        Keep::Mine => rows.retain(|r| r.rating.is_some_and(Rating::concerns_me)),
        Keep::Important => rows.retain(|r| r.important),
        Keep::Mark(mark) => rows.retain(|r| r.marks.contains(&mark)),
    }
    let since = now - work::WINDOW_SECS;
    rows.sort_by_key(|r| {
        let rank = match r.rating {
            _ if r.published < since => 3,
            Some(Rating::Critical) => 0,
            Some(Rating::Relevant) => 1,
            _ if r.important => 1,
            _ => 2,
        };
        // Recent ones (rank 0–2) before old ones (3); within: newest first.
        (
            rank,
            std::cmp::Reverse(r.published),
            std::cmp::Reverse(r.id),
        )
    });
}

/// Worth a look: 🔴, 🟡 or ⭐. Everything else stays folded in a category
/// with „Nur Betroffenes zeigen“.
pub fn worth_a_look(rating: Option<Rating>, important: bool) -> bool {
    important || rating.is_some_and(Rating::concerns_me)
}

/// Folded rows of one category (`fold`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folded {
    pub category_id: i64,
    pub category: String,
    /// Rows hidden (or, if the category is opened, shown) beyond 🔴/🟡/⭐.
    pub rows: usize,
    /// The user opened it: the rows stay in the list.
    pub open: bool,
}

/// „Nur Betroffenes zeigen“: takes the rows the AI rated as not worth a look
/// out of categories with `fold` (after [`arrange`]), unless the category is
/// in `open`. Rows not rated yet stay (without AI nothing is folded). Returns per such category how many.
pub fn fold(
    rows: &mut Vec<crate::db::ArticleRow>,
    settings: &AiSettings,
    open: &[i64],
) -> Vec<Folded> {
    let mut folded: Vec<Folded> = Vec::new();
    rows.retain(|r| {
        if !settings.fold(&r.category) || !r.rated || worth_a_look(r.rating, r.important) {
            return true;
        }
        let is_open = open.contains(&r.category_id);
        match folded.iter_mut().find(|f| f.category_id == r.category_id) {
            Some(f) => f.rows += 1,
            None => folded.push(Folded {
                category_id: r.category_id,
                category: r.category.clone(),
                rows: 1,
                open: is_open,
            }),
        }
        is_open
    });
    folded
}

/// Counters on the left: unread 🔴/🟡 (with the safety net), ⭐ and per
/// mark; for folded categories the unread articles not worth a look (the
/// counters on the left leave them out).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub mine: i64,
    pub important: i64,
    pub marks: Vec<(Mark, i64)>,
    /// Per category id: unread, folded away.
    pub folded_categories: Vec<(i64, i64)>,
    /// Per source id: unread, folded away.
    pub folded_sources: Vec<(i64, i64)>,
}

impl Counts {
    pub fn folded_in_category(&self, id: i64) -> i64 {
        self.folded_categories
            .iter()
            .find(|(c, _)| *c == id)
            .map_or(0, |(_, n)| *n)
    }

    pub fn folded_in_source(&self, id: i64) -> i64 {
        self.folded_sources
            .iter()
            .find(|(s, _)| *s == id)
            .map_or(0, |(_, n)| *n)
    }

    pub fn folded_total(&self) -> i64 {
        self.folded_categories.iter().map(|(_, n)| n).sum()
    }
}

/// The counters of the unread articles.
pub fn counts(unread: &[crate::db::UnreadMark], settings: &AiSettings) -> Counts {
    let mut counts = Counts {
        marks: Mark::ALL.iter().map(|m| (*m, 0)).collect(),
        ..Counts::default()
    };
    let watch = settings.watch_list();
    let add = |list: &mut Vec<(i64, i64)>, id: i64| match list.iter_mut().find(|(k, _)| *k == id) {
        Some((_, n)) => *n += 1,
        None => list.push((id, 1)),
    };
    for row in unread {
        let rating = if settings.style(&row.category) == Style::Security {
            net::effective(row.rating, &row.title, row.title_de.as_deref(), &watch).0
        } else {
            row.rating
        };
        if settings.fold(&row.category) && row.rated && !worth_a_look(rating, row.important) {
            add(&mut counts.folded_categories, row.category_id);
            add(&mut counts.folded_sources, row.source_id);
        }
        if rating.is_some_and(Rating::concerns_me) {
            counts.mine += 1;
        }
        if row.important {
            counts.important += 1;
        }
        for (mark, n) in counts.marks.iter_mut() {
            if row.marks.contains(mark) {
                *n += 1;
            }
        }
    }
    counts
}

/// What a request is for; decides the schema and the room for the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// Title, rating, reason and topic for up to 25 articles.
    Overview,
    /// The reading help for one article: „Für dich“, „Kurz erklärt“ and
    /// (see [`Task::translate`]) the reading version.
    Reading,
    /// Overview and reading help for one article (opened, without overview
    /// yet).
    Full,
    /// „Verbindung testen“: the smallest possible request.
    Ping,
    /// GitHub (stage 24): a short title and two sentences for up to 20
    /// projects (`crate::github::ai`).
    GithubRepos,
    /// GitHub: significance 1–3, a title and „Was ist neu“ for a few
    /// versions of followed projects.
    GithubReleases,
    /// Entwickler (stage 27): a grade and a short title for changelog
    /// entries the code could not grade (`crate::dev::ai`).
    DevEntries,
}

/// One request to the AI. Only `system` and `user` (and the schema of
/// `kind`) are sent; `ids` are for checking the answer and for fakes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub kind: TaskKind,
    /// Stable part first (rules + profile), so it can be cached.
    pub system: String,
    /// The articles, in marked blocks.
    pub user: String,
    /// The articles in this request.
    pub ids: Vec<i64>,
    /// `Reading`/`Full`: the answer has a reading version in the target
    /// language (`false` for sources in the target language already).
    pub translate: bool,
    /// The style asked in (schema and check).
    pub style: Style,
    /// The user's categories: the overview chooses one per article (an
    /// enum in the schema, stage 20).
    pub categories: Vec<String>,
}

/// An answer that was billed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub usage: Usage,
    pub answer: Answer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The text of the answer (JSON for overview and summary).
    Text(String),
    /// Declined by a safety filter (`stop_reason: refusal`), with its
    /// category if the API names one.
    Refused(Option<String>),
    /// Cut off at `max_tokens`, with the text written so far. Not valid
    /// JSON; at most the part before the reading version can be saved
    /// ([`check::salvage`]).
    Truncated(Option<String>),
}

/// A request without a usable, billed answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    /// 401: key wrong or revoked. Never retried.
    Unauthorized,
    /// 403: key without permission.
    Forbidden,
    /// 402: no credit left with the provider.
    NoCredit,
    /// 429 with `enforced_spend_limit_reached`: the spending limit set in
    /// the Console is used up.
    SpendLimit,
    /// 429: too many requests; wait.
    RateLimited { retry_after: Option<Duration> },
    /// 529 or 5xx: Anthropic overloaded or broken; wait.
    Busy {
        status: u16,
        retry_after: Option<Duration>,
    },
    /// 400 and other answers Brisa did not expect (a bug or an API change).
    Rejected { status: u16, message: String },
    /// No connection, timeout.
    Network(String),
    /// An answer that is not what the API documents.
    BadResponse(String),
    /// Codex: the sign-in of the Codex CLI is missing or no longer valid.
    CodexLogin(codex::LoginProblem),
    /// Codex: the subscription's usage limit is reached; free again at this
    /// time (Unix seconds), if the answer says.
    UsageLimit { resets_at: Option<i64> },
    /// Codex: the subscription does not include Codex.
    NotIncluded,
    /// Codex: this model is not available with the subscription.
    ModelUnsupported(String),
}

impl AiError {
    /// Waiting helps (rate limit, overload, network).
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            AiError::RateLimited { .. }
                | AiError::Busy { .. }
                | AiError::Network(_)
                | AiError::UsageLimit { .. }
        )
    }

    /// For the status line and the settings.
    pub fn describe(&self) -> String {
        match self {
            AiError::Unauthorized => crate::t!("ai_error.unauthorized").into(),
            AiError::Forbidden => crate::t!("ai_error.forbidden").into(),
            AiError::NoCredit => crate::t!("ai_error.no_credit").into(),
            AiError::SpendLimit => crate::t!("ai_error.spend_limit").into(),
            AiError::RateLimited { .. } => crate::t!("ai_error.rate_limited").into(),
            AiError::Busy { status, .. } => crate::t!("ai_error.busy", status = status),
            AiError::Rejected { status, message } => {
                crate::t!("ai_error.rejected", status = status, message = message)
            }
            AiError::Network(e) => crate::t!("ai_error.network", error = e),
            AiError::BadResponse(e) => crate::t!("ai_error.bad_response", error = e),
            AiError::CodexLogin(problem) => problem.describe(),
            AiError::UsageLimit {
                resets_at: Some(at),
            } => crate::t!("codex.usage_limit_until", time = crate::time::clock(*at)),
            AiError::UsageLimit { resets_at: None } => crate::t!("codex.usage_limit").into(),
            AiError::NotIncluded => crate::t!("codex.not_included").into(),
            AiError::ModelUnsupported(model) => crate::t!("codex.model_unsupported", model = model),
        }
    }
}

/// What a provider is made from: the key for Claude or DeepSeek, the Codex home and
/// model for Codex (the sign-in is read there for every request).
#[derive(Clone, PartialEq, Eq)]
pub enum Access {
    Key(String),
    DeepSeek(String),
    Codex {
        home: std::path::PathBuf,
        model: String,
    },
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Access::Key(_) => f.write_str("Access::Key(***)"),
            Access::DeepSeek(_) => f.write_str("Access::DeepSeek(***)"),
            Access::Codex { model, .. } => write!(f, "Access::Codex({model})"),
        }
    }
}

impl Access {
    /// The access of a provider that works with a key.
    pub fn with_key(provider: AiProvider, key: String) -> Access {
        match provider {
            AiProvider::DeepSeek => Access::DeepSeek(key),
            AiProvider::Claude | AiProvider::Codex => Access::Key(key),
        }
    }

    /// The access `settings` ask for: the key from `keys`, or Codex's
    /// sign-in in `codex_home`. `Err`: why the AI cannot work.
    pub fn of(
        settings: &crate::settings::AiSettings,
        keys: &dyn crate::secret::KeyStore,
        codex_home: Option<std::path::PathBuf>,
    ) -> Result<Access, work::Stop> {
        let provider = settings.provider();
        if provider.has_key() {
            return match keys.get(provider) {
                Ok(Some(key)) => Ok(Access::with_key(provider, key)),
                Ok(None) => Err(work::Stop::NoKey),
                Err(e) => Err(work::Stop::Error(AiError::BadResponse(e))),
            };
        }
        match codex_home {
            Some(home) => Ok(Access::Codex {
                home,
                model: settings.codex_model(),
            }),
            None => Err(work::Stop::Error(AiError::CodexLogin(
                codex::auth::LoginProblem::Missing,
            ))),
        }
    }

    /// The provider that talks to the network.
    pub fn connect(&self) -> Result<std::sync::Arc<dyn Provider>, String> {
        Ok(match self {
            Access::Key(key) => std::sync::Arc::new(claude::Claude::new(key)?),
            Access::DeepSeek(key) => std::sync::Arc::new(deepseek::DeepSeek::new(key)?),
            Access::Codex { home, model } => {
                std::sync::Arc::new(codex::Codex::new(home.clone(), model)?)
            }
        })
    }
}

/// The key in the usage table for the month of `now`: Claude counts under
/// `2026-12` (francs, budget), Codex apart under `codex-2026-12` (requests
/// only; the subscription costs nothing per request), DeepSeek under
/// `deepseek-2026-12` (francs; shares the budget with Claude).
pub fn usage_month(provider: AiProvider, now: i64) -> String {
    let month = work::month_key(now);
    match provider {
        AiProvider::Claude => month,
        AiProvider::Codex => format!("codex-{month}"),
        AiProvider::DeepSeek => format!("deepseek-{month}"),
    }
}

/// What `usage` costs with `provider` at `now`, in Swiss francs.
pub fn provider_cost_chf(provider: AiProvider, usage: Usage, now: i64) -> f64 {
    match provider {
        AiProvider::Claude => cost_chf(usage),
        AiProvider::Codex => 0.0,
        AiProvider::DeepSeek => deepseek::cost_chf(usage, now),
    }
}

/// An AI provider. Blocking: call it from a background thread.
pub trait Provider: Send + Sync {
    fn complete(&self, task: &Task) -> Result<Reply, AiError>;

    /// Which one it is: decides how usage is counted and billed.
    fn kind(&self) -> AiProvider {
        AiProvider::Claude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einstufung_hin_und_zurueck() {
        for r in Rating::ALL {
            assert_eq!(Rating::from_key(r.key()), Some(r));
        }
        assert_eq!(Rating::from_key("urgent"), None);
        assert!(Rating::Critical < Rating::Relevant, "Brisantes zuerst");
        assert!(Rating::Relevant.concerns_me());
        assert!(!Rating::Info.concerns_me());
        for s in [
            JobState::Pending,
            JobState::Done,
            JobState::Refused,
            JobState::Failed,
        ] {
            assert_eq!(JobState::from_key(s.key()), s);
        }
    }

    #[test]
    fn kosten_aus_usage() {
        // 1 Mio. Eingabe = 0.10 $, 1 Mio. Ausgabe = 0.50 $; Fr. = $ × 0.9.
        let one = |input, output| {
            cost_chf(Usage {
                input_tokens: input,
                output_tokens: output,
                ..Usage::default()
            })
        };
        assert!((one(100_000, 0) - 0.009).abs() < 1e-9);
        assert!((one(0, 1_000_000) - 0.45).abs() < 1e-9);
        // Ein Überblick-Paket: rund 0.2 Rappen.
        let packet = one(8_000, 2_000);
        assert!(packet > 0.0015 && packet < 0.0025, "{packet}");
        // Cache: lesen ein Zehntel, schreiben 1.25-mal.
        let cached = cost_chf(Usage {
            cache_read_tokens: 100_000,
            ..Usage::default()
        });
        assert!((cached - 0.0009).abs() < 1e-9);
        let written = cost_chf(Usage {
            cache_write_tokens: 100_000,
            ..Usage::default()
        });
        assert!((written - 0.01125).abs() < 1e-9);
        // Über 100k Tokens Eingabe: höhere Preise (0.50 $ statt 0.10 $).
        assert!((one(200_000, 0) - 0.09).abs() < 1e-9);
        assert!((one(200_000, 1_000_000) - 2.34).abs() < 1e-9);
    }

    #[test]
    fn schaetzung_und_franken() {
        let estimate = |n| estimate_chf(AiProvider::Claude, n, 0);
        assert_eq!(estimate(0), 0.0);
        // ≈ 280 Artikel der letzten 7 Tage: ≈ 0.13 Fr. (28 Pakete, ≈ 94
        // Lesehilfen mit Lesefassung).
        let week = estimate(280);
        assert!(week > 0.1 && week < 0.2, "{week}");
        // Eine Lesefassung (englisch, ≈ 3000 rein, 2000 raus) ≈ 0.1 Rappen;
        // ≈ 30 am Tag ≈ 1 Fr. im Monat.
        let one = estimate(3) - estimate(1);
        assert!(one.abs() < 1e-12, "gleich viele Pakete und Lesehilfen");
        let reading = estimate(4) - estimate(3);
        assert!(reading > 0.0008 && reading < 0.0015, "{reading}");
        assert!(reading * 30.0 * 31.0 < 1.5);
        assert_eq!(francs(0.0), "0.00 Fr.");
        assert_eq!(francs(0.001), "< 0.01 Fr.");
        assert_eq!(francs(0.4249), "0.42 Fr.");
    }

    #[test]
    fn liste_brisantes_oben_nur_7_tage() {
        use crate::db::{ArticleRow, ImageState, UnreadMark};
        let now = 1_800_000_000;
        let row = |id: i64, title: &str, age: i64, rating: Option<Rating>| ArticleRow {
            colors: Default::default(),
            id,
            source_id: 1,
            category_id: 1,
            category: "Security".into(),
            source_title: "Q".into(),
            title: title.into(),
            original_title: title.into(),
            title_de: None,
            ai_rating: rating,
            rating,
            important: false,
            marks: Vec::new(),
            published: now - age,
            read: false,
            image_url: None,
            image_state: ImageState::Pending,
            topic: crate::topic::Topic::News,
            rated: rating.is_some(),
            priority: crate::sources::Priority::Normal,
            revised: false,
            exploited: false,
            gist: None,
            teaser: String::new(),
            short: None,
            reason: None,
            significance: None,
        };
        let news = |id: i64, title: &str, age: i64, important: bool, marks: Vec<Mark>| ArticleRow {
            colors: Default::default(),
            category: "KI".into(),
            important,
            marks,
            rated: true,
            ..row(id, title, age, None)
        };
        let day = 86_400;
        let mut rows = vec![
            row(1, "Neu, info", 60, Some(Rating::Info)),
            row(2, "Gestern, relevant", day, Some(Rating::Relevant)),
            row(3, "Vor 3 Tagen, kritisch", 3 * day, Some(Rating::Critical)),
            row(4, "Alt, kritisch", 10 * day, Some(Rating::Critical)),
            row(5, "Neu, ohne KI", 120, None),
            row(6, "Veeam-Lücke, KI sagt info", 2 * day, Some(Rating::Info)),
            row(7, "Älter", 9 * day, None),
            news(8, "Neues Modell", 30, true, vec![Mark::NewModel]),
            news(9, "Kleine Studie", 90, false, vec![Mark::Research]),
            // News kennt kein Sicherheitsnetz: Veeam im Titel zählt nicht.
            news(10, "Veeam-Lücke betrifft KI-Server", 100, false, Vec::new()),
            news(11, "Altes Modell", 8 * day, true, vec![Mark::NewModel]),
        ];
        let settings = AiSettings {
            products: vec!["Veeam".to_string()],
            ..AiSettings::default()
        };
        let mut all = rows.clone();
        arrange(&mut all, Keep::All, &settings, now);
        let order: Vec<i64> = all.iter().map(|r| r.id).collect();
        // 🔴, dann 🟡 und ⭐ nach Datum, dann der Rest, dann das Alte.
        assert_eq!(order, [3, 8, 2, 6, 1, 9, 10, 5, 11, 7, 4]);
        assert_eq!(all[3].rating, Some(Rating::Relevant), "Sicherheitsnetz");
        assert_eq!(all[6].rating, None, "kein Netz bei News");
        let ids = |keep| {
            let mut list = rows.clone();
            arrange(&mut list, keep, &settings, now);
            list.iter().map(|r| r.id).collect::<Vec<i64>>()
        };
        assert_eq!(ids(Keep::Mine), [3, 2, 6, 4]);
        assert_eq!(ids(Keep::Important), [8, 11]);
        assert_eq!(ids(Keep::Mark(Mark::Research)), [9]);
        assert_eq!(ids(Keep::Mark(Mark::Law)), Vec::<i64>::new());
        // „KI“ als Sicherheit eingestellt: das Netz greift wieder.
        let mut security = settings.clone();
        security.set_category("KI", Style::Security, "");
        arrange(&mut rows, Keep::All, &security, now);
        assert_eq!(
            rows.iter().find(|r| r.id == 10).unwrap().rating,
            Some(Rating::Relevant)
        );
        let unread = |category: &str, title: &str, rating, important, marks: &str| UnreadMark {
            category_id: if category == "KI" { 2 } else { 1 },
            source_id: 1,
            category: category.into(),
            title: title.into(),
            title_de: None,
            rating,
            important,
            marks: Mark::split(marks),
            rated: rating.is_some(),
        };
        let list = vec![
            unread("Security", "Veeam-Lücke", None, false, ""),
            // Produkt ohne Sicherheit im Titel: kein Netz (Etappe 20).
            unread("Security", "Veeam v13 ist da", None, false, ""),
            unread("Security", "x", Some(Rating::Critical), false, ""),
            unread("Security", "y", Some(Rating::Info), false, ""),
            unread("KI", "Veeam-Modell", None, true, "new_model,business"),
            unread("KI", "z", None, false, "new_model"),
        ];
        let c = counts(&list, &settings);
        assert_eq!(c.mine, 2);
        assert_eq!(c.important, 1);
        let of = |mark| c.marks.iter().find(|(m, _)| *m == mark).unwrap().1;
        assert_eq!(of(Mark::NewModel), 2);
        assert_eq!(of(Mark::Business), 1);
        assert_eq!(of(Mark::Law), 0);
        assert!(c.folded_categories.is_empty());

        // Eigenes Stichwort wirkt wie ein Produkt; „Nur Betroffenes zeigen“
        // nimmt ⚪ aus den Zählern und (zugeklappt) aus der Liste.
        let mut folding = settings.clone();
        folding.keywords = vec!["Log4j".into()];
        folding.set_fold("Security", true);
        let mut list = list;
        list.push(unread("Security", "Log4j exploit again", None, false, ""));
        let c = counts(&list, &folding);
        assert_eq!(c.mine, 3);
        assert_eq!(c.folded_in_category(1), 1, "nur y (⚪)");
        assert_eq!(c.folded_in_source(1), 1);
        assert_eq!(c.folded_total(), 1);
        let mut rows = rows.clone();
        rows.push(row(20, "Log4j: neue Lücke", 50, None));
        arrange(&mut rows, Keep::All, &folding, now);
        let mut closed = rows.clone();
        let folded = fold(&mut closed, &folding, &[]);
        assert_eq!(folded.len(), 1);
        assert_eq!(folded[0].category, "Security");
        assert!(!folded[0].open);
        assert!(
            closed.iter().any(|r| r.id == 20),
            "Stichwort-Treffer bleibt"
        );
        assert!(
            closed.iter().all(|r| r.category != "Security"
                || !r.rated
                || worth_a_look(r.rating, r.important))
        );
        assert!(!closed.iter().any(|r| r.id == 1), "⚪ eingeklappt");
        assert!(closed.iter().any(|r| r.id == 5), "ohne KI bleibt sichtbar");
        assert!(closed.iter().any(|r| r.id == 9), "News nicht eingeklappt");
        let mut opened = rows.clone();
        let again = fold(&mut opened, &folding, &[1]);
        assert!(again[0].open);
        assert_eq!(again[0].rows, folded[0].rows);
        assert_eq!(opened.len(), rows.len());
    }

    #[test]
    fn markierungen_nur_bekannte_hoechstens_zwei() {
        assert_eq!(
            Mark::parse(["law", "kaputt", "law", "feature", "research"]),
            [Mark::Law, Mark::Feature]
        );
        assert_eq!(
            Mark::join(&[Mark::NewModel, Mark::Business]),
            "new_model,business"
        );
        assert_eq!(
            Mark::split("new_model,business,x"),
            [Mark::NewModel, Mark::Business]
        );
        assert!(Mark::split("").is_empty());
        for mark in Mark::ALL {
            assert_eq!(Mark::from_key(mark.key()), Some(mark));
            assert!(!mark.label().is_empty());
        }
        assert_eq!(Mark::NewModel.label(), "Neues Modell");
    }

    #[test]
    fn sprache_des_artikels() {
        let de = AiSettings::default();
        let english = "The new model is available for all users and will be released with \
            support for the API, which is what the team has been working on.";
        let german = "Das neue Modell ist ab sofort für alle Nutzer verfügbar und wird mit \
            einer Schnittstelle ausgeliefert, die nicht nur schneller ist.";
        assert!(same_language(&de, Some("de"), "T", english), "Feed sagt de");
        assert!(!same_language(&de, Some("en"), "T", german), "Feed sagt en");
        assert!(same_language(&de, None, "Titel", german));
        assert!(!same_language(&de, None, "Title", english));
        assert!(
            !same_language(&de, None, "Kurz", ""),
            "zu wenig: übersetzen"
        );
        let en = AiSettings {
            language: "English".into(),
            ..AiSettings::default()
        };
        assert!(!same_language(&en, Some("de"), "T", german));
    }

    #[test]
    fn fehler_sind_lesbar() {
        assert!(AiError::Network("x".into()).is_transient());
        assert!(!AiError::Unauthorized.is_transient());
        assert_eq!(AiError::Unauthorized.describe(), "Schlüssel ungültig");
    }
}
