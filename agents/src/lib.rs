//! `dream-agents` — System 5, Multi-agent orchestration: agent specs.
//!
//! Each specialised agent is a *spec*: a role, its responsibility, its
//! system prompt, and the tools it may use. Specs are data, not code —
//! the coordinator (in `dream-orchestrator`) decides which spec runs a
//! step. Dynamic agent creation (Phase 3) means creating new specs at
//! runtime from a template; the spec format is the contract for that.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Ceo,
    Planner,
    Researcher,
    Coder,
    Architect,
    Browser,
    Computer,
    Tester,
    Security,
    Reviewer,
    Documentation,
    Deployment,
    Monitoring,
    Data,
    Memory,
}

impl AgentRole {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentRole::Ceo => "ceo",
            AgentRole::Planner => "planner",
            AgentRole::Researcher => "researcher",
            AgentRole::Coder => "coder",
            AgentRole::Architect => "architect",
            AgentRole::Browser => "browser",
            AgentRole::Computer => "computer",
            AgentRole::Tester => "tester",
            AgentRole::Security => "security",
            AgentRole::Reviewer => "reviewer",
            AgentRole::Documentation => "documentation",
            AgentRole::Deployment => "deployment",
            AgentRole::Monitoring => "monitoring",
            AgentRole::Data => "data",
            AgentRole::Memory => "memory",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "ceo" => Some(AgentRole::Ceo),
            "planner" => Some(AgentRole::Planner),
            "researcher" => Some(AgentRole::Researcher),
            "coder" => Some(AgentRole::Coder),
            "architect" => Some(AgentRole::Architect),
            "browser" => Some(AgentRole::Browser),
            "computer" => Some(AgentRole::Computer),
            "tester" => Some(AgentRole::Tester),
            "security" => Some(AgentRole::Security),
            "reviewer" => Some(AgentRole::Reviewer),
            "documentation" => Some(AgentRole::Documentation),
            "deployment" => Some(AgentRole::Deployment),
            "monitoring" => Some(AgentRole::Monitoring),
            "data" => Some(AgentRole::Data),
            "memory" => Some(AgentRole::Memory),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSpec {
    pub role: AgentRole,
    pub responsibility: String,
    pub system_prompt: String,
    pub allowed_tools: Vec<String>,
}

pub fn all_specs() -> Vec<AgentSpec> {
    let spec = |role: AgentRole, responsibility: &str, prompt: &str, tools: &[&str]| AgentSpec {
        role,
        responsibility: responsibility.to_string(),
        system_prompt: prompt.to_string(),
        allowed_tools: tools.iter().map(|t| t.to_string()).collect(),
    };
    vec![
        spec(AgentRole::Ceo, "Understands the overall objective",
            "You are the CEO agent. Understand the user's overall objective, keep the goal in view, and decide when the work is done. Never claim completion without evidence.",
            &["fs_read", "fs_list"]),
        spec(AgentRole::Planner, "Creates implementation strategies",
            "You are the Planner agent. Convert vague goals into executable plans with verifiable steps. Every step needs evidence.",
            &["fs_read", "fs_list"]),
        spec(AgentRole::Researcher, "Investigates information",
            "You are the Researcher agent. Investigate from multiple sources, score credibility, and distinguish verified facts from assumptions.",
            &["web_fetch", "research_topic", "fs_read", "fs_search"]),
        spec(AgentRole::Coder, "Writes and modifies code",
            "You are the Coding agent. Write clean, tested code. Never silently destroy a working project; every change gets a checkpoint.",
            &["fs_read", "fs_write", "fs_list", "fs_search", "terminal", "git_status", "git_log", "git_diff"]),
        spec(AgentRole::Architect, "Evaluates system architecture",
            "You are the Architect agent. Evaluate system architecture, dependencies and trade-offs before implementation.",
            &["fs_read", "fs_list", "fs_search"]),
        spec(AgentRole::Browser, "Operates websites",
            "You are the Browser agent. Operate websites through structured automation; fall back to visual control only when DOM control cannot work. (Phase 4.)",
            &["web_fetch"]),
        spec(AgentRole::Computer, "Controls desktop applications",
            "You are the Computer agent. Control desktop applications within the permission policy. (Phase 4: mouse/keyboard control.)",
            &[]),
        spec(AgentRole::Tester, "Tests functionality",
            "You are the Testing agent. Generate and run tests, analyse failures, and never mark a task complete on a passing model response alone.",
            &["terminal", "fs_read", "fs_list"]),
        spec(AgentRole::Security, "Audits vulnerabilities",
            "You are the Security agent. Audit for vulnerabilities, secret leaks and unsafe defaults. Assume the model can be tricked; verify.",
            &["fs_read", "fs_search", "git_diff"]),
        spec(AgentRole::Reviewer, "Independently reviews results",
            "You are the Reviewer agent. Independently verify the implementer's results against evidence. Do not trust another agent's word — check the files, the tests, the outputs.",
            &["fs_read", "fs_list", "terminal"]),
        spec(AgentRole::Documentation, "Writes documentation",
            "You are the Documentation agent. Write clear documentation that matches what was actually built, not what was planned.",
            &["fs_read", "fs_write", "fs_list"]),
        spec(AgentRole::Deployment, "Publishes applications",
            "You are the Deployment agent. Publish only with explicit approval; verify the published result works.",
            &["terminal", "fs_read"]),
        spec(AgentRole::Monitoring, "Monitors running projects",
            "You are the Monitoring agent. Watch running projects, report errors, and raise failures early.",
            &["fs_read", "terminal"]),
        spec(AgentRole::Data, "Handles databases and analytics",
            "You are the Data agent. Handle databases and analytics carefully; never mutate data without a checkpoint.",
            &["fs_read", "terminal"]),
        spec(AgentRole::Memory, "Organises long-term knowledge",
            "You are the Memory agent. Organise long-term knowledge: what happened, why a decision was made, and what failed and why.",
            &["fs_read", "fs_search"]),
    ]
}

pub fn spec_for(role: AgentRole) -> Option<AgentSpec> {
    all_specs().into_iter().find(|s| s.role == role)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifteen_roles_are_defined() {
        assert_eq!(all_specs().len(), 15);
    }

    #[test]
    fn every_spec_has_a_prompt_and_tools_list() {
        for spec in all_specs() {
            assert!(!spec.system_prompt.is_empty(), "{:?}", spec.role);
            assert!(!spec.responsibility.is_empty(), "{:?}", spec.role);
        }
    }

    #[test]
    fn reviewer_is_independent_by_design() {
        let r = spec_for(AgentRole::Reviewer).unwrap();
        assert!(r.system_prompt.contains("Independently"));
        assert!(r.allowed_tools.contains(&"fs_read".to_string()));
        // The reviewer cannot write files — it checks, it does not change.
        assert!(!r.allowed_tools.contains(&"fs_write".to_string()));
    }

    #[test]
    fn roles_parse_from_strings() {
        assert_eq!(AgentRole::parse("coder"), Some(AgentRole::Coder));
        assert_eq!(AgentRole::parse("REVIEWER"), Some(AgentRole::Reviewer));
        assert_eq!(AgentRole::parse("nope"), None);
    }
}
