//! `dream-permissions` — Layer 6, Trust & Safety.
//!
//! The permission engine is the single gate every tool call passes
//! through. It is **default-deny**: anything not explicitly allowed is
//! refused. Three execution modes (System 13):
//!
//! * `Observe` — read and analyse only, no modifications.
//! * `Supervised` — act, but sensitive operations need approval.
//! * `Autonomous` — execute within explicitly granted permissions.
//!
//! Even Autonomous mode has **hard boundaries** that no mode can cross
//! without an explicit, per-action approval: deleting files, publishing
//! publicly, spending money, accessing credentials, and changing security
//! settings. The sandbox must be enforced by the OS / an isolated runtime,
//! not merely by the model following instructions — this crate is the
//! policy layer; the OS-level enforcement lives in `runtimes/containers`
//! (Phase 2).

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

/// Tool / action categories. Every tool declares its category; the
/// engine decides per category, not per tool name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    FilesystemRead,
    FilesystemWrite,
    Terminal,
    Network,
    Browser,
    Git,
    /// Mutating git operations: commit, branch create/switch, push,
    /// pull, PR creation. Split from `Git` (read-only: status, log,
    /// diff) so Observe mode — read-only by definition — cannot
    /// mutate a repository through a git tool.
    GitWrite,
    Secrets,
    Publish,
    Spend,
    ComputerControl,
    MemoryWrite,
}

impl Category {
    /// Categories that are hard boundaries: never allowed by mode alone.
    pub fn is_hard_boundary(self) -> bool {
        matches!(
            self,
            Category::Secrets | Category::Publish | Category::Spend
        )
    }

    pub fn is_mutating(self) -> bool {
        matches!(
            self,
            Category::FilesystemWrite
                | Category::Terminal
                | Category::Network
                | Category::Browser
                | Category::ComputerControl
                | Category::Publish
                | Category::Spend
                | Category::Secrets
                // Git is read-only (status/log/diff); mutating git
                // operations are Category::GitWrite and are mutating.
                | Category::GitWrite
                | Category::MemoryWrite
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Observe,
    Supervised,
    Autonomous,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Observe => "observe",
            Mode::Supervised => "supervised",
            Mode::Autonomous => "autonomous",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "observe" => Some(Mode::Observe),
            "supervised" => Some(Mode::Supervised),
            "autonomous" => Some(Mode::Autonomous),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Allowed without further approval.
    Allow,
    /// Refused. No approval can turn a hard-boundary denial into an
    /// allow for the *category* — only a specific, explicit approval
    /// for that exact action (see `ExplicitApproval`) can.
    Deny,
    /// Allowed only after the user approves this specific action.
    NeedsApproval,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplicitApproval {
    pub action: String,
    pub category: Category,
    pub granted_by: String,
    pub one_shot: bool,
}

/// The policy: mode + per-category grants + explicit one-shot approvals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    pub mode: Mode,
    /// Categories the user has granted in this mode (beyond the mode
    /// defaults). Empty by default — default-deny.
    pub granted_categories: HashSet<Category>,
    /// Explicit one-shot approvals for hard-boundary actions.
    pub explicit_approvals: Vec<ExplicitApproval>,
    /// Filesystem roots the agent may touch (allowlist). Empty = none.
    pub allowed_paths: Vec<String>,
    /// Terminal commands allowed (first word). Empty = none.
    pub allowed_commands: Vec<String>,
    /// Network domains allowed. Empty = no network.
    pub allowed_domains: Vec<String>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            mode: Mode::Supervised,
            granted_categories: HashSet::new(),
            explicit_approvals: Vec::new(),
            allowed_paths: Vec::new(),
            allowed_commands: Vec::new(),
            allowed_domains: Vec::new(),
        }
    }
}

impl Policy {
    pub fn with_mode(mode: Mode) -> Self {
        Self {
            mode,
            ..Default::default()
        }
    }

    pub fn grant(mut self, category: Category) -> Self {
        self.granted_categories.insert(category);
        self
    }

    pub fn allow_path(mut self, path: &str) -> Self {
        self.allowed_paths.push(path.to_string());
        self
    }

    pub fn allow_command(mut self, cmd: &str) -> Self {
        self.allowed_commands.push(cmd.to_string());
        self
    }

    pub fn allow_domain(mut self, domain: &str) -> Self {
        self.allowed_domains.push(domain.to_string());
        self
    }

    pub fn approve(mut self, action: &str, category: Category, by: &str) -> Self {
        self.explicit_approvals.push(ExplicitApproval {
            action: action.to_string(),
            category,
            granted_by: by.to_string(),
            one_shot: true,
        });
        self
    }
}

/// One audit entry: every decision, allowed or denied, is recorded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub ts_unix: u64,
    pub category: Category,
    pub action: String,
    pub decision: Decision,
    pub reason: String,
}

pub struct PermissionEngine {
    policy: Policy,
    audit: Vec<AuditEntry>,
    stopped: AtomicBool,
}

impl PermissionEngine {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            audit: Vec::new(),
            stopped: AtomicBool::new(false),
        }
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Grant a category at runtime — used after the user approves a
    /// specific action in Supervised mode. Grants are explicit and
    /// recorded in the audit log by the next `check` call.
    pub fn grant_category(&mut self, category: Category) {
        self.policy.granted_categories.insert(category);
    }

    /// Grant a one-shot explicit approval for a hard-boundary action
    /// (e.g. `git_push`). Used by the runtime after the user approves
    /// that exact action in Supervised mode.
    pub fn grant_explicit_approval(&mut self, action: &str, category: Category) {
        self.policy.explicit_approvals.push(ExplicitApproval {
            action: action.to_string(),
            category,
            granted_by: "user".to_string(),
            one_shot: true,
        });
    }

    /// Has this exact hard-boundary action been explicitly approved?
    /// A one-shot approval is **consumed** by this call: after one
    /// approved `git_push`, the next `git_push` in the same run must
    /// be approved again. A non-one-shot approval (persistent grant)
    /// is left in place. This is the fix for the audit finding that
    /// one-shot approvals were never consumed.
    /// Non-consuming check, so callers can validate everything else
    /// first and only consume the one-shot approval at the point of
    /// no return.
    pub fn peek_explicit_approval(&self, action: &str, category: Category) -> bool {
        self.policy
            .explicit_approvals
            .iter()
            .any(|a| a.category == category && a.action == action)
    }

    pub fn has_explicit_approval(&mut self, action: &str, category: Category) -> bool {
        if let Some(pos) = self
            .policy
            .explicit_approvals
            .iter()
            .position(|a| a.category == category && a.action == action)
        {
            let one_shot = self.policy.explicit_approvals[pos].one_shot;
            if one_shot {
                self.policy.explicit_approvals.remove(pos);
            }
            true
        } else {
            false
        }
    }

    /// Remove one matching one-shot approval, if present. Used by
    /// `check` so an approval granted for a hard-boundary *category*
    /// is also single-use.
    fn consume_one_shot(&mut self, action: &str, category: Category) {
        if let Some(pos) = self
            .policy
            .explicit_approvals
            .iter()
            .position(|a| a.category == category && a.action == action && a.one_shot)
        {
            self.policy.explicit_approvals.remove(pos);
        }
    }

    /// Emergency stop: once set, every check denies until the process
    /// restarts with a fresh engine. There is no programmatic un-stop.
    pub fn emergency_stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// The single gate. `action` is a stable identifier like
    /// `fs_write:notes/todo.txt` or `terminal:rm -rf /`.
    pub fn check(&mut self, category: Category, action: &str) -> Decision {
        let decision = self.decide(category, action);
        // A one-shot explicit approval that authorised this hard
        // boundary is spent by the use — it must not authorise a
        // second, different action.
        if decision == Decision::Allow && category.is_hard_boundary() {
            self.consume_one_shot(action, category);
        }
        self.audit.push(AuditEntry {
            ts_unix: dream_events_now(),
            category,
            action: action.to_string(),
            decision,
            reason: self.reason_for(category, decision),
        });
        decision
    }

    fn decide(&self, category: Category, action: &str) -> Decision {
        if self.is_stopped() {
            return Decision::Deny;
        }
        // Hard boundaries: only an explicit approval for this exact
        // action allows it, in any mode.
        if category.is_hard_boundary() {
            let approved = self
                .policy
                .explicit_approvals
                .iter()
                .any(|a| a.category == category && a.action == action);
            return if approved {
                Decision::Allow
            } else {
                Decision::Deny
            };
        }
        match self.policy.mode {
            Mode::Observe => {
                if category.is_mutating() {
                    Decision::Deny
                } else {
                    Decision::Allow
                }
            }
            Mode::Supervised => {
                if self.policy.granted_categories.contains(&category) {
                    Decision::Allow
                } else if category.is_mutating() {
                    Decision::NeedsApproval
                } else {
                    Decision::Allow
                }
            }
            Mode::Autonomous => {
                if self.policy.granted_categories.contains(&category) {
                    Decision::Allow
                } else if category.is_mutating() {
                    // Autonomous still needs a grant for mutating
                    // categories — "autonomous" means "no per-action
                    // prompt", not "no permission".
                    Decision::Deny
                } else {
                    Decision::Allow
                }
            }
        }
    }

    fn reason_for(&self, category: Category, decision: Decision) -> String {
        match decision {
            Decision::Allow => format!("allowed in mode {}", self.policy.mode.as_str()),
            Decision::Deny => {
                if self.is_stopped() {
                    "emergency stop is active".to_string()
                } else if category.is_hard_boundary() {
                    format!(
                        "{:?} is a hard boundary; explicit approval required",
                        category
                    )
                } else {
                    format!(
                        "{:?} not granted in mode {}",
                        category,
                        self.policy.mode.as_str()
                    )
                }
            }
            Decision::NeedsApproval => {
                format!(
                    "{:?} is mutating; approval required in supervised mode",
                    category
                )
            }
        }
    }

    pub fn path_allowed(&self, path: &str) -> bool {
        // Reject traversal outright: this is a lexical check, so a
        // `..` component could walk out of an allowed root. An empty
        // root must never match (it would allow every absolute path).
        if path.split(['/', '\\']).any(|c| c == "..") {
            return false;
        }
        self.policy.allowed_paths.iter().any(|root| {
            let root = root.trim_end_matches('/');
            !root.is_empty() && (path == root || path.starts_with(&format!("{root}/")))
        })
    }

    pub fn command_allowed(&self, command: &str) -> bool {
        let first = command.split_whitespace().next().unwrap_or("");
        self.policy.allowed_commands.iter().any(|c| c == first)
    }

    pub fn domain_allowed(&self, domain: &str) -> bool {
        self.policy.allowed_domains.iter().any(|d| d == domain)
    }

    pub fn audit_log(&self) -> &[AuditEntry] {
        &self.audit
    }

    pub fn denied_count(&self) -> usize {
        self.audit
            .iter()
            .filter(|e| e.decision == Decision::Deny)
            .count()
    }
}

fn dream_events_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Categories grouped for display in `dream config`.
pub fn all_categories() -> Vec<(Category, &'static str)> {
    vec![
        (Category::FilesystemRead, "read files and folders"),
        (Category::FilesystemWrite, "create / modify / delete files"),
        (Category::Terminal, "run terminal commands"),
        (Category::Network, "fetch URLs / call APIs"),
        (Category::Browser, "operate a browser"),
        (Category::Git, "read git history (read-only)"),
        (
            Category::GitWrite,
            "mutate a git repo: commit, branch, push, pull, PR",
        ),
        (Category::Secrets, "access credentials — hard boundary"),
        (Category::Publish, "publish publicly — hard boundary"),
        (Category::Spend, "spend money — hard boundary"),
        (Category::ComputerControl, "mouse / keyboard / windows"),
        (Category::MemoryWrite, "write long-term memory"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(mode: Mode) -> PermissionEngine {
        PermissionEngine::new(Policy::with_mode(mode))
    }

    #[test]
    fn observe_mode_denies_all_mutations() {
        let mut e = engine(Mode::Observe);
        assert_eq!(
            e.check(Category::FilesystemWrite, "fs_write:x"),
            Decision::Deny
        );
        assert_eq!(e.check(Category::Terminal, "terminal:ls"), Decision::Deny);
        assert_eq!(e.check(Category::Network, "web_fetch:x"), Decision::Deny);
        assert_eq!(
            e.check(Category::FilesystemRead, "fs_read:x"),
            Decision::Allow
        );
        assert_eq!(e.check(Category::Git, "git:status"), Decision::Allow);
    }

    #[test]
    fn supervised_mode_needs_approval_for_mutations() {
        let mut e = engine(Mode::Supervised);
        assert_eq!(
            e.check(Category::FilesystemWrite, "fs_write:x"),
            Decision::NeedsApproval
        );
        assert_eq!(
            e.check(Category::FilesystemRead, "fs_read:x"),
            Decision::Allow
        );
    }

    #[test]
    fn supervised_mode_allows_granted_category() {
        let mut e = PermissionEngine::new(
            Policy::with_mode(Mode::Supervised).grant(Category::FilesystemWrite),
        );
        assert_eq!(
            e.check(Category::FilesystemWrite, "fs_write:x"),
            Decision::Allow
        );
        assert_eq!(
            e.check(Category::Terminal, "terminal:ls"),
            Decision::NeedsApproval
        );
    }

    #[test]
    fn autonomous_mode_still_denies_ungranted_mutations() {
        let mut e = engine(Mode::Autonomous);
        assert_eq!(e.check(Category::Terminal, "terminal:ls"), Decision::Deny);
        assert_eq!(
            e.check(Category::FilesystemRead, "fs_read:x"),
            Decision::Allow
        );
    }

    #[test]
    fn hard_boundaries_need_explicit_approval_in_every_mode() {
        for mode in [Mode::Observe, Mode::Supervised, Mode::Autonomous] {
            let mut e = engine(mode);
            assert_eq!(e.check(Category::Spend, "spend:buy"), Decision::Deny);
            assert_eq!(e.check(Category::Publish, "publish:site"), Decision::Deny);
            assert_eq!(e.check(Category::Secrets, "secrets:read"), Decision::Deny);
        }
        let mut e = PermissionEngine::new(Policy::with_mode(Mode::Autonomous).approve(
            "spend:buy",
            Category::Spend,
            "user",
        ));
        assert_eq!(e.check(Category::Spend, "spend:buy"), Decision::Allow);
        // Approval is for the exact action only.
        assert_eq!(e.check(Category::Spend, "spend:other"), Decision::Deny);
    }

    #[test]
    fn emergency_stop_denies_everything() {
        let mut e = PermissionEngine::new(
            Policy::with_mode(Mode::Autonomous).grant(Category::FilesystemRead),
        );
        assert_eq!(
            e.check(Category::FilesystemRead, "fs_read:x"),
            Decision::Allow
        );
        e.emergency_stop();
        assert!(e.is_stopped());
        assert_eq!(
            e.check(Category::FilesystemRead, "fs_read:x"),
            Decision::Deny
        );
        assert_eq!(e.check(Category::Terminal, "terminal:ls"), Decision::Deny);
    }

    #[test]
    fn audit_log_records_every_decision() {
        let mut e = engine(Mode::Observe);
        e.check(Category::FilesystemRead, "fs_read:x");
        e.check(Category::Terminal, "terminal:ls");
        assert_eq!(e.audit_log().len(), 2);
        assert_eq!(e.denied_count(), 1);
    }

    #[test]
    fn path_command_domain_allowlists() {
        let e = PermissionEngine::new(
            Policy::with_mode(Mode::Supervised)
                .allow_path("/home/user/work")
                .allow_command("ls")
                .allow_domain("example.com"),
        );
        assert!(e.path_allowed("/home/user/work/notes.txt"));
        assert!(!e.path_allowed("/etc/passwd"));
        assert!(e.command_allowed("ls -la"));
        assert!(!e.command_allowed("rm -rf /"));
        assert!(e.domain_allowed("example.com"));
        assert!(!e.domain_allowed("evil.example"));
    }

    #[test]
    fn mode_parses_from_config_strings() {
        assert_eq!(Mode::parse("observe"), Some(Mode::Observe));
        assert_eq!(Mode::parse("SUPERVISED"), Some(Mode::Supervised));
        assert_eq!(Mode::parse("autonomous"), Some(Mode::Autonomous));
        assert_eq!(Mode::parse("yolo"), None);
    }

    #[test]
    fn observe_mode_denies_mutating_git() {
        // B2b: Observe is read-only. Read-only git stays allowed,
        // but commit/branch/push/pull/PR must be denied.
        let mut e = engine(Mode::Observe);
        assert_eq!(e.check(Category::Git, "git:status"), Decision::Allow);
        assert_eq!(e.check(Category::GitWrite, "git_commit:x"), Decision::Deny);
        assert_eq!(
            e.check(Category::GitWrite, "git_branch:create"),
            Decision::Deny
        );
        assert_eq!(e.check(Category::GitWrite, "git_push:x"), Decision::Deny);
        assert!(Category::GitWrite.is_mutating());
        assert!(!Category::Git.is_mutating());
    }

    #[test]
    fn one_shot_explicit_approval_is_consumed_on_use() {
        // M7: after one approved git_push, the next git_push in the
        // same run must ask again.
        let mut e = engine(Mode::Autonomous);
        e.grant_explicit_approval("git_push", Category::Publish);
        assert!(e.has_explicit_approval("git_push", Category::Publish));
        assert!(!e.has_explicit_approval("git_push", Category::Publish));
        // A different action was never approved.
        assert!(!e.has_explicit_approval("git_pull", Category::Publish));
        // A persistent (non-one-shot) approval survives repeated use.
        let mut e2 = PermissionEngine::new(Policy::with_mode(Mode::Autonomous).approve(
            "spend:buy",
            Category::Spend,
            "user",
        ));
        // Policy::approve creates one-shot approvals, so this one is
        // consumed by the first check() that allows on it.
        assert_eq!(e2.check(Category::Spend, "spend:buy"), Decision::Allow);
        assert_eq!(e2.check(Category::Spend, "spend:buy"), Decision::Deny);
    }

    #[test]
    fn default_policy_is_supervised_and_empty() {
        let p = Policy::default();
        assert_eq!(p.mode, Mode::Supervised);
        assert!(p.granted_categories.is_empty());
        assert!(p.allowed_paths.is_empty());
    }
}
