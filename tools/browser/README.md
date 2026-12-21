# Browser tools

Implemented in Phase 4 (`dream-browser`).

Two drivers, chosen at runtime and never faked:

- **HTTP-DOM** — always available. Fetches the page via the shared
  `dream-http` layer, parses the DOM (title, text, links, forms), fills
  form fields in the page model, submits forms over HTTP GET/POST, checks
  selector presence. No JavaScript runs.
- **Chromium** — when a `chromium`, `chromium-browser`, or `google-chrome`
  binary is installed. `--headless=new --dump-dom` for the rendered DOM,
  `--screenshot` for a real PNG.

`BrowserSession` is multi-tab with a current tab; sessions persist to
`<data-dir>/browser/session.json` (URLs + titles; pages re-fetched on load)
and every action is appended to `history.jsonl`. `login` fills fields from
named environment variables only — credentials are never logged.

Click/type on the Chromium driver are **STUBs**: they need Chrome DevTools
Protocol (CDP), not implemented in Phase 4; the error says so. No Playwright
(not installed in this VM). See `docs/BROWSER.md`.
