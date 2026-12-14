//! Status in the database (schema 14): the services, what each showed at
//! the last look, and their history.

use rusqlite::{OptionalExtension as _, params};

use super::events::{Before, Change, Event};
use super::{Component, Incident, Level, Message, Platform, Snapshot};
use crate::db::Db;

/// A followed service as the interface shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub id: i64,
    pub url: String,
    pub platform: Platform,
    pub name: String,
    pub muted: Vec<String>,
    /// `None`: not looked yet.
    pub level: Option<Level>,
    pub has_light: bool,
    pub last_fetch: Option<i64>,
    pub last_ok: Option<i64>,
    pub last_error: Option<String>,
    pub next_at: Option<i64>,
    pub fails: i64,
    pub seen: bool,
}

impl Service {
    /// The page for a click (the base, or the feed's site).
    pub fn page(&self) -> String {
        match self.platform {
            Platform::Feed => super::base_of(&self.url).unwrap_or_else(|| self.url.clone()),
            Platform::Azure => format!("{}/en-us/status/", self.url),
            _ => self.url.clone(),
        }
    }
}

/// An open incident of a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenIncident {
    pub service_id: i64,
    pub service: String,
    pub incident: Incident,
}

/// An entry of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub service_id: i64,
    pub service: String,
    pub at: i64,
    pub event: Event,
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

const SERVICE_COLUMNS: &str = "id, url, platform, name, muted, level, has_light, last_fetch, \
     last_ok, last_error, next_at, fails, seen";

fn service_row(r: &rusqlite::Row) -> rusqlite::Result<Service> {
    Ok(Service {
        id: r.get(0)?,
        url: r.get(1)?,
        platform: Platform::from_key(&r.get::<_, String>(2)?).unwrap_or(Platform::Feed),
        name: r.get(3)?,
        muted: lines(&r.get::<_, String>(4)?),
        level: r.get::<_, Option<String>>(5)?.map(|l| Level::from_key(&l)),
        has_light: r.get::<_, i64>(6)? != 0,
        last_fetch: r.get(7)?,
        last_ok: r.get(8)?,
        last_error: r.get(9)?,
        next_at: r.get(10)?,
        fails: r.get(11)?,
        seen: r.get::<_, i64>(12)? != 0,
    })
}

impl Db {
    /// All followed services, in their order.
    pub fn status_services(&self) -> rusqlite::Result<Vec<Service>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {SERVICE_COLUMNS} FROM status_services ORDER BY position, id"
        ))?;
        stmt.query_map([], service_row)?.collect()
    }

    pub fn status_service(&self, id: i64) -> rusqlite::Result<Option<Service>> {
        self.conn()
            .query_row(
                &format!("SELECT {SERVICE_COLUMNS} FROM status_services WHERE id = ?1"),
                [id],
                service_row,
            )
            .optional()
    }

    /// Follows a service (or updates its name and platform); its id.
    pub fn add_status_service(
        &self,
        url: &str,
        platform: Platform,
        name: &str,
        now: i64,
    ) -> rusqlite::Result<i64> {
        let position: i64 = self.conn().query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM status_services",
            [],
            |r| r.get(0),
        )?;
        self.conn().execute(
            "INSERT INTO status_services (url, platform, name, position, added)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(url) DO UPDATE SET platform = excluded.platform, name = excluded.name",
            params![url, platform.key(), name, position, now],
        )?;
        self.conn().query_row(
            "SELECT id FROM status_services WHERE url = ?1",
            [url],
            |r| r.get(0),
        )
    }

    /// Stops following a service; its history and ticker news go too.
    pub fn delete_status_service(&self, id: i64) -> rusqlite::Result<()> {
        self.conn()
            .execute("DELETE FROM ticker WHERE service_id = ?1", [id])?;
        self.conn()
            .execute("DELETE FROM status_services WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn set_status_muted(&self, id: i64, muted: &[String]) -> rusqlite::Result<()> {
        let mut muted: Vec<String> = muted.to_vec();
        muted.sort_by_key(|m| m.to_lowercase());
        muted.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        self.conn().execute(
            "UPDATE status_services SET muted = ?2 WHERE id = ?1",
            params![id, muted.join("\n")],
        )?;
        Ok(())
    }

    /// The components of a service, in page order.
    pub fn status_components(&self, id: i64) -> rusqlite::Result<Vec<Component>> {
        let mut stmt = self.conn().prepare(
            "SELECT cid, name, grp, level FROM status_components
             WHERE service_id = ?1 ORDER BY position",
        )?;
        stmt.query_map([id], |r| {
            Ok(Component {
                id: r.get(0)?,
                name: r.get(1)?,
                group: r.get(2)?,
                level: Level::from_key(&r.get::<_, String>(3)?),
            })
        })?
        .collect()
    }

    /// Open incidents of all services, worst first, then newest.
    pub fn status_open(&self) -> rusqlite::Result<Vec<OpenIncident>> {
        let mut stmt = self.conn().prepare(
            "SELECT i.service_id, s.name, i.iid, i.title, i.level, i.maintenance, i.body,
                    i.updated_at, i.started_at, i.url, i.components
             FROM status_incidents i JOIN status_services s ON s.id = i.service_id
             ORDER BY s.position, i.started_at DESC",
        )?;
        let mut out: Vec<OpenIncident> = stmt
            .query_map([], |r| {
                Ok(OpenIncident {
                    service_id: r.get(0)?,
                    service: r.get(1)?,
                    incident: Incident {
                        id: r.get(2)?,
                        title: r.get(3)?,
                        level: Level::from_key(&r.get::<_, String>(4)?),
                        maintenance: r.get::<_, i64>(5)? != 0,
                        update: r.get(6)?,
                        updated_at: r.get(7)?,
                        started_at: r.get(8)?,
                        url: r.get(9)?,
                        components: lines(&r.get::<_, String>(10)?),
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        out.sort_by_key(|o| {
            (
                std::cmp::Reverse(if o.incident.maintenance {
                    Level::Maintenance
                } else {
                    o.incident.level
                }),
                std::cmp::Reverse(o.incident.updated_at),
            )
        });
        Ok(out)
    }

    /// What the last look showed: open incidents and message ids; `None`
    /// before the first look.
    pub fn status_before(&self, id: i64) -> rusqlite::Result<Option<Before>> {
        let seen: Option<i64> = self
            .conn()
            .query_row(
                "SELECT seen FROM status_services WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if seen.unwrap_or(0) == 0 {
            return Ok(None);
        }
        let incidents = self
            .status_open()?
            .into_iter()
            .filter(|o| o.service_id == id)
            .map(|o| o.incident)
            .collect();
        let mut stmt = self
            .conn()
            .prepare("SELECT mid FROM status_messages WHERE service_id = ?1")?;
        let messages = stmt
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(Before {
            incidents,
            messages,
        }))
    }

    /// Stores a look: the snapshot replaces the last one, the events go to
    /// the history. Returns the ids of the new history entries.
    pub fn store_status(
        &mut self,
        id: i64,
        snapshot: &Snapshot,
        events: &[Event],
        now: i64,
        next_at: i64,
    ) -> rusqlite::Result<Vec<i64>> {
        let tx = self.conn_mut().transaction()?;
        tx.execute("DELETE FROM status_components WHERE service_id = ?1", [id])?;
        for (pos, c) in snapshot.components.iter().enumerate() {
            tx.execute(
                "INSERT OR REPLACE INTO status_components
                 (service_id, cid, name, grp, level, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, c.id, c.name, c.group, c.level.key(), pos as i64],
            )?;
        }
        tx.execute("DELETE FROM status_incidents WHERE service_id = ?1", [id])?;
        for i in &snapshot.incidents {
            tx.execute(
                "INSERT OR REPLACE INTO status_incidents
                 (service_id, iid, title, level, maintenance, body, updated_at, started_at, url,
                  components)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    i.id,
                    i.title,
                    i.level.key(),
                    i.maintenance as i64,
                    i.update,
                    i.updated_at,
                    i.started_at,
                    i.url,
                    i.components.join("\n")
                ],
            )?;
        }
        tx.execute("DELETE FROM status_messages WHERE service_id = ?1", [id])?;
        for m in &snapshot.messages {
            tx.execute(
                "INSERT OR REPLACE INTO status_messages (service_id, mid, title, at, url)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, m.id, m.title, m.at, m.url],
            )?;
        }
        let mut ids = Vec::new();
        for e in events {
            tx.execute(
                "INSERT INTO status_events
                 (service_id, at, change, level, maintenance, iid, title, components, url, muted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    now,
                    e.change.key(),
                    e.level.key(),
                    e.maintenance as i64,
                    e.id,
                    e.title,
                    e.components.join("\n"),
                    e.url,
                    e.muted as i64
                ],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        tx.execute(
            "UPDATE status_services SET seen = 1, level = ?2, has_light = ?3, last_fetch = ?4,
                    last_ok = ?4, last_error = NULL, next_at = ?5, fails = 0,
                    name = CASE WHEN name = '' THEN COALESCE(?6, name) ELSE name END
             WHERE id = ?1",
            params![
                id,
                snapshot.level().key(),
                snapshot.has_light as i64,
                now,
                next_at,
                snapshot.name
            ],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /// An unchanged answer (`304`): only the times.
    pub fn status_unchanged(&self, id: i64, now: i64, next_at: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE status_services SET last_fetch = ?2, last_ok = ?2, last_error = NULL,
                    next_at = ?3, fails = 0 WHERE id = ?1",
            params![id, now, next_at],
        )?;
        Ok(())
    }

    /// A failed look: the error and when to try again.
    pub fn status_failed(
        &self,
        id: i64,
        error: &str,
        now: i64,
        next_at: i64,
    ) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE status_services SET last_fetch = ?2, last_error = ?3, next_at = ?4,
                    fails = fails + 1 WHERE id = ?1",
            params![id, now, error, next_at],
        )?;
        Ok(())
    }

    /// Services due at `now` (never looked, or their time has come).
    pub fn status_due(&self, now: i64) -> rusqlite::Result<Vec<Service>> {
        Ok(self
            .status_services()?
            .into_iter()
            .filter(|s| s.next_at.is_none_or(|at| at <= now))
            .collect())
    }

    /// The newest `limit` history entries (muted ones too).
    pub fn status_history(&self, limit: usize) -> rusqlite::Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn().prepare(
            "SELECT e.id, e.service_id, s.name, e.at, e.change, e.level, e.maintenance, e.iid,
                    e.title, e.components, e.url, e.muted
             FROM status_events e JOIN status_services s ON s.id = e.service_id
             ORDER BY e.at DESC, e.id DESC LIMIT ?1",
        )?;
        stmt.query_map([limit as i64], |r| {
            Ok(HistoryEntry {
                id: r.get(0)?,
                service_id: r.get(1)?,
                service: r.get(2)?,
                at: r.get(3)?,
                event: Event {
                    change: Change::from_key(&r.get::<_, String>(4)?),
                    level: Level::from_key(&r.get::<_, String>(5)?),
                    maintenance: r.get::<_, i64>(6)? != 0,
                    id: r.get(7)?,
                    title: r.get(8)?,
                    components: lines(&r.get::<_, String>(9)?),
                    url: r.get(10)?,
                    muted: r.get::<_, i64>(11)? != 0,
                },
            })
        })?
        .collect()
    }

    /// Messages of a feed service (newest first).
    pub fn status_messages(&self, id: i64) -> rusqlite::Result<Vec<Message>> {
        let mut stmt = self.conn().prepare(
            "SELECT mid, title, at, url FROM status_messages WHERE service_id = ?1
             ORDER BY at DESC",
        )?;
        stmt.query_map([id], |r| {
            Ok(Message {
                id: r.get(0)?,
                title: r.get(1)?,
                at: r.get(2)?,
                url: r.get(3)?,
            })
        })?
        .collect()
    }

    /// Deletes history older than `before` (kept like the articles).
    pub fn status_forget_before(&self, before: i64) -> rusqlite::Result<usize> {
        self.conn()
            .execute("DELETE FROM status_events WHERE at < ?1", [before])
    }
}
