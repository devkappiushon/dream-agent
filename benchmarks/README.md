# Benchmarks — Dream Agent evaluation suite (Phase 8 in full)

No benchmark results are published yet. This directory holds the
**task definitions** the public benchmark suite will run; results will
only be claimed after they are actually run, with models, hardware,
task difficulty and attempt counts recorded.

Planned benchmark categories (from the spec):

- Coding task completion
- Repository-level bug fixing
- Multi-step research accuracy
- Browser task completion
- Computer-use reliability
- Multi-agent coordination
- Memory retrieval accuracy
- Recovery from failures
- Security and permission enforcement
- Cost per successfully completed task
- End-to-end task completion time

Reference systems to learn from (not to copy claims from):

| Reference | What to learn |
|---|---|
| Claude Code | Coding workflows and long-running tasks |
| OpenAI Codex | Autonomous coding and execution |
| OpenHands | Open-source agent architecture |
| OpenCode | Provider flexibility and extensibility |
| Manus | General-purpose task execution |
| OpenClaw | Personal assistant and integration ecosystem |

Rule: a cheaper agent that reliably finishes a task beats a more
expensive agent that fails halfway. Cost is always reported *per
successfully completed task*, never per token alone.
