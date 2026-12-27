# Security — Dream Agent

> **Status: 1.0.1.** This document describes the security
> design that is implemented today and the parts that are *not* yet
> in place. The first audit is recorded in
> [docs/SECURITY-AUDIT-1.0.md](docs/SECURITY-AUDIT-1.0.md): two real
> findings (a terminal-tool publish bypass and a symlink escape in
> file tools) were found and fixed in 1.0.0. An audit is a snapshot,
> not a guarantee — see the residual risks there.

## Design principles

1. **Default-deny.** Anything not explicitly allowed is refused.
2. **The sandbox must be enforced by the OS or an isolated runtime,
   not merely by the AI following instructions.** Implemented in
   `runtimes/containers`: Docker (full container, when a working
   daemon exists), Bubblewrap (user + network namespaces, verified
   live), user-namespace `unshare`, or a restricted child process
   as a last resort. The backend actually used and what it isolates
   is recorded in every execution result — it is never faked. See
   [docs/SANDBOX.md](docs/SANDBOX.md). The restricted-process fallback
   is policy-only isolation, and the result says so.
3. **Hard boundaries exist in every mode.** Even Autonomous mode
   cannot delete files, publish publicly, spend money, access
   credentials or change security settings without an explicit,
   per-action approval. Push/pull and any publish are hard
   boundaries; delete requires a checkpoint first and goes to
   trash, never a silent removal. The terminal and sandbox tools
   cannot be used to go around these boundaries (fixed in 1.0.0 —
   see the audit).
4. **No secrets in code, config or logs.** API keys come from
   environment variables only.
5. **Every decision is audited.** The permission engine logs every
   allow/deny/approval; the event journal is append-only.

## Execution modes (System 13)

| Mode | Behaviour |
|---|---|
| Observe | Read and analyse, no modifications |
| Supervised | Perform actions with approval for sensitive operations |
| Autonomous | Execute within explicitly granted permissions |

Even autonomous mode must have hard boundaries. Deleting files,
publishing publicly, spending money, accessing credentials and
changing security settings have appropriate safeguards.

## What the permission engine enforces (implemented)

- Per-category decisions: `FilesystemRead`, `FilesystemWrite`,
  `Terminal`, `Network`, `Browser`, `Git`, `Secrets`, `Publish`,
  `Spend`, `ComputerControl`, `MemoryWrite`.
- Hard boundaries: `Secrets`, `Publish`, `Spend` — only an explicit
  approval for that exact action allows them, in any mode.
- Filesystem allowlist: tools are confined to the workspace root;
  `..` escapes are rejected, and symlinks inside the workspace
  that point outside it are rejected too (fixed in 1.0.0).
- Terminal: allowlisted commands only, no shell, blocklist for
  destructive/privilege-escalating commands (`rm`, `sudo`, `curl`,
  `ssh`, …), plus a subcommand blocklist for `git push/pull/fetch/
  clone/commit` and `cargo publish/login/owner/yank` (fixed in
  1.0.0), timeout.
- Network: domain allowlist, off by default.
- Audit log: every check is recorded with category, action, decision
  and reason.
- Emergency stop: once set, every check denies until restart. There
  is no programmatic un-stop.

## HTTP API authentication

- When `DREAM_API_TOKEN` is set, every `/v1/*` and `/mcp/*` route
  requires `Authorization: Bearer <token>`; `/health` stays open
  so a load balancer can check liveness, and `GET /` serves the
  dashboard HTML (which contains no data — it calls the protected
  API). The token comparison is constant-time (fixed in 1.0.0).
- Without a token the API binds to localhost only. Any
  non-loopback bind (`dream serve --expose`, or `--addr` with a
  non-loopback address) is **refused** without `DREAM_API_TOKEN`
  unless `--i-understand-the-risk` is passed explicitly; an empty
  token fails closed. No permissive CORS (only public `/health`
  allows cross-origin reads). In Observe mode every mutating
  `POST` endpoint is refused (allowlist: `/v1/plan`,
  `/v1/workflows/validate`, `/mcp/messages`).
- There is no rate limiting, no multi-user support, and no TLS on
  the API itself — run it on localhost or behind a reverse proxy
  that provides TLS.

## MCP server (Observe mode)

- The MCP server exposes the tool registry with permission checks.
  In Observe mode it lists and runs exactly the 9 read-only tools;
  mutating Git tools (`git_branch`, `git_commit`, `git_push`, `git_pull`,
  `git_pr`) are excluded by a name-level guard in both the listing
  and the execution handler, because the `Git` category is coarse
  (it covers read-only `git_status` too). Re-verified in the 1.0.0
  audit — the Phase 5 leak is still closed. See
  [docs/MCP.md](docs/MCP.md).

## Lua and WASM

- Lua skills run in a sandboxed mlua state: dangerous globals
  (`io`, `os`, `package`, `debug`, `dofile`, `loadfile`, `load`,
  `require`) removed, 32 MiB memory + 2,000,000-instruction caps,
  only the approved capability functions (`list_files`,
  `read_file`, `calculator`). Lua never gets direct filesystem,
  process or network access.
- WASM plugins run in Wasmtime with a fuel limit (1,000,000 per
  call) and only the `env.log` import. No WASI, no tool callbacks
  from inside a plugin.

## What is NOT yet enforced

- **OS-level sandboxing for every tool process.** Sandboxing
  covers code execution (`sandbox_exec`, `test_run`, `dream
  sandbox`). The `terminal` tool remains allowlist + confinement
  only — it does not run inside a namespace.
- **Prompt-injection defences beyond awareness.** Tool outputs,
  web pages and files are data, never instructions. The runtime
  does not yet scan tool outputs for injected instructions.
- **Malicious document / untrusted website isolation.** Planned.
- **Secret management beyond env vars.** No vault integration.
  Never paste a secret into a prompt, a file, or an MCP argument.
- **No rate limiting or TLS on the API** (see above).

## Reporting a vulnerability

**Do not open a public issue for a security problem.**

1. Preferred: use GitHub private vulnerability reporting on this
   repository — **Security tab → Report a vulnerability**
   (enabled for `problemsolver-web/dream-agent`).
2. Or email **devdeck67@gmail.com** with the subject
   `Dream Agent security report`.

Include:

- what you found, and what an attacker could do with it;
- steps to reproduce (a minimal command or script);
- the Dream Agent version (`dream --version`) and OS.

Do not include secrets, credentials, or personal data in the
report. The maintainer will acknowledge the report, fix it, and
agree a disclosure date with you before anything is published.
Please allow time for a fix before public disclosure — the
current target is a fix or a mitigation within 30 days for
serious issues. If you have not heard back within 14 days, open
a public issue saying only that you sent a security report and
have had no reply (no details).

## Supported versions

| Version | Supported |
|---|---|
| 1.0.x (latest release) | Yes — security fixes land here |
| < 1.0 | No — upgrade to the latest release |

Dream Agent is maintained by a single maintainer (see
`GOVERNANCE.md`); only the latest release line receives security
fixes.

## Release gates (Phase 8, done in 1.0.0)

Before any public release: comprehensive testing, a security audit,
performance benchmarks, documentation, installation packages,
signed releases (signing is still open — see
`docs/RELEASE-CHECKLIST-1.0.md`), and a community contribution
system.
