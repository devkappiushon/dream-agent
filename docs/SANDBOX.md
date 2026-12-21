# Sandbox — Dream Agent (Phase 2)

> **Status: implemented in v0.2.0.** Untrusted code never runs on
> the host directly. Code execution goes through `dream-sandbox`
> (`runtimes/containers`), used by `sandbox_exec`, `test_run` and
> `dream sandbox`.

## Backends (detected at runtime, never faked)

The sandbox probes the machine at startup and picks the strongest
backend available, in this order:

| Backend | Isolation | Verified |
|---|---|---|
| `Docker` | Full container: own namespaces, network, cgroup limits | Implemented; **not tested in this VM** — Docker is not installed here |
| `Bubblewrap` | User + network namespaces, workspace-only writes, `/home` and `/root` hidden, env scrubbed, no network | Verified live in this VM: files outside the workspace were invisible, env contained only PATH/HOME/TMPDIR/PWD, network unreachable (Errno 101) |
| `UserNamespace` | `unshare` user + mount namespaces | Implemented; used when `bwrap` is absent |
| `RestrictedProcess` | **Policy only** — no namespaces. Scrubbed env, workspace confinement by the tool layer, timeout, `prlimit` CPU/memory limits | Last resort; the result says so explicitly |

Every execution result carries the backend name and a list of
`isolation_guarantees` — what that backend actually enforces — so
a caller never has to guess whether a run was really isolated.

## What is enforced (all backends)

- **Workspace confinement**: the process runs with the workspace as
  its working directory; tool-level path checks reject escapes.
- **Env scrubbing**: only a small allowlist (PATH, HOME, TMPDIR,
  PWD) is passed through; secrets never leak into the sandbox env.
- **Timeout**: a hard kill after the configured timeout (default
  60 s for `sandbox_exec`, 120 s for `test_run`).
- **Resource limits**: memory and CPU capped with `prlimit`
  (test runs get a 4096 MiB cap because `rustc` virtual memory
  exceeds 2 GiB).
- **No shell**: commands are spawned directly, never through a
  shell — no shell-injection path.

## What is NOT enforced

- The `RestrictedProcess` fallback has no kernel namespace
  isolation: a malicious process could still read files the user
  can read outside the workspace. Prefer Docker or Bubblewrap.
- `bwrap` does not mount the Rust toolchain, so `test_run` binds
  the Rust sysroot read-only into the sandbox and sets
  `CARGO_HOME=/tmp/.cargo` with `/tmp/rust/bin` on PATH.
- The sandbox does not yet restrict syscalls (no seccomp profile)
  and does not cap disk writes.
- The plain `terminal` tool is **not** sandboxed — it is allowlist
  + confinement only. Use `sandbox_exec` for anything untrusted.

## Usage

```bash
dream sandbox echo hello          # run one command, prints backend + guarantees
dream sandbox cargo test          # runs inside the sandbox, with limits
```

From the tool registry: `sandbox_exec` with `{"command": "python3", "args": ["script.py"]}`.
