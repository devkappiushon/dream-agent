//! `dream-orchestrator` — System 5 + Layer 4: multi-agent orchestration.
//!
//! A coordinator delegates plan steps to specialised agents. Agents
//! share project context but keep independent memory, and — the
//! important rule — **agents do not blindly trust one another**: the
//! Reviewer independently verifies the implementer's results against
//! evidence. On disagreement, the Reviewer's evidence-based verdict
//! wins and the task goes back for rework.

use dream_agents::{spec_for, AgentRole};
use dream_reasoning::{Plan, PlanStep};
use dream_tools::Evidence;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assignment {
    pub step_id: String,
    pub role: AgentRole,
    pub agent_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Verified,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Review {
    pub verdict: ReviewVerdict,
    pub reason: String,
}

pub struct Coordinator;

impl Coordinator {
    /// Assign each plan step to the agent best suited to it.
    /// Assignment is by tool + role, and every spec used must exist.
    pub fn delegate(plan: &Plan) -> Vec<Assignment> {
        plan.steps
            .iter()
            .map(|step| {
                let role = role_for_step(step);
                Assignment {
                    step_id: step.id.clone(),
                    role,
                    agent_id: format!("agent-{}", role.as_str()),
                    reason: format!(
                        "step '{}' uses tool '{}' → {} agent",
                        step.description,
                        step.tool,
                        role.as_str()
                    ),
                }
            })
            .collect()
    }

    /// Every assignment must name a real agent spec.
    pub fn validate(assignments: &[Assignment]) -> bool {
        assignments.iter().all(|a| spec_for(a.role).is_some())
    }
}

pub fn role_for_step(step: &PlanStep) -> AgentRole {
    match step.tool.as_str() {
        "fs_write" => AgentRole::Coder,
        "fs_read" | "fs_list" | "fs_search" => {
            // The verify step reads the deliverable back — its role
            // is Reviewer regardless of the tool it uses.
            if step.role == "reviewer" {
                AgentRole::Reviewer
            } else if step.role == "researcher" {
                AgentRole::Researcher
            } else {
                AgentRole::Coder
            }
        }
        "terminal" => {
            if step.description.to_lowercase().contains("test") {
                AgentRole::Tester
            } else {
                AgentRole::Coder
            }
        }
        "calculator" => AgentRole::Coder,
        "web_fetch" | "research_topic" => AgentRole::Researcher,
        "git_status" | "git_log" | "git_diff" => AgentRole::Coder,
        _ => match step.role.as_str() {
            "planner" => AgentRole::Planner,
            "researcher" => AgentRole::Researcher,
            "reviewer" => AgentRole::Reviewer,
            "tester" => AgentRole::Tester,
            _ => AgentRole::Planner,
        },
    }
}

/// The Reviewer: independent verification. It checks *evidence*, not
/// claims. A step with no evidence is rejected, however confident the
/// implementer sounds.
pub struct Reviewer;

impl Reviewer {
    pub fn review(step: &PlanStep, evidence: &[Evidence]) -> Review {
        Self::review_in(step, evidence, None)
    }

    /// Verify a step against its evidence, optionally checking
    /// file evidence against the workspace on disk.
    ///
    /// B1: existence is not proof. When a workspace root is given,
    /// a `FileExists`/`FileCreated` item only counts when the file
    /// actually exists there and is non-empty (a directory counts
    /// as strong — listing it proves it exists). A 0-byte
    /// "deliverable" no longer verifies. Without a root (unit
    /// tests, offline checks) the old existence-only rule applies.
    pub fn review_in(
        step: &PlanStep,
        evidence: &[Evidence],
        workspace_root: Option<&std::path::Path>,
    ) -> Review {
        if evidence.is_empty() {
            return Review {
                verdict: ReviewVerdict::Rejected,
                reason: format!(
                    "step '{}' produced no evidence; completion cannot be verified",
                    step.description
                ),
            };
        }
        let strong = evidence.iter().any(|e| match e {
            Evidence::FileExists { path } | Evidence::FileCreated { path } => {
                Self::file_evidence_is_strong(path, workspace_root)
            }
            Evidence::CommandExit { code, .. } => *code == 0,
            Evidence::TestPassed { .. } => true,
            Evidence::TestSuite { passed, failed } => *passed > 0 && *failed == 0,
            Evidence::CheckpointCreated { .. } => true,
            Evidence::CheckpointRestored { .. } => true,
            Evidence::HttpStatus { status, .. } => (200..300).contains(status),
            // A screenshot proves the capture happened; a browser
            // state proves a page loaded with a title; a focused
            // window proves the focus action happened.
            Evidence::Screenshot { .. } => true,
            Evidence::BrowserState { title, .. } => title.is_some(),
            Evidence::WindowFocused { .. } => true,
            // A written model response proves a reasoning step happened;
            // it proves nothing about an action step — and nothing
            // about a *verification* step either. B1: the final
            // verify step (role `reviewer`) can never be verified by
            // the model's own word; it needs real evidence.
            Evidence::Reasoning { .. } => step.tool == "none" && step.role != "reviewer",
            Evidence::Computed { .. } => true,
        });
        if strong {
            Review {
                verdict: ReviewVerdict::Verified,
                reason: format!(
                    "step '{}' verified against {} evidence item(s)",
                    step.description,
                    evidence.len()
                ),
            }
        } else {
            Review {
                verdict: ReviewVerdict::Rejected,
                reason: format!(
                    "step '{}' has evidence, but none of it proves success (e.g. a failing exit code, or an empty deliverable file)",
                    step.description
                ),
            }
        }
    }

    fn file_evidence_is_strong(path: &str, workspace_root: Option<&std::path::Path>) -> bool {
        let Some(root) = workspace_root else {
            return true;
        };
        let p = std::path::Path::new(path);
        let full = if p.is_absolute() {
            if !p.starts_with(root) {
                return false;
            }
            p.to_path_buf()
        } else {
            root.join(p)
        };
        // Canonicalise so a symlink inside the workspace pointing
        // out does not count as workspace evidence.
        let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        match full.canonicalize() {
            Ok(canon) if canon.starts_with(&root_canon) => std::fs::metadata(&canon)
                .map(|m| m.is_dir() || m.len() > 0)
                .unwrap_or(false),
            _ => false,
        }
    }
}

// ------------------------------------------------------- Phase 3: teams

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Idle,
    Working,
    Failed,
    Done,
}

/// A live agent instance: a spec plus its own runtime state.
/// Instances keep *independent memory* (their own notes) while
/// sharing the project context through the coordinator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentInstance {
    pub id: String,
    pub role: AgentRole,
    /// Custom name for dynamically created agents (e.g. "frontend-coder").
    pub name: String,
    pub status: AgentStatus,
    pub notes: Vec<String>,
    pub successes: u32,
    pub failures: u32,
}

impl AgentInstance {
    /// Performance score from real outcomes: successes / total.
    /// No history yet scores 0.5 — "unknown", not "good".
    pub fn score(&self) -> f64 {
        let total = self.successes + self.failures;
        if total == 0 {
            0.5
        } else {
            self.successes as f64 / total as f64
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    pub from: String,
    pub to: String,
    pub content: String,
    /// Sequence number within the team (the event journal is the
    /// durable record; this log is the live view).
    pub seq: u64,
}

/// A team of agents working on one goal, created dynamically by the
/// coordinator. The coordinator spawns the roles a plan needs,
/// replaces failing workers, and routes messages between agents.
#[derive(Debug, Default)]
pub struct Team {
    pub agents: Vec<AgentInstance>,
    pub messages: Vec<AgentMessage>,
    next_id: u32,
}

impl Team {
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawn a new agent instance for a role. Each spawn gets a
    /// unique id, so the same role can have several workers.
    pub fn spawn(&mut self, role: AgentRole) -> &AgentInstance {
        self.next_id += 1;
        let n = self.next_id;
        self.agents.push(AgentInstance {
            id: format!("agent-{}-{}", role.as_str(), n),
            role,
            name: format!("{}-{}", role.as_str(), n),
            status: AgentStatus::Idle,
            notes: Vec::new(),
            successes: 0,
            failures: 0,
        });
        self.agents.last().unwrap()
    }

    /// Spawn a custom specialist from a template: a named agent with
    /// a responsibility and a tool list. The spec contract is the
    /// same as the built-in roles (see `dream-agents`).
    pub fn spawn_custom(
        &mut self,
        name: &str,
        role: AgentRole,
        responsibility: &str,
    ) -> &AgentInstance {
        self.next_id += 1;
        let n = self.next_id;
        self.agents.push(AgentInstance {
            id: format!("agent-custom-{}", n),
            role,
            name: name.to_string(),
            status: AgentStatus::Idle,
            notes: vec![format!("responsibility: {}", responsibility)],
            successes: 0,
            failures: 0,
        });
        self.agents.last().unwrap()
    }

    pub fn by_id_mut(&mut self, id: &str) -> Option<&mut AgentInstance> {
        self.agents.iter_mut().find(|a| a.id == id)
    }

    pub fn by_id(&self, id: &str) -> Option<&AgentInstance> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// Agent-to-agent communication. Messages are logged in order;
    /// the durable record is the event journal (the runtime appends
    /// them there when a team runs inside a session).
    pub fn send(&mut self, from: &str, to: &str, content: &str) {
        let seq = self.messages.len() as u64 + 1;
        self.messages.push(AgentMessage {
            from: from.to_string(),
            to: to.to_string(),
            content: content.to_string(),
            seq,
        });
    }

    pub fn broadcast(&mut self, from: &str, content: &str) {
        self.send(from, "all", content);
    }

    /// Record a real outcome for an agent; its performance score
    /// updates from evidence, not from self-report.
    pub fn record_outcome(&mut self, id: &str, success: bool) {
        if let Some(agent) = self.by_id_mut(id) {
            if success {
                agent.successes += 1;
                agent.status = AgentStatus::Done;
            } else {
                agent.failures += 1;
                agent.status = AgentStatus::Failed;
            }
        }
    }

    /// The best-performing idle agent for a role (highest score),
    /// or None when no idle agent of that role exists.
    pub fn best_idle(&self, role: AgentRole) -> Option<&AgentInstance> {
        self.agents
            .iter()
            .filter(|a| a.role == role && a.status == AgentStatus::Idle)
            .max_by(|a, b| {
                a.score()
                    .partial_cmp(&b.score())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    /// Automatic task reassignment: a failed agent's step goes to
    /// the best idle agent of the same role; if none exists, a new
    /// one is spawned; if the role itself is unknown, the Planner
    /// takes it. Returns the new assignment, or None if the step
    /// cannot be reassigned (caller must escalate to a human).
    pub fn reassign(&mut self, failed_agent_id: &str, step: &PlanStep) -> Option<Assignment> {
        let role = self
            .by_id(failed_agent_id)
            .map(|a| a.role)
            .unwrap_or_else(|| role_for_step(step));
        let replacement = match self.best_idle(role) {
            Some(a) => a.id.clone(),
            None => {
                let a = self.spawn(role);
                a.id.clone()
            }
        };
        if let Some(agent) = self.by_id_mut(&replacement) {
            agent.status = AgentStatus::Working;
        }
        Some(Assignment {
            step_id: step.id.clone(),
            role,
            agent_id: replacement,
            reason: format!(
                "reassigned from {} after failure; new worker scored on evidence",
                failed_agent_id
            ),
        })
    }
}

/// Group plan steps into parallel levels: steps in the same level
/// have no dependencies on each other and may run concurrently.
/// Levels are in dependency order (topological levels).
pub fn parallel_groups(plan: &Plan) -> anyhow::Result<Vec<Vec<PlanStep>>> {
    let ordered = dream_reasoning::topological_order(plan)?;
    let mut levels: Vec<Vec<PlanStep>> = Vec::new();
    let mut level_of: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for step in ordered {
        let level = step
            .depends_on
            .iter()
            .filter_map(|d| level_of.get(d))
            .max()
            .copied()
            .unwrap_or(0)
            + if step.depends_on.is_empty() { 0 } else { 1 };
        // Steps with no dependencies are level 0.
        let level = if step.depends_on.is_empty() { 0 } else { level };
        level_of.insert(step.id.clone(), level);
        while levels.len() <= level {
            levels.push(Vec::new());
        }
        levels[level].push(step);
    }
    Ok(levels)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisagreementOutcome {
    /// The Reviewer's evidence-based verdict: one side wins.
    SideA,
    SideB,
    /// Evidence is inconclusive — the task goes back for rework.
    Rework,
    /// Neither side can be verified — a human decides.
    EscalateToHuman,
}

/// Resolve a disagreement between two agents. The Reviewer
/// independently verifies each side's evidence; the side with
/// verified evidence wins. With no verified evidence on either
/// side, the disagreement escalates to a human — agents never
/// vote on facts.
pub fn resolve_disagreement(
    claim_a: &str,
    claim_b: &str,
    evidence_for_a: &[Evidence],
    evidence_for_b: &[Evidence],
) -> DisagreementOutcome {
    let step_a = PlanStep {
        id: "dispute-a".to_string(),
        description: claim_a.to_string(),
        tool: "none".to_string(),
        args: serde_json::json!({}),
        evidence_needed: "evidence".to_string(),
        role: "reviewer".to_string(),
        depends_on: vec![],
        max_retries: 0,
    };
    let step_b = PlanStep {
        id: "dispute-b".to_string(),
        description: claim_b.to_string(),
        tool: "none".to_string(),
        args: serde_json::json!({}),
        evidence_needed: "evidence".to_string(),
        role: "reviewer".to_string(),
        depends_on: vec![],
        max_retries: 0,
    };
    let a_ok = Reviewer::review(&step_a, evidence_for_a).verdict == ReviewVerdict::Verified;
    let b_ok = Reviewer::review(&step_b, evidence_for_b).verdict == ReviewVerdict::Verified;
    match (a_ok, b_ok) {
        (true, false) => DisagreementOutcome::SideA,
        (false, true) => DisagreementOutcome::SideB,
        (true, true) => DisagreementOutcome::Rework, // both "verified" — contradictory evidence, rework
        (false, false) => DisagreementOutcome::EscalateToHuman,
    }
}

/// A step that needs a human before it runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterventionPoint {
    pub step_id: String,
    pub reason: String,
}

/// Steps that require human intervention: destructive or publishing
/// actions, credential-adjacent work, and steps whose description
/// signals uncertainty. The runtime stops at these in Supervised
/// mode instead of guessing.
pub fn intervention_points(plan: &Plan) -> Vec<InterventionPoint> {
    let mut out = Vec::new();
    for step in &plan.steps {
        let desc = step.description.to_lowercase();
        let reason = if matches!(
            step.tool.as_str(),
            "fs_delete" | "git_push" | "git_pull" | "git_pr"
        ) {
            Some(format!("tool '{}' is destructive or publishes", step.tool))
        } else if desc.contains("publish")
            || desc.contains("spend")
            || desc.contains("secret")
            || desc.contains("password")
            || desc.contains("credential")
        {
            Some("step touches publishing, money or credentials".to_string())
        } else if desc.contains("maybe") || desc.contains("unclear") || desc.contains("not sure") {
            Some("step is uncertain — needs a human decision".to_string())
        } else {
            None
        };
        if let Some(reason) = reason {
            out.push(InterventionPoint {
                step_id: step.id.clone(),
                reason,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use dream_reasoning::Planner;

    #[test]
    fn delegation_covers_every_step_with_a_real_spec() {
        let plan = Planner::plan("Create a website and test it");
        let assignments = Coordinator::delegate(&plan);
        assert_eq!(assignments.len(), plan.steps.len());
        assert!(Coordinator::validate(&assignments));
        assert!(assignments.iter().any(|a| a.role == AgentRole::Coder));
        assert!(assignments.iter().any(|a| a.role == AgentRole::Reviewer));
    }

    #[test]
    fn test_steps_go_to_the_tester() {
        let plan = Planner::plan("Run the tests and check the build");
        let assignments = Coordinator::delegate(&plan);
        assert!(assignments.iter().any(|a| a.role == AgentRole::Tester));
    }

    #[test]
    fn reviewer_rejects_claims_without_evidence() {
        let plan = Planner::plan("Create a file");
        let step = &plan.steps[1];
        let review = Reviewer::review(step, &[]);
        assert_eq!(review.verdict, ReviewVerdict::Rejected);
    }

    #[test]
    fn reviewer_verifies_file_evidence() {
        let plan = Planner::plan("Create a file");
        let step = &plan.steps[1];
        let review = Reviewer::review(
            step,
            &[Evidence::FileCreated {
                path: "output.md".into(),
            }],
        );
        assert_eq!(review.verdict, ReviewVerdict::Verified);
    }

    #[test]
    fn reviewer_rejects_empty_deliverable_when_workspace_is_checked() {
        // B1: a 0-byte output.md must not verify, even with
        // FileCreated evidence.
        let dir =
            std::env::temp_dir().join(format!("dream-orchestrator-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("output.md"), "").unwrap();
        let plan = Planner::plan("Create a file");
        let step = &plan.steps[1];
        let review = Reviewer::review_in(
            step,
            &[Evidence::FileCreated {
                path: "output.md".into(),
            }],
            Some(&dir),
        );
        assert_eq!(review.verdict, ReviewVerdict::Rejected);
        // Non-empty verifies.
        std::fs::write(dir.join("output.md"), "hello\n").unwrap();
        let review = Reviewer::review_in(
            step,
            &[Evidence::FileCreated {
                path: "output.md".into(),
            }],
            Some(&dir),
        );
        assert_eq!(review.verdict, ReviewVerdict::Verified);
        // A missing file rejects.
        let review = Reviewer::review_in(
            step,
            &[Evidence::FileCreated {
                path: "nope.md".into(),
            }],
            Some(&dir),
        );
        assert_eq!(review.verdict, ReviewVerdict::Rejected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reviewer_rejects_reasoning_for_the_verify_step() {
        // B1: the final verify step can never be verified by the
        // model's own word.
        let plan = Planner::plan("Create a file");
        let verify = plan.steps.last().unwrap();
        assert_eq!(verify.role, "reviewer");
        let review = Reviewer::review(
            verify,
            &[Evidence::Reasoning {
                summary: "looks good".into(),
            }],
        );
        assert_eq!(review.verdict, ReviewVerdict::Rejected);
        // ...but a plain reasoning step still verifies on its own text.
        let understand = &plan.steps[0];
        let review = Reviewer::review(
            understand,
            &[Evidence::Reasoning {
                summary: "the goal is clear".into(),
            }],
        );
        assert_eq!(review.verdict, ReviewVerdict::Verified);
    }

    #[test]
    fn reviewer_rejects_failing_exit_code() {
        let plan = Planner::plan("Run the tests");
        let step = plan.steps.iter().find(|s| s.tool == "terminal").unwrap();
        let review = Reviewer::review(
            step,
            &[Evidence::CommandExit {
                command: "cargo test".into(),
                code: 1,
            }],
        );
        assert_eq!(review.verdict, ReviewVerdict::Rejected);
    }

    #[test]
    fn reviewer_accepts_passing_exit_code() {
        let plan = Planner::plan("Run the tests");
        let step = plan.steps.iter().find(|s| s.tool == "terminal").unwrap();
        let review = Reviewer::review(
            step,
            &[Evidence::CommandExit {
                command: "cargo test".into(),
                code: 0,
            }],
        );
        assert_eq!(review.verdict, ReviewVerdict::Verified);
    }

    // ---- Phase 3 tests ----

    #[test]
    fn team_spawns_unique_agents_and_scores_from_outcomes() {
        let mut team = Team::new();
        let a = team.spawn(AgentRole::Coder).id.clone();
        let b = team.spawn(AgentRole::Coder).id.clone();
        assert_ne!(a, b);
        assert_eq!(team.by_id(&a).unwrap().score(), 0.5); // no history = unknown
        team.record_outcome(&a, true);
        team.record_outcome(&a, true);
        team.record_outcome(&a, false);
        assert!((team.by_id(&a).unwrap().score() - 2.0 / 3.0).abs() < 1e-9);
        assert_eq!(team.by_id(&a).unwrap().status, AgentStatus::Failed);
        // Best idle coder is the one with no failures.
        assert_eq!(team.best_idle(AgentRole::Coder).unwrap().id, b);
        let custom = team
            .spawn_custom("frontend-coder", AgentRole::Coder, "Build the UI")
            .id
            .clone();
        assert!(team.by_id(&custom).unwrap().name == "frontend-coder");
    }

    #[test]
    fn team_messages_are_ordered_and_broadcast_reaches_all() {
        let mut team = Team::new();
        team.spawn(AgentRole::Planner);
        team.send("agent-planner-1", "agent-coder-2", "start on the file");
        team.broadcast("agent-planner-1", "goal changed: add tests");
        assert_eq!(team.messages.len(), 2);
        assert_eq!(team.messages[0].seq, 1);
        assert_eq!(team.messages[1].to, "all");
    }

    #[test]
    fn reassignment_picks_another_worker_of_the_same_role() {
        let mut team = Team::new();
        let failed = team.spawn(AgentRole::Tester).id.clone();
        let spare = team.spawn(AgentRole::Tester).id.clone();
        team.record_outcome(&failed, false);
        let plan = Planner::plan_v2("Create a file and test it");
        let step = plan
            .steps
            .iter()
            .find(|s| s.tool == "test_run")
            .unwrap()
            .clone();
        let assignment = team.reassign(&failed, &step).unwrap();
        assert_eq!(assignment.agent_id, spare);
        assert_eq!(assignment.role, AgentRole::Tester);
        assert_ne!(assignment.agent_id, failed);
    }

    #[test]
    fn parallel_groups_put_independent_steps_together() {
        let plan = Planner::plan_v2("Create a website and test it");
        let groups = parallel_groups(&plan).unwrap();
        assert!(!groups.is_empty());
        // Level 0 is the understand step alone.
        assert_eq!(groups[0].len(), 1);
        // Every step appears exactly once, in dependency order.
        let total: usize = groups.iter().map(|g| g.len()).sum();
        assert_eq!(total, plan.steps.len());
        let mut seen = std::collections::HashSet::new();
        for g in &groups {
            for s in g {
                assert!(seen.insert(s.id.clone()));
            }
        }
    }

    #[test]
    fn disagreement_resolution_follows_evidence_not_votes() {
        let a = resolve_disagreement(
            "the file exists",
            "the file does not exist",
            &[Evidence::FileExists {
                path: "output.md".into(),
            }],
            &[],
        );
        assert_eq!(a, DisagreementOutcome::SideA);
        let neither = resolve_disagreement("x is ready", "x is not ready", &[], &[]);
        assert_eq!(neither, DisagreementOutcome::EscalateToHuman);
        let both = resolve_disagreement(
            "a",
            "b",
            &[Evidence::FileExists { path: "a".into() }],
            &[Evidence::FileExists { path: "b".into() }],
        );
        assert_eq!(both, DisagreementOutcome::Rework);
    }

    #[test]
    fn intervention_points_flag_publishing_and_uncertainty() {
        let mut plan = Planner::plan_v2("Create a file");
        plan.steps.push(PlanStep {
            id: "step-99".into(),
            description: "Publish the website".into(),
            tool: "git_push".into(),
            args: serde_json::json!({}),
            evidence_needed: "published url".into(),
            role: "deployment".into(),
            depends_on: vec![],
            max_retries: 0,
        });
        let points = intervention_points(&plan);
        assert!(points.iter().any(|p| p.step_id == "step-99"));
        assert!(points.iter().any(|p| p.reason.contains("publishes")));
    }
}
