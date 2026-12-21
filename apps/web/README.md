# Web dashboard — Dream Agent (Phase 6)

The web dashboard is a single static HTML page served by the Axum
API at `GET /` (`protocols/api/dashboard.html`, embedded into the
`dream-api` binary with `include_str!`). No build step, no framework:
vanilla JS + `fetch` against the real API.

Start it:

```bash
dream serve                 # dashboard at http://127.0.0.1:8080/
dream serve --open          # also try to open it in the browser
dream dashboard             # same as serve --open
```

Views: Home (system status, recent activity), Run a goal, Sessions,
Memory explorer (search, vector search with mode label, knowledge
graph, decision history), Tools (+ MCP status), Skills (run/test),
Workflows (list, visual editor, run), Monitor, Workspace.

Live data is **polled every 10 s** (sessions, home, monitor) — there
is no WebSocket streaming. Every number comes from the real API; a
failed call shows its error in the panel instead of a stale number.
If `DREAM_API_TOKEN` is set, paste the token into the box in the
header (stored in the browser's local storage only).

See `docs/DASHBOARD.md` for the full view-by-view description.
