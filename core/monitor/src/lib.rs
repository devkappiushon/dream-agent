//! `dream-monitor` — agent monitoring (Phase 6, System 19).
//!
//! One summary, computed from real persisted data only:
//!
//! * sessions — `sessions.db` (`dream-sessions`): total, by status,
//!   most recent run (goal, status, time).
//! * event journal — `events.jsonl` (`dream-events`): counts by event
//!   kind (steps started/completed/failed, approvals, verifications,
//!   rollbacks), steps executed in total.
//! * evaluations — `memory.db` evaluations table (Phase 3 Lab):
//!   runs recorded, success rate, total/average cost, average
//!   latency, per-provider runs/cost/success. Empty history reports
//!   "no data yet" — numbers are never invented.
//! * tool usage — counted from workflow run reports on disk
//!   (`<data_dir>/workflows/runs/*.json`, Phase 6). Runtime-level
//!   per-tool counters are not persisted by the runtime yet, so the
//!   field is labelled `source: "workflow_runs"` and is empty (not
//!   zero-filled with guesses) when no workflow has run.
//!
//! The same summary backs the `dream monitor` CLI command, the
//! dashboard Monitor panel, and `GET /v1/monitor`.

use anyhow::Result;
use dream_events::EventJournal;
use dream_memory::MemoryStore;
use dream_sessions::SessionStore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// Per-provider totals from the Evaluation Lab history.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderUsage {
    pub provider: String,
    pub runs: usize,
    pub successes: usize,
    pub total_cost_usd: f64,
    pub avg_latency_ms: f64,
}

/// The monitoring summary. Every number comes from disk; see the
/// module docs for the source of each field.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorSummary {
    pub sessions_total: usize,
    pub sessions_by_status: HashMap<String, usize>,
    pub last_run: Option<LastRun>,
    pub event_counts: HashMap<String, usize>,
    pub steps_executed: usize,
    pub steps_failed: usize,
    pub evaluations: EvaluationSummary,
    pub tool_usage: HashMap<String, usize>,
    /// Where `tool_usage` came from: `"workflow_runs"`.
    pub tool_usage_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastRun {
    pub session_id: String,
    pub goal: String,
    pub status: String,
    pub ts_unix: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvaluationSummary {
    pub runs: usize,
    pub successes: usize,
    /// None when no evaluation has ever been recorded.
    pub success_rate: Option<f64>,
    pub total_cost_usd: f64,
    pub avg_cost_usd: Option<f64>,
    pub avg_latency_ms: Option<f64>,
    pub by_provider: Vec<ProviderUsage>,
}

impl MonitorSummary {
    /// True when no evaluation has ever been recorded — callers show
    /// "no data yet" instead of 0% / $0.00 as if they were measured.
    pub fn evaluations_empty(&self) -> bool {
        self.evaluations.runs == 0
    }
}

/// Compute the summary for a data directory. Missing files are
/// treated as empty, not as errors — a fresh install has no history.
pub fn summarize(data_dir: &Path) -> Result<MonitorSummary> {
    let mut sessions_total = 0usize;
    let mut sessions_by_status: HashMap<String, usize> = HashMap::new();
    let mut last_run: Option<LastRun> = None;
    if let Ok(store) = SessionStore::open(&data_dir.join("sessions.db")) {
        if let Ok(list) = store.list(1000) {
            sessions_total = list.len();
            for s in &list {
                let key = serde_json::to_string(&s.status)
                    .unwrap_or_else(|_| "\"unknown\"".to_string())
                    .trim_matches('"')
                    .to_string();
                *sessions_by_status.entry(key).or_insert(0) += 1;
            }
            if let Some(s) = list.first() {
                last_run = Some(LastRun {
                    session_id: s.id.clone(),
                    goal: s.goal.clone(),
                    status: serde_json::to_string(&s.status)
                        .unwrap_or_else(|_| "\"unknown\"".to_string())
                        .trim_matches('"')
                        .to_string(),
                    ts_unix: s.created_unix,
                });
            }
        }
    }

    let mut event_counts: HashMap<String, usize> = HashMap::new();
    if let Ok(journal) = EventJournal::new(data_dir) {
        if let Ok(counts) = journal.counts_by_kind() {
            event_counts = counts;
        }
    }
    let steps_executed = event_counts.get("StepCompleted").copied().unwrap_or(0)
        + event_counts.get("StepFailed").copied().unwrap_or(0);
    let steps_failed = event_counts.get("StepFailed").copied().unwrap_or(0);

    let mut evaluations = EvaluationSummary::default();
    if let Ok(memory) = MemoryStore::open(&data_dir.join("memory.db")) {
        if let Ok(rows) = memory.list_evaluations(10000) {
            evaluations.runs = rows.len();
            evaluations.successes = rows.iter().filter(|r| r.success).count();
            evaluations.total_cost_usd = rows.iter().map(|r| r.cost_usd).sum();
            if !rows.is_empty() {
                evaluations.success_rate = Some(evaluations.successes as f64 / rows.len() as f64);
                evaluations.avg_cost_usd = Some(evaluations.total_cost_usd / rows.len() as f64);
                evaluations.avg_latency_ms =
                    Some(rows.iter().map(|r| r.latency_ms).sum::<i64>() as f64 / rows.len() as f64);
            }
            let mut by_provider: HashMap<String, Vec<&dream_memory::EvaluationRow>> =
                HashMap::new();
            for row in &rows {
                by_provider
                    .entry(
                        row.provider
                            .clone()
                            .unwrap_or_else(|| "unknown".to_string()),
                    )
                    .or_default()
                    .push(row);
            }
            let mut providers: Vec<ProviderUsage> = by_provider
                .into_iter()
                .map(|(provider, rows)| {
                    let runs = rows.len();
                    let successes = rows.iter().filter(|r| r.success).count();
                    let total_cost_usd = rows.iter().map(|r| r.cost_usd).sum();
                    let avg_latency_ms = if runs > 0 {
                        rows.iter().map(|r| r.latency_ms).sum::<i64>() as f64 / runs as f64
                    } else {
                        0.0
                    };
                    ProviderUsage {
                        provider,
                        runs,
                        successes,
                        total_cost_usd,
                        avg_latency_ms,
                    }
                })
                .collect();
            providers.sort_by_key(|a| std::cmp::Reverse(a.runs));
            evaluations.by_provider = providers;
        }
    }

    let tool_usage = tool_usage_from_workflow_runs(data_dir);

    Ok(MonitorSummary {
        sessions_total,
        sessions_by_status,
        last_run,
        event_counts,
        steps_executed,
        steps_failed,
        evaluations,
        tool_usage,
        tool_usage_source: "workflow_runs".to_string(),
    })
}

/// Count tool steps from workflow run reports on disk. A report
/// step of kind `tool` contributes one call for the tool named in
/// its label (`"tool <name>"`).
fn tool_usage_from_workflow_runs(data_dir: &Path) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let runs_dir = data_dir.join("workflows").join("runs");
    let Ok(entries) = std::fs::read_dir(&runs_dir) else {
        return counts;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let Ok(report) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(steps) = report.get("steps").and_then(|s| s.as_array()) {
            for step in steps {
                if step.get("kind").and_then(|k| k.as_str()) != Some("tool") {
                    continue;
                }
                if let Some(label) = step.get("label").and_then(|l| l.as_str()) {
                    if let Some(name) = label.strip_prefix("tool ") {
                        *counts.entry(name.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    counts
}

/// One-line human-readable rendering for `dream monitor`.
pub fn render_text(summary: &MonitorSummary) -> String {
    let mut out = String::new();
    out.push_str("Dream Agent — monitor\n");
    out.push_str(&format!("Sessions: {}\n", summary.sessions_total));
    let mut statuses: Vec<(&String, &usize)> = summary.sessions_by_status.iter().collect();
    statuses.sort();
    for (status, count) in statuses {
        out.push_str(&format!("  {}: {}\n", status, count));
    }
    match &summary.last_run {
        Some(last) => out.push_str(&format!(
            "Last run: {} [{}] — {}\n",
            last.session_id, last.status, last.goal
        )),
        None => out.push_str("Last run: none yet\n"),
    }
    out.push_str(&format!(
        "Steps executed: {} (failed: {})\n",
        summary.steps_executed, summary.steps_failed
    ));
    if summary.evaluations_empty() {
        out.push_str("Evaluations: no data yet (no Lab history recorded)\n");
    } else {
        let ev = &summary.evaluations;
        out.push_str(&format!(
            "Evaluations: {} run(s), {:.0}% success, total cost ${:.4}, avg cost ${:.4}, avg latency {:.0} ms\n",
            ev.runs,
            ev.success_rate.unwrap_or(0.0) * 100.0,
            ev.total_cost_usd,
            ev.avg_cost_usd.unwrap_or(0.0),
            ev.avg_latency_ms.unwrap_or(0.0),
        ));
        for p in &ev.by_provider {
            out.push_str(&format!(
                "  provider {}: {} run(s), {} success(es), ${:.4}\n",
                p.provider, p.runs, p.successes, p.total_cost_usd
            ));
        }
    }
    if summary.tool_usage.is_empty() {
        out.push_str("Tool usage: no workflow runs recorded yet (source: workflow runs)\n");
    } else {
        out.push_str("Tool usage (from workflow runs):\n");
        let mut tools: Vec<(&String, &usize)> = summary.tool_usage.iter().collect();
        tools.sort_by(|a, b| b.1.cmp(a.1));
        for (tool, count) in tools {
            out.push_str(&format!("  {}: {}\n", tool, count));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use dream_events::{Event, EventKind};
    use std::path::PathBuf;

    fn tmpdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dream-monitor-{}-{}",
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn empty_data_dir_summarizes_as_no_data() {
        let dir = tmpdir("empty");
        let s = summarize(&dir).unwrap();
        assert_eq!(s.sessions_total, 0);
        assert!(s.last_run.is_none());
        assert!(s.evaluations_empty());
        assert!(s.tool_usage.is_empty());
        assert_eq!(s.tool_usage_source, "workflow_runs");
        assert!(render_text(&s).contains("no data yet"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sessions_and_events_are_counted() {
        let dir = tmpdir("sess");
        let store = SessionStore::open(&dir.join("sessions.db")).unwrap();
        let session = dream_sessions::new_session("test goal", "autonomous");
        store.create(&session).unwrap();
        store
            .set_status(&session.id, dream_sessions::SessionStatus::Completed, None)
            .unwrap();
        let journal = EventJournal::new(&dir).unwrap();
        journal
            .append(&Event::new(
                &session.id,
                EventKind::StepCompleted,
                "runtime",
                "did a step",
            ))
            .unwrap();
        journal
            .append(&Event::new(
                &session.id,
                EventKind::StepFailed,
                "runtime",
                "a step failed",
            ))
            .unwrap();
        let s = summarize(&dir).unwrap();
        assert_eq!(s.sessions_total, 1);
        assert_eq!(*s.sessions_by_status.get("completed").unwrap(), 1);
        assert_eq!(s.steps_executed, 2);
        assert_eq!(s.steps_failed, 1);
        assert_eq!(s.last_run.as_ref().unwrap().goal, "test goal");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn evaluations_aggregate_cost_and_providers() {
        let dir = tmpdir("eval");
        let memory = MemoryStore::open(&dir.join("memory.db")).unwrap();
        for (provider, success, cost) in [
            (Some("demo".to_string()), true, 0.01),
            (Some("demo".to_string()), false, 0.02),
            (Some("ollama".to_string()), true, 0.0),
        ] {
            memory
                .record_evaluation(&dream_memory::EvaluationRow {
                    session_id: "s1".to_string(),
                    task: "t".to_string(),
                    provider,
                    success,
                    cost_usd: cost,
                    latency_ms: 100,
                    error_class: None,
                    recovery: None,
                    steps: 2,
                    evidence_count: 1,
                    ts_unix: 0,
                })
                .unwrap();
        }
        let s = summarize(&dir).unwrap();
        assert_eq!(s.evaluations.runs, 3);
        assert_eq!(s.evaluations.successes, 2);
        assert!((s.evaluations.total_cost_usd - 0.03).abs() < 1e-9);
        assert_eq!(s.evaluations.by_provider.len(), 2);
        assert_eq!(s.evaluations.by_provider[0].provider, "demo");
        assert!(render_text(&s).contains("67% success"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_usage_comes_from_workflow_run_reports() {
        let dir = tmpdir("tools");
        let runs = dir.join("workflows").join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::write(
            runs.join("wfrun_1.json"),
            r#"{"run_id":"wfrun_1","workflow":"w","success":true,"steps":[
                {"id":"a","kind":"tool","label":"tool calculator","success":true,"skipped":false,"output":"","evidence_count":0},
                {"id":"b","kind":"tool","label":"tool calculator","success":true,"skipped":false,"output":"","evidence_count":0},
                {"id":"c","kind":"skill","label":"skill x","success":true,"skipped":false,"output":"","evidence_count":0}
            ]}"#,
        )
        .unwrap();
        std::fs::write(runs.join("corrupt.json"), "{not json").unwrap();
        let s = summarize(&dir).unwrap();
        assert_eq!(*s.tool_usage.get("calculator").unwrap(), 2);
        assert!(!s.tool_usage.contains_key("skill"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_journal_does_not_break_summary() {
        let dir = tmpdir("corrupt");
        std::fs::write(dir.join("events.jsonl"), "{bad line\n").unwrap();
        let s = summarize(&dir).unwrap();
        assert_eq!(s.steps_executed, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
