//! `dream-cron` — scheduled automation (Phase 7, System 11).
//!
//! A real 5-field cron implementation in Rust — no shelling out
//! to the system cron. Schedules are persisted as JSON in
//! `<data_dir>/schedules.json` and executed by the `dream serve`
//! / `dream schedule run` process (a tick loop, 30 s), or on
//! demand with `dream schedule run-now <name>`.
//!
//! Cron fields: `minute hour day-of-month month day-of-week`
//! (`0 9 * * *` = 09:00 every day). Each field supports `*`,
//! lists (`1,15`), ranges (`9-17`), steps (`*/15`, `9-17/2`)
//! and month/day names (`jan`, `mon`). Day-of-month and
//! day-of-week follow the standard cron rule: when both are
//! restricted, a run happens when *either* matches.
//!
//! Times are local time (via `date` arithmetic on the Unix
//! timestamp, using the system timezone offset read from the
//! environment — no external time crate is used).

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    pub minutes: BTreeSet<u32>,
    pub hours: BTreeSet<u32>,
    pub days_of_month: BTreeSet<u32>,
    pub months: BTreeSet<u32>,
    pub days_of_week: BTreeSet<u32>,
    /// True when the day-of-month field was `*` (unrestricted).
    pub dom_star: bool,
    /// True when the day-of-week field was `*` (unrestricted).
    pub dow_star: bool,
    pub original: String,
}

const MONTH_NAMES: &[(&str, u32)] = &[
    ("jan", 1),
    ("feb", 2),
    ("mar", 3),
    ("apr", 4),
    ("may", 5),
    ("jun", 6),
    ("jul", 7),
    ("aug", 8),
    ("sep", 9),
    ("oct", 10),
    ("nov", 11),
    ("dec", 12),
];
const DOW_NAMES: &[(&str, u32)] = &[
    ("sun", 0),
    ("mon", 1),
    ("tue", 2),
    ("wed", 3),
    ("thu", 4),
    ("fri", 5),
    ("sat", 6),
];

fn parse_field(field: &str, min: u32, max: u32, names: &[(&str, u32)]) -> Result<BTreeSet<u32>> {
    let mut out = BTreeSet::new();
    if field.trim().is_empty() {
        return Err(anyhow!("empty cron field"));
    }
    for part in field.split(',') {
        let part = part.trim().to_ascii_lowercase();
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s
                    .parse()
                    .map_err(|_| anyhow!("bad cron step '{}' in '{}'", s, field))?;
                if step == 0 {
                    return Err(anyhow!("cron step cannot be 0 in '{}'", field));
                }
                (r.to_string(), step)
            }
            None => (part.clone(), 1),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (parse_value(a, names)?, parse_value(b, names)?)
        } else {
            let v = parse_value(&range, names)?;
            (v, v)
        };
        if lo > hi {
            return Err(anyhow!("cron range {}-{} is reversed", lo, hi));
        }
        if lo < min || hi > max {
            return Err(anyhow!(
                "cron value out of range ({}-{} allowed): {}",
                min,
                max,
                range
            ));
        }
        let mut v = lo as u64;
        while v <= hi as u64 {
            out.insert(v as u32);
            v += step as u64;
        }
    }
    Ok(out)
}

fn parse_value(s: &str, names: &[(&str, u32)]) -> Result<u32> {
    if let Some((_, v)) = names.iter().find(|(n, _)| *n == s) {
        return Ok(*v);
    }
    // Sunday may be written as 7.
    if s == "7" && names.len() == 7 {
        return Ok(0);
    }
    s.parse().map_err(|_| anyhow!("bad cron value '{}'", s))
}

impl CronExpr {
    pub fn parse(expr: &str) -> Result<Self> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(anyhow!(
                "cron expression needs exactly 5 fields (minute hour day-of-month month day-of-week), got {}: '{}'",
                fields.len(),
                expr
            ));
        }
        let dom_star = fields[2] == "*";
        let dow_star = fields[4] == "*";
        Ok(CronExpr {
            minutes: parse_field(fields[0], 0, 59, &[])?,
            hours: parse_field(fields[1], 0, 23, &[])?,
            days_of_month: parse_field(fields[2], 1, 31, &[])?,
            months: parse_field(fields[3], 1, 12, MONTH_NAMES)?,
            days_of_week: parse_field(fields[4], 0, 6, DOW_NAMES)?,
            dom_star,
            dow_star,
            original: expr.trim().to_string(),
        })
    }

    /// Does this Unix timestamp (seconds) match the expression?
    /// Uses the system local timezone offset.
    pub fn matches(&self, unix: u64) -> bool {
        self.matches_with_offset(unix, local_offset_secs(unix))
    }

    fn matches_with_offset(&self, unix: u64, offset: i64) -> bool {
        let (min, hour, dom, month, dow, _year) = local_parts_with_offset(unix, offset);
        if !self.minutes.contains(&min) || !self.hours.contains(&hour) {
            return false;
        }
        if !self.months.contains(&month) {
            return false;
        }
        let dom_match = self.days_of_month.contains(&dom);
        let dow_match = self.days_of_week.contains(&dow);
        match (self.dom_star, self.dow_star) {
            (true, true) => true,
            (true, false) => dow_match,
            (false, true) => dom_match,
            (false, false) => dom_match || dow_match,
        }
    }

    /// Next matching Unix timestamp strictly after `after`,
    /// scanning minute by minute for up to 366 days. The local
    /// timezone offset is read once and refreshed daily while
    /// scanning, so a DST change mid-scan is still handled — and
    /// the scan does not spawn a `date` process per minute.
    pub fn next_after(&self, after: u64) -> Option<u64> {
        // Align to the next minute boundary.
        let mut t = (after / 60 + 1) * 60;
        // 5 years: a Feb-29 schedule can be ~4 years out.
        let limit = after + 5 * 366 * 24 * 3600;
        let mut offset = local_offset_secs(t);
        let mut offset_day = t / 86400;
        while t <= limit {
            if t / 86400 != offset_day {
                offset_day = t / 86400;
                offset = local_offset_secs(t);
            }
            if self.matches_with_offset(t, offset) {
                return Some(t);
            }
            t += 60;
        }
        None
    }
}

/// Local timezone offset in seconds, from the system. Falls back
/// to UTC when it cannot be determined.
fn local_offset_secs(unix: u64) -> i64 {
    // Use the `date` command? No — pure Rust: read /etc/localtime
    // is complex; instead use the TZ-aware conversion below via
    // libc-free arithmetic on the `localtime` of the `time` crate?
    // Simplest reliable route in std-only Rust: spawn `date`.
    // It is a read-only, local, deterministic call.
    let out = std::process::Command::new("date")
        .args(["-d", &format!("@{}", unix), "+%z"])
        .output();
    if let Ok(out) = out {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if s.len() == 5 {
                let sign = if s.starts_with('-') { -1 } else { 1 };
                if let (Ok(h), Ok(m)) = (s[1..3].parse::<i64>(), s[3..5].parse::<i64>()) {
                    return sign * (h * 3600 + m * 60);
                }
            }
        }
    }
    0
}

/// Break a Unix timestamp into local (minute, hour, day, month,
/// weekday, year). Weekday: 0 = Sunday.
pub fn local_parts(unix: u64) -> (u32, u32, u32, u32, u32, i64) {
    local_parts_with_offset(unix, local_offset_secs(unix))
}

fn local_parts_with_offset(unix: u64, offset: i64) -> (u32, u32, u32, u32, u32, i64) {
    let local = unix as i64 + offset;
    let days = local.div_euclid(86400);
    let secs = local.rem_euclid(86400);
    let hour = (secs / 3600) as u32;
    let minute = ((secs % 3600) / 60) as u32;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    let weekday = (days + 4).rem_euclid(7) as u32; // 1970-01-01 was Thursday
    (minute, hour, day, month, weekday, year)
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// What a schedule runs: a workflow file, or a plain goal.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleKind {
    Workflow,
    Goal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub cron: String,
    pub kind: ScheduleKind,
    /// Workflow path (kind=workflow) or goal text (kind=goal).
    pub target: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default = "default_mode")]
    pub mode: String,
    pub enabled: bool,
    pub created_unix: u64,
    pub next_run_unix: Option<u64>,
    pub last_run_unix: Option<u64>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub run_count: u64,
}

fn default_mode() -> String {
    "autonomous".to_string()
}

impl Schedule {
    pub fn new(name: &str, cron: &str, kind: ScheduleKind, target: &str) -> Result<Self> {
        let expr = CronExpr::parse(cron)?;
        let now = now_unix();
        Ok(Schedule {
            id: format!(
                "sched-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            name: name.to_string(),
            cron: expr.original.clone(),
            kind,
            target: target.to_string(),
            workspace: String::new(),
            mode: default_mode(),
            enabled: true,
            created_unix: now,
            next_run_unix: expr.next_after(now),
            last_run_unix: None,
            last_status: None,
            run_count: 0,
        })
    }

    pub fn cron_expr(&self) -> Result<CronExpr> {
        CronExpr::parse(&self.cron)
    }

    /// Recompute the next run from `now` (used after a run, and
    /// when the cron expression changes).
    pub fn refresh_next(&mut self, now: u64) {
        if let Ok(expr) = self.cron_expr() {
            self.next_run_unix = expr.next_after(now);
        }
    }

    pub fn mark_run(&mut self, now: u64, status: &str) {
        self.last_run_unix = Some(now);
        self.last_status = Some(status.to_string());
        self.run_count += 1;
        self.refresh_next(now);
    }
}

/// The persisted schedule store: `<data_dir>/schedules.json`.
pub struct ScheduleStore {
    pub path: PathBuf,
    pub schedules: Vec<Schedule>,
}

impl ScheduleStore {
    pub fn open(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("schedules.json");
        let schedules = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        Ok(ScheduleStore { path, schedules })
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.path, serde_json::to_string_pretty(&self.schedules)?)?;
        Ok(())
    }

    pub fn add(&mut self, schedule: Schedule) -> Result<()> {
        if self.schedules.iter().any(|s| s.name == schedule.name) {
            return Err(anyhow!(
                "a schedule named '{}' already exists",
                schedule.name
            ));
        }
        self.schedules.push(schedule);
        self.save()
    }

    pub fn remove(&mut self, name: &str) -> Result<bool> {
        let before = self.schedules.len();
        self.schedules.retain(|s| s.name != name);
        let removed = self.schedules.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Schedule> {
        self.schedules.iter_mut().find(|s| s.name == name)
    }

    pub fn get(&self, name: &str) -> Option<&Schedule> {
        self.schedules.iter().find(|s| s.name == name)
    }

    /// Schedules whose next run has arrived (and are enabled),
    /// earliest first.
    pub fn due(&self, now: u64) -> Vec<&Schedule> {
        let mut due: Vec<&Schedule> = self
            .schedules
            .iter()
            .filter(|s| s.enabled && s.next_run_unix.map(|n| n <= now).unwrap_or(false))
            .collect();
        due.sort_by_key(|s| s.next_run_unix.unwrap_or(u64::MAX));
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_matches_every_minute() {
        let e = CronExpr::parse("* * * * *").unwrap();
        assert!(e.matches(1_700_000_000));
        // 1700000000 = 22:13:20 UTC; the next minute boundary is
        // 22:14:00 = 1700000040.
        assert_eq!(e.next_after(1_700_000_000), Some(1_700_000_040));
    }

    #[test]
    fn daily_9am_matches_only_at_9() {
        let e = CronExpr::parse("0 9 * * *").unwrap();
        // Find a 09:00 local timestamp by scanning from a known day.
        let base = 1_700_000_000u64 - (1_700_000_000u64 % 86400);
        let mut nine = None;
        for t in (base..base + 86400).step_by(3600) {
            let (_, h, _, _, _, _) = local_parts(t);
            if h == 9 {
                nine = Some(t);
                break;
            }
        }
        let nine = nine.unwrap();
        assert!(e.matches(nine));
        assert!(!e.matches(nine + 3600));
        assert_eq!(e.next_after(nine), Some(nine + 86400));
    }

    #[test]
    fn step_and_list_fields() {
        let e = CronExpr::parse("*/15 * * * *").unwrap();
        assert!(e.minutes.contains(&0));
        assert!(e.minutes.contains(&15));
        assert!(!e.minutes.contains(&7));
        let e = CronExpr::parse("0 9,17 * * mon-fri").unwrap();
        assert!(e.hours.contains(&9) && e.hours.contains(&17));
        assert!(e.days_of_week.contains(&1) && e.days_of_week.contains(&5));
        assert!(!e.days_of_week.contains(&0));
    }

    #[test]
    fn month_and_day_names() {
        let e = CronExpr::parse("0 0 1 jan *").unwrap();
        assert!(e.months.contains(&1));
        assert!(!e.months.contains(&2));
        let e = CronExpr::parse("0 0 * * sun").unwrap();
        assert!(e.days_of_week.contains(&0));
    }

    #[test]
    fn bad_expressions_rejected() {
        assert!(CronExpr::parse("0 9 * *").is_err());
        assert!(CronExpr::parse("0 25 * * *").is_err());
        assert!(CronExpr::parse("0 9 * * * *").is_err());
        assert!(CronExpr::parse("*/0 * * * *").is_err());
        assert!(CronExpr::parse("0 9 32 * *").is_err());
        assert!(CronExpr::parse("nonsense").is_err());
    }

    #[test]
    fn dom_or_dow_rule() {
        // Both restricted: either may match.
        let e = CronExpr::parse("0 0 1 * 0").unwrap();
        assert!(!e.dom_star && !e.dow_star);
        // 2026-11-01 00:00 UTC is a Sunday: matches both.
        // matches() is local-time aware, so assert against the UTC
        // offset explicitly — the VM may run in another timezone.
        let t = 1_793_491_200u64; // 2026-11-01 00:00 UTC
        let (_, _, dom, _, dow, _) = local_parts(t);
        assert_eq!(dom, 1);
        assert_eq!(dow, 0);
        assert!(e.matches_with_offset(t, 0));
    }

    #[test]
    fn local_parts_known_date() {
        // 2026-11-28 00:00 UTC is a Saturday (dow 6).
        let (_, _, dom, month, dow, year) = local_parts(1_795_824_000);
        // The VM is UTC (or UTC+6); allow either local date.
        assert!(year == 2026);
        assert!(month == 11);
        assert!((27..=28).contains(&dom));
        assert!((5..=6).contains(&dow));
    }

    #[test]
    fn schedule_store_roundtrip_and_due() {
        let dir = std::env::temp_dir().join(format!(
            "dream-cron-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = ScheduleStore::open(&dir).unwrap();
        assert!(store.schedules.is_empty());
        let mut s =
            Schedule::new("morning", "0 9 * * *", ScheduleKind::Goal, "write a digest").unwrap();
        s.next_run_unix = Some(1000);
        store.add(s).unwrap();
        assert!(store
            .add(Schedule::new("morning", "0 9 * * *", ScheduleKind::Goal, "dup").unwrap())
            .is_err());
        assert_eq!(store.due(999).len(), 0);
        assert_eq!(store.due(1000).len(), 1);
        let store2 = ScheduleStore::open(&dir).unwrap();
        assert_eq!(store2.schedules.len(), 1);
        let mut store2 = store2;
        assert!(store2.remove("morning").unwrap());
        assert!(!store2.remove("morning").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mark_run_advances_next() {
        let mut s =
            Schedule::new("x", "0 9 * * *", ScheduleKind::Workflow, "workflows/a.json").unwrap();
        let before = s.next_run_unix;
        s.mark_run(1_700_000_000, "ok");
        assert_eq!(s.run_count, 1);
        assert_eq!(s.last_status.as_deref(), Some("ok"));
        assert_ne!(s.next_run_unix, before);
    }
}
