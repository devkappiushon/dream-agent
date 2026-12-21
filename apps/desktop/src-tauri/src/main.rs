//! Dream Agent desktop shell (Tauri, Phase 6).
//!
//! The shell is a thin window onto the local Dream Agent API
//! (`dream serve` on 127.0.0.1:8080) — it does not re-implement the
//! agent. The frontend (../frontend/index.html) loads the web
//! dashboard in an iframe when the backend is up, and tells the user
//! how to start it when it is not.
//!
//! Commands exposed to the frontend:
//! * `dashboard_url` — the dashboard URL for the configured API port.
//! * `backend_status` — GET /health via a plain TCP HTTP request
//!   (no extra HTTP dependency in the shell).
//! * `open_dashboard` — open the dashboard in the system browser.
//!
//! Tray menu: Open Dashboard, Quit. The tray icon is the generic
//! Tauri default until a Dream Agent icon is supplied (see
//! docs/DESKTOP.md).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{Read, Write};
use std::net::TcpStream;

const API_ADDR: &str = "127.0.0.1:8080";

#[tauri::command]
fn dashboard_url() -> String {
    format!("http://{}/", API_ADDR)
}

/// Minimal HTTP GET over a raw TCP socket: enough for /health, and
/// it keeps the shell free of an HTTP client dependency.
#[tauri::command]
fn backend_status() -> Result<String, String> {
    let mut stream = TcpStream::connect(API_ADDR).map_err(|e| {
        format!("cannot reach the Dream Agent API at {}: {} (start it with `dream serve`)", API_ADDR, e)
    })?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(b"GET /health HTTP/1.0\r\nHost: 127.0.0.1:8080\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut body = String::new();
    stream.read_to_string(&mut body).map_err(|e| e.to_string())?;
    let json = body.split("\r\n\r\n").nth(1).unwrap_or(&body);
    Ok(json.trim().to_string())
}

#[tauri::command]
fn open_dashboard() -> Result<String, String> {
    let url = dashboard_url();
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "start"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(&url)
        .spawn()
        .map_err(|e| format!("could not open a browser: {}", e))?;
    Ok(url)
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            dashboard_url,
            backend_status,
            open_dashboard
        ])
        .setup(|app| {
            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::TrayIconBuilder;
            let open = MenuItem::with_id(app, "open", "Open Dashboard", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            let _tray = TrayIconBuilder::new()
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => {
                        let _ = open_dashboard();
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the Dream Agent desktop app");
}
