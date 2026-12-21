# Benchmarks — Dream Agent public suite (Phase 8)

No comparison with any other agent is claimed here. This suite
measures Dream Agent against its own past runs, on a fixed task
set, with the Demo provider (offline, no API key). A cheaper
agent that reliably finishes a task beats a more expensive agent
that fails halfway — so cost is reported per successfully
completed task, and success is verified independently of the
run's own status.

## The task set

Ten fixed tasks (`dream benchmark --list`). The same tasks, run
the same way, every time:

| # | Task | Method | What success means |
|---|---|---|---|
| 1 | file-creation | agent-run | `output.md` exists after `dream run` |
| 2 | research | agent-run | a `research/*.md` report exists, non-empty |
| 3 | code-fix | subsystem | `cargo test` fails before the fix, passes after it (0 failed, ≥1 passed) |
| 4 | workflow-run | subsystem | workflow report `success=true`, `summary.md` exists |
| 5 | skill-run | subsystem | Lua `workspace_stats` returns `success=true` with the real file count |
| 6 | memory-recall | subsystem | ranked search finds the stored marker fact |
| 7 | git-operation | subsystem | `git log` contains the commit made with the git tools |
| 8 | analysis | subsystem | mean of 1..10 is exactly 5.5 over 10 rows |
| 9 | slides-creation | subsystem | slides HTML exists with ≥1 `<section>` |
| 10 | team-run | subsystem | delegation covers ≥3 roles, parallel groups exist, an agent message is delivered |

**Methods.** `agent-run` hands the task to the agent loop as a
goal, exactly like `dream run` — it measures end-to-end agent
behaviour, including the keyword planner. `subsystem` drives the
subsystem the agent would use (tool registry, workflow runner,
Lua executor, memory store, creative studio, analysis,
orchestrator) directly, with the same inputs the agent would
pass — it measures the subsystem's reliability without the
planner in the middle. Every result records its method, so a
reader can tell what was measured. See `core/benchmarks/src/lib.rs`
for the task definitions and `core/benchmarks/src/runner.rs` for
the runner.

**Isolation.** Each task runs in its own fresh workspace under
`<data_dir>/benchmarks/<date>/<task-id>/` with its own data
directory, so tasks cannot pollute each other and a failed run's
auto-rollback cannot erase another task's evidence. A task that
fails records `success: false` with the reason — the runner
never retries silently and never substitutes a guess.

**What is measured.** Per task: `success` (boolean), `latency_ms`
(wall clock), `evidence_count` (evidence items the run produced),
`steps`, and the verifier's finding. No cost is reported per task
because the Demo provider costs nothing; `dream eval` reports
estimated cost for runs that used a real provider.

## How to reproduce

From the repository root, with Rust installed:

```bash
cargo test --workspace          # the suite's own tests must pass first
dream benchmark                 # or: cargo run -p dream-cli -- benchmark
```

The run prints one line per task and a summary, and writes the
full JSON to `benchmarks/results/<date>.json` (UTC date). Task
workspaces are kept under
`~/.local/share/dream-agent/benchmarks/<date>/` for inspection.
To run a single task: `dream benchmark --only analysis`. To see
the task set without running it: `dream benchmark --list`.

**Environment matters.** Latency depends on the machine, and two
tasks (research, slides-creation) need network access to
DuckDuckGo/Wikipedia via the curl fallback; on a machine without
network they fail honestly and the failure is recorded. The
results file records `host_os`, `rustc_version`, `provider`
(always `demo`) and the Dream Agent `version`, so a reader can
judge comparability. Do not compare latencies across machines.

**Disk cost.** The code-fix task builds a real Rust crate, so the
run transiently needs ~500 MB for its `target/` directory (more
on a machine with a cold cargo cache). The `target/` build cache
is pruned when the suite finishes — sources and outputs are kept
under `~/.local/share/dream-agent/benchmarks/<date>/` for
inspection, and the JSON results file is the permanent record.
Do not run the suite on a nearly-full disk: on a 512 MB `/tmp`
the run can fail with "No space left on device".

**Correction (2026-12-02).** The 2026-11-28 file-creation pass
below was for a 0-byte `output.md` — the old verifier accepted
mere existence. The verifier now requires non-empty content, and
the planner writes goal-derived content, so a future run only
passes when the deliverable really exists with content. The
2026-11-28 JSON is kept as a historical record of the old
behaviour, not as a valid pass.

## Results — 2026-11-28, this VM

Run with the 1.0.0 release binary (`./target/release/dream
benchmark`), Demo provider, on Linux (rustc 1.100.1). Full JSON:
[`benchmarks/results/2026-11-28.json`](../benchmarks/results/2026-11-28.json).
Task workspaces were kept under
`~/.local/share/dream-agent/benchmarks/2026-11-28/` for
inspection.

**10/10 passed (100%), 13,647 ms total.**

| Task | Result | Latency | Evidence |
|---|---|---|---|
| file-creation | pass | 2,433 ms | 3 — `output.md` exists (0 bytes; the planner writes empty content) |
| research | pass | 4,665 ms | 4 — 1 research report with sources (DuckDuckGo + Wikipedia via the curl fallback; rustls is rejected by this VM's proxy) |
| code-fix | pass | 569 ms | 1 — `cargo test`: 1 passed, 0 failed after the fix |
| workflow-run | pass | 1,416 ms | 2 — workflow report `success=true`, `summary.md` exists |
| skill-run | pass | 3 ms | 2 — `workspace_stats` returned `success=true`, `total_files=2` |
| memory-recall | pass | 1,377 ms | 2 — ranked search returned 2 hits containing the marker |
| git-operation | pass | 200 ms | 1 — `git log` contains `benchmark commit` |
| analysis | pass | 0 ms | 10 — mean of 1..10 is 5.5 over 10 rows |
| slides-creation | pass | 2,984 ms | 14 — slides HTML has 14 `<section>` elements (count varies run to run: it depends on how many verified facts the live research returns) |
| team-run | pass | 0 ms | 3 — delegation covers 3 roles, 3 parallel groups, message delivered |

**The first runs found two real bugs, and both were fixed
before this canonical run.** (1) The first run was 9/10: the
code-fix task failed because the sandboxed `cargo test` could
not start when `rustc`/`cargo` were not on PATH in that shell,
and the harness misread the 0/0 parse as a passing suite.
`test_run` now resolves the toolchain via `$HOME/.cargo/bin`
as well as PATH (the same fallback `dream doctor` uses), and
the harness treats a `test_run` that itself failed as a harness
failure. (2) The second run passed 10/10 but reported "2
passed" for code-fix: the harness re-parsed `test_run`'s
human-readable output, whose header restates the counts, so one
real passing test was counted twice. The harness now reads the
structured `TestSuite` evidence instead. This final run is the
canonical result.

**Reading the numbers honestly.** Latencies are wall-clock on a
shared 1.5-CPU VM and are not comparable across machines. The
research and slides tasks depend on live web access; on a
machine without network they fail and the failure is recorded.
`file-creation` writes an empty `output.md` — the planner's
`fs_write` step carries no content, so "pass" here means the
loop worked end-to-end, not that the file is useful.

## History

| Date | Version | Passed | Notes |
|---|---|---|---|
| 2026-11-28 | 1.0.0 | 10/10 | First run; two earlier attempts (9/10, then 10/10 with a double-counted pass) found and fixed two real harness/tool bugs — see above |
