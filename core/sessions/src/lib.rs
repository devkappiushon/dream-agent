//! `dream-sessions` — Layer 2, Application Services: sessions.
//!
//! A session is one run of the agent toward one goal. Sessions persist
//! in SQLite so work survives restarts — the basis for universal project
//! continuity (System 15 / differentiator 1): leave a project for three
//! months, come back, and the agent can inspect the session, the event
//! journal and the actual repository state before continuing.

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Running,
    Completed,
    Failed,
    Paused,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub goal: String,
    pub mode: String,
    pub status: SessionStatus,
    pub created_unix: u64,
    pub updated_unix: u64,
    pub report_json: Option<String>,
}

pub struct SessionStore {
    conn: Connection,
}

impl SessionStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path).context("open session database")?;
        let store = Self { conn };
        store.init()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.init()?;
        Ok(store)
    }

    fn init(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY, goal TEXT NOT NULL, mode TEXT NOT NULL,
                status TEXT NOT NULL, created_unix INTEGER NOT NULL,
                updated_unix INTEGER NOT NULL, report_json TEXT);",
        )?;
        Ok(())
    }

    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    pub fn create(&self, session: &Session) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sessions (id, goal, mode, status, created_unix, updated_unix, report_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                session.id,
                session.goal,
                session.mode,
                format!("{:?}", session.status).to_lowercase(),
                session.created_unix as i64,
                session.updated_unix as i64,
                session.report_json,
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<Session>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, goal, mode, status, created_unix, updated_unix, report_json
             FROM sessions WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some(Session {
            id: row.get(0)?,
            goal: row.get(1)?,
            mode: row.get(2)?,
            status: parse_status(&row.get::<_, String>(3)?),
            created_unix: row.get::<_, i64>(4)? as u64,
            updated_unix: row.get::<_, i64>(5)? as u64,
            report_json: row.get(6)?,
        }))
    }

    pub fn list(&self, limit: i64) -> Result<Vec<Session>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, goal, mode, status, created_unix, updated_unix, report_json
             FROM sessions ORDER BY created_unix DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(Session {
                id: r.get(0)?,
                goal: r.get(1)?,
                mode: r.get(2)?,
                status: parse_status(&r.get::<_, String>(3)?),
                created_unix: r.get::<_, i64>(4)? as u64,
                updated_unix: r.get::<_, i64>(5)? as u64,
                report_json: r.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn set_status(
        &self,
        id: &str,
        status: SessionStatus,
        report_json: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET status = ?1, updated_unix = ?2, report_json = ?3 WHERE id = ?4",
            params![
                format!("{:?}", status).to_lowercase(),
                Self::now() as i64,
                report_json,
                id
            ],
        )?;
        Ok(())
    }
}

fn parse_status(s: &str) -> SessionStatus {
    match s {
        "completed" => SessionStatus::Completed,
        "failed" => SessionStatus::Failed,
        "paused" => SessionStatus::Paused,
        _ => SessionStatus::Running,
    }
}

pub fn new_session(goal: &str, mode: &str) -> Session {
    let now = SessionStore::now_pub();
    // IDs were `sess_<unix-seconds>` and collided when two runs
    // started in the same second (found by a live smoke test in
    // Phase 3: a team run and a run in the same second failed with
    // UNIQUE constraint failed: sessions.id). Nanosecond time plus
    // the process id makes collisions practically impossible, and
    // nothing parses the old format.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(now as u128 * 1_000_000_000);
    Session {
        id: format!("sess_{}_{}", nanos, std::process::id()),
        goal: goal.to_string(),
        mode: mode.to_string(),
        status: SessionStatus::Running,
        created_unix: now,
        updated_unix: now,
        report_json: None,
    }
}

impl SessionStore {
    pub fn now_pub() -> u64 {
        Self::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_get_list_roundtrip() {
        let s = SessionStore::open_in_memory().unwrap();
        let sess = new_session("build a website", "supervised");
        s.create(&sess).unwrap();
        let got = s.get(&sess.id).unwrap().expect("session");
        assert_eq!(got.goal, "build a website");
        assert_eq!(got.status, SessionStatus::Running);
        s.set_status(&sess.id, SessionStatus::Completed, Some("{\"ok\":true}"))
            .unwrap();
        let got = s.get(&sess.id).unwrap().unwrap();
        assert_eq!(got.status, SessionStatus::Completed);
        assert_eq!(got.report_json.as_deref(), Some("{\"ok\":true}"));
        assert_eq!(s.list(10).unwrap().len(), 1);
        assert!(s.get("nope").unwrap().is_none());
    }

    #[test]
    fn back_to_back_sessions_have_distinct_ids() {
        // Regression: ids were `sess_<unix-seconds>` and two runs in
        // the same second collided (UNIQUE constraint failed).
        let a = new_session("goal a", "observe");
        let b = new_session("goal b", "observe");
        assert_ne!(a.id, b.id);
        let s = SessionStore::open_in_memory().unwrap();
        s.create(&a).unwrap();
        s.create(&b).unwrap();
        assert_eq!(s.list(10).unwrap().len(), 2);
    }

    #[test]
    fn list_respects_limit() {
        let s = SessionStore::open_in_memory().unwrap();
        for i in 0..5 {
            let mut sess = new_session(&format!("goal {}", i), "observe");
            sess.id = format!("sess_{}", i);
            s.create(&sess).unwrap();
        }
        assert_eq!(s.list(2).unwrap().len(), 2);
        assert_eq!(s.list(10).unwrap().len(), 5);
    }
}
