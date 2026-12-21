//! `dream-benchmarks` — the public, reproducible benchmark suite
//! (Phase 8, System 20).
//!
//! The suite is a **fixed task set**: the same ten tasks, run the
//! same way, every time. Each task runs against the real subsystems
//! with the **Demo provider** (offline, no API key) and local tools,
//! in a fresh temporary workspace, and records `success`,
//! `latency_ms` and `evidence_count` — never an invented number.
//!
//! Two execution methods exist, and every result says which one it
//! used, because they measure different things:
//!
//! * `agent-run` — the task is handed to the agent loop as a goal
//!   (`AgentRuntime::run`), exactly like `dream run`. This measures
//!   end-to-end agent behaviour, including the keyword planner.
//! * `subsystem` — the task drives the subsystem the agent would
//!   use (tool registry, workflow runner, Lua executor, memory
//!   store, creative studio, analysis, orchestrator) directly, with
//!   the same inputs the agent would pass. This measures the
//!   subsystem's reliability without the planner in the middle.
//!
//! Results are written as JSON to `benchmarks/results/<date>.json`
//! (see `docs/BENCHMARKS.md`). The suite compares Dream Agent
//! against its own past runs only — it never claims to beat, or
//! even to have measured, any other agent.

pub mod runner;

pub use runner::run_suite;

use serde::{Deserialize, Serialize};

/// How a task is executed (see the module docs — the method is part
/// of the result, so a reader can tell what was measured).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    /// Handed to the agent loop as a goal (`dream run` behaviour).
    AgentRun,
    /// Driven through the subsystem directly (same inputs the agent
    /// would pass).
    Subsystem,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::AgentRun => "agent-run",
            Method::Subsystem => "subsystem",
        }
    }
}

/// One fixed benchmark task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkTask {
    /// Stable id, e.g. `file-creation`.
    pub id: &'static str,
    /// Short name.
    pub name: &'static str,
    /// What subsystem this exercises, e.g. `filesystem`.
    pub category: &'static str,
    /// How it is executed.
    pub method: Method,
    /// The goal (agent-run tasks) or a description of the driven
    /// steps (subsystem tasks).
    pub goal: &'static str,
    /// How success is verified, independently of the run's own
    /// status — the verifier inspects the workspace afterwards.
    pub verification: &'static str,
}

/// The fixed task set. Ten tasks, covering the capabilities the
/// roadmap promises. The order is the run order.
pub fn tasks() -> Vec<BenchmarkTask> {
    vec![
        BenchmarkTask {
            id: "file-creation",
            name: "File creation",
            category: "filesystem",
            method: Method::AgentRun,
            goal: "Create a file with a hello message",
            verification: "output.md exists in the workspace after the run, with content",
        },
        BenchmarkTask {
            id: "research",
            name: "Research",
            category: "research",
            method: Method::AgentRun,
            goal: "Research the Rust programming language and create a file",
            verification: "a research/*.md report exists with at least one source",
        },
        BenchmarkTask {
            id: "code-fix",
            name: "Code fix",
            category: "testing",
            method: Method::Subsystem,
            goal: "Fix the add() function in a seeded Rust crate (it subtracts instead of adding) and prove it with cargo test",
            verification: "test_run fails before the fix, passes after it (0 failed, >=1 passed)",
        },
        BenchmarkTask {
            id: "workflow-run",
            name: "Workflow run",
            category: "workflows",
            method: Method::Subsystem,
            goal: "Run a two-step workflow (write summary.md, then read it back)",
            verification: "workflow report success=true and summary.md exists",
        },
        BenchmarkTask {
            id: "skill-run",
            name: "Skill run",
            category: "skills",
            method: Method::Subsystem,
            goal: "Run the bundled workspace_stats Lua skill in the workspace",
            verification: "skill returns success=true with a file count matching the workspace",
        },
        BenchmarkTask {
            id: "memory-recall",
            name: "Memory recall",
            category: "memory",
            method: Method::Subsystem,
            goal: "Store a fact in memory, then recall it with ranked search",
            verification: "ranked search for the marker returns the stored fact",
        },
        BenchmarkTask {
            id: "git-operation",
            name: "Git operation",
            category: "git",
            method: Method::Subsystem,
            goal: "Commit a new file in a fresh git repository with the git tools",
            verification: "git log contains the commit message",
        },
        BenchmarkTask {
            id: "analysis",
            name: "Data analysis",
            category: "analysis",
            method: Method::Subsystem,
            goal: "Analyse a CSV with values 1..10 and report the mean",
            verification: "computed mean is exactly 5.5 over 10 rows",
        },
        BenchmarkTask {
            id: "slides-creation",
            name: "Slides creation",
            category: "creative",
            method: Method::Subsystem,
            goal: "Build an HTML slide deck about the Rust programming language from live research",
            verification: "slides HTML file exists and contains at least one <section>",
        },
        BenchmarkTask {
            id: "team-run",
            name: "Team run",
            category: "orchestration",
            method: Method::Subsystem,
            goal: "Delegate a file-creation plan across a Planner/Researcher/Coder/Reviewer team and pass a message between agents",
            verification: "Coordinator delegation covers >=3 roles and the message is delivered",
        },
    ]
}

/// The measured result of one task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskResult {
    pub id: String,
    pub name: String,
    pub category: String,
    pub method: String,
    pub success: bool,
    /// Wall-clock latency of the task in milliseconds.
    pub latency_ms: u64,
    /// Evidence items the run produced (steps' evidence, files
    /// written, or 0 when the subsystem does not count evidence).
    pub evidence_count: usize,
    /// Steps the agent loop or workflow executed (0 for subsystem
    /// tasks that do not have steps).
    pub steps: usize,
    /// Failure reason, when `success` is false. Never empty on
    /// failure: a silent failure is a bug in the harness.
    pub error: Option<String>,
    /// What the independent verifier found.
    pub verified: bool,
    pub verification_detail: String,
}

/// One full suite run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkReport {
    /// Dream Agent version that ran the suite.
    pub version: String,
    /// UTC date the suite ran, `YYYY-MM-DD`.
    pub date: String,
    /// Provider used for every provider-backed step.
    pub provider: String,
    /// Host facts, so a reader can judge comparability.
    pub host_os: String,
    pub rustc_version: String,
    pub tasks: Vec<TaskResult>,
    pub passed: usize,
    pub total: usize,
    pub total_ms: u64,
}

impl BenchmarkReport {
    pub fn new(version: &str, date: &str, provider: &str, rustc_version: &str) -> Self {
        Self {
            version: version.into(),
            date: date.into(),
            provider: provider.into(),
            host_os: std::env::consts::OS.into(),
            rustc_version: rustc_version.into(),
            tasks: Vec::new(),
            passed: 0,
            total: 0,
            total_ms: 0,
        }
    }

    /// Recompute the totals from the task list (call after pushing
    /// results).
    pub fn finalize(&mut self) {
        self.total = self.tasks.len();
        self.passed = self.tasks.iter().filter(|t| t.success).count();
        self.total_ms = self.tasks.iter().map(|t| t.latency_ms).sum();
    }

    /// Success rate over the tasks that ran, 0.0–1.0.
    pub fn success_rate(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        self.passed as f64 / self.total as f64
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// One-line summary for the terminal.
    pub fn summary_line(&self) -> String {
        format!(
            "benchmark {} ({}): {}/{} passed ({:.0}%), {} ms total, provider {}",
            self.date,
            self.version,
            self.passed,
            self.total,
            self.success_rate() * 100.0,
            self.total_ms,
            self.provider
        )
    }
}

/// Convert a Unix timestamp (seconds) to a UTC `YYYY-MM-DD` date.
/// Pure arithmetic (Howard Hinnant's civil-from-days algorithm) —
/// no date library is pulled in for one string.
pub fn date_string(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", year, month, day)
}

/// Today's UTC date as `YYYY-MM-DD`.
pub fn today_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    date_string(secs)
}

/// Default results path for a run: `benchmarks/results/<date>.json`
/// under `base_dir` (the repository root when run from there).
pub fn default_results_path(base_dir: &std::path::Path, date: &str) -> std::path::PathBuf {
    base_dir
        .join("benchmarks")
        .join("results")
        .join(format!("{}.json", date))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_set_has_ten_tasks_with_unique_ids() {
        let tasks = tasks();
        assert_eq!(tasks.len(), 10);
        let mut ids: Vec<&str> = tasks.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 10, "task ids must be unique");
        for t in &tasks {
            assert!(!t.goal.is_empty(), "{} has no goal", t.id);
            assert!(!t.verification.is_empty(), "{} has no verification", t.id);
        }
    }

    #[test]
    fn task_set_covers_the_required_categories() {
        let tasks = tasks();
        for want in [
            "file-creation",
            "research",
            "code-fix",
            "workflow-run",
            "skill-run",
            "memory-recall",
            "git-operation",
            "analysis",
            "slides-creation",
            "team-run",
        ] {
            assert!(tasks.iter().any(|t| t.id == want), "missing task {}", want);
        }
        assert!(tasks.iter().any(|t| t.method == Method::AgentRun));
        assert!(tasks.iter().any(|t| t.method == Method::Subsystem));
    }

    #[test]
    fn date_string_converts_known_timestamps() {
        // 2026-11-28 00:00:00 UTC = 1795881600.
        assert_eq!(date_string(1795881600), "2026-11-28");
        assert_eq!(date_string(0), "1970-01-01");
        assert_eq!(date_string(1704067200), "2024-01-01");
    }

    #[test]
    fn today_string_is_well_formed() {
        let today = today_string();
        assert_eq!(today.len(), 10);
        assert_eq!(&today[4..5], "-");
        assert_eq!(&today[7..8], "-");
    }

    #[test]
    fn default_results_path_nests_by_date() {
        let p = default_results_path(std::path::Path::new("/repo"), "2026-11-28");
        assert_eq!(
            p,
            std::path::Path::new("/repo/benchmarks/results/2026-11-28.json")
        );
    }

    #[test]
    fn report_finalize_counts_passes_and_latency() {
        let mut report = BenchmarkReport::new("1.0.0", "2026-11-28", "demo", "rustc 1.100.1");
        report.tasks.push(TaskResult {
            id: "a".into(),
            name: "A".into(),
            category: "x".into(),
            method: "agent-run".into(),
            success: true,
            latency_ms: 100,
            evidence_count: 3,
            steps: 2,
            error: None,
            verified: true,
            verification_detail: "ok".into(),
        });
        report.tasks.push(TaskResult {
            id: "b".into(),
            name: "B".into(),
            category: "x".into(),
            method: "subsystem".into(),
            success: false,
            latency_ms: 50,
            evidence_count: 0,
            steps: 0,
            error: Some("boom".into()),
            verified: false,
            verification_detail: "missing".into(),
        });
        report.finalize();
        assert_eq!(report.total, 2);
        assert_eq!(report.passed, 1);
        assert_eq!(report.total_ms, 150);
        assert!((report.success_rate() - 0.5).abs() < f64::EPSILON);
        assert!(report.summary_line().contains("1/2 passed"));
        let json = report.to_json();
        assert!(json.contains("\"passed\": 1"));
    }

    #[test]
    fn empty_report_has_zero_success_rate() {
        let report = BenchmarkReport::new("1.0.0", "2026-11-28", "demo", "rustc 1.100.1");
        assert_eq!(report.success_rate(), 0.0);
    }
}
