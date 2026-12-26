//! `dream-sandbox` — Layer 6, Trust & Safety: sandboxed code execution.
//!
//! **Phase 2 — sandboxing before more power.** Untrusted code NEVER runs
//! on the host directly. Every sandboxed run goes through one of these
//! backends, detected at runtime — never faked:
//!
//! | Backend | Isolation actually enforced | When it is used |
//! |---|---|---|
//! | `Docker` | Full container: own filesystem, no network, memory/CPU limits, read-only root | Only when a working `docker` daemon is detected |
//! | `Bubblewrap` | User + network namespaces (bubblewrap): workspace is the only writable dir, `/home` and `/root` hidden, env scrubbed, no network | Preferred local backend when `bwrap` is present |
//! | `UserNamespace` | `unshare --user --map-root-user -n`: new network namespace (no network), env scrubbed, cwd confined — **no mount isolation**, so filesystem confinement is policy-only | When `bwrap` is absent but `unshare` is present — and only when the caller explicitly opts in (`allow_weak_sandbox`); `run()` **refuses** otherwise |
//! | `RestrictedProcess` | Env scrubbed, cwd confined, timeout, `prlimit` memory/CPU limits, no shell — **no network or mount isolation** | Last resort; only with the explicit `allow_weak_sandbox` opt-in, and the run carries a loud warning |
//!
//! Docker is **not** installed in the Phase 2 development VM, so the
//! Docker backend is implemented but untested there (its argv is
//! covered by unit tests, including the pinned image digest and
//! `--cap-drop=ALL --pids-limit=64`); `detect()` reports
//! what it found and the backend used is recorded in every result, so
//! a claim about isolation can always be checked. Memory limits are
//! enforced by Docker (`--memory`) and by `prlimit` on local backends;
//! they are best-effort, not a guarantee, and are documented as such.
//!
//! **Timeouts kill the whole process group.** The spawned child is
//! put in its own session (`setsid`, `kill_on_drop(true)`), and on
//! timeout the entire group is SIGKILLed and reaped — a timed-out
//! command cannot leave a grandchild running with host access.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command as TokioCommand;

/// Programs that are never allowed inside a sandbox, even if the
/// allowlist contains them — destructive, privilege-escalating, or
/// network-exfiltrating.
pub const BLOCKLISTED: &[&str] = &[
    "rm", "sudo", "su", "chmod", "chown", "curl", "wget", "nc", "ncat", "ssh", "scp", "dd", "mkfs",
    "shutdown", "reboot", "kill", "killall", "passwd", "useradd", "iptables", "mount", "umount",
];

pub fn is_blocklisted(program: &str) -> bool {
    let first = program.split_whitespace().next().unwrap_or(program);
    let base = Path::new(first)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| first.to_string());
    BLOCKLISTED.contains(&base.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackend {
    Docker,
    Bubblewrap,
    UserNamespace,
    RestrictedProcess,
}

impl SandboxBackend {
    pub fn name(self) -> &'static str {
        match self {
            SandboxBackend::Docker => "docker",
            SandboxBackend::Bubblewrap => "bubblewrap",
            SandboxBackend::UserNamespace => "user-namespace",
            SandboxBackend::RestrictedProcess => "restricted-process",
        }
    }

    /// What this backend actually isolates. Read by `dream sandbox`
    /// and recorded in every result — isolation is a checkable fact.
    pub fn isolation_guarantees(self) -> &'static [&'static str] {
        match self {
            SandboxBackend::Docker => &[
                "container filesystem (workspace only, read-only root)",
                "no network",
                "memory and CPU limits",
                "env scrubbed",
            ],
            SandboxBackend::Bubblewrap => &[
                "workspace is the only writable directory",
                "no network (network namespace)",
                "env scrubbed",
                "/home and /root hidden",
                "timeout",
                "memory/CPU limits via prlimit (best-effort)",
            ],
            SandboxBackend::UserNamespace => &[
                "no network (network namespace)",
                "env scrubbed",
                "cwd confined to workspace",
                "timeout",
                "memory/CPU limits via prlimit (best-effort)",
                "NO mount isolation — filesystem confinement is policy-only",
            ],
            SandboxBackend::RestrictedProcess => &[
                "env scrubbed",
                "cwd confined to workspace",
                "timeout",
                "memory/CPU limits via prlimit (best-effort)",
                "NO network isolation — do not run untrusted network code here",
                "NO mount isolation — filesystem confinement is policy-only",
            ],
        }
    }

    /// Whether this backend actually isolates both the filesystem
    /// (mount namespace / container root) AND the network. Only
    /// Docker and Bubblewrap do. The weak backends below isolate at
    /// most one of the two, so [`Sandbox::run`] refuses them unless
    /// the caller explicitly opts in with
    /// [`SandboxConfig::allow_weak_sandbox`].
    pub fn has_mount_and_network_isolation(self) -> bool {
        matches!(self, SandboxBackend::Docker | SandboxBackend::Bubblewrap)
    }

    fn command_exists(cmd: &str) -> bool {
        std::process::Command::new("which")
            .arg(cmd)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Detect the strongest available backend on this machine.
    /// Docker is only chosen when `docker info` succeeds — a binary
    /// without a daemon does not count.
    pub fn detect() -> Self {
        // Explicit override (CI, embeddings): DREAM_SANDBOX_BACKEND=
        // docker|bubblewrap|user-namespace|restricted-process.
        // Auto-detection prefers Docker where a daemon exists, but
        // the container lacks host binaries (cargo, test
        // workspaces), so such environments must opt out.
        match std::env::var("DREAM_SANDBOX_BACKEND").ok().as_deref() {
            Some("docker") => return SandboxBackend::Docker,
            Some("bubblewrap") => return SandboxBackend::Bubblewrap,
            Some("user-namespace") => return SandboxBackend::UserNamespace,
            Some("restricted-process") => return SandboxBackend::RestrictedProcess,
            _ => {}
        }
        if Self::command_exists("docker")
            && std::process::Command::new("docker")
                .args(["info"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        {
            return SandboxBackend::Docker;
        }
        if Self::command_exists("bwrap") {
            return SandboxBackend::Bubblewrap;
        }
        if Self::command_exists("unshare") {
            return SandboxBackend::UserNamespace;
        }
        SandboxBackend::RestrictedProcess
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxConfig {
    /// Workspace root: the only directory the sandbox may write to.
    pub workspace: PathBuf,
    /// Hard timeout in seconds; the process is killed on expiry.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Memory limit in MiB (Docker `--memory`, `prlimit --as` locally).
    #[serde(default = "default_memory_mb")]
    pub memory_mb: u64,
    /// CPU time limit in seconds (`prlimit --cpu` locally).
    #[serde(default = "default_cpu_secs")]
    pub cpu_secs: u64,
    /// Network is OFF by default. There is no flag to turn it on in
    /// Phase 2 — untrusted code gets no network, full stop.
    #[serde(default)]
    pub allow_network: bool,
    /// Extra environment variables, set explicitly by the caller.
    /// Nothing is ever inherited from the ambient environment.
    #[serde(default)]
    pub extra_env: Vec<(String, String)>,
    /// Extra read-only binds (host path, sandbox destination).
    /// Bubblewrap only; other backends ignore them (documented).
    #[serde(default)]
    pub extra_ro_binds: Vec<(PathBuf, String)>,
    /// Explicit opt-in to run on a weak backend (UserNamespace or
    /// RestrictedProcess) that lacks mount and/or network isolation.
    /// Default `false`: [`Sandbox::run`] REFUSES to execute on such
    /// a backend unless this is set, so a machine without
    /// docker/bwrap can never silently degrade to policy-only
    /// confinement. When set, the run proceeds but emits a loud
    /// warning (stderr + `SandboxResult::warnings`).
    #[serde(default)]
    pub allow_weak_sandbox: bool,
}

fn default_timeout() -> u64 {
    30
}
fn default_memory_mb() -> u64 {
    512
}
fn default_cpu_secs() -> u64 {
    60
}

impl SandboxConfig {
    pub fn new(workspace: PathBuf) -> Self {
        Self {
            workspace,
            timeout_secs: default_timeout(),
            memory_mb: default_memory_mb(),
            cpu_secs: default_cpu_secs(),
            allow_network: false,
            extra_env: Vec::new(),
            extra_ro_binds: Vec::new(),
            allow_weak_sandbox: false,
        }
    }

    /// Builder setter for the weak-backend opt-in (see
    /// [`SandboxConfig::allow_weak_sandbox`]). The default is
    /// `false` and nothing in this crate changes it.
    pub fn with_allow_weak_sandbox(mut self, allow: bool) -> Self {
        self.allow_weak_sandbox = allow;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxResult {
    pub stdout: String,
    pub stderr: String,
    /// Exit code, or `None` when killed / never started.
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub backend: SandboxBackend,
    /// The isolation this run actually had (see `SandboxBackend`).
    pub isolation: Vec<String>,
    pub success: bool,
    /// Warnings for this run (currently: the loud weak-backend
    /// warning when `allow_weak_sandbox` was set). Empty on a
    /// fully-isolated run.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// The sandbox. Untrusted code runs only through [`Sandbox::run`].
pub struct Sandbox {
    config: SandboxConfig,
    backend: SandboxBackend,
}

impl Sandbox {
    pub fn new(config: SandboxConfig) -> Self {
        let backend = SandboxBackend::detect();
        Self { config, backend }
    }

    /// For tests: force a backend instead of detecting one.
    pub fn with_backend(config: SandboxConfig, backend: SandboxBackend) -> Self {
        Self { config, backend }
    }

    pub fn backend(&self) -> SandboxBackend {
        self.backend
    }

    pub fn config(&self) -> &SandboxConfig {
        &self.config
    }

    /// Run `program args...` inside the sandbox. No shell is ever
    /// involved: `program` is executed directly.
    ///
    /// Refuses (returns an error, executes nothing) when the
    /// detected backend lacks mount+network isolation unless
    /// `allow_weak_sandbox` is set — a machine without docker/bwrap
    /// never silently degrades to policy-only confinement.
    pub async fn run(&self, program: &str, args: &[String]) -> Result<SandboxResult> {
        // A leading-dash program would be parsed as a wrapper option
        // (bwrap/docker/unshare/env/prlimit), not as the program.
        if program.is_empty() || program.starts_with('-') {
            return Err(anyhow!("invalid sandbox program: {program:?}"));
        }
        for (k, _) in &self.config.extra_env {
            if k.is_empty()
                || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || k.chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
            {
                return Err(anyhow!("invalid extra_env key: {k:?}"));
            }
        }
        for (_, dest) in &self.config.extra_ro_binds {
            let d = std::path::Path::new(dest);
            if !d.is_absolute()
                || ["/proc", "/dev", "/home", "/root", "/tmp/workspace"]
                    .iter()
                    .any(|s| d.starts_with(s))
            {
                return Err(anyhow!(
                    "extra_ro_binds destination {dest} would override a protected sandbox path"
                ));
            }
        }
        if is_blocklisted(program) {
            return Err(anyhow!(
                "program is blocklisted in the sandbox: {}",
                program
            ));
        }
        if self.config.allow_network {
            return Err(anyhow!(
                "network is not available in the sandbox (Phase 2: allow_network is always false)"
            ));
        }
        let mut warnings: Vec<String> = Vec::new();
        if self.backend == SandboxBackend::Docker
            && (!self.config.extra_env.is_empty() || !self.config.extra_ro_binds.is_empty())
        {
            warnings.push("WARNING: docker backend ignores extra_env/extra_ro_binds".to_string());
        }
        if !self.backend.has_mount_and_network_isolation() {
            if !self.config.allow_weak_sandbox {
                return Err(anyhow!(
                    "refusing to run untrusted code on the weak '{}' backend, which lacks mount+network isolation (no docker/bwrap on this machine); set SandboxConfig::allow_weak_sandbox = true to explicitly opt in to policy-only confinement",
                    self.backend.name()
                ));
            }
            let warning = format!(
                "WARNING: running untrusted code on the weak '{}' backend WITHOUT mount/network isolation — filesystem confinement is policy-only and (for restricted-process) the network is NOT isolated. Do not run untrusted code here.",
                self.backend.name()
            );
            eprintln!("{}", warning);
            warnings.push(warning);
        }
        let root = self
            .config
            .workspace
            .canonicalize()
            .unwrap_or_else(|_| self.config.workspace.clone());
        let mut argv = self.build_argv(program, args, &root);
        let prog = argv.remove(0);
        let mut cmd = TokioCommand::new(&prog);
        cmd.args(&argv);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        // The wrappers (bwrap/Docker) set the working directory
        // themselves; every other backend runs in the workspace
        // directly — untrusted code must never inherit our cwd.
        if self.backend != SandboxBackend::Bubblewrap && self.backend != SandboxBackend::Docker {
            cmd.current_dir(&root);
        }
        // The child gets its own session (and therefore its own
        // process group): on timeout we kill the WHOLE group, so
        // grandchildren the command spawned cannot survive. Without
        // this, `kill_on_drop` alone would kill only the direct
        // child and a forked helper would keep running with host
        // access.
        // SAFETY: setsid() is async-signal-safe; the closure runs
        // between fork and exec in the child. Unix-only: on Windows
        // there is no session/process-group equivalent here, so the
        // timeout path kills the direct child only (kill_on_drop
        // backstop) and says so — grandchildren are not guaranteed
        // to die on Windows yet.
        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        // kill_on_drop(true): if this future is dropped (timeout,
        // caller abort), tokio SIGKILLs the direct child. The
        // explicit process-group kill below is the primary path;
        // this is the backstop.
        cmd.kill_on_drop(true);
        let isolation: Vec<String> = self
            .backend
            .isolation_guarantees()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut child = cmd
            .spawn()
            .map_err(|e| anyhow!("failed to spawn sandboxed process: {}", e))?;
        // The child is the session/group leader (pre_exec above),
        // so its pid IS the pgid we kill on timeout. Capture it
        // before the wait future borrows the child.
        let child_pid = child.id();
        // Drain the pipes concurrently with the wait: reading them
        // only after wait() could deadlock if the child fills a
        // pipe buffer. `wait_with_output` is not usable here — it
        // takes ownership of the child, and on timeout we still
        // need the child to kill its process group and reap it.
        let stdout_pipe = child.stdout.take().expect("stdout was piped");
        let stderr_pipe = child.stderr.take().expect("stderr was piped");
        // Drain with a cap: keep the first 256 KiB of each stream,
        // discard the rest, but keep reading so the child never
        // blocks on a full pipe. Unbounded read_to_end let a chatty
        // sandboxed command OOM the host before the timeout.
        async fn drain_capped<R: tokio::io::AsyncRead + Unpin>(mut pipe: R) -> Vec<u8> {
            use tokio::io::AsyncReadExt as _;
            const CAP: usize = 256 * 1024;
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if buf.len() < CAP {
                            let take = (CAP - buf.len()).min(n);
                            buf.extend_from_slice(&chunk[..take]);
                        }
                    }
                }
            }
            buf
        }
        let mut stdout_task = tokio::spawn(drain_capped(stdout_pipe));
        let mut stderr_task = tokio::spawn(drain_capped(stderr_pipe));
        let fut = async {
            let status = child.wait().await?;
            let stdout = (&mut stdout_task).await.unwrap_or_default();
            let stderr = (&mut stderr_task).await.unwrap_or_default();
            Ok::<_, std::io::Error>((status, stdout, stderr))
        };
        match tokio::time::timeout(Duration::from_secs(self.config.timeout_secs), fut).await {
            Ok(Ok((status, out, err))) => {
                let code = status.code();
                Ok(SandboxResult {
                    stdout: String::from_utf8_lossy(&out).to_string(),
                    stderr: String::from_utf8_lossy(&err).to_string(),
                    exit_code: code,
                    timed_out: false,
                    backend: self.backend,
                    isolation,
                    success: code == Some(0),
                    warnings,
                })
            }
            Ok(Err(e)) => Err(anyhow!("failed to run sandboxed process: {}", e)),
            Err(_) => {
                // Timeout: kill the whole process group, then reap
                // the direct child. The message below must only
                // claim the kill once it actually happened.
                let mut killed = false;
                let mut kill_err = String::new();
                #[cfg(unix)]
                if let Some(pid) = child_pid {
                    // The child is the session/group leader (see
                    // pre_exec above), so its pid IS the pgid.
                    let rc = unsafe { libc::killpg(pid as libc::pid_t, libc::SIGKILL) };
                    if rc == 0 {
                        killed = true;
                    } else {
                        let e = std::io::Error::last_os_error();
                        if e.raw_os_error() == Some(libc::ESRCH) {
                            // Group already gone — nothing left to kill.
                            killed = true;
                        } else {
                            kill_err = e.to_string();
                        }
                    }
                }
                #[cfg(not(unix))]
                {
                    // No process groups: kill the direct child.
                    // Grandchildren may survive on Windows — a known
                    // limit, not a silent claim.
                    let _ = child_pid;
                    match child.start_kill() {
                        Ok(()) => killed = true,
                        Err(e) => kill_err = e.to_string(),
                    }
                }
                // Reap the direct child; kill_on_drop(true) kills
                // it on drop if the group kill somehow missed it.
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
                drop(child);
                // The pipes close once the group is dead; abort the
                // drain tasks rather than waiting on them.
                stdout_task.abort();
                stderr_task.abort();
                let stderr = if killed {
                    format!(
                        "timed out after {}s (process group killed)",
                        self.config.timeout_secs
                    )
                } else {
                    format!(
                        "timed out after {}s (WARNING: failed to kill process group: {})",
                        self.config.timeout_secs, kill_err
                    )
                };
                Ok(SandboxResult {
                    stdout: String::new(),
                    stderr,
                    exit_code: None,
                    timed_out: true,
                    backend: self.backend,
                    isolation,
                    success: false,
                    warnings,
                })
            }
        }
    }

    /// Build the full argv (wrapper + program). Public so tests can
    /// assert the exact isolation wrapping without spawning anything.
    pub fn build_argv(&self, program: &str, args: &[String], root: &Path) -> Vec<String> {
        let mut argv: Vec<String> = Vec::new();
        // prlimit enforces memory/CPU on local backends (best-effort).
        let prlimit = self.backend != SandboxBackend::Docker
            && self.config.memory_mb > 0
            && std::process::Command::new("which")
                .arg("prlimit")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        if prlimit {
            argv.push("prlimit".to_string());
            argv.push(format!("--as={}", self.config.memory_mb * 1024 * 1024));
            argv.push(format!("--cpu={}", self.config.cpu_secs));
            // No --nproc: RLIMIT_NPROC counts every process of
            // the host uid, not just the sandbox's, so a fixed cap
            // makes clone() fail with EAGAIN on any busy host
            // (CI runners, desktops). Process-count bounding is
            // Docker's --pids-limit; local backends rely on the
            // timeout + memory/CPU caps above.
        }
        match self.backend {
            SandboxBackend::Docker => {
                argv.push("docker".to_string());
                argv.extend([
                    "run".into(),
                    "--rm".into(),
                    "--network".into(),
                    "none".into(),
                    "--read-only".into(),
                    "--memory".into(),
                    format!("{}m", self.config.memory_mb),
                    "--cpus".into(),
                    "1".into(),
                    "--cap-drop".into(),
                    "ALL".into(),
                    "--pids-limit".into(),
                    "64".into(),
                    "-v".into(),
                    format!("{}:/workspace:rw", root.display()),
                    "-w".into(),
                    "/workspace".into(),
                    "--tmpfs".into(),
                    "/tmp".into(),
                    "-e".into(),
                    "PATH=/usr/local/bin:/usr/bin:/bin".into(),
                    "-e".into(),
                    "HOME=/workspace".into(),
                    // Pinned by digest (alpine:3.20 manifest list,
                    // verified 2026-12-02 via the Docker Hub API),
                    // so `latest` can never silently change the
                    // image under us. No `--privileged`, no extra
                    // capabilities: `--cap-drop=ALL`.
                    "alpine:3.20@sha256:d9e853e87e55526f6b2917df91a2115c36dd7c696a35be12163d44e6e2a4b6bc".into(),
                ]);
            }
            SandboxBackend::Bubblewrap => {
                argv.push("bwrap".to_string());
                argv.extend([
                    "--unshare-user".into(),
                    "--unshare-net".into(),
                    // `--unshare-ipc` keeps SysV IPC private and
                    // `--die-with-parent` makes the sandbox die if
                    // the parent dies.
                    // NOTE: deliberately NO `--unshare-pid`. A PID
                    // namespace is only useful with a fresh proc
                    // mount (`--proc /proc` showing the new ns),
                    // and this VM's outer sandbox forbids mounting
                    // a fresh procfs inside a new PID namespace
                    // (verified 2026-12-02: plain `unshare --user
                    // --map-root-user --pid --mount-proc` fails with
                    // EPERM, as does `bwrap --unshare-pid --proc
                    // /proc`; `--unshare-pid` without `--proc`
                    // runs but leaves the HOST's /proc visible,
                    // which would be misleading). Adding it would
                    // break the sandbox outright on such hosts, so
                    // host PIDs remain visible under /proc here —
                    // the sandbox still cannot signal them (different
                    // user namespace, no CAP_KILL over the host).
                    // Revisit on hosts where a proc remount in a
                    // new PID namespace is permitted.
                    // NOTE: no `--seccomp` filter — bwrap takes a
                    // seccomp filter only as a file descriptor
                    // (`--seccomp FD`), so an inline filter is not
                    // possible; building and shipping a BPF filter
                    // file was judged disproportionate for this
                    // audit item. mount/umount/keyctl/ptrace are
                    // still contained by the user+mount namespaces
                    // (unprivileged user ns, read-only root).
                    "--unshare-ipc".into(),
                    "--die-with-parent".into(),
                    "--clearenv".into(),
                    "--setenv".into(),
                    "PATH".into(),
                    "/usr/local/bin:/usr/bin:/bin".into(),
                    "--setenv".into(),
                    "HOME".into(),
                    "/tmp/workspace".into(),
                    "--setenv".into(),
                    "TMPDIR".into(),
                    "/tmp".into(),
                    "--ro-bind".into(),
                    "/".into(),
                    "/".into(),
                    "--tmpfs".into(),
                    "/tmp".into(),
                    // Bind the workspace BEFORE hiding /home and
                    // /root: a workspace under /home (the common
                    // case) would otherwise be hidden by the tmpfs
                    // mount and the bind source would not exist.
                    "--bind".into(),
                    root.to_string_lossy().into_owned(),
                    "/tmp/workspace".into(),
                    "--tmpfs".into(),
                    "/home".into(),
                    "--tmpfs".into(),
                    "/root".into(),
                    "--proc".into(),
                    "/proc".into(),
                    "--dev".into(),
                    "/dev".into(),
                    "--chdir".into(),
                    "/tmp/workspace".into(),
                ]);
                // Caller-declared env vars and read-only binds (e.g. a
                // Rust toolchain dir so `cargo test` can run sandboxed).
                for (k, v) in &self.config.extra_env {
                    argv.push("--setenv".into());
                    argv.push(k.clone());
                    argv.push(v.clone());
                }
                for (host, dest) in &self.config.extra_ro_binds {
                    argv.push("--ro-bind".into());
                    argv.push(host.to_string_lossy().into_owned());
                    argv.push(dest.clone());
                }
            }
            SandboxBackend::UserNamespace => {
                argv.push("unshare".to_string());
                argv.extend([
                    "--user".into(),
                    "--map-root-user".into(),
                    "-n".into(),
                    "env".into(),
                    "-i".into(),
                    "PATH=/usr/local/bin:/usr/bin:/bin".into(),
                    format!("HOME={}", root.display()),
                    format!("TMPDIR={}/.tmp", root.display()),
                ]);
                for (k, v) in &self.config.extra_env {
                    argv.push(format!("{}={}", k, v));
                }
            }
            SandboxBackend::RestrictedProcess => {
                argv.push("env".to_string());
                argv.extend([
                    "-i".into(),
                    "PATH=/usr/local/bin:/usr/bin:/bin".into(),
                    format!("HOME={}", root.display()),
                    format!("TMPDIR={}/.tmp", root.display()),
                ]);
                for (k, v) in &self.config.extra_env {
                    argv.push(format!("{}={}", k, v));
                }
            }
        }
        argv.push(program.to_string());
        argv.extend(args.iter().cloned());
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    fn tmp_ws() -> (PathBuf, PathBuf) {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "dream-sandbox-test-{}-{}-{}",
            std::process::id(),
            nanos,
            n
        ));
        let ws = base.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("a.txt"), "hello\n").unwrap();
        std::fs::write(base.join("outside.txt"), "SECRET-OUTSIDE\n").unwrap();
        (ws, base)
    }

    fn bwrap_available() -> bool {
        SandboxBackend::detect() == SandboxBackend::Bubblewrap
    }

    #[test]
    fn detection_never_claims_docker_without_a_daemon() {
        // Docker is not installed in this VM; detection must not
        // claim it. (On a machine with Docker, this test is wrong —
        // it is a statement about this environment, not the code.)
        if !SandboxBackend::command_exists("docker") {
            assert_ne!(SandboxBackend::detect(), SandboxBackend::Docker);
        }
    }

    #[test]
    fn blocklist_refuses_destructive_programs() {
        for p in ["rm", "sudo", "curl", "ssh", "/usr/bin/rm", "chmod"] {
            assert!(is_blocklisted(p), "{}", p);
        }
        assert!(!is_blocklisted("cargo"));
        assert!(!is_blocklisted("python3"));
        assert!(!is_blocklisted("ls"));
    }

    #[test]
    fn bubblewrap_argv_hides_home_and_clears_env() {
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(SandboxConfig::new(ws.clone()), SandboxBackend::Bubblewrap);
        let argv = sb.build_argv("cat", &["a.txt".to_string()], &ws);
        assert!(argv.contains(&"bwrap".to_string()));
        assert!(argv.contains(&"--unshare-net".to_string()));
        assert!(argv.contains(&"--unshare-ipc".to_string()));
        assert!(argv.contains(&"--die-with-parent".to_string()));
        // Deliberately NO --unshare-pid: on this VM a fresh proc
        // mount inside a new PID namespace is forbidden (EPERM),
        // so the flag would break bwrap outright; without --proc
        // it would leave the host's /proc visible. See build_argv.
        assert!(!argv.contains(&"--unshare-pid".to_string()));
        assert!(argv.contains(&"--clearenv".to_string()));
        assert!(argv.contains(&"/home".to_string()));
        assert!(argv.contains(&"/tmp/workspace".to_string()));
        assert_eq!(argv.last().unwrap(), "a.txt");
    }

    #[test]
    fn docker_argv_is_network_none_and_readonly() {
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(SandboxConfig::new(ws.clone()), SandboxBackend::Docker);
        let argv = sb.build_argv("ls", &[], &ws);
        assert!(argv.contains(&"--network".to_string()));
        assert!(argv.contains(&"none".to_string()));
        assert!(argv.contains(&"--read-only".to_string()));
        assert!(!argv.iter().any(|a| a == "prlimit"));
        // Hardening: no capabilities, bounded PID count, pinned image.
        assert!(argv.contains(&"--cap-drop".to_string()));
        assert!(argv.contains(&"ALL".to_string()));
        assert!(argv.contains(&"--pids-limit".to_string()));
        assert!(argv.contains(&"64".to_string()));
        assert!(
            argv.iter().any(|a| a.starts_with("alpine:3.20@sha256:")),
            "image must be pinned by digest, got: {:?}",
            argv
        );
        assert!(!argv.iter().any(|a| a == "alpine:latest"));
    }

    #[tokio::test]
    async fn bubblewrap_reads_workspace_file() {
        if !bwrap_available() {
            return;
        }
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(SandboxConfig::new(ws), SandboxBackend::Bubblewrap);
        let r = sb
            .run("/usr/bin/cat", &["a.txt".to_string()])
            .await
            .unwrap();
        assert!(r.success, "stderr: {}", r.stderr);
        assert_eq!(r.stdout.trim(), "hello");
        assert_eq!(r.backend, SandboxBackend::Bubblewrap);
    }

    #[tokio::test]
    async fn bubblewrap_cannot_read_files_outside_workspace() {
        if !bwrap_available() {
            return;
        }
        let (ws, base) = tmp_ws();
        let sb = Sandbox::with_backend(SandboxConfig::new(ws), SandboxBackend::Bubblewrap);
        let outside = base.join("outside.txt").to_string_lossy().to_string();
        let r = sb.run("/usr/bin/cat", &[outside]).await.unwrap();
        assert!(!r.success);
        // /home is hidden: nothing under it is readable either.
        let r = sb
            .run("/usr/bin/cat", &["/home/nonexistent".to_string()])
            .await
            .unwrap();
        assert!(!r.success);
    }

    #[tokio::test]
    async fn sandbox_env_is_scrubbed() {
        if !bwrap_available() {
            return;
        }
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(SandboxConfig::new(ws), SandboxBackend::Bubblewrap);
        // The parent process has this variable; the sandbox must not.
        std::env::set_var("DREAM_SANDBOX_LEAK_TEST", "should-not-appear");
        let r = sb.run("/usr/bin/env", &[]).await.unwrap();
        assert!(r.success, "stderr: {}", r.stderr);
        assert!(!r.stdout.contains("DREAM_SANDBOX_LEAK_TEST"));
        assert!(!r.stdout.contains("should-not-appear"));
        assert!(r.stdout.contains("HOME=/tmp/workspace"));
        std::env::remove_var("DREAM_SANDBOX_LEAK_TEST");
    }

    #[tokio::test]
    async fn sandbox_has_no_network() {
        if !bwrap_available() {
            return;
        }
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(SandboxConfig::new(ws), SandboxBackend::Bubblewrap);
        let r = sb
            .run(
                "/usr/bin/python3",
                &[
                    "-c".to_string(),
                    "import socket; s=socket.socket(); s.settimeout(2); s.connect(('8.8.8.8',53))"
                        .to_string(),
                ],
            )
            .await
            .unwrap();
        assert!(!r.success);
        assert!(r.stderr.contains("Network is unreachable") || r.stderr.contains("101"));
    }

    /// Host-side liveness check: is any process alive whose
    /// command line contains `needle`? Scans /proc directly, so it
    /// works even when the sandbox hides host PIDs behind its own
    /// PID namespace (the in-sandbox `$$` is then a namespaced PID
    /// and useless for a host-side check).
    fn host_proc_with_cmdline(needle: &str) -> bool {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            if !name.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(cmd) = std::fs::read(e.path().join("cmdline")) {
                if String::from_utf8_lossy(&cmd).contains(needle) {
                    return true;
                }
            }
        }
        false
    }

    // Backend for tests that assert host-visible behaviour (exit
    // codes, process kill): never Docker, whose container hides
    // processes from the host and lacks the test workspace.
    fn test_backend() -> SandboxBackend {
        if SandboxBackend::command_exists("bwrap") {
            SandboxBackend::Bubblewrap
        } else {
            SandboxBackend::RestrictedProcess
        }
    }

    fn test_sandbox(ws: PathBuf) -> Sandbox {
        let mut cfg = SandboxConfig::new(ws);
        cfg.allow_weak_sandbox = true;
        Sandbox::with_backend(cfg, test_backend())
    }

    /// A sleep duration unique to this test invocation, used as the
    /// /proc cmdline marker above. (Tests run in parallel, so a
    /// fixed duration could collide with another test's sleeper.)
    fn unique_sleep_secs() -> u64 {
        30_000 + N.fetch_add(1, Ordering::SeqCst) % 997
    }

    #[tokio::test]
    async fn sandbox_timeout_kills_a_hanging_command() {
        let (ws, _base) = tmp_ws();
        let mut cfg = SandboxConfig::new(ws);
        cfg.timeout_secs = 1;
        cfg.allow_weak_sandbox = true;
        let sb = Sandbox::with_backend(cfg, test_backend());
        // Distinctive sleep duration doubles as the /proc marker.
        let secs = unique_sleep_secs();
        let marker = secs.to_string();
        let run_fut = tokio::spawn(async move {
            sb.run("/bin/sh", &["-c".to_string(), format!("sleep {}", secs)])
                .await
        });
        // While the run is in flight the sleeper must be visible
        // from the host — otherwise the "gone afterwards" assertion
        // below would be vacuous.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(
            host_proc_with_cmdline(&marker),
            "hanging sleep {} should be alive mid-run",
            secs
        );
        let r = run_fut.await.unwrap().unwrap();
        assert!(r.timed_out);
        assert!(!r.success);
        assert!(
            r.stderr.contains("process group killed"),
            "timeout message must only claim the kill after it happened, got: {}",
            r.stderr
        );
        // The timed-out process must actually be dead on the host:
        // poll briefly to let SIGKILL land, then assert it is gone.
        let mut gone = false;
        for _ in 0..20 {
            if !host_proc_with_cmdline(&marker) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(gone, "sleep {} still alive after timeout kill", secs);
    }

    #[tokio::test]
    async fn sandbox_timeout_kills_process_group_by_pid() {
        // Same kill, checked the way the audit suggested: the
        // hanging command writes its own PID to a file and we
        // assert that PID is dead afterwards. Only valid on a
        // backend WITHOUT a PID namespace (RestrictedProcess), where
        // the in-sandbox PID is the host PID — under Bubblewrap the
        // PID would be namespaced (see the test above, which checks
        // from the host side instead).
        let (ws, _base) = tmp_ws();
        let pidfile = ws.join("hang.pid");
        let mut cfg = SandboxConfig::new(ws);
        cfg.timeout_secs = 1;
        cfg.allow_weak_sandbox = true;
        let sb = Sandbox::with_backend(cfg, SandboxBackend::RestrictedProcess);
        let secs = unique_sleep_secs();
        let script = format!("echo $$ > {}; sleep {}", pidfile.display(), secs);
        let r = sb
            .run("/bin/sh", &["-c".to_string(), script])
            .await
            .unwrap();
        assert!(r.timed_out);
        assert!(r.stderr.contains("process group killed"));
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // kill(pid, 0) succeeds iff the process still exists.
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
        assert!(
            !alive,
            "pid {} from {} still alive after timeout",
            pid,
            pidfile.display()
        );
        // SIGKILL is delivered by the group kill, but the grandchild
        // may take a scheduling tick to actually die — poll briefly
        // (like the sibling test) instead of asserting in the same
        // instant run() returns, or the check is racy.
        let mut gone = false;
        for _ in 0..20 {
            if !host_proc_with_cmdline(&secs.to_string()) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(gone, "sleep {} grandchild still alive after timeout", secs);
    }

    #[tokio::test]
    async fn weak_backend_refuses_without_opt_in() {
        let (ws, _base) = tmp_ws();
        for backend in [
            SandboxBackend::UserNamespace,
            SandboxBackend::RestrictedProcess,
        ] {
            // Default config: allow_weak_sandbox is false.
            let cfg = SandboxConfig::new(ws.clone());
            assert!(!cfg.allow_weak_sandbox);
            let sb = Sandbox::with_backend(cfg, backend);
            let err = sb.run("/usr/bin/true", &[]).await.unwrap_err();
            assert!(
                err.to_string().contains("refusing"),
                "weak backend {:?} must refuse without opt-in, got: {}",
                backend,
                err
            );
        }
    }

    #[tokio::test]
    async fn weak_backend_opt_in_runs_with_loud_warning() {
        let (ws, _base) = tmp_ws();
        let cfg = SandboxConfig::new(ws).with_allow_weak_sandbox(true);
        let sb = Sandbox::with_backend(cfg, SandboxBackend::RestrictedProcess);
        let r = sb.run("/usr/bin/true", &[]).await.unwrap();
        assert!(r.success);
        assert!(
            !r.warnings.is_empty(),
            "opted-in weak run must carry a warning in the result"
        );
        assert!(
            r.warnings[0].contains("WITHOUT mount/network isolation"),
            "warning must say what isolation is missing, got: {}",
            r.warnings[0]
        );
        assert!(r.warnings[0].contains("restricted-process"));
    }

    #[tokio::test]
    async fn sandbox_reports_exit_codes() {
        let (ws, _base) = tmp_ws();
        let sb = test_sandbox(ws);
        let ok = sb.run("/usr/bin/true", &[]).await.unwrap();
        assert!(ok.success);
        assert_eq!(ok.exit_code, Some(0));
        let bad = sb.run("/usr/bin/false", &[]).await.unwrap();
        assert!(!bad.success);
        assert_eq!(bad.exit_code, Some(1));
    }

    #[tokio::test]
    async fn sandbox_refuses_blocklisted_programs() {
        let (ws, _base) = tmp_ws();
        let sb = test_sandbox(ws);
        assert!(sb
            .run("rm", &["-rf".to_string(), "/".to_string()])
            .await
            .is_err());
    }

    #[tokio::test]
    async fn restricted_process_scrubs_env_and_confines_cwd() {
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(
            // Weak backend: the test explicitly opts in.
            SandboxConfig::new(ws.clone()).with_allow_weak_sandbox(true),
            SandboxBackend::RestrictedProcess,
        );
        std::env::set_var("DREAM_SANDBOX_LEAK_TEST", "should-not-appear");
        let r = sb.run("/usr/bin/env", &[]).await.unwrap();
        assert!(r.success, "stderr: {}", r.stderr);
        assert!(!r.stdout.contains("DREAM_SANDBOX_LEAK_TEST"));
        assert!(r.stdout.contains(&format!("HOME={}", ws.display())));
        std::env::remove_var("DREAM_SANDBOX_LEAK_TEST");
        // cwd is the workspace: relative paths resolve there.
        let r = sb
            .run("/usr/bin/cat", &["a.txt".to_string()])
            .await
            .unwrap();
        assert_eq!(r.stdout.trim(), "hello");
    }

    #[tokio::test]
    async fn userns_backend_has_no_network() {
        if SandboxBackend::detect() != SandboxBackend::UserNamespace
            && !SandboxBackend::command_exists("unshare")
        {
            return;
        }
        let (ws, _base) = tmp_ws();
        let sb = Sandbox::with_backend(
            // Weak backend: the test explicitly opts in.
            SandboxConfig::new(ws).with_allow_weak_sandbox(true),
            SandboxBackend::UserNamespace,
        );
        let r = sb
            .run(
                "/usr/bin/python3",
                &[
                    "-c".to_string(),
                    "import socket; s=socket.socket(); s.settimeout(2); s.connect(('8.8.8.8',53))"
                        .to_string(),
                ],
            )
            .await
            .unwrap();
        assert!(!r.success);
    }
}
