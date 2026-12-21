# Release checklist — Dream Agent 1.0.0 (Phase 8: Public Release)

Every item is checked, or explicitly unchecked with a reason.
An unchecked item with a reason is not a failure — it is a
recorded limit. Nothing here is claimed that was not done.

## Tests

- [x] `cargo test --workspace` passes: 397 tests, 0 failures
      (366 in v0.7.0 + 31 new in Phase 8: 13 doctor, 15
      benchmarks, 2 tools security regressions, 1 API).
- [x] `cargo fmt --all -- --check` clean.
- [x] `cargo clippy --workspace --all-targets` 0 warnings
      (checked in the final verification run — see below).
- [x] New modules have tests: `dream-doctor` (13),
      `dream-benchmarks` (15), security fixes (2), API token
      comparison (1).
- [x] Live smoke test in this VM (2026-11-28, release binary):
      `dream doctor` healthy (7 pass, 1 warn, 0 fail, 6 info);
      benchmark suite 10/10, 13,647 ms, results in
      `benchmarks/results/2026-11-28.json`; `scripts/install.sh`
      with a scratch `PREFIX` (exit 0, installed binary runs);
      `dream run` with the Demo provider (Completed, 3 steps).
      (Full details in `docs/RELEASE-NOTES-1.0.md`.)

## Security

- [x] `cargo audit` run (cargo-audit 0.23.0, installed for the
      audit — see `docs/SECURITY-AUDIT-1.0.md`). 28
      vulnerabilities + 2 unmaintained warnings found in the
      dependency tree at audit time.
- [x] wasmtime 30.0.2 → 36.0.23: 27 advisories fixed by the
      upgrade (see the audit doc for the resolved version). The
      WASM runtime compiled unchanged against wasmtime 36.
- [x] libsqlite3-sys CVE-2026-119375 (medium) — fixed: rusqlite
      0.32.1 → 0.41.1 (libsqlite3-sys 0.30.1 → 0.39.1). Four small
      code changes for the rusqlite 0.41 API (`u64: FromSql`
      removed, `column_names()` now an iterator); full suite
      still passes.
- [ ] fxhash unmaintained warning — no fixed upgrade exists
      (transitive dependency). Documented as a residual risk in
      the audit.
- [x] paste unmaintained warning — gone after the upgrades (it
      was a transitive dependency of a removed version).
- [x] Permission engine + sandbox + MCP server + API auth
      reviewed (audit doc §2). Two real findings fixed:
      terminal-tool publish bypass, file-tool symlink escape.
      API token comparison made constant-time.
- [x] MCP Observe-mode git leak (Phase 5 fix) re-verified:
      still closed.
- [x] `SECURITY.md` rewritten with a vulnerability-reporting
      process (private report, no public issue for security).
- [ ] Release signing — NOT done. Reason: no signing key or
      release infrastructure exists yet (no remote, no CI
      runs on GitHub). Binaries in `release.yml` are unsigned;
      the workflow says so.

## Benchmarks

- [x] Public, reproducible suite: `dream benchmark`, 10 fixed
      tasks, Demo provider + local tools, results in
      `benchmarks/results/<date>.json`.
- [x] Numbers in `docs/BENCHMARKS.md` are the real numbers from
      this VM's run (not invented, not compared with any agent).
- [x] No claim of superiority over any named agent anywhere in
      the docs, README, or release notes.

## Documentation

- [x] `docs/README.md` index covering every doc.
- [x] `CONTRIBUTING.md` up to date; `CODE_OF_CONDUCT.md` added;
      `GOVERNANCE.md` added (single maintainer: Polash).
- [x] `SECURITY.md` vulnerability reporting process.
- [x] `docs/GETTING-STARTED.md`: zero to first `dream run`.
- [x] `README.md` rewritten, accurate to 1.0.0 (no feature
      claimed that does not exist; test count and version
      updated).
- [x] Stale docs fixed: `docs/API.md` version example
      (0.7.0 → 1.0.0), issue templates (version 1.0.0, phases
      complete), every doc checked against the real CLI help.
- [x] `docs/ROADMAP.md`: all 8 phases done, post-1.0 section.

## Installation packages

- [x] `scripts/install.sh`: builds from source with cargo,
      installs to `~/.local/bin`, verifies with `dream --version`
      and `dream doctor`. Tested in a scratch directory in this
      VM (see release notes).
- [x] `Dockerfile`: builds Dream Agent and runs `dream serve`.
- [ ] Dockerfile build verified — NOT done. Reason: no Docker
      in this VM. The Dockerfile is a file, not a tested image,
      and it says so. It has never been pushed to any registry.
- [x] `.github/workflows/ci.yml`: cargo test, fmt, clippy.
- [x] `.github/workflows/release.yml`: release binaries + zip.
- [ ] CI passing on GitHub — NOT done. Reason: no remote exists;
      the workflows have never run on GitHub. They are files,
      tested locally only where possible.
- [ ] Windows/macOS testing — NOT done. Linux only in 1.0.0.

## Community

- [x] Skill contribution template: `skills/TEMPLATE.lua` +
      `skills/CONTRIBUTING-SKILL.md`.
- [x] Plugin template: `plugins/TEMPLATE.md`.
- [x] Issue/PR templates: `.github/ISSUE_TEMPLATE/bug_report.md`,
      `feature_request.md`, `.github/pull_request_template.md`.
- [x] `GOVERNANCE.md`: decisions, single maintainer (Polash).

## Release artefacts

- [x] `CHANGELOG.md` 1.0.0 entry.
- [x] `docs/RELEASE-NOTES-1.0.md` summarising all 8 phases
      honestly, including standing limits.
- [x] Version bumped to 1.0.0 in the workspace `Cargo.toml`
      (and the CLI + API version strings).
- [x] Source zip `~/workspace/dream-agent-phase8.zip` created,
      excluding `target/` at every depth, verified with
      `unzip -l`, under 2 MB.
- [ ] Published GitHub release — NOT done. No remote exists;
      nothing has been published anywhere.
