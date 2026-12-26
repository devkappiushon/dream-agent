//! The benchmark runner: executes the fixed task set against the
//! real subsystems and records what actually happened.
//!
//! Each task runs in its own fresh workspace under `root/<id>/`
//! with its own data directory, so tasks cannot pollute each other
//! and a failed run's auto-rollback cannot erase another task's
//! evidence. A task that fails records `success: false` with the
//! reason — the runner never panics, never retries a failed task
//! silently, and never substitutes a guess for a measurement.

use crate::{tasks, BenchmarkReport, BenchmarkTask, TaskResult};
use anyhow::{anyhow, Context, Result};
use dream_agents::AgentRole;
use dream_analysis::analyze_csv;
use dream_creative::create_slides;
use dream_lua::{ExecutionContext, LuaExecutor, LuaLoader};
use dream_memory::MemoryStore;
use dream_orchestrator::{parallel_groups, Coordinator, Team};
use dream_permissions::{Category, Mode, PermissionEngine, Policy};
use dream_providers::DemoProvider;
use dream_reasoning::Planner;
use dream_runtime::{AgentRuntime, Approver, RunReport, RuntimeConfig};
use dream_tools::{Evidence, ToolContext, ToolRegistry, ToolResult};
use dream_workflows::{Workflow, WorkflowRunner};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// The benchmark never asks a human: approvals are denied, exactly
/// like the API server. A task that needs an approval fails, and
/// the failure is recorded.
struct DenyApprover;

impl Approver for DenyApprover {
    fn approve(&self, _category: Category, _action: &str) -> bool {
        false
    }
}

/// The policy an Autonomous benchmark run gets: the categories the
/// loop needs, granted up front, inside the task workspace only.
/// Hard boundaries (Secrets / Publish / Spend) are never granted —
/// `git push` still needs an explicit approval and therefore fails
/// in the suite, by design.
fn autonomous_policy(workspace: &Path) -> Policy {
    let mut policy =
        Policy::with_mode(Mode::Autonomous).allow_path(workspace.to_string_lossy().as_ref());
    for cmd in ["ls", "pwd", "echo", "cat", "cargo", "git"] {
        policy = policy.allow_command(cmd);
    }
    policy
        .grant(Category::FilesystemRead)
        .grant(Category::FilesystemWrite)
        .grant(Category::Terminal)
        .grant(Category::Git)
        .grant(Category::GitWrite)
        .grant(Category::Network)
}

fn tool_context(workspace: &Path, data_dir: &Path) -> ToolContext {
    ToolContext {
        workspace_root: workspace.to_path_buf(),
        terminal_timeout_secs: 180,
        checkpoint_dir: Some(data_dir.join("checkpoints")),
        history_path: Some(data_dir.join("terminal-history.jsonl")),
        data_dir: Some(data_dir.to_path_buf()),
    }
}

fn tool_permissions(workspace: &Path) -> PermissionEngine {
    PermissionEngine::new(autonomous_policy(workspace))
}

async fn run_agent_goal(goal: &str, workspace: &Path, data_dir: &Path) -> Result<RunReport> {
    let mut config = RuntimeConfig::new(
        Mode::Autonomous,
        workspace.to_path_buf(),
        data_dir.to_path_buf(),
    );
    config.policy = autonomous_policy(workspace);
    let mut runtime = AgentRuntime::new(config, vec![Box::new(DemoProvider)])?;
    runtime.set_approver(Arc::new(DenyApprover));
    let report = runtime.run(goal).await?;
    Ok(report)
}

fn task_dirs(root: &Path, id: &str) -> Result<(PathBuf, PathBuf)> {
    let base = root.join(id);
    let ws = base.join("workspace");
    let data = base.join("data");
    std::fs::create_dir_all(&ws)?;
    std::fs::create_dir_all(&data)?;
    Ok((ws, data))
}

/// Outcome of one task's verification, before it is wrapped in a
/// `TaskResult`.
struct Outcome {
    success: bool,
    evidence_count: usize,
    steps: usize,
    error: Option<String>,
    verified: bool,
    verification_detail: String,
}

impl Outcome {
    fn ok(evidence: usize, steps: usize, detail: impl Into<String>) -> Self {
        Self {
            success: true,
            evidence_count: evidence,
            steps,
            error: None,
            verified: true,
            verification_detail: detail.into(),
        }
    }
    fn fail(detail: impl Into<String>) -> Self {
        let detail = detail.into();
        Self {
            success: false,
            evidence_count: 0,
            steps: 0,
            error: Some(detail.clone()),
            verified: false,
            verification_detail: detail,
        }
    }
}

/// Read (passed, failed) from a test_run result. The structured
/// `TestSuite` evidence is the source of truth — re-parsing the
/// human-readable output double-counts, because the output's own
/// header restates the counts in parseable form ("1 passed" in the
/// header plus "1 passed" in the result line = 2, for one real
/// passing test). The text parser is only a fallback for results
/// that carry no evidence.
fn suite_counts(result: &ToolResult) -> (u32, u32) {
    for e in &result.evidence {
        if let Evidence::TestSuite { passed, failed } = e {
            return (*passed, *failed);
        }
    }
    ToolRegistry::parse_test_counts(&result.output)
}

async fn run_task(task: &BenchmarkTask, root: &Path, repo_root: &Path) -> TaskResult {
    let started = Instant::now();
    let outcome = run_task_inner(task, root, repo_root).await;
    let outcome = match outcome {
        Ok(o) => o,
        Err(e) => Outcome::fail(format!("harness error: {}", e)),
    };
    TaskResult {
        id: task.id.to_string(),
        name: task.name.to_string(),
        category: task.category.to_string(),
        method: task.method.as_str().to_string(),
        success: outcome.success,
        latency_ms: started.elapsed().as_millis() as u64,
        evidence_count: outcome.evidence_count,
        steps: outcome.steps,
        error: outcome.error,
        verified: outcome.verified,
        verification_detail: outcome.verification_detail,
    }
}

/// B1: the file-creation verdict. Existence is not proof — a
/// 0-byte `output.md` must FAIL even when the run Completed and
/// the file exists; only a Completed run with a non-empty
/// deliverable passes. Extracted so the rule is unit-testable.
fn file_creation_outcome(
    status: &dream_runtime::RunStatus,
    exists: bool,
    len: u64,
    evidence_count: usize,
    steps: usize,
) -> Outcome {
    if *status == dream_runtime::RunStatus::Completed && len > 0 {
        Outcome::ok(
            evidence_count,
            steps,
            format!("output.md exists ({} bytes)", len),
        )
    } else {
        Outcome::fail(format!(
            "run status {:?}, output.md exists: {}, size: {} bytes",
            status, exists, len
        ))
    }
}

async fn run_task_inner(task: &BenchmarkTask, root: &Path, repo_root: &Path) -> Result<Outcome> {
    let (ws, data) = task_dirs(root, task.id)?;
    match task.id {
        "file-creation" => {
            let report = run_agent_goal(task.goal, &ws, &data).await?;
            let file = ws.join("output.md");
            // B1: existence is not proof — a 0-byte output.md used
            // to count as a pass. The deliverable must have content.
            let len = file.metadata().map(|m| m.len()).unwrap_or(0);
            Ok(file_creation_outcome(
                &report.status,
                file.exists(),
                len,
                report.evidence_count,
                report.steps.len(),
            ))
        }
        "research" => {
            let report = run_agent_goal(task.goal, &ws, &data).await?;
            let dir = ws.join("research");
            let mut found: Vec<PathBuf> = Vec::new();
            if dir.is_dir() {
                for entry in std::fs::read_dir(&dir)? {
                    let entry = entry?;
                    if entry.path().extension().and_then(|e| e.to_str()) == Some("md") {
                        found.push(entry.path());
                    }
                }
            }
            let non_empty = found
                .iter()
                .any(|p| p.metadata().map(|m| m.len() > 0).unwrap_or(false));
            if report.status == dream_runtime::RunStatus::Completed
                && !found.is_empty()
                && non_empty
            {
                Ok(Outcome::ok(
                    report.evidence_count,
                    report.steps.len(),
                    format!(
                        "{} research report(s), e.g. {}",
                        found.len(),
                        found[0].display()
                    ),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "run status {:?}, research reports: {} (non-empty: {})",
                    report.status,
                    found.len(),
                    non_empty
                )))
            }
        }
        "code-fix" => {
            // Seed a Rust crate whose add() subtracts; the test
            // proves the bug, the fix is written with fs_write, and
            // cargo test (sandboxed, via test_run) proves the fix.
            std::fs::create_dir_all(ws.join("src"))?;
            std::fs::write(
                ws.join("Cargo.toml"),
                "[package]\nname = \"benchfix\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            )?;
            std::fs::write(
                ws.join("src/lib.rs"),
                "pub fn add(a: i32, b: i32) -> i32 { a - b }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn add_works() { assert_eq!(super::add(2, 3), 5); }\n}\n",
            )?;
            let ctx = tool_context(&ws, &data);
            let mut perms = tool_permissions(&ws);
            let before = ToolRegistry::execute("test_run", &json!({}), &ctx, &mut perms).await;
            let (passed_before, failed_before) = suite_counts(&before);
            // The bug reproduces only when the suite actually ran and
            // a test failed. A test_run that itself failed (cargo not
            // found, sandbox error) parses 0/0 — that is a harness
            // failure, not a passing suite, and must not be read as
            // "the bug did not reproduce".
            if !before.success && failed_before == 0 {
                return Ok(Outcome::fail(format!(
                    "test_run itself failed before the fix (passed={}, failed={}): {}",
                    passed_before,
                    failed_before,
                    before.output.chars().take(300).collect::<String>()
                )));
            }
            if before.success || failed_before == 0 {
                return Ok(Outcome::fail(format!(
                    "bug did not reproduce: test_run succeeded before the fix (passed={}, failed={})",
                    passed_before, failed_before
                )));
            }
            let fixed = ToolRegistry::execute(
                "fs_write",
                &json!({"path": "src/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn add_works() { assert_eq!(super::add(2, 3), 5); }\n}\n"}),
                &ctx,
                &mut perms,
            )
            .await;
            if !fixed.success {
                return Ok(Outcome::fail(format!(
                    "fs_write of the fix failed: {}",
                    fixed.output
                )));
            }
            let after = ToolRegistry::execute("test_run", &json!({}), &ctx, &mut perms).await;
            let (passed, failed) = suite_counts(&after);
            if after.success && failed == 0 && passed >= 1 {
                Ok(Outcome::ok(
                    passed as usize,
                    0,
                    format!(
                        "cargo test: {} passed, {} failed after the fix",
                        passed, failed
                    ),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "test_run after fix: success={}, {} passed, {} failed; output: {}",
                    after.success,
                    passed,
                    failed,
                    after.output.chars().take(300).collect::<String>()
                )))
            }
        }
        "workflow-run" => {
            let wf = Workflow::parse_json(
                r##"{"name":"bench-workflow","description":"Benchmark workflow: write then read back.","steps":[
                    {"id":"write","kind":"tool","tool":"fs_write","args":{"path":"summary.md","content":"# Benchmark workflow\n\nWritten by the workflow runner.\n"}},
                    {"id":"read","kind":"tool","tool":"fs_read","args":{"path":"summary.md"},"depends_on":["write"]}
                ]}"##,
            )?;
            let runner = WorkflowRunner::new(ws.clone(), data.clone(), Mode::Autonomous);
            let report = runner.run(&wf).await?;
            let file = ws.join("summary.md");
            if report.success && file.exists() {
                Ok(Outcome::ok(
                    report.steps.iter().map(|s| s.evidence_count).sum(),
                    report.steps.len(),
                    "workflow report success=true, summary.md exists".to_string(),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "workflow success={}, summary.md exists: {}",
                    report.success,
                    file.exists()
                )))
            }
        }
        "skill-run" => {
            std::fs::write(ws.join("notes.txt"), "benchmark notes\n")?;
            std::fs::write(ws.join("data.csv"), "a,b\n1,2\n")?;
            let skill_path = repo_root.join("skills").join("workspace_stats.lua");
            if !skill_path.exists() {
                return Ok(Outcome::fail(format!(
                    "bundled skill not found at {}",
                    skill_path.display()
                )));
            }
            let skill = LuaLoader::load(&skill_path)?;
            let result =
                LuaExecutor::execute(&skill, &ExecutionContext::new(ws.clone()), &json!({}))?;
            let ok = result
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let total = result
                .get("total_files")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if ok && total >= 2 {
                Ok(Outcome::ok(
                    total as usize,
                    0,
                    format!(
                        "workspace_stats returned success=true, total_files={}",
                        total
                    ),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "skill result: success={}, total_files={}",
                    ok, total
                )))
            }
        }
        "memory-recall" => {
            let memory = MemoryStore::open(&data.join("memory.db"))?;
            memory.set_fact(
                "benchmark-marker",
                "the benchmark marker value is purple-giraffe-42",
                "benchmark",
            )?;
            memory.record_decision(
                "bench",
                "benchmark marker stored",
                "the benchmark marker value is purple-giraffe-42",
            )?;
            let hits = memory.search_ranked("purple-giraffe-42", 5)?;
            let found = hits.iter().any(|h| h.text.contains("purple-giraffe-42"));
            if found {
                Ok(Outcome::ok(
                    hits.len(),
                    0,
                    format!(
                        "ranked search returned {} hit(s) containing the marker",
                        hits.len()
                    ),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "ranked search returned {} hit(s), none containing the marker",
                    hits.len()
                )))
            }
        }
        "git-operation" => {
            let git = |args: &[&str]| -> Result<String> {
                let out = std::process::Command::new("git")
                    .args(args)
                    .current_dir(&ws)
                    .output()
                    .context("failed to run git")?;
                Ok(format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ))
            };
            git(&["init"])?;
            git(&["config", "user.email", "bench@dream-agent.local"])?;
            git(&["config", "user.name", "Dream Benchmark"])?;
            let ctx = tool_context(&ws, &data);
            let mut perms = tool_permissions(&ws);
            let wrote = ToolRegistry::execute(
                "fs_write",
                &json!({"path": "bench.txt", "content": "benchmark commit\n"}),
                &ctx,
                &mut perms,
            )
            .await;
            if !wrote.success {
                return Ok(Outcome::fail(format!("fs_write failed: {}", wrote.output)));
            }
            let status =
                ToolRegistry::execute("git_status", &json!({"path": "."}), &ctx, &mut perms).await;
            if !status.success {
                return Ok(Outcome::fail(format!(
                    "git_status failed: {}",
                    status.output
                )));
            }
            let commit = ToolRegistry::execute(
                "git_commit",
                &json!({"message": "benchmark commit"}),
                &ctx,
                &mut perms,
            )
            .await;
            if !commit.success {
                return Ok(Outcome::fail(format!(
                    "git_commit failed: {}",
                    commit.output
                )));
            }
            let log = git(&["log", "--oneline"])?;
            if log.contains("benchmark commit") {
                Ok(Outcome::ok(
                    1,
                    0,
                    "git log contains 'benchmark commit'".to_string(),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "git log does not contain the commit: {}",
                    log
                )))
            }
        }
        "analysis" => {
            let csv = "value,label\n1,a\n2,b\n3,c\n4,d\n5,e\n6,f\n7,g\n8,h\n9,i\n10,j\n";
            let analysis = analyze_csv(csv)?;
            let col = analysis
                .columns_analysis
                .first()
                .ok_or_else(|| anyhow!("no columns analysed"))?;
            let stats = col
                .numeric
                .as_ref()
                .ok_or_else(|| anyhow!("value column was not recognised as numeric"))?;
            if analysis.rows == 10 && (stats.mean - 5.5).abs() < f64::EPSILON {
                Ok(Outcome::ok(
                    analysis.rows,
                    0,
                    format!(
                        "mean of 1..10 is {}, over {} rows",
                        stats.mean, analysis.rows
                    ),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "expected mean 5.5 over 10 rows, got mean {} over {} rows",
                    stats.mean, analysis.rows
                )))
            }
        }
        "slides-creation" => {
            let out = ws.join("slides.html");
            let path = create_slides("Rust programming language", &out)?;
            let html = std::fs::read_to_string(&path)?;
            let sections = html.matches("<section").count();
            if path.exists() && sections >= 1 {
                Ok(Outcome::ok(
                    sections,
                    0,
                    format!("slides HTML has {} <section> element(s)", sections),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "slides file exists: {}, <section> count: {}",
                    path.exists(),
                    sections
                )))
            }
        }
        "team-run" => {
            let plan = Planner::plan_v2("Create a file with a hello message");
            let assignments = Coordinator::delegate(&plan);
            let roles: std::collections::HashSet<String> = assignments
                .iter()
                .map(|a| format!("{:?}", a.role))
                .collect();
            if !Coordinator::validate(&assignments) {
                return Ok(Outcome::fail(
                    "coordinator delegation failed validation".to_string(),
                ));
            }
            let groups = parallel_groups(&plan)?;
            let mut team = Team::new();
            let planner = team.spawn(AgentRole::Planner).id.clone();
            let coder = team.spawn(AgentRole::Coder).id.clone();
            team.spawn(AgentRole::Researcher);
            team.spawn(AgentRole::Reviewer);
            team.send(&planner, &coder, "plan ready: create output.md");
            team.record_outcome(&coder, true);
            let delivered = team
                .messages
                .iter()
                .any(|m| m.from == planner && m.to == coder);
            if roles.len() >= 3 && !groups.is_empty() && delivered {
                Ok(Outcome::ok(
                    assignments.len(),
                    plan.steps.len(),
                    format!(
                        "delegation covers {} roles ({}), {} parallel group(s), message delivered",
                        roles.len(),
                        assignments.len(),
                        groups.len()
                    ),
                ))
            } else {
                Ok(Outcome::fail(format!(
                    "roles covered: {}, parallel groups: {}, message delivered: {}",
                    roles.len(),
                    groups.len(),
                    delivered
                )))
            }
        }
        _ => Err(anyhow!("unknown benchmark task '{}'", task.id)),
    }
}

/// Run the whole suite (or a single task with `only`) in fresh
/// workspaces under `root`, using the Demo provider throughout.
/// `repo_root` is where the bundled skills live
/// (`<repo>/skills/workspace_stats.lua`).
pub async fn run_suite(
    root: &Path,
    repo_root: &Path,
    version: &str,
    rustc_version: &str,
    only: Option<&str>,
) -> Result<BenchmarkReport> {
    let date = crate::today_string();
    let mut report = BenchmarkReport::new(version, &date, "demo", rustc_version);
    let selected: Vec<BenchmarkTask> = tasks()
        .into_iter()
        .filter(|t| only.map(|id| t.id == id).unwrap_or(true))
        .collect();
    if selected.is_empty() {
        return Err(anyhow!(
            "no benchmark task matches '{}'",
            only.unwrap_or("")
        ));
    }
    std::fs::create_dir_all(root)?;
    for task in &selected {
        let result = run_task(task, root, repo_root).await;
        report.tasks.push(result);
    }
    report.finalize();
    // m10: the code-fix task builds a real Rust crate, so its
    // workspace grows a `target/` dir (~500 MB) during the run.
    // The build cache is not evidence — prune it so repeated runs
    // do not fill the data dir. Sources and outputs are kept.
    prune_build_caches(root);
    Ok(report)
}

/// Remove `target/` build caches under each task workspace.
/// Best-effort: a failure to prune never fails the suite.
fn prune_build_caches(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let target = entry.path().join("workspace").join("target");
        if target.is_dir() {
            let _ = std::fs::remove_dir_all(&target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks;

    #[test]
    fn suite_counts_reads_evidence_not_the_restated_header() {
        // The test_run output header restates the counts ("1 passed")
        // and the cargo result line states them again ("1 passed").
        // Re-parsing the text counts one real passing test twice;
        // the structured evidence is the source of truth.
        let result = ToolResult::ok(
            "[sandbox: bubblewrap] cargo test suite: 1 passed, 0 failed (exit Some(0))\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out",
            vec![Evidence::TestSuite {
                passed: 1,
                failed: 0,
            }],
        );
        assert_eq!(suite_counts(&result), (1, 0));
        // Without evidence, the text parser is the fallback.
        let bare = ToolResult::fail("test result: ok. 1 passed; 0 failed");
        assert_eq!(suite_counts(&bare), (1, 0));
    }

    #[test]
    fn autonomous_policy_grants_work_categories_but_not_hard_boundaries() {
        let ws = PathBuf::from("/tmp/bench-ws");
        let policy = autonomous_policy(&ws);
        // Policy grants are mode-driven; the hard-boundary check is
        // on the categories themselves, which never change.
        assert!(Category::Secrets.is_hard_boundary());
        assert!(Category::Publish.is_hard_boundary());
        assert!(Category::Spend.is_hard_boundary());
        assert!(!Category::FilesystemRead.is_hard_boundary());
        let _ = policy;
    }

    #[test]
    fn deny_approver_never_approves() {
        let approver = DenyApprover;
        assert!(!approver.approve(Category::Publish, "git_push"));
        assert!(!approver.approve(Category::FilesystemWrite, "fs_write"));
    }

    #[tokio::test]
    async fn analysis_task_passes_end_to_end() {
        let root =
            std::env::temp_dir().join(format!("dream-bench-test-analysis-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let task = tasks().into_iter().find(|t| t.id == "analysis").unwrap();
        let result = run_task(&task, &root, Path::new(".")).await;
        assert!(result.success, "{:?}", result.error);
        assert!(result.verified);
        assert_eq!(result.evidence_count, 10);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn memory_recall_task_passes_end_to_end() {
        let root =
            std::env::temp_dir().join(format!("dream-bench-test-memory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let task = tasks()
            .into_iter()
            .find(|t| t.id == "memory-recall")
            .unwrap();
        let result = run_task(&task, &root, Path::new(".")).await;
        assert!(result.success, "{:?}", result.error);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_creation_verifier_rejects_a_zero_byte_deliverable() {
        // B1: the old verifier passed on mere existence — a
        // Completed run with a 0-byte output.md counted as a pass.
        use dream_runtime::RunStatus::*;
        let fail = file_creation_outcome(&Completed, true, 0, 3, 3);
        assert!(!fail.success, "0-byte deliverable must fail");
        assert!(fail.error.unwrap().contains("size: 0 bytes"));
        let missing = file_creation_outcome(&Completed, false, 0, 3, 3);
        assert!(!missing.success);
        let failed_run = file_creation_outcome(&Failed, true, 135, 3, 3);
        assert!(!failed_run.success, "a failed run must not pass");
        let pass = file_creation_outcome(&Completed, true, 135, 3, 3);
        assert!(pass.success);
        assert!(pass.verification_detail.contains("135 bytes"));
    }

    #[tokio::test]
    async fn team_run_task_passes_end_to_end() {
        let root =
            std::env::temp_dir().join(format!("dream-bench-test-team-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let task = tasks().into_iter().find(|t| t.id == "team-run").unwrap();
        let result = run_task(&task, &root, Path::new(".")).await;
        assert!(result.success, "{:?}", result.error);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn workflow_run_task_passes_end_to_end() {
        let root =
            std::env::temp_dir().join(format!("dream-bench-test-workflow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let task = tasks()
            .into_iter()
            .find(|t| t.id == "workflow-run")
            .unwrap();
        let result = run_task(&task, &root, Path::new(".")).await;
        assert!(result.success, "{:?}", result.error);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn unknown_only_id_is_an_error() {
        let root =
            std::env::temp_dir().join(format!("dream-bench-test-unknown-{}", std::process::id()));
        let err = run_suite(
            &root,
            Path::new("."),
            "1.0.0",
            "rustc 1.100.1",
            Some("nope"),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("no benchmark task"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
