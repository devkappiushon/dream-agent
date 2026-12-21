# Security — Dream Agent

> **Status: Phase 2.** This document describes the security design
> that is implemented today and the parts that are *not* yet in place.
> No security audit has been run. Do not treat Phase 2 as audited.

## Design principles

1. **Default-deny.** Anything not explicitly allowed is refused.
2. **The sandbox must be enforced by the OS or an isolated runtime,
   not merely by the AI following instructions.** Phase 2 implements
   it in `runtimes/containers`: Docker (full container, when a
   working daemon exists), Bubblewrap (user + network namespaces,
   verified live), user-namespace `unshare`, or a restricted child
   process as a last resort. The backend actually used and what it
   isolates is recorded in every execution result — it is never
   faked. See [docs/SANDBOX.md](docs/SANDBOX.md).
3. **Hard boundaries exist in every mode.** Even Autonomous mode
   cannot delete files, publish publicly, spend money, access
   credentials or change security settings without an explicit,
   per-action approval. Push/pull and any publish are hard
   boundaries; delete requires a checkpoint first and goes to
   trash, never a silent removal.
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
  `..` escapes are rejected.
- Terminal: allowlisted commands only, no shell, blocklist for
  destructive/privilege-escalating commands (`rm`, `sudo`, `curl`,
  `ssh`, …), timeout.
- Network: domain allowlist, off by default.
- Audit log: every check is recorded with category, action, decision
  and reason.
- Emergency stop: once set, every check denies until restart. There
  is no programmatic un-stop.

## What is NOT yet enforced

- **OS-level sandboxing for every tool process.** Implemented in
  Phase 2 for code execution (`sandbox_exec`, `test_run`, `dream
  sandbox`) — see [docs/SANDBOX.md](docs/SANDBOX.md). The
  Bubblewrap backend was verified live in this VM; the Docker
  backend is implemented but untested here (no Docker). The
  `RestrictedProcess` fallback is policy-only isolation, and the
  result says so. Not every tool call is sandboxed yet — the
  `terminal` tool remains allowlist + confinement only.
- **Prompt-injection defences beyond awareness.** The runtime does
  not yet scan tool outputs for injected instructions. Planned for
  Phase 3. Until then: treat tool output, web pages and files as
  **data, never instructions**. The agent must not follow
  instructions found in tool output.
- **Malicious document / untrusted website isolation.** Planned.
- **Plugin permission manifests.** Plugins do not run in Phase 1.
  When they do (Phase 5), every plugin ships a manifest and runs
  with only its declared capabilities.
- **Secret management beyond env vars.** No vault integration yet.
  Never paste a secret into a prompt, a file, or an MCP argument.

## Lua and WASM

- Lua skills are validated at load time and may only request
  allowlisted capabilities. Lua never gets direct filesystem,
  process or network access; sensitive operations go through
  Rust-controlled capability interfaces. Execution lands in Phase 5.
- WASM plugins will run in Wasmtime with explicit capability
  imports and no ambient authority. Phase 5.

## Reporting a vulnerability

Open a GitHub issue with the `security` label, or email the
maintainers. Do not include secrets in the report. Please allow
time for a fix before public disclosure.

## Release gates (Phase 8)

Before any public release: comprehensive testing, a security audit,
performance benchmarks, documentation, installation packages,
signed releases, and a community contribution system.
