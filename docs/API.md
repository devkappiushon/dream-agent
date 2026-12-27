# HTTP API — Dream Agent (Phase 7)

> **Status: implemented in v0.5.0, extended in v0.6.0 and v0.7.0.** The full
> Axum API replaces the Phase 1 hand-rolled server (`/health` +
> `/v1/status` only). The route table below is the contract; the
> Phase 6 dashboard builds on it.

## Running it

```bash
# Localhost only, Demo provider (no API key), supervised mode
dream serve
dream serve --addr 127.0.0.1:8080
dream serve --open          # also try to open the dashboard in the browser
dream dashboard             # same as serve --open

# With token auth (recommended before exposing the port anywhere)
DREAM_API_TOKEN=secret dream serve

# Expose on the network: binds 0.0.0.0:8080. REFUSED without
# DREAM_API_TOKEN (fails closed) unless --i-understand-the-risk.
dream serve --expose
```

When `DREAM_API_TOKEN` is set, every `/v1/*` and `/mcp/*` route
requires `Authorization: Bearer <token>`; `/health` stays open so a
load balancer can check liveness. Without a token the API is
unauthenticated — it binds to localhost only, and the server says so
on startup. Any non-loopback bind (via `--expose` or `--addr`) is
refused without a token unless `--i-understand-the-risk` is passed
explicitly; an empty `DREAM_API_TOKEN` fails closed (refuses every
request). There is no permissive CORS: only the public `/health`
route allows cross-origin reads.

## Routes

| Method + path | What it does |
| --- | --- |
| `GET /` | The web dashboard (static HTML, no build step). No auth — data calls behind it still honour the token. |
| `GET /health` | `{"status": "ok", "version": "1.0.0"}`. No auth. |
| `GET /v1/status` | Version, mode, session count. |
| `POST /v1/plan` | `{"goal": "..."}` → the plan (no execution). |
| `POST /v1/run` | `{"goal": "..."}` → the run report, evidence included. |
| `GET /v1/sessions?limit=N` | Past sessions (default 20). |
| `GET /v1/memory/search?q=...&limit=N` | TF-IDF ranked memory search. |
| `GET /v1/memory/vector?q=...&limit=N` | Vector memory search; the response reports `mode` (`tfidf` or `ollama`). |
| `GET /v1/tools` | The tool registry (`count` + name/description/category). |
| `GET /v1/skills` | Installed skills (the local registry). |
| `POST /v1/skills/run` | `{"name": "..."}` → the skill's result, run in the workspace. |
| `POST /v1/skills/test` | `{"name": "..."}` → the skill's test result. |
| `GET /v1/monitor` | Agent monitoring summary (sessions, steps, evaluations, tool usage) — real numbers only. |
| `GET /v1/workspace` | Workspace root, top-level files (max 100), `dream-agent.yaml` if present. |
| `GET /v1/memory/graph` | Knowledge-graph edges, facts, recent decisions (with reasons). |
| `GET /v1/workflows` | Workflow files (project `workflows/` + bundled examples). |
| `POST /v1/workflows/run` | `{"path": "..."}` → the workflow run report. |
| `POST /v1/workflows/validate` | `{"path": "..."}` → `{valid, problems}`. |
| `POST /v1/workflows/save` | `{"workflow": {...}}` → validates, writes `workflows/<name>.json`. |
| `POST /v1/voice/transcribe` | `{"audio_b64": "...", "format": "wav"}` → `{"text", "engine"}`. 503 with the honest check report when no transcription engine is installed — never an invented transcript. |
| `GET /v1/schedules` | Schedules with cron, target, next/last run, run count. |
| `POST /v1/schedules` | `{"name", "cron", "kind": "workflow"\|"goal", "target"}` → the created schedule. |
| `POST /v1/schedules/run-now` | `{"name": "..."}` → `{"name", "status"}`. |
| `GET /v1/remotes` | Registered remotes (name + URL + `token_set` only — tokens are never returned). |
| `POST /v1/remotes` | `{"name", "url", "token"?}` → registers a remote Dream Agent server. |
| `POST /v1/remote/run` | `{"name": "...", "goal": "..."}` → `{"origin": "remote", "remote", "report"}`. |
| `GET /mcp/sse` | MCP over Server-Sent Events (see below). |
| `POST /mcp/messages?session_id=...` | MCP JSON-RPC requests for the SSE session. |

## Runs over the API

- The API builds one runtime on first use (Demo provider, the same
  defaults as the CLI: workspace allowed, read-only inspection
  commands allowed, Autonomous pre-grants its categories).
- Interactive approvals are **denied** over the API — there is no
  user at a terminal to ask. In Autonomous mode the policy
  pre-grants the run's categories, matching the CLI; in Supervised
  mode, steps that need approval fail with a clear error instead of
  hanging.
- Set a real provider API key in the environment before starting
  the server to use a real model (same variables as the CLI:
  `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, …).

## MCP over SSE

The API serves MCP (2026 spec, protocol `2026-03-19`) over SSE:

1. `GET /mcp/sse` opens a chunked `text/event-stream`. The first
   event is `endpoint` with the messages URL for this session:
   `event: endpoint` / `data: /mcp/messages?session_id=sess_...`.
2. `POST /mcp/messages?session_id=...` sends one JSON-RPC request
   and returns `202 Accepted`. The response arrives on the SSE
   stream as `event: message` / `data: {jsonrpc response}`.
3. The MCP server behind it is the full tool registry in **Observe
   mode**: only the 9 read-only tools are listed and runnable
   (`fs_read`, `fs_list`, `fs_search`, `fs_compare`, `git_status`,
   `git_log`, `git_diff`, `git_branch`, `git_conflicts`,
   `calculator`). A mutating call is refused with a clear error.

Use the CLI as an SSE client:

```bash
dream mcp sse http://127.0.0.1:8080/mcp/sse
# Connected to ... (server: dream-agent)
# fs_read
# fs_list
# ...
```

## Examples

```bash
curl http://127.0.0.1:8080/health
curl http://127.0.0.1:8080/v1/tools
curl -X POST http://127.0.0.1:8080/v1/plan \
  -H 'Content-Type: application/json' \
  -d '{"goal": "write a readme"}'
curl "http://127.0.0.1:8080/v1/memory/vector?q=sourdough"
curl -X POST http://127.0.0.1:8080/v1/skills/run \
  -H 'Content-Type: application/json' \
  -d '{"name": "project_inspector"}'
```

## Honest limits (Phase 7)

- Schedules run while the server is alive (30 s tick). Stop the server and nothing runs.
- `POST /v1/voice/transcribe` needs whisper.cpp or `OPENAI_API_KEY` on the server; otherwise 503.
- No WebSocket streaming of run progress: the dashboard polls every
  10 s instead, and says so. `/v1/run` returns when the run finishes.
- No multi-user support, no rate limiting, no TLS. Run it on
  localhost, or behind a reverse proxy with TLS and a token. `dream serve --expose` binds all interfaces — set `DREAM_API_TOKEN` first.
- The API's MCP server is Observe-only by design. For the full
  registry over MCP, use `dream mcp serve` (stdio) in the mode you
  want — see `docs/MCP.md`.
