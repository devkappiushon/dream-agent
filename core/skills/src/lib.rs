//! `dream-skills` — Core: the local-first skill marketplace (Phase 5).
//!
//! A skill is a Lua script with a manifest declared in header
//! comments. The marketplace is **local-first**: there is no online
//! store. Skills are installed from a local path (a file you wrote,
//! a file from the shipped `skills/` directory, or a file a teammate
//! shared with you). The registry lives in `<data-dir>/skills/`:
//!
//! ```text
//! skills/
//!   registry.json        # installed manifests + ratings
//!   installed/<name>.lua # the skill files
//! ```
//!
//! Every install is validated before it is registered:
//!
//! * the manifest must parse (`-- @skill`, `-- @version`,
//!   `-- @author`, `-- @description`, `-- @capability`, `-- @depends`);
//! * the skill must pass `dream-lua`'s loader validation — only the
//!   allowed capabilities (`list_files`, `read_file`, `calculator`)
//!   are permitted, so a skill can never smuggle in network, process
//!   or write access;
//! * `dream skill test` runs the skill in a scratch workspace and
//!   requires a `success: true` result before you trust it.
//!
//! Ratings are stored locally (there is no central rating authority).
//! Recommendations are simple keyword matching between the goal and
//! the skill's name/description — honest, transparent, and labelled
//! as such in the CLI output.

use anyhow::{anyhow, Result};
use dream_lua::{ExecutionContext, LuaExecutor, LuaLoader, LuaSkill};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillManifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub capabilities: Vec<String>,
    pub dependencies: Vec<String>,
    /// File name of the installed skill, e.g. `project_inspector.lua`.
    pub entry: String,
    /// Local average rating (0.0 = unrated).
    pub rating: f32,
    pub ratings_count: u32,
}

impl SkillManifest {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            version: "0.1.0".to_string(),
            description: String::new(),
            author: "unknown".to_string(),
            capabilities: Vec::new(),
            dependencies: Vec::new(),
            entry: format!("{}.lua", name),
            rating: 0.0,
            ratings_count: 0,
        }
    }
}

/// Skill names are file stems under `installed/`: only ASCII
/// alphanumerics, `-` and `_`. Anything else (notably `/`, `\` and
/// `.`) would let a crafted name escape the skills directory when
/// it is joined into `installed_path` (m4: skill name traversal).
pub fn validate_skill_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(anyhow!("skill name is empty"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(anyhow!(
            "invalid skill name '{name}': use only letters, digits, '-' and '_'"
        ));
    }
    Ok(())
}

/// Parse a skill manifest from a Lua source file's header comments.
pub fn parse_manifest(path: &Path, source: &str) -> Result<SkillManifest> {
    // Reuse the loader's validation: name, execute function, and
    // capability allowlist are all checked here.
    let skill = LuaLoader::parse(path, source)?;
    // The loader only rejects an empty name; a name like `../evil`
    // would escape `installed/` on install, so validate the shape.
    validate_skill_name(&skill.name)?;
    let mut manifest = SkillManifest::new(&skill.name);
    manifest.description = skill.description.clone();
    manifest.capabilities = skill.capabilities.clone();
    manifest.entry = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{}.lua", skill.name));
    for line in source.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("-- @version ") {
            manifest.version = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("-- @author ") {
            manifest.author = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("-- @depends ") {
            manifest.dependencies.push(rest.trim().to_string());
        }
    }
    if manifest.version.is_empty() {
        manifest.version = "0.1.0".to_string();
    }
    Ok(manifest)
}

/// Parse the manifests of every `.lua` file in a directory (the
/// shipped `skills/` directory, for example). Files that fail to
/// parse are skipped, not fatal — the caller can inspect them with
/// `dream skill install` to see the error.
pub fn list_bundled(dir: &Path) -> Vec<SkillManifest> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.extension().is_none_or(|e| e != "lua") {
            continue;
        }
        if let Ok(source) = std::fs::read_to_string(&path) {
            if let Ok(manifest) = parse_manifest(&path, &source) {
                out.push(manifest);
            }
        }
    }
    out
}

pub struct SkillRegistry {
    dir: PathBuf,
}

impl SkillRegistry {
    /// `dir` is `<data-dir>/skills`. Created if missing.
    pub fn new(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir.join("installed"))
            .map_err(|e| anyhow!("cannot create skills dir {}: {}", dir.display(), e))?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    fn registry_path(&self) -> PathBuf {
        self.dir.join("registry.json")
    }

    fn installed_path(&self, name: &str) -> PathBuf {
        self.dir.join("installed").join(format!("{}.lua", name))
    }

    fn load_registry(&self) -> HashMap<String, SkillManifest> {
        self.load_registry_checked().unwrap_or_default()
    }

    /// Missing file = empty registry; a corrupt file is an error.
    /// Mutating paths use this so a corrupt registry is never
    /// silently overwritten (losing every registration).
    fn load_registry_checked(&self) -> Result<HashMap<String, SkillManifest>> {
        match std::fs::read_to_string(self.registry_path()) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                anyhow!(
                    "skill registry {} is corrupt: {e}",
                    self.registry_path().display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(e) => Err(e.into()),
        }
    }

    fn save_registry(&self, registry: &HashMap<String, SkillManifest>) -> Result<()> {
        let text = serde_json::to_string_pretty(registry)?;
        // Atomic replace: a crash mid-write must not corrupt it.
        let tmp = self
            .dir
            .join(format!(".registry.json.tmp-{}", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, self.registry_path())?;
        Ok(())
    }

    /// Install a skill from a local `.lua` file. Validates first,
    /// copies second, registers last — a failed validation installs
    /// nothing.
    pub fn install(&self, path: &Path) -> Result<SkillManifest> {
        let source = std::fs::read_to_string(path)
            .map_err(|e| anyhow!("cannot read skill {}: {}", path.display(), e))?;
        let mut manifest = parse_manifest(path, &source)?;
        // Preserve an existing rating across reinstalls.
        let mut registry = self.load_registry_checked()?;
        if let Some(old) = registry.get(&manifest.name) {
            manifest.rating = old.rating;
            manifest.ratings_count = old.ratings_count;
        }
        let dest = self.installed_path(&manifest.name);
        std::fs::write(&dest, &source)?;
        manifest.entry = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("{}.lua", manifest.name));
        registry.insert(manifest.name.clone(), manifest.clone());
        self.save_registry(&registry)?;
        Ok(manifest)
    }

    pub fn uninstall(&self, name: &str) -> Result<()> {
        validate_skill_name(name)?;
        let mut registry = self.load_registry_checked()?;
        if registry.remove(name).is_none() {
            return Err(anyhow!("skill '{}' is not installed", name));
        }
        let _ = std::fs::remove_file(self.installed_path(name));
        self.save_registry(&registry)?;
        Ok(())
    }

    pub fn list(&self) -> Vec<SkillManifest> {
        let mut out: Vec<_> = self.load_registry().into_values().collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn info(&self, name: &str) -> Result<SkillManifest> {
        validate_skill_name(name)?;
        self.load_registry()
            .remove(name)
            .ok_or_else(|| anyhow!("skill '{}' is not installed", name))
    }

    /// Case-insensitive substring search over name, description and
    /// author (installed skills only).
    pub fn search(&self, query: &str) -> Vec<SkillManifest> {
        let q = query.to_lowercase();
        self.list()
            .into_iter()
            .filter(|m| {
                m.name.to_lowercase().contains(&q)
                    || m.description.to_lowercase().contains(&q)
                    || m.author.to_lowercase().contains(&q)
            })
            .collect()
    }

    /// Rate a skill 1–5 stars. Ratings are local only.
    pub fn rate(&self, name: &str, stars: u32) -> Result<SkillManifest> {
        if !(1..=5).contains(&stars) {
            return Err(anyhow!("rating must be 1–5 stars, got {}", stars));
        }
        let mut registry = self.load_registry_checked()?;
        let manifest = registry
            .get_mut(name)
            .ok_or_else(|| anyhow!("skill '{}' is not installed", name))?;
        let n = manifest.ratings_count as f32;
        manifest.rating = (manifest.rating * n + stars as f32) / (n + 1.0);
        manifest.ratings_count += 1;
        let out = manifest.clone();
        self.save_registry(&registry)?;
        Ok(out)
    }

    /// Recommend skills for a goal by simple keyword overlap between
    /// the goal's words and each skill's name + description. Returns
    /// `(manifest, score)` best-first, score in 0..=1. This is
    /// keyword matching, not semantic understanding — the CLI says so.
    pub fn recommend(&self, goal: &str) -> Vec<(SkillManifest, f32)> {
        let words: Vec<String> = goal
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 2)
            .map(|w| w.to_string())
            .collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(SkillManifest, f32)> = self
            .list()
            .into_iter()
            .map(|m| {
                let haystack = format!("{} {}", m.name, m.description).to_lowercase();
                let hits = words
                    .iter()
                    .filter(|w| haystack.contains(w.as_str()))
                    .count();
                (m, hits as f32 / words.len() as f32)
            })
            .filter(|(_, score)| *score > 0.0)
            .collect();
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.name.cmp(&b.0.name))
        });
        scored
    }

    /// Run an installed skill for real, in `workspace`, and return
    /// its validated result.
    pub fn run(
        &self,
        name: &str,
        workspace: &Path,
        extra_context: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        validate_skill_name(name)?;
        // The registry is the trust record: a file dropped into
        // installed/ (or swapped after install to declare more
        // capabilities) must not run until it is (re)installed.
        let manifest = self.info(name)?;
        let path = self.installed_path(name);
        let installed_dir = self.dir.join("installed");
        let canon = path
            .canonicalize()
            .map_err(|_| anyhow!("skill '{}' is not installed (see `dream skill list`)", name))?;
        let dir_canon = installed_dir
            .canonicalize()
            .unwrap_or_else(|_| installed_dir.clone());
        if !canon.starts_with(&dir_canon) {
            return Err(anyhow!(
                "skill '{}' file escapes the installed directory via a symlink; refusing to run",
                name
            ));
        }
        let skill: LuaSkill = LuaLoader::load(&path)?;
        let mut declared = skill.capabilities.clone();
        declared.sort();
        let mut registered = manifest.capabilities.clone();
        registered.sort();
        if skill.name != name || declared != registered {
            return Err(anyhow!(
                "skill '{}' changed since install (name/capabilities differ from the registry); reinstall it to re-validate",
                name
            ));
        }
        LuaExecutor::execute(
            &skill,
            &ExecutionContext::new(workspace.to_path_buf()),
            extra_context,
        )
    }

    /// Test an installed skill: run it in a scratch workspace and
    /// require `success: true`. Returns the skill's result.
    pub fn test(&self, name: &str, workspace: &Path) -> Result<serde_json::Value> {
        self.run(name, workspace, &serde_json::json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const INSPECTOR: &str = r#"
-- @skill project_inspector
-- @description List the files in a project
-- @version 1.2.0
-- @author dream-team
-- @capability list_files
local skill = {}
skill.name = "project_inspector"
function skill.execute(context)
    local files = context.tools.list_files({ path = context.project_path })
    return { success = true, files = files }
end
return skill
"#;

    const SUMMARISER: &str = r#"
-- @skill file_summarizer
-- @description Summarise every file: line counts per file
-- @capability list_files
-- @capability read_file
local skill = {}
function skill.execute(context)
    return { success = true, files = 0 }
end
return skill
"#;

    struct TempDir {
        path: PathBuf,
    }
    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "dream-skills-test-{}-{}-{}",
                std::process::id(),
                tag,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .subsec_nanos()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
        fn file(&self, name: &str, content: &str) -> PathBuf {
            let p = self.path.join(name);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            let mut f = std::fs::File::create(&p).unwrap();
            f.write_all(content.as_bytes()).unwrap();
            p
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn registry() -> (TempDir, SkillRegistry) {
        let dir = TempDir::new("reg");
        let reg = SkillRegistry::new(&dir.path).unwrap();
        (dir, reg)
    }

    #[test]
    fn manifest_parses_header_comments() {
        let m = parse_manifest(Path::new("project_inspector.lua"), INSPECTOR).unwrap();
        assert_eq!(m.name, "project_inspector");
        assert_eq!(m.version, "1.2.0");
        assert_eq!(m.author, "dream-team");
        assert_eq!(m.capabilities, vec!["list_files"]);
    }

    #[test]
    fn install_list_and_uninstall_roundtrip() {
        let (dir, reg) = registry();
        let src = dir.file("project_inspector.lua", INSPECTOR);
        let m = reg.install(&src).unwrap();
        assert_eq!(m.name, "project_inspector");
        assert!(reg.installed_path("project_inspector").exists());
        assert_eq!(reg.list().len(), 1);
        assert_eq!(reg.info("project_inspector").unwrap().version, "1.2.0");
        reg.uninstall("project_inspector").unwrap();
        assert!(reg.list().is_empty());
        assert!(reg.uninstall("project_inspector").is_err());
    }

    #[test]
    fn install_rejects_a_skill_with_a_forbidden_capability() {
        let (dir, reg) = registry();
        let evil = INSPECTOR.replace("-- @capability list_files", "-- @capability network");
        let src = dir.file("evil.lua", &evil);
        assert!(reg.install(&src).is_err());
        assert!(reg.list().is_empty());
        assert!(!reg.installed_path("project_inspector").exists());
    }

    #[test]
    fn search_is_case_insensitive() {
        let (dir, reg) = registry();
        reg.install(&dir.file("a.lua", INSPECTOR)).unwrap();
        reg.install(&dir.file("b.lua", SUMMARISER)).unwrap();
        assert_eq!(reg.search("INSPECTOR").len(), 1);
        assert_eq!(reg.search("file").len(), 2);
        assert_eq!(reg.search("zzz").len(), 0);
    }

    #[test]
    fn rating_averages_locally() {
        let (dir, reg) = registry();
        reg.install(&dir.file("a.lua", INSPECTOR)).unwrap();
        let m = reg.rate("project_inspector", 5).unwrap();
        assert_eq!(m.rating, 5.0);
        assert_eq!(m.ratings_count, 1);
        let m = reg.rate("project_inspector", 3).unwrap();
        assert_eq!(m.rating, 4.0);
        assert_eq!(m.ratings_count, 2);
        assert!(reg.rate("project_inspector", 0).is_err());
        assert!(reg.rate("project_inspector", 6).is_err());
    }

    #[test]
    fn recommend_matches_goal_keywords() {
        let (dir, reg) = registry();
        reg.install(&dir.file("a.lua", INSPECTOR)).unwrap();
        reg.install(&dir.file("b.lua", SUMMARISER)).unwrap();
        let recs = reg.recommend("summarise every file");
        assert!(!recs.is_empty());
        assert_eq!(recs[0].0.name, "file_summarizer");
        assert!(reg.recommend("buy groceries").is_empty());
    }

    #[test]
    fn traversal_skill_names_are_rejected() {
        // m4: a crafted name must not escape `installed/`.
        let (dir, reg) = registry();
        for bad in [
            "../evil",
            "..\\evil",
            "a/b",
            "a.b",
            "",
            "has space",
            "semi;colon",
        ] {
            assert!(validate_skill_name(bad).is_err(), "{bad}");
            assert!(reg.run(bad, &dir.path, &serde_json::json!({})).is_err());
            assert!(reg.uninstall(bad).is_err());
            assert!(reg.info(bad).is_err());
        }
        // A traversal name inside a skill file is rejected on install.
        let evil = INSPECTOR.replace("project_inspector", "../evil");
        let src = dir.file("evil.lua", &evil);
        assert!(reg.install(&src).is_err());
        assert!(reg.list().is_empty());
        // A normal name still works.
        assert!(validate_skill_name("project_inspector").is_ok());
        assert!(validate_skill_name("my-skill_2").is_ok());
    }

    #[test]
    fn test_runs_the_skill_in_a_scratch_workspace() {
        let (dir, reg) = registry();
        reg.install(&dir.file("a.lua", INSPECTOR)).unwrap();
        let ws = TempDir::new("ws");
        ws.file("hello.txt", "hi");
        let out = reg.test("project_inspector", &ws.path).unwrap();
        assert_eq!(out["success"], true);
        assert!(out["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "hello.txt"));
    }

    #[test]
    fn run_fails_for_a_skill_that_is_not_installed() {
        let (_dir, reg) = registry();
        let ws = TempDir::new("ws");
        assert!(reg.run("nope", &ws.path, &serde_json::json!({})).is_err());
    }

    #[test]
    fn list_bundled_finds_the_shipped_skills() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
        let bundled = list_bundled(&dir);
        let names: Vec<_> = bundled.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"project_inspector"));
        assert!(names.contains(&"file_summarizer"));
        assert!(names.contains(&"todo_scanner"));
        assert!(names.contains(&"workspace_stats"));
    }
}
