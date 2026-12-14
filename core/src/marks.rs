//! Colors (stage 28): five fixed colors, like the tags of a file manager,
//! for articles and GitHub projects. They are the user's alone: „Betrifft
//! dich“ of the AI stays apart.
//!
//! An item may carry several colors. A color may get a name (synced);
//! without one it is called like the color. What carries a color stays
//! until the user takes it away: a colored article never leaves the
//! database (and so its picture stays in the cache), a colored project
//! stays anyway.
//!
//! In the database a removed color stays as a row with `state = 0`: its
//! time decides against other devices (see `crate::sync::colors`; the
//! newer change wins, the same time: colored).

use rusqlite::{OptionalExtension as _, params};

use crate::db::{ArticleRow, Db};
use crate::github::store::Repo;

type Result<T> = rusqlite::Result<T>;

/// One of the five colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Color {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
}

impl Color {
    pub const ALL: [Color; 5] = [
        Color::Red,
        Color::Orange,
        Color::Yellow,
        Color::Green,
        Color::Blue,
    ];

    /// 1–5: its key (`1` … `5`) and its number in the database.
    pub fn number(self) -> u8 {
        self as u8 + 1
    }

    pub fn from_number(n: i64) -> Option<Color> {
        usize::try_from(n - 1)
            .ok()
            .and_then(|i| Self::ALL.get(i))
            .copied()
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }

    /// Its name without one of the user's: „Rot“, „Orange“ …
    pub fn default_name(self) -> String {
        match self {
            Color::Red => crate::t!("colors.red"),
            Color::Orange => crate::t!("colors.orange"),
            Color::Yellow => crate::t!("colors.yellow"),
            Color::Green => crate::t!("colors.green"),
            Color::Blue => crate::t!("colors.blue"),
        }
        .to_string()
    }
}

/// The colors of one item (a set).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Colors(u8);

impl Colors {
    /// From the database's bits (`1 << (number - 1)`).
    pub fn from_bits(bits: i64) -> Colors {
        Colors((bits & 0x1f) as u8)
    }

    pub fn contains(self, color: Color) -> bool {
        self.0 & color.bit() != 0
    }

    pub fn with(self, color: Color, on: bool) -> Colors {
        if on {
            Colors(self.0 | color.bit())
        } else {
            Colors(self.0 & !color.bit())
        }
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// In their order (red first).
    pub fn iter(self) -> impl Iterator<Item = Color> {
        Color::ALL.into_iter().filter(move |c| self.contains(*c))
    }
}

impl FromIterator<Color> for Colors {
    fn from_iter<T: IntoIterator<Item = Color>>(iter: T) -> Self {
        iter.into_iter()
            .fold(Colors::default(), |set, c| set.with(c, true))
    }
}

/// What a color is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Article,
    Repo,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Article => "article",
            Kind::Repo => "repo",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        match key {
            "article" => Some(Kind::Article),
            "repo" => Some(Kind::Repo),
            _ => None,
        }
    }
}

/// An item as the interface knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An article here (its id).
    Article(i64),
    /// A GitHub project, `owner/name`.
    Repo(String),
}

/// The names the user gave the colors; empty: the color's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names([String; 5]);

/// Longest name of a color.
pub const MAX_NAME: usize = 40;

impl Names {
    /// The name to show.
    pub fn label(&self, color: Color) -> String {
        let own = &self.0[color as usize];
        if own.is_empty() {
            color.default_name()
        } else {
            own.clone()
        }
    }

    /// The user's own name, empty if none.
    pub fn own(&self, color: Color) -> &str {
        &self.0[color as usize]
    }
}

/// A name as it may be stored: one line, no tabs, at most [`MAX_NAME`]
/// characters.
pub fn clean_name(name: &str) -> String {
    let one: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    one.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_NAME)
        .collect()
}

/// Something with a color, as the color wall shows it.
#[derive(Debug, Clone)]
pub enum Colored {
    Article(Box<ArticleRow>),
    Repo(Box<Repo>),
}

/// One row of `marks`, for the sync folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkRow {
    pub kind: Kind,
    pub key: String,
    pub color: Color,
    pub at: i64,
    pub on: bool,
}

/// The bits of the colors an article has, as an SQL expression (`a` =
/// the article).
pub const ARTICLE_COLORS: &str = "(SELECT COALESCE(SUM(1 << (m.color - 1)), 0) FROM marks m
     WHERE m.article_id = a.id AND m.state = 1)";

/// The bits of the colors a project has (`r` = the project).
pub const REPO_COLORS: &str = "(SELECT COALESCE(SUM(1 << (m.color - 1)), 0) FROM marks m
     WHERE m.kind = 'repo' AND m.key = r.name AND m.state = 1)";

/// The projects with a color, as a table `(name)`.
pub const COLORED_REPOS: &str =
    "(SELECT DISTINCT key AS name FROM marks WHERE kind = 'repo' AND state = 1)";

/// How a newer change replaces an older one (`excluded` = the new row):
/// newer wins, the same time: colored.
const NEWER: &str =
    "excluded.at > marks.at OR (excluded.at = marks.at AND excluded.state > marks.state)";

impl Db {
    /// The key of an item on every device, and its article here.
    fn item_key(&self, item: &Item) -> Result<Option<(Kind, String, Option<i64>)>> {
        match item {
            Item::Repo(name) => {
                // The name as GitHub writes it, if the project is known.
                let known: Option<String> = self
                    .conn()
                    .query_row(
                        "SELECT name FROM gh_repos WHERE name = ?1 COLLATE NOCASE",
                        [name],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok(Some((
                    Kind::Repo,
                    known.unwrap_or_else(|| name.clone()),
                    None,
                )))
            }
            Item::Article(id) => Ok(
                crate::sync::logs::key_of(self, *id)?.map(|key| (Kind::Article, key, Some(*id)))
            ),
        }
    }

    /// The colors of an item.
    pub fn colors_of(&self, item: &Item) -> Result<Colors> {
        let bits: i64 = match item {
            Item::Article(id) => self.conn().query_row(
                "SELECT COALESCE(SUM(1 << (color - 1)), 0) FROM marks
                 WHERE article_id = ?1 AND state = 1",
                [id],
                |r| r.get(0),
            )?,
            Item::Repo(name) => self.conn().query_row(
                "SELECT COALESCE(SUM(1 << (color - 1)), 0) FROM marks
                 WHERE kind = 'repo' AND key = ?1 COLLATE NOCASE AND state = 1",
                [name],
                |r| r.get(0),
            )?,
        };
        Ok(Colors::from_bits(bits))
    }

    /// Puts a color on an item or takes it away. A project not known yet
    /// gets its row (its page comes with the next round).
    pub fn set_color(&mut self, item: &Item, color: Color, on: bool, now: i64) -> Result<()> {
        let Some((kind, key, article)) = self.item_key(item)? else {
            return Ok(());
        };
        if kind == Kind::Repo && on {
            self.gh_ensure_repo(&key)?;
        }
        self.conn().execute(
            "INSERT INTO marks (kind, key, color, at, state, article_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(kind, key, color) DO UPDATE SET
                 at = MAX(excluded.at, marks.at + 1), state = excluded.state,
                 article_id = COALESCE(excluded.article_id, marks.article_id)",
            params![kind.key(), key, color.number(), now, on, article],
        )?;
        Ok(())
    }

    /// Switches a color of an item; returns whether it has it now.
    pub fn toggle_color(&mut self, item: &Item, color: Color, now: i64) -> Result<bool> {
        let on = !self.colors_of(item)?.contains(color);
        self.set_color(item, color, on, now)?;
        Ok(on)
    }

    /// How many items carry each color (only what can be shown here).
    pub fn color_counts(&self) -> Result<[usize; 5]> {
        let mut stmt = self.conn().prepare(
            "SELECT m.color, COUNT(*) FROM marks m
             LEFT JOIN articles a ON a.id = m.article_id
             WHERE m.state = 1 AND (m.kind = 'repo' OR a.twin_of IS NULL AND a.id IS NOT NULL)
             GROUP BY m.color",
        )?;
        let mut counts = [0; 5];
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (color, n) = row?;
            if let Some(c) = Color::from_number(color) {
                counts[c as usize] = n.max(0) as usize;
            }
        }
        Ok(counts)
    }

    /// Everything with `color`, the newest coloring first.
    pub fn colored(&self, color: Color) -> Result<Vec<Colored>> {
        let mut out: Vec<(i64, Colored)> = Vec::new();
        let ids: Vec<(i64, i64)> = {
            let mut stmt = self.conn().prepare(
                "SELECT article_id, at FROM marks
                 WHERE kind = 'article' AND color = ?1 AND state = 1 AND article_id IS NOT NULL",
            )?;
            stmt.query_map([color.number()], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_>>()?
        };
        let rows = self.article_rows(&ids.iter().map(|(id, _)| *id).collect::<Vec<_>>())?;
        for row in rows {
            let at = ids
                .iter()
                .find(|(id, _)| *id == row.id)
                .map_or(0, |(_, at)| *at);
            out.push((at, Colored::Article(Box::new(row))));
        }
        for (repo, at) in self.gh_colored(color)? {
            out.push((at, Colored::Repo(Box::new(repo))));
        }
        out.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Ok(out.into_iter().map(|(_, c)| c).collect())
    }

    /// The names of the colors.
    pub fn color_names(&self) -> Result<Names> {
        let mut names = Names::default();
        let mut stmt = self.conn().prepare("SELECT color, name FROM mark_names")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (color, name) = row?;
            if let Some(c) = Color::from_number(color) {
                names.0[c as usize] = clean_name(&name);
            }
        }
        Ok(names)
    }

    /// Names a color; empty: back to the color's own name.
    pub fn set_color_name(&mut self, color: Color, name: &str, now: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO mark_names (color, name, at) VALUES (?1, ?2, ?3)
             ON CONFLICT(color) DO UPDATE SET name = excluded.name,
                 at = MAX(excluded.at, mark_names.at + 1)",
            params![color.number(), clean_name(name), now],
        )?;
        Ok(())
    }

    /// The color `b` puts on (this device's last one; red at first).
    pub fn last_color(&self) -> Result<Color> {
        let value: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM local_state WHERE name = 'last_color'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value
            .and_then(|v| v.parse().ok())
            .and_then(Color::from_number)
            .unwrap_or(Color::Red))
    }

    pub fn set_last_color(&mut self, color: Color) -> Result<()> {
        self.conn().execute(
            "INSERT INTO local_state (name, value) VALUES ('last_color', ?1)
             ON CONFLICT(name) DO UPDATE SET value = excluded.value",
            [color.number().to_string()],
        )?;
        Ok(())
    }

    // ---- For the sync folder ------------------------------------------------------

    /// Every row of `marks`, removed ones too.
    pub(crate) fn mark_rows(&self) -> Result<Vec<MarkRow>> {
        let mut stmt = self
            .conn()
            .prepare("SELECT kind, key, color, at, state FROM marks")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, bool>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (kind, key, color, at, on) = row?;
            if let (Some(kind), Some(color)) = (Kind::from_key(&kind), Color::from_number(color)) {
                out.push(MarkRow {
                    kind,
                    key,
                    color,
                    at,
                    on,
                });
            }
        }
        Ok(out)
    }

    /// A change from another device, if it is newer than what is here.
    /// Returns whether it changed something.
    pub(crate) fn apply_mark(&self, row: &MarkRow) -> Result<bool> {
        if row.kind == Kind::Repo && row.on {
            // Its page comes with the next round.
            self.conn().execute(
                "INSERT OR IGNORE INTO gh_repos (name) VALUES (?1)",
                [&row.key],
            )?;
        }
        let changed = self.conn().execute(
            &format!(
                "INSERT INTO marks (kind, key, color, at, state) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(kind, key, color) DO UPDATE SET at = excluded.at,
                     state = excluded.state
                 WHERE {NEWER}"
            ),
            params![row.kind.key(), row.key, row.color.number(), row.at, row.on],
        )?;
        Ok(changed > 0)
    }

    /// The names with their times: (color, name, time).
    pub(crate) fn name_rows(&self) -> Result<Vec<(Color, String, i64)>> {
        let mut stmt = self
            .conn()
            .prepare("SELECT color, name, at FROM mark_names")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (color, name, at) = row?;
            if let Some(c) = Color::from_number(color) {
                out.push((c, name, at));
            }
        }
        Ok(out)
    }

    /// A name from another device, if newer. Returns whether it changed.
    pub(crate) fn apply_name(&self, color: Color, name: &str, at: i64) -> Result<bool> {
        let changed = self.conn().execute(
            "INSERT INTO mark_names (color, name, at) VALUES (?1, ?2, ?3)
             ON CONFLICT(color) DO UPDATE SET name = excluded.name, at = excluded.at
             WHERE excluded.at > mark_names.at",
            params![color.number(), clean_name(name), at],
        )?;
        Ok(changed > 0)
    }

    /// Colored articles from other devices find their article here (once
    /// it was fetched). Returns how many.
    pub(crate) fn link_marks(&self) -> Result<usize> {
        let open: Vec<String> = {
            let mut stmt = self.conn().prepare(
                "SELECT DISTINCT key FROM marks
                 WHERE kind = 'article' AND article_id IS NULL AND state = 1",
            )?;
            stmt.query_map([], |r| r.get(0))?.collect::<Result<_>>()?
        };
        if open.is_empty() {
            return Ok(0);
        }
        let wanted: std::collections::HashSet<&str> = open.iter().map(String::as_str).collect();
        let found: Vec<(i64, String)> = {
            let mut stmt = self.conn().prepare(
                "SELECT a.id, s.url, a.guid FROM articles a JOIN sources s ON s.id = a.source_id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            let mut found = Vec::new();
            for row in rows {
                let (id, url, guid) = row?;
                let key = crate::sync::logs::article_key(&url, &guid);
                if wanted.contains(key.as_str()) {
                    found.push((id, key));
                }
            }
            found
        };
        let mut n = 0;
        for (id, key) in found {
            n += self.conn().execute(
                "UPDATE marks SET article_id = ?1
                 WHERE kind = 'article' AND key = ?2 AND article_id IS NULL",
                params![id, key],
            )?;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests;
