# Contributing to Dream Agent

Thank you for helping build an autonomous AI operating system. This
project is open source (MIT) and built in phases — please read
`docs/ROADMAP.md` before starting work so your contribution lands in
the right phase.

## Ground rules

1. **Every subsystem has a documented contract.** If you change a
   crate, update its README (in its directory) and the relevant doc
   in `docs/`.
2. **No tool bypasses the permission engine.** All tool execution
   goes through `ToolRegistry::execute`. A PR that adds a tool
   without a permission category will not be merged.
3. **No secrets in code, tests or fixtures.** API keys come from
   environment variables only.
4. **No claims without evidence.** Do not claim a benchmark, a
   security property, or a platform ("works on Windows") that has
   not been measured or tested. Honest limitations belong in the
   CHANGELOG and the relevant doc.
5. **Proof-of-completion applies to us too.** A feature is done when
   it is tested and verified, not when the code compiles.

## Development

```bash
# Install Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source ~/.cargo/env

cargo test --workspace          # all tests must pass
cargo fmt --all                 # formatting must be clean
cargo clippy --workspace --all-targets   # clippy must be clean
cargo audit                     # no vulnerabilities (cargo-audit 0.23.0+)

# Check your install the way a user would:
cargo run -p dream-cli -- doctor
cargo run -p dream-cli -- benchmark --list
```

## Pull requests

- Keep the change focused; one subsystem per PR where possible.
- Update `CHANGELOG.md` under `[Unreleased]`.
- Add or update tests for the behaviour you change.
- Fill in the PR template, including the security checklist.

## Code of conduct

Be kind, be honest about limitations, and assume good faith. The
goal is the best personal AI agent in history — built in the open,
one verified phase at a time.
