# Container runtime (OS-level sandboxing)

Implemented in Phase 2 (`dream-sandbox`). Backends, strongest
first: Docker (full container, only when a working daemon exists),
Bubblewrap (user + network namespaces, verified live in this VM),
user-namespace `unshare`, restricted process (policy only, last
resort). The backend is detected at runtime and never faked; every
execution result records the backend and its isolation
guarantees. See `docs/SANDBOX.md`.
