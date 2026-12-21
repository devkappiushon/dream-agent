# Multi-agent orchestration — System 5 (Phase 3)

One agent doing everything is a bottleneck. Phase 3 adds a
coordinator (`core/orchestrator`, crate `dream-orchestrator`, v2)
that builds a team for a goal, runs independent work in parallel,
and makes the Reviewer — not the loudest agent — decide
disagreements.

## The team

Specialised roles, created dynamically per goal:

Planner, Researcher, Coder, Reviewer, Tester, Security,
Documentation. Each agent has:

- **Independent memory** — its own notes, so one agent's context
  does not pollute another's.
- **Shared project context** — the goal, the plan, and the
  project state, visible to all.
- **A performance score** — computed from real outcomes recorded
  in the Evaluation Lab (success rate of its past work), not from
  self-report. `best_idle` picks the highest-scoring idle agent
  for a task.

## How a run works

```sh
dream team run "<goal>"
```

1. The Planner decomposes the goal into steps with dependencies.
2. Steps are grouped into **parallel groups** (topological
   levels): steps in the same level are independent and run
   together; a level only starts when the previous level finished.
3. Each step is delegated to a role; the CLI shows which agent did
   what, and the outcome (including evidence) per agent.
4. The Reviewer independently verifies deliverables against the
   goal. Verification is evidence-based (tests passing, files
   present, builds succeeding) — never the Coder's word for it.

## Agent-to-agent communication

Agents communicate through the **event journal** (append-only,
already the system of record in Phases 1–2), not through private
channels. Messages are events: delegation, results, questions,
disagreements. Anything an agent claimed can be audited later from
the journal. Agents must not blindly trust one another: a claim
from one agent is input to another agent's verification, not
proof.

## Disagreement resolution

When agents disagree, the Reviewer decides **on evidence**: the
side whose claim is backed by verifiable evidence (a passing test,
a fetched source, a successful build) wins. If neither side has
evidence, the disagreement escalates to a human
(`EscalateToHuman`) — the system does not flip a coin on something
it cannot verify.

## Failure handling

- **Automatic reassignment**: when an agent fails a step, the
  coordinator reassigns it (to the next-best idle agent for that
  role, or re-plans the step) instead of failing the whole run.
- **Human intervention points**: the coordinator declares, up
  front, the points in a plan where a human must approve or decide
  (publishing, spending, deleting, changing security settings —
  the same hard boundaries as the permission engine). The run
  pauses there instead of proceeding on an assumption.
- **Parallel reasoning** (model routing v2): for hard problems the
  team explores 2–3 approaches and picks the best by verification
  score. With the Demo provider this is deterministic; with real
  providers it uses the configured models.

## Model routing v2 — the intelligent marketplace

The router no longer just maps task type → model. It compares
providers on **recorded** Evaluation Lab history:

```sh
dream router benchmark
```

Reports, per provider, success rate, average cost, average
latency, context size, and fallback rate — **only from real runs**.
With no recorded history it prints "no data yet" and ranks
nothing. No benchmark number is ever invented, and no model
performance claim is made without measured runs behind it.

Uncertainty is a first-class signal: reasoning steps carry a
confidence level, low-confidence steps are flagged, and the
coordinator responds by asking for clarification or by ordering
research — not by pressing on with a guess.

## Self-improvement through evaluations — Agent Intelligence Lab

```sh
dream lab propose          # analyse Lab history, propose improvements
dream lab list             # show proposals and their status
dream lab apply <id>       # apply one (config-level only)
dream lab rollback <id>    # revert it
```

Proposals are **evidence-based rules**, for example:

- a provider failed 3+ runs with <50% success → route that task
  type away from it;
- a provider timed out 2+ times → raise its timeout to 120s;
- average cost per task above $0.05 → use a cheaper model for
  simple tasks.

Hard limits, by design:

- Proposals are **shown to the user for approval**. Nothing is
  applied silently.
- `apply` changes **configuration only** (router overrides,
  timeouts, retry policy). It never rewrites core code and never
  alters safety policies.
- Every applied change is **versioned and reversible**
  (`rollback` restores the previous value; proposals are stored in
  `data_dir/lab/proposals.json`).

## What is NOT here yet

- No distributed agents across machines (Phase 7).
- No visual workflow / team dashboard (Phase 6) — the CLI is the
  Phase 3 interface.
- Agent performance scores come only from runs recorded in this
  installation's Lab history; there is no cross-installation
  reputation.
- The Demo provider's "parallel approaches" are deterministic
  stand-ins; real parallel reasoning needs configured providers.
