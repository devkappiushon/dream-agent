//! `dream-checkpoints` — Layer 6, Trust & Safety: transactional autonomy.
//!
//! Every meaningful change creates a recoverable checkpoint: a full
//! snapshot of the workspace (file contents + a manifest with checksums)
//! plus the git HEAD at that moment. Restoring a checkpoint puts the
//! workspace back exactly as it was — files the agent created after the
//! checkpoint are removed, files it changed are restored, files it
//! deleted are brought back. **The agent must never silently destroy a
//! working project.**
//!
//! What is NOT snapshotted (and why): `.git` itself (the git HEAD is
//! recorded in the manifest for inspection; restoring does not rewrite
//! git history — that would destroy *user* work too), `target/`,
//! `node_modules/`, and `.dream-agent/` (where checkpoints live —
//! snapshotting them would recurse). A checkpoint is therefore a
//! *workspace file* rollback, not a git rollback; `git` state is
//! reported, not rewritten.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Directories never snapshotted: build output, dependencies, git
/// metadata, and our own data directory.
pub const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", ".dream-agent"];

/// Filename patterns for secret material that must never be copied
/// into a checkpoint. This is a safety net, not a substitute for not
/// storing secrets in the workspace: checkpoints are plaintext
/// snapshots, so a secret that reaches one is already exposed to
/// anyone who can read the checkpoint directory. Patterns are matched
/// against the file name only (case-insensitive):
/// `.env` / `.env.*` (environment files), `*.pem` / `*.key` /
/// `*.p12` / `*.pfx` (private keys and certificates), `id_rsa*` /
/// `id_ed25519*` (SSH private keys), `*credentials*` / `*secret*`
/// (credential stores), `.netrc`, and `*.kdbx` (password vaults).
pub const SECRET_FILE_PATTERNS: &[&str] = &[
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "id_rsa*",
    "id_ed25519*",
    "*credentials*",
    "*secret*",
    ".netrc",
    "*.kdbx",
];

/// True when `path`'s file name matches [`SECRET_FILE_PATTERNS`].
pub fn is_secret_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.is_empty() {
        return false;
    }
    if matches!(
        name.as_str(),
        ".env" | ".netrc" | ".npmrc" | ".pypirc" | "auth.json" | "token.json" | "kubeconfig"
    ) {
        return true;
    }
    if name.starts_with(".env.") {
        return true;
    }
    if name.ends_with(".pem")
        || name.ends_with(".key")
        || name.ends_with(".p12")
        || name.ends_with(".pfx")
        || name.ends_with(".kdbx")
        || name.ends_with(".keystore")
    {
        return true;
    }
    if name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || name.starts_with("id_dsa")
    {
        return true;
    }
    name.contains("credentials") || name.contains("secret")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub rel_path: String,
    /// FNV-1a 64-bit checksum of the file bytes — a change detector,
    /// not a cryptographic hash (labelled as such wherever it is used).
    pub checksum: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub label: String,
    pub created_unix: u64,
    pub session_id: Option<String>,
    /// `git rev-parse HEAD` at checkpoint time, if the workspace is a repo.
    pub git_head: Option<String>,
    pub files: Vec<SnapshotFile>,
    /// Relative paths skipped at checkpoint time because they are
    /// symlinks escaping the workspace (see [`collect_files`]).
    /// `#[serde(default)]` keeps manifests written before this field
    /// existed readable.
    #[serde(default)]
    pub skipped_symlinks: Vec<String>,
    /// Relative paths skipped at checkpoint time because they match
    /// [`SECRET_FILE_PATTERNS`]. Never copied into the checkpoint.
    #[serde(default)]
    pub skipped_secrets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreReport {
    pub checkpoint_id: String,
    pub files_restored: usize,
    pub files_removed: usize,
    pub git_head: Option<String>,
}

pub fn checksum(bytes: &[u8]) -> u64 {
    // FNV-1a 64-bit. Fast, deterministic, good enough to detect a
    // changed file. NOT a cryptographic hash — do not use it for
    // security decisions.
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn new_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("ckpt-{}-{:x}", nanos, std::process::id())
}

/// Validate a checkpoint id against the exact shape `new_id`
/// generates: `ckpt-<decimal nanos>-<lowercase hex pid>`. Anything
/// else — notably `..` / `/` — is rejected before it is ever joined
/// into a path, so a crafted id cannot escape the checkpoints dir.
pub fn validate_checkpoint_id(id: &str) -> Result<()> {
    let rest = id
        .strip_prefix("ckpt-")
        .ok_or_else(|| anyhow!("invalid checkpoint id: {id}"))?;
    let mut parts = rest.split('-');
    let nanos = parts.next().unwrap_or("");
    let pid = parts.next().unwrap_or("");
    if parts.next().is_some()
        || nanos.is_empty()
        || !nanos.bytes().all(|b| b.is_ascii_digit())
        || pid.is_empty()
        || !pid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(anyhow!("invalid checkpoint id: {id}"));
    }
    Ok(())
}

/// Validate a `rel_path` read from a manifest (defense in depth
/// against a tampered manifest): it must be relative, non-empty, and
/// contain no `..` component, so restoring it cannot write outside
/// the workspace.
pub fn validate_rel_path(rel: &str) -> Result<()> {
    if rel.is_empty() {
        return Err(anyhow!("invalid checkpoint rel_path: empty"));
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(anyhow!("invalid checkpoint rel_path: absolute: {rel}"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(anyhow!(
            "invalid checkpoint rel_path: escapes workspace: {rel}"
        ));
    }
    Ok(())
}

fn is_skipped(rel: &Path) -> bool {
    rel.components()
        .any(|c| SKIP_DIRS.contains(&c.as_os_str().to_string_lossy().as_ref()))
}

/// Result of a workspace scan: the files to snapshot, plus the
/// entries deliberately left out and why, so the user can see them
/// in the checkpoint manifest.
#[derive(Debug, Default)]
pub struct CollectedFiles {
    pub files: Vec<PathBuf>,
    /// Rel paths of symlinks whose canonical target escapes the workspace.
    pub skipped_symlinks: Vec<String>,
    /// Rel paths of files matching [`SECRET_FILE_PATTERNS`].
    pub skipped_secrets: Vec<String>,
}

/// Collect the files in a workspace that belong in a checkpoint.
///
/// Symlinks are resolved with `symlink_metadata` (never `is_dir` /
/// `is_file`, which follow links): a symlink whose canonical target
/// escapes the workspace root is skipped and recorded in
/// `skipped_symlinks` — its target's contents are never copied, so
/// e.g. a link to `~/.ssh` cannot leak private-key material into the
/// plaintext checkpoint dir. A symlink pointing inside the workspace
/// may be followed. Broken symlinks are skipped the same way.
/// Secret files (see [`SECRET_FILE_PATTERNS`]) are skipped and
/// recorded in `skipped_secrets`. Directories already visited
/// (by canonical path) are not traversed again, so a symlinked
/// directory cannot create a traversal cycle.
pub fn collect_files_with_report(workspace: &Path) -> CollectedFiles {
    let mut out = CollectedFiles::default();
    let workspace_canonical =
        fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let mut visited: HashSet<PathBuf> = HashSet::new();
    visited.insert(workspace_canonical.clone());
    let mut stack = vec![workspace.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(rel) = p.strip_prefix(workspace) else {
                continue;
            };
            if is_skipped(rel) {
                continue;
            }
            let Ok(md) = fs::symlink_metadata(&p) else {
                continue;
            };
            let rel_str = rel.to_string_lossy().to_string();
            let ft = md.file_type();
            if ft.is_symlink() {
                let Ok(canonical) = fs::canonicalize(&p) else {
                    out.skipped_symlinks.push(rel_str);
                    continue;
                };
                if !canonical.starts_with(&workspace_canonical) {
                    out.skipped_symlinks.push(rel_str);
                    continue;
                }
                if canonical.is_dir() {
                    if visited.insert(canonical) {
                        stack.push(p);
                    }
                } else if canonical.is_file() {
                    // Check the target name too: an innocent link name
                    // must not smuggle a secret file into the snapshot.
                    if is_secret_file(&p) || is_secret_file(&canonical) {
                        out.skipped_secrets.push(rel_str);
                    } else {
                        out.files.push(p);
                    }
                }
                // Other target types (sockets, devices, ...) are skipped.
            } else if ft.is_dir() {
                let canonical = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
                if visited.insert(canonical) {
                    stack.push(p);
                }
            } else if ft.is_file() {
                if is_secret_file(&p) {
                    out.skipped_secrets.push(rel_str);
                } else {
                    out.files.push(p);
                }
            }
            // Other file types are skipped.
        }
    }
    out.files.sort();
    out.skipped_symlinks.sort();
    out.skipped_secrets.sort();
    out
}

/// Collect the files in a workspace that belong in a checkpoint.
/// See [`collect_files_with_report`] for the symlink/secret rules;
/// this wrapper keeps the simple call sites working.
pub fn collect_files(workspace: &Path) -> Vec<PathBuf> {
    collect_files_with_report(workspace).files
}

fn git_head(workspace: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["-C", &workspace.to_string_lossy(), "rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub struct CheckpointStore {
    dir: PathBuf,
}

impl CheckpointStore {
    pub fn new(data_dir: &Path) -> Result<Self> {
        let dir = data_dir.join("checkpoints");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Create a checkpoint of the workspace right now.
    pub fn create(
        &self,
        workspace: &Path,
        label: &str,
        session_id: Option<&str>,
    ) -> Result<Checkpoint> {
        if !workspace.is_dir() {
            return Err(anyhow!(
                "workspace {} is not a directory; refusing an empty checkpoint",
                workspace.display()
            ));
        }
        // create_dir (not create_dir_all) so an id collision can
        // never merge into / overwrite an existing checkpoint.
        let mut id = new_id();
        let mut ckpt_dir = self.dir.join(&id);
        for _ in 0..16 {
            match fs::create_dir(&ckpt_dir) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    id = new_id();
                    ckpt_dir = self.dir.join(&id);
                }
                Err(e) => return Err(e.into()),
            }
        }
        let files_dir = ckpt_dir.join("files");
        fs::create_dir_all(&files_dir)?;
        let mut files = Vec::new();
        let collected = collect_files_with_report(workspace);
        for path in collected.files {
            let rel = path.strip_prefix(workspace).unwrap_or(&path);
            let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let dest = files_dir.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, &bytes)?;
            files.push(SnapshotFile {
                rel_path: rel.to_string_lossy().to_string(),
                checksum: checksum(&bytes),
                size: bytes.len() as u64,
            });
        }
        let ckpt = Checkpoint {
            id: id.clone(),
            label: label.to_string(),
            created_unix: now_unix(),
            session_id: session_id.map(|s| s.to_string()),
            git_head: git_head(workspace),
            files,
            skipped_symlinks: collected.skipped_symlinks,
            skipped_secrets: collected.skipped_secrets,
        };
        fs::write(
            ckpt_dir.join("manifest.json"),
            serde_json::to_string_pretty(&ckpt)?,
        )?;
        Ok(ckpt)
    }

    pub fn get(&self, id: &str) -> Result<Checkpoint> {
        validate_checkpoint_id(id)?;
        let manifest = self.dir.join(id).join("manifest.json");
        let text = fs::read_to_string(&manifest)
            .with_context(|| format!("no checkpoint with id {}", id))?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn list(&self) -> Vec<Checkpoint> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return out;
        };
        for entry in entries.flatten() {
            if let Ok(ckpt) = self.get(&entry.file_name().to_string_lossy()) {
                out.push(ckpt);
            }
        }
        out.sort_by_key(|c| c.created_unix);
        out
    }

    pub fn latest(&self) -> Option<Checkpoint> {
        self.list().into_iter().last()
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        validate_checkpoint_id(id)?;
        let dir = self.dir.join(id);
        if !dir.exists() {
            return Err(anyhow!("no checkpoint with id {}", id));
        }
        if fs::symlink_metadata(&dir)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(anyhow!(
                "checkpoint {} is a symlink; refusing to delete through it",
                id
            ));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// Restore the workspace to a checkpoint: snapshotted files are
    /// written back (checksum-verified), and files that did not exist
    /// at checkpoint time are removed. `.git` is never touched.
    pub fn restore(&self, workspace: &Path, id: &str) -> Result<RestoreReport> {
        validate_checkpoint_id(id)?;
        let ckpt = self.get(id)?;
        // Defense in depth: validate every manifest rel_path before
        // touching the workspace, so a tampered manifest cannot write
        // outside it — and cannot partially restore first.
        for f in &ckpt.files {
            validate_rel_path(&f.rel_path)?;
        }
        let files_dir = self.dir.join(id).join("files");
        // Pre-validate EVERYTHING before mutating the workspace: a
        // corrupt/missing checkpoint file, a symlinked destination
        // parent, or a directory where a file belongs must abort
        // with the workspace untouched — not after newer files have
        // already been deleted.
        let mut preloaded: Vec<Vec<u8>> = Vec::with_capacity(ckpt.files.len());
        for f in &ckpt.files {
            let src = files_dir.join(&f.rel_path);
            if let Ok(md) = fs::symlink_metadata(&src) {
                if md.file_type().is_symlink() || !md.is_file() {
                    return Err(anyhow!(
                        "checkpoint {} is corrupt: {} is not a regular file",
                        id,
                        f.rel_path
                    ));
                }
            }
            let bytes = fs::read(&src)
                .with_context(|| format!("checkpoint file missing: {}", f.rel_path))?;
            if bytes.len() as u64 != f.size || checksum(&bytes) != f.checksum {
                return Err(anyhow!(
                    "checkpoint {} is corrupt: {} checksum mismatch",
                    id,
                    f.rel_path
                ));
            }
            // Destination parents must not be symlinks (a planted
            // `sub -> /outside` would redirect the write out).
            let mut cur = workspace.to_path_buf();
            let rel = Path::new(&f.rel_path);
            if let Some(parent) = rel.parent() {
                for comp in parent.components() {
                    cur.push(comp.as_os_str());
                    if let Ok(md) = fs::symlink_metadata(&cur) {
                        if md.file_type().is_symlink() {
                            return Err(anyhow!(
                                "refusing to restore {}: parent {} is a symlink",
                                f.rel_path,
                                cur.display()
                            ));
                        }
                        if !md.is_dir() {
                            return Err(anyhow!(
                                "refusing to restore {}: parent {} is not a directory",
                                f.rel_path,
                                cur.display()
                            ));
                        }
                    }
                }
            }
            let dest = workspace.join(&f.rel_path);
            if dest.is_dir()
                && !fs::symlink_metadata(&dest)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
            {
                return Err(anyhow!(
                    "refusing to restore {}: a directory is in the way",
                    f.rel_path
                ));
            }
            preloaded.push(bytes);
        }
        // Remove files created after the checkpoint (anything in the
        // workspace that is not in the snapshot and not skipped).
        let mut removed = 0usize;
        let current = collect_files(workspace);
        let snapshotted: std::collections::HashSet<&str> =
            ckpt.files.iter().map(|f| f.rel_path.as_str()).collect();
        for path in &current {
            let rel = path.strip_prefix(workspace).unwrap_or(path);
            if !snapshotted.contains(rel.to_string_lossy().as_ref()) {
                fs::remove_file(path)?;
                removed += 1;
            }
        }
        // Write snapshotted files back, verifying checksums.
        let mut restored = 0usize;
        for (f, bytes) in ckpt.files.iter().zip(preloaded.iter()) {
            let dest = workspace.join(&f.rel_path);
            // Never write through a symlink at the destination: a
            // link planted in the workspace could redirect the write
            // outside it. Remove the link and write a regular file.
            if let Ok(md) = fs::symlink_metadata(&dest) {
                if md.file_type().is_symlink() {
                    fs::remove_file(&dest)?;
                }
            }
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, bytes)?;
            restored += 1;
        }
        // Remove directories left empty by the removal above.
        remove_empty_dirs(workspace);
        Ok(RestoreReport {
            checkpoint_id: id.to_string(),
            files_restored: restored,
            files_removed: removed,
            git_head: ckpt.git_head.clone(),
        })
    }
}

fn remove_empty_dirs(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        // Never follow symlinks: descending into a linked directory
        // could prune directories outside the workspace.
        let Ok(md) = fs::symlink_metadata(&p) else {
            continue;
        };
        if md.file_type().is_symlink() || !md.is_dir() {
            continue;
        }
        {
            let name = entry.file_name().to_string_lossy().to_string();
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            remove_empty_dirs(&p);
            let _ = fs::remove_dir(&p); // succeeds only when empty
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    fn tmp_dirs() -> (PathBuf, PathBuf) {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "dream-ckpt-test-{}-{}-{}",
            std::process::id(),
            nanos,
            n
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        (ws, base.join("data"))
    }

    #[test]
    fn checksum_detects_a_changed_byte() {
        assert_eq!(checksum(b"hello"), checksum(b"hello"));
        assert_ne!(checksum(b"hello"), checksum(b"hellp"));
        assert_ne!(checksum(b""), checksum(b"x"));
    }

    #[test]
    fn checkpoint_restore_brings_back_original_content() {
        let (ws, data) = tmp_dirs();
        fs::write(ws.join("notes.txt"), "original").unwrap();
        fs::create_dir_all(ws.join("sub")).unwrap();
        fs::write(ws.join("sub/code.rs"), "fn main() {}").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "before change", None).unwrap();
        assert_eq!(ckpt.files.len(), 2);
        // The "bad change": overwrite one file, delete another, add a third.
        fs::write(ws.join("notes.txt"), "RUINED").unwrap();
        fs::remove_file(ws.join("sub/code.rs")).unwrap();
        fs::write(ws.join("junk.txt"), "junk").unwrap();
        let report = store.restore(&ws, &ckpt.id).unwrap();
        assert_eq!(report.files_restored, 2);
        assert_eq!(report.files_removed, 1);
        assert_eq!(
            fs::read_to_string(ws.join("notes.txt")).unwrap(),
            "original"
        );
        assert_eq!(
            fs::read_to_string(ws.join("sub/code.rs")).unwrap(),
            "fn main() {}"
        );
        assert!(!ws.join("junk.txt").exists());
    }

    #[test]
    fn checkpoint_skips_git_target_and_node_modules() {
        let (ws, data) = tmp_dirs();
        fs::create_dir_all(ws.join(".git")).unwrap();
        fs::write(ws.join(".git/config"), "git").unwrap();
        fs::create_dir_all(ws.join("target/debug")).unwrap();
        fs::write(ws.join("target/debug/binary"), "big").unwrap();
        fs::write(ws.join("keep.txt"), "keep").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        assert_eq!(ckpt.files.len(), 1);
        assert_eq!(ckpt.files[0].rel_path, "keep.txt");
        // Restore must not touch .git.
        fs::write(ws.join("keep.txt"), "changed").unwrap();
        store.restore(&ws, &ckpt.id).unwrap();
        assert_eq!(fs::read_to_string(ws.join("keep.txt")).unwrap(), "keep");
        assert_eq!(fs::read_to_string(ws.join(".git/config")).unwrap(), "git");
    }

    #[test]
    fn checkpoint_records_git_head_when_in_a_repo() {
        let (ws, data) = tmp_dirs();
        fs::write(ws.join("a.txt"), "a").unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&ws)
            .status()
            .unwrap();
        std::process::Command::new("git")
            .args(["-C", &ws.to_string_lossy(), "add", "."])
            .status()
            .unwrap();
        std::process::Command::new("git")
            .args([
                "-C",
                &ws.to_string_lossy(),
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-qm",
                "init",
            ])
            .status()
            .unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "repo", None).unwrap();
        assert!(ckpt.git_head.is_some());
        assert_eq!(ckpt.git_head.unwrap().len(), 40);
    }

    #[test]
    fn list_orders_by_creation_and_latest_works() {
        let (ws, data) = tmp_dirs();
        fs::write(ws.join("a.txt"), "a").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let first = store.create(&ws, "first", None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let second = store.create(&ws, "second", None).unwrap();
        let list = store.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, first.id);
        assert_eq!(store.latest().unwrap().id, second.id);
    }

    #[test]
    fn restore_of_unknown_id_errors() {
        let (_ws, data) = tmp_dirs();
        let store = CheckpointStore::new(&data).unwrap();
        assert!(store.restore(&_ws, "ckpt-nope").is_err());
        assert!(store.delete("ckpt-nope").is_err());
    }

    #[test]
    fn validate_checkpoint_id_accepts_generated_and_rejects_traversal() {
        assert!(validate_checkpoint_id(&new_id()).is_ok());
        for bad in [
            "../..",
            "..",
            "ckpt-nope",
            "ckpt-123",
            "ckpt-123-XYZ",
            "ckpt-123-abc-def",
            "ckpt--abc",
            "ckpt-12a-abc",
            "",
            "/etc/passwd",
            "ckpt-123-ABCDEF",
        ] {
            assert!(validate_checkpoint_id(bad).is_err(), "id {bad} accepted");
        }
        assert!(validate_rel_path("a/b.txt").is_ok());
        assert!(validate_rel_path("../evil.txt").is_err());
        assert!(validate_rel_path("a/../../evil.txt").is_err());
        assert!(validate_rel_path("/tmp/evil.txt").is_err());
        assert!(validate_rel_path("").is_err());
    }

    #[test]
    fn symlink_to_outside_file_is_not_copied() {
        let (ws, data) = tmp_dirs();
        let base = ws.parent().unwrap().to_path_buf();
        let outside = base.join("outside-secret.txt");
        fs::write(&outside, "TOP-SECRET-OUTSIDE").unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("link.txt")).unwrap();
        fs::write(ws.join("keep.txt"), "keep").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        assert_eq!(ckpt.files.len(), 1);
        assert_eq!(ckpt.files[0].rel_path, "keep.txt");
        assert_eq!(ckpt.skipped_symlinks, vec!["link.txt".to_string()]);
        let ckpt_files = data.join("checkpoints").join(&ckpt.id).join("files");
        assert!(!ckpt_files.join("link.txt").exists());
        // No copy of the outside contents anywhere in the checkpoint.
        let manifest = fs::read_to_string(
            data.join("checkpoints")
                .join(&ckpt.id)
                .join("manifest.json"),
        )
        .unwrap();
        assert!(!manifest.contains("TOP-SECRET-OUTSIDE"));
    }

    #[test]
    fn symlink_to_inside_file_may_be_followed() {
        let (ws, data) = tmp_dirs();
        fs::write(ws.join("real.txt"), "inside").unwrap();
        std::os::unix::fs::symlink(ws.join("real.txt"), ws.join("alias.txt")).unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        assert_eq!(ckpt.files.len(), 2);
        assert!(ckpt.skipped_symlinks.is_empty());
        let stored = fs::read_to_string(
            data.join("checkpoints")
                .join(&ckpt.id)
                .join("files")
                .join("alias.txt"),
        )
        .unwrap();
        assert_eq!(stored, "inside");
    }

    #[test]
    fn symlink_to_outside_dir_not_traversed_and_restore_keeps_outside_files() {
        let (ws, data) = tmp_dirs();
        let base = ws.parent().unwrap().to_path_buf();
        let outside_dir = base.join("outside-dir");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("secret.txt"), "OUTSIDE-DATA").unwrap();
        std::os::unix::fs::symlink(&outside_dir, ws.join("linkdir")).unwrap();
        fs::write(ws.join("keep.txt"), "keep").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        assert_eq!(ckpt.files.len(), 1);
        assert_eq!(ckpt.files[0].rel_path, "keep.txt");
        assert_eq!(ckpt.skipped_symlinks, vec!["linkdir".to_string()]);
        // Restore's removal pass must not delete the outside file
        // reached through the link, and the link itself stays.
        fs::write(ws.join("junk.txt"), "junk").unwrap();
        store.restore(&ws, &ckpt.id).unwrap();
        assert_eq!(
            fs::read_to_string(outside_dir.join("secret.txt")).unwrap(),
            "OUTSIDE-DATA"
        );
        assert!(ws.join("linkdir").exists());
        assert!(!ws.join("junk.txt").exists());
    }

    #[test]
    fn secret_files_are_excluded_and_recorded() {
        let (ws, data) = tmp_dirs();
        let secrets = [
            ".env",
            ".env.local",
            "id_rsa",
            "id_ed25519",
            "server.pem",
            "server.key",
            "cert.p12",
            "cert.pfx",
            "aws_credentials.json",
            "mysecret.txt",
            ".netrc",
            "vault.kdbx",
        ];
        for name in secrets {
            fs::write(ws.join(name), "SECRET-CONTENT").unwrap();
        }
        fs::write(ws.join("keep.txt"), "keep").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        assert_eq!(ckpt.files.len(), 1);
        assert_eq!(ckpt.files[0].rel_path, "keep.txt");
        assert_eq!(ckpt.skipped_secrets.len(), secrets.len());
        for name in secrets {
            assert!(
                ckpt.skipped_secrets.contains(&name.to_string()),
                "{name} not recorded"
            );
        }
        let ckpt_files = data.join("checkpoints").join(&ckpt.id).join("files");
        for name in secrets {
            assert!(
                !ckpt_files.join(name).exists(),
                "{name} copied into checkpoint"
            );
        }
        let manifest = fs::read_to_string(
            data.join("checkpoints")
                .join(&ckpt.id)
                .join("manifest.json"),
        )
        .unwrap();
        assert!(!manifest.contains("SECRET-CONTENT"));
    }

    #[test]
    fn delete_and_restore_reject_traversal_ids_without_touching_outside() {
        let (ws, data) = tmp_dirs();
        let base = ws.parent().unwrap().to_path_buf();
        let sentinel = base.join("sentinel.txt");
        fs::write(&sentinel, "do not delete").unwrap();
        fs::write(ws.join("a.txt"), "a").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        assert!(store.get("../..").is_err());
        assert!(store.delete("../..").is_err());
        assert!(store.restore(&ws, "../..").is_err());
        assert!(store.delete("..").is_err());
        assert!(store.restore(&ws, "ckpt-nope").is_err());
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "do not delete");
        assert!(base.exists());
        assert!(data.join("checkpoints").join(&ckpt.id).exists());
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "a");
    }

    #[test]
    fn tampered_manifest_rel_path_is_refused() {
        let (ws, data) = tmp_dirs();
        let base = ws.parent().unwrap().to_path_buf();
        fs::write(ws.join("a.txt"), "good").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let mut ckpt = store.create(&ws, "x", None).unwrap();
        ckpt.files[0].rel_path = "../evil.txt".to_string();
        fs::write(
            data.join("checkpoints")
                .join(&ckpt.id)
                .join("manifest.json"),
            serde_json::to_string_pretty(&ckpt).unwrap(),
        )
        .unwrap();
        let err = store.restore(&ws, &ckpt.id).unwrap_err();
        assert!(err.to_string().contains("escapes workspace"));
        assert!(!base.join("evil.txt").exists());
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "good");
    }

    #[test]
    fn restore_does_not_write_through_destination_symlink() {
        let (ws, data) = tmp_dirs();
        let base = ws.parent().unwrap().to_path_buf();
        let outside = base.join("outside-target.txt");
        fs::write(&outside, "OUTSIDE-ORIGINAL").unwrap();
        fs::write(ws.join("a.txt"), "good").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        // Plant a symlink at the destination before restoring.
        fs::remove_file(ws.join("a.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("a.txt")).unwrap();
        store.restore(&ws, &ckpt.id).unwrap();
        assert_eq!(fs::read_to_string(&outside).unwrap(), "OUTSIDE-ORIGINAL");
        // The destination is now a regular file with restored content.
        assert!(!fs::symlink_metadata(ws.join("a.txt"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "good");
    }

    #[test]
    fn corrupted_checkpoint_is_detected_not_restored() {
        let (ws, data) = tmp_dirs();
        fs::write(ws.join("a.txt"), "good").unwrap();
        let store = CheckpointStore::new(&data).unwrap();
        let ckpt = store.create(&ws, "x", None).unwrap();
        // Tamper with the stored snapshot.
        fs::write(
            data.join("checkpoints")
                .join(&ckpt.id)
                .join("files")
                .join("a.txt"),
            "tampered",
        )
        .unwrap();
        fs::write(ws.join("a.txt"), "changed").unwrap();
        let err = store.restore(&ws, &ckpt.id).unwrap_err();
        assert!(err.to_string().contains("corrupt"));
        // The workspace file was not overwritten with tampered content.
        assert_eq!(fs::read_to_string(ws.join("a.txt")).unwrap(), "changed");
    }
}
