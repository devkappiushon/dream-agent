//! `dream-workflows` — visual workflow editor backend (Phase 6, System 11/19).
//!
//! A workflow is a JSON list of steps, each step a tool call, a skill
//! run, a research task, or a full agent run (`run`) / team run
//! (`team`), with `depends_on` dependencies. Steps execute in
//! topological order (Kahn's algorithm; a cycle is a validation
//! error, never an infinite loop), dependents of a failed step are
//! skipped, and a checkpoint is taken before the run so a failed
//! workflow can be rolled back (Phase 2 checkpoints). Every step
//! records its evidence in the run report, written to
//! `<data_dir>/workflows/runs/<run_id>.json`, and the run is recorded
//! in the event journal and in memory (`record_workflow`).
//!
//! Format (JSON — no YAML dependency in this workspace):
//!
//! ```json
//! {
//!   "name": "research-then-write",
//!   "description": "Research a topic, then write a summary file.",
//!   "steps": [
//!     { "id": "research", "kind": "research", "topic": "Rust async programming", "depth": "quick" },
//!     { "id": "write", "kind": "tool", "tool": "fs_write",
//!       "args": { "path": "summary.md", "content": "See research/rust-async-programming.md" },
//!       "depends_on": ["research"] }
//!   ]
//! }
//! ```
//!
//! Step kinds: `tool` (needs `tool` + optional `args`), `skill`
//! (needs `name`), `research` (needs `topic`, optional `depth`),
//! `run` / `team` (need `goal`). Unknown tools and missing skill
//! names are validation errors at `validate` time, not surprises at
//! run time.

use anyhow::{anyhow, Result};
use dream_checkpoints::CheckpointStore;
use dream_events::{Event, EventJournal, EventKind};
use dream_memory::MemoryStore;
use dream_permissions::{Category, Mode, PermissionEngine, Policy};
use dream_providers::DemoProvider;
use dream_runtime::{AgentRuntime, RuntimeConfig};
use dream_skills::SkillRegistry;
use dream_tools::{ToolContext, ToolRegistry};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One step of a workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowStep {
    pub id: String,
    /// `tool` | `skill` | `research` | `run` | `team`
    pub kind: String,
    /// Tool name (kind `tool`) or skill name (kind `skill`).
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Goal (kind `run` / `team`) or topic (kind `research`).
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub depth: Option<String>,
    /// Tool arguments (kind `tool`).
    #[serde(default)]
    pub args: serde_json::Value,
    /// Step ids that must complete first.
    #[serde(default)]
    pub depends_on: Vec<String>,
}

impl WorkflowStep {
    /// Human-readable label for reports and the dashboard.
    pub fn label(&self) -> String {
        match self.kind.as_str() {
            "tool" => format!("tool {}", self.tool.as_deref().unwrap_or("?")),
            "skill" => format!("skill {}", self.name.as_deref().unwrap_or("?")),
            "research" => format!("research: {}", self.topic.as_deref().unwrap_or("?")),
            "run" => format!("run: {}", self.goal.as_deref().unwrap_or("?")),
            "team" => format!("team: {}", self.goal.as_deref().unwrap_or("?")),
            other => format!("unknown step kind {}", other),
        }
    }
}

/// A workflow definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workflow {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
}

impl Workflow {
    pub fn parse_json(text: &str) -> Result<Self> {
        let wf: Workflow =
            serde_json::from_str(text).map_err(|e| anyhow!("workflow is not valid JSON: {}", e))?;
        wf.validate()?;
        Ok(wf)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| anyhow!("cannot read workflow {}: {}", path.display(), e))?;
        Self::parse_json(&text)
    }

    /// Validate ids, kinds, references and dependencies. Returns the
    /// list of problems (empty = valid); `validate` turns a non-empty
    /// list into an error.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.name.trim().is_empty() {
            problems.push("workflow name is empty".to_string());
        }
        if self.steps.is_empty() {
            problems.push("workflow has no steps".to_string());
        }
        let mut ids = HashSet::new();
        for step in &self.steps {
            if step.id.trim().is_empty() {
                problems.push("a step has an empty id".to_string());
            } else if !ids.insert(step.id.clone()) {
                problems.push(format!("duplicate step id '{}'", step.id));
            }
            match step.kind.as_str() {
                "tool" => {
                    let Some(tool) = &step.tool else {
                        problems.push(format!("tool step '{}' has no tool name", step.id));
                        continue;
                    };
                    if ToolRegistry::spec(tool).is_none() {
                        problems.push(format!(
                            "tool step '{}' names unknown tool '{}'",
                            step.id, tool
                        ));
                    }
                }
                "skill" => {
                    if step.name.as_deref().unwrap_or("").trim().is_empty() {
                        problems.push(format!("skill step '{}' has no skill name", step.id));
                    }
                }
                "research" => {
                    if step.topic.as_deref().unwrap_or("").trim().is_empty() {
                        problems.push(format!("research step '{}' has no topic", step.id));
                    }
                }
                "run" | "team" => {
                    if step.goal.as_deref().unwrap_or("").trim().is_empty() {
                        problems.push(format!("{} step '{}' has no goal", step.kind, step.id));
                    }
                }
                other => problems.push(format!(
                    "step '{}' has unknown kind '{}' (tool|skill|research|run|team)",
                    step.id, other
                )),
            }
            for dep in &step.depends_on {
                if dep == &step.id {
                    problems.push(format!("step '{}' depends on itself", step.id));
                } else if !self.steps.iter().any(|s| &s.id == dep) {
                    problems.push(format!(
                        "step '{}' depends on unknown step '{}'",
                        step.id, dep
                    ));
                }
            }
        }
        if self.topological_order().is_err() {
            problems.push("dependency cycle detected".to_string());
        }
        problems
    }

    pub fn validate(&self) -> Result<()> {
        let problems = self.problems();
        if problems.is_empty() {
            Ok(())
        } else {
            Err(anyhow!(
                "invalid workflow '{}': {}",
                self.name,
                problems.join("; ")
            ))
        }
    }

    /// Steps in dependency order (Kahn's algorithm). Fails on cycles.
    pub fn topological_order(&self) -> Result<Vec<WorkflowStep>> {
        let mut indegree: HashMap<&str, usize> = HashMap::new();
        let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
        for step in &self.steps {
            indegree.insert(step.id.as_str(), step.depends_on.len());
            for dep in &step.depends_on {
                dependents
                    .entry(dep.as_str())
                    .or_default()
                    .push(step.id.as_str());
            }
        }
        let mut ready: Vec<&str> = self
            .steps
            .iter()
            .filter(|s| s.depends_on.is_empty())
            .map(|s| s.id.as_str())
            .collect();
        let mut ordered: Vec<WorkflowStep> = Vec::new();
        let by_id: HashMap<&str, &WorkflowStep> =
            self.steps.iter().map(|s| (s.id.as_str(), s)).collect();
        while let Some(id) = ready.pop() {
            let step = by_id[id];
            ordered.push(step.clone());
            if let Some(next) = dependents.get(id) {
                for dep_id in next {
                    let deg = indegree.get_mut(dep_id).unwrap();
                    *deg -= 1;
                    if *deg == 0 {
                        ready.push(dep_id);
                    }
                }
            }
        }
        if ordered.len() != self.steps.len() {
            return Err(anyhow!("dependency cycle in workflow '{}'", self.name));
        }
        Ok(ordered)
    }
}

/// List workflow files (`.json`) in a directory, sorted by name.
/// Missing directory = empty list, not an error.
pub fn list_workflows(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .collect();
    out.sort();
    out
}

/// One step's outcome in a run report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepOutcome {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub success: bool,
    pub skipped: bool,
    pub output: String,
    pub evidence_count: usize,
}

/// The full report of a workflow run, written to disk as JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowRunReport {
    pub run_id: String,
    pub workflow: String,
    pub success: bool,
    pub checkpoint_id: Option<String>,
    pub steps: Vec<StepOutcome>,
}

/// Executes workflows: checkpoint first, steps in topological order,
/// dependents of a failed step skipped, report written to disk.
pub struct WorkflowRunner {
    pub workspace: PathBuf,
    pub data_dir: PathBuf,
    pub mode: Mode,
}

impl WorkflowRunner {
    pub fn new(workspace: PathBuf, data_dir: PathBuf, mode: Mode) -> Self {
        Self {
            workspace,
            data_dir,
            mode,
        }
    }

    fn ctx(&self) -> ToolContext {
        ToolContext {
            workspace_root: self.workspace.clone(),
            terminal_timeout_secs: 30,
            checkpoint_dir: Some(self.data_dir.join("checkpoints")),
            history_path: Some(self.data_dir.join("terminal-history.jsonl")),
            data_dir: Some(self.data_dir.clone()),
        }
    }

    fn policy(&self) -> Policy {
        let mut policy =
            Policy::with_mode(self.mode).allow_path(self.workspace.to_string_lossy().as_ref());
        for cmd in ["ls", "pwd", "echo", "cat", "cargo", "git"] {
            policy = policy.allow_command(cmd);
        }
        if self.mode == Mode::Autonomous {
            // Autonomous means "no per-action prompt", not "no
            // permission": the categories are granted up front,
            // exactly as the CLI does for `dream run`. Network is
            // included so `research` steps (DuckDuckGo + Wikipedia)
            // can run — Network is a mutating category, so without
            // this grant every research step would be denied.
            policy = policy
                .grant(Category::FilesystemRead)
                .grant(Category::FilesystemWrite)
                .grant(Category::Terminal)
                .grant(Category::Git)
                .grant(Category::GitWrite)
                .grant(Category::Network);
        }
        policy
    }

    /// The policy a nested agent run (`run` / `team` step) gets: the
    /// same grants as `policy()`, because a bare `RuntimeConfig`
    /// grants nothing and the nested run would deny every write.
    fn runtime_config(&self) -> RuntimeConfig {
        let mut config =
            RuntimeConfig::new(self.mode, self.workspace.clone(), self.data_dir.clone());
        config.policy = self.policy();
        config
    }

    /// Run a workflow end-to-end. Returns the report (success=false
    /// when any step failed or was skipped, not an Err — Err is only
    /// for infrastructure failures such as a broken data dir).
    pub async fn run(&self, workflow: &Workflow) -> Result<WorkflowRunReport> {
        workflow.validate()?;
        let run_id = dream_events::new_id("wfrun");
        let journal = EventJournal::new(&self.data_dir)?;
        let session_id = format!("workflow:{}", workflow.name);
        journal.append(&Event::new(
            &session_id,
            EventKind::SessionStarted,
            "workflow",
            &format!("workflow '{}' started (run {})", workflow.name, run_id),
        ))?;

        // Transactional autonomy: checkpoint before touching anything.
        let checkpoints = CheckpointStore::new(&self.data_dir)?;
        let checkpoint_id = checkpoints
            .create(
                &self.workspace,
                &format!("workflow start: {}", workflow.name),
                None,
            )
            .ok()
            .map(|c| c.id);

        let ordered = workflow.topological_order()?;
        let mut permissions = PermissionEngine::new(self.policy());
        let mut outcomes: Vec<StepOutcome> = Vec::new();
        let mut failed: HashSet<String> = HashSet::new();

        for step in &ordered {
            if step.depends_on.iter().any(|d| failed.contains(d)) {
                outcomes.push(StepOutcome {
                    id: step.id.clone(),
                    kind: step.kind.clone(),
                    label: step.label(),
                    success: false,
                    skipped: true,
                    output: "skipped: a dependency failed".to_string(),
                    evidence_count: 0,
                });
                failed.insert(step.id.clone());
                continue;
            }
            journal.append(&Event::new(
                &session_id,
                EventKind::StepStarted,
                "workflow",
                &step.label(),
            ))?;
            let (success, output, evidence_count) = self.execute_step(step, &mut permissions).await;
            let kind = if success {
                EventKind::StepCompleted
            } else {
                EventKind::StepFailed
            };
            journal.append(&Event::new(&session_id, kind, "workflow", &step.label()))?;
            if !success {
                failed.insert(step.id.clone());
            }
            outcomes.push(StepOutcome {
                id: step.id.clone(),
                kind: step.kind.clone(),
                label: step.label(),
                success,
                skipped: false,
                output,
                evidence_count,
            });
        }

        let success = failed.is_empty();
        let report = WorkflowRunReport {
            run_id: run_id.clone(),
            workflow: workflow.name.clone(),
            success,
            checkpoint_id,
            steps: outcomes,
        };
        let runs_dir = self.data_dir.join("workflows").join("runs");
        std::fs::create_dir_all(&runs_dir)?;
        std::fs::write(
            runs_dir.join(format!("{}.json", run_id)),
            serde_json::to_string_pretty(&report)?,
        )?;
        if let Ok(memory) = MemoryStore::open(&self.data_dir.join("memory.db")) {
            let steps_json = serde_json::to_string(&workflow.steps).unwrap_or_default();
            let _ = memory.record_workflow(&workflow.name, &steps_json);
            if success {
                let _ = memory.note_workflow_success(&workflow.name);
            }
        }
        journal.append(&Event::new(
            &session_id,
            EventKind::SessionEnded,
            "workflow",
            &format!(
                "workflow '{}' {} (run {})",
                workflow.name,
                if success { "succeeded" } else { "failed" },
                run_id
            ),
        ))?;
        Ok(report)
    }

    async fn execute_step(
        &self,
        step: &WorkflowStep,
        permissions: &mut PermissionEngine,
    ) -> (bool, String, usize) {
        match step.kind.as_str() {
            "tool" => {
                let tool = step.tool.clone().unwrap_or_default();
                let args = if step.args.is_null() {
                    serde_json::json!({})
                } else {
                    step.args.clone()
                };
                let result = ToolRegistry::execute(&tool, &args, &self.ctx(), permissions).await;
                (result.success, result.output, result.evidence.len())
            }
            "skill" => {
                let registry = match SkillRegistry::new(&self.data_dir.join("skills")) {
                    Ok(r) => r,
                    Err(e) => return (false, format!("skill registry failed: {}", e), 0),
                };
                match registry.run(
                    step.name.as_deref().unwrap_or(""),
                    &self.workspace,
                    &serde_json::json!({}),
                ) {
                    Ok(out) => {
                        let ok = out
                            .get("success")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        (ok, out.to_string(), 0)
                    }
                    Err(e) => (false, format!("skill failed: {}", e), 0),
                }
            }
            "research" => {
                let args = serde_json::json!({
                    "topic": step.topic.clone().unwrap_or_default(),
                    "depth": step.depth.clone().unwrap_or_else(|| "quick".to_string()),
                });
                let result =
                    ToolRegistry::execute("research_topic", &args, &self.ctx(), permissions).await;
                (result.success, result.output, result.evidence.len())
            }
            "run" | "team" => {
                let goal = step.goal.clone().unwrap_or_default();
                let config = self.runtime_config();
                let mut runtime = match AgentRuntime::new(config, vec![Box::new(DemoProvider)]) {
                    Ok(r) => r,
                    Err(e) => return (false, format!("runtime failed: {}", e), 0),
                };
                match runtime.run(&goal).await {
                    Ok(report) => {
                        let success = report.status == dream_runtime::RunStatus::Completed;
                        (
                            success,
                            format!(
                                "goal run: {} step(s), status={:?}",
                                report.steps.len(),
                                report.status
                            ),
                            report.evidence_count,
                        )
                    }
                    Err(e) => (false, format!("goal run failed: {}", e), 0),
                }
            }
            other => (false, format!("unknown step kind '{}'", other), 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wf(json: &str) -> Workflow {
        Workflow::parse_json(json).unwrap()
    }

    const TWO_STEPS: &str = r#"{
        "name": "demo",
        "description": "two steps",
        "steps": [
            { "id": "a", "kind": "tool", "tool": "calculator", "args": {"expression": "1 + 1"} },
            { "id": "b", "kind": "tool", "tool": "calculator", "args": {"expression": "2 + 2"}, "depends_on": ["a"] }
        ]
    }"#;

    #[test]
    fn valid_workflow_parses_and_orders() {
        let w = wf(TWO_STEPS);
        assert_eq!(w.name, "demo");
        let ordered = w.topological_order().unwrap();
        assert_eq!(ordered[0].id, "a");
        assert_eq!(ordered[1].id, "b");
    }

    #[test]
    fn unknown_tool_is_a_validation_error() {
        let w: Workflow = serde_json::from_str(
            r#"{"name":"x","steps":[{"id":"a","kind":"tool","tool":"nope"}]}"#,
        )
        .unwrap();
        assert!(w.validate().is_err());
        assert!(w.problems().join(" ").contains("unknown tool"));
    }

    #[test]
    fn unknown_dependency_is_a_validation_error() {
        let w: Workflow = serde_json::from_str(
            r#"{"name":"x","steps":[{"id":"a","kind":"tool","tool":"calculator","depends_on":["ghost"]}]}"#,
        )
        .unwrap();
        assert!(w.validate().is_err());
    }

    #[test]
    fn dependency_cycle_is_rejected() {
        let w: Workflow = serde_json::from_str(
            r#"{"name":"x","steps":[
                {"id":"a","kind":"tool","tool":"calculator","depends_on":["b"]},
                {"id":"b","kind":"tool","tool":"calculator","depends_on":["a"]}]}"#,
        )
        .unwrap();
        assert!(w.validate().is_err());
        assert!(w.problems().join(" ").contains("cycle"));
    }

    #[test]
    fn duplicate_ids_rejected() {
        let w: Workflow = serde_json::from_str(
            r#"{"name":"x","steps":[
                {"id":"a","kind":"tool","tool":"calculator"},
                {"id":"a","kind":"tool","tool":"calculator"}]}"#,
        )
        .unwrap();
        assert!(w.validate().is_err());
    }

    #[test]
    fn unknown_kind_rejected() {
        let w: Workflow =
            serde_json::from_str(r#"{"name":"x","steps":[{"id":"a","kind":"teleport"}]}"#).unwrap();
        assert!(w.validate().is_err());
    }

    #[test]
    fn research_step_needs_a_topic() {
        let w: Workflow =
            serde_json::from_str(r#"{"name":"x","steps":[{"id":"a","kind":"research"}]}"#).unwrap();
        assert!(w.validate().is_err());
    }

    #[test]
    fn empty_workflow_rejected() {
        let w: Workflow = serde_json::from_str(r#"{"name":"x","steps":[]}"#).unwrap();
        assert!(w.validate().is_err());
    }

    #[test]
    fn malformed_json_is_an_error() {
        assert!(Workflow::parse_json("{not json").is_err());
    }

    #[test]
    fn diamond_dependencies_order_correctly() {
        let w = wf(r#"{"name":"d","steps":[
                {"id":"a","kind":"tool","tool":"calculator","args":{"expression":"1"}},
                {"id":"b","kind":"tool","tool":"calculator","args":{"expression":"2"},"depends_on":["a"]},
                {"id":"c","kind":"tool","tool":"calculator","args":{"expression":"3"},"depends_on":["a"]},
                {"id":"e","kind":"tool","tool":"calculator","args":{"expression":"4"},"depends_on":["b","c"]}]}"#);
        let ordered = w.topological_order().unwrap();
        let pos: HashMap<&str, usize> = ordered
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect();
        assert!(pos["a"] < pos["b"] && pos["a"] < pos["c"]);
        assert!(pos["b"] < pos["e"] && pos["c"] < pos["e"]);
    }

    #[test]
    fn list_workflows_finds_json_files_only() {
        let dir = std::env::temp_dir().join(format!(
            "dream-wf-list-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.json"), "{}").unwrap();
        std::fs::write(dir.join("b.txt"), "{}").unwrap();
        let found = list_workflows(&dir);
        assert_eq!(found.len(), 1);
        assert!(found[0].ends_with("a.json"));
        assert!(list_workflows(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn step_labels_are_readable() {
        let w = wf(TWO_STEPS);
        assert_eq!(w.steps[0].label(), "tool calculator");
    }

    #[tokio::test]
    async fn runner_executes_tool_steps_and_writes_a_report() {
        let base = std::env::temp_dir().join(format!(
            "dream-wf-run-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let ws = base.join("ws");
        let data = base.join("data");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let runner = WorkflowRunner::new(ws, data.clone(), Mode::Autonomous);
        let report = runner.run(&wf(TWO_STEPS)).await.unwrap();
        assert!(report.success);
        assert_eq!(report.steps.len(), 2);
        assert!(report.steps[0].output.contains('2'));
        assert!(report.steps[1].output.contains('4'));
        let runs = data.join("workflows").join("runs");
        assert!(runs.join(format!("{}.json", report.run_id)).exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn runner_skips_dependents_of_a_failed_step() {
        let base = std::env::temp_dir().join(format!(
            "dream-wf-skip-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let ws = base.join("ws");
        let data = base.join("data");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let w = wf(r#"{"name":"skip","steps":[
                {"id":"bad","kind":"tool","tool":"fs_read","args":{"path":"does-not-exist.txt"}},
                {"id":"after","kind":"tool","tool":"calculator","args":{"expression":"1"},"depends_on":["bad"]},
                {"id":"free","kind":"tool","tool":"calculator","args":{"expression":"9"}}]}"#);
        let runner = WorkflowRunner::new(ws, data.clone(), Mode::Autonomous);
        let report = runner.run(&w).await.unwrap();
        assert!(!report.success);
        let after = report.steps.iter().find(|s| s.id == "after").unwrap();
        assert!(after.skipped);
        let free = report.steps.iter().find(|s| s.id == "free").unwrap();
        assert!(free.success);
        let _ = std::fs::remove_dir_all(&base);
    }
}
