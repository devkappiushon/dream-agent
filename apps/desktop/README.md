# Dream Agent — desktop app (Tauri)

Phase 6. A Tauri desktop shell for Dream Agent: a window onto the
local API and web dashboard. All agent work happens in the Rust core
(`dream serve`); the shell adds a native window, a tray menu (Open
Dashboard, Quit), and Tauri commands (`dashboard_url`,
`backend_status`, `open_dashboard`).

## Layout

```
apps/desktop/
  src-tauri/          # Rust shell (Tauri 2)
    Cargo.toml        # standalone crate — NOT a workspace member
    tauri.conf.json   # window, bundle targets, CSP
    src/main.rs       # tray menu + invoke commands
  frontend/
    index.html        # vanilla JS shell: embeds the dashboard in an
                      # iframe when the backend is up, explains how to
                      # start it when it is not
```

## Build

Prerequisites (per platform):

- **Linux:** WebKitGTK + GTK dev libraries, e.g. on Debian/Ubuntu:
  `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`
- **macOS:** Xcode Command Line Tools.
- **Windows:** WebView2 (ships with Windows 11; installable on 10).

Then, from this directory:

```bash
cargo install tauri-cli --version "^2"
cargo tauri dev      # run the shell against a local `dream serve`
cargo tauri build    # installer in src-tauri/target/release/bundle/
```

The dev server and the API are separate: run `dream serve` first
(in the repo root), then `cargo tauri dev` — the shell loads the
dashboard from `http://127.0.0.1:8080/`.

## Status in this VM (honest)

The scaffold is a real Tauri 2 project with correct config, commands
and tray menu, but it was **not compiled here**: this Linux VM has no
WebKitGTK/GTK dev libraries (and no `cargo-tauri`), so `cargo check`
cannot run. No binary exists. See `docs/DESKTOP.md` for what was and
was not verified. Do not claim a desktop binary exists until it has
been built on a machine with the system libraries above.
