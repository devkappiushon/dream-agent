## What does this change?

## Which phase / system?

## How was it tested?

- [ ] `cargo test --workspace` passes
- [ ] `cargo fmt --all` is clean
- [ ] `cargo clippy --workspace --all-targets` is clean

## Security checklist

- [ ] No new tool bypasses the permission engine
- [ ] No API keys or secrets in code or tests
- [ ] New capabilities are documented in `docs/` and in the CHANGELOG

## Hostile-PR gate (maintainer completes before merge — Dependabot included)

- [ ] Line-by-line diff review done; scope matches the linked issue, nothing extra
- [ ] Secret scan clean (no keys/tokens/credentials in diff or new files)
- [ ] Dependency/lockfile audit: every new/changed dep justified; no install scripts, binary blobs, or typosquats
- [ ] Hidden-behaviour check: no obfuscated code, unexpected network calls, env/file access, or CI/workflow changes beyond scope
- [ ] Bug/regression check: full test suite + CI (`test`, `audit`) + CodeQL green on the exact head SHA
- [ ] Trust boundaries unchanged or explicitly reviewed (permissions, sandbox, API/MCP auth, Observe mode)
- [ ] If any box cannot be checked: PR held and reported, not merged
