# Computer-control tools

Implemented in Phase 4 (`dream-computer`), safe subset only.

- Window list/focus via `wmctrl` when a display exists; honest error
  naming the missing tool when headless.
- Application launching from an allowlist only (extend via
  `DREAM_ALLOWED_APPS`). Banking/health/messaging/password-manager apps
  are hard-refused before the allowlist is checked.
- Clipboard via `xclip`/`xsel`; screen capture via `scrot`/`import`;
  screenshot understanding via PNG dimensions + `tesseract` OCR when
  installed (honest "no OCR available" otherwise).
- A "Dream is controlling X" banner with pause/resume/stop, persisted to
  `<data-dir>/computer/banner.json`.
- A deterministic in-memory `FakeDisplay` backend for tests and headless
  runs — always labelled fake, never mistaken for a real screen.

**No raw mouse/keyboard injection exists in this crate — deliberate safety
limit.** See `docs/COMPUTER.md`.
