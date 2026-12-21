# Tests

Workspace tests live with their crates (`cargo test --workspace`).

- Unit tests: inside each crate's `src/lib.rs` (`#[cfg(test)]`).
- CLI integration tests: `apps/cli/tests/cli_smoke.rs` — runs the
  real `dream` binary (Demo provider, no key or network needed).

Current count (Phase 1): **92 tests, all passing** — see the
CHANGELOG for the exact number at each release. If the count drops,
that is a regression, not a rounding error.
