# Changelog

All notable changes to Dream Agent will be documented here. The
format is based on Keep a Changelog, and this project adheres to
Semantic Versioning once it reaches 1.0.0.


## [Unreleased]

- Open-source readiness: `SECURITY.md` reporting route now names
  GitHub private vulnerability reporting (enabled on the repo) and
  a security contact, with a supported-versions table; issue
  templates gained a private-security contact link; expanded
  `CONTRIBUTING.md` (setup, tests, good-first-issue funnel);
  README status/security-model updates; release workflow archive
  names now follow the pushed tag instead of a hardcoded 1.0.0.
  Windows build fixes from the first release-workflow run:
  Unix-only process-group code in `runtimes/containers` and
  0600-permission code in `core/remote` are now `cfg(unix)`-gated
  with honest Windows fallbacks (direct-child kill on timeout;
  no ACL tightening yet). Release matrix no longer cancels the
  other platforms when one fails.
## [1.0.1] — 2026-12-21 — Security/correctness audit (wave 4)

Systematic audit of the Rust core, Lua/WASM runtimes, tools, API/MCP,
browser, sandbox and CLI. Every fix below was reproduced first
(failing test, crash, or hang) unless noted. 465 tests pass
(439 before, +26 regression tests), clippy clean.

### Fixed — security boundaries

- **API**: permissive CORS removed (only public `/health` keeps it, for
  the desktop shell); an empty `DREAM_API_TOKEN` fails closed instead of
  matching `Bearer `; non-loopback binds are refused without a token
  whatever `--addr` is passed; Observe mode refuses mutating endpoints;
  MCP messages validate the session *before* executing; scheduled
  workflow targets are workspace-confined like `/v1/workflows/run`;
  `workflows/` symlink escape and predictable voice temp files fixed;
  dashboard inline handlers are JS-string-encoded (quote-breakout XSS).
- **Browser**: only http/https navigation (no `file://`/`javascript:`/
  leading-dash Chromium switches), cloud-metadata/link-local refused,
  local pages only through the workspace-confined path (link navigation
  stays in the root), `verify_local_page` canonical confinement,
  `browser_login` only accepts login-shaped env-var names (a caller
  could previously point it at `OPENAI_API_KEY` + an attacker form) and
  https/localhost only, password forms never submit via GET, typed
  values are cleared on submit, history strips query strings.
- **HTTP**: only http/https reaches either transport (a `file://` URL
  previously fell through to the curl fallback and read local files);
  curl gets `--proto` restrictions, `--max-filesize` and `--` before
  the URL; response bodies capped; IPv6 loopback proxy check fixed.
- **Tools**: screenshot `out` paths confined to the workspace;
  `git -c alias.p=push p` and other config smuggling blocked in
  terminal/sandbox (plus `npm publish`/`docker push`); read-only git
  tools scrub env and neutralise repo-config command execution
  (fsmonitor/pager/hooks/external diff/protocol helpers); `git_commit`
  refuses to stage secret-looking files and reports rollback honestly;
  one-shot publish approvals are consumed only after validation +
  checkpoint; `research_topic` also requires FilesystemWrite;
  `web_fetch` refuses userinfo and IPv4-mapped/NAT64/multicast/
  documentation IPv6, body capped; secret redaction covers
  `--password x`, `"password": "x"`, `Bearer x` and URL userinfo.
- **Permissions**: `MemoryWrite` is mutating (Observe previously
  allowed it); `path_allowed` rejects empty roots and `..` traversal.
- **Lua/WASM**: cyclic/deeply-nested return tables are a clean error,
  not a host stack overflow; print/log output capped; `list_files`
  symlink cycles terminate; `read_file` requires a regular file and
  reads with a hard cap; executor re-validates capabilities; WASM gets
  a 64 MiB memory limit, log cap and plugin size cap.
- **Checkpoints**: restore pre-validates checksums, destination
  parents and types *before* deleting anything (a corrupt checkpoint
  previously deleted newer files first); parent-symlink escape
  refused; a secret file behind an innocent symlink name is no longer
  copied into the snapshot; more secret patterns; id collisions and
  symlinked checkpoint dirs handled.
- **Skills/MCP/sandbox/remote**: a skill file swapped after install
  (name/capabilities differing from the registry) refuses to run;
  corrupt registry is never silently overwritten; registry saves are
  atomic; MCP stdio servers get a scrubbed env and `kill_on_drop`,
  response lines/SSE chunks/events capped, server-supplied SSE
  endpoints must stay on the connected origin; sandbox rejects
  leading-dash programs, bad `extra_env` keys and protected bind
  destinations, and warns when Docker ignores extra env/binds;
  remote tokens are not sent to `/health` and not stored for
  plaintext-http non-loopback remotes; research deep-fetch validates
  public URLs (SSRF).

### Fixed — correctness / data loss

- `fs_append` no longer destroys non-UTF8 files; `fs_delete`/`fs_move`/
  `fs_copy` refuse the workspace root, self-copy and copy/move into
  itself; trash/backup names are unique (same-second collisions
  overwrote); `fs_restore` refuses symlinked trash entries; zip
  extraction fails closed when entry listing fails; `fs_read` capped.
- Calculator deep nesting errors instead of stack-overflowing.
- Terminal/sandbox output is drained with a cap (unbounded collection
  could OOM the agent); exit-0 is no longer reported as a passed test,
  and a 0-passed/0-failed suite is not strong evidence.
- Google/Gemini provider now sends `x-goog-api-key` (requests
  previously went out unauthenticated); empty API keys rejected.
- Memory `delete_all` also deletes the vector index (deleted memory
  stayed searchable) and export includes it.
- Cron: huge steps no longer overflow; Feb-29 schedules are found
  (5-year scan). Research title extraction no longer corrupts/panics
  on Unicode. Clipboard (xclip/xsel) and festival TTS stdin deadlocks
  fixed. CLI: invalid `--mode`/config mode is an error (no silent
  fallback to autonomous), chat EOF exits, failed runs exit non-zero,
  approval prompt shows tool + redacted args, strips control
  characters, and cannot be answered by a stale reader thread.
- `test_generate` validates the function identifier and never
  overwrites an existing test file.

### Known residual risks (documented, not fixed here)

- TOCTOU symlink swaps between path resolution and file operation
  (needs descriptor-relative I/O); hardlinks to outside files are not
  detected by symlink confinement.
- Bubblewrap still exposes host `/proc` (no PID namespace on hosts
  where a fresh proc mount is forbidden — see `docs/SANDBOX.md`).
- Browser localhost/LAN navigation remains allowed by design (local
  dev-server testing); only metadata/link-local is refused. DNS
  rebinding for allowlisted research/web-fetch domains is not pinned.
- Approval grants a category for the run (hard boundaries stay
  one-shot per action).

## [1.0.0] — 2026-11-28 — Phase 8: Public Release

### Added

- Security audit (`docs/SECURITY-AUDIT-1.0.md`): `cargo audit` over the dependency tree (cargo-audit 0.23.0) plus a code review of the permission engine, sandbox, MCP server and API auth. Two real findings fixed (see Fixed), one residual warning (fxhash, unmaintained, no fix available).
- Health check (`core/doctor`, `dream-doctor`): `dream doctor` probes the install — Rust version (needs 1.75+), `cargo`/`git`, data-dir writability (probe file written and read back), `DREAM_API_TOKEN`, sandbox backend (`SandboxBackend::detect`), Ollama reachability (TCP connect to 127.0.0.1:11434), and optional tools (ffmpeg, tesseract, whisper.cpp, espeak-ng, chromium, bwrap, docker) — and prints a health report, exiting non-zero when something required is broken. `dream doctor --json` prints the report as JSON. 13 doctor tests.
- Public benchmark suite (`core/benchmarks`, `dream-benchmarks`): `dream benchmark` runs a fixed 10-task set (file creation, research, code fix, workflow run, skill run, memory recall, git operation, analysis, slides creation, team run) with the Demo provider and local tools, each task in its own fresh workspace, and records success/latency/evidence counts to `benchmarks/results/<date>.json`. `dream benchmark --list` prints the task set; `--only <id>` runs one task. Every result records its method (`agent-run` vs `subsystem`) so a reader can tell what was measured. See `docs/BENCHMARKS.md` for the real numbers from this VM. No comparison with any other agent is claimed. 15 benchmark tests.
- Installation packages: `scripts/install.sh` (builds from source with cargo, installs to `~/.local/bin`, verifies with `dream --version` and `dream doctor`), `Dockerfile` (multi-stage build, runs `dream serve`; not built in this VM — no Docker there — and never pushed to a registry), `.github/workflows/release.yml` (release binaries for Linux/macOS/Windows, never run on GitHub — no remote exists).
- Documentation: `docs/README.md` (index of every doc), `CODE_OF_CONDUCT.md` (Contributor Covenant 2.1), `SECURITY.md` rewritten with a vulnerability-reporting process (private report, no public issue for security), `docs/GETTING-STARTED.md` (zero to first `dream run`), a full README rewrite accurate to 1.0.0, and stale-doc fixes (`docs/API.md` version example, issue templates).
- Community system: skill contribution template (`skills/TEMPLATE.lua` + `skills/CONTRIBUTING-SKILL.md`), plugin template (`plugins/TEMPLATE.md`), issue/PR templates in `.github/`, `GOVERNANCE.md` (single maintainer: Polash).
- Release artefacts: `docs/RELEASE-CHECKLIST-1.0.md`, `docs/RELEASE-NOTES-1.0.md`, version 1.0.0.
- 31 new tests (397 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings.

### Fixed

- **Terminal tool bypassed the Publish hard boundary** (audit): the allowlist is first-token only, so `terminal "git push"` published without the explicit approval the `git_push` tool requires, and `terminal "cargo publish"` published to crates.io. `ToolRegistry::blocked_subcommand_reason` now refuses `git push/pull/fetch/clone/commit` and `cargo publish/login/owner/yank` in both `terminal` and `sandbox_exec`, naming the tool that enforces the boundary. Regression test added.
- **File tools followed symlinks out of the workspace** (audit): `ToolRegistry::resolve` only normalised lexically, so a symlink inside the workspace pointing outside it let `fs_read`/`fs_write` read and write outside. `resolve_symlinks` now walks the path component by component from the canonical root, resolves every symlink through the filesystem, and refuses dangling symlinks outright. Symlinks that stay inside still work. Regression test added (escaping read, escaping write with the outside file verified untouched, dangling symlink, inner symlink).
- **API token comparison was not constant-time** (audit): the bearer-token check used `==`. `tokens_equal` now folds every byte through XOR. Test added.
- **wasmtime 30.0.2 → 36.0.23**: 27 advisories fixed, including two critical (9.9) Cranelift miscompilations, two critical (9.0) sandbox escapes, and a high (8.8) filesystem sandbox escape. The WASM runtime compiled unchanged against wasmtime 36.
- **rusqlite 0.32.1 → 0.41.1** (libsqlite3-sys 0.30.1 → 0.39.1): fixes C SQLite CVE-2026-119375 (RUSTSEC-2026-0459, medium). Four small code changes for the rusqlite 0.41 API: `u64: FromSql` removed (read `i64`, cast to `u64` in `memory` ×3 and `core/sessions` ×4) and `Statement::column_names()` now returns an iterator.
- **The benchmark suite itself found two real bugs while it was
  being run** (both fixed before the final run, with regression
  tests): (a) `test_run` could not find the toolchain when
  `~/.cargo/bin` was not on PATH, so the code-fix task's
  sandboxed `cargo test` failed to start and the harness misread
  the 0/0 parse as a passing suite — `which()` and
  `rust_sysroot()` now fall back to `$HOME/.cargo/bin`, and the
  harness treats a `test_run` that itself failed as a harness
  failure, not a reproduced bug; (b) the harness re-parsed
  `test_run`'s human-readable output, whose header restates the
  counts, so one real passing test was counted twice — the
  harness now reads the structured `TestSuite` evidence. See
  `docs/BENCHMARKS.md` for the full story.
- The Phase 5 MCP Observe-mode git leak fix was re-verified in the audit and still holds (exactly the 10 read-only tools in Observe mode).

### Known limits (1.0.0)

- No published release, no remote repository, no CI runs on GitHub yet. Release binaries are unsigned (no signing key yet). The Dockerfile was not built (no Docker in this VM).
- No Windows/macOS testing — Linux only. The desktop app is a scaffold that has never been compiled.
- One residual audit warning: fxhash 0.2.1 is unmaintained, with no fixed upgrade available (transitive dependency). Residual risks are listed in `docs/SECURITY-AUDIT-1.0.md` §3: zip symlink entries are not inspected before extraction, prompt injection is not scanned, the API has no rate limiting or TLS, the terminal tool is not namespaced, and there is no secret vault.
- The 1.0.0 audit was done by the project's own agent, not an independent auditor.
- Still no hosted cloud, no real integrations (Gmail/Calendar/GitHub/Slack), no transcription/TTS/OCR engine bundled, no raw mouse/keyboard injection (deliberate), no WebSocket run streaming, Docker backend untested, real provider calls via rustls rejected by this VM's TLS-terminating proxy (Demo/Ollama unaffected).

## [0.7.0] — 2026-11-28 — Phase 7: Advanced Capabilities

### Added

- Voice input/output (`core/voice`, `dream-voice`): `dream voice transcribe <audio.wav>` (whisper.cpp binary when installed — `$WHISPER_CPP_BIN` or PATH — else OpenAI Whisper API via system curl; honest "no transcription engine available" error listing exactly what was checked, never an invented transcript), `dream voice speak <text> [--out out.wav]` (espeak-ng / espeak / festival / macOS `say`), `dream voice run <audio.wav>` (transcribe, then run the text as a goal). Audio probing via ffprobe/ffmpeg. Transcripts stored in memory with `source: voice`. Dashboard Voice tab (MediaRecorder → `POST /v1/voice/transcribe`). 8 voice tests. See `docs/VOICE.md`.
- Multimodal image input (`core/vision`, `dream-vision`): `dream vision describe <image.png>` — AI vision via an OpenAI-compatible chat model when `OPENAI_API_KEY` is set (`vision: ai`), otherwise honest local analysis (`vision: local`): format/dimensions/bit-depth from PNG/JPEG/GIF/BMP headers, dominant colours sampled from real pixels via ffmpeg, metadata via ffprobe. `dream run "<goal>" --image <file>` attaches an image to a goal. `dream vision ocr` reuses tesseract when installed. 8 vision tests. See `docs/VISION.md`.
- Creative production studio (`core/creative`, `dream-creative`): `dream create report <topic>` (Phase 3 research → Markdown with cited sources), `dream create slides <topic>` (self-contained HTML slide deck, arrow-key navigation), `dream create summary <file>` (extractive summary — sentences from the source only), `dream create newsletter <topic>` (recent memory decisions with reasons + quick research). 8 creative tests. See `docs/CREATIVE.md`.
- Scheduled automation (`core/cron`, `dream-cron`): a real 5-field cron implementation in Rust (lists, ranges, steps, month/day names, standard dom-or-dow rule, local-time aware, DST-safe scanning) with a JSON schedule store; `dream schedule add <name> --cron "0 9 * * *" --workflow <file>|--goal "<goal>"`, `list|remove|run-now`, `dream schedule run` daemon (30 s tick). Schedules also run while `dream serve` is alive (background tick in the API server). Dashboard Monitor panel lists schedules. API: `GET /v1/schedules`, `POST /v1/schedules`, `POST /v1/schedules/run-now`. 9 cron tests. See `docs/SCHEDULING.md`.
- Remote execution, local-first (`core/remote`, `dream-remote`): `dream remote add <name> <url> [--token X]`, `list|remove|check|run` — real client code against another Dream Agent server's `/health` and `/v1/run` API (native rustls + curl fallback via `dream-http`). `dream serve --expose` binds `0.0.0.0:8080` with a loud warning that `DREAM_API_TOKEN` is required. API: `GET /v1/remotes` (never leaks tokens), `POST /v1/remotes`, `POST /v1/remote/run`. 3 remote tests. See `docs/REMOTE.md`.
- Distributed teams: `dream team run "<goal>" --remote <name>` delegates the Researcher role to a remote server; its report is merged, labelled by origin (remote), and stored in memory as a `remote` turn. The protocol is HTTP + the existing API, not a new distributed runtime. See `docs/REMOTE.md`.
- Data analysis (`core/analysis`, `dream-analysis`): `dream analyze <file.csv|file.md>` — RFC 4180-style CSV parsing (quoted fields, embedded commas/newlines), per-column numeric stats (mean/median/min/max/population stddev) and top categorical values, text stats; Markdown report + JSON. 10 analysis tests. See `docs/ANALYSIS.md`.
- `dream-http` gained `post_json` (native + curl fallback) and `get_string_with_headers`, used by vision and remote clients. 1 new http test.
- 62 new tests (366 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings. Live smoke test in the headless VM: voice transcribe on a generated tone WAV (honest no-engine error), vision describe on a generated red PNG (local analysis, 4x3, dominant red), `dream create slides` built a real HTML deck, schedule add + run-now executed a workflow, a remote pointed at a local `dream serve` ran a goal through it, `dream analyze` computed real stats from a CSV.

### Fixed

- Two cron test constants were wrong (hand-computed Unix timestamps off by a day; the algorithm was correct) — fixed with `date`-verified values.

### Known limits (Phase 7)

- **No hosted Dream cloud exists.** A "remote" is another `dream serve` you run yourself. Team distribution is delegation over HTTP — no shared memory, leader election, or distributed runtime.
- No transcription/TTS/OCR engine is bundled: whisper.cpp, espeak-ng, tesseract and ffmpeg are system tools. Without them, voice/vision/OCR report honestly and do nothing. This VM has ffmpeg only — no whisper.cpp, espeak, or tesseract — so transcription, TTS and OCR are verified only on their honest-error paths here.
- AI vision needs `OPENAI_API_KEY`; without one, vision is local analysis only (dimensions + colours, not content understanding). The provider path is implemented but was not exercised live in this VM (no key; the VM's TLS-terminating proxy also blocks rustls provider calls — curl fallback applies).
- Schedules only run while a Dream process is alive (`dream serve` / `dream schedule run`). No system-cron or cloud scheduler.
- With the Demo provider, a remote research run (`dream team run --remote`) can fail verification: the Demo provider's canned research plan produces no verifiable evidence, so the remote reports `failed` and the local run continues with the remote report labelled as failed. With a real provider key the remote research step completes. The delegation itself (HTTP call, report merge, origin labelling) works either way.
- Still no security audit, no benchmarks run, Docker backend untested, no own model, no cloud, no Windows/macOS testing.

## [0.6.0] — 2026-11-28 — Phase 6: User Experience

### Added

- Web dashboard (`protocols/api/dashboard.html`, served at `GET /` by the Axum API, embedded with `include_str!`): a single static HTML page, no build step, vanilla JS + fetch. Tabs: Home (system status, recent activity), Run a goal (plan/run with full JSON report), Sessions, Memory explorer (TF-IDF/vector search with mode label, knowledge-graph SVG, decision history with reasons), Tools (+ MCP status), Skills (run/test), Workflows (list + visual editor), Monitor, Workspace. Live data is polled every 10 s and the page says so — no WebSocket streaming. Every number comes from the real API; a failed call shows its error honestly. Token box in the header when `DREAM_API_TOKEN` is set (browser local storage only). CLI: `dream serve [--open]`, `dream dashboard`. 7 new API tests. See `docs/DASHBOARD.md`.
- Project workspace: `dream workspace init [path] [--name NAME]` creates `dream-agent.yaml` + `.dream/` + `workflows/` and registers the project in memory (so `dream resume <name>` works); `dream workspace show [path]` prints the config and top-level files; `GET /v1/workspace` serves the same to the dashboard (real file listing, max 100). 2 CLI smoke tests.
- Visual workflow editor (`core/workflows`, `dream-workflows`): a workflow is a JSON list of steps (`tool` | `skill` | `research` | `run` | `team`) with `depends_on`; validation catches duplicate ids, unknown kinds/tools, missing names/topics/goals, unknown or self dependencies, and cycles; execution is topological (Kahn), dependents of a failed step are skipped, a checkpoint is taken first, and a per-step evidence report is written to `<data_dir>/workflows/runs/<run_id>.json` and recorded in the journal and memory. CLI: `dream workflow list|validate|run`. API: `GET /v1/workflows`, `POST /v1/workflows/run|validate|save`. Dashboard editor: add/remove/reorder steps, set dependencies, save as JSON, save & run. 3 example workflows in `workflows/examples/` (research-then-write, code-review, daily-digest). 14 workflow tests + 5 CLI smoke tests. See `docs/WORKFLOWS.md`.
- Agent monitoring (`core/monitor`, `dream-monitor`): one summary from real persisted data only — sessions by status and last run (`sessions.db`), event-kind counts and steps executed/failed (event journal), evaluations (runs, success rate, total/average cost, average latency, per-provider) from the Lab history with "no data yet" when empty, and per-tool usage counted from workflow run reports (labelled `source: "workflow_runs"`; runtime-level per-tool counters are not persisted yet). CLI: `dream monitor`. API: `GET /v1/monitor`. Dashboard Monitor panel. 5 monitor tests.
- Memory explorer: `GET /v1/memory/graph` (graph edges, facts, recent decisions with reasons) backs the dashboard's knowledge-graph SVG and decision history.
- Tauri desktop scaffold (`apps/desktop/`): a real Tauri 2 project — standalone crate (not a workspace member), `tauri.conf.json` (window, bundle targets, CSP), Rust shell with tray menu (Open Dashboard, Quit) and commands (`dashboard_url`, `backend_status`, `open_dashboard`), vanilla-HTML frontend that embeds the dashboard when `dream serve` is up and explains how to start it when it is not. See `docs/DESKTOP.md`.
- 31 new tests (304 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings. Live smoke test in the headless VM: `dream serve` answered dashboard HTML + `/health` + `/v1/status` + `/v1/tools` + `/v1/memory/search` over real HTTP; `dream workflow run` on research-then-write completed end-to-end with the Demo provider; `dream monitor` printed the summary; all 3 example workflows validated.

### Known limits (Phase 6)

- The Tauri desktop app was **not compiled here**: this VM has no WebKitGTK/GTK dev libraries (`gdk-3.0` not found) and no `cargo-tauri`, so no desktop binary exists. The scaffold is real and documented, but the first build must happen on a machine with the system libraries (or CI). No Windows/macOS testing of the desktop app.
- The dashboard polls (10 s); there is no WebSocket run streaming. The workflow editor sends tool steps with empty `args: {}` — edit the JSON for steps that need arguments. A `team` workflow step currently behaves like `run` (the runtime delegates internally). Per-tool usage in monitoring comes from workflow run reports only.

## [0.5.0] — 2026-11-28 — Phase 5: Extensibility

### Added

- Real Lua execution (`runtimes/lua`, mlua 0.10, Lua 5.4): the `skills/project_inspector.lua` example executes for real — dangerous globals removed (`io`, `os`, `package`, `debug`, `dofile`, `loadfile`, `load`, `require`), 32 MiB memory limit, 2,000,000-instruction budget via hook, `print` captured, capability interface only (`list_files` workspace-confined, `read_file` 256 KiB cap, `calculator` via the tested parser), output validation (must be a table with boolean `success`). CLI: `dream skill run <skill.lua>`, `dream skill test <skill.lua>`. 3 more example skills: `file_summarizer`, `todo_scanner`, `workspace_stats`. 14 Lua tests. See `docs/SKILLS.md`.
- WASM plugins (`runtimes/wasm`, Wasmtime 30): real execution with a fuel limit (1,000,000 instructions per call), only the `env.log(ptr, len)` import allowed (any other import rejected at load), ABI v1 with `(ptr, len)` string export pairs, fresh store + instance per call. Example plugin built for real from Rust (`plugins/example-wasm/`, no_std cdylib, `add`/`describe`/`describe_len`, `plugins/example.wasm` 433 bytes, `plugins/example-wasm/build.sh`). CLI: `dream wasm run <file> <function> [a b]`, `dream wasm info <file>`. 7 WASM tests (including a hand-assembled minimal module). See `docs/WASM.md`.
- Full MCP (`protocols/mcp`): SSE transport — `McpSseClient` (raw HTTP/1.1 chunked SSE reader, endpoint event, POST + response matching, 30 s timeout) and the Axum API serving `/mcp/sse` + `/mcp/messages`; prompts/resources support in client and server (built-in prompts `plan-goal`, `review-changes`; resources `dream://status`, `dream://tools`); server exposes the full tool registry with permission checks (`McpServer::with_registry`, async handler) — Observe lists and runs 10 read-only tools only, Supervised lists all but mutating calls fail with "needs approval", Autonomous follows the policy; protocol version `2026-03-19`. CLI: `dream mcp serve` (full registry now), `dream mcp sse <url>`, `dream mcp prompts|resources <server-cmd...>`. 13 MCP tests (was 7), including a real SSE round-trip against a hand-rolled test server and a registry-server test proving Observe refuses `fs_write` and path escapes. See `docs/MCP.md`.
- Skill marketplace, local-first (`core/skills`, `dream-skills`): registry format (name, version, description, author, capabilities, dependencies, entry, local rating), install validates via the Lua loader before registering anything (a forbidden capability installs nothing), `dream skill list|bundled|install <path>|uninstall|info|search|run|test|rate|recommend <goal>`, ratings stored locally, recommendations by simple keyword matching (labelled as such in the CLI output). 9 tests. See `docs/SKILLS.md`.
- Plugin SDK + Developer API (`core/plugin-sdk`, `protocols/api`): `DreamPlugin` trait + `PluginRegistry` (built-in `calculator` plugin), `LuaPlugin` and `WasmPluginAdapter`, `dream plugin new <name>` scaffolding a valid Lua skill plugin; full Axum HTTP API replacing the minimal Tokio server — `GET /health`, `GET /v1/status`, `POST /v1/plan`, `POST /v1/run`, `GET /v1/sessions`, `GET /v1/memory/search`, `GET /v1/memory/vector` (reports mode), `GET /v1/tools`, `GET /v1/skills`, `POST /v1/skills/run|test`, `GET /mcp/sse` + `POST /mcp/messages`, `DREAM_API_TOKEN` Bearer auth (`/health` stays open), permissive CORS for the local dashboard. Runs use the Demo provider with API approvals denied (no stdin to ask on). 6 API tests + 6 SDK tests. See `docs/PLUGINS.md` and `docs/API.md`.
- Real vector index (`memory`, `dream-memory`): embeddings stored as f32 blobs in a new `vectors` table with a `vector_meta` table; Ollama embeddings (`nomic-embed-text`, or any model with "embed" in its name) when Ollama runs on localhost:11434, otherwise TF-IDF vectors (512-term corpus vocabulary) with cosine similarity; mode re-probed on every search, index rebuilt automatically when empty/stale/mode-changed; mode labelled honestly on every hit. CLI: `dream memory vector <query>`, `dream memory index`. 4 new memory tests (20 total). See `docs/MEMORY.md`.
- 41 new tests (273 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings. Live smoke test in the headless VM: Lua skills ran for real (`project_inspector` listed `notes.txt`, `todo_scanner` found the TODO at line 2), WASM `add(40, 2) = 42`, marketplace install + run + test + recommend + rate round-tripped, HTTP API answered health/status/tools (42)/plan/vector live, MCP SSE client connected and listed the 10 Observe-mode tools, `dream mcp serve` in Observe mode refused `git_push` while `calculator` returned 42 with evidence.

### Fixed

- MCP Observe mode leaked mutating Git tools: `Category::Git` is not classified as mutating (pre-existing — `git_status` is a read), so `git_commit`/`git_push`/`git_pull`/`git_pr` appeared in the Observe tool list and could have executed. Phase 5 adds a name-level guard (`is_read_only_tool`) enforced in both the listing and the execution handler; the Observe list is now exactly the 10 read-only tools.
- The Phase 2 CLI smoke test asserted the old read-only MCP server (no `fs_write` listed); updated to the Phase 5 behavior — supervised mode lists the full registry, a mutating call fails with "needs approval".

### Known limits (Phase 5)

- Marketplace is local-first only (no online store, no central ratings, no auto-updates); WASM plugins compute + log only (no tool callbacks, no WASI); MCP sampling/elicitation/roots/progress/tasks not implemented; API has no WebSocket run streaming, no multi-user, no rate limiting, no TLS; no raw mouse/keyboard injection by design; no Windows/macOS testing; no security audit; no benchmarks run; Docker backend still untested; real provider calls via rustls still rejected by this VM's TLS-terminating proxy (Demo/Ollama unaffected).

## [0.4.0] — 2026-11-28 — Phase 4: Computer Operation

### Added

- Browser automation (`tools/browser`, `dream-browser`): two drivers chosen at runtime and never faked — an HTTP-DOM driver (always available; fetch via `dream-http`, DOM parsing for title/text/links/forms, form fill + submit, selector checks) and a Chromium driver (when a chromium binary is installed; `--headless=new --dump-dom` for the rendered DOM, `--screenshot` for a real PNG). Multi-tab `BrowserSession` persisted to `data/browser/session.json` + `history.jsonl` (credentials never recorded), `login` fills fields from named env vars only (never logged), `test_url` website testing with `--expect` selectors, click recovery (retry once with the other driver). CLI: `dream browser open|click|type|shot|test|tabs|login`. See `docs/BROWSER.md`.
- Visual computer control (`tools/computer`, `dream-computer`, safe subset): window list/focus via `wmctrl` when a display exists, application launching from an allowlist only (default: firefox, chromium, chrome, code, gedit, gnome-text-editor, gnome-terminal, xterm, nautilus; extend via `DREAM_ALLOWED_APPS`), clipboard via `xclip`/`xsel`, screen capture via `scrot`/`import`, screenshot understanding (PNG dimensions + OCR via `tesseract` when installed, honest "no OCR available" otherwise), a persisted "Dream is controlling X" banner (`dream computer banner show|pause|resume`), and a deterministic `FakeDisplay` backend for headless runs, always labelled fake. Hard refusal for sensitive apps (banking/health/messaging/password managers) before the allowlist is checked. **No raw mouse/keyboard injection exists — deliberate safety limit.** CLI: `dream computer list|focus|launch|shot|clipboard|banner`. See `docs/COMPUTER.md`.
- Visual verification loop: `dream verify-page <file>` opens a local HTML page, checks it loads with title and expected elements, screenshots when Chromium is available, and writes a Markdown report to `data/shots/verify-<name>.md`.
- 13 new tools (42 total): `browser_open`, `browser_click`, `browser_type`, `browser_shot`, `browser_test`, `browser_tabs`, `browser_login`, `computer_list_windows`, `computer_focus`, `computer_launch`, `computer_shot`, `computer_clipboard`, `verify_page`. New permission categories `Browser` and `ComputerControl`; new evidence types `Screenshot`, `BrowserState`, `WindowFocused` accepted by the Reviewer.
- 43 new tests (232 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings. Live smoke test in the headless VM: `dream verify-page` PASS on a local page, `dream browser test https://example.com --expect p` PASS (real web via curl fallback), `dream computer launch 1password` correctly refused, `dream computer list/shot` correctly report no display tooling.
- Fixed: runtime tests no longer leak temp dirs — `TestWs` guard deletes its `dream-runtime-test-*` dir on drop (this had filled the 512 MB `/tmp` tmpfs until tests failed with "database or disk is full").

### Known limits (Phase 4)

- No Chromium, Playwright, wmctrl, scrot, xclip, or tesseract in this VM and no `DISPLAY` — the real display paths are verified only where the tooling exists; Chromium click/type are STUBs (need Chrome DevTools Protocol, not implemented); no raw mouse/keyboard injection by design; no real display tested. No Windows/macOS testing; no security audit; no benchmarks run.

## [0.3.0] — 2026-11-28 — Phase 3: Intelligence

### Added

- Deep research engine (`core/research`, `dream-research`): DuckDuckGo HTML search + Wikipedia API (no key), GitHub public API and page fetches at `--depth deep`, `pdftotext` PDF extraction when installed (reports unavailable when missing), credibility scoring (domain tier + corroboration), cross-source verification (2+ independent domains to mark verified), contradiction detection, citations, Markdown reports with Verified / Single-source / Assumptions / Contradictions / Sources sections. CLI: `dream research "<topic>" --depth quick|deep --out <file>`. The Planner can run a research step before coding; `research_topic` is the 29th tool (Network category, writes `research/<slug>.md`). See `docs/RESEARCH.md`.
- Shared HTTP layer (`core/http`, `dream-http`): system TLS roots via `rustls-native-certs` plus Mozilla roots, `HTTPS_PROXY`/`https_proxy` honoured for non-local hosts, and a system-`curl` fallback when the native rustls client is rejected by a TLS-terminating proxy. Research, providers and `web_fetch` all use it. Live verification: `dream research "Rust programming language"` returned 12 real sources and 12 verified facts (DuckDuckGo 8, Wikipedia 5).
- Advanced memory (`memory`, `dream-memory`): TF-IDF ranked search (`dream memory ranked`, honestly labelled — no real vector DB yet; that is Phase 5+), knowledge-graph typed relations (`decided_because`, `depends_on`, `caused_by`, `fixed_by`, `supersedes`, `relates_to`) with BFS path finding, session summarisation (decisions + reasons kept), context compression with a token budget that never drops the safety policy or current goal, dedup (with an FTS5 stale-row fix), expiry that never deletes decisions, and project continuity via `dream resume <project>`. See `docs/MEMORY.md`.
- Model routing v2 (`core/reasoning`, `dream-reasoning`): `dream router benchmark` compares providers on recorded Evaluation Lab history only (success rate, cost, latency, context, fallback rate; "no data yet" when empty — nothing invented), parallel reasoning over 2–3 approaches picked by verification score, uncertainty detection with low-confidence flags, and contradiction detection in reasoning.
- Multi-agent orchestration v2 (`core/orchestrator`, `dream-orchestrator`): dynamic `Team` (spawn, custom roles, independent memory, performance scores from real Lab outcomes, agent-to-agent messages via the event journal, `best_idle`, `reassign`, parallel groups from topological levels, Reviewer-wins-on-evidence disagreement resolution with `EscalateToHuman` fallback, human intervention points). CLI: `dream team run "<goal>"` shows which agent did what. See `docs/ORCHESTRATION.md`.
- Context management: token-budgeted context blocks (pinned safety policy + goal), per-project `dream-agent.yaml` config parser (name, mode, instructions, allowed tools).
- Agent Intelligence Lab (`dream lab propose|list|apply|rollback`): evidence-based improvement proposals from Lab history (failing provider ≥3 runs <50% → route away; ≥2 timeouts → 120s timeout; avg cost >$0.05 → cheaper model for simple tasks). Config-level changes only, versioned, stored in `data_dir/lab/proposals.json`, reversible. Never rewrites core code or safety policies.
- Evaluation rows now record the provider (`provider` field, with a migration for existing databases).
- Fixes found by the final live smoke tests: session IDs were `sess_<unix-seconds>` and two runs in the same second collided (`UNIQUE constraint failed: sessions.id`) — now nanosecond time plus process id, with a regression test. `dream run` / `dream team run` now register the workspace as a project in memory (name from `dream-agent.yaml` or the workspace directory), so `dream resume <project>` works after a run instead of only for projects created via the API.
- 42 new tests (189 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings.

### Known limits (Phase 3)

- Real provider calls via rustls are rejected by the dev VM's TLS-terminating egress proxy (it closes rustls sessions before any response); Demo provider and local Ollama (localhost, no proxy) are unaffected, and research works via the curl fallback. On a normal network, provider calls work directly.
- No real vector DB yet (TF-IDF only); Lua execution still Phase 5; browser/computer control still Phase 4; MCP SSE not done (stdio only); no Windows/macOS testing; no security audit; no benchmarks run.

## [0.2.0] — 2026-11-28 — Phase 2: Autonomous execution

### Added

- Sandboxed code execution (`runtimes/containers`, `dream-sandbox`): backends Docker / Bubblewrap / user-namespace / restricted process, detected at runtime and never faked; env scrubbing, workspace confinement, timeout, memory/CPU limits, per-backend isolation guarantees recorded in every result. Bubblewrap recipe verified live (files outside the workspace invisible, env scrubbed, network unreachable). Docker backend implemented but untested in this VM (no Docker installed).
- Full filesystem tools (registry now 28 tools): `fs_append`, `fs_move`, `fs_copy`, `fs_delete` (checkpoint first, then trash, restorable — never silent), `fs_compare`, `fs_zip_extract` (path-traversal safe), `fs_backup`.
- Full terminal: working-directory confinement, JSONL command history in the event data, exit-code evidence.
- Full git: `git_branch`, `git_commit` (checkpoint first, auto-rollback on failure), `git_push`/`git_pull` (explicit approval required — publishing is a hard boundary), `git_pr` via `gh` (fails clearly when absent), `git_conflicts` (reports, never auto-resolves).
- Checkpoints (`core/checkpoints`, `dream-checkpoints`): file snapshots + FNV-1a change-detection checksums + git HEAD; `dream checkpoint list|create|restore|rollback`; automatic rollback to the run-start checkpoint on failure in Autonomous mode.
- Task planning v2: step dependencies, topological ordering (errors on cycles/unknown deps), retry with exponential backoff, recovery (replan, retry, ask user, roll back); failed steps' dependents are skipped, independent steps still run.
- Testing and verification: `test_generate` (Rust/Python/JS skeletons), `test_run` (detects cargo/npm/pytest, runs sandboxed), `test_regression` (compares pass/fail with a baseline).
- MCP stdio transport (`protocols/mcp`): `McpStdioClient` (spawn/initialize/list_tools/call_tool/shutdown) and `McpServer` (`handle` pure function, `serve_io`, `serve_stdio`); `dream mcp serve|list|call`. The served tools are read-only (`fs_read`, `calculator`) in Observe mode.
- Evaluation Lab v2: per-run records now include recovery outcome, step count and evidence count, persisted in SQLite (`evaluations` table); `dream eval` prints the report.
- New CLI commands: `dream checkpoint`, `dream mcp`, `dream eval`, `dream sandbox <command...>`, `dream test run|generate|regression`.
- 51 new tests (147 total, 0 failures); `cargo fmt --check` clean; `cargo clippy --workspace --all-targets` 0 warnings.

## [0.1.0] — 2026-11-28 — Phase 1: Core foundation

### Added

- Rust workspace monorepo: 16 crates (`core/*`, `memory`, `providers`,
  `tools`, `agents`, `runtimes/lua`, `runtimes/wasm`, `protocols/*`,
  `apps/cli`).
- Agent execution loop: goal → plan → delegate → act → observe →
  verify with evidence → replan on failure → report.
- Multi-model provider system: Demo (offline) + OpenAI, Anthropic,
  Google Gemini, DeepSeek, Mistral, Qwen, Groq, OpenRouter, Ollama,
  OpenAI-compatible adapters; fallback chain provider → Ollama → Demo.
- Intelligence Router: per-task-type model selection, user override,
  cost estimation before selection.
- Tool registry: 10 tools (filesystem, terminal, git read-only,
  calculator, web fetch), all permission-gated.
- Permission engine: Observe / Supervised / Autonomous, default-deny,
  per-category grants, hard boundaries (secrets/publish/spend),
  audit log, emergency stop.
- Memory: short-term buffer, SQLite conversations/decisions/attempts/
  workflows/facts, FTS5 search, knowledge-graph edges, export,
  delete-all.
- Multi-agent orchestration: 15 agent specs, coordinator delegation,
  independent Reviewer that verifies evidence.
- Sessions persisted in SQLite; append-only event journal.
- Evaluation Lab: success rate, cost, latency, error classification.
- MCP protocol types + read-only server tool list.
- Minimal HTTP API: `GET /health`, `GET /v1/status` (`dream serve`).
- Lua skill loader + sandbox policy; example skill
  `skills/project_inspector.lua` (execution in Phase 5).
- CLI: `dream run/plan/chat/sessions/memory/config/tools/router/serve`.
- Docs: README, ARCHITECTURE, SECURITY, ROADMAP, TOOLS, MODEL-ROUTER.
- CI (GitHub Actions), issue/PR templates, MIT license.
- 92 automated tests passing (`cargo test --workspace`), clippy clean.

### Known limitations (Phase 1)

- No browser automation or mouse/keyboard computer control (Phase 4).
- No WASM execution (Phase 5); no Lua execution (Phase 5).
- No real Gmail/Calendar/GitHub/Slack integrations (MCP transport in Phase 2).
- No voice/multimodal input (Phase 7); no desktop/web UI (Phase 6).
- No OS-level sandbox yet (Phase 2); no security audit (Phase 8).
- No benchmarks run; no Windows/macOS testing (Linux only so far).
- Model names and prices in the router are defaults from November
  2026 and will drift — they are configurable, not facts.
