//! GitHub in the database (schema 12): projects (`gh_repos`), the
//! trending lists (`gh_lists`), followed projects (`gh_follows`) and
//! their versions (`gh_releases`). Schema 13 (stage 25): what the
//! searches of „Stöbern“ found (`gh_browse`, `gh_browse_state`) and the
//! saved projects (`gh_saved`; since stage 28 the colors, `crate::marks`).

use rusqlite::{OptionalExtension as _, params};

use super::browse::{self, Area, Found};
use super::page::About;
use super::release::{self, Kind, Release};
use super::{Fit, Level, Listed, Period, PictureKind, Platform};
use crate::ai::JobState;
use crate::db::{Db, ImageState};

/// A project as the interface shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repo {
    /// `owner/name`.
    pub name: String,
    pub description: String,
    pub language: Option<String>,
    pub stars: u64,
    pub forks: u64,
    pub license: Option<String>,
    pub topics: Vec<String>,
    pub website: Option<String>,
    pub created: Option<i64>,
    /// The picture to show and where it came from.
    pub picture: Option<(String, PictureKind)>,
    pub image_state: ImageState,
    pub fit: Option<Fit>,
    pub release_tag: Option<String>,
    pub release_at: Option<i64>,
    pub platforms: Vec<Platform>,
    /// Downloads of the newest version; `None`: not looked yet.
    pub assets: Option<i64>,
    /// The AI's short title and two sentences.
    pub short: Option<String>,
    pub about: Option<String>,
    /// Stars gained in the list's period (0 outside a list).
    pub gained: u64,
    /// Followed, at this level.
    pub followed: Option<Level>,
    /// The area of „Stöbern“: by code, else the AI's; `None`: not known.
    pub area: Option<Area>,
    /// The user's colors (stage 28; „Gemerkt“ of stage 25 became red).
    pub colors: crate::marks::Colors,
}

impl Repo {
    /// Has downloads: a program to install, not a list or a library.
    pub fn is_software(&self) -> bool {
        self.assets.is_some_and(|n| n > 0)
    }

    /// `zed` of `zed-industries/zed`.
    pub fn short_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    /// `zed-industries` of `zed-industries/zed`.
    pub fn owner(&self) -> &str {
        self.name.split('/').next().unwrap_or(&self.name)
    }

    /// The loaded picture's URL, if any.
    pub fn picture_url(&self) -> Option<&str> {
        (self.image_state == ImageState::Ok)
            .then(|| self.picture.as_ref().map(|(u, _)| u.as_str()))
            .flatten()
    }
}

const REPO_COLUMNS: &str = "r.name, r.description, r.language, r.stars, r.forks, r.license,
    r.topics, r.website, r.created, r.pictures, r.image_state, r.fit, r.release_tag,
    r.release_at, r.platforms, r.assets, r.short_de, r.about_de, f.level,
    COALESCE(r.area, r.ai_area), (SELECT COALESCE(SUM(1 << (m.color - 1)), 0) FROM marks m
     WHERE m.kind = 'repo' AND m.key = r.name AND m.state = 1)";

/// The joins [`REPO_COLUMNS`] needs (after `gh_repos r`).
const REPO_JOINS: &str = "LEFT JOIN gh_follows f ON f.name = r.name";

fn repo_row(row: &rusqlite::Row, gained: u64) -> rusqlite::Result<Repo> {
    let pictures: String = row.get(9)?;
    let topics: String = row.get(6)?;
    Ok(Repo {
        name: row.get(0)?,
        description: row.get(1)?,
        language: row.get(2)?,
        stars: row.get::<_, i64>(3)?.max(0) as u64,
        forks: row.get::<_, i64>(4)?.max(0) as u64,
        license: row.get(5)?,
        topics: topics
            .split(',')
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect(),
        website: row.get(7)?,
        created: row.get(8)?,
        picture: first_picture(&pictures),
        image_state: ImageState::from_key(&row.get::<_, String>(10)?),
        fit: row
            .get::<_, Option<String>>(11)?
            .as_deref()
            .and_then(Fit::from_key),
        release_tag: row.get(12)?,
        release_at: row.get(13)?,
        platforms: row
            .get::<_, Option<String>>(14)?
            .map(|p| Platform::parse_list(&p))
            .unwrap_or_default(),
        assets: row.get(15)?,
        short: row.get(16)?,
        about: row.get(17)?,
        gained,
        followed: row
            .get::<_, Option<String>>(18)?
            .as_deref()
            .and_then(Level::from_key),
        area: row
            .get::<_, Option<String>>(19)?
            .as_deref()
            .and_then(Area::from_key),
        colors: crate::marks::Colors::from_bits(row.get(20)?),
    })
}

fn first_picture(pictures: &str) -> Option<(String, PictureKind)> {
    let line = pictures.lines().next()?;
    let (kind, url) = line.split_once(' ')?;
    Some((url.to_string(), PictureKind::from_key(kind)?))
}

/// A version of a followed project as the interface shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseRow {
    pub name: String,
    pub tag: String,
    pub title: String,
    pub link: String,
    pub body: String,
    pub published: i64,
    pub kind: Kind,
    /// The release's own picture, when loaded.
    pub image: Option<String>,
    pub significance: Option<u8>,
    pub title_de: Option<String>,
    pub whats_new_de: Option<String>,
    pub read: bool,
    pub level: Level,
}

/// A followed project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follow {
    pub name: String,
    pub level: Level,
    pub added: i64,
    pub checked: Option<i64>,
    pub last_error: Option<String>,
}

/// What to read of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailJob {
    pub name: String,
    /// Its page (description, pictures).
    pub page: bool,
    /// Its newest version and downloads.
    pub assets: bool,
}

/// A project for the AI's short title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoJob {
    pub name: String,
    pub description: String,
    pub topics: Vec<String>,
    pub language: Option<String>,
}

/// A version for the AI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseJob {
    pub name: String,
    pub tag: String,
    pub title: String,
    pub body: String,
}

/// Versions published longer ago than this when a project is first
/// followed count as read: following does not bring a pile of old ones.
pub const FIRST_UNREAD_DAYS: i64 = 14;

/// Versions older than this never go to the AI.
pub const AI_DAYS: i64 = 60;

/// Most versions kept per project.
pub const KEEP_RELEASES: usize = 60;

type Result<T> = rusqlite::Result<T>;

impl Db {
    // ---- Lists ---------------------------------------------------------------

    /// Stores a list read at `now`: the projects (new ones, or stars and
    /// description of known ones) and their order.
    pub fn gh_store_list(
        &mut self,
        period: Period,
        listed: &[Listed],
        fallback: bool,
        now: i64,
    ) -> Result<()> {
        let tx = self.conn_mut().transaction()?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO gh_repos (name, description, language, stars, forks)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(name) DO UPDATE SET
                    description = CASE WHEN excluded.description != '' THEN excluded.description
                                       ELSE description END,
                    language = COALESCE(excluded.language, language),
                    stars = MAX(stars, excluded.stars),
                    forks = MAX(forks, excluded.forks)",
            )?;
            let mut place = tx.prepare(
                "INSERT INTO gh_lists (period, position, name, gained) VALUES (?1, ?2, ?3, ?4)",
            )?;
            tx.execute("DELETE FROM gh_lists WHERE period = ?1", [period.key()])?;
            for (i, l) in listed.iter().enumerate() {
                upsert.execute(params![
                    l.name,
                    l.description,
                    l.language,
                    l.stars as i64,
                    l.forks as i64
                ])?;
                place.execute(params![period.key(), i as i64, l.name, l.gained as i64])?;
            }
            tx.execute(
                "INSERT INTO gh_list_state (period, fetched, fallback) VALUES (?1, ?2, ?3)
                 ON CONFLICT(period) DO UPDATE SET fetched = ?2, fallback = ?3",
                params![period.key(), now, fallback as i64],
            )?;
        }
        tx.commit()
    }

    /// When the list of `period` was read, and whether from the search.
    pub fn gh_list_state(&self, period: Period) -> Result<Option<(i64, bool)>> {
        self.conn()
            .query_row(
                "SELECT fetched, fallback FROM gh_list_state WHERE period = ?1",
                [period.key()],
                |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)),
            )
            .optional()
    }

    /// The projects of a list, in its order.
    pub fn gh_list(&self, period: Period) -> Result<Vec<Repo>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {REPO_COLUMNS}, l.gained FROM gh_lists l
             JOIN gh_repos r ON r.name = l.name
             {REPO_JOINS}
             WHERE l.period = ?1 ORDER BY l.position"
        ))?;
        stmt.query_map([period.key()], |row| {
            let gained: i64 = row.get(21)?;
            repo_row(row, gained.max(0) as u64)
        })?
        .collect()
    }

    /// Takes a project off every list (adult content found on its page).
    pub fn gh_drop_from_lists(&mut self, name: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM gh_lists WHERE name = ?1", [name])?;
        Ok(())
    }

    /// One project, if Brisa knows it.
    pub fn gh_repo(&self, name: &str) -> Result<Option<Repo>> {
        self.conn()
            .query_row(
                &format!("SELECT {REPO_COLUMNS} FROM gh_repos r {REPO_JOINS} WHERE r.name = ?1"),
                [name],
                |row| repo_row(row, 0),
            )
            .optional()
    }

    /// Makes sure a project is known (followed from an address).
    pub fn gh_ensure_repo(&mut self, name: &str) -> Result<()> {
        self.conn()
            .execute("INSERT OR IGNORE INTO gh_repos (name) VALUES (?1)", [name])?;
        Ok(())
    }

    // ---- Pages, pictures, downloads -------------------------------------------------

    /// Projects in a list, followed, saved or found by „Stöbern“ whose
    /// page or downloads are due: followed and saved first, never read
    /// before them, then in list order, then what „Stöbern“ found (the
    /// area `prefer` first, the most stars first). Projects only in
    /// „Stöbern“ need no downloads (no „Nur Software“ there).
    pub fn gh_detail_jobs(
        &self,
        now: i64,
        page_every: i64,
        assets_every: i64,
        limit: usize,
        prefer: Option<Area>,
    ) -> Result<Vec<DetailJob>> {
        let due = |column: &str, every: &str| {
            format!("(r.{column} IS NULL OR r.{column} <= ?1 - {every} OR r.{column} > ?1)")
        };
        let page = due("page_at", "?2");
        let assets = format!(
            "({} AND (f.name IS NOT NULL OR s.name IS NOT NULL OR l.name IS NOT NULL))",
            due("assets_at", "?3")
        );
        let mut stmt = self.conn().prepare(&format!(
            "SELECT r.name, {page}, {assets} FROM gh_repos r
             LEFT JOIN gh_follows f ON f.name = r.name
             LEFT JOIN (SELECT DISTINCT key AS name FROM marks WHERE kind = 'repo' AND state = 1) s
                    ON s.name = r.name
             LEFT JOIN gh_browse b ON b.name = r.name
             LEFT JOIN (SELECT name, MIN(position) AS pos FROM gh_lists GROUP BY name) l
                    ON l.name = r.name
             WHERE (f.name IS NOT NULL OR s.name IS NOT NULL OR l.name IS NOT NULL
                    OR b.name IS NOT NULL) AND ({page} OR {assets})
             ORDER BY f.name IS NULL AND s.name IS NULL, r.page_at IS NOT NULL,
                      l.pos IS NULL, l.pos,
                      CASE WHEN ?5 IS NULL THEN 0 ELSE COALESCE(r.area, r.ai_area) IS NOT ?5 END,
                      r.stars DESC
             LIMIT ?4"
        ))?;
        let prefer = prefer.map(Area::key);
        stmt.query_map(
            params![now, page_every, assets_every, limit as i64, prefer],
            |r| {
                Ok(DetailJob {
                    name: r.get(0)?,
                    page: r.get(1)?,
                    assets: r.get(2)?,
                })
            },
        )?
        .collect()
    }

    /// Stores what a project's page says. A new set of pictures starts
    /// loading from the first one.
    pub fn gh_store_about(&mut self, name: &str, about: &About, now: i64) -> Result<()> {
        let pictures: String = about
            .pictures
            .iter()
            .map(|(url, kind)| format!("{} {url}", kind.key()))
            .collect::<Vec<_>>()
            .join("\n");
        let old: Option<String> = self
            .conn()
            .query_row(
                "SELECT pictures FROM gh_repos WHERE name = ?1",
                [name],
                |r| r.get(0),
            )
            .optional()?;
        // The same first picture as before keeps its state (loaded or not).
        let same = old
            .as_deref()
            .and_then(first_picture)
            .zip(first_picture(&pictures))
            .is_some_and(|(a, b)| a == b);
        self.conn().execute(
            "UPDATE gh_repos SET
                description = CASE WHEN ?2 != '' THEN ?2 ELSE description END,
                website = ?3, topics = ?4, stars = MAX(stars, ?5), forks = MAX(forks, ?6),
                license = ?7, created = ?8, page_at = ?9,
                pictures = CASE WHEN ?10 THEN pictures ELSE ?11 END,
                image_state = CASE WHEN ?10 THEN image_state ELSE 'pending' END,
                fit = CASE WHEN ?10 THEN fit ELSE NULL END,
                area = COALESCE(?12, area)
             WHERE name = ?1",
            params![
                name,
                about.description,
                about.website,
                about.topics.join(","),
                about.stars as i64,
                about.forks as i64,
                about.license,
                about.created,
                now,
                same,
                pictures,
                browse::area_of(&about.topics, &about.description, name).map(Area::key),
            ],
        )?;
        Ok(())
    }

    /// The page could not be read: try again at the next round, not now.
    pub fn gh_page_failed(&mut self, name: &str, now: i64) -> Result<()> {
        // Due again in a day rather than in a week.
        let at = now - super::rate::PAGE_EVERY + 86_400;
        self.conn().execute(
            "UPDATE gh_repos SET page_at = ?2 WHERE name = ?1",
            params![name, at],
        )?;
        Ok(())
    }

    /// Pictures to load: (project, URL), projects in lists, followed,
    /// saved and found by „Stöbern“.
    pub fn gh_picture_jobs(&self, limit: usize) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn().prepare(
            "SELECT r.name, r.pictures FROM gh_repos r
             LEFT JOIN gh_follows f ON f.name = r.name
             LEFT JOIN (SELECT DISTINCT key AS name FROM marks WHERE kind = 'repo' AND state = 1) s
                    ON s.name = r.name
             LEFT JOIN gh_browse b ON b.name = r.name
             LEFT JOIN (SELECT name, MIN(position) AS pos FROM gh_lists GROUP BY name) l
                    ON l.name = r.name
             WHERE r.image_state = 'pending' AND r.pictures != ''
               AND (f.name IS NOT NULL OR s.name IS NOT NULL OR l.name IS NOT NULL
                    OR b.name IS NOT NULL)
             ORDER BY f.name IS NULL AND s.name IS NULL, l.pos IS NULL, l.pos, r.stars DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (name, pictures) = row?;
            if let Some((url, _)) = first_picture(&pictures) {
                out.push((name, url));
            }
        }
        Ok(out)
    }

    /// The picture loaded (`Some(fit)`) or not usable (`None`): then the
    /// next one in line, or none.
    pub fn gh_store_picture(&mut self, name: &str, fit: Option<Fit>) -> Result<()> {
        match fit {
            Some(fit) => {
                self.conn().execute(
                    "UPDATE gh_repos SET image_state = 'ok', fit = ?2 WHERE name = ?1",
                    params![name, fit.key()],
                )?;
            }
            None => {
                let pictures: String = self
                    .conn()
                    .query_row(
                        "SELECT pictures FROM gh_repos WHERE name = ?1",
                        [name],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or_default();
                let rest: Vec<&str> = pictures.lines().skip(1).collect();
                let state = if rest.is_empty() { "failed" } else { "pending" };
                // A failed last picture stays in the list (its state says it).
                let keep = if rest.is_empty() {
                    pictures.clone()
                } else {
                    rest.join("\n")
                };
                self.conn().execute(
                    "UPDATE gh_repos SET pictures = ?2, image_state = ?3, fit = NULL WHERE name = ?1",
                    params![name, keep, state],
                )?;
            }
        }
        Ok(())
    }

    /// The pictures of projects and versions that are in the image cache
    /// (loaded): the cache must keep their files.
    pub fn gh_cached_picture_urls(&self) -> Result<Vec<String>> {
        let mut urls = Vec::new();
        let mut stmt = self
            .conn()
            .prepare("SELECT pictures FROM gh_repos WHERE image_state = 'ok'")?;
        for pictures in stmt.query_map([], |r| r.get::<_, String>(0))? {
            if let Some((url, _)) = first_picture(&pictures?) {
                urls.push(url);
            }
        }
        let mut stmt = self.conn().prepare(
            "SELECT image FROM gh_releases WHERE image_state = 'ok' AND image IS NOT NULL",
        )?;
        for url in stmt.query_map([], |r| r.get::<_, String>(0))? {
            urls.push(url?);
        }
        Ok(urls)
    }

    /// Pictures marked loaded whose files are gone from the cache
    /// (`cached` says which are there) load again. Returns how many.
    pub fn gh_reload_missing_pictures(&mut self, cached: impl Fn(&str) -> bool) -> Result<usize> {
        let mut missing = Vec::new();
        {
            let mut stmt = self
                .conn()
                .prepare("SELECT name, pictures FROM gh_repos WHERE image_state = 'ok'")?;
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (name, pictures) = row?;
                if first_picture(&pictures).is_some_and(|(url, _)| !cached(&url)) {
                    missing.push((name, None));
                }
            }
            let mut stmt = self.conn().prepare(
                "SELECT name, tag, image FROM gh_releases
                 WHERE image_state = 'ok' AND image IS NOT NULL",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (name, tag, url) = row?;
                if !cached(&url) {
                    missing.push((name, Some(tag)));
                }
            }
        }
        let tx = self.conn_mut().transaction()?;
        for (name, tag) in &missing {
            match tag {
                None => tx.execute(
                    "UPDATE gh_repos SET image_state = 'pending', fit = NULL WHERE name = ?1",
                    [name],
                )?,
                Some(tag) => tx.execute(
                    "UPDATE gh_releases SET image_state = 'pending' WHERE name = ?1 AND tag = ?2",
                    params![name, tag],
                )?,
            };
        }
        tx.commit()?;
        Ok(missing.len())
    }

    /// Stores the newest finished version and its downloads.
    pub fn gh_store_assets(
        &mut self,
        name: &str,
        latest: Option<(&str, i64)>,
        platforms: &[Platform],
        assets: usize,
        now: i64,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_repos SET release_tag = ?2, release_at = ?3, platforms = ?4, assets = ?5,
                    assets_at = ?6 WHERE name = ?1",
            params![
                name,
                latest.map(|l| l.0),
                latest.map(|l| l.1),
                Platform::join(platforms),
                assets as i64,
                now
            ],
        )?;
        Ok(())
    }

    /// Downloads could not be read: due again in an hour.
    pub fn gh_assets_failed(&mut self, name: &str, now: i64) -> Result<()> {
        let at = now - super::rate::ASSETS_EVERY + 3_600;
        self.conn().execute(
            "UPDATE gh_repos SET assets_at = ?2 WHERE name = ?1",
            params![name, at],
        )?;
        Ok(())
    }

    // ---- AI ----------------------------------------------------------------------

    /// Projects without short title yet: lists first, in their order,
    /// then saved ones, then what „Stöbern“ found (most stars first).
    pub fn gh_repo_ai_jobs(&self, limit: usize) -> Result<Vec<RepoJob>> {
        let mut stmt = self.conn().prepare(
            "SELECT r.name, r.description, r.topics, r.language FROM gh_repos r
             LEFT JOIN gh_follows f ON f.name = r.name
             LEFT JOIN (SELECT DISTINCT key AS name FROM marks WHERE kind = 'repo' AND state = 1) s
                    ON s.name = r.name
             LEFT JOIN gh_browse b ON b.name = r.name
             LEFT JOIN (SELECT name, MIN(position) AS pos FROM gh_lists GROUP BY name) l
                    ON l.name = r.name
             WHERE r.ai_state = 'pending'
               AND (f.name IS NOT NULL OR s.name IS NOT NULL OR l.name IS NOT NULL
                    OR b.name IS NOT NULL)
             ORDER BY l.pos IS NULL, l.pos, s.name IS NULL, r.stars DESC LIMIT ?1",
        )?;
        stmt.query_map([limit as i64], |r| {
            let topics: String = r.get(2)?;
            Ok(RepoJob {
                name: r.get(0)?,
                description: r.get(1)?,
                topics: topics
                    .split(',')
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
                    .collect(),
                language: r.get(3)?,
            })
        })?
        .collect()
    }

    /// The AI's short title, two sentences and area (used only where the
    /// code found none).
    pub fn gh_store_repo_ai(
        &mut self,
        name: &str,
        short: &str,
        about: &str,
        area: Option<Area>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_repos SET short_de = ?2, about_de = ?3, ai_area = ?4, ai_state = 'done'
             WHERE name = ?1",
            params![name, short, about, area.map(Area::key)],
        )?;
        Ok(())
    }

    /// An answer without this project: after [`crate::db::MAX_TRIES`] it
    /// stays without (the description shows instead).
    pub fn gh_repo_ai_missed(&mut self, name: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_repos SET ai_tries = ai_tries + 1,
                    ai_state = CASE WHEN ai_tries + 1 >= ?2 THEN 'failed' ELSE ai_state END
             WHERE name = ?1",
            params![name, crate::db::MAX_TRIES],
        )?;
        Ok(())
    }

    /// Versions the AI decides about ([`release::Verdict::AskAi`]): minor
    /// or unclear ones of followed projects not at „Alle“, patches at
    /// „Wichtige“, from the last [`AI_DAYS`] days, newest first.
    pub fn gh_release_ai_jobs(&self, now: i64, limit: usize) -> Result<Vec<ReleaseJob>> {
        let mut stmt = self.conn().prepare(
            "SELECT r.name, r.tag, r.title, r.body FROM gh_releases r
             JOIN gh_follows f ON f.name = r.name
             WHERE r.ai_state = 'pending' AND r.published >= ?1
               AND ((r.kind IN ('minor', 'unclear') AND f.level != 'all')
                    OR (r.kind = 'patch' AND f.level = 'important'))
             ORDER BY r.published DESC LIMIT ?2",
        )?;
        stmt.query_map(params![now - AI_DAYS * 86_400, limit as i64], |r| {
            Ok(ReleaseJob {
                name: r.get(0)?,
                tag: r.get(1)?,
                title: r.get(2)?,
                body: r.get(3)?,
            })
        })?
        .collect()
    }

    pub fn gh_store_release_ai(
        &mut self,
        name: &str,
        tag: &str,
        significance: u8,
        title: &str,
        whats_new: &str,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_releases SET significance = ?3, title_de = ?4, whats_new_de = ?5,
                    ai_state = 'done' WHERE name = ?1 AND tag = ?2",
            params![name, tag, significance.clamp(1, 3) as i64, title, whats_new],
        )?;
        Ok(())
    }

    pub fn gh_release_ai_missed(&mut self, name: &str, tag: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_releases SET ai_tries = ai_tries + 1,
                    ai_state = CASE WHEN ai_tries + 1 >= ?3 THEN 'failed' ELSE ai_state END
             WHERE name = ?1 AND tag = ?2",
            params![name, tag, crate::db::MAX_TRIES],
        )?;
        Ok(())
    }

    // ---- Following -------------------------------------------------------------------

    pub fn gh_follows(&self) -> Result<Vec<Follow>> {
        let mut stmt = self.conn().prepare(
            "SELECT name, level, added, checked, last_error FROM gh_follows ORDER BY added, name",
        )?;
        stmt.query_map([], |r| {
            Ok(Follow {
                name: r.get(0)?,
                level: Level::from_key(&r.get::<_, String>(1)?).unwrap_or_default(),
                added: r.get(2)?,
                checked: r.get(3)?,
                last_error: r.get(4)?,
            })
        })?
        .collect()
    }

    /// Follows `name` at `level` (or changes its level).
    pub fn gh_follow(&mut self, name: &str, level: Level, now: i64) -> Result<()> {
        self.gh_ensure_repo(name)?;
        self.conn().execute(
            "INSERT INTO gh_follows (name, level, added) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET level = ?2",
            params![name, level.key(), now],
        )?;
        Ok(())
    }

    /// No longer follows `name`; its versions go.
    pub fn gh_unfollow(&mut self, name: &str) -> Result<()> {
        let tx = self.conn_mut().transaction()?;
        tx.execute("DELETE FROM gh_follows WHERE name = ?1", [name])?;
        tx.execute("DELETE FROM gh_releases WHERE name = ?1", [name])?;
        tx.commit()
    }

    /// Followed projects whose release feed is due.
    pub fn gh_follow_jobs(&self, now: i64, every: i64) -> Result<Vec<String>> {
        let mut stmt = self.conn().prepare(
            "SELECT name FROM gh_follows
             WHERE checked IS NULL OR checked <= ?1 - ?2 OR checked > ?1 ORDER BY checked",
        )?;
        stmt.query_map(params![now, every], |r| r.get(0))?.collect()
    }

    pub fn gh_follow_checked(&mut self, name: &str, now: i64, error: Option<&str>) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_follows SET checked = ?2, last_error = ?3 WHERE name = ?1",
            params![name, now, error],
        )?;
        Ok(())
    }

    /// Stores the versions of a release feed; known ones stay as they are.
    /// The first time (nothing stored yet), versions older than
    /// [`FIRST_UNREAD_DAYS`] count as read. Returns how many were new.
    pub fn gh_store_releases(
        &mut self,
        name: &str,
        releases: &[Release],
        now: i64,
    ) -> Result<usize> {
        let first: bool = self.conn().query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM gh_releases WHERE name = ?1)",
            [name],
            |r| r.get(0),
        )?;
        let tx = self.conn_mut().transaction()?;
        let mut new = 0;
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO gh_releases
                    (name, tag, title, link, body, published, fetched, kind, image, image_state, read)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for r in releases {
                let old = first && r.published < now - FIRST_UNREAD_DAYS * 86_400;
                let body: String = r.body.chars().take(20_000).collect();
                new += insert.execute(params![
                    name,
                    r.tag,
                    r.title,
                    r.link,
                    body,
                    if r.published > 0 { r.published } else { now },
                    now,
                    r.kind.key(),
                    r.image,
                    if r.image.is_some() { "pending" } else { "none" },
                    old as i64,
                ])?;
            }
            // Only the newest ones stay.
            tx.execute(
                "DELETE FROM gh_releases WHERE name = ?1 AND rowid NOT IN
                   (SELECT rowid FROM gh_releases WHERE name = ?1
                     ORDER BY published DESC LIMIT ?2)",
                params![name, KEEP_RELEASES as i64],
            )?;
        }
        tx.commit()?;
        Ok(new)
    }

    /// Pictures of versions to load: (project, tag, URL).
    pub fn gh_release_picture_jobs(&self, limit: usize) -> Result<Vec<(String, String, String)>> {
        let mut stmt = self.conn().prepare(
            "SELECT name, tag, image FROM gh_releases
             WHERE image_state = 'pending' AND image IS NOT NULL
             ORDER BY published DESC LIMIT ?1",
        )?;
        stmt.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }

    pub fn gh_store_release_picture(&mut self, name: &str, tag: &str, ok: bool) -> Result<()> {
        self.conn().execute(
            "UPDATE gh_releases SET image_state = ?3 WHERE name = ?1 AND tag = ?2",
            params![name, tag, if ok { "ok" } else { "failed" }],
        )?;
        Ok(())
    }

    /// The versions a follower sees ([`release::shown`]), newest first.
    pub fn gh_releases_shown(&self, limit: usize) -> Result<Vec<ReleaseRow>> {
        let mut stmt = self.conn().prepare(
            "SELECT r.name, r.tag, r.title, r.link, r.body, r.published, r.kind,
                    CASE WHEN r.image_state = 'ok' THEN r.image END,
                    r.significance, r.title_de, r.whats_new_de, r.read, f.level
             FROM gh_releases r JOIN gh_follows f ON f.name = r.name
             WHERE r.kind NOT IN ('pre', 'noise')
             ORDER BY r.published DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ReleaseRow {
                name: r.get(0)?,
                tag: r.get(1)?,
                title: r.get(2)?,
                link: r.get(3)?,
                body: r.get(4)?,
                published: r.get(5)?,
                kind: Kind::from_key(&r.get::<_, String>(6)?).unwrap_or(Kind::Noise),
                image: r.get(7)?,
                significance: r.get::<_, Option<i64>>(8)?.map(|s| s.clamp(1, 3) as u8),
                title_de: r.get(9)?,
                whats_new_de: r.get(10)?,
                read: r.get::<_, i64>(11)? != 0,
                level: Level::from_key(&r.get::<_, String>(12)?).unwrap_or_default(),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            let row = row?;
            if release::shown(row.level, row.kind, row.significance) {
                out.push(row);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Unread versions the follower sees (the number on „Folgen“). Light:
    /// asked at every start with a followed project.
    pub fn gh_unread_releases(&self) -> Result<usize> {
        let mut stmt = self.conn().prepare(
            "SELECT f.level, r.kind, r.significance FROM gh_releases r
             JOIN gh_follows f ON f.name = r.name
             WHERE r.read = 0 AND r.kind NOT IN ('pre', 'noise')",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                Level::from_key(&r.get::<_, String>(0)?).unwrap_or_default(),
                Kind::from_key(&r.get::<_, String>(1)?).unwrap_or(Kind::Noise),
                r.get::<_, Option<i64>>(2)?.map(|s| s.clamp(1, 3) as u8),
            ))
        })?;
        let mut n = 0;
        for row in rows {
            let (level, kind, significance) = row?;
            if release::shown(level, kind, significance) {
                n += 1;
            }
        }
        Ok(n)
    }

    pub fn gh_mark_read(&mut self, name: &str, tags: &[String], read: bool) -> Result<()> {
        let tx = self.conn_mut().transaction()?;
        {
            let mut stmt =
                tx.prepare("UPDATE gh_releases SET read = ?3 WHERE name = ?1 AND tag = ?2")?;
            for tag in tags {
                stmt.execute(params![name, tag, read as i64])?;
            }
        }
        tx.commit()
    }

    // ---- Stöbern ----------------------------------------------------------------------

    /// Stores what the search for `topic` found at `now`: new projects
    /// (with the owner's avatar as picture until the page is read), stars
    /// and what the search says of known ones; the area by code, else
    /// `hint` (the area of the topic). Then forgets what no search found
    /// for [`browse::FORGET_AFTER`] and keeps [`browse::PER_AREA`] per area.
    pub fn gh_store_found(
        &mut self,
        topic: &str,
        hint: Area,
        found: &[Found],
        now: i64,
    ) -> Result<()> {
        let tx = self.conn_mut().transaction()?;
        {
            let mut upsert = tx.prepare(
                "INSERT INTO gh_repos (name, description, language, stars, forks, topics, created,
                                       website, license, pictures, area)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, COALESCE(?11, ?12))
                 ON CONFLICT(name) DO UPDATE SET
                    description = CASE WHEN description = '' THEN excluded.description
                                       ELSE description END,
                    language = COALESCE(language, excluded.language),
                    stars = MAX(stars, excluded.stars),
                    forks = MAX(forks, excluded.forks),
                    topics = CASE WHEN topics = '' THEN excluded.topics ELSE topics END,
                    created = COALESCE(created, excluded.created),
                    website = COALESCE(website, excluded.website),
                    license = COALESCE(license, excluded.license),
                    pictures = CASE WHEN pictures = '' THEN excluded.pictures ELSE pictures END,
                    area = COALESCE(?11, area, ?12)",
            )?;
            let mut seen = tx.prepare(
                "INSERT INTO gh_browse (name, found) VALUES (?1, ?2)
                 ON CONFLICT(name) DO UPDATE SET found = ?2",
            )?;
            for f in found {
                let l = &f.listed;
                let pictures = f
                    .avatar
                    .as_ref()
                    .map(|a| format!("{} {a}", super::PictureKind::Avatar.key()))
                    .unwrap_or_default();
                upsert.execute(params![
                    l.name,
                    l.description,
                    l.language,
                    l.stars as i64,
                    l.forks as i64,
                    f.topics.join(","),
                    f.created,
                    f.website,
                    f.license,
                    pictures,
                    browse::area_of(&f.topics, &l.description, &l.name).map(Area::key),
                    hint.key(),
                ])?;
                seen.execute(params![l.name, now])?;
            }
            tx.execute(
                "INSERT INTO gh_browse_state (topic, fetched, asked) VALUES (?1, ?2, ?2)
                 ON CONFLICT(topic) DO UPDATE SET fetched = ?2, asked = ?2",
                params![topic, now],
            )?;
            tx.execute(
                "DELETE FROM gh_browse WHERE found < ?1 OR found > ?2",
                params![now - browse::FORGET_AFTER, now + 86_400],
            )?;
            tx.execute(
                "DELETE FROM gh_browse WHERE name IN (
                   SELECT name FROM (
                     SELECT b.name, ROW_NUMBER() OVER (
                       PARTITION BY COALESCE(r.area, r.ai_area, '')
                       ORDER BY r.stars DESC, b.name) AS n
                     FROM gh_browse b JOIN gh_repos r ON r.name = b.name)
                   WHERE n > ?1)",
                [browse::PER_AREA as i64],
            )?;
        }
        tx.commit()
    }

    /// The search for `topic` failed at `now`: due again in an hour.
    pub fn gh_browse_failed(&mut self, topic: &str, now: i64) -> Result<()> {
        let fetched = now - browse::BROWSE_EVERY + 3_600;
        self.conn().execute(
            "INSERT INTO gh_browse_state (topic, fetched, asked) VALUES (?1, ?2, ?3)
             ON CONFLICT(topic) DO UPDATE SET fetched = ?2, asked = ?3",
            params![topic, fetched, now],
        )?;
        Ok(())
    }

    /// The next search due: the topics of `prefer` first, then in the
    /// order of [`browse::QUERIES`]. `None`: every topic is fresh.
    pub fn gh_browse_next(
        &self,
        now: i64,
        prefer: Option<Area>,
    ) -> Result<Option<(Area, &'static str)>> {
        let mut stmt = self
            .conn()
            .prepare("SELECT fetched FROM gh_browse_state WHERE topic = ?1")?;
        let mut due = Vec::new();
        for (area, topic) in browse::QUERIES {
            let fetched: Option<i64> = stmt.query_row([topic], |r| r.get(0)).optional()?;
            if super::rate::due(fetched, browse::BROWSE_EVERY, now) {
                due.push((*area, *topic));
            }
        }
        Ok(due
            .iter()
            .find(|(a, _)| Some(*a) == prefer)
            .or(due.first())
            .copied())
    }

    /// When the last search was asked (the gap to the next one).
    pub fn gh_browse_last_asked(&self) -> Result<Option<i64>> {
        self.conn()
            .query_row("SELECT MAX(asked) FROM gh_browse_state", [], |r| r.get(0))
    }

    /// Until when the search waits after GitHub said „too many“ (only the
    /// search: pages and pictures go on).
    pub fn gh_browse_paused_until(&self) -> Result<Option<i64>> {
        self.conn()
            .query_row("SELECT until FROM gh_browse_pause WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()
    }

    pub fn gh_browse_pause(&mut self, until: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO gh_browse_pause (id, until) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET until = ?1",
            [until],
        )?;
        Ok(())
    }

    /// Everything „Stöbern“ found, the most stars first (the wall mixes).
    pub fn gh_browse_list(&self) -> Result<Vec<Repo>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {REPO_COLUMNS} FROM gh_browse b JOIN gh_repos r ON r.name = b.name
             {REPO_JOINS} ORDER BY r.stars DESC, r.name"
        ))?;
        stmt.query_map([], |row| repo_row(row, 0))?.collect()
    }

    // ---- Colors ------------------------------------------------------------------

    /// The projects with `color` and when they got it.
    pub fn gh_colored(&self, color: crate::marks::Color) -> Result<Vec<(Repo, i64)>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {REPO_COLUMNS}, m2.at FROM marks m2 JOIN gh_repos r ON r.name = m2.key
             {REPO_JOINS}
             WHERE m2.kind = 'repo' AND m2.color = ?1 AND m2.state = 1"
        ))?;
        stmt.query_map([color.number()], |row| {
            Ok((repo_row(row, 0)?, row.get(21)?))
        })?
        .collect()
    }

    // ---- Pause ---------------------------------------------------------------------

    /// Until when GitHub is not asked (after a 403/429).
    pub fn gh_paused_until(&self) -> Result<Option<i64>> {
        self.conn()
            .query_row("SELECT until FROM gh_pause WHERE id = 1", [], |r| r.get(0))
            .optional()
    }

    pub fn gh_pause(&mut self, until: i64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO gh_pause (id, until) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET until = MAX(until, ?1)",
            [until],
        )?;
        Ok(())
    }
}

/// The AI's state of a project (for tests and the status).
pub fn ai_state(db: &Db, name: &str) -> Result<Option<JobState>> {
    db.conn()
        .query_row(
            "SELECT ai_state FROM gh_repos WHERE name = ?1",
            [name],
            |r| Ok(JobState::from_key(&r.get::<_, String>(0)?)),
        )
        .optional()
}
