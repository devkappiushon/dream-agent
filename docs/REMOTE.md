# Remote execution & distributed agents — Dream Agent (Phase 7, System 18)

## There is no hosted Dream cloud

A "remote" is another Dream Agent server running the Phase 5
Axum API (`dream serve`) — on another machine, a VPS, or a second
instance on this machine. The client (`core/remote`,
`dream-remote`) is real code against that real API:

- `GET /health` — liveness check.
- `POST /v1/run {"goal": ...}` — run a goal remotely and return
  the remote run report (proof-of-completion evidence included).
  The server runs synchronously, so this is one request, not
  polling.

Remotes live in `<data_dir>/remotes.json`. The token is stored in
the same local file as the URL (same trust level as the rest of
the local data dir) and is never printed or logged. The API's
`GET /v1/remotes` lists names and URLs only — tokens are never
returned over the API.

## Commands

```
dream remote add office http://192.168.1.10:8080 [--token X]
dream remote list
dream remote check office
dream remote run office "Research Rust async programming"
dream remote remove office
```

## Exposing a server

```
dream serve --expose
```

Binds `0.0.0.0:8080` so other machines can reach it. Without
`DREAM_API_TOKEN` the server **refuses to start** (non-loopback
binds fail closed) unless `--i-understand-the-risk` is passed —
in which case the exposed API is unauthenticated and anyone on
the network can run goals on the machine. Set `DREAM_API_TOKEN`
before exposing. The default `dream serve` binds localhost only.

## Distributed teams

```
dream team run "Build a CLI tool" --remote office
```

The Researcher role is delegated to the remote server (via
`POST /v1/run` with a research goal) while the local agents do
the rest. The remote report is printed separately, labelled by
origin (`origin: remote`), stored in memory as a `remote` turn,
and never presented as local work. The protocol is plain HTTP +
the existing API — there is no new distributed runtime, no
shared memory between nodes, and no leader election. That is an
honest limit: this is delegation over HTTP, not a distributed
system.

## API

- `GET /v1/remotes`, `POST /v1/remotes` (add).
- `POST /v1/remote/run {"name": ..., "goal": ...}` — returns
  `{"origin": "remote", "remote": <name>, "report": <run report>}`.
