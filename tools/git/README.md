# Git tools

Implemented in Phase 1 in `dream-tools`: `git_status`, `git_log`,
`git_diff` — read-only, executed directly (no shell). Phase 2 adds
`git_branch`, `git_commit` (checkpoint first, auto-rollback on
failure), `git_push`/`git_pull` (explicit approval required —
publishing is a hard boundary), `git_pr` via `gh` (fails clearly
when `gh` is not installed), and `git_conflicts` (reports merge
conflicts, never auto-resolves).
