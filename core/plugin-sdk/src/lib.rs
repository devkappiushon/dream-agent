//! `dream-plugin-sdk` — Core: the plugin development SDK (Phase 5).
//!
//! There are three ways to extend Dream Agent, all documented in
//! `docs/PLUGINS.md`:
//!
//! 1. **Rust plugins** — implement [`DreamPlugin`] and register it
//!    with [`PluginRegistry`]. Used by built-in plugins and by
//!    developers embedding Dream Agent as a library.
//! 2. **Lua skills** — a Lua script with a manifest (see
//!    `dream-skills`). [`LuaPlugin`] adapts one into a `DreamPlugin`.
//! 3. **WASM plugins** — a `.wasm` module following the ABI in
//!    `docs/WASM.md`. [`WasmPluginAdapter`] adapts one into a
//!    `DreamPlugin`.
//!
//! Every plugin declares its capabilities up front, and the engine
//! only calls it with a [`PluginContext`] (workspace + project path).
//! Plugins never receive direct filesystem, process or network
//! access — Rust plugins run in-process (they are trusted code, like
//! any Rust dependency), Lua and WASM plugins run sandboxed.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a plugin may touch. No credentials, no network, no ambient
/// authority — just the workspace and project paths.
#[derive(Debug, Clone)]
pub struct PluginContext {
    pub workspace_root: PathBuf,
    pub project_path: PathBuf,
}

impl PluginContext {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            project_path: workspace_root.clone(),
            workspace_root,
        }
    }
}

/// A Rust plugin. Implement this trait, register the plugin, and the
/// agent can call it by name.
pub trait DreamPlugin: Send + Sync {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    /// Capabilities this plugin uses, e.g. `["calculator"]`.
    fn capabilities(&self) -> &[&str];
    /// Run the plugin. `input` is JSON; the return value must be JSON.
    fn execute(&self, ctx: &PluginContext, input: Value) -> Result<Value>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub kind: String,
}

pub struct PluginRegistry {
    plugins: HashMap<String, Box<dyn DreamPlugin>>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self {
            plugins: HashMap::new(),
        }
    }

    pub fn register(&mut self, plugin: Box<dyn DreamPlugin>) {
        self.plugins.insert(plugin.name().to_string(), plugin);
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        let mut out: Vec<_> = self
            .plugins
            .values()
            .map(|p| PluginInfo {
                name: p.name().to_string(),
                version: p.version().to_string(),
                capabilities: p.capabilities().iter().map(|s| s.to_string()).collect(),
                kind: "rust".to_string(),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn run(&self, name: &str, ctx: &PluginContext, input: Value) -> Result<Value> {
        let plugin = self
            .plugins
            .get(name)
            .ok_or_else(|| anyhow!("no plugin named '{}' is registered", name))?;
        plugin.execute(ctx, input)
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// The example built-in Rust plugin: evaluates an arithmetic
/// expression (the same tested parser as the `calculator` tool).
pub struct CalculatorPlugin;

impl DreamPlugin for CalculatorPlugin {
    fn name(&self) -> &str {
        "calculator"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn capabilities(&self) -> &[&str] {
        &["calculator"]
    }

    fn execute(&self, _ctx: &PluginContext, input: Value) -> Result<Value> {
        let expr = input["expression"]
            .as_str()
            .ok_or_else(|| anyhow!("calculator plugin needs {{\"expression\": \"...\"}}"))?;
        let value = dream_tools::calc::evaluate(expr).map_err(|e| anyhow!(e))?;
        Ok(serde_json::json!({ "result": value }))
    }
}

/// A Lua skill adapted into a [`DreamPlugin`]. Execution goes through
/// the sandboxed `dream-lua` executor — the same limits apply.
pub struct LuaPlugin {
    pub skill_path: PathBuf,
}

impl LuaPlugin {
    pub fn new(skill_path: &Path) -> Self {
        Self {
            skill_path: skill_path.to_path_buf(),
        }
    }
}

impl DreamPlugin for LuaPlugin {
    fn name(&self) -> &str {
        "lua-skill"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn capabilities(&self) -> &[&str] {
        &["list_files", "read_file", "calculator"]
    }

    fn execute(&self, ctx: &PluginContext, input: Value) -> Result<Value> {
        let skill = dream_lua::LuaLoader::load(&self.skill_path)?;
        dream_lua::LuaExecutor::execute(
            &skill,
            &dream_lua::ExecutionContext::new(ctx.workspace_root.clone()),
            &input,
        )
    }
}

/// A WASM plugin adapted into a [`DreamPlugin`]. Input
/// `{"function": "add", "a": 2, "b": 3}` calls the exported
/// `(i32, i32) -> i32` function and returns `{"result": 5}`.
pub struct WasmPluginAdapter {
    pub wasm_path: PathBuf,
}

impl WasmPluginAdapter {
    pub fn new(wasm_path: &Path) -> Self {
        Self {
            wasm_path: wasm_path.to_path_buf(),
        }
    }
}

impl DreamPlugin for WasmPluginAdapter {
    fn name(&self) -> &str {
        "wasm-plugin"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn capabilities(&self) -> &[&str] {
        &["log"]
    }

    fn execute(&self, _ctx: &PluginContext, input: Value) -> Result<Value> {
        let func = input["function"].as_str().unwrap_or("add");
        let a = input["a"].as_i64().unwrap_or(0) as i32;
        let b = input["b"].as_i64().unwrap_or(0) as i32;
        let mut plugin = dream_wasm::WasmHost::load_file(&self.wasm_path)?;
        let result = plugin.run_i32(func, (a, b))?;
        Ok(serde_json::json!({ "result": result, "log": plugin.log }))
    }
}

/// Scaffold a new Lua-skill plugin under `plugins/<name>/`:
/// `skill.lua` (with manifest header), `README.md`, and a note on
/// how to install and test it. Returns the created directory.
pub fn scaffold_plugin(name: &str, plugins_dir: &Path) -> Result<PathBuf> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(anyhow!(
            "plugin name must be non-empty and use only letters, digits, '-' or '_'"
        ));
    }
    let dir = plugins_dir.join(name);
    if dir.exists() {
        return Err(anyhow!(
            "plugin '{}' already exists at {}",
            name,
            dir.display()
        ));
    }
    std::fs::create_dir_all(&dir)?;
    let skill = format!(
        r#"-- @skill {name}
-- @description Describe what your plugin does here
-- @version 0.1.0
-- @author you
-- @capability list_files
-- Dream Agent Lua skill plugin. It can only use the capabilities it
-- declares; see docs/SKILLS.md for the full list.
local skill = {{}}

skill.name = "{name}"

function skill.execute(context)
    local files = context.tools.list_files({{
        path = context.project_path
    }})
    return {{
        success = true,
        files = files
    }}
end

return skill
"#
    );
    std::fs::write(dir.join("skill.lua"), skill)?;
    std::fs::write(
        dir.join("README.md"),
        format!(
            "# {name}\n\nA Dream Agent Lua skill plugin.\n\nInstall and test it with:\n\n```sh\ndream skill install plugins/{name}/skill.lua\ndream skill test {name}\ndream skill run {name}\n```\n\nSee `docs/SKILLS.md` and `docs/PLUGINS.md`.\n"
        ),
    )?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn calculator_plugin_evaluates() {
        let mut registry = PluginRegistry::new();
        registry.register(Box::new(CalculatorPlugin));
        assert_eq!(registry.len(), 1);
        let ctx = PluginContext::new(PathBuf::from("."));
        let out = registry
            .run("calculator", &ctx, serde_json::json!({"expression": "6*7"}))
            .unwrap();
        assert_eq!(out["result"], 42.0);
        assert!(registry.run("nope", &ctx, serde_json::json!({})).is_err());
    }

    #[test]
    fn registry_lists_plugins_sorted() {
        let mut registry = PluginRegistry::new();
        registry.register(Box::new(CalculatorPlugin));
        let list = registry.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "calculator");
        assert_eq!(list[0].kind, "rust");
    }

    #[test]
    fn scaffold_creates_a_valid_skill() {
        let dir = std::env::temp_dir().join(format!(
            "dream-plugin-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let created = scaffold_plugin("my_plugin", &dir).unwrap();
        assert!(created.join("skill.lua").exists());
        assert!(created.join("README.md").exists());
        // The scaffolded skill must validate with the real loader.
        let skill = dream_lua::LuaLoader::load(&created.join("skill.lua")).unwrap();
        assert_eq!(skill.name, "my_plugin");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scaffold_rejects_bad_names_and_duplicates() {
        let dir = std::env::temp_dir().join(format!(
            "dream-plugin-test2-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        assert!(scaffold_plugin("bad name!", &dir).is_err());
        scaffold_plugin("ok_name", &dir).unwrap();
        assert!(scaffold_plugin("ok_name", &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wasm_adapter_runs_the_example_plugin() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/example.wasm");
        if !path.exists() {
            return;
        }
        let adapter = WasmPluginAdapter::new(&path);
        let ctx = PluginContext::new(PathBuf::from("."));
        let out = adapter
            .execute(
                &ctx,
                serde_json::json!({"function": "add", "a": 40, "b": 2}),
            )
            .unwrap();
        assert_eq!(out["result"], 42);
    }

    #[test]
    fn lua_plugin_runs_a_skill_file() {
        let dir = std::env::temp_dir().join(format!(
            "dream-plugin-test3-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let skill_path = dir.join("s.lua");
        let mut f = std::fs::File::create(&skill_path).unwrap();
        f.write_all(
            b"-- @skill s\n-- @capability list_files\nlocal skill = {}\nfunction skill.execute(c) return { success = true, n = #(c.tools.list_files({ path = c.project_path })) } end\nreturn skill\n",
        )
        .unwrap();
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("a.txt"), "x").unwrap();
        let adapter = LuaPlugin::new(&skill_path);
        let ctx = PluginContext::new(ws);
        let out = adapter.execute(&ctx, serde_json::json!({})).unwrap();
        assert_eq!(out["success"], true);
        assert_eq!(out["n"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
