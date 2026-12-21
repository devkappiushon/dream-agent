# Desktop app — Dream Agent (Phase 6)

A Tauri 2 desktop shell for Dream Agent (`apps/desktop/`). The shell
is a native window + tray menu onto the local API and web dashboard.
All agent work happens in the Rust core; the shell adds:

- A window (1280×860) loading the dashboard from
  `http://127.0.0.1:8080/` (or explaining how to start the backend
  when it is not running).
- A tray menu: **Open Dashboard**, **Quit**.
- Tauri commands: `dashboard_url`, `backend_status` (plain TCP
  `/health` check, no HTTP client dependency), `open_dashboard`
  (system browser via `xdg-open` / `open` / `start`).

The frontend is vanilla HTML/JS (`apps/desktop/frontend/index.html`)
— no npm build step. The shell is a standalone crate (not a
workspace member) so the main workspace never depends on Tauri.

## Build

```bash
# System libraries first (Linux example):
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev

cargo install tauri-cli --version "^2"
cd apps/desktop
cargo tauri dev     # needs `dream serve` running first (repo root)
cargo tauri build   # installer in src-tauri/target/release/bundle/
```

macOS needs Xcode Command Line Tools; Windows needs WebView2
(ships with Windows 11).

## What was verified here — and what was not

- **Verified:** the project structure, `tauri.conf.json` (window,
  bundle targets, CSP), the Rust shell source (commands, tray menu),
  and the frontend shell page. `cargo check` was attempted.
- **NOT verified:** compilation. This Linux VM has no WebKitGTK/GTK
  dev libraries (`gdk-3.0` not found by pkg-config) and no
  `cargo-tauri`, so the Tauri crate cannot build here. **No desktop
  binary exists.** The first real build must happen on a machine
  with the system libraries above (or in CI with them installed).
- **Not tested:** Windows/macOS at all; the tray icon is the Tauri
  default (no custom Dream Agent icon yet); `devUrl` points at the
  local API, so the shell is useless without `dream serve` running.

Do not claim a desktop binary exists, or that the app runs on
Windows/macOS, until that build has actually happened.
