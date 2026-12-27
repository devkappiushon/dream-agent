# Contributing to Dream Agent

Thank you for helping build an autonomous AI operating system. This
project is open source (MIT), built in phases (all 8 complete in
1.0.0; current release 1.0.1), and maintained by a single maintainer
(Polash — see [GOVERNANCE.md](GOVERNANCE.md)). Please read
`docs/ROADMAP.md` before starting work so your contribution lands in
the right place.

By participating you agree to the
[Code of Conduct](CODE_OF_CONDUCT.md). Security problems go through
[SECURITY.md](SECURITY.md) (private reporting), never a public issue.

## New here? Start with a good first issue

Look for issues labelled
[`good first issue`](https://github.com/problemsolver-web/dream-agent/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22)
— each one states its scope and acceptance criteria. Issues labelled
`help wanted` are larger (browser/CDP work, sandbox backends,
security hardening) and may need discussion first. Comment on the
issue before starting so work is not duplicated; if nobody has
replied within a week, a polite ping is fine. No permission is
needed to open an issue or a pull request.

Good first contributions that are always welcome: documentation
fixes (especially stale version/test-count claims), tests for
untested paths, new example Lua skills following
`skills/TEMPLATE.lua` / `skills/CONTRIBUTING-SKILL.md`, and small
CLI ergonomics fixes.

## Development setup

Requirements: a Rust toolchain (stable). Linux is the tested
platform; Windows/macOS are untested — reports from those platforms
are valuable, claims about them must be measured.

```bash
git clone https://github.com/problemsolver-web/dream-agent.git
cd dream-agent

# Build and run without installing (Demo provider needs no API key):
cargo run -p dream-cli -- doctor
cargo run -p dream-cli -- run "Create a file with a hello message" --mode autonomous

# Or install from source:
./scripts/install.sh
dream doctor
```

Real models are bring-your-own-key: keys come from environment
variables only (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`,
`GOOGLE_API_KEY`, …) or a local Ollama. Never put a key in code,
tests, fixtures, or an issue. See
[docs/GETTING-STARTED.md](docs/GETTING-STARTED.md).

## Tests and checks

Run these before opening a pull request; CI runs the same checks
(`.github/workflows/ci.yml`: fmt, clippy with `-D warnings`, tests;
a separate report-only `cargo audit` job):

```bash
cargo test --workspace                     # all tests must pass
cargo fmt --all -- --check                 # formatting must be clean
cargo clippy --workspace --all-targets -- -D warnings
cargo audit                                # report-only in CI; fix what you can
```

- Add or update tests for the behaviour you change. A feature is
  done when it is tested and verified, not when the code compiles.
- Check your install the way a user would:
  `cargo run -p dream-cli -- doctor` and
  `cargo run -p dream-cli -- benchmark --list`.
- Say in the PR what you actually ran, on which OS. "Not tested on
  Windows/macOS" is an acceptable, honest answer.

## Pull request process

1. Fork the repo and branch from `main`.
2. Keep the change focused; one subsystem per PR where possible.
3. For design-level changes (new subsystems, new permissions,
   changes to the safety model, sandbox, or API auth), open an issue
   first, describe the change and its security implications, and
   wait for the maintainer's direction before writing code — see
   GOVERNANCE.md.
4. Update the crate README and the relevant doc in `docs/` if you
   change a subsystem's contract, and add a CHANGELOG.md entry under
   `[Unreleased]`.
5. Fill in the PR template, including the security checklist. The
   maintainer reviews and merges; silence is not approval.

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
6. **Contributions are MIT licensed**, like the project (see
   LICENSE). Contributors keep ownership of their work.

## Reporting bugs

Use the bug-report issue template: Dream Agent version
(`dream --version`), OS, Rust version, the exact command, and logs
with any API keys removed.

## Merge gate

`main` is protected by the `protect-main` ruleset: no deletion, no
force-push, and pull requests must pass the required status checks
(`test`, `audit`, `CodeQL`) with code-owner review for workflows,
security policy and trust-boundary paths (see `.github/CODEOWNERS`).
Every PR — Dependabot included — gets a line-by-line review, secret
scan, dependency/lockfile audit and hidden-behaviour check before
merge (checklist in the PR template). The repository owner has a
ruleset bypass so solo maintainer work is never blocked; the bypass
is for the owner only and is not a substitute for the checks above.
