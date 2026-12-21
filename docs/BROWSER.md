# Browser Automation (Phase 4)

Dream Agent controls a browser through two drivers, chosen at runtime and
never faked. The crate is `dream-browser` (`tools/browser/`).

## Drivers

| Driver | When | What it does |
|---|---|---|
| `http-dom` | Always available | Fetches the page over HTTP (shared `dream-http` layer, system-curl fallback included), parses the DOM (title, text, links, forms), fills form fields in the page model, submits forms over HTTP GET/POST, checks selector presence. No JavaScript runs. |
| `chromium` | A `chromium`, `chromium-browser`, or `google-chrome` binary is installed | `--headless=new --dump-dom` returns the *rendered* DOM (JavaScript executed), `--screenshot` writes a real PNG. |

`BrowserSession::open` prefers Chromium when available and falls back to
HTTP-DOM; the driver used is recorded on every tab and in every result, so
you can always tell which one ran.

### What is real

- `navigate` / `dream browser open <url>` — loads the page, records title, URL, driver.
- `click` / `browser_click` — **HTTP-DOM only**: follows a link or submits a form's submit button. On Chromium this is a **STUB**: it fails with "needs Chrome DevTools Protocol (CDP), not implemented in Phase 4".
- `type` / `browser_type` — **HTTP-DOM only**: sets a form field in the page model. STUB on Chromium (same CDP reason).
- `submit` — form submit over HTTP (GET/POST) in the page model.
- `shot` / `browser_shot` — real PNG via Chromium `--screenshot`; honest error without Chromium (the HTTP-DOM driver has no renderer).
- `test_url` / `browser test <url> --expect <selector>` — page loads, title present, each expected selector present. Exits non-zero on any failure. Live verified: `https://example.com` passes with `--expect p` and correctly FAILs with `--expect h1` (the live page has no `<h1>`).
- `login` / `browser login` — fills `username`/`password` fields (or the fields you name) from named environment variables and submits. Credentials are **never logged** and never written to the action history.
- Multi-tab sessions — `BrowserSession` holds tabs with a current tab; sessions persist to `<data-dir>/browser/session.json` (URLs + titles; HTML is not saved, pages are re-fetched on load) and every action is appended to `history.jsonl`.

### Selector model

A small tag scanner supports `tag`, `#id`, `.class`, `tag#id`, `tag.class`,
`[name="x"]`, and `tag[attr="x"]`. It is not a full CSS engine; it covers the
selectors the agent needs for presence checks and form work.

### Recovery

`browser_click` (and the other interactions) verify the expected state after
the action: if a click fails, the tool re-fetches the current tab with the
other driver and retries once. If that also fails, the tool returns an honest
error — it never reports success it did not observe.

### CLI

```sh
dream browser open <url>
dream browser click <selector>
dream browser type <selector> <text>
dream browser shot [--out <file>]
dream browser test <url> [--expect <selector> ...]
dream browser tabs
dream browser login <url> [--user-field <f>] [--pass-field <f>] \
    [--user-env <VAR>] [--pass-env <VAR>]
```

### Permissions

Browser actions are the `Browser` category in the Phase 1 permission engine.
Observe mode denies them (read-only mode); Supervised asks per action;
Autonomous allows them when granted. Purchases are never auto-made — there is
no purchase tool, and any checkout step needs explicit user confirmation.

### What is NOT here (honest list)

- No Playwright — it is not installed in this VM and is not a dependency.
- No CDP client — Chromium click/type are STUBs until one is written.
- No JavaScript execution in the HTTP-DOM driver.
- No download manager beyond saving fetched content; no file-upload automation.
