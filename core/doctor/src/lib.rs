//! `dream-doctor` — installation health checks (Phase 8, System 20).
//!
//! `dream doctor` inspects the machine Dream Agent is installed on
//! and prints a health report. Every check is a real probe (run the
//! binary, connect to the port, write a probe file) — nothing is
//! assumed from the fact that the `dream` binary itself started.
//!
//! Statuses: `pass` (healthy), `warn` (works, but degraded or
//! missing something optional), `fail` (a required piece is broken),
//! `info` (a fact, not a verdict — e.g. an optional tool is absent).
//! Only `fail` makes the overall report unhealthy; `warn`/`info`
//! are reported, not hidden, so a user can tell the difference
//! between "works" and "works well".

use dream_sandbox::SandboxBackend;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One probe result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    /// Short machine-readable id, e.g. `rustc`.
    pub name: String,
    /// Human-readable label, e.g. `Rust toolchain`.
    pub label: String,
    /// `pass` | `warn` | `fail` | `info`.
    pub status: String,
    /// What was found, in one line.
    pub detail: String,
    /// What to do about it, when there is something to do.
    pub fix: Option<String>,
}

impl Check {
    pub fn pass(name: &str, label: &str, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            status: "pass".into(),
            detail: detail.into(),
            fix: None,
        }
    }
    pub fn warn(name: &str, label: &str, detail: impl Into<String>, fix: &str) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            status: "warn".into(),
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
    pub fn fail(name: &str, label: &str, detail: impl Into<String>, fix: &str) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            status: "fail".into(),
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
    pub fn info(name: &str, label: &str, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            status: "info".into(),
            detail: detail.into(),
            fix: None,
        }
    }
    pub fn is_fail(&self) -> bool {
        self.status == "fail"
    }
}

/// The full health report for one machine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub version: String,
    pub healthy: bool,
    pub checks: Vec<Check>,
}

impl DoctorReport {
    pub fn fails(&self) -> usize {
        self.checks.iter().filter(|c| c.is_fail()).count()
    }
    pub fn warnings(&self) -> usize {
        self.checks.iter().filter(|c| c.status == "warn").count()
    }
    /// One-line summary, e.g. `healthy: 8 pass, 2 warn, 0 fail`.
    pub fn summary_line(&self) -> String {
        let pass = self.checks.iter().filter(|c| c.status == "pass").count();
        let info = self.checks.iter().filter(|c| c.status == "info").count();
        format!(
            "{}: {} pass, {} warn, {} fail, {} info",
            if self.healthy { "healthy" } else { "UNHEALTHY" },
            pass,
            self.warnings(),
            self.fails(),
            info
        )
    }
}

/// Parse `rustc 1.100.1 (hash date)` into (1, 100, 1). Returns None
/// for anything that does not start with `rustc <semver>`.
pub fn parse_rustc_version(output: &str) -> Option<(u64, u64, u64)> {
    let first = output.split_whitespace().nth(1)?;
    if !output.trim_start().starts_with("rustc ") {
        return None;
    }
    let mut parts = first.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u64 = parts
        .next()
        .unwrap_or("0")
        .trim_end_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()?;
    Some((major, minor, patch))
}

/// Find an executable on `PATH` (and, for `cargo`/`rustc`, in the
/// usual `$HOME/.cargo/bin`). Returns the full path when found.
pub fn command_available(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() && is_executable(&candidate) {
            return Some(candidate);
        }
    }
    // rustup installs into $HOME/.cargo/bin, which is not always on
    // PATH in non-interactive shells.
    if let Ok(home) = std::env::var("HOME") {
        let candidate = PathBuf::from(home).join(".cargo").join("bin").join(name);
        if candidate.is_file() && is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Run a command and return its stdout, or None when it cannot be
/// started or exits non-zero. The program is resolved the same way
/// `command_available` resolves it (PATH, then `$HOME/.cargo/bin`),
/// so a Rust installed by rustup is found even when the shell's
/// PATH does not include it.
pub fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let resolved = command_available(program)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| program.to_string());
    let out = std::process::Command::new(resolved)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Check the Rust toolchain. Dream Agent 1.0.0 builds with Rust
/// 1.75+; anything older fails the check (the workspace uses
/// editions and APIs that need it).
pub fn check_rust() -> Check {
    match run_capture("rustc", &["--version"]) {
        Some(output) => match parse_rustc_version(&output) {
            Some((major, minor, _)) if major > 1 || (major == 1 && minor >= 75) => {
                Check::pass("rustc", "Rust toolchain", output)
            }
            Some(_) => Check::fail(
                "rustc",
                "Rust toolchain",
                format!("{} — Dream Agent needs Rust 1.75 or newer", output),
                "Update Rust: rustup update stable",
            ),
            None => Check::fail(
                "rustc",
                "Rust toolchain",
                format!("could not parse version from: {}", output),
                "Reinstall Rust: https://rustup.rs",
            ),
        },
        None => Check::fail(
            "rustc",
            "Rust toolchain",
            "rustc not found on PATH",
            "Install Rust: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
        ),
    }
}

/// Check one binary is present. Required tools fail when missing;
/// optional ones report `info` (they enable a feature, they are not
/// needed to run).
pub fn check_tool(name: &str, label: &str, required: bool, fix: &str) -> Check {
    match command_available(name) {
        Some(path) => Check::pass(name, label, format!("{} ({})", name, path.display())),
        None => {
            if required {
                Check::fail(name, label, format!("{} not found on PATH", name), fix)
            } else {
                Check::info(name, label, format!("{} not installed (optional)", name))
            }
        }
    }
}

/// Check the data directory exists and is writable: create it, write
/// a probe file, read it back, delete it. A read-only or missing
/// home directory fails here instead of halfway through a run.
pub fn check_data_dir(data_dir: &Path) -> Check {
    if let Err(e) = std::fs::create_dir_all(data_dir) {
        return Check::fail(
            "data-dir",
            "Data directory",
            format!("cannot create {}: {}", data_dir.display(), e),
            "Check $HOME is writable, or pass --data-dir <writable path>",
        );
    }
    let probe = data_dir.join(".dream-doctor-probe");
    match std::fs::File::create(&probe)
        .and_then(|mut f| f.write_all(b"doctor-probe"))
        .and_then(|_| std::fs::read_to_string(&probe))
    {
        Ok(text) if text == "doctor-probe" => {
            let _ = std::fs::remove_file(&probe);
            Check::pass(
                "data-dir",
                "Data directory",
                format!("{} is writable", data_dir.display()),
            )
        }
        Ok(_) => Check::fail(
            "data-dir",
            "Data directory",
            format!("probe file in {} read back corrupted", data_dir.display()),
            "Check the filesystem for errors",
        ),
        Err(e) => Check::fail(
            "data-dir",
            "Data directory",
            format!("cannot write to {}: {}", data_dir.display(), e),
            "Check permissions on the data directory",
        ),
    }
}

/// Check the API token. No token is a warning, not a failure: the
/// API binds to localhost only without one, which is safe — but
/// `dream serve --expose` without a token would serve the API to
/// the whole network unauthenticated.
pub fn check_api_token(token: Option<&str>) -> Check {
    match token {
        Some(t) if !t.trim().is_empty() => Check::pass(
            "api-token",
            "API token",
            format!("DREAM_API_TOKEN is set ({} chars, not shown)", t.len()),
        ),
        _ => Check::warn(
            "api-token",
            "API token",
            "DREAM_API_TOKEN is not set — the API is localhost-only, which is safe",
            "Set DREAM_API_TOKEN before `dream serve --expose`, or keep the API on localhost",
        ),
    }
}

/// Check which sandbox backend the OS can actually provide.
/// `RestrictedProcess` (no isolation beyond policy) is a warning:
/// untrusted code still runs, just less isolated.
pub fn check_sandbox() -> Check {
    let backend = SandboxBackend::detect();
    match backend {
        SandboxBackend::Docker => Check::pass(
            "sandbox",
            "Sandbox backend",
            "Docker — full container isolation".to_string(),
        ),
        SandboxBackend::Bubblewrap => Check::pass(
            "sandbox",
            "Sandbox backend",
            "Bubblewrap — user + network namespaces".to_string(),
        ),
        SandboxBackend::UserNamespace => Check::pass(
            "sandbox",
            "Sandbox backend",
            "user-namespace unshare — namespace isolation".to_string(),
        ),
        SandboxBackend::RestrictedProcess => Check::warn(
            "sandbox",
            "Sandbox backend",
            "restricted process only — policy isolation, no OS namespace (Docker/Bubblewrap not available)",
            "Install Bubblewrap (bwrap) or Docker for real OS-level isolation",
        ),
    }
}

/// Try to open a TCP connection to `host:port` within the timeout.
/// Used for Ollama (`127.0.0.1:11434`): a local model is optional,
/// so an unreachable Ollama is `info`, never a failure.
pub fn tcp_reachable(addr: &str, timeout: Duration) -> bool {
    let Ok(sock) = addr.to_socket_addrs() else {
        return false;
    };
    sock.into_iter()
        .any(|a| TcpStream::connect_timeout(&a, timeout).is_ok())
}

pub fn check_ollama() -> Check {
    if tcp_reachable("127.0.0.1:11434", Duration::from_millis(500)) {
        Check::pass(
            "ollama",
            "Ollama (local models)",
            "reachable at http://127.0.0.1:11434".to_string(),
        )
    } else {
        Check::info(
            "ollama",
            "Ollama (local models)",
            "not reachable at http://127.0.0.1:11434 — the Demo provider runs offline instead"
                .to_string(),
        )
    }
}

/// Run every check and return the report. `api_token` is passed in
/// (read from the environment by the caller) so tests can control it
/// without touching process-global state.
pub fn run_doctor(data_dir: &Path, api_token: Option<&str>) -> DoctorReport {
    let mut checks = vec![
        check_rust(),
        check_tool(
            "cargo",
            "Cargo build tool",
            true,
            "Install Rust (cargo ships with it): https://rustup.rs",
        ),
        check_tool(
            "git",
            "Git",
            true,
            "Install git from your OS package manager",
        ),
        check_data_dir(data_dir),
        check_api_token(api_token),
        check_sandbox(),
        check_ollama(),
    ];
    // Optional system tools that unlock features. Absence is fine
    // and is reported as information, never as a failure.
    for (name, label) in [
        ("ffmpeg", "ffmpeg (vision colour sampling, audio probing)"),
        ("tesseract", "tesseract (OCR)"),
        ("whisper.cpp", "whisper.cpp (voice transcription)"),
        ("espeak-ng", "espeak-ng (text-to-speech)"),
        ("chromium", "Chromium (browser driver)"),
        ("bwrap", "Bubblewrap (sandbox backend)"),
        ("docker", "Docker (sandbox backend)"),
    ] {
        checks.push(check_tool(name, label, false, ""));
    }
    let healthy = !checks.iter().any(|c| c.is_fail());
    DoctorReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        healthy,
        checks,
    }
}

/// Render the report the way `dream doctor` prints it.
pub fn format_report(report: &DoctorReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("Dream Agent {} — doctor\n", report.version));
    for check in &report.checks {
        let mark = match check.status.as_str() {
            "pass" => "ok  ",
            "warn" => "WARN",
            "fail" => "FAIL",
            _ => "info",
        };
        out.push_str(&format!("  [{}] {}: {}\n", mark, check.label, check.detail));
        if let Some(fix) = &check.fix {
            if check.status == "fail" || check.status == "warn" {
                out.push_str(&format!("        fix: {}\n", fix));
            }
        }
    }
    out.push_str(&format!("\n{}\n", report.summary_line()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dream-doctor-test-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_rustc_version() {
        assert_eq!(
            parse_rustc_version("rustc 1.100.1 (3acc79c0c 2026-11-05)"),
            Some((1, 100, 1))
        );
        assert_eq!(parse_rustc_version("rustc 1.75.0"), Some((1, 75, 0)));
        assert_eq!(parse_rustc_version("not rustc"), None);
        assert_eq!(parse_rustc_version(""), None);
    }

    #[test]
    fn command_available_finds_real_binaries() {
        assert!(command_available("sh").is_some());
        assert!(command_available("definitely-not-a-real-binary-xyz").is_none());
    }

    #[test]
    fn run_capture_reads_stdout() {
        assert_eq!(run_capture("echo", &["hello"]), Some("hello".to_string()));
        assert_eq!(run_capture("false", &[]), None);
        assert_eq!(run_capture("no-such-command-xyz", &[]), None);
    }

    #[test]
    fn run_capture_finds_rustup_binaries_without_path() {
        // rustc lives in $HOME/.cargo/bin, which is not on PATH in
        // a non-interactive shell; run_capture must still find it.
        // (This failed before the fix: doctor reported "rustc not
        // found" on a machine with a working toolchain.)
        let out = run_capture("rustc", &["--version"]);
        assert!(
            out.map(|s| s.starts_with("rustc 1.")).unwrap_or(false),
            "rustc should be found via the $HOME/.cargo/bin fallback"
        );
    }

    #[test]
    fn rust_check_passes_on_this_toolchain() {
        let check = check_rust();
        assert_eq!(check.status, "pass", "{}", check.detail);
        assert!(check.detail.starts_with("rustc 1."));
    }

    #[test]
    fn data_dir_check_passes_on_writable_dir() {
        let dir = tmp_dir("data");
        let check = check_data_dir(&dir);
        assert_eq!(check.status, "pass", "{}", check.detail);
        assert!(
            !dir.join(".dream-doctor-probe").exists(),
            "probe file removed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_dir_check_creates_missing_dir() {
        let dir = tmp_dir("missing").join("nested").join("data");
        let check = check_data_dir(&dir);
        assert_eq!(check.status, "pass", "{}", check.detail);
        assert!(dir.is_dir());
        let _ = std::fs::remove_dir_all(tmp_dir("missing"));
    }

    #[test]
    fn api_token_check_warns_when_unset_and_passes_when_set() {
        assert_eq!(check_api_token(None).status, "warn");
        assert_eq!(check_api_token(Some("")).status, "warn");
        assert_eq!(check_api_token(Some("   ")).status, "warn");
        let ok = check_api_token(Some("secret-token-123"));
        assert_eq!(ok.status, "pass");
        assert!(
            !ok.detail.contains("secret-token-123"),
            "token never printed"
        );
    }

    #[test]
    fn tool_check_fails_required_and_infos_optional() {
        let req = check_tool("no-such-tool-xyz", "No Such Tool", true, "install it");
        assert_eq!(req.status, "fail");
        assert!(req.fix.is_some());
        let opt = check_tool("no-such-tool-xyz", "No Such Tool", false, "");
        assert_eq!(opt.status, "info");
    }

    #[test]
    fn sandbox_check_reports_a_real_backend() {
        let check = check_sandbox();
        assert!(
            matches!(check.status.as_str(), "pass" | "warn"),
            "{}",
            check.detail
        );
        assert!(!check.detail.is_empty());
    }

    #[test]
    fn tcp_reachable_detects_closed_port() {
        // Port 1 is (practically) never listening; localhost:11434
        // may or may not be up, so only assert the closed case.
        assert!(!tcp_reachable("127.0.0.1:1", Duration::from_millis(200)));
    }

    #[test]
    fn full_report_is_healthy_when_required_checks_pass() {
        let dir = tmp_dir("full");
        let report = run_doctor(&dir, Some("token"));
        assert!(report.checks.len() >= 10, "got {}", report.checks.len());
        assert!(report.checks.iter().any(|c| c.name == "rustc"));
        assert!(report.checks.iter().any(|c| c.name == "data-dir"));
        assert!(report.checks.iter().any(|c| c.name == "sandbox"));
        assert_eq!(report.healthy, report.fails() == 0);
        let text = format_report(&report);
        assert!(text.contains("Dream Agent"));
        assert!(text.contains(&report.summary_line()));
        assert!(!text.contains("secret"), "no token value in output");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_line_counts_statuses() {
        let report = DoctorReport {
            version: "1.0.0".into(),
            healthy: false,
            checks: vec![
                Check::pass("a", "A", "ok"),
                Check::fail("b", "B", "bad", "fix it"),
                Check::warn("c", "C", "meh", "fix it"),
            ],
        };
        assert_eq!(report.fails(), 1);
        assert_eq!(report.warnings(), 1);
        assert!(report.summary_line().contains("1 pass, 1 warn, 1 fail"));
    }
}
