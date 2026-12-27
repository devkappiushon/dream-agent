# Security audit — Dream Agent 1.0.0

Date: 2026-11-28. Auditor: Muse (the project's own agent, in
the Phase 8 task). Scope: the whole workspace at v1.0.0 —
dependency audit plus a code review of the permission engine,
sandbox, MCP server, and HTTP API auth. An audit is a snapshot,
not a guarantee: it says what was checked, what was found, and
what is still open.

## 1. Dependency audit (`cargo audit`)

Tool: `cargo-audit 0.23.0` (installed for this audit with
`cargo install cargo-audit --locked`; the first attempt failed
because `/tmp` was full — stale test directories were removed
and the build was retried with its target dir on the home disk).
Advisory database: 1,571 advisories, fetched 2026-11-28.
352 crate dependencies scanned.

### Before fixes

28 vulnerabilities + 2 unmaintained warnings:

| Finding | Severity | Fix applied |
|---|---|---|
| 27 × wasmtime 30.0.2 advisories (RUSTSEC-2025-0046, -0118; RUSTSEC-2026-0006, -0020, -0021, -0085…-0096, -0114, -0222, -0269, -0316, -0363, -0379, -0380, -0424, -0566, -0569, -0571), including two critical (9.9) Cranelift miscompilations, two critical (9.0) sandbox escapes, and a high (8.8) filesystem sandbox escape | up to 9.9 critical | **Fixed**: wasmtime 30.0.2 → **36.0.23** (workspace `Cargo.toml`). The WASM runtime's use of the API (`Caller`, `Config`, `Engine`, `Linker`, `Module`, `Store`) compiled unchanged. |
| libsqlite3-sys 0.30.1, C SQLite CVE-2026-119375 (RUSTSEC-2026-0459) | 6.8 medium | **Fixed**: rusqlite 0.32.1 → **0.41.1** (libsqlite3-sys 0.30.1 → 0.39.1). Four small code changes were needed for rusqlite 0.41: `u64: FromSql` is gone (read `i64`, cast to `u64` in `memory/src/lib.rs` ×3 and `core/sessions/src/lib.rs` ×4) and `Statement::column_names()` now returns an iterator (`.iter()` removed). Full test suite still passes (397 tests). |
| fxhash 0.2.1 unmaintained (RUSTSEC-2025-0057) | warning | **Not fixed**: no fixed upgrade exists. Transitive dependency (via the hashers used by crates in the tree). |
| paste 1.0.15 unmaintained (RUSTSEC-2024-0436) | warning | **Gone**: the warning disappeared after the wasmtime/rusqlite upgrades (it was a transitive dependency of a removed version). |

### After fixes

`cargo audit` exits 0 with **1 allowed warning** (fxhash,
unmaintained, no fix available) and **0 vulnerabilities**.

### Residual dependency risk

- fxhash is unmaintained, not vulnerable. It is a transitive
  dependency; replacing it would mean forking or replacing the
  crates that pull it in. Revisit when a maintained fork or an
  alternative lands, or when the owning crates drop it.
- The advisory database is a snapshot in time. New advisories
  after 2026-11-28 are not covered; re-run `cargo audit` before
  the next release.

## 2. Code review

### 2.1 Terminal tool bypassed the Publish hard boundary — FIXED

**Finding.** The `terminal` tool's allowlist is first-token
only, and `git` and `cargo` are on the default allowlist. So
`terminal "git push"` published to a remote without the explicit
per-action approval that the `git_push` tool requires, and
`terminal "cargo publish"` published to crates.io the same way.
`terminal "git commit"` also skipped the checkpoint the
`git_commit` tool takes first. The hard boundary existed in the
`git_*` tools but not on the path around them.

**Fix.** `ToolRegistry::blocked_subcommand_reason` (tools/src/lib.rs)
refuses `git push/pull/fetch/clone/commit` and `cargo
publish/login/owner/yank` in both `terminal` and `sandbox_exec`
(the sandbox's RestrictedProcess fallback does not isolate the
network, so the same bypass applied there). The refusal message
names the tool that enforces the boundary. Regression tests:
`terminal_refuses_publish_subcommands` (including the sandbox
entry point and the pure helper).

**Verification.** `cargo test -p dream-tools --lib` — the new
test passes; read-only `git status` through the terminal still
works.

### 2.2 File tools followed symlinks out of the workspace — FIXED

**Finding.** `ToolRegistry::resolve` only normalised the path
lexically (`..` rejection). A symlink inside the workspace
pointing outside it (`link.txt -> /etc/passwd`, or a symlink to
a directory outside) was followed by every file operation, so
`fs_read`/`fs_write` could read and write outside the workspace.
A dangling symlink was worse: writing through it would create a
file at its (outside) target.

**Fix.** `resolve_symlinks` (tools/src/lib.rs) walks the path
component by component from the canonical workspace root and
resolves every symlink through the filesystem, re-checking the
real target against the root; dangling symlinks are refused
outright. Symlinks that stay inside the workspace still work.
Regression test: `file_tools_refuse_symlink_escape` (escaping
read, escaping write with the outside file verified untouched,
dangling symlink, inner symlink still readable).

**Related, checked and OK.** `fs_zip_extract` rejects `..` and
absolute entries before extracting (existing test covers it).
One gap remains, documented below: symlink *entries inside a
zip* are not inspected before the system `unzip` runs.

### 2.3 API token comparison was not constant-time — FIXED

**Finding.** The Axum auth middleware compared the presented
bearer token with `==`, which short-circuits on the first
differing byte and leaks the correct prefix length through
timing.

**Fix.** `tokens_equal` (protocols/api/src/lib.rs) folds every
byte through XOR, including a length difference, so the runtime
does not depend on where the first mismatch is. Test:
`token_comparison_is_constant_time_and_exact`.

### 2.4 API auth coverage — OK, with notes

Checked: every `/v1/*` and `/mcp/*` route is registered on the
`protected` router, which carries the auth middleware; the only
open routes are `GET /health` (liveness, no data) and `GET /`
(the dashboard HTML, which contains no data — it calls the
protected API from the browser). Verified by reading
`router_with_state` and by the existing test
`token_auth_rejects_without_a_bearer_token`.

Notes (not findings):

> **Correction (2026-12-27):** two notes below are superseded —
> `--expose` without a token is now *refused* (fails closed,
> `--i-understand-the-risk` overrides), and permissive CORS was
> removed (only `/health` keeps it). The Observe read-only tool
> count is now 9, and the mutating-Git guard covers five tools
> (incl. `git_branch`). See SECURITY.md for current behaviour.
- Without a token the API binds to localhost only; `--expose`
  without a token prints a loud warning. There is no rate
  limiting, no multi-user support, and no TLS — localhost or a
  reverse proxy with a token.
- CORS is permissive for the local dashboard. A malicious
  website cannot read the token (it lives in the dashboard's
  local storage, not a cookie), but this is worth revisiting if
  the dashboard is ever served to untrusted origins.

### 2.5 MCP server, Observe mode — OK (Phase 5 fix still holds)

Checked: `is_read_only_tool` excludes the four mutating Git
tools by name in both the listing (`server_tools_for`) and the
execution handler, because the `Git` category is coarse (it
covers read-only `git_status` too). The Observe-mode tool list
is exactly the 10 read-only tools. The Phase 5 regression test
still passes in the full suite. No change was needed.

### 2.6 Lua / WASM sandboxes — OK

Checked: Lua removes `io`, `os`, `package`, `debug`, `dofile`,
`loadfile`, `load`, `require` before running a skill; 32 MiB
memory + 2,000,000-instruction caps; only `list_files`,
`read_file` (256 KiB cap), `calculator` are exposed. One
observation, not a finding: `LuaSkill::execute` uses the
process current directory as the workspace — callers that run
skills (the CLI, the marketplace) pass an explicit
`ExecutionContext` with the real workspace instead, so this
helper is only a convenience with a surprising default. WASM:
fuel limit 1,000,000 per call, only `env.log` importable, no
WASI, no tool callbacks. The wasmtime upgrade (§1) also closes
the sandbox-escape advisories that applied to the old version.

### 2.7 Sandbox backends — OK, with a known limit

Checked: `SandboxBackend::detect` picks Docker / Bubblewrap /
user-namespace / restricted process, and every result records
the backend and what it isolates. The Bubblewrap backend was
verified live in Phase 2. The Docker backend is implemented but
untested (no Docker in this VM). The `RestrictedProcess`
fallback is policy-only isolation and the result says so — it is
not presented as a sandbox.

## 3. Residual risks (open, documented)

1. **Zip symlink entries — FIXED 2026-12-02 (M8).** `fs_zip_extract`
   now lists entries with `unzip -Z1` (exact names) and checks
   `unzip -Z` zipinfo types, refusing symlink/device/fifo entries
   before extracting. The pre-fix wording is kept here for the
   record: the old code took `line.split_whitespace().last()` as
   the entry name, so `../../evil file.sh` passed as `file.sh`.
2. **TOCTOU in file tools (m6, accepted).** The `resolve()` +
   operate sequence in `fs_read`/`fs_write`/etc. is not atomic:
   a symlink swapped in between the check and the operation could
   redirect it. A full fix needs `openat2`/`O_NOFOLLOW` throughout
   the file tools, which was judged too invasive for this pass.
   Mitigation in place: every file tool resolves symlinks and
   re-checks the workspace prefix; the window is a local attacker
   who can already write into the workspace.
3. **Prompt injection.** Tool outputs, web pages and files are
   treated as data, never instructions, by convention — the
   runtime does not yet scan tool outputs for injected
   instructions. An agent that follows instructions found in
   tool output is a known, open risk.
4. **No rate limiting / TLS on the API.** See §2.4.
5. **Terminal tool is not namespaced.** The allowlist +
   confinement is policy, not OS isolation; only `sandbox_exec`
   / `test_run` run inside a namespace.
6. **fxhash unmaintained** (see §1).
7. **No secret vault.** Keys come from environment variables
   only; there is no vault integration, and a key pasted into a
   prompt, a file, or an MCP argument is not protected by the
   engine.
8. **Single maintainer, no dedicated security contact yet.**
   `SECURITY.md` documents the reporting process; the contact
   address is the maintainer's (see `GOVERNANCE.md`).
9. **This audit was done by the project's own agent**, not an
   independent auditor. An external review before any
   high-stakes deployment is recommended.

## 4. How to re-run this audit

```bash
cargo audit                                  # dependencies
cargo test --workspace                       # includes the security regression tests
cargo clippy --workspace --all-targets       # 0 warnings
dream doctor                                 # install health, incl. sandbox backend
```
