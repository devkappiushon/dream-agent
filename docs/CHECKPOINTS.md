# Checkpoints — Dream Agent (Phase 2)

> **Status: implemented in v0.2.0.** The agent must never silently
> destroy a working project. Every meaningful change is recoverable.

## What a checkpoint contains

- **File snapshots**: every file under the workspace root (except
  `.git/`, `target/`, `node_modules/`, `.dream-agent/`) with its
  content and a checksum. Checksums are FNV-1a — they detect
  accidental change, they are not cryptographic.
- **Git state**: the current HEAD commit hash, recorded for
  reference (restore does not rewrite git history).
- **Session state**: the session id that created it, plus a label
  and timestamp.

Checkpoints live under `<data-dir>/checkpoints/`.

## When checkpoints are created

- Automatically at the **start of every run** (`dream run`).
- Automatically before destructive operations: `fs_delete` and
  `git_commit`.
- Manually with `dream checkpoint create`.

## Automatic rollback

In **Autonomous** mode, if a run fails, the runtime rolls the
workspace back to the run-start checkpoint automatically and
records `recovery: "rolled-back"` in the evaluation record.
Observe and Supervised modes do not auto-roll back (the user
decides).

`fs_delete` never deletes silently: it checkpoints first, moves
the file to trash, and `fs_restore` brings it back. `git_commit`
rolls back on failure.

## Commands

```bash
dream checkpoint list                 # id | label | files | git HEAD | created
dream checkpoint create --label before-refactor
dream checkpoint restore <id>
dream checkpoint rollback             # restore the latest checkpoint
```

Restore is verified: a checkpoint whose snapshot checksum does
not match its stored checksum is **detected and not restored**.

## Limits

- Checkpoints snapshot file content, not running processes, not
  open network connections, not the state of external services.
- Restore does not undo a `git push` or a published PR — publishing
  is a hard boundary and always requires explicit approval.
- Large workspaces (many files / large binaries) are snapshotted
  in full; there is no incremental checkpointing yet.
