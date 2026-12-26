//! `dream-remote` — cloud execution, local-first (Phase 7, System 18).
//!
//! There is **no hosted Dream cloud**. A "remote" is another
//! Dream Agent server running the Phase 5 Axum API (`dream serve`)
//! — on another machine, a VPS, or a second instance on this
//! machine. The client below is real code against that real API:
//!
//! * `GET /health` — liveness check (no auth).
//! * `POST /v1/run {"goal": ...}` — run a goal remotely and
//!   return the remote run report (proof-of-completion evidence
//!   included). The call is synchronous on the server side, so
//!   this is a single request, not polling.
//!
//! Remotes are stored in `<data_dir>/remotes.json`. The token is
//! stored in the same local file as the URL (same trust level as
//! the rest of the local data dir — never printed, never logged).
//! `dream serve --expose` binds `0.0.0.0:8080` so a remote can
//! reach it; it refuses to do so quietly — the CLI prints a loud
//! warning that `DREAM_API_TOKEN` is required.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Remote {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

impl Remote {
    /// The base URL without a trailing slash.
    pub fn base(&self) -> String {
        self.url.trim_end_matches('/').to_string()
    }
}

/// Tighten `path` to owner-only (0600) if it exists. Best effort:
/// a failure to chmod must not stop loading or saving the registry,
/// but a missing file is not an error either.
fn ensure_private(path: &Path) {
    #[cfg(unix)]
    if path.exists() {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path; // No 0600 equivalent applied yet on Windows (ACLs).
}

/// The persisted remote registry: `<data_dir>/remotes.json`.
pub struct RemoteRegistry {
    pub path: PathBuf,
    pub remotes: Vec<Remote>,
}

impl RemoteRegistry {
    pub fn open(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("remotes.json");
        // Tokens live in this file: an existing world-readable copy
        // is tightened to 0600 on load.
        ensure_private(&path);
        let remotes = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        Ok(RemoteRegistry { path, remotes })
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Tokens live in this file: create/write it 0600, never
        // the 0644 default.
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&self.path)?;
        use std::io::Write;
        file.write_all(serde_json::to_string_pretty(&self.remotes)?.as_bytes())?;
        // Mode on open only applies at creation: tighten an
        // existing file too.
        ensure_private(&self.path);
        Ok(())
    }

    pub fn add(&mut self, remote: Remote) -> Result<()> {
        if remote.name.trim().is_empty() {
            return Err(anyhow!("remote name is empty"));
        }
        if !(remote.url.starts_with("http://") || remote.url.starts_with("https://")) {
            return Err(anyhow!(
                "remote URL must start with http:// or https://: '{}'",
                remote.url
            ));
        }
        // A token over plaintext http to a non-loopback host is a
        // credential leak on the wire.
        if remote
            .token
            .as_deref()
            .map(|t| !t.is_empty())
            .unwrap_or(false)
            && remote.url.starts_with("http://")
        {
            let host = remote
                .url
                .split("://")
                .nth(1)
                .unwrap_or("")
                .split(['/', ':', '?'])
                .next()
                .unwrap_or("");
            if !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
                return Err(anyhow!(
                    "refusing to store a token for plaintext http remote '{host}' (use https, or loopback)"
                ));
            }
        }
        if self.remotes.iter().any(|r| r.name == remote.name) {
            return Err(anyhow!("a remote named '{}' already exists", remote.name));
        }
        self.remotes.push(remote);
        self.save()
    }

    pub fn remove(&mut self, name: &str) -> Result<bool> {
        let before = self.remotes.len();
        self.remotes.retain(|r| r.name != name);
        let removed = self.remotes.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn get(&self, name: &str) -> Option<&Remote> {
        self.remotes.iter().find(|r| r.name == name)
    }
}

pub struct RemoteClient<'a> {
    pub remote: &'a Remote,
}

impl<'a> RemoteClient<'a> {
    pub fn new(remote: &'a Remote) -> Self {
        Self { remote }
    }

    fn auth_header(&self) -> Option<String> {
        match &self.remote.token {
            Some(t) if !t.is_empty() => Some(format!("Bearer {}", t)),
            _ => None,
        }
    }

    /// Liveness check against the remote's `/health`.
    pub fn health(&self) -> Result<serde_json::Value> {
        let url = format!("{}/health", self.remote.base());
        // /health needs no auth: never send the token there.
        let text = dream_http::get_string(&url, "dream-agent-remote/1.0.1").map_err(|e| {
            anyhow!(
                "remote '{}' unreachable at {}: {}",
                self.remote.name,
                url,
                e
            )
        })?;
        serde_json::from_str(&text).map_err(|e| {
            anyhow!(
                "remote '{}' returned unparseable health JSON: {}",
                self.remote.name,
                e
            )
        })
    }

    /// Run a goal on the remote server and return its run report.
    /// The report is the remote's own JSON — the caller labels it
    /// with the remote's name, never presents it as local work.
    pub fn run_goal(&self, goal: &str) -> Result<serde_json::Value> {
        let url = format!("{}/v1/run", self.remote.base());
        let auth = self.auth_header();
        let headers: Vec<(&str, &str)> = match &auth {
            Some(a) => vec![("Authorization", a.as_str())],
            None => Vec::new(),
        };
        let text = dream_http::post_json(&url, &serde_json::json!({ "goal": goal }), &headers)
            .map_err(|e| anyhow!("remote run on '{}' failed: {}", self.remote.name, e))?;
        serde_json::from_str(&text).map_err(|e| {
            anyhow!(
                "remote '{}' returned unparseable run report: {}",
                self.remote.name,
                e
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dream-remote-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn registry_roundtrip_and_validation() {
        let dir = tmpdir();
        let mut reg = RemoteRegistry::open(&dir).unwrap();
        assert!(reg.remotes.is_empty());
        assert!(reg
            .add(Remote {
                name: "bad".into(),
                url: "example.com".into(),
                token: None,
            })
            .is_err());
        reg.add(Remote {
            name: "local".into(),
            url: "http://127.0.0.1:8080/".into(),
            token: Some("secret".into()),
        })
        .unwrap();
        assert!(reg
            .add(Remote {
                name: "local".into(),
                url: "http://127.0.0.1:8081".into(),
                token: None,
            })
            .is_err());
        let reg2 = RemoteRegistry::open(&dir).unwrap();
        assert_eq!(reg2.remotes.len(), 1);
        assert_eq!(reg2.get("local").unwrap().base(), "http://127.0.0.1:8080");
        let mut reg2 = reg2;
        assert!(reg2.remove("local").unwrap());
        assert!(!reg2.remove("local").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn registry_file_is_private_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir();
        let mut reg = RemoteRegistry::open(&dir).unwrap();
        reg.add(Remote {
            name: "local".into(),
            url: "http://127.0.0.1:8080/".into(),
            token: Some("test-token".into()),
        })
        .unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join("remotes.json")), 0o600);
        // An existing world-readable file is tightened on load.
        std::fs::set_permissions(
            dir.join("remotes.json"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let _ = RemoteRegistry::open(&dir).unwrap();
        assert_eq!(mode(&dir.join("remotes.json")), 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn health_to_dead_port_fails_honestly() {
        let remote = Remote {
            name: "dead".into(),
            url: "http://127.0.0.1:1".into(),
            token: None,
        };
        let err = RemoteClient::new(&remote).health().unwrap_err();
        assert!(err.to_string().contains("unreachable"));
    }

    #[test]
    fn run_goal_to_dead_port_fails_honestly() {
        let remote = Remote {
            name: "dead".into(),
            url: "http://127.0.0.1:1".into(),
            token: None,
        };
        assert!(RemoteClient::new(&remote).run_goal("hi").is_err());
    }
}
