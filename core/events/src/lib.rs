//! `dream-events` — append-only event journal (Layer 7, Layer 4).
//!
//! Every meaningful thing the agent does is an [`Event`] appended to a
//! JSON-lines journal. The journal is append-only: events are never edited
//! or deleted in place. This is the audit trail for proof-of-completion,
//! recovery, and the Agent Intelligence Lab (System 12).
//!
//! Contract: `EventJournal::append` then `EventJournal::load` returns the
//! same events in the same order. Corrupt lines are skipped and counted,
//! never fatal — a journal must survive a crash mid-write.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn new_id(prefix: &str) -> String {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("{}_{}_{}", prefix, now_unix(), n)
}

/// What happened. Keep the set small and stable — new kinds are added
/// only with a migration note in `docs/ARCHITECTURE.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    SessionStarted,
    SessionEnded,
    GoalReceived,
    PlanCreated,
    PlanRevised,
    StepStarted,
    StepCompleted,
    StepFailed,
    ToolCalled,
    ToolResult,
    PermissionDenied,
    ApprovalRequested,
    ApprovalGranted,
    ApprovalRefused,
    VerificationPassed,
    VerificationFailed,
    MemoryRecorded,
    ModelCalled,
    ModelFallback,
    EmergencyStop,
    CheckpointCreated,
    Rollback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub session_id: String,
    pub ts_unix: u64,
    pub kind: EventKind,
    pub actor: String,
    pub summary: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

impl Event {
    pub fn new(session_id: &str, kind: EventKind, actor: &str, summary: &str) -> Self {
        Self {
            id: new_id("evt"),
            session_id: session_id.to_string(),
            ts_unix: now_unix(),
            kind,
            actor: actor.to_string(),
            summary: summary.to_string(),
            data: serde_json::Value::Null,
        }
    }

    pub fn with_data(mut self, data: serde_json::Value) -> Self {
        self.data = data;
        self
    }
}

/// Append-only JSON-lines journal stored at `<dir>/events.jsonl`.
pub struct EventJournal {
    path: PathBuf,
}

impl EventJournal {
    pub fn new(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(Self {
            path: dir.join("events.jsonl"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn append(&self, event: &Event) -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let line = serde_json::to_string(event)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        writeln!(f, "{}", line)?;
        f.sync_data()?;
        Ok(())
    }

    /// Load all events. Returns `(events, corrupt_lines_skipped)`.
    pub fn load(&self) -> std::io::Result<(Vec<Event>, usize)> {
        if !self.path.exists() {
            return Ok((Vec::new(), 0));
        }
        let f = std::fs::File::open(&self.path)?;
        let mut events = Vec::new();
        let mut corrupt = 0usize;
        for line in BufReader::new(f).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Event>(&line) {
                Ok(e) => events.push(e),
                Err(_) => corrupt += 1,
            }
        }
        Ok((events, corrupt))
    }

    pub fn for_session(&self, session_id: &str) -> std::io::Result<Vec<Event>> {
        let (events, _) = self.load()?;
        Ok(events
            .into_iter()
            .filter(|e| e.session_id == session_id)
            .collect())
    }

    pub fn counts_by_kind(&self) -> std::io::Result<HashMap<String, usize>> {
        let (events, _) = self.load()?;
        let mut map = HashMap::new();
        for e in events {
            *map.entry(format!("{:?}", e.kind)).or_insert(0) += 1;
        }
        Ok(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static TEST_DIR: AtomicU64 = AtomicU64::new(0);

    fn tmp_journal() -> EventJournal {
        let n = TEST_DIR.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "dream-events-test-{}-{}-{}",
            std::process::id(),
            nanos,
            n
        ));
        EventJournal::new(&dir).expect("journal")
    }

    #[test]
    fn append_then_load_roundtrip_preserves_order() {
        let j = tmp_journal();
        for i in 0..5 {
            j.append(&Event::new(
                "s1",
                EventKind::StepStarted,
                "runtime",
                &format!("step {}", i),
            ))
            .unwrap();
        }
        let (events, corrupt) = j.load().unwrap();
        assert_eq!(corrupt, 0);
        assert_eq!(events.len(), 5);
        assert_eq!(events[0].summary, "step 0");
        assert_eq!(events[4].summary, "step 4");
    }

    #[test]
    fn empty_journal_loads_empty() {
        let j = tmp_journal();
        let (events, corrupt) = j.load().unwrap();
        assert!(events.is_empty());
        assert_eq!(corrupt, 0);
    }

    #[test]
    fn corrupt_lines_are_skipped_not_fatal() {
        let j = tmp_journal();
        j.append(&Event::new("s1", EventKind::GoalReceived, "cli", "goal"))
            .unwrap();
        // Append a corrupt line (not overwrite — the journal is append-only).
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(j.path())
            .unwrap();
        writeln!(f, "{{\"not valid json").unwrap();
        drop(f);
        // Append after corruption still works.
        j.append(&Event::new("s1", EventKind::PlanCreated, "planner", "plan"))
            .unwrap();
        let (events, corrupt) = j.load().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(corrupt, 1);
    }

    #[test]
    fn for_session_filters() {
        let j = tmp_journal();
        j.append(&Event::new("a", EventKind::GoalReceived, "cli", "x"))
            .unwrap();
        j.append(&Event::new("b", EventKind::GoalReceived, "cli", "y"))
            .unwrap();
        assert_eq!(j.for_session("a").unwrap().len(), 1);
        assert_eq!(j.for_session("b").unwrap().len(), 1);
        assert!(j.for_session("zzz").unwrap().is_empty());
    }

    #[test]
    fn event_serializes_with_data() {
        let e = Event::new("s", EventKind::ToolCalled, "tools", "read")
            .with_data(serde_json::json!({"tool": "fs_read", "path": "README.md"}));
        let s = serde_json::to_string(&e).unwrap();
        let back: Event = serde_json::from_str(&s).unwrap();
        assert_eq!(back.data["tool"], "fs_read");
    }
}
