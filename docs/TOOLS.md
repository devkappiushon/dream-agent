# Tools — Dream Agent tool registry

Every tool is registered in `dream-tools` with a name, description
and permission category. `ToolRegistry::execute` is the single entry
point: it checks the permission engine **first**, and only then
dispatches. No tool can bypass the engine.

## Phase 1 tools (10)

| Tool | Category | What it does |
|---|---|---|
| `fs_read` | FilesystemRead | Read a file inside the workspace |
| `fs_write` | FilesystemWrite | Create or overwrite a file inside the workspace |
| `fs_list` | FilesystemRead | List files in a workspace folder |
| `fs_search` | FilesystemRead | Search file names and contents (max 50 hits, 2000 files) |
| `terminal` | Terminal | Run an allowlisted command, no shell, with timeout |
| `git_status` | Git | `git status --short` (read-only) |
| `git_log` | Git | `git log --oneline -20` (read-only) |
| `git_diff` | Git | `git diff --stat` (read-only) |
| `calculator` | FilesystemRead | Arithmetic via a real parser (no `eval`) |
| `web_fetch` | Network | Fetch a URL from an allowlisted domain (off by default) |

## Phase 2 tools (+18, 28 total)

| Tool | Category | What it does |
|---|---|---|
| `fs_append` | FilesystemWrite | Append text to a file |
| `fs_move` | FilesystemWrite | Move or rename a file |
| `fs_copy` | FilesystemWrite | Copy a file |
| `fs_delete` | FilesystemWrite | Checkpoint first, then move to trash — restorable via `fs_restore`, never silent |
| `fs_restore` | FilesystemWrite | Restore a trashed file |
| `fs_compare` | FilesystemRead | Compare two files, show the first differing lines |
| `fs_zip_extract` | FilesystemWrite | Extract a ZIP, path-traversal safe (entries listed and validated first) |
| `fs_backup` | FilesystemRead | Snapshot a file or directory to a backup location |
| `sandbox_exec` | Terminal | Run a command inside the OS sandbox (see `docs/SANDBOX.md`) |
| `git_branch` | Git | List, create or switch branches |
| `git_commit` | Git | Commit with a generated message; checkpoint first, auto-rollback on failure |
| `git_push` | Git | Push — **explicit approval required** (publishing is a hard boundary) |
| `git_pull` | Git | Pull — explicit approval required |
| `git_pr` | Git | Create a PR via `gh` when installed; fails clearly when it is not |
| `git_conflicts` | Git | List merge conflicts; reports them, never auto-resolves |
| `test_generate` | FilesystemWrite | Generate a test-file skeleton (Rust/Python/JS) for a function |
| `test_run` | Terminal | Detect cargo/npm/pytest and run the suite, sandboxed |
| `test_regression` | Terminal | Run the suite and compare pass/fail with a baseline |

List them any time: `dream tools`.

## Phase 3 tools (+1, 29 total)

| Tool | Category | What it does |
|---|---|---|
| `research_topic` | Network | Research a topic (DuckDuckGo + Wikipedia, GitHub at depth deep), write `research/<slug>.md` with verified vs assumption sections and citations |

## Phase 4 tools (+13, 42 total)

| Tool | Category | What it does |
|---|---|---|
| `browser_open` | Browser | Open a URL in a browser tab (Chromium when installed, else HTTP-DOM) |
| `browser_click` | Browser | Click a link or submit button (HTTP-DOM driver; STUB on Chromium — needs CDP) |
| `browser_type` | Browser | Type text into a form field (HTTP-DOM driver; STUB on Chromium — needs CDP) |
| `browser_shot` | Browser | Screenshot the current tab (needs Chromium installed) |
| `browser_test` | Browser | Test a website: page loads, title present, expected elements present |
| `browser_tabs` | Browser | List open browser tabs |
| `browser_login` | Browser | Log in: fill username/password fields from named env vars and submit (values never logged) |
| `computer_list_windows` | ComputerControl | List windows (wmctrl when a display exists; honest error when headless) |
| `computer_focus` | ComputerControl | Focus a window by id or title |
| `computer_launch` | ComputerControl | Launch an allowlisted app (sensitive apps always refused) |
| `computer_shot` | ComputerControl | Capture the screen and describe it (needs scrot/import; OCR needs tesseract) |
| `computer_clipboard` | ComputerControl | Read or write the clipboard (needs xclip/xsel) |
| `verify_page` | Browser | Verify a local HTML page renders: title, expected elements, screenshot when possible |

## Safety rules per tool

- **Filesystem:** all paths are confined to the workspace root.
  `..` escapes and absolute paths outside the root are rejected.
- **Terminal:** commands are split on whitespace and executed
  directly — there is no shell, so `;`, `|` and `$()` cannot inject
  extra commands. A blocklist refuses destructive or
  privilege-escalating commands (`rm`, `sudo`, `curl`, `wget`, `ssh`,
  `chmod`, …) even if the allowlist contains them. Each command has
  a timeout (default 30s).
- **Git:** read-only subcommands only in Phase 1. Phase 2 adds
  branch/commit/push/pull/PR/conflict detection; push, pull and PR
  creation require an explicit approval (publishing is a hard
  boundary), commits checkpoint first and roll back on failure, and
  conflicts are reported, never silently auto-resolved.
- **Web fetch:** the domain must be in the allowlist. The allowlist
  is empty by default, so web fetch is off until the user enables a
  domain. Responses are truncated to 5000 characters.
- **Browser:** credentials only from named env vars, never logged and never written to the action history. Sessions persist URLs/titles only; pages are re-fetched on load.
- **Computer control:** apps launch only from an allowlist; banking/health/messaging/password-manager apps are hard-refused before the allowlist is checked. **No raw mouse/keyboard injection exists in Phase 4 — deliberate safety limit.** See [COMPUTER.md](COMPUTER.md).
- **Calculator:** recursive-descent parser for `+ - * / ( )`.
  Division by zero and malformed input are errors, not crashes.

## Evidence

Every tool result carries evidence (`dream-tools::Evidence`):

- `FileExists` / `FileCreated` — a path
- `CommandExit` — command + exit code
- `HttpStatus` — URL + status code
- `TestPassed` — a named check
- `Screenshot` — path to a PNG (browser or screen capture)
- `BrowserState` — URL + page title after a browser action
- `WindowFocused` — title of the window that was focused
- `Reasoning` — a written model response (reasoning-only steps only)
- `Computed` — calculator expression + value

The Reviewer verifies evidence before any step counts as done.
See [ARCHITECTURE.md](ARCHITECTURE.md#proof-of-completion).

## Later phases

- **Phase 4:** browser tools and computer-control tools — done (42 tools
  total). No raw mouse/keyboard injection — deliberate safety limit.
  Screen recording not done (screenshot + action history only).
