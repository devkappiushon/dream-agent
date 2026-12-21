# Visual Computer Control (Phase 4)

Dream Agent operates the computer through a safe subset of controls. The
crate is `dream-computer` (`tools/computer/`).

## What is real

| Feature | Real path | If the tool is missing |
|---|---|---|
| Window list | `wmctrl -lx` | Honest error naming `wmctrl` |
| Window focus | `wmctrl -a <id\|title>` | Honest error |
| Application launch | Spawned directly (no shell) from an allowlist | Refused if not allowlisted |
| Clipboard read/write | `xclip` / `xsel` | Honest error |
| Screen capture | `scrot` / `import` (ImageMagick) | Honest error naming the tool |
| Screenshot understanding | PNG IHDR dimensions; OCR via `tesseract` when installed | "OCR unavailable" when tesseract is missing |

The display is detected honestly: `DisplayInfo::detect()` reports whether a
`DISPLAY` exists and which tools are installed. A stale X11 socket directory
alone does **not** count as a display — `DISPLAY` being unset means headless.

When no display exists, the crate provides a deterministic in-memory
`FakeDisplay` backend for tests and headless runs. It is always labelled
fake; it never pretends to be a real screen.

## The control banner

Whenever Dream controls an application, a banner is shown conceptually as
"**Dream is controlling X**" with Pause / Resume / Stop. The banner state is
persisted to `<data-dir>/computer/banner.json` so a later CLI invocation can
see it:

```sh
dream computer banner show    # what, if anything, is being controlled
dream computer banner pause   # pause control
dream computer banner resume  # resume control
```

## Allowlist and hard refusals

Application launching only allows a curated list by default:

```
firefox, chromium, chromium-browser, google-chrome, code, gedit,
gnome-text-editor, gnome-terminal, xterm, nautilus
```

Extend it with the `DREAM_ALLOWED_APPS` environment variable (comma-separated
names). Before the allowlist is even checked, a **hard refusal** applies to
sensitive applications — banking, health, messaging, password managers:

```
bank, chase, hsbc, paypal, revolut, wise, stripe, health, epic, mychart,
whatsapp, telegram, signal, messenger, discord, slack, 1password, bitwarden,
keepass, lastpass, vault, authy, wallet
```

`dream computer launch 1password` fails with: "refused: '1password' is a
sensitive application (banking/health/messaging/password manager) — Dream
never opens these". This refusal cannot be overridden by the allowlist env
var.

## What is deliberately NOT here: mouse/keyboard injection

**There is no raw mouse or keyboard injection in Phase 4.** No function in
`dream-computer` moves the pointer, clicks, or types keystrokes into the OS.
This is a deliberate safety limit, not an unimplemented detail:

- Injection is the highest-risk computer-control capability (it can click
  "Buy", "Delete", or "Send" anywhere on screen).
- The safe subset — launch, focus, capture, describe, clipboard — covers the
  visual verification loop without it.
- If injection is ever added, it needs its own design: per-action approval,
  a visible on-screen indicator, and a hard kill-switch, on top of the
  permission engine.

## CLI

```sh
dream computer list
dream computer focus <window-id-or-title>
dream computer launch <app> [args...]
dream computer shot [--out <file>]
dream computer clipboard read
dream computer clipboard write <text>
dream computer banner show|pause|resume
```

## Permissions

Computer actions are the `ComputerControl` category in the Phase 1
permission engine. Observe mode denies them; Supervised asks per action;
Autonomous allows them when granted. Every action is recorded in the event
journal with an action-history entry.

## Verified in this VM (headless)

- `dream computer list` → honest "no display tooling here (install wmctrl;
  display=(none))".
- `dream computer launch 1password` → hard refusal (above).
- `dream computer shot` → honest "no screen-capture tool here (install scrot
  or imagemagick `import`; display=(none))".
- No real display was tested: this VM has no `DISPLAY`, no chromium, no
  wmctrl, scrot, xclip, or tesseract. The real paths are verified only where
  the tooling exists; the fake display backend covers the rest in tests.
