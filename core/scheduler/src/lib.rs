//! `dream-scheduler` — Layer 4, Autonomous Orchestration: scheduled work.
//!
//! Recurring and one-off scheduled tasks (System 11). Phase 1 keeps
//! scheduling in-process and time-based (interval in seconds); cron
//! expressions and persistent schedules are Phase 3.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: String,
    pub name: String,
    pub goal: String,
    pub interval_secs: u64,
    pub next_run_unix: u64,
    pub enabled: bool,
    pub run_count: u64,
}

pub struct Scheduler {
    tasks: Vec<ScheduledTask>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self { tasks: Vec::new() }
    }

    pub fn add(&mut self, task: ScheduledTask) {
        self.tasks.push(task);
    }

    pub fn tasks(&self) -> &[ScheduledTask] {
        &self.tasks
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.enabled = enabled;
            true
        } else {
            false
        }
    }

    /// Tasks whose next run time has arrived, in due order.
    pub fn due(&self, now_unix: u64) -> Vec<&ScheduledTask> {
        let mut due: Vec<&ScheduledTask> = self
            .tasks
            .iter()
            .filter(|t| t.enabled && t.next_run_unix <= now_unix)
            .collect();
        due.sort_by_key(|t| t.next_run_unix);
        due
    }

    /// Mark a task as run: advance its next run by its interval.
    pub fn mark_run(&mut self, id: &str, now_unix: u64) -> bool {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.run_count += 1;
            t.next_run_unix = now_unix + t.interval_secs;
            true
        } else {
            false
        }
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, next: u64) -> ScheduledTask {
        ScheduledTask {
            id: id.into(),
            name: id.into(),
            goal: "do thing".into(),
            interval_secs: 60,
            next_run_unix: next,
            enabled: true,
            run_count: 0,
        }
    }

    #[test]
    fn due_returns_only_enabled_and_ready_tasks() {
        let mut s = Scheduler::new();
        s.add(task("a", 100));
        s.add(task("b", 500));
        let mut c = task("c", 100);
        c.enabled = false;
        s.add(c);
        let due = s.due(200);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "a");
    }

    #[test]
    fn mark_run_advances_next_run() {
        let mut s = Scheduler::new();
        s.add(task("a", 100));
        assert!(s.mark_run("a", 200));
        assert_eq!(s.tasks()[0].next_run_unix, 260);
        assert_eq!(s.tasks()[0].run_count, 1);
        assert!(!s.mark_run("missing", 200));
    }

    #[test]
    fn set_enabled_toggles() {
        let mut s = Scheduler::new();
        s.add(task("a", 100));
        assert!(s.set_enabled("a", false));
        assert!(s.due(1000).is_empty());
        assert!(!s.set_enabled("missing", true));
    }
}
