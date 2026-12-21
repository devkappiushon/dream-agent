# Dream Agent 1.0.0 — Release notes (Phase 8: Public Release)

**Date:** 2026-11-28. **Status:** all 8 phases complete. This is
the first public release — source only, from a checkout. There
is no published binary, no remote repository, and no CI run on
GitHub yet; those are post-1.0 work, and this note does not
pretend otherwise.

## What Dream Agent is

An autonomous AI operating system, not just an agent that answers
questions or writes code. Five integrated capabilities — Think,
Act, Build, Remember, Improve — over 7 architecture layers, 20
major systems, in Rust (core) with Lua (skills) and WASM
(plugins), provider-independent, with no foundation model of its
own. A goal is only marked complete with proof: a file that
exists, an exit code of 0, a computed result, a passing test.

## What 1.0.0 contains — all 8 phases

- **Phase 1 — Core foundation (v0.1.0).** Rust workspace
  monorepo, multi-model providers (11 adapters + Demo +
  fallback), agent loop with proof-of-completion, 10 tools,
  permission engine (Observe / Supervised / Autonomous,
  default-deny), SQLite memory, sessions, event journal, CLI,
  Intelligence Router, Evaluation Lab, MCP types, Lua loader.
- **Phase 2 — Autonomous execution (v0.2.0).** OS-sandboxed code
  execution (Docker / Bubblewrap / user-namespace / restricted
  process), full filesystem/terminal/git tools, checkpoints with
  rollback, task planning v2, test generation/execution/
  regression, MCP stdio transport, Evaluation Lab v2.
- **Phase 3 — Intelligence (v0.3.0).** Deep research engine
  (multi-source search, credibility scoring, cross-source
  verification, citations), advanced memory (TF-IDF ranked
  search, knowledge graph, session summarisation, context
  compression, `dream resume`), model routing v2, multi-agent
  orchestration v2, self-improvement through evaluations.
- **Phase 4 — Computer operation (v0.4.0).** Browser automation
  (HTTP-DOM + Chromium drivers), safe visual computer control
  (windows, allowlisted apps, clipboard, screenshots, OCR),
  visual verification loop. No raw mouse/keyboard injection —
  deliberate.
- **Phase 5 — Extensibility (v0.5.0).** Real Lua execution
  (sandboxed, capability-only), WASM plugins (Wasmtime, fuel
  limited), full MCP (SSE, prompts/resources, permission-checked
  tool registry), local-first skill marketplace, plugin SDK +
  Axum HTTP API with token auth, real vector index (Ollama
  embeddings or TF-IDF).
- **Phase 6 — User experience (v0.6.0).** Web dashboard, project
  workspaces, visual workflow editor, agent monitoring, memory
  explorer, Tauri desktop scaffold (never compiled).
- **Phase 7 — Advanced capabilities (v0.7.0).** Voice
  input/output, multimodal image input, creative production
  studio (reports, slides, summaries, newsletters), scheduled
  automation (real cron), remote execution over the real API
  (local-first, no hosted cloud), distributed teams, data
  analysis.
- **Phase 8 — Public release (v1.0.0).** Security audit with
  fixes, `dream doctor` health checks, a public 10-task
  benchmark suite with real numbers, documentation
  (getting-started guide, docs index, code of conduct,
  vulnerability reporting, governance), installation packages
  (install script, Dockerfile, CI + release workflows), and a
  community system (skill/plugin templates, issue/PR templates).

## What's new in 1.0.0 specifically

- `dream doctor` — installation health check (toolchain, data
  dir, sandbox backend, API token, Ollama).
- `dream benchmark` — the public benchmark suite; results in
  `benchmarks/results/<date>.json` (see below).
- Security audit: wasmtime 30 → 36 (27 advisories), rusqlite
  0.32 → 0.41 (SQLite CVE), terminal publish bypass fixed,
  file-tool symlink escape fixed, constant-time API token
  comparison. Full details: `docs/SECURITY-AUDIT-1.0.md`.
- `scripts/install.sh`, `Dockerfile`, `.github/workflows/ci.yml`
  and `release.yml`, `docs/GETTING-STARTED.md`, `GOVERNANCE.md`.

## Benchmark results — 2026-11-28, this VM

Run with the 1.0.0 release binary, Demo provider, on Linux
(rustc 1.100.1). Full JSON:
`benchmarks/results/2026-11-28.json`.

**10/10 passed (100%), 13,647 ms total:** file-creation
2,433 ms, research 4,665 ms, code-fix 569 ms, workflow-run
1,416 ms, skill-run 3 ms, memory-recall 1,377 ms,
git-operation 200 ms, analysis 0 ms, slides-creation 2,984 ms,
team-run 0 ms. Two earlier attempts found and fixed two real
bugs (a `test_run` toolchain-PATH failure, and a double-counted
pass in the harness); this is the final re-run. Details:
`docs/BENCHMARKS.md`.

These are Dream Agent's own numbers on this machine, with the
Demo provider. They are not a comparison with any other agent,
and latencies are not comparable across machines.

## Verification done for this release

- `cargo test --workspace`: 397 tests, 0 failures.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets`: 0 warnings.
- `cargo audit`: 0 vulnerabilities, 1 unmaintained warning
  (fxhash, no fix available).
- Live smoke test in the headless VM (2026-11-28, release
  binary): `dream doctor` — healthy (7 pass, 1 warn, 0 fail,
  6 info; the warn is the unset `DREAM_API_TOKEN`, which is
  safe on localhost); the benchmark suite end-to-end — 10/10,
  13,647 ms, `benchmarks/results/2026-11-28.json` (two earlier
  attempts found and fixed two real bugs, see
  `docs/BENCHMARKS.md`); `scripts/install.sh` with
  `PREFIX=/tmp/dream-install-test` — exit 0, installed binary
  prints `dream 1.0.0` and its own `dream doctor` is healthy;
  `dream run "Create a file with a hello message" --mode
  autonomous` with the Demo provider — Completed, 3 steps,
  `output.md` created (0 bytes; the planner writes empty
  content).

## Honest limits

- **No published release.** No remote, no GitHub release, no
  published binaries. Release binaries are unsigned.
- **Linux only.** No Windows/macOS testing; the desktop app is a
  scaffold that has never been compiled; the Dockerfile was not
  built (no Docker in this VM).
- **No hosted cloud.** "Remote" means another `dream serve` you
  run yourself. No Gmail/Calendar/GitHub/Slack integrations.
- **No bundled voice/vision engines.** whisper.cpp, espeak-ng,
  tesseract, ffmpeg are system tools you install; without them
  those features report honestly and do nothing.
- **No raw mouse/keyboard injection** (deliberate safety limit).
  No Playwright; Chromium click/type need CDP.
- **No independent security audit.** The 1.0.0 audit was done by
  the project's own agent. Residual risks (zip symlink entries,
  prompt injection, no API rate limiting/TLS, terminal tool not
  namespaced, no secret vault) are listed in
  `docs/SECURITY-AUDIT-1.0.md` §3.
- **No own model, no cloud.** Real provider calls need a normal
  network; this VM's TLS-terminating proxy rejects rustls
  provider calls (Demo/Ollama unaffected).

## Getting started

See `docs/GETTING-STARTED.md`: install Rust, run
`./scripts/install.sh`, `dream doctor`, then `dream run "Create
a file with a hello message" --mode autonomous`. No API key is
needed to start — the Demo provider runs offline.
