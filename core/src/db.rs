//! The database: categories, sources and articles in SQLite.
//!
//! One file in the data folder (`brisa.db`). The schema version lives in
//! `PRAGMA user_version`; [`MIGRATIONS`] brings an older file up to date.
//! The columns for the German summary and the rating (stages 4 and 5) exist
//! from the start and stay empty for now. Schema 2 (0.2.0) adds the image
//! of an article (URL and state), its topic and the icon of a source.
//! Schema 3 (0.3.0) adds the state of the AI per article (overview and
//! summary), the language of a source and the AI's usage per month.
//! Schema 4 (0.3.2) adds the reading help: „Für dich“, „Kurz erklärt“ and
//! the German reading version; `summary_de` stays for old data.
//! Schema 5 (0.3.5) adds the style the AI prepared an article in
//! (`ai_style`), for news its importance (⭐) and marks, and „Technisch
//! erklärt“.
//! Schema 6 (0.5.0) adds the full-text search (`articles_fts`, FTS5 over
//! title, German title, text and German reading version, kept in step by
//! triggers) and a refresh interval per source.
//! Schema 7 (0.10/0.11, stage 9) adds the priority of a source on the start
//! view, and per article: a revision of an older entry („aktualisiert“),
//! „aktiv ausgenutzt“ and the AI's one-sentence gist for the cards.
//! Schema 8 (stage 18) adds the AI's short title.
//! Schema 9 (stage 20) adds the category the AI put an article in
//! (`ai_category_id`; NULL or a deleted one: its source's category counts)
//! and its significance 1–3 for the mix. Every query that shows an article
//! joins its **effective** category ([`ARTICLE_FROM`]).
//! Schema 12 (stage 24) adds GitHub: projects, trending lists, followed
//! projects and their versions (`gh_*`, see `crate::github::store`).
//! Schema 15 (stage 28) adds the colors (`marks`, `mark_names`, see
//! `crate::marks`); `gh_saved` stays for now, unused.
//! Schema 16 (stage 27) adds Entwickler (`dev_vendors`, `dev_channels`,
//! `dev_entries`, see `crate::dev`).
//! A migration that shipped is never changed: new columns get a new one.
//!
//! The interface reads on its own connection; a refresh writes on another
//! one (WAL mode, both wait for each other briefly instead of failing).

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, params};

use crate::ai::check::{Grade, Overview, Reading, Term};
use crate::ai::{JobState, Mark, Rating, Style, Usage};
use crate::sources::Priority;
use crate::topic::{self, Topic};

/// Error of a database query.
pub use rusqlite::Error as DbError;

/// Schema version this build writes.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Migration `n` brings the schema from version `n` to `n + 1`.
const MIGRATIONS: &[&str] = &[
    // 1: categories, sources, articles.
    "CREATE TABLE categories (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        position INTEGER NOT NULL DEFAULT 0,
        -- Stage 3: when to translate ('auto' | 'on_open'); NULL = default.
        translate TEXT
    );
    CREATE TABLE sources (
        id INTEGER PRIMARY KEY,
        category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
        title TEXT NOT NULL,
        url TEXT NOT NULL UNIQUE,
        kind TEXT NOT NULL DEFAULT 'feed',
        position INTEGER NOT NULL DEFAULT 0,
        last_fetch INTEGER,
        last_success INTEGER,
        last_error TEXT
    );
    CREATE TABLE articles (
        id INTEGER PRIMARY KEY,
        source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        guid TEXT NOT NULL,
        link TEXT,
        title TEXT NOT NULL,
        content TEXT NOT NULL DEFAULT '',
        published INTEGER NOT NULL,
        fetched INTEGER NOT NULL,
        read INTEGER NOT NULL DEFAULT 0,
        -- Stage 3 and 4 (AI): German title and summary, rating, reason.
        title_de TEXT,
        summary_de TEXT,
        rating TEXT,
        reason_de TEXT,
        UNIQUE (source_id, guid)
    );
    CREATE INDEX articles_by_date ON articles (published DESC, id DESC);
    CREATE INDEX articles_by_source ON articles (source_id, published DESC);
    CREATE INDEX articles_unread ON articles (source_id) WHERE read = 0;",
    // 2 (0.2.0): image and topic of an article, icon of a source.
    "ALTER TABLE articles ADD COLUMN image_url TEXT;
    -- 'pending' | 'ok' | 'none' | 'failed', see `ImageState`.
    ALTER TABLE articles ADD COLUMN image_state TEXT NOT NULL DEFAULT 'pending';
    -- `Topic::key`; filled in after the migration (`fill_topics`).
    ALTER TABLE articles ADD COLUMN topic TEXT;
    ALTER TABLE sources ADD COLUMN icon_url TEXT;
    ALTER TABLE sources ADD COLUMN icon_state TEXT NOT NULL DEFAULT 'pending';
    ALTER TABLE sources ADD COLUMN icon_checked INTEGER;
    CREATE INDEX articles_image_pending ON articles (published DESC)
        WHERE image_state = 'pending';",
    // 3 (0.3.0): AI. `title_de`, `summary_de`, `rating`, `reason_de` exist
    // since schema 1; here the state of both AI jobs per article.
    "-- 'pending' | 'done' | 'refused' | 'failed', see `JobState`.
    ALTER TABLE articles ADD COLUMN overview_state TEXT NOT NULL DEFAULT 'pending';
    ALTER TABLE articles ADD COLUMN overview_at INTEGER;
    -- Answers without this article in them; at `MAX_TRIES` it fails.
    ALTER TABLE articles ADD COLUMN overview_tries INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE articles ADD COLUMN summary_state TEXT NOT NULL DEFAULT 'pending';
    ALTER TABLE articles ADD COLUMN summary_at INTEGER;
    -- Two-letter code from the feed (`de`, `en`), NULL if it names none.
    ALTER TABLE sources ADD COLUMN language TEXT;
    -- Tokens and cost per month (`2026-12`), from the answers' `usage`.
    CREATE TABLE ai_usage (
        month TEXT PRIMARY KEY,
        requests INTEGER NOT NULL DEFAULT 0,
        input_tokens INTEGER NOT NULL DEFAULT 0,
        output_tokens INTEGER NOT NULL DEFAULT 0,
        cache_read_tokens INTEGER NOT NULL DEFAULT 0,
        cache_write_tokens INTEGER NOT NULL DEFAULT 0,
        cost_chf REAL NOT NULL DEFAULT 0
    );
    CREATE INDEX articles_overview_pending ON articles (published DESC)
        WHERE overview_state = 'pending';",
    // 4 (0.3.2): reading help instead of the 2–3 sentence summary. Its state
    // is `summary_state`; articles of the last 7 days with an old summary
    // get the new form (a few rappen).
    "ALTER TABLE articles ADD COLUMN assessment_de TEXT;
    -- JSON list `[{\"term\": …, \"text\": …}]`, see `check::Term`.
    ALTER TABLE articles ADD COLUMN glossary TEXT;
    -- NULL: none (source in the target language, cut off, unusable).
    ALTER TABLE articles ADD COLUMN reading_de TEXT;
    UPDATE articles SET summary_state = 'pending'
     WHERE summary_state = 'done' AND summary_de IS NOT NULL
       AND published >= CAST(strftime('%s', 'now') AS INTEGER) - 7 * 86400;",
    // 5 (0.3.5): a style per category (security or news). What the AI did
    // so far was security; new results note their style, so a category
    // that changes its style can ask before preparing its articles again.
    "-- `Style::key` of the AI's results: 'security' | 'news'; NULL = none yet.
    ALTER TABLE articles ADD COLUMN ai_style TEXT;
    -- News: 'high' (⭐) | 'normal'; NULL for security.
    ALTER TABLE articles ADD COLUMN importance TEXT;
    -- News: `Mark::join`, e.g. 'new_model,research'.
    ALTER TABLE articles ADD COLUMN marks TEXT;
    -- News: „Technisch erklärt“.
    ALTER TABLE articles ADD COLUMN technical_de TEXT;
    UPDATE articles SET ai_style = 'security' WHERE overview_state = 'done';",
    // 6 (0.5.0): search and a refresh interval per source.
    "-- Minutes between two fetches; NULL = the default from the settings.
    ALTER TABLE sources ADD COLUMN interval_min INTEGER;
    -- Full text of the articles. External content: the text lives only in
    -- `articles`, the triggers keep the index in step.
    CREATE VIRTUAL TABLE articles_fts USING fts5(
        title, title_de, content, reading_de,
        content = 'articles', content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    INSERT INTO articles_fts (articles_fts) VALUES ('rebuild');
    CREATE TRIGGER articles_fts_insert AFTER INSERT ON articles BEGIN
        INSERT INTO articles_fts (rowid, title, title_de, content, reading_de)
        VALUES (new.id, new.title, new.title_de, new.content, new.reading_de);
    END;
    CREATE TRIGGER articles_fts_delete AFTER DELETE ON articles BEGIN
        INSERT INTO articles_fts (articles_fts, rowid, title, title_de, content, reading_de)
        VALUES ('delete', old.id, old.title, old.title_de, old.content, old.reading_de);
    END;
    CREATE TRIGGER articles_fts_update
    AFTER UPDATE OF title, title_de, content, reading_de ON articles BEGIN
        INSERT INTO articles_fts (articles_fts, rowid, title, title_de, content, reading_de)
        VALUES ('delete', old.id, old.title, old.title_de, old.content, old.reading_de);
        INSERT INTO articles_fts (rowid, title, title_de, content, reading_de)
        VALUES (new.id, new.title, new.title_de, new.content, new.reading_de);
    END;",
    // 7 (stage 9): start view.
    "-- `Priority::number`: -1 low, 0 normal, 1 high.
    ALTER TABLE sources ADD COLUMN priority INTEGER NOT NULL DEFAULT 0;
    -- 1: the feed marks it as a revision of an older entry.
    ALTER TABLE articles ADD COLUMN revised INTEGER NOT NULL DEFAULT 0;
    -- 1: actively exploited (keywords on storing, or the AI).
    ALTER TABLE articles ADD COLUMN exploited INTEGER NOT NULL DEFAULT 0;
    -- The AI's gist: one sentence for the cards.
    ALTER TABLE articles ADD COLUMN gist_de TEXT;",
    // 8 (stage 18): the AI's short title for tiles and „Leicht“.
    "ALTER TABLE articles ADD COLUMN short_de TEXT;",
    // 9 (stage 20): the AI chooses the category per article; how much it
    // matters (1–3) for the mix.
    "-- The category the AI put it in; NULL = its source's category.
    ALTER TABLE articles ADD COLUMN ai_category_id INTEGER;
    -- 1 small, 2 worth knowing, 3 must know today; NULL = not rated.
    ALTER TABLE articles ADD COLUMN significance INTEGER;",
    // 10 (0.17.1): a reading help that failed is asked once more; those of
    // the last 7 days that failed with one answer get their second try.
    "-- Unusable reading-help answers; at `READING_TRIES` it fails.
    ALTER TABLE articles ADD COLUMN summary_tries INTEGER NOT NULL DEFAULT 0;
    UPDATE articles SET summary_state = 'pending', summary_tries = 1
     WHERE summary_state = 'failed'
       AND published >= CAST(strftime('%s', 'now') AS INTEGER) - 7 * 86400;",
    // 11 (0.17.3): the same article from two feeds (SRF „Das Neueste“ and
    // „Aktuelle News“) is shown once. The later copy is its twin: kept (the
    // sync folder knows it by its own feed), hidden, read with the first.
    // Filled in after the migration (`fill_twins`).
    "-- `links::same_article_key` of the link.
    ALTER TABLE articles ADD COLUMN link_key TEXT;
    -- The first copy from another source; NULL = shown.
    ALTER TABLE articles ADD COLUMN twin_of INTEGER;
    CREATE INDEX articles_by_link ON articles (link_key) WHERE link_key IS NOT NULL;
    CREATE INDEX articles_twins ON articles (twin_of) WHERE twin_of IS NOT NULL;
    -- Read or unread: the first copy and its twins together.
    CREATE TRIGGER twin_read_down AFTER UPDATE OF read ON articles
      WHEN NEW.twin_of IS NULL AND NEW.read != OLD.read
    BEGIN
      UPDATE articles SET read = NEW.read WHERE twin_of = NEW.id AND read != NEW.read;
    END;
    CREATE TRIGGER twin_read_up AFTER UPDATE OF read ON articles
      WHEN NEW.twin_of IS NOT NULL AND NEW.read != OLD.read
    BEGIN
      UPDATE articles SET read = NEW.read WHERE id = NEW.twin_of AND read != NEW.read;
    END;
    -- The first copy goes (its source removed, too old): the oldest twin
    -- is shown instead.
    CREATE TRIGGER twin_gone AFTER DELETE ON articles
      WHEN OLD.twin_of IS NULL AND OLD.link_key IS NOT NULL
    BEGIN
      UPDATE articles SET twin_of = NULL
       WHERE id = (SELECT MIN(id) FROM articles WHERE twin_of = OLD.id);
      UPDATE articles SET twin_of = (SELECT MIN(p.id) FROM articles p
                                      WHERE p.link_key = OLD.link_key AND p.twin_of IS NULL)
       WHERE twin_of = OLD.id;
    END;",
    // 12 (stage 24): GitHub – projects seen in lists or followed, the
    // trending lists, followed projects and their versions. Apart from the
    // articles: nothing of it shows in Start (see `crate::github`).
    "CREATE TABLE gh_repos (
        name TEXT PRIMARY KEY COLLATE NOCASE,
        description TEXT NOT NULL DEFAULT '',
        language TEXT,
        stars INTEGER NOT NULL DEFAULT 0,
        forks INTEGER NOT NULL DEFAULT 0,
        license TEXT,
        -- Comma-separated.
        topics TEXT NOT NULL DEFAULT '',
        website TEXT,
        created INTEGER,
        -- The picture shown and the ones still to try, one per line as
        -- `<PictureKind::key> <url>`; the first line is the current one.
        pictures TEXT NOT NULL DEFAULT '',
        -- `ImageState` of the current picture; `Fit::key` once loaded.
        image_state TEXT NOT NULL DEFAULT 'pending',
        fit TEXT,
        -- The project page was read (description, picture).
        page_at INTEGER,
        -- Newest finished version, its downloads' platforms
        -- (`Platform::join`) and how many downloads; NULL = not known.
        release_tag TEXT,
        release_at INTEGER,
        platforms TEXT,
        assets INTEGER,
        assets_at INTEGER,
        -- The AI's short title and two sentences in the target language.
        short_de TEXT,
        about_de TEXT,
        ai_state TEXT NOT NULL DEFAULT 'pending',
        ai_tries INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE gh_lists (
        period TEXT NOT NULL,
        position INTEGER NOT NULL,
        name TEXT NOT NULL COLLATE NOCASE,
        gained INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (period, position)
    );
    CREATE TABLE gh_list_state (
        period TEXT PRIMARY KEY,
        fetched INTEGER NOT NULL,
        -- 1: from the search, the trending page could not be read.
        fallback INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE gh_follows (
        name TEXT PRIMARY KEY COLLATE NOCASE,
        -- `Level::key`.
        level TEXT NOT NULL DEFAULT 'important',
        added INTEGER NOT NULL,
        checked INTEGER,
        last_error TEXT
    );
    CREATE TABLE gh_releases (
        name TEXT NOT NULL COLLATE NOCASE,
        tag TEXT NOT NULL,
        title TEXT NOT NULL,
        link TEXT NOT NULL,
        body TEXT NOT NULL DEFAULT '',
        published INTEGER NOT NULL,
        fetched INTEGER NOT NULL,
        -- `release::Kind::key`.
        kind TEXT NOT NULL,
        image TEXT,
        image_state TEXT NOT NULL DEFAULT 'pending',
        -- The AI: 1–3, a title and what is new, in the target language.
        significance INTEGER,
        title_de TEXT,
        whats_new_de TEXT,
        ai_state TEXT NOT NULL DEFAULT 'pending',
        ai_tries INTEGER NOT NULL DEFAULT 0,
        read INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (name, tag)
    );
    CREATE INDEX gh_releases_by_date ON gh_releases (published DESC);
    -- Paused after GitHub said „too many“ (`github::rate`).
    CREATE TABLE gh_pause (id INTEGER PRIMARY KEY CHECK (id = 1), until INTEGER NOT NULL);",
    // 13 (stage 25): GitHub „Stöbern“ and „Gemerkt“ – the area of a
    // project (by code, else the AI's), the projects the searches found,
    // when each topic was searched, the search's own pause, and the
    // projects the user saved (they never leave).
    "ALTER TABLE gh_repos ADD COLUMN area TEXT;
    ALTER TABLE gh_repos ADD COLUMN ai_area TEXT;
    CREATE TABLE gh_browse (
        name TEXT PRIMARY KEY COLLATE NOCASE,
        -- Last time a search found it.
        found INTEGER NOT NULL
    );
    CREATE TABLE gh_browse_state (
        topic TEXT PRIMARY KEY,
        -- Due again `BROWSE_EVERY` after this (earlier after a failure).
        fetched INTEGER NOT NULL,
        -- When it was really asked (the gap between two searches).
        asked INTEGER NOT NULL
    );
    CREATE TABLE gh_browse_pause (id INTEGER PRIMARY KEY CHECK (id = 1), until INTEGER NOT NULL);
    CREATE TABLE gh_saved (
        name TEXT PRIMARY KEY COLLATE NOCASE,
        added INTEGER NOT NULL
    );",
    // 14 (stage 26): status and ticker – the services (`status_*`), what
    // they showed last (components, open incidents, history messages),
    // their history (`status_events`), the ticker (news from ticker
    // feeds, status services and watch words) and how far notifications
    // have looked (`notify_marks`, `notified_articles`).
    "-- A feed whose news go to the ticker (fetched more often).
    ALTER TABLE sources ADD COLUMN ticker INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE status_services (
        id INTEGER PRIMARY KEY,
        -- `https://host`; for platform `feed` the feed itself.
        url TEXT NOT NULL UNIQUE,
        -- `status::Platform::key`.
        platform TEXT NOT NULL,
        name TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        -- Muted component names, one per line.
        muted TEXT NOT NULL DEFAULT '',
        added INTEGER NOT NULL,
        -- 1: looked at once (events only from the second look on).
        seen INTEGER NOT NULL DEFAULT 0,
        -- `status::Level::key` of the last look; NULL: none yet.
        level TEXT,
        has_light INTEGER NOT NULL DEFAULT 1,
        last_fetch INTEGER,
        last_ok INTEGER,
        last_error TEXT,
        next_at INTEGER,
        fails INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE status_components (
        service_id INTEGER NOT NULL REFERENCES status_services(id) ON DELETE CASCADE,
        cid TEXT NOT NULL,
        name TEXT NOT NULL,
        grp TEXT,
        level TEXT NOT NULL,
        position INTEGER NOT NULL,
        PRIMARY KEY (service_id, cid)
    );
    CREATE TABLE status_incidents (
        service_id INTEGER NOT NULL REFERENCES status_services(id) ON DELETE CASCADE,
        iid TEXT NOT NULL,
        title TEXT NOT NULL,
        level TEXT NOT NULL,
        maintenance INTEGER NOT NULL DEFAULT 0,
        body TEXT NOT NULL DEFAULT '',
        updated_at INTEGER NOT NULL DEFAULT 0,
        started_at INTEGER NOT NULL DEFAULT 0,
        url TEXT,
        -- Component names, one per line.
        components TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (service_id, iid)
    );
    CREATE TABLE status_messages (
        service_id INTEGER NOT NULL REFERENCES status_services(id) ON DELETE CASCADE,
        mid TEXT NOT NULL,
        title TEXT NOT NULL,
        at INTEGER NOT NULL,
        url TEXT,
        PRIMARY KEY (service_id, mid)
    );
    CREATE TABLE status_events (
        id INTEGER PRIMARY KEY,
        service_id INTEGER NOT NULL REFERENCES status_services(id) ON DELETE CASCADE,
        at INTEGER NOT NULL,
        -- `status::events::Change::key`.
        change TEXT NOT NULL,
        level TEXT NOT NULL,
        maintenance INTEGER NOT NULL DEFAULT 0,
        iid TEXT NOT NULL,
        title TEXT NOT NULL,
        components TEXT NOT NULL DEFAULT '',
        url TEXT,
        muted INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX status_events_at ON status_events(at);
    CREATE TABLE ticker (
        id INTEGER PRIMARY KEY,
        at INTEGER NOT NULL,
        -- `notify::Source::key`: ticker, status, watch.
        kind TEXT NOT NULL,
        -- Feed, service or watch word.
        origin TEXT NOT NULL,
        title TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT '',
        -- `notify::Prio::number`.
        prio INTEGER NOT NULL,
        -- `status::Level::key` for status news.
        level TEXT,
        url TEXT,
        article_id INTEGER,
        service_id INTEGER,
        seen INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX ticker_at ON ticker(at);
    CREATE TABLE notify_marks (name TEXT PRIMARY KEY, value INTEGER NOT NULL);
    CREATE TABLE notified_articles (article_id INTEGER PRIMARY KEY);",
    // 15 (stage 28): colors on articles and GitHub projects. A removed
    // color stays as `state = 0` (its time decides against other devices);
    // the saved GitHub projects (`gh_saved`, stage 25) become red.
    "CREATE TABLE marks (
        -- `marks::Kind::key`: article, repo.
        kind TEXT NOT NULL,
        -- Article: `sync::logs::article_key`; project: owner/name.
        key TEXT NOT NULL,
        -- `marks::Color::number`, 1–5.
        color INTEGER NOT NULL,
        at INTEGER NOT NULL,
        state INTEGER NOT NULL DEFAULT 1,
        -- The article here, once it is known.
        article_id INTEGER REFERENCES articles(id) ON DELETE SET NULL,
        PRIMARY KEY (kind, key, color)
    );
    CREATE INDEX marks_article ON marks(article_id) WHERE article_id IS NOT NULL;
    CREATE INDEX marks_color ON marks(color, state, at);
    CREATE TABLE mark_names (
        color INTEGER PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        at INTEGER NOT NULL
    );
    CREATE TABLE local_state (name TEXT PRIMARY KEY, value TEXT NOT NULL);
    INSERT OR IGNORE INTO marks (kind, key, color, at, state)
        SELECT 'repo', name, 1, added, 1 FROM gh_saved;",
    // 16 (stage 27): Entwickler – makers, their channels and the entries
    // (`dev::store`). A changelog page has no ids: an entry's key comes
    // from its date and title; `told` = went to the ticker (the first look
    // of a channel sets it for all: no flood).
    "CREATE TABLE dev_vendors (
        id INTEGER PRIMARY KEY,
        -- `dev::presets::Vendor::key`, or `site:<address>` for one the user added.
        key TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        added INTEGER NOT NULL
    );
    CREATE TABLE dev_channels (
        id INTEGER PRIMARY KEY,
        vendor_id INTEGER NOT NULL REFERENCES dev_vendors(id) ON DELETE CASCADE,
        key TEXT NOT NULL,
        name TEXT NOT NULL,
        url TEXT NOT NULL,
        -- `dev::Format::key`.
        format TEXT NOT NULL,
        -- Only titles with one of these words, one per line.
        only TEXT NOT NULL DEFAULT '',
        skip_pre INTEGER NOT NULL DEFAULT 0,
        -- Switched off by the user: not fetched, entries hidden.
        off INTEGER NOT NULL DEFAULT 0,
        position INTEGER NOT NULL DEFAULT 0,
        seen INTEGER NOT NULL DEFAULT 0,
        last_fetch INTEGER,
        last_ok INTEGER,
        last_error TEXT,
        next_at INTEGER,
        fails INTEGER NOT NULL DEFAULT 0,
        UNIQUE (vendor_id, key)
    );
    CREATE TABLE dev_entries (
        id INTEGER PRIMARY KEY,
        channel_id INTEGER NOT NULL REFERENCES dev_channels(id) ON DELETE CASCADE,
        key TEXT NOT NULL,
        -- Its date, else when Brisa first saw it.
        at INTEGER NOT NULL,
        first_seen INTEGER NOT NULL,
        title TEXT NOT NULL,
        derived INTEGER NOT NULL DEFAULT 0,
        body TEXT NOT NULL DEFAULT '',
        tags TEXT NOT NULL DEFAULT '',
        url TEXT,
        due INTEGER,
        replacement TEXT NOT NULL DEFAULT '',
        -- `dev::Grade::key` of the code; NULL: unclear.
        grade TEXT,
        ai_grade TEXT,
        ai_title TEXT,
        ai_tried INTEGER NOT NULL DEFAULT 0,
        told INTEGER NOT NULL DEFAULT 0,
        near_told INTEGER NOT NULL DEFAULT 0,
        UNIQUE (channel_id, key)
    );
    CREATE INDEX dev_entries_at ON dev_entries(at);",
    // 17 (0.25.2): the logos are kept in a larger size and found more
    // often: each source is asked once more.
    "UPDATE sources SET icon_state = 'pending', icon_checked = NULL;",
    // 18 (0.26): the page of an article with only a teaser is looked at
    // once (`crate::page`); the longer text takes the teaser's place.
    "ALTER TABLE articles ADD COLUMN page_tried INTEGER NOT NULL DEFAULT 0;",
];

/// Undoes migration 18 (tests that start from an older database).
#[cfg(test)]
pub(crate) const UNDO_18: &str = "ALTER TABLE articles DROP COLUMN page_tried;";

/// Undoes migration 15 (tests that start from an older database).
#[cfg(test)]
pub(crate) const UNDO_15: &str = "DROP TABLE local_state; DROP TABLE mark_names;
    DROP TABLE marks;";

/// Undoes migration 16 (tests that start from an older database).
#[cfg(test)]
pub(crate) const UNDO_16: &str =
    "DROP TABLE dev_entries; DROP TABLE dev_channels; DROP TABLE dev_vendors;";

/// Undoes migration 14 (tests that start from an older database).
#[cfg(test)]
pub(crate) const UNDO_14: &str = "DROP TABLE notified_articles; DROP TABLE notify_marks;
    DROP TABLE ticker; DROP TABLE status_events; DROP TABLE status_messages;
    DROP TABLE status_incidents; DROP TABLE status_components; DROP TABLE status_services;
    ALTER TABLE sources DROP COLUMN ticker;";

/// Articles with their source, the source's category (`sc`) and their
/// effective category (`c`): the AI's, else the source's.
///
/// A twin (the same article from another feed, see migration 11) is left
/// out here, in the join: everything that lists, counts or works on
/// articles sees each article once.
pub const ARTICLE_FROM: &str =
    "FROM articles a JOIN sources s ON s.id = a.source_id AND a.twin_of IS NULL
     JOIN categories sc ON sc.id = s.category_id
     LEFT JOIN categories ac ON ac.id = a.ai_category_id
     JOIN categories c ON c.id = COALESCE(ac.id, s.category_id)";

/// Overview answers an article may be missing from before it fails.
pub const MAX_TRIES: i64 = 3;

/// Unusable reading-help answers before it fails: one more try, then
/// „Nochmal versuchen“ is the user's.
pub const READING_TRIES: i64 = 2;

/// How long a connection waits for the other one before giving up.
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);

/// Most articles the list shows at once.
pub const LIST_LIMIT: usize = 3_000;

/// Where an article's (or a source's) image stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImageState {
    /// Not looked for or not loaded yet.
    #[default]
    Pending,
    /// In the image cache.
    Ok,
    /// There is none: the interface draws the topic picture.
    None,
    /// Loading failed (broken, too large, wrong type): topic picture.
    Failed,
}

impl ImageState {
    pub fn key(self) -> &'static str {
        match self {
            ImageState::Pending => "pending",
            ImageState::Ok => "ok",
            ImageState::None => "none",
            ImageState::Failed => "failed",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "ok" => ImageState::Ok,
            "none" => ImageState::None,
            "failed" => ImageState::Failed,
            _ => ImageState::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub unread: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: i64,
    pub category_id: i64,
    pub title: String,
    pub url: String,
    pub unread: i64,
    pub last_fetch: Option<i64>,
    pub last_success: Option<i64>,
    /// Error of the last fetch; `None` when it worked.
    pub last_error: Option<String>,
    /// The site's icon; in the image cache when `icon_state` is `Ok`.
    pub icon_url: Option<String>,
    pub icon_state: ImageState,
    /// Own refresh interval in minutes; `None`: the default.
    pub interval_min: Option<i64>,
    /// Room on the start view (right click).
    pub priority: Priority,
    /// Its news go to the ticker, it is fetched more often (stage 26).
    pub ticker: bool,
}

/// What happens to the entries of a feed when they are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertRules {
    /// First fetch of a source (it never worked before): entries published
    /// before this are stored as read.
    pub read_before_on_first: i64,
    /// Entries published before this are not stored (they would be deleted
    /// again: older than the time articles are kept).
    pub skip_before: Option<i64>,
}

impl InsertRules {
    /// Everything stored, everything unread.
    pub const ALL: InsertRules = InsertRules {
        read_before_on_first: i64::MIN,
        skip_before: None,
    };
}

/// A category or source name as typed: trimmed, single spaces, at most
/// 80 characters; `Err` if it is empty.
pub fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    if name.is_empty() {
        Err(crate::t!("db.name_empty").into())
    } else {
        Ok(name)
    }
}

/// One line in the article list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleRow {
    pub id: i64,
    pub source_id: i64,
    /// Its effective category: the AI's, else its source's (stage 20).
    pub category_id: i64,
    /// Its category's name: decides the style.
    pub category: String,
    pub source_title: String,
    /// The title to show: the AI's, else the original.
    pub title: String,
    pub original_title: String,
    pub title_de: Option<String>,
    /// The AI's rating as stored.
    pub ai_rating: Option<Rating>,
    /// The rating to show: the AI's, raised by the safety net
    /// (`ai::arrange`); after loading the same as `ai_rating`.
    pub rating: Option<Rating>,
    pub published: i64,
    pub read: bool,
    pub image_url: Option<String>,
    pub image_state: ImageState,
    pub topic: Topic,
    /// News: ⭐ important in the matter.
    pub important: bool,
    /// News: its marks.
    pub marks: Vec<Mark>,
    /// The AI has rated it (overview done): only then can it be folded
    /// away („Nur Betroffenes zeigen“).
    pub rated: bool,
    /// Its source's priority on the start view.
    pub priority: Priority,
    /// A revision of an older entry („aktualisiert“): never „Gerade eben“.
    pub revised: bool,
    /// Actively exploited (keywords or AI): always „Dringend“.
    pub exploited: bool,
    /// The AI's one sentence for the card, if it wrote one.
    pub gist: Option<String>,
    /// The AI's short title (at most ~8 words), if it wrote one; see
    /// [`ArticleRow::short_title`].
    pub short: Option<String>,
    /// The AI's reason („Betrifft dich: …“), if rated.
    pub reason: Option<String>,
    /// How much it matters, 1–3 (stage 20); `None` if not rated so.
    pub significance: Option<u8>,
    /// The start of the text (for a card without gist), at most
    /// [`TEASER_CHARS`] characters.
    pub teaser: String,
    /// The user's colors (stage 28).
    pub colors: crate::marks::Colors,
}

/// The columns [`article_row`] reads (after `SELECT`, with [`ARTICLE_FROM`]).
fn row_columns() -> String {
    format!(
        "a.id, a.source_id, c.id, s.title, COALESCE(a.title_de, a.title),
         a.published, a.read, a.image_url, a.image_state, a.topic,
         a.title, a.title_de, a.rating, c.name, a.importance, a.marks,
         a.overview_state = 'done', s.priority, a.revised, a.exploited, a.gist_de,
         substr(a.content, 1, {TEASER_CHARS}), a.short_de, a.reason_de,
         a.significance, {}",
        crate::marks::ARTICLE_COLORS
    )
}

fn article_row(r: &rusqlite::Row) -> rusqlite::Result<ArticleRow> {
    Ok(ArticleRow {
        id: r.get(0)?,
        source_id: r.get(1)?,
        category_id: r.get(2)?,
        source_title: r.get(3)?,
        title: r.get(4)?,
        published: r.get(5)?,
        read: r.get(6)?,
        image_url: r.get(7)?,
        image_state: ImageState::from_key(&r.get::<_, String>(8)?),
        topic: topic_of(r.get(9)?),
        original_title: r.get(10)?,
        title_de: r.get(11)?,
        ai_rating: rating_of(r.get(12)?),
        rating: rating_of(r.get(12)?),
        category: r.get(13)?,
        important: important_of(r.get(14)?),
        marks: marks_of(r.get(15)?),
        rated: r.get(16)?,
        priority: Priority::from_number(r.get(17)?),
        revised: r.get(18)?,
        exploited: r.get(19)?,
        gist: r.get(20)?,
        teaser: r.get(21)?,
        short: r.get(22)?,
        reason: r.get(23)?,
        significance: significance_of(r.get(24)?),
        colors: crate::marks::Colors::from_bits(r.get(25)?),
    })
}

/// Words of a title cut for a tile when the AI wrote no short title.
pub const SHORT_WORDS: usize = 8;

impl ArticleRow {
    /// The title for tiles and „Leicht“: the AI's short title, else the
    /// shown title cut after [`SHORT_WORDS`] words (never empty).
    pub fn short_title(&self) -> String {
        if let Some(short) = self.short.as_deref().filter(|s| !s.trim().is_empty()) {
            return short.to_string();
        }
        let words: Vec<&str> = self.title.split_whitespace().collect();
        if words.len() <= SHORT_WORDS {
            return words.join(" ");
        }
        let cut = words[..SHORT_WORDS]
            .join(" ")
            .trim_end_matches([',', ':', ';', '-', '–', '—'])
            .to_string();
        format!("{cut} …")
    }
}

/// Characters of the text a list row carries for its card.
pub const TEASER_CHARS: usize = 240;

/// A whole article for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    pub id: i64,
    pub source_id: i64,
    /// Its effective category: the AI's, else its source's (stage 20).
    pub category_id: i64,
    pub category_name: String,
    /// The category of its source (where it came from).
    pub source_category: String,
    pub source_title: String,
    pub title: String,
    pub link: Option<String>,
    pub content: String,
    pub published: i64,
    pub read: bool,
    pub title_de: Option<String>,
    /// The 2–3 sentence summary of 0.3.0/0.3.1 (old data only).
    pub summary_de: Option<String>,
    /// The AI's rating as stored (the safety net is applied when shown).
    pub rating: Option<Rating>,
    pub reason_de: Option<String>,
    pub image_url: Option<String>,
    pub image_state: ImageState,
    pub topic: Topic,
    pub overview: JobState,
    /// State of the reading help (the column is still `summary_state`).
    pub summary: JobState,
    /// „Für dich“.
    pub assessment_de: Option<String>,
    /// „Kurz erklärt“.
    pub glossary: Vec<Term>,
    /// The German reading version of the whole article.
    pub reading_de: Option<String>,
    /// The AI's one sentence for the cards.
    pub gist: Option<String>,
    /// Actively exploited (keywords or AI).
    pub exploited: bool,
    /// A revision of an older entry.
    pub revised: bool,
    /// Language of the source's feed (`de`, `en`), if it names one.
    pub language: Option<String>,
    /// The style the AI prepared it in (`None`: not yet).
    pub ai_style: Option<Style>,
    /// News: ⭐ important.
    pub important: bool,
    /// News: marks.
    pub marks: Vec<Mark>,
    /// News: „Technisch erklärt“.
    pub technical_de: Option<String>,
}

/// An article as the AI work sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiRow {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub source_title: String,
    /// Its effective category (the AI's, else the source's): the style of
    /// its reading help.
    pub category: String,
    /// Its source's category: the hint and the fallback of the overview.
    pub source_category: String,
    /// Language of the source's feed.
    pub language: Option<String>,
    pub published: i64,
    pub read: bool,
    pub title_de: Option<String>,
    pub rating: Option<Rating>,
    pub overview: JobState,
    pub summary: JobState,
    /// The style of its AI results.
    pub ai_style: Option<Style>,
    /// News: ⭐ important.
    pub important: bool,
    pub source_id: i64,
    /// Its page was not looked at yet ([`crate::page`]).
    pub page_open: bool,
}

/// An unread article for the counters on the left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadMark {
    pub category_id: i64,
    pub source_id: i64,
    pub category: String,
    pub title: String,
    pub title_de: Option<String>,
    pub rating: Option<Rating>,
    pub important: bool,
    pub marks: Vec<Mark>,
    pub rated: bool,
}

/// Articles of a category whose AI results have another style than the
/// category has now (`Db::style_counts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleCount {
    pub category_id: i64,
    pub category: String,
    /// `None`: done before 0.3.5 without a noted style.
    pub style: Option<Style>,
    pub articles: usize,
}

/// Usage of the AI in one month.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MonthUsage {
    pub requests: u64,
    pub usage: Usage,
    pub cost_chf: f64,
}

/// An article as it comes out of a feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewArticle {
    /// Unique within its source: the feed's id, else the link.
    pub guid: String,
    pub link: Option<String>,
    pub title: String,
    pub content: String,
    /// `None`: the feed has no date; Brisa uses the time it first saw it.
    pub published: Option<i64>,
    /// An image from the feed (absolute http/https URL), if it has one.
    pub image: Option<String>,
    /// The feed marks it as a revision of an older entry
    /// (`feed::revised_guids`, `detect::revised_text`): „aktualisiert“.
    pub revised: bool,
}

/// An article whose page Brisa still has to look at for a preview image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageLookup {
    pub id: i64,
    pub link: Option<String>,
}

/// A source whose icon Brisa still has to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconJob {
    pub source_id: i64,
    /// Where the site may live, best first: where most of its newest
    /// articles are, then the feed itself.
    pub sites: Vec<String>,
}

/// Which articles the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    /// „Betrifft mich“: 🔴 and 🟡 only (`ai::arrange` filters).
    Mine,
    /// „⭐ Wichtig“: important news (`ai::arrange` filters).
    Important,
    /// News with a mark (`ai::arrange` filters).
    Mark(Mark),
    Category(i64),
    Source(i64),
}

/// A start category with its sources (title, URL).
pub struct SeedCategory {
    pub name: &'static str,
    pub sources: &'static [(&'static str, &'static str)],
}

pub struct Db {
    conn: Connection,
}

impl Db {
    /// Opens (or creates) the database at `path` and migrates it.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", dir.display()))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("Datenbank {} nicht offen: {e}", path.display()))?;
        Self::setup(conn, true)
    }

    /// An empty database in memory (tests).
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        Self::setup(conn, false)
    }

    fn setup(conn: Connection, wal: bool) -> Result<Self, String> {
        let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
        conn.busy_timeout(BUSY_TIMEOUT).map_err(fail)?;
        if wal {
            conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
                .map_err(fail)?;
        }
        conn.pragma_update(None, "foreign_keys", true)
            .map_err(fail)?;
        let mut db = Self { conn };
        let before = db.schema_version().map_err(fail)?;
        db.migrate()?;
        if before > 0 && before < 7 {
            db.fill_exploited()
                .map_err(|e| format!("Datenbank-Erkennung: {e}"))?;
        }
        if before > 0 && before < 11 {
            db.fill_twins()
                .map_err(|e| format!("Datenbank-Doppelte: {e}"))?;
        }
        db.fill_topics()
            .map_err(|e| format!("Datenbank-Themen: {e}"))?;
        Ok(db)
    }

    /// The connection, for the sync folder's own queries (`sync`).
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Schema version of the open file.
    pub fn schema_version(&self) -> rusqlite::Result<i64> {
        self.conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
    }

    fn migrate(&mut self) -> Result<(), String> {
        let fail = |e: rusqlite::Error| format!("Datenbank-Migration: {e}");
        let current = self.schema_version().map_err(fail)?;
        if current > SCHEMA_VERSION {
            return Err(format!(
                "Die Datenbank stammt von einer neueren Brisa-Version (Schema {current}, \
                 diese Version kennt {SCHEMA_VERSION})."
            ));
        }
        for (version, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let tx = self.conn.transaction().map_err(fail)?;
            tx.execute_batch(sql).map_err(fail)?;
            tx.pragma_update(None, "user_version", version as i64 + 1)
                .map_err(fail)?;
            tx.commit().map_err(fail)?;
        }
        Ok(())
    }

    /// Marks stored articles as actively exploited by their words (after
    /// the migration to schema 7; new ones get it on storing). Returns how
    /// many it marked.
    pub fn fill_exploited(&mut self) -> rusqlite::Result<usize> {
        let all: Vec<(i64, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, title, substr(content, 1, ?1) FROM articles WHERE exploited = 0",
            )?;
            stmt.query_map([crate::detect::EXPLOITED_CHARS as i64 * 4], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let hits: Vec<i64> = all
            .into_iter()
            .filter(|(_, title, content)| crate::detect::exploited(title, content))
            .map(|(id, _, _)| id)
            .collect();
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE articles SET exploited = 1 WHERE id = ?1")?;
            for id in &hits {
                stmt.execute([id])?;
            }
        }
        tx.commit()?;
        Ok(hits.len())
    }

    /// Finds the twins among stored articles (after the migration to
    /// schema 11; new ones are found on storing): the same link from
    /// another source than its first copy. Read once, read everywhere.
    /// Returns how many twins it found.
    pub fn fill_twins(&mut self) -> rusqlite::Result<usize> {
        let all: Vec<(i64, i64, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, source_id, link FROM articles
                  WHERE link IS NOT NULL AND link_key IS NULL ORDER BY id",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut first: HashMap<String, (i64, i64)> = HashMap::new();
        let mut twins = 0;
        let tx = self.conn.transaction()?;
        {
            let mut set =
                tx.prepare("UPDATE articles SET link_key = ?2, twin_of = ?3 WHERE id = ?1")?;
            for (id, source, link) in all {
                let Some(key) = crate::links::same_article_key(&link) else {
                    continue;
                };
                let twin_of = match first.get(&key) {
                    Some(&(p, s)) if s != source => Some(p),
                    Some(_) => None,
                    None => {
                        first.insert(key.clone(), (id, source));
                        None
                    }
                };
                twins += usize::from(twin_of.is_some());
                set.execute(params![id, key, twin_of])?;
            }
            // Read in one feed: read.
            tx.execute(
                "UPDATE articles SET read = 1
                  WHERE twin_of IS NULL AND read = 0
                    AND id IN (SELECT twin_of FROM articles WHERE twin_of IS NOT NULL AND read = 1)",
                [],
            )?;
        }
        tx.commit()?;
        Ok(twins)
    }

    /// Sets the topic of articles that have none (after the migration from
    /// schema 1). Returns how many it set.
    pub fn fill_topics(&mut self) -> rusqlite::Result<usize> {
        let missing: Vec<(i64, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT a.id, a.title, c.name FROM articles a
                 JOIN sources s ON s.id = a.source_id
                 JOIN categories c ON c.id = s.category_id
                 WHERE a.topic IS NULL",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        if missing.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE articles SET topic = ?2 WHERE id = ?1")?;
            for (id, title, category) in &missing {
                stmt.execute(params![id, topic::topic(title, category).key()])?;
            }
        }
        tx.commit()?;
        Ok(missing.len())
    }

    /// Writes the start categories and sources, but only into an empty
    /// database. `true` if it did.
    pub fn seed(&mut self, seed: &[SeedCategory]) -> rusqlite::Result<bool> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        for (cat_pos, category) in seed.iter().enumerate() {
            tx.execute(
                "INSERT INTO categories (name, position) VALUES (?1, ?2)",
                params![category.name, cat_pos as i64],
            )?;
            let category_id = tx.last_insert_rowid();
            for (pos, (title, url)) in category.sources.iter().enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO sources (category_id, title, url, position)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![category_id, title, url, pos as i64],
                )?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// Categories in their order, with unread articles.
    pub fn categories(&self) -> rusqlite::Result<Vec<Category>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name,
                    (SELECT COUNT(*) FROM articles a JOIN sources s ON s.id = a.source_id
                     WHERE COALESCE(a.ai_category_id, s.category_id) = c.id AND a.read = 0
                       AND a.twin_of IS NULL)
             FROM categories c ORDER BY c.position, c.name",
        )?;
        stmt.query_map([], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                unread: r.get(2)?,
            })
        })?
        .collect()
    }

    /// All sources in category order, with unread articles and fetch state.
    pub fn sources(&self) -> rusqlite::Result<Vec<Source>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.category_id, s.title, s.url,
                    (SELECT COUNT(*) FROM articles a
                      WHERE a.source_id = s.id AND a.read = 0 AND a.twin_of IS NULL),
                    s.last_fetch, s.last_success, s.last_error, s.icon_url, s.icon_state,
                    s.interval_min, s.priority, s.ticker
             FROM sources s JOIN categories c ON c.id = s.category_id
             ORDER BY c.position, s.position, s.title",
        )?;
        stmt.query_map([], |r| {
            Ok(Source {
                id: r.get(0)?,
                category_id: r.get(1)?,
                title: r.get(2)?,
                url: r.get(3)?,
                unread: r.get(4)?,
                last_fetch: r.get(5)?,
                last_success: r.get(6)?,
                last_error: r.get(7)?,
                icon_url: r.get(8)?,
                icon_state: ImageState::from_key(&r.get::<_, String>(9)?),
                interval_min: r.get(10)?,
                priority: Priority::from_number(r.get(11)?),
                ticker: r.get::<_, i64>(12)? != 0,
            })
        })?
        .collect()
    }

    /// Unread articles in all sources.
    pub fn unread_total(&self) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "SELECT COUNT(*) FROM articles WHERE read = 0 AND twin_of IS NULL",
            [],
            |r| r.get(0),
        )
    }

    /// Articles for the list, newest first.
    pub fn articles(&self, filter: Filter, limit: usize) -> rusqlite::Result<Vec<ArticleRow>> {
        self.search(filter, "", limit)
    }

    /// Articles for the list whose title, German title, text or German
    /// reading version contain every word of `query` (as a word or the start
    /// of one, without accents and case), newest first. An empty query
    /// finds all.
    pub fn search(
        &self,
        filter: Filter,
        query: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<ArticleRow>> {
        let (condition, value) = match filter {
            // „Betrifft mich“ needs the safety net: `ai::arrange` filters.
            Filter::All | Filter::Mine | Filter::Important | Filter::Mark(_) => ("1 = ?1", 1),
            Filter::Category(id) => ("c.id = ?1", id),
            Filter::Source(id) => ("a.source_id = ?1", id),
        };
        let fts = fts_query(query);
        let matching = if fts.is_some() {
            "AND a.id IN (SELECT rowid FROM articles_fts WHERE articles_fts MATCH ?3)"
        } else {
            "AND ?3 IS NULL"
        };
        let sql = format!(
            "SELECT {}
             {ARTICLE_FROM}
             WHERE {condition} {matching}
             ORDER BY a.published DESC, a.id DESC LIMIT ?2",
            row_columns()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        stmt.query_map(params![value, limit as i64, fts], article_row)?
            .collect()
    }

    /// The rows of these articles (any order; twins and unknown ids left
    /// out).
    pub fn article_rows(&self, ids: &[i64]) -> rusqlite::Result<Vec<ArticleRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT {} {ARTICLE_FROM} WHERE a.id IN ({list})",
            row_columns()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        stmt.query_map([], article_row)?.collect()
    }

    /// One article for the reader.
    pub fn article(&self, id: i64) -> rusqlite::Result<Option<Article>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT a.id, a.source_id, s.title, a.title, a.link, a.content, a.published,
                        a.read, a.title_de, a.summary_de, a.rating, a.reason_de,
                        c.id, c.name, a.image_url, a.image_state, a.topic,
                        a.overview_state, a.summary_state, a.assessment_de, a.glossary,
                        a.reading_de, s.language, a.ai_style, a.importance, a.marks,
                        a.technical_de, a.gist_de, a.exploited, a.revised, sc.name
                 {ARTICLE_FROM} WHERE a.id = ?1"
                ),
                [id],
                |r| {
                    Ok(Article {
                        id: r.get(0)?,
                        source_id: r.get(1)?,
                        source_title: r.get(2)?,
                        title: r.get(3)?,
                        link: r.get(4)?,
                        content: r.get(5)?,
                        published: r.get(6)?,
                        read: r.get(7)?,
                        title_de: r.get(8)?,
                        summary_de: r.get(9)?,
                        rating: rating_of(r.get(10)?),
                        reason_de: r.get(11)?,
                        category_id: r.get(12)?,
                        category_name: r.get(13)?,
                        image_url: r.get(14)?,
                        image_state: ImageState::from_key(&r.get::<_, String>(15)?),
                        topic: topic_of(r.get(16)?),
                        overview: JobState::from_key(&r.get::<_, String>(17)?),
                        summary: JobState::from_key(&r.get::<_, String>(18)?),
                        assessment_de: r.get(19)?,
                        glossary: r
                            .get::<_, Option<String>>(20)?
                            .and_then(|g| serde_json::from_str(&g).ok())
                            .unwrap_or_default(),
                        reading_de: r.get(21)?,
                        language: r.get(22)?,
                        ai_style: style_of(r.get(23)?),
                        important: important_of(r.get(24)?),
                        marks: marks_of(r.get(25)?),
                        technical_de: r.get(26)?,
                        gist: r.get(27)?,
                        exploited: r.get(28)?,
                        revised: r.get(29)?,
                        source_category: r.get(30)?,
                    })
                },
            )
            .optional()
    }

    pub fn set_read(&self, id: i64, read: bool) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE articles SET read = ?2 WHERE id = ?1",
            params![id, read],
        )?;
        Ok(())
    }

    /// Stores new articles of a source; known ones (same guid) stay as they
    /// are. Returns how many were new.
    pub fn insert_articles(
        &mut self,
        source_id: i64,
        items: &[NewArticle],
        now: i64,
    ) -> rusqlite::Result<usize> {
        self.insert_articles_with(source_id, items, now, InsertRules::ALL)
    }

    /// Like [`Db::insert_articles`], with the rules for a first fetch and
    /// for entries older than the time articles are kept.
    pub fn insert_articles_with(
        &mut self,
        source_id: i64,
        items: &[NewArticle],
        now: i64,
        rules: InsertRules,
    ) -> rusqlite::Result<usize> {
        let (category, first): (String, bool) = self
            .conn
            .query_row(
                "SELECT c.name, s.last_success IS NULL
                 FROM sources s JOIN categories c ON c.id = s.category_id
                 WHERE s.id = ?1",
                [source_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        let tx = self.conn.transaction()?;
        let mut added = 0;
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO articles
                     (source_id, guid, link, title, content, published, fetched, image_url, topic,
                      read, revised, exploited, link_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )?;
            // The same article from another source: a twin, hidden, read
            // as its first copy is (migration 11).
            let mut twin = tx.prepare(
                "UPDATE articles
                    SET twin_of = (SELECT MIN(p.id) FROM articles p
                                    WHERE p.link_key = ?2 AND p.twin_of IS NULL
                                      AND p.source_id != articles.source_id AND p.id < ?1)
                  WHERE id = ?1",
            )?;
            let mut twin_read = tx.prepare(
                "UPDATE articles SET read = (SELECT p.read FROM articles p WHERE p.id = articles.twin_of)
                  WHERE id = ?1 AND twin_of IS NOT NULL",
            )?;
            // A known article without image yet (e.g. from before 0.2.0)
            // takes the feed's image.
            let mut fill_image = tx.prepare(
                "UPDATE articles SET image_url = ?3
                 WHERE source_id = ?1 AND guid = ?2 AND image_url IS NULL
                       AND image_state = 'pending'",
            )?;
            // A known article stored with the fetch time (the feed's date
            // could not be read, before 0.5.1) takes the real date; older
            // than the first-fetch limit, it counts as read as it would have.
            let mut fix_date = tx.prepare(
                "UPDATE articles SET published = ?3, read = read OR ?4
                 WHERE source_id = ?1 AND guid = ?2 AND published = fetched
                       AND ?3 < fetched",
            )?;
            for item in items {
                // No date, or a date in the future: the time Brisa saw it.
                let published = item.published.filter(|p| *p <= now).unwrap_or(now);
                if rules.skip_before.is_some_and(|before| published < before) {
                    continue;
                }
                let read = first && published < rules.read_before_on_first;
                let key = item
                    .link
                    .as_deref()
                    .and_then(crate::links::same_article_key);
                let new = insert.execute(params![
                    source_id,
                    item.guid,
                    item.link,
                    item.title,
                    item.content,
                    published,
                    now,
                    item.image,
                    topic::topic(&item.title, &category).key(),
                    read,
                    item.revised,
                    crate::detect::exploited(&item.title, &item.content),
                    key,
                ])?;
                if new == 1 && key.is_some() {
                    let id = tx.last_insert_rowid();
                    twin.execute(params![id, key])?;
                    if twin_read.execute([id])? > 0 {
                        // A twin: nothing new to see.
                        continue;
                    }
                }
                added += new;
                if new == 0
                    && let Some(image) = &item.image
                {
                    fill_image.execute(params![source_id, item.guid, image])?;
                }
                if new == 0 && item.published.is_some_and(|p| p == published) {
                    fix_date.execute(params![
                        source_id,
                        item.guid,
                        published,
                        published < rules.read_before_on_first,
                    ])?;
                }
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Notes the result of a fetch: `Err` keeps the message for the warning
    /// sign, `Ok` clears it.
    pub fn record_fetch(
        &self,
        source_id: i64,
        now: i64,
        result: Result<(), &str>,
    ) -> rusqlite::Result<()> {
        match result {
            Ok(()) => self.conn.execute(
                "UPDATE sources SET last_fetch = ?2, last_success = ?2, last_error = NULL
                 WHERE id = ?1",
                params![source_id, now],
            )?,
            Err(e) => self.conn.execute(
                "UPDATE sources SET last_fetch = ?2, last_error = ?3 WHERE id = ?1",
                params![source_id, now, e],
            )?,
        };
        Ok(())
    }

    /// A fetch that found the feed unchanged (HTTP 304): only its time.
    pub fn touch_fetch(&self, source_id: i64, now: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET last_fetch = ?2 WHERE id = ?1",
            params![source_id, now],
        )?;
        Ok(())
    }

    /// Deletes the articles published before `before` (with them their AI
    /// results; images go with the next tidy-up of the cache). Colored ones
    /// stay (stage 28), and with them their pictures. Returns how many.
    pub fn delete_older_than(&self, before: i64) -> rusqlite::Result<usize> {
        self.conn.execute(
            "DELETE FROM articles WHERE published < ?1
               AND id NOT IN (SELECT article_id FROM marks
                              WHERE state = 1 AND article_id IS NOT NULL)",
            [before],
        )
    }

    // ---- Images -------------------------------------------------------------

    /// Articles published since `since` whose page still has to be looked
    /// at, newest first.
    pub fn image_lookups(&self, since: i64, limit: usize) -> rusqlite::Result<Vec<ImageLookup>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, link FROM articles
             WHERE image_state = 'pending' AND image_url IS NULL AND published >= ?1
               AND twin_of IS NULL
             ORDER BY published DESC, id DESC LIMIT ?2",
        )?;
        stmt.query_map(params![since, limit as i64], |r| {
            Ok(ImageLookup {
                id: r.get(0)?,
                link: r.get(1)?,
            })
        })?
        .collect()
    }

    /// Image URLs still to load for articles published since `since`,
    /// newest first, each URL once.
    pub fn image_downloads(&self, since: i64, limit: usize) -> rusqlite::Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT image_url FROM articles
             WHERE image_state = 'pending' AND image_url IS NOT NULL AND published >= ?1
             GROUP BY image_url ORDER BY MAX(published) DESC LIMIT ?2",
        )?;
        stmt.query_map(params![since, limit as i64], |r| r.get(0))?
            .collect()
    }

    /// Result of a page lookup: the preview image found, or none.
    pub fn set_image_found(&self, id: i64, url: Option<&str>) -> rusqlite::Result<()> {
        match url {
            Some(url) => self.conn.execute(
                "UPDATE articles SET image_url = ?2 WHERE id = ?1",
                params![id, url],
            )?,
            None => self.conn.execute(
                "UPDATE articles SET image_state = 'none' WHERE id = ?1",
                [id],
            )?,
        };
        Ok(())
    }

    /// Result of loading `url`: for every pending article with it.
    pub fn set_image_state(&self, url: &str, state: ImageState) -> rusqlite::Result<usize> {
        self.conn.execute(
            "UPDATE articles SET image_state = ?2
             WHERE image_url = ?1 AND image_state = 'pending'",
            params![url, state.key()],
        )
    }

    /// Image URLs in the cache (state `Ok`) and icon URLs, for tidying up.
    pub fn cached_image_urls(&self) -> rusqlite::Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT image_url FROM articles WHERE image_state = 'ok' AND image_url IS NOT NULL
             UNION SELECT icon_url FROM sources WHERE icon_state = 'ok' AND icon_url IS NOT NULL",
        )?;
        let mut urls: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        // GitHub's pictures share the cache.
        urls.extend(self.gh_cached_picture_urls()?);
        Ok(urls)
    }

    /// Sources whose icon is still to load: never tried, or failed more
    /// than `retry_after` seconds ago.
    pub fn icon_jobs(&self, now: i64, retry_after: i64) -> rusqlite::Result<Vec<IconJob>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.url,
                    (SELECT group_concat(link, char(10)) FROM
                        (SELECT a.link FROM articles a
                         WHERE a.source_id = s.id AND a.link IS NOT NULL
                         ORDER BY a.published DESC LIMIT 9))
             FROM sources s
             WHERE s.icon_state = 'pending'
                OR (s.icon_state IN ('none', 'failed') AND COALESCE(s.icon_checked, 0) < ?1)
             ORDER BY s.id",
        )?;
        stmt.query_map([now - retry_after], |r| {
            let feed: String = r.get(1)?;
            let links: Option<String> = r.get(2)?;
            Ok(IconJob {
                source_id: r.get(0)?,
                sites: crate::images::icon_sites(&feed, links.as_deref().unwrap_or_default()),
            })
        })?
        .collect()
    }

    /// Result of loading a source's icon.
    pub fn set_icon(
        &self,
        source_id: i64,
        url: Option<&str>,
        state: ImageState,
        now: i64,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET icon_url = ?2, icon_state = ?3, icon_checked = ?4 WHERE id = ?1",
            params![source_id, url, state.key(), now],
        )?;
        Ok(())
    }
}

impl Db {
    // ---- AI -----------------------------------------------------------------

    /// Notes the language a source's feed names.
    pub fn set_source_language(
        &self,
        source_id: i64,
        language: Option<&str>,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET language = ?2 WHERE id = ?1",
            params![source_id, language],
        )?;
        Ok(())
    }

    /// The article if its page is worth a look: only a teaser, a web
    /// address, not tried yet.
    pub fn page_job(&self, id: i64) -> rusqlite::Result<Option<crate::page::Job>> {
        let job = self
            .conn
            .query_row(
                "SELECT id, title, content, link FROM articles
                  WHERE id = ?1 AND page_tried = 0 AND link IS NOT NULL",
                [id],
                |r| {
                    Ok(crate::page::Job {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        content: r.get(2)?,
                        link: r.get(3)?,
                    })
                },
            )
            .optional()?;
        Ok(job.filter(|j| {
            crate::page::is_teaser(&j.content) && crate::links::safe_link(&j.link).is_some()
        }))
    }

    /// The page was looked at: its text takes the teaser's place; `None`:
    /// nothing usable there.
    pub fn set_page_text(&self, id: i64, text: Option<&str>) -> rusqlite::Result<()> {
        match text {
            Some(text) => self.conn.execute(
                "UPDATE articles SET page_tried = 1, content = ?2 WHERE id = ?1",
                params![id, text],
            )?,
            None => self
                .conn
                .execute("UPDATE articles SET page_tried = 1 WHERE id = ?1", [id])?,
        };
        Ok(())
    }

    const AI_COLUMNS: &str = "a.id, a.title, a.content, s.title, c.name, s.language, a.published,
         a.read, a.title_de, a.rating, a.overview_state, a.summary_state, a.ai_style,
         a.importance, sc.name, a.source_id, a.page_tried = 0 AND a.link IS NOT NULL";

    fn ai_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AiRow> {
        Ok(AiRow {
            id: r.get(0)?,
            title: r.get(1)?,
            content: r.get(2)?,
            source_title: r.get(3)?,
            category: r.get(4)?,
            language: r.get(5)?,
            published: r.get(6)?,
            read: r.get(7)?,
            title_de: r.get(8)?,
            rating: rating_of(r.get(9)?),
            overview: JobState::from_key(&r.get::<_, String>(10)?),
            summary: JobState::from_key(&r.get::<_, String>(11)?),
            ai_style: style_of(r.get(12)?),
            important: important_of(r.get(13)?),
            source_category: r.get(14)?,
            source_id: r.get(15)?,
            page_open: r.get(16)?,
        })
    }

    /// Articles published since `since`, newest first (for the AI work).
    pub fn ai_rows(&self, since: i64) -> rusqlite::Result<Vec<AiRow>> {
        let sql = format!(
            "SELECT {} {ARTICLE_FROM} WHERE a.published >= ?1
             ORDER BY a.published DESC, a.id DESC",
            Self::AI_COLUMNS
        );
        let mut stmt = self.conn.prepare(&sql)?;
        stmt.query_map([since], Self::ai_row)?.collect()
    }

    /// One article for the AI.
    pub fn ai_article(&self, id: i64) -> rusqlite::Result<Option<AiRow>> {
        let sql = format!("SELECT {} {ARTICLE_FROM} WHERE a.id = ?1", Self::AI_COLUMNS);
        self.conn.query_row(&sql, [id], Self::ai_row).optional()
    }

    /// What the counters on the left need of every unread article.
    pub fn unread_marks(&self) -> rusqlite::Result<Vec<UnreadMark>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT c.name, a.title, a.title_de, a.rating, a.importance, a.marks,
                    c.id, s.id, a.overview_state = 'done'
             {ARTICLE_FROM} WHERE a.read = 0"
        ))?;
        stmt.query_map([], |r| {
            Ok(UnreadMark {
                category: r.get(0)?,
                title: r.get(1)?,
                title_de: r.get(2)?,
                rating: rating_of(r.get(3)?),
                important: important_of(r.get(4)?),
                marks: marks_of(r.get(5)?),
                category_id: r.get(6)?,
                source_id: r.get(7)?,
                rated: r.get(8)?,
            })
        })?
        .collect()
    }

    /// Stores a checked overview entry. `keep_title`: the article is in the
    /// target language already; its own title stays. A security entry
    /// clears importance and marks, a news entry the rating. Prepared in
    /// another style before, „Für dich“/„Kurz gesagt“ and „Technisch
    /// erklärt“ go too (they meant something else); the reading version
    /// stays until the new one is there. The category the AI chose is kept
    /// by its id (a rename keeps it); none or an unknown one: NULL, the
    /// source's category counts.
    pub fn save_overview(&self, o: &Overview, keep_title: bool, now: i64) -> rusqlite::Result<()> {
        let (style, rating, importance, marks) = match &o.grade {
            Grade::Security(rating) => (Style::Security, Some(rating.key()), None, None),
            Grade::News { important, marks } => (
                Style::News,
                None,
                Some(if *important { "high" } else { "normal" }),
                Some(Mark::join(marks)),
            ),
        };
        self.conn.execute(
            "UPDATE articles SET title_de = CASE WHEN ?6 THEN NULL ELSE ?2 END,
                    rating = ?3, reason_de = ?4, topic = ?5,
                    overview_state = 'done', overview_at = ?7,
                    gist_de = ?11, exploited = exploited OR ?12, short_de = ?13,
                    assessment_de = CASE WHEN ai_style IS ?8 THEN assessment_de END,
                    technical_de = CASE WHEN ai_style IS ?8 THEN technical_de END,
                    ai_style = ?8, importance = ?9, marks = ?10,
                    ai_category_id = (SELECT id FROM categories WHERE name = ?14),
                    significance = ?15
             WHERE id = ?1",
            params![
                o.id,
                o.title,
                rating,
                o.reason,
                o.topic.key(),
                keep_title,
                now,
                style.key(),
                importance,
                marks,
                o.gist,
                o.exploited,
                o.short,
                o.category,
                o.significance
            ],
        )?;
        Ok(())
    }

    /// Sets the priority of a source on the start view.
    pub fn set_priority(&self, source_id: i64, priority: Priority) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET priority = ?2 WHERE id = ?1",
            params![source_id, priority.number()],
        )?;
        Ok(())
    }

    pub fn set_overview_state(&self, id: i64, state: JobState, now: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE articles SET overview_state = ?2, overview_at = ?3 WHERE id = ?1",
            params![id, state.key(), now],
        )?;
        Ok(())
    }

    /// An answer left this article out: one more try; at [`MAX_TRIES`] it
    /// fails. Returns the new state.
    pub fn missed_overview(&self, id: i64, now: i64) -> rusqlite::Result<JobState> {
        self.conn.execute(
            "UPDATE articles SET overview_tries = overview_tries + 1,
                    overview_state = CASE WHEN overview_tries + 1 >= ?2 THEN 'failed'
                                          ELSE overview_state END,
                    overview_at = ?3
             WHERE id = ?1",
            params![id, MAX_TRIES, now],
        )?;
        let state: String = self.conn.query_row(
            "SELECT overview_state FROM articles WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(JobState::from_key(&state))
    }

    /// Stores a checked reading help; its job is done.
    pub fn save_reading(&self, id: i64, help: &Reading, now: i64) -> rusqlite::Result<()> {
        let glossary = (!help.glossary.is_empty())
            .then(|| serde_json::to_string(&help.glossary).unwrap_or_default());
        self.conn.execute(
            "UPDATE articles SET assessment_de = ?2, glossary = ?3, reading_de = ?4,
                    technical_de = ?6, summary_state = 'done', summary_at = ?5
             WHERE id = ?1",
            params![
                id,
                help.assessment,
                glossary,
                help.reading,
                now,
                help.technical
            ],
        )?;
        Ok(())
    }

    pub fn set_summary_state(&self, id: i64, state: JobState, now: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE articles SET summary_state = ?2, summary_at = ?3 WHERE id = ?1",
            params![id, state.key(), now],
        )?;
        Ok(())
    }

    /// The reading-help answer was unusable: once more; at
    /// [`READING_TRIES`] it fails. Returns the state it has now.
    pub fn missed_reading(&self, id: i64, now: i64) -> rusqlite::Result<JobState> {
        self.conn.execute(
            "UPDATE articles SET summary_tries = summary_tries + 1,
                    summary_state = CASE WHEN summary_tries + 1 >= ?2 THEN 'failed'
                                         ELSE 'pending' END,
                    summary_at = ?3
             WHERE id = ?1",
            params![id, READING_TRIES, now],
        )?;
        let state: String = self.conn.query_row(
            "SELECT summary_state FROM articles WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(JobState::from_key(&state))
    }

    /// „Nochmal versuchen“ on a failed reading help: asked again, with
    /// fresh tries.
    pub fn retry_reading(&self, id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE articles SET summary_state = 'pending', summary_tries = 0
             WHERE id = ?1 AND summary_state = 'failed'",
            [id],
        )?;
        Ok(())
    }

    /// „Neu einstufen“: every article since `since` gets overview and
    /// reading help again. The old texts stay visible until the new ones are
    /// there. Returns how many.
    pub fn reset_ai(&self, since: i64) -> rusqlite::Result<usize> {
        self.conn.execute(
            "UPDATE articles SET overview_state = 'pending', overview_tries = 0,
                    summary_state = 'pending', summary_tries = 0
             WHERE published >= ?1",
            [since],
        )
    }

    /// Articles published since `since` with an overview, by category and
    /// the style it was made in (for the question when a category changes
    /// its style).
    pub fn style_counts(&self, since: i64) -> rusqlite::Result<Vec<StyleCount>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT c.id, c.name, a.ai_style, COUNT(*) {ARTICLE_FROM}
                 WHERE a.published >= ?1 AND a.overview_state = 'done'
                 GROUP BY c.id, c.name, a.ai_style ORDER BY c.position, c.name"
        ))?;
        stmt.query_map([since], |r| {
            Ok(StyleCount {
                category_id: r.get(0)?,
                category: r.get(1)?,
                style: style_of(r.get(2)?),
                articles: r.get::<_, i64>(3)?.max(0) as usize,
            })
        })?
        .collect()
    }

    /// The articles of `category_id` since `since` that were prepared in
    /// another style than `style` get overview and reading help again (old
    /// texts stay visible until the new ones are there). Returns how many.
    pub fn restyle(&self, category_id: i64, style: Style, since: i64) -> rusqlite::Result<usize> {
        self.conn.execute(
            "UPDATE articles SET overview_state = 'pending', overview_tries = 0,
                    summary_state = 'pending', summary_tries = 0
             WHERE overview_state = 'done' AND ai_style IS NOT ?2 AND published >= ?3
               AND COALESCE(ai_category_id,
                            (SELECT category_id FROM sources WHERE id = source_id)) = ?1",
            params![category_id, style.key(), since],
        )
    }

    /// Articles published since `since`.
    pub fn count_since(&self, since: i64) -> rusqlite::Result<usize> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM articles WHERE published >= ?1 AND twin_of IS NULL",
                [since],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as usize)
    }

    /// Adds one answer to the month's usage.
    pub fn add_usage(&self, month: &str, usage: Usage, cost_chf: f64) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO ai_usage (month, requests, input_tokens, output_tokens,
                                   cache_read_tokens, cache_write_tokens, cost_chf)
             VALUES (?1, 1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(month) DO UPDATE SET
                requests = requests + 1,
                input_tokens = input_tokens + ?2,
                output_tokens = output_tokens + ?3,
                cache_read_tokens = cache_read_tokens + ?4,
                cache_write_tokens = cache_write_tokens + ?5,
                cost_chf = cost_chf + ?6",
            params![
                month,
                usage.input_tokens as i64,
                usage.output_tokens as i64,
                usage.cache_read_tokens as i64,
                usage.cache_write_tokens as i64,
                cost_chf
            ],
        )?;
        Ok(())
    }

    /// Usage of one month; nothing yet is all zero.
    pub fn month_usage(&self, month: &str) -> rusqlite::Result<MonthUsage> {
        Ok(self
            .conn
            .query_row(
                "SELECT requests, input_tokens, output_tokens, cache_read_tokens,
                        cache_write_tokens, cost_chf
                 FROM ai_usage WHERE month = ?1",
                [month],
                |r| {
                    let n = |i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
                    Ok(MonthUsage {
                        requests: n(0)?,
                        usage: Usage {
                            input_tokens: n(1)?,
                            output_tokens: n(2)?,
                            cache_read_tokens: n(3)?,
                            cache_write_tokens: n(4)?,
                        },
                        cost_chf: r.get(5)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }
}

impl Db {
    // ---- Managing categories and sources (0.5.0) -----------------------------

    fn name_taken(
        &self,
        table: &str,
        column: &str,
        name: &str,
        except: i64,
    ) -> rusqlite::Result<bool> {
        let sql =
            format!("SELECT COUNT(*) FROM {table} WHERE lower({column}) = lower(?1) AND id != ?2");
        self.conn
            .query_row(&sql, params![name, except], |r| r.get::<_, i64>(0))
            .map(|n| n > 0)
    }

    /// A new category at the end. `Err`: empty or taken name.
    pub fn add_category(&self, name: &str) -> Result<i64, String> {
        let name = clean_name(name)?;
        let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
        if self
            .name_taken("categories", "name", &name, 0)
            .map_err(fail)?
        {
            return Err(crate::t!("db.category_exists", name = name));
        }
        self.conn
            .execute(
                "INSERT INTO categories (name, position)
                 VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM categories))",
                [&name],
            )
            .map_err(fail)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The category with this name (case does not matter).
    pub fn category_by_name(&self, name: &str) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT id FROM categories WHERE lower(name) = lower(?1)",
                [name.trim()],
                |r| r.get(0),
            )
            .optional()
    }

    fn category_name(&self, id: i64) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row("SELECT name FROM categories WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
    }

    /// Renames a category; its articles without AI result get their topic
    /// again. Returns the old name (the settings follow the category).
    pub fn rename_category(&mut self, id: i64, name: &str) -> Result<String, String> {
        let name = clean_name(name)?;
        let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
        let old = self
            .category_name(id)
            .map_err(fail)?
            .ok_or(crate::t!("db.category_not_found"))?;
        if self
            .name_taken("categories", "name", &name, id)
            .map_err(fail)?
        {
            return Err(crate::t!("db.category_exists", name = name));
        }
        self.conn
            .execute(
                "UPDATE categories SET name = ?2 WHERE id = ?1",
                params![id, name],
            )
            .map_err(fail)?;
        self.retopic_category(id).map_err(fail)?;
        Ok(old)
    }

    /// Moves a category one place up (`up`) or down. `false`: it is at the
    /// end already.
    pub fn move_category(&mut self, id: i64, up: bool) -> rusqlite::Result<bool> {
        let mut ids: Vec<i64> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM categories ORDER BY position, name")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let Some(ix) = ids.iter().position(|c| *c == id) else {
            return Ok(false);
        };
        let other = if up { ix.checked_sub(1) } else { Some(ix + 1) };
        let Some(other) = other.filter(|o| *o < ids.len()) else {
            return Ok(false);
        };
        ids.swap(ix, other);
        let tx = self.conn.transaction()?;
        for (position, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE categories SET position = ?2 WHERE id = ?1",
                params![id, position as i64],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Articles of a category (for the question before deleting it).
    pub fn category_article_count(&self, id: i64) -> rusqlite::Result<usize> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM articles a JOIN sources s ON s.id = a.source_id
                 WHERE s.category_id = ?1",
                [id],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as usize)
    }

    /// Deletes a category with its sources and their articles. Returns its
    /// name (the settings for it go too).
    pub fn delete_category(&self, id: i64) -> rusqlite::Result<Option<String>> {
        let name = self.category_name(id)?;
        // Articles the AI put here fall back to their source's category (and
        // never into a later category that gets the same id).
        self.conn.execute(
            "UPDATE articles SET ai_category_id = NULL WHERE ai_category_id = ?1",
            [id],
        )?;
        self.conn
            .execute("DELETE FROM categories WHERE id = ?1", [id])?;
        Ok(name)
    }

    /// The source with this feed URL.
    pub fn source_by_url(&self, url: &str) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row("SELECT id FROM sources WHERE url = ?1", [url.trim()], |r| {
                r.get(0)
            })
            .optional()
    }

    /// A new source at the end of its category. `Err`: empty title, bad
    /// URL, or the URL is there already.
    pub fn add_source(&self, category_id: i64, title: &str, url: &str) -> Result<i64, String> {
        let title = clean_name(title)?;
        let url = crate::links::safe_link(url.trim()).ok_or(crate::t!("error.only_http"))?;
        let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
        if self.source_by_url(&url).map_err(fail)?.is_some() {
            return Err(crate::t!("db.source_exists").into());
        }
        self.category_name(category_id)
            .map_err(fail)?
            .ok_or(crate::t!("db.category_not_found"))?;
        self.conn
            .execute(
                "INSERT INTO sources (category_id, title, url, position)
                 VALUES (?1, ?2, ?3,
                         (SELECT COALESCE(MAX(position), -1) + 1 FROM sources
                          WHERE category_id = ?1))",
                params![category_id, title, url],
            )
            .map_err(fail)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_source(&self, id: i64, title: &str) -> Result<(), String> {
        let title = clean_name(title)?;
        self.conn
            .execute(
                "UPDATE sources SET title = ?2 WHERE id = ?1",
                params![id, title],
            )
            .map_err(|e| format!("Datenbank: {e}"))?;
        Ok(())
    }

    /// Moves a source into another category (at its end); its articles
    /// without AI result get their topic again.
    pub fn move_source(&mut self, id: i64, category_id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET category_id = ?2,
                    position = (SELECT COALESCE(MAX(position), -1) + 1 FROM sources
                                WHERE category_id = ?2)
             WHERE id = ?1",
            params![id, category_id],
        )?;
        self.retopic_category(category_id)?;
        Ok(())
    }

    /// Own refresh interval in minutes; `None`: the default.
    pub fn set_source_interval(&self, id: i64, minutes: Option<i64>) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET interval_min = ?2 WHERE id = ?1",
            params![id, minutes],
        )?;
        Ok(())
    }

    /// Articles of a source (for the question before deleting it).
    pub fn source_article_count(&self, id: i64) -> rusqlite::Result<usize> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM articles WHERE source_id = ?1",
                [id],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as usize)
    }

    /// Articles per source of the seven days before `now` („Quellen
    /// verwalten“: how much a source brings). Sources without any are absent.
    pub fn articles_per_week(
        &self,
        now: i64,
    ) -> rusqlite::Result<std::collections::HashMap<i64, usize>> {
        let mut stmt = self.conn.prepare(
            "SELECT source_id, COUNT(*) FROM articles
              WHERE published >= ?1 AND published <= ?2
              GROUP BY source_id",
        )?;
        let rows = stmt.query_map([now - 7 * 86_400, now], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?.max(0) as usize))
        })?;
        rows.collect()
    }

    /// Sources whose newest entries (up to 10, at least 3) are, four of
    /// five, only titles (`detect::title_only`): „nur Titel“ in „Quellen
    /// verwalten“.
    pub fn title_only_sources(&self) -> rusqlite::Result<std::collections::HashSet<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT source_id, title, substr(content, 1, 2000) FROM (
                 SELECT source_id, title, content,
                        ROW_NUMBER() OVER (PARTITION BY source_id
                                           ORDER BY published DESC, id DESC) AS n
                   FROM articles)
              WHERE n <= 10",
        )?;
        let mut count: std::collections::HashMap<i64, (usize, usize)> = Default::default();
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (source, title, content) = row?;
            let entry = count.entry(source).or_default();
            entry.0 += 1;
            entry.1 += usize::from(crate::detect::title_only(&title, &content));
        }
        Ok(count
            .into_iter()
            .filter(|(_, (all, thin))| *all >= 3 && thin * 5 >= all * 4)
            .map(|(source, _)| source)
            .collect())
    }

    /// Deletes a source with its articles. Their images and the icon leave
    /// the cache with the next tidy-up (`images::Cache::prune`).
    pub fn delete_source(&self, id: i64) -> rusqlite::Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM sources WHERE id = ?1", [id])?
            > 0)
    }

    /// The topic of the category's articles without AI result, from title
    /// and (new) category name. Returns how many changed.
    pub fn retopic_category(&mut self, category_id: i64) -> rusqlite::Result<usize> {
        let Some(category) = self.category_name(category_id)? else {
            return Ok(0);
        };
        let rows: Vec<(i64, String, Option<String>)> = {
            let mut stmt = self.conn.prepare(
                "SELECT a.id, a.title, a.topic FROM articles a
                 JOIN sources s ON s.id = a.source_id
                 WHERE s.category_id = ?1 AND a.overview_state != 'done'",
            )?;
            stmt.query_map([category_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        {
            let mut stmt = tx.prepare("UPDATE articles SET topic = ?2 WHERE id = ?1")?;
            for (id, title, old) in &rows {
                let topic = topic::topic(title, &category).key();
                if old.as_deref() != Some(topic) {
                    stmt.execute(params![id, topic])?;
                    changed += 1;
                }
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Imports categories and sources (OPML): unknown categories are
    /// created, known URLs skipped. Returns (new, already there).
    pub fn import(&self, categories: &[crate::opml::Folder]) -> Result<(usize, usize), String> {
        let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
        let (mut added, mut known) = (0, 0);
        for folder in categories {
            let mut category = None;
            for feed in &folder.feeds {
                let Some(url) = crate::links::safe_link(feed.url.trim()) else {
                    continue;
                };
                if self.source_by_url(&url).map_err(fail)?.is_some() {
                    known += 1;
                    continue;
                }
                let id = match category {
                    Some(id) => id,
                    None => {
                        let id = match self.category_by_name(&folder.name).map_err(fail)? {
                            Some(id) => id,
                            None => self.add_category(&folder.name)?,
                        };
                        category = Some(id);
                        id
                    }
                };
                self.add_source(id, &feed.title, &url)?;
                added += 1;
            }
        }
        Ok((added, known))
    }
}

/// The FTS5 query for what the user typed: every word must occur, as a
/// word or the start of one (`"exch"*`). `None`: nothing to look for.
/// Quotes keep FTS5's own syntax (`OR`, `NEAR`, `-`) out.
pub fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// A stored rating; unknown values count as none.
fn rating_of(key: Option<String>) -> Option<Rating> {
    key.as_deref().and_then(Rating::from_key)
}

fn significance_of(value: Option<i64>) -> Option<u8> {
    value.filter(|v| (1..=3).contains(v)).map(|v| v as u8)
}

fn style_of(key: Option<String>) -> Option<Style> {
    key.as_deref().and_then(Style::from_key)
}

fn important_of(key: Option<String>) -> bool {
    key.as_deref() == Some("high")
}

fn marks_of(stored: Option<String>) -> Vec<Mark> {
    stored.as_deref().map(Mark::split).unwrap_or_default()
}

/// A stored topic; articles from before the topic was set count as news.
fn topic_of(key: Option<String>) -> Topic {
    key.as_deref().map(Topic::from_key).unwrap_or(Topic::News)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &[SeedCategory] = &[
        SeedCategory {
            name: "Security",
            sources: &[
                ("Eins", "https://eins.example/feed"),
                ("Zwei", "https://zwei.example/feed"),
            ],
        },
        SeedCategory {
            name: "KI",
            sources: &[("Drei", "https://drei.example/feed")],
        },
    ];

    fn item(guid: &str, published: Option<i64>) -> NewArticle {
        NewArticle {
            guid: guid.into(),
            link: Some(format!("https://example.com/{guid}")),
            title: format!("Titel {guid}"),
            content: "Text".into(),
            published,
            image: None,
            revised: false,
        }
    }

    fn seeded() -> Db {
        let mut db = Db::open_in_memory().unwrap();
        assert!(db.seed(SEED).unwrap());
        db
    }

    #[test]
    fn schema_hat_aktuelle_version_und_ki_spalten() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let mut stmt = db.conn.prepare("PRAGMA table_info(articles)").unwrap();
        let columns: Vec<String> = stmt
            .query_map([], |r| r.get(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for c in [
            "title_de",
            "summary_de",
            "assessment_de",
            "glossary",
            "reading_de",
            "rating",
            "reason_de",
            "read",
            "guid",
            "ai_style",
            "importance",
            "marks",
            "technical_de",
        ] {
            assert!(columns.iter().any(|x| x == c), "Spalte {c} fehlt");
        }
    }

    #[test]
    fn datei_wird_angelegt_und_wieder_geoeffnet() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unter/brisa.db");
        {
            let mut db = Db::open(&path).unwrap();
            db.seed(SEED).unwrap();
        }
        let mut db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(!db.seed(SEED).unwrap(), "zweites Mal nicht befüllen");
        assert_eq!(db.sources().unwrap().len(), 3);
    }

    #[test]
    fn neuere_datenbank_wird_abgelehnt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        drop(conn);
        let err = Db::open(&path).err().unwrap();
        assert!(err.contains("neueren Brisa-Version"), "{err}");
    }

    #[test]
    fn startquellen_nur_in_leere_datenbank() {
        let mut db = seeded();
        assert!(!db.seed(SEED).unwrap());
        let names: Vec<_> = db
            .categories()
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["Security", "KI"]);
        let sources = db.sources().unwrap();
        assert_eq!(sources.len(), 3);
        assert_eq!(sources[2].title, "Drei");
    }

    /// The same article from two feeds of one site (SRF „Das Neueste“ and
    /// „Aktuelle News“): shown once, read together, back when its first
    /// copy goes.
    #[test]
    fn gleicher_artikel_aus_zwei_feeds_einmal() {
        let mut db = seeded();
        let ids: Vec<i64> = db.sources().unwrap().iter().map(|s| s.id).collect();
        let (eins, zwei) = (ids[0], ids[1]);
        let mut a = item("urn:srf:1", Some(100));
        a.link = Some("https://www.srf.ch/news/belgien".into());
        let mut b = a.clone();
        b.link = Some("https://www.srf.ch/news/belgien?utm_source=rss".into());
        assert_eq!(
            db.insert_articles(eins, &[a, item("x", Some(90))], 200)
                .unwrap(),
            2
        );
        assert_eq!(
            db.insert_articles(zwei, &[b], 200).unwrap(),
            0,
            "nichts Neues"
        );
        let titles = |db: &Db| -> Vec<(i64, String, bool)> {
            db.articles(Filter::All, 100)
                .unwrap()
                .into_iter()
                .map(|r| (r.source_id, r.title, r.read))
                .collect()
        };
        assert_eq!(titles(&db).len(), 2, "einmal");
        assert_eq!(db.unread_total().unwrap(), 2);
        assert_eq!(db.articles(Filter::Source(zwei), 100).unwrap().len(), 0);
        // Gelesen über den Zwilling (der Sync-Ordner kennt ihn so): beide.
        let twin: i64 = db
            .conn
            .query_row(
                "SELECT id FROM articles WHERE source_id = ?1",
                [zwei],
                |r| r.get(0),
            )
            .unwrap();
        db.set_read(twin, true).unwrap();
        assert!(titles(&db).iter().any(|t| t.1 == "Titel urn:srf:1" && t.2));
        let first = titles(&db)
            .into_iter()
            .find(|t| t.0 == eins && t.1 == "Titel urn:srf:1");
        assert!(first.is_some_and(|t| t.2));
        db.set_read(twin, false).unwrap();
        assert_eq!(db.unread_total().unwrap(), 2);
        // Die erste Quelle geht: der Zwilling ist wieder da.
        assert!(db.delete_source(eins).unwrap());
        let left = titles(&db);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, zwei);
        // Ein dritter Feed derselben Seite wird Zwilling des neuen Ersten.
        let mut c = item("urn:srf:1", Some(100));
        c.link = Some("http://srf.ch/news/belgien/".into());
        assert_eq!(db.insert_articles(ids[2], &[c], 300).unwrap(), 0);
        assert_eq!(titles(&db).len(), 1);
    }

    /// Stored before 0.17.3: the twins are found after the migration; read
    /// in one feed counts as read.
    #[test]
    fn migration_von_schema_10_findet_zwillinge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..10] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 10).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'News');
                 INSERT INTO sources (id, category_id, title, url) VALUES
                   (1, 1, 'Das Neueste', 'https://srf.example/neu'),
                   (2, 1, 'Aktuelle News', 'https://srf.example/akt');
                 INSERT INTO articles (source_id, guid, link, title, published, fetched, read) VALUES
                   (1, 'g1', 'https://www.srf.ch/a', 'A', 100, 100, 0),
                   (2, 'g1', 'https://www.srf.ch/a', 'A', 100, 100, 1),
                   (2, 'g2', 'https://www.srf.ch/b', 'B', 100, 100, 0),
                   (1, 'g3', 'https://www.srf.ch/c', 'C', 100, 100, 0),
                   (1, 'g4', 'https://www.srf.ch/c', 'C neu', 110, 110, 0);",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let rows = db.articles(Filter::All, 100).unwrap();
        let mut titles: Vec<(&str, bool)> =
            rows.iter().map(|r| (r.title.as_str(), r.read)).collect();
        titles.sort();
        // Gleiche Quelle, gleicher Link (eine Aktualisierung): bleibt.
        assert_eq!(
            titles,
            [("A", true), ("B", false), ("C", false), ("C neu", false)]
        );
    }

    #[test]
    fn duplikate_werden_ignoriert() {
        let mut db = seeded();
        let now = 1_800_000_000;
        let items = [
            item("a", Some(now - 100)),
            item("b", None),
            item("a", Some(now)),
        ];
        assert_eq!(db.insert_articles(1, &items, now).unwrap(), 2);
        assert_eq!(db.insert_articles(1, &items, now + 60).unwrap(), 0);
        // Dieselbe GUID in einer anderen Quelle ist ein eigener Artikel
        // (mit eigenem Link; derselbe Link: ein Zwilling, siehe unten).
        let mut other = items[0].clone();
        other.link = Some("https://zwei.example/a".into());
        assert_eq!(db.insert_articles(2, &[other], now).unwrap(), 1);
        assert_eq!(db.unread_total().unwrap(), 3);
    }

    #[test]
    fn liste_neueste_oben_und_filter() {
        let mut db = seeded();
        let now = 1_800_000_000;
        db.insert_articles(1, &[item("alt", Some(now - 3600))], now)
            .unwrap();
        db.insert_articles(3, &[item("neu", Some(now - 60))], now)
            .unwrap();
        // Ohne Datum: Zeit des Abrufs. Aus der Zukunft: ebenfalls.
        db.insert_articles(
            2,
            &[item("ohne", None), item("zukunft", Some(now + 9999))],
            now,
        )
        .unwrap();
        let all = db.articles(Filter::All, 100).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[3].title, "Titel alt");
        assert_eq!(all[2].title, "Titel neu");
        assert!(all[..2].iter().all(|a| a.published == now));
        let security = db.articles(Filter::Category(1), 100).unwrap();
        assert_eq!(security.len(), 3);
        let ki = db.articles(Filter::Category(2), 100).unwrap();
        assert_eq!(ki.len(), 1);
        assert_eq!(ki[0].source_title, "Drei");
        assert_eq!(db.articles(Filter::Source(2), 100).unwrap().len(), 2);
        assert_eq!(db.articles(Filter::All, 1).unwrap().len(), 1);
    }

    #[test]
    fn gelesen_und_zaehler() {
        let mut db = seeded();
        let now = 1_800_000_000;
        db.insert_articles(1, &[item("a", Some(now)), item("b", Some(now - 1))], now)
            .unwrap();
        db.insert_articles(3, &[item("c", Some(now))], now).unwrap();
        let first = db.articles(Filter::All, 10).unwrap()[0].id;
        db.set_read(first, true).unwrap();
        let article = db.article(first).unwrap().unwrap();
        assert!(article.read);
        assert_eq!(article.summary_de, None);
        assert_eq!(db.unread_total().unwrap(), 2);
        let unread: Vec<_> = db.categories().unwrap().iter().map(|c| c.unread).collect();
        assert_eq!(unread.iter().sum::<i64>(), 2);
        db.set_read(first, false).unwrap();
        assert_eq!(db.unread_total().unwrap(), 3);
        assert_eq!(db.article(9999).unwrap(), None);
    }

    #[test]
    fn fehler_pro_quelle() {
        let db = seeded();
        db.record_fetch(1, 100, Err("HTTP 404")).unwrap();
        db.record_fetch(2, 100, Ok(())).unwrap();
        let s = db.sources().unwrap();
        assert_eq!(s[0].last_error.as_deref(), Some("HTTP 404"));
        assert_eq!(s[0].last_success, None);
        assert_eq!(s[1].last_error, None);
        assert_eq!(s[1].last_success, Some(100));
        db.record_fetch(1, 200, Ok(())).unwrap();
        assert_eq!(db.sources().unwrap()[0].last_error, None);
    }

    #[test]
    fn migration_von_schema_1() {
        // Eine Datenbank, wie Brisa 0.1.x sie schreibt.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url) VALUES (1, 1, 'Q', 'https://q.example/feed');
                 INSERT INTO articles (source_id, guid, link, title, content, published, fetched, read)
                 VALUES (1, 'g1', 'https://q.example/1', 'Ransomware trifft Spital', 'Text', 100, 100, 1),
                        (1, 'g2', 'https://q.example/2', 'Wochenrückblick', 'Text', 200, 200, 0);",
            )
            .unwrap();
        }
        let mut db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let rows = db.articles(Filter::All, 10).unwrap();
        assert_eq!(rows.len(), 2);
        // Alles bleibt, Bild offen, Thema aus Titel und Kategorie.
        assert_eq!(rows[0].title, "Wochenrückblick");
        assert_eq!(rows[0].topic, Topic::Security);
        assert_eq!(rows[1].topic, Topic::Ransomware);
        assert!(rows[1].read);
        assert!(rows.iter().all(|r| r.image_state == ImageState::Pending));
        assert!(rows.iter().all(|r| r.image_url.is_none()));
        let sources = db.sources().unwrap();
        assert_eq!(sources[0].icon_state, ImageState::Pending);
        // Der nächste Abruf bringt das Bild aus dem Feed nach.
        let mut again = item("g1", Some(100));
        again.image = Some("https://q.example/bild.jpg".into());
        assert_eq!(db.insert_articles(1, &[again], 300).unwrap(), 0);
        let first = db.article(rows[1].id).unwrap().unwrap();
        assert_eq!(
            first.image_url.as_deref(),
            Some("https://q.example/bild.jpg")
        );
        assert_eq!(first.category_name, "Security");
        // Zweites Öffnen: nichts mehr zu tun.
        drop(db);
        let mut db = Db::open(&path).unwrap();
        assert_eq!(db.fill_topics().unwrap(), 0);
    }

    #[test]
    fn migration_von_schema_2() {
        // Eine Datenbank, wie Brisa 0.2.x sie schreibt.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.execute_batch(MIGRATIONS[1]).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url, icon_state)
                 VALUES (1, 1, 'Q', 'https://q.example/feed', 'ok');
                 INSERT INTO articles (source_id, guid, link, title, content, published, fetched,
                                       read, image_url, image_state, topic)
                 VALUES (1, 'g1', 'https://q.example/1', 'Exchange zero-day', 'Text', 100, 100, 1,
                         'https://q.example/b.jpg', 'ok', 'vulnerability');",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        // Alles bleibt; KI offen, noch kein Verbrauch.
        let rows = db.articles(Filter::All, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Exchange zero-day");
        assert_eq!(rows[0].rating, None);
        assert_eq!(rows[0].image_state, ImageState::Ok);
        assert_eq!(rows[0].topic, Topic::Vulnerability);
        assert!(rows[0].read);
        let a = db.article(rows[0].id).unwrap().unwrap();
        assert_eq!(a.overview, JobState::Pending);
        assert_eq!(a.summary, JobState::Pending);
        let ai = db.ai_rows(0).unwrap();
        assert_eq!(ai.len(), 1);
        assert_eq!(ai[0].language, None);
        assert_eq!(db.month_usage("2026-12").unwrap(), MonthUsage::default());
        // Das Logo wird noch einmal gesucht (Schema 17).
        assert_eq!(db.sources().unwrap()[0].icon_state, ImageState::Pending);
    }

    #[test]
    fn migration_von_schema_3() {
        // Eine Datenbank, wie Brisa 0.3.0/0.3.1 sie schreibt: ein frischer
        // und ein alter Artikel mit Kurzfassung, einer ohne.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        let now = crate::now();
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..3] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 3).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url, language)
                 VALUES (1, 1, 'Q', 'https://q.example/feed', 'en');",
            )
            .unwrap();
            let insert = |guid: &str, published: i64, summary: Option<&str>, state: &str| {
                conn.execute(
                    "INSERT INTO articles (source_id, guid, title, content, published, fetched,
                                           summary_de, overview_state, summary_state, rating)
                     VALUES (1, ?1, ?1, 'Text', ?2, ?2, ?3, 'done', ?4, 'critical')",
                    params![guid, published, summary, state],
                )
                .unwrap();
            };
            insert("neu", now - 3_600, Some("Zwei Sätze."), "done");
            insert("alt", now - 8 * 86_400, Some("Alte Sätze."), "done");
            insert("abgelehnt", now - 60, None, "refused");
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let by_guid = |guid: &str| -> Article {
            let id: i64 = db
                .conn
                .query_row("SELECT id FROM articles WHERE guid = ?1", [guid], |r| {
                    r.get(0)
                })
                .unwrap();
            db.article(id).unwrap().unwrap()
        };
        // Frisch mit Kurzfassung: bekommt die neue Form, die alte bleibt sichtbar.
        let fresh = by_guid("neu");
        assert_eq!(fresh.summary, JobState::Pending);
        assert_eq!(fresh.summary_de.as_deref(), Some("Zwei Sätze."));
        assert_eq!(fresh.assessment_de, None);
        assert!(fresh.glossary.is_empty());
        assert_eq!(fresh.reading_de, None);
        assert_eq!(fresh.language.as_deref(), Some("en"));
        assert_eq!(fresh.overview, JobState::Done, "Überblick bleibt");
        // Älter als 7 Tage und abgelehnte: bleiben, wie sie sind.
        assert_eq!(by_guid("alt").summary, JobState::Done);
        assert_eq!(by_guid("abgelehnt").summary, JobState::Refused);
    }

    #[test]
    fn ki_ergebnisse_speichern() {
        let mut db = seeded();
        let now = 1_800_000_000;
        db.insert_articles(1, &[item("a", Some(now)), item("b", Some(now - 10))], now)
            .unwrap();
        db.set_source_language(1, Some("de")).unwrap();
        let rows = db.ai_rows(0).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].language.as_deref(), Some("de"));
        assert_eq!(rows[0].category, "Security");
        let (a, b) = (rows[0].id, rows[1].id);
        let overview = |id, title: &str| Overview {
            id,
            category: None,
            significance: None,
            title: title.into(),
            grade: Grade::Security(Rating::Critical),
            reason: "Betrifft dich: Exchange.".into(),
            topic: Topic::Vulnerability,
            short: Some("Kurztitel Exchange".into()),
            gist: Some("Kernsatz.".into()),
            exploited: true,
        };
        db.save_overview(&overview(a, "Deutscher Titel"), false, now)
            .unwrap();
        // Gleiche Sprache: der eigene Titel bleibt.
        db.save_overview(&overview(b, "Übersetzt"), true, now)
            .unwrap();
        let list = db.articles(Filter::All, 10).unwrap();
        assert_eq!(list[0].title, "Deutscher Titel");
        assert_eq!(list[0].original_title, "Titel a");
        assert_eq!(list[0].rating, Some(Rating::Critical));
        assert_eq!(list[1].title, "Titel b");
        assert_eq!(list[1].title_de, None);
        // Kurztitel und Grund kommen mit der Liste, auch bei gleicher Sprache.
        assert_eq!(list[0].short.as_deref(), Some("Kurztitel Exchange"));
        assert_eq!(list[1].short.as_deref(), Some("Kurztitel Exchange"));
        assert_eq!(list[0].reason.as_deref(), Some("Betrifft dich: Exchange."));
        let article = db.article(a).unwrap().unwrap();
        assert_eq!(article.overview, JobState::Done);
        assert_eq!(
            article.reason_de.as_deref(),
            Some("Betrifft dich: Exchange.")
        );
        let help = Reading {
            assessment: "Für dich.".into(),
            glossary: vec![Term {
                term: "RCE".into(),
                text: "Code aus der Ferne.".into(),
            }],
            reading: Some("## Titel\n\nText.".into()),
            technical: None,
        };
        db.save_reading(a, &help, now).unwrap();
        let article = db.article(a).unwrap().unwrap();
        assert_eq!(article.summary, JobState::Done);
        assert_eq!(article.assessment_de.as_deref(), Some("Für dich."));
        assert_eq!(article.glossary, help.glossary);
        assert_eq!(article.reading_de.as_deref(), Some("## Titel\n\nText."));
        assert_eq!(article.language.as_deref(), Some("de"));
        db.save_reading(
            b,
            &Reading {
                glossary: Vec::new(),
                reading: None,
                ..help.clone()
            },
            now,
        )
        .unwrap();
        let other = db.article(b).unwrap().unwrap();
        assert!(other.glossary.is_empty());
        assert_eq!(other.reading_de, None);
        // Fehlt ein Artikel dreimal in der Antwort: gescheitert.
        assert_eq!(db.missed_overview(b, now).unwrap(), JobState::Done);
        db.reset_ai(0).unwrap();
        assert_eq!(db.missed_overview(b, now).unwrap(), JobState::Pending);
        assert_eq!(db.missed_overview(b, now).unwrap(), JobState::Pending);
        assert_eq!(db.missed_overview(b, now).unwrap(), JobState::Failed);
        // Neu einstufen: offen, alte Texte bleiben sichtbar.
        assert_eq!(db.reset_ai(now - 5).unwrap(), 1);
        let article = db.article(a).unwrap().unwrap();
        assert_eq!(article.overview, JobState::Pending);
        assert_eq!(article.summary, JobState::Pending);
        assert_eq!(article.assessment_de.as_deref(), Some("Für dich."));
        assert_eq!(db.count_since(now - 5).unwrap(), 1);
        assert_eq!(db.unread_marks().unwrap().len(), 2);
        assert_eq!(article.ai_style, Some(Style::Security));
    }

    #[test]
    fn news_und_wechsel_der_art() {
        let mut db = seeded();
        let now = 1_800_000_000;
        // Quelle 3 liegt in „KI“.
        db.insert_articles(3, &[item("n", Some(now)), item("m", Some(now - 9))], now)
            .unwrap();
        let rows = db.ai_rows(0).unwrap();
        let (n, m) = (rows[0].id, rows[1].id);
        let security = Overview {
            id: n,
            category: None,
            significance: None,
            title: "Neues Modell".into(),
            short: None,
            grade: Grade::Security(Rating::Info),
            reason: "Allgemein.".into(),
            topic: Topic::Ai,
            gist: None,
            exploited: false,
        };
        db.save_overview(&security, false, now).unwrap();
        let help = Reading {
            assessment: "Betrifft dich nicht.".into(),
            glossary: Vec::new(),
            reading: Some("Lesefassung.".into()),
            technical: None,
        };
        db.save_reading(n, &help, now).unwrap();
        db.save_overview(
            &Overview {
                id: m,
                ..security.clone()
            },
            false,
            now,
        )
        .unwrap();
        // Noch als Sicherheit aufbereitet: zwei Artikel in „KI“.
        let counts = db.style_counts(0).unwrap();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts[0].category, "KI");
        assert_eq!(counts[0].style, Some(Style::Security));
        assert_eq!(counts[0].articles, 2);
        // Nach Rückfrage: nur die aus den letzten Tagen, nur „KI“.
        assert_eq!(
            db.restyle(counts[0].category_id, Style::News, now - 5)
                .unwrap(),
            1
        );
        assert_eq!(
            db.restyle(1, Style::News, 0).unwrap(),
            0,
            "andere Kategorie"
        );
        let a = db.article(n).unwrap().unwrap();
        assert_eq!(a.overview, JobState::Pending);
        assert_eq!(a.summary, JobState::Pending);
        assert_eq!(
            a.assessment_de.as_deref(),
            Some("Betrifft dich nicht."),
            "bleibt sichtbar"
        );
        // Als News: Wichtigkeit und Markierungen statt Einstufung; die alte
        // Einschätzung fällt weg, die Lesefassung bleibt bis zur neuen.
        let news = Overview {
            grade: Grade::News {
                important: true,
                marks: vec![Mark::NewModel, Mark::Research],
            },
            reason: "Neues Frontier-Modell.".into(),
            ..security.clone()
        };
        db.save_overview(&news, false, now).unwrap();
        let a = db.article(n).unwrap().unwrap();
        assert_eq!(a.ai_style, Some(Style::News));
        assert_eq!(a.rating, None);
        assert!(a.important);
        assert_eq!(a.marks, [Mark::NewModel, Mark::Research]);
        assert_eq!(a.assessment_de, None);
        assert_eq!(a.reading_de.as_deref(), Some("Lesefassung."));
        db.save_reading(
            n,
            &Reading {
                assessment: "Kurz gesagt.".into(),
                technical: Some("Technisch.".into()),
                ..help
            },
            now,
        )
        .unwrap();
        let a = db.article(n).unwrap().unwrap();
        assert_eq!(a.technical_de.as_deref(), Some("Technisch."));
        let list = db.articles(Filter::Important, 10).unwrap();
        let row = list.iter().find(|r| r.id == n).unwrap();
        assert!(row.important);
        assert_eq!(row.marks, [Mark::NewModel, Mark::Research]);
        assert_eq!(row.category, "KI");
        let unread = db.unread_marks().unwrap();
        assert!(unread.iter().any(|u| u.important && u.category == "KI"));
        // Gleiche Art nochmals: Texte bleiben.
        db.save_overview(&news, false, now).unwrap();
        assert!(db.article(n).unwrap().unwrap().technical_de.is_some());
        // Jetzt passt die Art für einen, der andere ist noch Sicherheit.
        let counts = db.style_counts(0).unwrap();
        assert_eq!(counts.len(), 2);
    }

    #[test]
    fn migration_von_schema_4() {
        // Eine Datenbank, wie Brisa 0.3.2–0.3.4 sie schreibt.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        let now = crate::now();
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..4] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 4).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name, position) VALUES (1, 'Security', 0), (2, 'KI', 1);
                 INSERT INTO sources (id, category_id, title, url, language)
                 VALUES (1, 1, 'Q', 'https://q.example/feed', 'en'),
                        (2, 2, 'K', 'https://k.example/feed', NULL);",
            )
            .unwrap();
            let insert = |source: i64, guid: &str, state: &str| {
                conn.execute(
                    "INSERT INTO articles (source_id, guid, title, content, published, fetched,
                                           overview_state, summary_state, rating, assessment_de)
                     VALUES (?1, ?2, ?2, 'Text', ?3, ?3, ?4, 'done', 'info', 'Für dich.')",
                    params![source, guid, now - 3_600, state],
                )
                .unwrap();
            };
            insert(1, "sicherheit", "done");
            insert(2, "ki", "done");
            insert(2, "ki-offen", "pending");
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let by_guid = |guid: &str| -> Article {
            let id: i64 = db
                .conn
                .query_row("SELECT id FROM articles WHERE guid = ?1", [guid], |r| {
                    r.get(0)
                })
                .unwrap();
            db.article(id).unwrap().unwrap()
        };
        // Bisher war alles Sicherheit; die Texte bleiben.
        let ki = by_guid("ki");
        assert_eq!(ki.ai_style, Some(Style::Security));
        assert_eq!(ki.rating, Some(Rating::Info));
        assert_eq!(ki.assessment_de.as_deref(), Some("Für dich."));
        assert!(!ki.important);
        assert!(ki.marks.is_empty());
        assert_eq!(ki.technical_de, None);
        assert_eq!(by_guid("ki-offen").ai_style, None);
        // Damit lässt sich fragen: zwei Artikel als Sicherheit aufbereitet.
        let counts = db.style_counts(0).unwrap();
        assert_eq!(
            counts
                .iter()
                .map(|c| (c.category.as_str(), c.style, c.articles))
                .collect::<Vec<_>>(),
            [
                ("Security", Some(Style::Security), 1),
                ("KI", Some(Style::Security), 1)
            ]
        );
    }

    #[test]
    fn verbrauch_pro_monat() {
        let db = seeded();
        let usage = Usage {
            input_tokens: 1000,
            output_tokens: 200,
            cache_read_tokens: 50,
            cache_write_tokens: 10,
        };
        db.add_usage("2026-12", usage, 0.01).unwrap();
        db.add_usage("2026-12", usage, 0.02).unwrap();
        db.add_usage("2027-01", usage, 0.5).unwrap();
        let dec = db.month_usage("2026-12").unwrap();
        assert_eq!(dec.requests, 2);
        assert_eq!(dec.usage.input_tokens, 2000);
        assert_eq!(dec.usage.cache_write_tokens, 20);
        assert!((dec.cost_chf - 0.03).abs() < 1e-9);
        assert_eq!(db.month_usage("2027-01").unwrap().requests, 1);
    }

    #[test]
    fn bilder_suchen_laden_und_merken() {
        let mut db = seeded();
        let now = 1_800_000_000;
        let mut a = item("a", Some(now - 30));
        a.image = Some("https://img.example/gleich.jpg".into());
        let mut b = item("b", Some(now - 20));
        b.image = Some("https://img.example/gleich.jpg".into());
        let c = item("c", Some(now - 10));
        let mut d = item("d", Some(now));
        d.link = None;
        db.insert_articles(1, &[a, b, c, d], now).unwrap();
        // Seite ansehen: nur die ohne Bild, neueste zuerst.
        let lookups = db.image_lookups(0, 10).unwrap();
        assert_eq!(lookups.len(), 2);
        assert_eq!(lookups[0].link, None);
        assert_eq!(lookups[1].link.as_deref(), Some("https://example.com/c"));
        assert!(
            db.image_lookups(now - 5, 10).unwrap().len() == 1,
            "nur die neueren"
        );
        db.set_image_found(lookups[0].id, None).unwrap();
        db.set_image_found(lookups[1].id, Some("https://img.example/og.png"))
            .unwrap();
        assert!(db.image_lookups(0, 10).unwrap().is_empty());
        // Laden: jede URL einmal, neueste zuerst.
        let downloads = db.image_downloads(0, 10).unwrap();
        assert_eq!(
            downloads,
            [
                "https://img.example/og.png",
                "https://img.example/gleich.jpg"
            ]
        );
        assert_eq!(
            db.set_image_state("https://img.example/gleich.jpg", ImageState::Ok)
                .unwrap(),
            2
        );
        db.set_image_state("https://img.example/og.png", ImageState::Failed)
            .unwrap();
        assert!(db.image_downloads(0, 10).unwrap().is_empty());
        let states: Vec<_> = db
            .articles(Filter::All, 10)
            .unwrap()
            .iter()
            .map(|r| r.image_state)
            .collect();
        assert_eq!(
            states,
            [
                ImageState::None,
                ImageState::Failed,
                ImageState::Ok,
                ImageState::Ok
            ]
        );
        assert_eq!(
            db.cached_image_urls().unwrap(),
            ["https://img.example/gleich.jpg"]
        );
    }

    #[test]
    fn icons_der_quellen() {
        let mut db = seeded();
        let now = 1_800_000_000;
        db.insert_articles(1, &[item("a", Some(now))], now).unwrap();
        let jobs = db.icon_jobs(now, 86_400).unwrap();
        assert_eq!(jobs.len(), 3);
        // Mit Artikel: die Seite des Artikels, sonst der Feed.
        assert_eq!(jobs[0].sites[0], "https://example.com");
        assert_eq!(jobs[1].sites, ["https://zwei.example"]);
        db.set_icon(
            1,
            Some("https://example.com/favicon.ico"),
            ImageState::Ok,
            now,
        )
        .unwrap();
        db.set_icon(2, None, ImageState::None, now).unwrap();
        let jobs = db.icon_jobs(now, 86_400).unwrap();
        assert_eq!(jobs.len(), 1, "nur Quelle 3 ist noch offen");
        // Ein Tag später: der Fehlschlag wird wiederholt, das Icon nicht.
        let later = db.icon_jobs(now + 86_401, 86_400).unwrap();
        assert_eq!(
            later.iter().map(|j| j.source_id).collect::<Vec<_>>(),
            [2, 3]
        );
        let s = db.sources().unwrap();
        assert_eq!(s[0].icon_state, ImageState::Ok);
        assert_eq!(
            s[0].icon_url.as_deref(),
            Some("https://example.com/favicon.ico")
        );
        assert_eq!(
            db.cached_image_urls().unwrap(),
            ["https://example.com/favicon.ico"]
        );
    }

    #[test]
    fn migration_von_schema_6_prio_und_erkennung() {
        // Eine Datenbank, wie Brisa 0.5.0 bis 0.9.x sie schreibt.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..6] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 6).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url, last_success)
                 VALUES (1, 1, 'Q', 'https://q.example/feed', 100);
                 INSERT INTO articles (source_id, guid, title, content, published, fetched)
                 VALUES (1, 'g1', 'Exchange zero-day exploited in attacks', '', 100, 100),
                        (1, 'g2', 'Weekly roundup', 'Nothing special.', 90, 90);",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let sources = db.sources().unwrap();
        assert_eq!(sources[0].priority, Priority::Normal, "fehlt = normal");
        db.set_priority(1, Priority::High).unwrap();
        assert_eq!(db.sources().unwrap()[0].priority, Priority::High);
        let rows = db.articles(Filter::All, 10).unwrap();
        assert!(rows[0].exploited, "Stichwort nach der Migration erkannt");
        assert!(!rows[1].exploited);
        assert!(rows.iter().all(|r| !r.revised && r.gist.is_none()));
        assert_eq!(rows[0].priority, Priority::High);
        assert_eq!(rows[1].teaser, "Nothing special.");
    }

    #[test]
    fn ueberarbeitung_und_ausgenutzt_beim_speichern() {
        let mut db = seeded();
        let source = db.sources().unwrap()[0].id;
        let mut revised = item("r", Some(1_000));
        revised.revised = true;
        let mut hot = item("h", Some(1_000));
        hot.title = "Fortinet flaw under active exploitation".into();
        db.insert_articles(source, &[revised, hot, item("n", Some(1_000))], 2_000)
            .unwrap();
        let rows = db.articles(Filter::All, 10).unwrap();
        let by = |guid: &str| {
            let title = if guid == "h" {
                "Fortinet flaw under active exploitation".to_string()
            } else {
                format!("Titel {guid}")
            };
            rows.iter()
                .find(|r| r.original_title == title)
                .unwrap()
                .clone()
        };
        assert!(by("r").revised && !by("r").exploited);
        assert!(by("h").exploited && !by("h").revised);
        assert!(!by("n").revised && !by("n").exploited);
        // Die KI kann „ausgenutzt“ dazugeben, nie wegnehmen.
        let id = by("h").id;
        let mut o = crate::ai::check::Overview {
            id,
            category: None,
            significance: None,
            title: "T".into(),
            short: None,
            grade: Grade::Security(Rating::Info),
            reason: "r".into(),
            topic: Topic::Vulnerability,
            gist: Some("Ein Satz.".into()),
            exploited: false,
        };
        db.save_overview(&o, false, 3_000).unwrap();
        let article = db.article(id).unwrap().unwrap();
        assert!(article.exploited);
        assert_eq!(article.gist.as_deref(), Some("Ein Satz."));
        o.id = by("n").id;
        o.exploited = true;
        db.save_overview(&o, false, 3_000).unwrap();
        assert!(db.article(o.id).unwrap().unwrap().exploited);
    }

    #[test]
    fn migration_von_schema_5_mit_suche() {
        // Eine Datenbank, wie Brisa 0.3.5 bis 0.4.x sie schreibt.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..5] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 5).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url, last_success)
                 VALUES (1, 1, 'Q', 'https://q.example/feed', 100);
                 INSERT INTO articles (source_id, guid, title, content, published, fetched,
                                       title_de, reading_de, overview_state, ai_style)
                 VALUES (1, 'g1', 'Exchange zero-day exploited', 'Microsoft warns admins.',
                         100, 100, 'Exchange-Lücke wird ausgenutzt',
                         'Die Sicherheitslücke betrifft Server.', 'done', 'security'),
                        (1, 'g2', 'Weekly roundup', 'Nothing special.', 90, 90,
                         NULL, NULL, 'pending', NULL);",
            )
            .unwrap();
        }
        let mut db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(db.sources().unwrap()[0].interval_min, None);
        // Bestehende Artikel sind gleich durchsuchbar (Index neu gebaut).
        let hits = |db: &Db, q: &str| -> Vec<String> {
            db.search(Filter::All, q, 100)
                .unwrap()
                .into_iter()
                .map(|r| r.original_title)
                .collect()
        };
        assert_eq!(hits(&db, "exchange"), ["Exchange zero-day exploited"]);
        assert_eq!(
            hits(&db, "lucke"),
            ["Exchange zero-day exploited"],
            "ohne Umlaut, deutscher Titel"
        );
        assert_eq!(
            hits(&db, "Sicherheitsl"),
            ["Exchange zero-day exploited"],
            "Lesefassung, Wortanfang"
        );
        assert_eq!(
            hits(&db, "admins microsoft"),
            ["Exchange zero-day exploited"],
            "Text, alle Wörter"
        );
        assert!(hits(&db, "exchange roundup").is_empty());
        assert_eq!(hits(&db, "").len(), 2, "leer = alle");
        assert_eq!(
            hits(&db, "  \"OR\" * -").len(),
            0,
            "FTS-Syntax ist nur Text"
        );
        // Neue, geänderte und gelöschte Artikel folgen dem Index.
        db.insert_articles(1, &[item("neu", Some(200))], 300)
            .unwrap();
        assert_eq!(hits(&db, "Titel neu"), ["Titel neu"]);
        let id = db.search(Filter::All, "neu", 10).unwrap()[0].id;
        db.save_reading(
            id,
            &Reading {
                assessment: "Kurz.".into(),
                glossary: Vec::new(),
                reading: Some("Fortinet patcht FortiOS.".into()),
                technical: None,
            },
            300,
        )
        .unwrap();
        assert_eq!(hits(&db, "fortios"), ["Titel neu"]);
        db.delete_older_than(95).unwrap();
        assert_eq!(hits(&db, "roundup").len(), 0);
        assert_eq!(hits(&db, "exchange").len(), 1);
        // Filter und Suche zusammen.
        assert_eq!(
            db.search(Filter::Source(1), "exchange", 10).unwrap().len(),
            1
        );
        assert_eq!(
            db.search(Filter::Category(99), "exchange", 10)
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn fts_anfrage() {
        assert_eq!(fts_query(""), None);
        assert_eq!(fts_query(" - * "), None);
        assert_eq!(
            fts_query("Exchange-Server 2019"),
            Some("\"Exchange\"* \"Server\"* \"2019\"*".into())
        );
        assert_eq!(fts_query("\"OR\" NEAR"), Some("\"OR\"* \"NEAR\"*".into()));
    }

    #[test]
    fn kategorien_verwalten() {
        let mut db = seeded();
        let now = 1_800_000_000;
        db.insert_articles(1, &[item("a", Some(now))], now).unwrap();
        // Hinzufügen: am Ende, leer und doppelt geht nicht.
        let h = db.add_category("  Hersteller  ").unwrap();
        assert!(
            db.add_category("hersteller")
                .unwrap_err()
                .contains("gibt es schon")
        );
        assert!(db.add_category("   ").is_err());
        let names = |db: &Db| -> Vec<String> {
            db.categories()
                .unwrap()
                .into_iter()
                .map(|c| c.name)
                .collect()
        };
        assert_eq!(names(&db), ["Security", "KI", "Hersteller"]);
        // Ordnen.
        assert!(db.move_category(h, true).unwrap());
        assert_eq!(names(&db), ["Security", "Hersteller", "KI"]);
        assert!(
            db.move_category(1, true).is_ok_and(|moved| !moved),
            "schon oben"
        );
        assert!(
            db.move_category(2, false).is_ok_and(|moved| !moved),
            "schon unten"
        );
        // Umbenennen: Thema der Artikel ohne KI folgt dem Namen.
        let first = db.articles(Filter::All, 10).unwrap()[0].clone();
        assert_eq!(first.topic, Topic::Security);
        assert_eq!(db.rename_category(1, "Allgemein").unwrap(), "Security");
        assert_eq!(db.articles(Filter::All, 10).unwrap()[0].topic, Topic::News);
        assert!(
            db.rename_category(1, "KI")
                .unwrap_err()
                .contains("gibt es schon")
        );
        assert!(
            db.rename_category(1, "allgemein").is_ok(),
            "eigener Name, andere Schreibweise"
        );
        assert_eq!(db.category_by_name("ALLGEMEIN").unwrap(), Some(1));
        // Löschen: Quellen und Artikel gehen mit.
        assert_eq!(db.category_article_count(1).unwrap(), 1);
        assert_eq!(db.delete_category(1).unwrap().as_deref(), Some("allgemein"));
        assert_eq!(names(&db), ["Hersteller", "KI"]);
        assert_eq!(db.sources().unwrap().len(), 1);
        assert!(db.articles(Filter::All, 10).unwrap().is_empty());
        assert!(db.search(Filter::All, "Titel", 10).unwrap().is_empty());
    }

    #[test]
    fn quellen_verwalten() {
        let mut db = seeded();
        let now = 1_800_000_000;
        let ki = 2;
        let id = db
            .add_source(ki, " Neue  Quelle ", "https://neu.example/feed")
            .unwrap();
        assert!(
            db.add_source(ki, "Doppelt", "https://neu.example/feed")
                .unwrap_err()
                .contains("gibt es schon")
        );
        assert!(db.add_source(ki, "Böse", "javascript:alert(1)").is_err());
        assert!(db.add_source(99, "Ohne", "https://ohne.example/").is_err());
        let source = db
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .unwrap();
        assert_eq!(source.title, "Neue Quelle");
        assert_eq!(source.category_id, ki);
        assert_eq!(
            db.source_by_url("https://neu.example/feed").unwrap(),
            Some(id)
        );
        // Umbenennen, Intervall.
        db.rename_source(id, "Anders").unwrap();
        assert!(db.rename_source(id, "").is_err());
        db.set_source_interval(id, Some(5)).unwrap();
        let s = db
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .unwrap();
        assert_eq!((s.title.as_str(), s.interval_min), ("Anders", Some(5)));
        // Verschieben: Thema neu (Security), KI-Ergebnis bleibt.
        db.insert_articles(id, &[item("x", Some(now)), item("y", Some(now - 1))], now)
            .unwrap();
        let rows = db.articles(Filter::Source(id), 10).unwrap();
        assert!(rows.iter().all(|r| r.topic == Topic::Ai));
        db.set_overview_state(rows[1].id, JobState::Done, now)
            .unwrap();
        db.move_source(id, 1).unwrap();
        let rows = db.articles(Filter::Source(id), 10).unwrap();
        assert_eq!(rows[0].category, "Security");
        assert_eq!(rows[0].topic, Topic::Security);
        assert_eq!(rows[1].topic, Topic::Ai, "mit KI-Ergebnis: bleibt");
        // Pro Woche: nur die letzten sieben Tage.
        db.insert_articles(id, &[item("alt", Some(now - 8 * 86_400))], now)
            .unwrap();
        assert_eq!(db.articles_per_week(now).unwrap().get(&id), Some(&2));
        assert_eq!(
            db.articles_per_week(now - 30 * 86_400).unwrap().get(&id),
            None
        );
        // Löschen: Artikel gehen mit.
        assert_eq!(db.source_article_count(id).unwrap(), 3);
        assert!(db.delete_source(id).unwrap());
        assert!(!db.delete_source(id).unwrap());
        assert_eq!(db.sources().unwrap().len(), 3);
        assert!(db.articles(Filter::All, 10).unwrap().is_empty());
    }

    #[test]
    fn erster_abruf_und_alte_eintraege() {
        let mut db = seeded();
        let now = 1_800_000_000;
        let day = 86_400;
        let rules = InsertRules {
            read_before_on_first: now - 3 * day,
            skip_before: Some(now - 60 * day),
        };
        let items = [
            item("heute", Some(now - 60)),
            item("woche", Some(now - 7 * day)),
            item("uralt", Some(now - 90 * day)),
        ];
        assert_eq!(db.insert_articles_with(1, &items, now, rules).unwrap(), 2);
        let read: Vec<(String, bool)> = db
            .articles(Filter::All, 10)
            .unwrap()
            .into_iter()
            .map(|r| (r.title, r.read))
            .collect();
        assert_eq!(
            read,
            [("Titel heute".into(), false), ("Titel woche".into(), true)]
        );
        // Nach dem ersten erfolgreichen Abruf: alles Neue ungelesen.
        db.record_fetch(1, now, Ok(())).unwrap();
        db.insert_articles_with(1, &[item("spaet", Some(now - 5 * day))], now, rules)
            .unwrap();
        let late = db.search(Filter::All, "spaet", 10).unwrap();
        assert!(!late[0].read);
        assert_eq!(clean_name("  a   b "), Ok("a b".to_string()));
        assert_eq!(clean_name(&"x".repeat(100)).unwrap().chars().count(), 80);
    }

    #[test]
    fn datum_nachtragen_wenn_es_erst_spaeter_lesbar_ist() {
        let mut db = seeded();
        let now = 1_800_000_000;
        let day = 86_400;
        let rules = InsertRules {
            read_before_on_first: now - 3 * day,
            skip_before: Some(now - 60 * day),
        };
        // Vor 0.5.1: Datum unlesbar → Abrufzeit, ungelesen.
        db.insert_articles_with(1, &[item("alt", None), item("neu", None)], now, rules)
            .unwrap();
        db.record_fetch(1, now, Ok(())).unwrap();
        // Später lesbar: echtes Datum, alt = gelesen, neu bleibt ungelesen.
        let later = now + 900;
        let items = [
            item("alt", Some(now - 30 * day)),
            item("neu", Some(now - 3600)),
        ];
        assert_eq!(db.insert_articles_with(1, &items, later, rules).unwrap(), 0);
        let rows: Vec<(String, i64, bool)> = db
            .articles(Filter::All, 10)
            .unwrap()
            .into_iter()
            .map(|r| (r.title, r.published, r.read))
            .collect();
        assert_eq!(
            rows,
            [
                ("Titel neu".into(), now - 3600, false),
                ("Titel alt".into(), now - 30 * day, true),
            ]
        );
        // Ein echtes Datum wird nie überschrieben.
        db.insert_articles_with(1, &[item("neu", Some(now - 7200))], later, rules)
            .unwrap();
        let neu = db.search(Filter::All, "neu", 10).unwrap();
        assert_eq!(neu[0].published, now - 3600);
    }

    #[test]
    fn opml_import_ueberspringt_bekannte() {
        let db = seeded();
        let folders = vec![
            crate::opml::Folder {
                name: "security".into(),
                feeds: vec![
                    crate::opml::Feed {
                        title: "Eins".into(),
                        url: "https://eins.example/feed".into(),
                    },
                    crate::opml::Feed {
                        title: "Vier".into(),
                        url: "https://vier.example/feed".into(),
                    },
                ],
            },
            crate::opml::Folder {
                name: "Hersteller".into(),
                feeds: vec![crate::opml::Feed {
                    title: "Cisco".into(),
                    url: "https://cisco.example/rss".into(),
                }],
            },
            crate::opml::Folder {
                name: "Nur Bekannte".into(),
                feeds: vec![crate::opml::Feed {
                    title: "Drei".into(),
                    url: "https://drei.example/feed".into(),
                }],
            },
        ];
        assert_eq!(db.import(&folders).unwrap(), (2, 2));
        let names: Vec<String> = db
            .categories()
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            ["Security", "KI", "Hersteller"],
            "keine leere Kategorie"
        );
        let vier = db
            .source_by_url("https://vier.example/feed")
            .unwrap()
            .unwrap();
        let s = db.sources().unwrap();
        assert_eq!(s.iter().find(|x| x.id == vier).unwrap().category_id, 1);
        assert_eq!(db.import(&folders).unwrap(), (0, 4));
        // Export: dieselben Ordner und Feeds.
        let out = crate::opml::from_db(&db).unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].feeds.len(), 3);
        let back = crate::opml::parse(&crate::opml::write(&out)).unwrap();
        assert_eq!(back, out);
    }

    #[test]
    fn kurztitel_oder_gekuerzter_titel() {
        let mut row = ArticleRow {
            colors: Default::default(),
            id: 1,
            source_id: 1,
            category_id: 1,
            category: "KI".into(),
            source_title: "Q".into(),
            title: "OpenAI stellt heute in San Francisco das neue Modell GPT-6.3 Astra vor".into(),
            original_title: String::new(),
            title_de: None,
            ai_rating: None,
            rating: None,
            published: 0,
            read: false,
            image_url: None,
            image_state: ImageState::None,
            topic: Topic::Ai,
            important: false,
            marks: Vec::new(),
            rated: false,
            priority: Priority::Normal,
            revised: false,
            exploited: false,
            gist: None,
            short: None,
            reason: None,
            significance: None,
            teaser: String::new(),
        };
        assert_eq!(
            row.short_title(),
            "OpenAI stellt heute in San Francisco das neue …"
        );
        row.short = Some("OpenAI zeigt GPT-6.3 Astra".into());
        assert_eq!(row.short_title(), "OpenAI zeigt GPT-6.3 Astra");
        row.short = Some("  ".into());
        row.title = "Kurz: genug".into();
        assert_eq!(row.short_title(), "Kurz: genug");
    }

    /// Stage 20: schema 9 adds the AI's category and the significance;
    /// earlier migrations stay as they shipped.
    /// FNV-1a: enough to notice a changed migration.
    fn fingerprint(text: &str) -> u64 {
        text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    #[test]
    fn fruehere_migrationen_bleiben_unveraendert() {
        // A released migration never changes: a new one comes after it.
        // A new migration adds its fingerprint here once it is released.
        const RELEASED: [u64; 15] = [
            16176507784696197353,
            15466400601987492756,
            12310567924832596066,
            9988360850178872942,
            10419941603628755750,
            7201566498479659679,
            5060296686404256183,
            12839139846701173435,
            18017732352311363489,
            8886299872732649182,
            286105554082378060,
            2911844923005620413,
            7966466543509682400,
            12811930094265166641,
            7073785887947499763,
        ];
        let now: Vec<u64> = MIGRATIONS[..RELEASED.len()]
            .iter()
            .map(|m| fingerprint(m))
            .collect();
        assert_eq!(now, RELEASED, "eine frühere Migration wurde geändert");
    }

    #[test]
    fn migration_von_schema_14_gemerkte_werden_rot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..14] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 14).unwrap();
            conn.execute_batch(
                "INSERT INTO gh_repos (name) VALUES ('obra/superpowers'), ('zed-industries/zed');
                 INSERT INTO gh_saved (name, added) VALUES ('obra/superpowers', 500),
                                                           ('zed-industries/zed', 700);",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        use crate::marks::{Color, Colored};
        assert_eq!(db.color_counts().unwrap(), [2, 0, 0, 0, 0]);
        let wall = db.colored(Color::Red).unwrap();
        assert!(
            matches!(&wall[0], Colored::Repo(r) if r.name == "zed-industries/zed"),
            "Zeit des Merkens bleibt"
        );
        assert_eq!(db.last_color().unwrap(), Color::Red);
    }

    #[test]
    fn migration_von_schema_13_status_und_ticker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..13] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 13).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url)
                 VALUES (1, 1, 'Q', 'https://q.example/feed');",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let q = &db.sources().unwrap()[0];
        assert!(!q.ticker, "bestehende Quellen sind kein Ticker");
        db.set_source_ticker(q.id, true).unwrap();
        assert!(db.sources().unwrap()[0].ticker);
        assert!(db.status_services().unwrap().is_empty());
        assert!(db.ticker(10).unwrap().is_empty());
    }

    #[test]
    fn migration_von_schema_8() {
        assert_eq!(
            MIGRATIONS[7],
            "ALTER TABLE articles ADD COLUMN short_de TEXT;"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..8] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 8).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url)
                 VALUES (1, 1, 'Q', 'https://q.example/feed');
                 INSERT INTO articles (source_id, guid, title, content, published, fetched,
                                       overview_state, rating, ai_style, short_de)
                 VALUES (1, 'g1', 'Alt', '', 100, 100, 'done', 'info', 'security', 'Kurz');",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let rows = db.articles(Filter::All, 10).unwrap();
        // Alte Artikel: keine Kategorie der KI → die der Quelle, keine
        // Bedeutung; nichts wird neu eingestuft.
        assert_eq!(rows[0].category, "Security");
        assert_eq!(rows[0].category_id, 1);
        assert_eq!(rows[0].significance, None);
        assert!(rows[0].rated);
        assert_eq!(db.ai_rows(0).unwrap()[0].overview, JobState::Done);
    }

    #[test]
    fn quellen_nur_mit_titeln() {
        let mut db = seeded();
        let now = 1_800_000_000;
        let entry = |n: usize, content: &str| NewArticle {
            guid: format!("g{n}"),
            link: None,
            title: format!("Galerie {n}"),
            content: content.into(),
            published: Some(now - n as i64),
            image: None,
            revised: false,
        };
        let gallery: Vec<_> = (0..4)
            .map(|n| entry(n, "(<a href=\"https://x.example/1\">Weiter lesen</a>)"))
            .collect();
        let news: Vec<_> = (10..14)
            .map(|n| entry(n, "Ein ganzer Satz mit Inhalt, wie ihn ein Feed liefert."))
            .collect();
        db.insert_articles(1, &gallery, now).unwrap();
        db.insert_articles(2, &news, now).unwrap();
        let thin = db.title_only_sources().unwrap();
        assert!(thin.contains(&1));
        assert!(!thin.contains(&2));
    }

    /// 0.17.1: schema 10 counts the reading-help tries; one that failed
    /// in the last 7 days gets its second try, an older one stays failed
    /// (the reader offers „Nochmal versuchen“).
    #[test]
    fn migration_von_schema_9() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brisa.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..9] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 9).unwrap();
            conn.execute_batch(
                "INSERT INTO categories (id, name) VALUES (1, 'Security');
                 INSERT INTO sources (id, category_id, title, url)
                 VALUES (1, 1, 'Q', 'https://q.example/feed');
                 INSERT INTO articles (source_id, guid, title, content, published, fetched,
                                       overview_state, summary_state, rating, ai_style)
                 VALUES (1, 'g1', 'Alt', '', 100, 100, 'done', 'failed', 'critical', 'security');",
            )
            .unwrap();
            let fresh = crate::now() - 3600;
            conn.execute(
                "INSERT INTO articles (source_id, guid, title, content, published, fetched,
                                       overview_state, summary_state, rating, ai_style)
                 VALUES (1, 'g2', 'Neu', '', ?1, ?1, 'done', 'failed', 'critical', 'security')",
                [fresh],
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let state = |title: &str| {
            let rows = db.ai_rows(0).unwrap();
            let row = rows.iter().find(|r| r.title == title).unwrap();
            (row.id, row.summary)
        };
        assert_eq!(state("Neu").1, JobState::Pending, "zweiter Versuch");
        // Its next unusable answer is the last one.
        assert_eq!(
            db.missed_reading(state("Neu").0, 1).unwrap(),
            JobState::Failed
        );
        let (old, summary) = state("Alt");
        assert_eq!(summary, JobState::Failed);
        db.retry_reading(old).unwrap();
        assert_eq!(state("Alt").1, JobState::Pending);
    }

    /// Stage 20: the AI's category counts everywhere (list, filter,
    /// counters, reader, AI work); a rename keeps it, an unknown or deleted
    /// one falls back to the source's.
    #[test]
    fn kategorie_der_ki_mit_rueckfall() {
        let mut db = seeded();
        let now = 1_800_000_000;
        db.insert_articles(1, &[item("start11", Some(now))], now)
            .unwrap();
        let id = db.articles(Filter::All, 10).unwrap()[0].id;
        let ki = db.category_by_name("KI").unwrap().unwrap();
        let security = db.category_by_name("Security").unwrap().unwrap();
        let o = |category: Option<&str>| Overview {
            id,
            category: category.map(String::from),
            significance: Some(2),
            title: "Start11 Download".into(),
            short: None,
            grade: Grade::News {
                important: false,
                marks: Vec::new(),
            },
            reason: "Ein Werkzeug.".into(),
            topic: Topic::News,
            gist: None,
            exploited: false,
        };
        db.save_overview(&o(Some("KI")), false, now).unwrap();
        let row = &db.articles(Filter::All, 10).unwrap()[0];
        assert_eq!((row.category.as_str(), row.category_id), ("KI", ki));
        assert_eq!(row.significance, Some(2));
        assert_eq!(row.source_title, "Eins", "Herkunft bleibt");
        assert_eq!(db.articles(Filter::Category(ki), 10).unwrap().len(), 1);
        assert!(
            db.articles(Filter::Category(security), 10)
                .unwrap()
                .is_empty()
        );
        let unread = |db: &Db, name: &str| {
            db.categories()
                .unwrap()
                .into_iter()
                .find(|c| c.name == name)
                .map(|c| c.unread)
        };
        assert_eq!(unread(&db, "KI"), Some(1));
        assert_eq!(unread(&db, "Security"), Some(0));
        let a = db.article(id).unwrap().unwrap();
        assert_eq!(a.category_name, "KI");
        assert_eq!(a.source_category, "Security");
        let ai = db.ai_article(id).unwrap().unwrap();
        assert_eq!(
            (ai.category.as_str(), ai.source_category.as_str()),
            ("KI", "Security")
        );
        assert_eq!(db.unread_marks().unwrap()[0].category, "KI");
        assert_eq!(
            db.search(Filter::Category(ki), "start11", 10)
                .unwrap()
                .len(),
            1
        );
        // Umbenennen: der Artikel bleibt drin.
        db.rename_category(ki, "Software").unwrap();
        assert_eq!(
            db.articles(Filter::All, 10).unwrap()[0].category,
            "Software"
        );
        // Unbekannte Kategorie: die der Quelle.
        db.save_overview(&o(Some("Gibt es nicht")), false, now)
            .unwrap();
        assert_eq!(
            db.articles(Filter::All, 10).unwrap()[0].category,
            "Security"
        );
        db.save_overview(&o(None), false, now).unwrap();
        assert_eq!(
            db.articles(Filter::All, 10).unwrap()[0].category,
            "Security"
        );
        // Gelöscht: zurück zur Quelle, auch nicht in eine neue Kategorie mit
        // derselben Nummer.
        db.save_overview(&o(Some("Software")), false, now).unwrap();
        assert_eq!(db.delete_category(ki).unwrap().as_deref(), Some("Software"));
        let row = &db.articles(Filter::All, 10).unwrap()[0];
        assert_eq!(
            (row.category.as_str(), row.category_id),
            ("Security", security)
        );
        let again = db.add_category("Neu").unwrap();
        assert!(db.articles(Filter::Category(again), 10).unwrap().is_empty());
    }
}
