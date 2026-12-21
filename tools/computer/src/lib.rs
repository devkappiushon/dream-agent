//! `dream-computer` — Layer 5 visual computer control, safe subset
//! (System 2, Phase 4).
//!
//! What this crate does, honestly:
//!
//! * **Window list / focus** — real via `wmctrl` when a display and
//!   `wmctrl` exist; a deterministic in-memory `FakeDisplay` backend
//!   otherwise (used by tests and by headless machines, labelled as
//!   fake wherever it is used).
//! * **Application launching** — allowlisted apps only, spawned
//!   directly (no shell). Banking / health / messaging /
//!   password-manager apps are hard-refused, always.
//! * **Clipboard** — real via `xclip` / `xsel` when installed.
//! * **Screen capture** — real via `scrot` / `import` when installed.
//!   On a headless VM with no display and none of these tools,
//!   `screenshot` returns an honest error naming the missing tool.
//! * **Screenshot understanding** — PNG dimensions from the IHDR
//!   header (no image library needed) and OCR via `tesseract` when
//!   installed; otherwise an honest "OCR unavailable" note.
//!
//! What this crate deliberately does **not** do: raw mouse
//! movement, clicking, keyboard injection and drag-and-drop. There
//! are no functions for them in this crate — that is a safety
//! decision from the design (System 2), not a missing import. The
//! control plane (allowlist, approvals, banner, audit) is built
//! first; raw input is a later phase with its own review.
//!
//! Safety: every computer action is a Layer 5 tool and goes through
//! the Layer 6 permission engine (`Category::ComputerControl`) in
//! `dream-tools` before any of this code runs. While Dream is
//! controlling an application, a `ControlBanner` records it —
//! "Dream is controlling X" — with Pause, so the user can always
//! take over.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::{Mutex, OnceLock};

/// Find an executable on `PATH`. `None` when it is not installed.
pub fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_default();
    for dir in path.split(':') {
        if dir.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(dir).join(cmd);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// What display tooling exists on this machine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    /// `$DISPLAY`, when set.
    pub display: Option<String>,
    pub wmctrl: bool,
    pub scrot: bool,
    pub import_tool: bool,
    pub xclip: bool,
    pub xsel: bool,
    pub tesseract: bool,
    /// True when there is no X display at all (headless VM/CI).
    pub headless: bool,
}

impl DisplayInfo {
    pub fn detect() -> Self {
        // A usable X display needs $DISPLAY set. A leftover
        // /tmp/.X11-unix directory (stale Xvfb sockets) is not a
        // display on its own.
        let display = std::env::var("DISPLAY").ok();
        Self {
            headless: display.is_none(),
            display,
            wmctrl: which("wmctrl").is_some(),
            scrot: which("scrot").is_some(),
            import_tool: which("import").is_some(),
            xclip: which("xclip").is_some(),
            xsel: which("xsel").is_some(),
            tesseract: which("tesseract").is_some(),
        }
    }

    /// Human-readable summary of what is (not) available.
    pub fn summary(&self) -> String {
        format!(
            "display={} wmctrl={} scrot={} import={} xclip={} xsel={} tesseract={} headless={}",
            self.display.as_deref().unwrap_or("(none)"),
            self.wmctrl,
            self.scrot,
            self.import_tool,
            self.xclip,
            self.xsel,
            self.tesseract,
            self.headless
        )
    }
}

/// One window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub id: String,
    pub title: String,
    pub app: String,
}

/// "Dream is controlling X" — recorded state with Pause, so the
/// user can always take over. This is state, not a rendered UI: the
/// desktop UI (Phase 6) renders it as a visible banner.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlBanner {
    pub app: String,
    pub started_unix: u64,
    pub paused: bool,
}

impl ControlBanner {
    pub fn line(&self) -> String {
        format!(
            "Dream is controlling {} — {} (started {}, {})",
            self.app,
            if self.paused {
                "PAUSED — you have control"
            } else {
                "Dream has control"
            },
            self.started_unix,
            if self.paused {
                "say `dream computer banner resume` to continue"
            } else {
                "say `dream computer banner pause` to take over"
            }
        )
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Apps Dream may launch. Deliberately small; extend via the
/// `DREAM_ALLOWED_APPS` environment variable (comma-separated).
pub fn default_allowed_apps() -> Vec<String> {
    [
        "firefox",
        "chromium",
        "chromium-browser",
        "google-chrome",
        "code",
        "gedit",
        "gnome-text-editor",
        "gnome-terminal",
        "xterm",
        "nautilus",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub fn allowed_apps_from_env() -> Vec<String> {
    let mut apps = default_allowed_apps();
    if let Ok(extra) = std::env::var("DREAM_ALLOWED_APPS") {
        for a in extra.split(',') {
            let a = a.trim();
            if !a.is_empty() && !apps.contains(&a.to_string()) {
                apps.push(a.to_string());
            }
        }
    }
    apps
}

/// Apps Dream must never open or control: banking, health,
/// messaging and password managers. Checked before the allowlist,
/// so no configuration can re-enable them.
pub fn is_sensitive_app(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "bank",
        "chase",
        "hsbc",
        "paypal",
        "revolut",
        "wise",
        "stripe",
        "health",
        "epic",
        "mychart",
        "whatsapp",
        "telegram",
        "signal",
        "messenger",
        "discord",
        "slack",
        "1password",
        "bitwarden",
        "keepass",
        "lastpass",
        "vault",
        "authy",
        "wallet",
    ]
    .iter()
    .any(|bad| lower.contains(bad))
}

/// Backend: real display tooling, or a deterministic in-memory
/// fake (tests and headless machines — always labelled fake).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Real,
    Fake,
}

/// The computer-control plane.
#[derive(Debug)]
pub struct Computer {
    pub backend: Backend,
    pub display: DisplayInfo,
    pub allowed_apps: Vec<String>,
    /// Fake-backend windows (tests / headless).
    fake_windows: Vec<Window>,
    focused: Option<String>,
    pub banner: Option<ControlBanner>,
    /// Apps launched through the fake backend (tests).
    pub fake_launched: Vec<String>,
    /// Clipboard content on the fake backend (tests).
    fake_clipboard: String,
}

impl Computer {
    /// Detect the real backend. On a headless machine this still
    /// constructs, but every real operation fails honestly.
    pub fn detect() -> Self {
        Self {
            backend: Backend::Real,
            display: DisplayInfo::detect(),
            allowed_apps: allowed_apps_from_env(),
            fake_windows: Vec::new(),
            focused: None,
            banner: None,
            fake_launched: Vec::new(),
            fake_clipboard: String::new(),
        }
    }

    /// Deterministic in-memory display for tests.
    pub fn fake(windows: Vec<Window>) -> Self {
        Self {
            backend: Backend::Fake,
            display: DisplayInfo {
                display: None,
                wmctrl: false,
                scrot: false,
                import_tool: false,
                xclip: false,
                xsel: false,
                tesseract: false,
                headless: true,
            },
            allowed_apps: allowed_apps_from_env(),
            fake_windows: windows,
            focused: None,
            banner: None,
            fake_launched: Vec::new(),
            fake_clipboard: String::new(),
        }
    }

    /// List windows. Real: `wmctrl -lx`. Fake: the stored list.
    pub fn list_windows(&self) -> Result<Vec<Window>> {
        match self.backend {
            Backend::Fake => Ok(self.fake_windows.clone()),
            Backend::Real => {
                if !self.display.wmctrl {
                    return Err(anyhow!(
                        "window list unavailable: no display tooling here (install wmctrl; display={}). This machine is headless.",
                        self.display.display.as_deref().unwrap_or("(none)")
                    ));
                }
                let out = StdCommand::new("wmctrl")
                    .args(["-lx"])
                    .output()
                    .context("running wmctrl -lx")?;
                if !out.status.success() {
                    return Err(anyhow!(
                        "wmctrl -lx failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                Ok(parse_wmctrl(&String::from_utf8_lossy(&out.stdout)))
            }
        }
    }

    /// Focus a window by id or by (case-insensitive) title match.
    pub fn focus_window(&mut self, id_or_title: &str) -> Result<Window> {
        if id_or_title.trim().is_empty() {
            return Err(anyhow!("focus_window requires a non-empty id or title"));
        }
        let windows = self.list_windows()?;
        let found = windows.iter().find(|w| {
            w.id == id_or_title
                || w.title.eq_ignore_ascii_case(id_or_title)
                || w.title
                    .to_ascii_lowercase()
                    .contains(&id_or_title.to_ascii_lowercase())
        });
        let Some(win) = found.cloned() else {
            return Err(anyhow!("no window matches '{}'", id_or_title));
        };
        match self.backend {
            Backend::Fake => {
                self.focused = Some(win.id.clone());
            }
            Backend::Real => {
                let status = StdCommand::new("wmctrl")
                    .args(["-i", "-a", &win.id])
                    .status()
                    .context("running wmctrl -a")?;
                if !status.success() {
                    return Err(anyhow!("wmctrl could not focus window {}", win.id));
                }
                self.focused = Some(win.id.clone());
            }
        }
        Ok(win)
    }

    pub fn focused_window(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    /// Launch an application. Sensitive apps are refused outright;
    /// everything else must be on the allowlist. No shell is used.
    pub fn launch(&mut self, app: &str) -> Result<String> {
        if is_sensitive_app(app) {
            return Err(anyhow!(
                "refused: '{}' is a sensitive application (banking/health/messaging/password manager) — Dream never opens these",
                app
            ));
        }
        if !self.allowed_apps.iter().any(|a| a == app) {
            return Err(anyhow!(
                "refused: '{}' is not on the application allowlist (allowed: {}; extend with DREAM_ALLOWED_APPS)",
                app,
                self.allowed_apps.join(", ")
            ));
        }
        match self.backend {
            Backend::Fake => {
                self.fake_launched.push(app.to_string());
                self.start_control(app);
                Ok(format!("launched {} (fake display)", app))
            }
            Backend::Real => {
                let child = StdCommand::new(app)
                    .spawn()
                    .with_context(|| format!("launching {}", app))?;
                self.start_control(app);
                Ok(format!("launched {} (pid {})", app, child.id()))
            }
        }
    }

    /// Clipboard read. Real via xclip/xsel; fake backend stores it.
    pub fn clipboard_read(&self) -> Result<String> {
        match self.backend {
            Backend::Fake => Ok(self.fake_clipboard.clone()),
            Backend::Real => {
                if self.display.xclip {
                    let out = StdCommand::new("xclip")
                        .args(["-o", "-selection", "clipboard"])
                        .output()
                        .context("running xclip")?;
                    if out.status.success() {
                        return Ok(String::from_utf8_lossy(&out.stdout).to_string());
                    }
                    return Err(anyhow!("xclip read failed"));
                }
                if self.display.xsel {
                    let out = StdCommand::new("xsel")
                        .args(["--clipboard", "--output"])
                        .output()
                        .context("running xsel")?;
                    if out.status.success() {
                        return Ok(String::from_utf8_lossy(&out.stdout).to_string());
                    }
                    return Err(anyhow!("xsel read failed"));
                }
                Err(anyhow!(
                    "clipboard unavailable: neither xclip nor xsel is installed"
                ))
            }
        }
    }

    /// Clipboard write.
    pub fn clipboard_write(&mut self, text: &str) -> Result<String> {
        match self.backend {
            Backend::Fake => {
                self.fake_clipboard = text.to_string();
                Ok(format!(
                    "clipboard set ({} chars, fake display)",
                    text.len()
                ))
            }
            Backend::Real => {
                if self.display.xclip {
                    let mut child = StdCommand::new("xclip")
                        .args(["-i", "-selection", "clipboard"])
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                        .context("running xclip")?;
                    use std::io::Write;
                    // take()+drop closes stdin: xclip/xsel read until
                    // EOF, so as_mut() + wait() deadlocked forever.
                    if let Some(mut stdin) = child.stdin.take() {
                        stdin.write_all(text.as_bytes())?;
                    }
                    let status = child.wait()?;
                    if status.success() {
                        return Ok(format!("clipboard set ({} chars)", text.len()));
                    }
                    return Err(anyhow!("xclip write failed"));
                }
                if self.display.xsel {
                    let mut child = StdCommand::new("xsel")
                        .args(["--clipboard", "--input"])
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                        .context("running xsel")?;
                    use std::io::Write;
                    // take()+drop closes stdin: xclip/xsel read until
                    // EOF, so as_mut() + wait() deadlocked forever.
                    if let Some(mut stdin) = child.stdin.take() {
                        stdin.write_all(text.as_bytes())?;
                    }
                    let status = child.wait()?;
                    if status.success() {
                        return Ok(format!("clipboard set ({} chars)", text.len()));
                    }
                    return Err(anyhow!("xsel write failed"));
                }
                Err(anyhow!(
                    "clipboard unavailable: neither xclip nor xsel is installed"
                ))
            }
        }
    }

    /// Screen capture. Real via scrot/import when installed; honest
    /// error otherwise (headless VM). The PNG path is returned.
    pub fn screenshot(&self, out: &Path) -> Result<PathBuf> {
        match self.backend {
            Backend::Fake => Err(anyhow!(
                "screenshot unavailable on the fake display backend (no real screen to capture)"
            )),
            Backend::Real => {
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let tool = if self.display.scrot {
                    "scrot"
                } else if self.display.import_tool {
                    "import"
                } else {
                    return Err(anyhow!(
                        "screenshot unavailable: no screen-capture tool here (install scrot or imagemagick `import`; display={}). This machine is headless.",
                        self.display.display.as_deref().unwrap_or("(none)")
                    ));
                };
                let status = if tool == "scrot" {
                    StdCommand::new("scrot")
                        .arg(out)
                        .status()
                        .context("running scrot")?
                } else {
                    StdCommand::new("import")
                        .args(["-window", "root"])
                        .arg(out)
                        .status()
                        .context("running import")?
                };
                if !status.success() || !out.exists() {
                    return Err(anyhow!("{} failed to capture the screen", tool));
                }
                Ok(out.to_path_buf())
            }
        }
    }

    /// Start the "Dream is controlling X" banner for an app.
    pub fn start_control(&mut self, app: &str) {
        self.banner = Some(ControlBanner {
            app: app.to_string(),
            started_unix: now_unix(),
            paused: false,
        });
    }

    pub fn pause_control(&mut self) -> Result<String> {
        match &mut self.banner {
            Some(b) => {
                b.paused = true;
                Ok(b.line())
            }
            None => Err(anyhow!("no control session to pause")),
        }
    }

    pub fn resume_control(&mut self) -> Result<String> {
        match &mut self.banner {
            Some(b) => {
                b.paused = false;
                Ok(b.line())
            }
            None => Err(anyhow!("no control session to resume")),
        }
    }

    pub fn stop_control(&mut self) {
        self.banner = None;
    }
}

/// The process-wide computer used by the tool registry.
pub fn global_computer() -> &'static Mutex<Computer> {
    static COMPUTER: OnceLock<Mutex<Computer>> = OnceLock::new();
    COMPUTER.get_or_init(|| Mutex::new(Computer::detect()))
}

pub fn reset_global_computer() {
    let mut c = global_computer().lock().expect("computer lock");
    *c = Computer::detect();
}

/// Parse `wmctrl -lx` output: `id desktop pid class host title`.
/// The class column is used as the app name.
pub fn parse_wmctrl(output: &str) -> Vec<Window> {
    let mut windows = Vec::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(id) = parts.next() else { continue };
        let Some(_desktop) = parts.next() else {
            continue;
        };
        let Some(_pid) = parts.next() else { continue };
        let Some(class) = parts.next() else { continue };
        let Some(_host) = parts.next() else { continue };
        let title: String = parts.collect::<Vec<_>>().join(" ");
        windows.push(Window {
            id: id.to_string(),
            title,
            app: class.to_string(),
        });
    }
    windows
}

/// What a screenshot contains, as far as Dream can tell without a
/// vision model: dimensions from the PNG header, OCR text when
/// `tesseract` is installed, otherwise an honest note.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageDescription {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub ocr_text: Option<String>,
    pub ocr_available: bool,
}

impl ImageDescription {
    pub fn summary(&self) -> String {
        let mut out = format!(
            "image: {}x{}",
            self.width
                .map(|w| w.to_string())
                .unwrap_or_else(|| "?".to_string()),
            self.height
                .map(|h| h.to_string())
                .unwrap_or_else(|| "?".to_string())
        );
        match &self.ocr_text {
            Some(t) => out.push_str(&format!("\ntext (OCR): {}", t)),
            None => {
                out.push_str("\ntext (OCR): unavailable — install tesseract for text recognition")
            }
        }
        out
    }
}

/// Parse PNG dimensions from the IHDR chunk (no image library).
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 {
        return None;
    }
    if &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    if &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((w, h))
}

/// Describe a screenshot file on disk.
pub fn describe_image(path: &Path) -> Result<ImageDescription> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let (width, height) = png_dimensions(&bytes).unzip();
    let ocr_available = which("tesseract").is_some();
    let ocr_text = if ocr_available {
        let out = StdCommand::new("tesseract")
            .arg(path)
            .args(["stdout", "--psm", "6"])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if t.is_empty() {
                    None
                } else {
                    Some(t.chars().take(2000).collect())
                }
            }
            _ => None,
        }
    } else {
        None
    };
    Ok(ImageDescription {
        width,
        height,
        ocr_text,
        ocr_available,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_windows() -> Vec<Window> {
        vec![
            Window {
                id: "0x01200003".to_string(),
                title: "Terminal".to_string(),
                app: "gnome-terminal".to_string(),
            },
            Window {
                id: "0x01400005".to_string(),
                title: "README.md — Text Editor".to_string(),
                app: "gedit".to_string(),
            },
        ]
    }

    #[test]
    fn display_detection_is_honest_on_headless_vm() {
        let info = DisplayInfo::detect();
        // In this VM there is no DISPLAY; the call must not panic and
        // must report the absence rather than invent a display.
        if std::env::var("DISPLAY").is_err() {
            assert!(info.headless);
        }
        assert_eq!(info.wmctrl, which("wmctrl").is_some());
        assert_eq!(info.tesseract, which("tesseract").is_some());
    }

    #[test]
    fn sensitive_apps_are_refused() {
        for name in [
            "1password",
            "Bitwarden",
            "WhatsApp",
            "chase bank",
            "MyChart Health",
            "signal",
            "lastpass",
            "PayPal",
        ] {
            assert!(is_sensitive_app(name), "{}", name);
        }
        for name in ["firefox", "code", "gedit", "terminal", "nautilus"] {
            assert!(!is_sensitive_app(name), "{}", name);
        }
    }

    #[test]
    fn allowlist_contains_expected_apps() {
        let apps = default_allowed_apps();
        assert!(apps.contains(&"firefox".to_string()));
        assert!(apps.contains(&"code".to_string()));
        assert!(!apps.contains(&"rm".to_string()));
    }

    #[test]
    fn fake_display_lists_and_focuses() {
        let mut c = Computer::fake(fake_windows());
        let wins = c.list_windows().unwrap();
        assert_eq!(wins.len(), 2);
        let focused = c.focus_window("Terminal").unwrap();
        assert_eq!(focused.id, "0x01200003");
        assert_eq!(c.focused_window(), Some("0x01200003"));
        let focused2 = c.focus_window("0x01400005").unwrap();
        assert_eq!(focused2.app, "gedit");
        assert!(c.focus_window("no such window").is_err());
    }

    #[test]
    fn fake_launch_allows_and_records() {
        let mut c = Computer::fake(fake_windows());
        let out = c.launch("firefox").unwrap();
        assert!(out.contains("firefox"));
        assert!(c.fake_launched.contains(&"firefox".to_string()));
        assert!(c.banner.is_some());
        assert!(c.banner.as_ref().unwrap().app == "firefox");
    }

    #[test]
    fn launch_refuses_sensitive_and_non_allowlisted() {
        let mut c = Computer::fake(fake_windows());
        let err = c.launch("1password").unwrap_err();
        assert!(err.to_string().contains("refused"));
        let err = c.launch("rm").unwrap_err();
        assert!(err.to_string().contains("allowlist"));
        let err = c.launch("whatsapp").unwrap_err();
        assert!(err.to_string().contains("refused"));
    }

    #[test]
    fn clipboard_roundtrip_on_fake_display() {
        let mut c = Computer::fake(fake_windows());
        c.clipboard_write("hello clipboard").unwrap();
        assert_eq!(c.clipboard_read().unwrap(), "hello clipboard");
    }

    #[test]
    fn screenshot_on_fake_display_fails_honestly() {
        let c = Computer::fake(fake_windows());
        let err = c
            .screenshot(&PathBuf::from("/tmp/dream-shot.png"))
            .unwrap_err();
        assert!(err.to_string().contains("fake display"));
    }

    #[test]
    fn banner_pause_resume_stop() {
        let mut c = Computer::fake(fake_windows());
        assert!(c.pause_control().is_err());
        c.launch("code").unwrap();
        let line = c.banner.as_ref().unwrap().line();
        assert!(line.contains("Dream is controlling code"));
        assert!(line.contains("Dream has control"));
        c.pause_control().unwrap();
        assert!(c.banner.as_ref().unwrap().paused);
        assert!(c.banner.as_ref().unwrap().line().contains("PAUSED"));
        c.resume_control().unwrap();
        assert!(!c.banner.as_ref().unwrap().paused);
        c.stop_control();
        assert!(c.banner.is_none());
    }

    #[test]
    fn parse_wmctrl_lines() {
        let out = "0x01200003  0 1234 gnome-terminal.N/A  host Terminal\n0x01400005  1 5678 gedit.Gedit  host README.md — Text Editor\n";
        let wins = parse_wmctrl(out);
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].id, "0x01200003");
        assert_eq!(wins[0].app, "gnome-terminal.N/A");
        assert_eq!(wins[0].title, "Terminal");
        assert_eq!(wins[1].title, "README.md — Text Editor");
        assert!(parse_wmctrl("").is_empty());
    }

    #[test]
    fn png_dimensions_from_ihdr() {
        // Minimal valid PNG header: magic + IHDR with 320x200.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&320u32.to_be_bytes());
        bytes.extend_from_slice(&200u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(png_dimensions(&bytes), Some((320, 200)));
        assert_eq!(png_dimensions(b"not a png"), None);
        assert_eq!(png_dimensions(&[]), None);
    }

    #[test]
    fn describe_image_without_tesseract() {
        let path = std::env::temp_dir().join(format!("dream-desc-{}-test.png", std::process::id()));
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&640u32.to_be_bytes());
        bytes.extend_from_slice(&480u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        std::fs::write(&path, &bytes).unwrap();
        let desc = describe_image(&path).unwrap();
        assert_eq!(desc.width, Some(640));
        assert_eq!(desc.height, Some(480));
        assert_eq!(desc.ocr_available, which("tesseract").is_some());
        if !desc.ocr_available {
            assert!(desc.summary().contains("unavailable"));
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn describe_missing_file_errors() {
        assert!(describe_image(&PathBuf::from("/tmp/dream-no-such-image.png")).is_err());
    }
}
