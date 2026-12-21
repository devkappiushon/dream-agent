# Workflows — Dream Agent (Phase 6)

A workflow is a JSON list of steps with dependencies. Each step is a
tool call, a skill run, a research task, or a full agent run (`run`)
/ team run (`team`). Steps execute in topological order; dependents
of a failed step are skipped (never run against a broken state); a
checkpoint is taken before the run so a failed workflow can be rolled
back (`dream checkpoint restore <id>`).

## Format (JSON)

```json
{
  "name": "research-then-write",
  "description": "Research a topic, then write a summary file.",
  "steps": [
    { "id": "research", "kind": "research", "topic": "Rust async programming", "depth": "quick" },
    { "id": "write", "kind": "tool", "tool": "fs_write",
      "args": { "path": "summary.md", "content": "See research/rust-async-programming.md" },
      "depends_on": ["research"] }
  ]
}
```

Step kinds:

| kind | Required fields | What it does |
| --- | --- | --- |
| `tool` | `tool`, optional `args` | One tool from the registry, permission-checked against the current mode |
| `skill` | `name` | Run an installed skill (Lua, sandboxed, Phase 5) |
| `research` | `topic`, optional `depth` | `research_topic` tool: multi-source research, report written to `research/<slug>.md` |
| `run` | `goal` | A full agent run (Demo provider unless a key is configured) |
| `team` | `goal` | Same as `run` today (the runtime delegates to a team internally); a distinct team step is a Phase 7 item |

## Commands

```bash
dream workflow list [--dir <dir>]     # project workflows/ + bundled examples
dream workflow validate <file>        # ids, kinds, tool names, dependencies, cycles
dream workflow run <file> [--workspace <dir>]
```

Validation catches: duplicate ids, unknown kinds, unknown tools,
missing skill names / topics / goals, unknown or self dependencies,
and dependency cycles. A workflow that fails validation never runs.

## Examples

`workflows/examples/` (bundled, run from the repo root):

- `research-then-write.json` — research "Rust async programming"
  (live web), then write `summary.md`.
- `code-review.json` — `git_status` + `git_log` + `git_diff`, then a
  `run` step that writes a review to `review.md`. Note: with the Demo
  provider the `run` step reports Completed but the Demo provider's
  canned plan writes an empty `output.md` and does not create
  `review.md` — a known Demo-provider limitation from Phase 1, not a
  workflow bug. With a real provider key configured, the review step
  writes `review.md`.
- `daily-digest.json` — research AI news, write `digest.md`, sanity
  check with the calculator.

Run one:

```bash
dream workflow run workflows/examples/research-then-write.json --workspace .
dream workflow run workflows/examples/code-review.json --workspace . --mode autonomous
```

Note: `fs_write` and `git_*` steps need the FilesystemWrite / Git
categories granted, so run examples with `--mode autonomous` (or
approve interactively in supervised mode). The `research` step needs
network access and writes under `research/` — in Autonomous mode the
workflow runner grants the Network category up front (Network is a
mutating category, so without the grant every research step would be
denied with "Network is not allowed"); in Supervised mode a research
step asks for approval first.

## Run reports

Every run writes `<data_dir>/workflows/runs/<run_id>.json` with the
per-step outcome (success / skipped / failed, output, evidence
count) and the checkpoint id, and is recorded in the event journal
and in memory (`record_workflow`). The dashboard's Monitor panel
counts per-tool usage from these reports — that is the only per-tool
usage source today; runtime-level per-tool counters are not
persisted by the runtime yet (see the `dream-monitor` module docs).

## Visual editor

The dashboard's Workflows tab lists workflows (Run / Validate) and
has an editor: add steps (id, kind, target, dependencies), reorder
with ↑/↓, remove, then Save (writes `workflows/<name>.json` in the
workspace via `POST /v1/workflows/save`) or Save & Run. The editor
sends tool steps with empty `args: {}` — edit the JSON file by hand
for steps that need arguments.

## API

- `GET /v1/workflows` — list (project + examples)
- `POST /v1/workflows/run {"path": "..."}` — run; path resolved
  against the workspace, `workflows/`, then `workflows/examples/`
- `POST /v1/workflows/validate {"path": "..."}` — `{valid, problems}`
- `POST /v1/workflows/save {"workflow": {...}}` — validates, then
  writes `workflows/<name>.json` in the workspace
