# Contributing a skill

Skills are Lua scripts that run inside Dream Agent's sandbox
(see `docs/SKILLS.md`). This is the short version for
contributors; the doc is the contract.

## Start from the template

```bash
cp skills/TEMPLATE.lua skills/my_skill.lua
# edit it, then:
dream skill test skills/my_skill.lua   # runs it in a scratch workspace
dream skill run skills/my_skill.lua    # runs it in the current workspace
```

## The contract

1. **Header first.** Every skill starts with `-- @skill <name>`,
   `-- @description <one sentence>`, and one `-- @capability <name>`
   line per capability it needs. The loader rejects anything else.
2. **Only three capabilities exist**: `list_files`, `read_file`
   (256 KiB cap), `calculator`. Requesting another one fails
   validation and the skill does not install.
3. **No dangerous globals.** `io`, `os`, `require`, `dofile`,
   `load`, `package`, `debug` are removed before your code runs.
   A skill that references one gets a runtime error, not access.
4. **Return a table with boolean `success`.** Anything else is a
   validation failure. Include the numbers the user asked for.
5. **Limits are real.** 32 MiB memory, 2,000,000-instruction
   budget. A skill that exceeds them is aborted.
6. **No secrets.** A skill must never read, print, or send an API
   key, a token, or a password. There is no capability that gives
   it one.

## What makes a good skill

- It does one thing, and its name says what.
- It works on any workspace (no hard-coded paths, no assumption
  about what files exist — an empty workspace must not crash it;
  `workspace_stats.lua` divides by the file count, so test with
  zero files too).
- Its description says what the user gets, not how it works.

## Submitting

- Put the file in `skills/` and add it to the list in
  `docs/SKILLS.md` if it is bundled.
- Run `cargo test --workspace` — the skill tests must pass.
- Open a PR with the template in
  `.github/pull_request_template.md`. A maintainer reviews the
  capability list first: a skill that asks for more than it needs
  will be asked to narrow it.
