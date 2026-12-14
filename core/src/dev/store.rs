//! Entwickler in the database (schema 15): makers, their channels and the
//! entries.

use rusqlite::{OptionalExtension as _, params};

use super::presets::{self, Vendor as Preset};
use super::{Entry, Format, Grade};
use crate::db::Db;

/// A followed maker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vendor {
    pub id: i64,
    /// [`presets::Vendor::key`] or `site:<address>`.
    pub key: String,
    pub name: String,
}

impl Vendor {
    /// The address of a maker the user added.
    pub fn custom_url(&self) -> Option<&str> {
        presets::custom_url(&self.key)
    }
}

/// A channel of a followed maker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: i64,
    pub vendor_id: i64,
    pub vendor: String,
    pub key: String,
    pub name: String,
    pub url: String,
    pub format: Format,
    pub only: Vec<String>,
    pub skip_pre: bool,
    pub off: bool,
    pub seen: bool,
    pub last_ok: Option<i64>,
    pub last_error: Option<String>,
    pub next_at: Option<i64>,
    pub fails: i64,
}

/// An entry as the interface shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: i64,
    pub vendor_id: i64,
    pub vendor: String,
    pub channel: String,
    pub format: Format,
    pub at: i64,
    pub title: String,
    pub text: String,
    pub tags: String,
    pub url: Option<String>,
    pub due: Option<i64>,
    pub replacement: String,
    /// The AI's grade, else the code's; `None`: not decided yet.
    pub grade: Option<Grade>,
    /// Who decided: the AI.
    pub by_ai: bool,
}

impl Item {
    /// The grade to show: undecided counts as new.
    pub fn shown_grade(&self) -> Grade {
        self.grade.unwrap_or(Grade::New)
    }

    /// The title to show: a release gets its channel in front
    /// („SDK Python v1.2.3“).
    pub fn display_title(&self) -> String {
        if self.format == Format::Releases
            && !self
                .title
                .to_lowercase()
                .contains(&self.channel.to_lowercase())
            && self.title.split_whitespace().count() <= 3
        {
            format!("{} {}", self.channel, self.title)
        } else {
            self.title.clone()
        }
    }
}

/// An entry the AI should grade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: i64,
    pub vendor: String,
    pub channel: String,
    pub title: String,
    pub text: String,
    pub tags: String,
}

/// Entries kept (dated older ones are dropped; deadlines stay until
/// their day).
pub const KEEP_DAYS: i64 = 120;
/// Entries of a page older than this are not taken at all.
pub const TAKE_DAYS: i64 = 90;

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

const CHANNEL_COLUMNS: &str = "c.id, c.vendor_id, v.name, c.key, c.name, c.url, c.format, c.only, \
     c.skip_pre, c.off, c.seen, c.last_ok, c.last_error, c.next_at, c.fails";

fn channel_row(r: &rusqlite::Row) -> rusqlite::Result<Channel> {
    Ok(Channel {
        id: r.get(0)?,
        vendor_id: r.get(1)?,
        vendor: r.get(2)?,
        key: r.get(3)?,
        name: r.get(4)?,
        url: r.get(5)?,
        format: Format::from_key(&r.get::<_, String>(6)?).unwrap_or(Format::Feed),
        only: lines(&r.get::<_, String>(7)?),
        skip_pre: r.get::<_, i64>(8)? != 0,
        off: r.get::<_, i64>(9)? != 0,
        seen: r.get::<_, i64>(10)? != 0,
        last_ok: r.get(11)?,
        last_error: r.get(12)?,
        next_at: r.get(13)?,
        fails: r.get(14)?,
    })
}

const ITEM_SELECT: &str = "SELECT e.id, v.id, v.name, c.name, c.format, e.at, e.title, e.ai_title,
        e.body, e.tags, e.url, e.due, e.replacement, e.grade, e.ai_grade
     FROM dev_entries e JOIN dev_channels c ON c.id = e.channel_id
     JOIN dev_vendors v ON v.id = c.vendor_id";

fn item_row(r: &rusqlite::Row) -> rusqlite::Result<Item> {
    let ai_grade = r
        .get::<_, Option<String>>(14)?
        .and_then(|g| Grade::from_key(&g));
    let grade = r
        .get::<_, Option<String>>(13)?
        .and_then(|g| Grade::from_key(&g));
    let ai_title: Option<String> = r.get(7)?;
    Ok(Item {
        id: r.get(0)?,
        vendor_id: r.get(1)?,
        vendor: r.get(2)?,
        channel: r.get(3)?,
        format: Format::from_key(&r.get::<_, String>(4)?).unwrap_or(Format::Feed),
        at: r.get(5)?,
        title: ai_title
            .filter(|t| !t.is_empty())
            .unwrap_or(r.get::<_, String>(6)?),
        text: r.get(8)?,
        tags: r.get(9)?,
        url: r.get(10)?,
        due: r.get(11)?,
        replacement: r.get(12)?,
        by_ai: ai_grade.is_some(),
        grade: ai_grade.or(grade),
    })
}

impl Db {
    /// The followed makers, in their order.
    pub fn dev_vendors(&self) -> rusqlite::Result<Vec<Vendor>> {
        let mut stmt = self
            .conn()
            .prepare("SELECT id, key, name FROM dev_vendors ORDER BY position, id")?;
        stmt.query_map([], |r| {
            Ok(Vendor {
                id: r.get(0)?,
                key: r.get(1)?,
                name: r.get(2)?,
            })
        })?
        .collect()
    }

    /// All channels of followed makers (switched off ones too).
    pub fn dev_channels(&self) -> rusqlite::Result<Vec<Channel>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {CHANNEL_COLUMNS} FROM dev_channels c JOIN dev_vendors v ON v.id = c.vendor_id
             ORDER BY v.position, v.id, c.position, c.id"
        ))?;
        stmt.query_map([], channel_row)?.collect()
    }

    fn dev_add_vendor_row(&self, key: &str, name: &str, now: i64) -> rusqlite::Result<i64> {
        let position: i64 = self.conn().query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM dev_vendors",
            [],
            |r| r.get(0),
        )?;
        self.conn().execute(
            "INSERT INTO dev_vendors (key, name, position, added) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET name = excluded.name",
            params![key, name, position, now],
        )?;
        self.conn()
            .query_row("SELECT id FROM dev_vendors WHERE key = ?1", [key], |r| {
                r.get(0)
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn dev_add_channel_row(
        &self,
        vendor: i64,
        key: &str,
        name: &str,
        url: &str,
        format: Format,
        only: &[String],
        skip_pre: bool,
        position: i64,
    ) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT INTO dev_channels (vendor_id, key, name, url, format, only, skip_pre, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(vendor_id, key) DO UPDATE SET name = excluded.name, url = excluded.url,
                 format = excluded.format, only = excluded.only, skip_pre = excluded.skip_pre,
                 position = excluded.position",
            params![
                vendor,
                key,
                name,
                url,
                format.key(),
                only.join("\n"),
                skip_pre as i64,
                position
            ],
        )?;
        Ok(())
    }

    /// Follows a known maker with all its channels (`off`: keys of the
    /// channels switched off); its id. Again: the channels as the preset
    /// has them now, `off` as given.
    pub fn dev_follow(&self, preset: &Preset, off: &[String], now: i64) -> rusqlite::Result<i64> {
        let id = self.dev_add_vendor_row(preset.key, preset.name, now)?;
        for (pos, c) in preset.channels.iter().enumerate() {
            let only: Vec<String> = c.only.iter().map(|w| w.to_string()).collect();
            self.dev_add_channel_row(
                id, c.key, c.name, c.url, c.format, &only, c.skip_pre, pos as i64,
            )?;
        }
        // Channels the preset no longer has go.
        let keys: Vec<&str> = preset.channels.iter().map(|c| c.key).collect();
        for c in self.dev_channels()?.iter().filter(|c| c.vendor_id == id) {
            if !keys.contains(&c.key.as_str()) {
                self.conn()
                    .execute("DELETE FROM dev_channels WHERE id = ?1", [c.id])?;
            }
        }
        self.dev_set_off(id, off)?;
        Ok(id)
    }

    /// Follows a page the user added (`name`: its title, else the host).
    pub fn dev_follow_site(
        &self,
        url: &str,
        name: &str,
        format: Format,
        now: i64,
    ) -> rusqlite::Result<i64> {
        let id = self.dev_add_vendor_row(&presets::custom_key(url), name, now)?;
        self.dev_add_channel_row(
            id,
            presets::CUSTOM_CHANNEL,
            name,
            url,
            format,
            &[],
            false,
            0,
        )?;
        Ok(id)
    }

    /// Adds another page to a followed maker (`key`: unique within it).
    pub fn dev_add_page(
        &self,
        vendor: i64,
        key: &str,
        name: &str,
        url: &str,
        format: Format,
    ) -> rusqlite::Result<()> {
        let position: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM dev_channels WHERE vendor_id = ?1",
            [vendor],
            |r| r.get(0),
        )?;
        self.dev_add_channel_row(vendor, key, name, url, format, &[], false, position)
    }

    /// Stops following a maker; its entries and ticker news go too.
    pub fn dev_unfollow(&self, id: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "DELETE FROM ticker WHERE kind = 'developer' AND service_id = ?1",
            [id],
        )?;
        self.conn()
            .execute("DELETE FROM dev_vendors WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Switches channels of a maker off (`off`: their keys), the rest on.
    pub fn dev_set_off(&self, vendor: i64, off: &[String]) -> rusqlite::Result<()> {
        for c in self
            .dev_channels()?
            .iter()
            .filter(|c| c.vendor_id == vendor)
        {
            let want = off.iter().any(|k| k == &c.key);
            if want != c.off {
                self.conn().execute(
                    "UPDATE dev_channels SET off = ?2 WHERE id = ?1",
                    params![c.id, want as i64],
                )?;
            }
        }
        Ok(())
    }

    /// Keys of a maker's switched off channels.
    pub fn dev_off(&self, vendor: i64) -> rusqlite::Result<Vec<String>> {
        Ok(self
            .dev_channels()?
            .into_iter()
            .filter(|c| c.vendor_id == vendor && c.off)
            .map(|c| c.key)
            .collect())
    }

    /// Channels due at `now` (switched on; never looked, or their time
    /// has come).
    pub fn dev_due(&self, now: i64) -> rusqlite::Result<Vec<Channel>> {
        Ok(self
            .dev_channels()?
            .into_iter()
            .filter(|c| !c.off && c.next_at.is_none_or(|at| at <= now))
            .collect())
    }

    /// Stores what a look found. New entries come in (from the first
    /// look of a channel: already told, no news); a known one, also one
    /// with the same date and mostly the same words, is updated. Returns
    /// how many are new.
    pub fn dev_store(
        &mut self,
        channel: &Channel,
        entries: &[(Entry, Option<Grade>)],
        now: i64,
        next_at: i64,
    ) -> rusqlite::Result<usize> {
        let first = !channel.seen;
        let tx = self.conn_mut().transaction()?;
        let mut new = 0;
        for (e, grade) in entries {
            let at = e.at.unwrap_or(now);
            if e.due.is_none() && e.at.is_some() && now - at > TAKE_DAYS * 86_400 {
                continue;
            }
            let mut known: Option<i64> = tx
                .query_row(
                    "SELECT id FROM dev_entries WHERE channel_id = ?1 AND key = ?2",
                    params![channel.id, e.key],
                    |r| r.get(0),
                )
                .optional()?;
            if known.is_none() && e.at.is_some() && e.due.is_none() {
                // Reworded: same day, mostly the same words.
                let day = at.div_euclid(86_400);
                let mut stmt = tx.prepare(
                    "SELECT id, title || ' ' || body FROM dev_entries
                     WHERE channel_id = ?1 AND at / 86400 = ?2",
                )?;
                let same: Vec<(i64, String)> = stmt
                    .query_map(params![channel.id, day], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let mine = format!("{} {}", e.title, e.text);
                known = same
                    .into_iter()
                    .find(|(_, t)| super::same_text(t, &mine))
                    .map(|(id, _)| id);
            }
            match known {
                Some(id) => {
                    tx.execute(
                        "UPDATE dev_entries SET key = ?2, title = ?3, derived = ?4, body = ?5,
                                tags = ?6, url = ?7, due = ?8, replacement = ?9,
                                grade = ?10
                         WHERE id = ?1",
                        params![
                            id,
                            e.key,
                            e.title,
                            e.derived_title as i64,
                            e.text,
                            e.tags,
                            e.url,
                            e.due,
                            e.replacement,
                            grade.map(Grade::key)
                        ],
                    )?;
                }
                None => {
                    let near = e
                        .due
                        .is_some_and(|d| super::closeness(d, now) >= super::Closeness::Near);
                    tx.execute(
                        "INSERT INTO dev_entries (channel_id, key, at, first_seen, title, derived,
                             body, tags, url, due, replacement, grade, told, near_told)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                        params![
                            channel.id,
                            e.key,
                            at,
                            now,
                            e.title,
                            e.derived_title as i64,
                            e.text,
                            e.tags,
                            e.url,
                            e.due,
                            e.replacement,
                            grade.map(Grade::key),
                            first as i64,
                            (first && near) as i64
                        ],
                    )?;
                    new += 1;
                }
            }
        }
        // A deadline gone from its page is no longer one.
        if channel.format == Format::Deprecations {
            let keys: Vec<&str> = entries.iter().map(|(e, _)| e.key.as_str()).collect();
            let mut stmt = tx.prepare("SELECT id, key FROM dev_entries WHERE channel_id = ?1")?;
            let have: Vec<(i64, String)> = stmt
                .query_map([channel.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            drop(stmt);
            for (id, key) in have {
                if !keys.contains(&key.as_str()) {
                    tx.execute("DELETE FROM dev_entries WHERE id = ?1", [id])?;
                }
            }
        }
        tx.execute(
            "UPDATE dev_channels SET seen = 1, last_fetch = ?2, last_ok = ?2, last_error = NULL,
                    next_at = ?3, fails = 0 WHERE id = ?1",
            params![channel.id, now, next_at],
        )?;
        tx.commit()?;
        Ok(new)
    }

    /// An unchanged answer (`304`): only the times.
    pub fn dev_unchanged(&self, id: i64, now: i64, next_at: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE dev_channels SET last_fetch = ?2, last_ok = ?2, last_error = NULL,
                    next_at = ?3, fails = 0 WHERE id = ?1",
            params![id, now, next_at],
        )?;
        Ok(())
    }

    /// A failed look: the error and when to try again.
    pub fn dev_failed(&self, id: i64, error: &str, now: i64, next_at: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE dev_channels SET last_fetch = ?2, last_error = ?3, next_at = ?4,
                    fails = fails + 1 WHERE id = ?1",
            params![id, now, error, next_at],
        )?;
        Ok(())
    }

    /// Entries of switched on channels, newest first (deadlines by their
    /// first sight), at most `limit`.
    pub fn dev_items(&self, limit: usize) -> rusqlite::Result<Vec<Item>> {
        let mut stmt = self.conn().prepare(&format!(
            "{ITEM_SELECT} WHERE c.off = 0 AND e.due IS NULL
             ORDER BY e.at DESC, e.id DESC LIMIT ?1"
        ))?;
        stmt.query_map([limit as i64], item_row)?.collect()
    }

    /// Deadlines not passed at `now`, soonest first.
    pub fn dev_deadlines(&self, now: i64) -> rusqlite::Result<Vec<Item>> {
        let today = now.div_euclid(86_400) * 86_400;
        let mut stmt = self.conn().prepare(&format!(
            "{ITEM_SELECT} WHERE c.off = 0 AND e.due IS NOT NULL AND e.due >= ?1
             ORDER BY e.due, v.position, e.title"
        ))?;
        stmt.query_map([today], item_row)?.collect()
    }

    pub fn dev_item(&self, id: i64) -> rusqlite::Result<Option<Item>> {
        self.conn()
            .query_row(&format!("{ITEM_SELECT} WHERE e.id = ?1"), [id], item_row)
            .optional()
    }

    /// Entries the code could not grade and the AI has not tried yet,
    /// newest first.
    pub fn dev_ai_jobs(&self, limit: usize) -> rusqlite::Result<Vec<Job>> {
        let mut stmt = self.conn().prepare(
            "SELECT e.id, v.name, c.name, e.title, e.body, e.tags
             FROM dev_entries e JOIN dev_channels c ON c.id = e.channel_id
             JOIN dev_vendors v ON v.id = c.vendor_id
             WHERE c.off = 0 AND e.grade IS NULL AND e.ai_grade IS NULL AND e.ai_tried = 0
             ORDER BY e.at DESC, e.id DESC LIMIT ?1",
        )?;
        stmt.query_map([limit as i64], |r| {
            Ok(Job {
                id: r.get(0)?,
                vendor: r.get(1)?,
                channel: r.get(2)?,
                title: r.get(3)?,
                text: r.get(4)?,
                tags: r.get(5)?,
            })
        })?
        .collect()
    }

    /// The AI's grade and short title of an entry.
    pub fn dev_store_ai(&self, id: i64, grade: Grade, title: &str) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE dev_entries SET ai_grade = ?2, ai_title = ?3, ai_tried = 1 WHERE id = ?1",
            params![id, grade.key(), Some(title).filter(|t| !t.is_empty())],
        )?;
        Ok(())
    }

    /// The AI gave nothing for an entry: not again.
    pub fn dev_ai_missed(&self, id: i64) -> rusqlite::Result<()> {
        self.conn()
            .execute("UPDATE dev_entries SET ai_tried = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Entries to tell the ticker about: new since the first look and
    /// graded (or waited long enough for the AI: `ungraded_before`), and
    /// deadlines that came near. Marks them told.
    pub fn dev_untold(&self, now: i64, ungraded_before: i64) -> rusqlite::Result<Vec<Item>> {
        let mut stmt = self.conn().prepare(&format!(
            "{ITEM_SELECT} WHERE c.off = 0 AND e.told = 0 AND e.due IS NULL
               AND (e.grade IS NOT NULL OR e.ai_grade IS NOT NULL OR e.ai_tried = 1
                    OR e.first_seen <= ?1)
             ORDER BY e.at, e.id"
        ))?;
        let mut out: Vec<Item> = stmt
            .query_map([ungraded_before], item_row)?
            .collect::<rusqlite::Result<_>>()?;
        drop(stmt);
        for i in &out {
            self.conn()
                .execute("UPDATE dev_entries SET told = 1 WHERE id = ?1", [i.id])?;
        }
        // Deadlines: new on the page, or come near.
        let mut near: Vec<Item> = Vec::new();
        for d in self.dev_deadlines(now)? {
            let (told, near_told): (i64, i64) = self.conn().query_row(
                "SELECT told, near_told FROM dev_entries WHERE id = ?1",
                [d.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let is_near = d
                .due
                .is_some_and(|due| super::closeness(due, now) >= super::Closeness::Near);
            if told == 0 || (is_near && near_told == 0) {
                self.conn().execute(
                    "UPDATE dev_entries SET told = 1, near_told = ?2 WHERE id = ?1",
                    params![d.id, (near_told == 1 || is_near) as i64],
                )?;
                near.push(d);
            }
        }
        out.extend(near);
        Ok(out)
    }

    /// Drops dated entries older than [`KEEP_DAYS`] and passed deadlines.
    pub fn dev_forget(&self, now: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "DELETE FROM dev_entries WHERE (due IS NULL AND at < ?1) OR (due IS NOT NULL AND due < ?2)",
            params![now - KEEP_DAYS * 86_400, now - 86_400],
        )?;
        Ok(())
    }

    /// Breaking entries told since the area was last looked at (the dot on
    /// its button).
    pub fn dev_unseen(&self) -> rusqlite::Result<usize> {
        let since = self.mark("dev_seen")?.unwrap_or(0);
        self.dev_breaking_since(since)
    }

    /// The area was looked at.
    pub fn dev_seen(&self, now: i64) -> rusqlite::Result<()> {
        self.set_mark("dev_seen", now)
    }

    /// Breaking entries first seen after `since`.
    pub fn dev_breaking_since(&self, since: i64) -> rusqlite::Result<usize> {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM dev_entries e JOIN dev_channels c ON c.id = e.channel_id
                 WHERE c.off = 0 AND e.first_seen > ?1 AND e.told = 1
                   AND COALESCE(e.ai_grade, e.grade) = 'breaking'",
                [since],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as usize)
    }
}
