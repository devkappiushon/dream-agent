# Terminal tools

Implemented in Phase 1 in `dream-tools`: `terminal` (allowlisted
commands, no shell, timeout) and git read-only tools. Blocklist
includes rm, sudo, curl, ssh and other destructive/privilege-
escalating commands. Phase 2 adds working-directory confinement,
a JSONL command history, and `sandbox_exec` — the same command
run inside the OS sandbox (Docker / Bubblewrap / user-namespace /
restricted process, detected at runtime). Untrusted code never
runs on the host directly.
