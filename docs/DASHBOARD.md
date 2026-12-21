# Web dashboard — Dream Agent (Phase 6)

Served by the Axum API at `GET /` (`protocols/api/dashboard.html`,
embedded into the `dream-api` binary). No build step, no framework:
vanilla JS + `fetch` against the real API.

```bash
dream serve            # dashboard at http://127.0.0.1:8080/
dream serve --open     # also try to open it in the browser
dream dashboard        # same as serve --open
```

## Views

| Tab | What it shows | Source |
| --- | --- | --- |
| Home | Health, version, mode, tools count, sessions, steps executed/failed, evaluated runs, cost total, recent event kinds | `/health`, `/v1/status`, `/v1/tools`, `/v1/monitor` |
| Run a goal | Goal form; Plan only or Run (synchronous — returns when the run finishes); full JSON report with evidence | `POST /v1/plan`, `POST /v1/run` |
| Sessions | Past sessions (id, goal, mode, status, created) | `GET /v1/sessions` |
| Memory explorer | TF-IDF or vector search (mode labelled on every result), knowledge-graph SVG (nodes = facts/decisions, edges = relations), decision history with reasons | `/v1/memory/search`, `/v1/memory/vector`, `/v1/memory/graph` |
| Tools | Full tool registry with categories; MCP status (SSE endpoint, protocol 2026-03-19) | `/v1/tools` |
| Skills | Installed skills with Run / Test buttons | `/v1/skills`, `POST /v1/skills/run|test` |
| Workflows | Workflow list (run/validate), visual editor (add/remove/reorder steps, dependencies, save as JSON, save & run) | `/v1/workflows*` |
| Monitor | Sessions by status, last run, steps, evaluations (success rate, cost, per-provider), tool usage | `/v1/monitor` |
| Workspace | Workspace root, `dream-agent.yaml` if present, top-level files, recent sessions | `/v1/workspace` |

## Honesty rules the dashboard follows

- **No fake data.** Every number comes from the API. A failed call
  shows its error message in the panel.
- **Polling, not streaming.** Home, Sessions and Monitor refresh
  every 10 seconds. The header says so. There is no WebSocket.
- **"No data yet" is a state, not a zero.** Empty evaluation
  history shows "No evaluation history yet", not 0% success.
- **Token auth.** When `DREAM_API_TOKEN` is set, the dashboard page
  itself still loads, but every data call needs the token: paste it
  into the box in the header (kept in the browser's local storage
  only, never sent anywhere else).
- The dashboard binds to localhost only by default (`dream serve`
  binds `127.0.0.1:8080`). Do not expose it publicly without a token.
