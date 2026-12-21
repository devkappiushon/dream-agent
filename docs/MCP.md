# MCP — Dream Agent (Phase 5)

> **Status: implemented in v0.5.0.** Full client + server on the
> 2026 MCP spec: stdio and SSE transports, tools, prompts and
> resources. Phase 2 shipped stdio + tools only; Phase 5 adds the
> rest.

## What the 2026 spec support covers

| Capability | Status |
| --- | --- |
| Protocol version `2026-03-19` | Yes — sent by the client, answered by the server |
| `initialize`, `ping` | Yes |
| `tools/list`, `tools/call` | Yes — full registry on the server |
| `prompts/list`, `prompts/get` | Yes — built-in prompts `plan-goal`, `review-changes` |
| `resources/list`, `resources/read` | Yes — built-in resources `dream://status`, `dream://tools` |
| Transports: stdio | Yes (client + server) |
| Transports: SSE | Yes (client + server, via the Axum API at `/mcp/sse`) |
| Sampling, elicitation, roots, progress, tasks | **No** — not implemented |

## Server — `dream mcp serve`

Serves Dream Agent tools over stdio as JSON-RPC 2.0
(`initialize`, `tools/list`, `tools/call`, `prompts/*`,
`resources/*`; `notifications/*` ignored, unknown methods are
errors).

The server is wired to the **full tool registry, with permission
checks** (`McpServer::with_registry`). What it lists and runs
depends on the CLI's mode:

- **Observe** (default for `dream mcp serve` when `--mode observe`
  is given): only the 10 read-only tools are listed and runnable —
  `fs_read`, `fs_list`, `fs_search`, `fs_compare`, `git_status`,
  `git_log`, `git_diff`, `git_branch`, `git_conflicts`,
  `calculator`. A mutating call is refused with a clear error.
  (The Git category is coarse — `git_status` is a read but
  `git_push` is a write — so the server adds a name-level guard
  for `git_commit` / `git_push` / `git_pull` / `git_pr`.)
- **Supervised**: the full registry is listed, but mutating tools
  need approval, which an MCP client cannot give — the call fails
  with a `needs approval` error.
- **Autonomous**: the policy's grants apply; the server runs what
  the mode allows.

```bash
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2026-03-19","capabilities":{},"clientInfo":{"name":"x","version":"0"}}}' | dream mcp serve
```

## Server over SSE — the HTTP API

`dream serve` exposes the same server at `/mcp/sse` (Observe mode
only — see `docs/API.md`): the client GETs the stream, receives an
`endpoint` event, POSTs JSON-RPC to `/mcp/messages?session_id=...`
(202 Accepted), and reads responses as `message` events.

```bash
dream mcp sse http://127.0.0.1:8080/mcp/sse
```

## Client — stdio and SSE

Connects to any external MCP server over stdio (spawns the
command) or SSE (connects to the URL). Garbage lines and server
notifications are skipped; a 30 s timeout applies to each request;
a dead server is an error, not a hang.

```bash
dream mcp list python3 my-server.py
dream mcp call greet --args '{"name": "Polash"}' python3 my-server.py
dream mcp prompts python3 my-server.py
dream mcp resources python3 my-server.py
dream mcp sse http://127.0.0.1:8080/mcp/sse
```

No shell is involved in spawning the server command. The SSE
client only supports `http://` URLs (in practice SSE servers are
local); remote servers should use stdio.

## Protocol notes

- `protocolVersion` sent: `2026-03-19`; server info
  `dream-agent` 0.5.0.
- Unknown methods return JSON-RPC `-32601`; bad tool arguments
  return `-32602`; tool failures are returned as `isError: true`
  content, not as transport errors.
- The client does not yet support sampling, elicitation, roots,
  progress notifications, or task support.
