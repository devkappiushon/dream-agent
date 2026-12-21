# Governance — Dream Agent

How decisions are made, who maintains what, and what happens
when the maintainer disagrees with a contributor. Written down
so nobody has to guess.

## Current state (honest)

Dream Agent is maintained by a **single maintainer: Polash**.
There is no company, no foundation, and no steering committee
behind it. This document describes how it works today, not an
organisation that does not exist yet.

## What the maintainer does

- Reviews and merges pull requests.
- Makes the final call on architecture, scope, and releases.
- Owns the release checklist (`docs/RELEASE-CHECKLIST-1.0.md`)
  and the decision to cut a release.
- Triages security reports (see `SECURITY.md`) and decides
  disclosure timing.

## What contributors do

- Anyone may open an issue or a pull request. No permission is
  needed to start.
- A PR that follows `CONTRIBUTING.md`, passes CI, and stays
  inside the project's honesty rules (no claims without
  evidence, no secrets, no tool bypassing the permission engine)
  is reviewed on its merits.
- Contributors keep ownership of their work; the project is MIT
  licensed, so contributions are MIT licensed too.

## How decisions are made

1. **Small decisions** (bug fixes, doc fixes, test additions):
   a PR and a maintainer review. Silence for two weeks is not
   approval — the maintainer must say yes.
2. **Design decisions** (new subsystems, new permissions, changes
   to the safety model): open an issue first, describe the
   change and its security implications, and wait for the
   maintainer's direction before writing code. A PR that changes
   the permission engine, the sandbox, or the API auth without
   prior discussion will be asked to start over as an issue.
3. **Disagreements**: the maintainer decides. If you disagree,
   say so in the issue — a good objection changes the decision
   more often than a long argument does — but the maintainer's
   call stands, and the project can be forked under the MIT
   license if it does not.
4. **Releases**: the maintainer, and only the maintainer, cuts
   a release. The checklist in `docs/RELEASE-CHECKLIST-1.0.md`
   is the gate, not a single person's memory.

## Adding maintainers

When the project grows past what one person can review, the
maintainer may invite regular, trusted contributors to become
maintainers. That has not happened yet. There is no election,
no vote, and no application process today; if that changes,
this document changes first.

## Code of conduct

See `CODE_OF_CONDUCT.md`. The short version: be kind, be honest
about limitations, assume good faith.
