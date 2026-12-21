//! `dream-lua` — Runtimes: the Lua extension layer (Phase 5: real execution).
//!
//! Lua is the agent's *programmable extension layer*: a user writes a
//! skill as a Lua script instead of modifying Rust. Phase 1 shipped the
//! loader and sandbox policy; Phase 5 wires real execution with mlua.
//!
//! The security rule, enforced by the loader *and* the executor:
//!
//! > Lua must not receive unrestricted filesystem, process or network
//! > access. All sensitive operations go through Rust-controlled
//! > capability interfaces. Lua sandboxing alone is not OS-level
//! > isolation.
//!
//! What the executor guarantees:
//!
//! * The Lua state is created with `StdLib::ALL_SAFE` and the
//!   dangerous globals are then removed explicitly (`io`, `os`,
//!   `package`, `debug`, `dofile`, `loadfile`, `load`, `require`).
//!   A skill that references them gets a Lua runtime error, not
//!   silent access.
//! * Only the capabilities the skill declared (and the loader
//!   allowed) are exposed, as functions on `context.tools`:
//!   `list_files`, `read_file`, `calculator`. Every call is confined
//!   to the workspace root by the Rust side — lexical `..` escapes
//!   and symlinks pointing outside the workspace are both refused,
//!   while symlinks pointing inside still work.
//! * Time is bounded by an instruction budget (hook every 10,000
//!   instructions; default 2,000,000) and memory by
//!   `set_memory_limit` (default 32 MiB). An infinite loop or a
//!   memory hog fails with an error instead of hanging the agent.
//! * The skill's return value is validated: it must be a table with
//!   a boolean `success` field. Anything else is an error.
//!
//! A skill declares its capabilities in comments:
//!
//! ```lua
//! -- @skill project_inspector
//! -- @description List the files in a project
//! -- @capability list_files
//! ```

use anyhow::{anyhow, Result};
use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Value as LuaValue, VmState};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Capabilities a Lua skill may request. Only these exist.
/// `network`, `process`, `write_file` and friends are *not* capabilities
/// — a skill asking for them is rejected at load time.
pub const ALLOWED_CAPABILITIES: &[&str] = &["list_files", "read_file", "calculator"];

/// Maximum file size `read_file` will return (256 KiB).
pub const MAX_READ_BYTES: u64 = 256 * 1024;
/// Maximum files `list_files` will return.
pub const MAX_LIST_FILES: usize = 500;
/// Total captured `print` output per skill run.
pub const MAX_PRINT_LOG_BYTES: usize = 256 * 1024;
/// Default instruction budget (hook fires every 10,000 instructions).
pub const DEFAULT_INSTRUCTION_BUDGET: u64 = 2_000_000;
/// Default Lua memory limit (32 MiB).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LuaSkill {
    pub name: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub source_path: String,
}

pub struct LuaLoader;

impl LuaLoader {
    /// Parse and validate a skill file. Returns the skill if it is
    /// well-formed and asks only for allowed capabilities.
    pub fn load(path: &Path) -> Result<LuaSkill> {
        let source = std::fs::read_to_string(path)
            .map_err(|e| anyhow!("cannot read Lua skill {}: {}", path.display(), e))?;
        Self::parse(path, &source)
    }

    pub fn parse(path: &Path, source: &str) -> Result<LuaSkill> {
        let mut name: Option<String> = None;
        let mut description = String::new();
        let mut capabilities: Vec<String> = Vec::new();
        let mut has_execute = false;
        for line in source.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("-- @skill ") {
                name = Some(rest.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("-- @description ") {
                description = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("-- @capability ") {
                capabilities.push(rest.trim().to_string());
            }
            if line.contains("function skill.execute") || line.contains("function skill.execute(") {
                has_execute = true;
            }
        }
        let name = name.ok_or_else(|| anyhow!("Lua skill is missing '-- @skill <name>'"))?;
        if name.is_empty() {
            return Err(anyhow!("Lua skill name is empty"));
        }
        if !has_execute {
            return Err(anyhow!(
                "Lua skill '{}' has no skill.execute function",
                name
            ));
        }
        for cap in &capabilities {
            if !ALLOWED_CAPABILITIES.contains(&cap.as_str()) {
                return Err(anyhow!(
                    "Lua skill '{}' requests capability '{}', which is not allowed. \
                     Sensitive operations must go through Rust capability interfaces; \
                     Lua never gets direct filesystem, process or network access.",
                    name,
                    cap
                ));
            }
        }
        Ok(LuaSkill {
            name,
            description,
            capabilities,
            source_path: path.display().to_string(),
        })
    }

    /// Execute a validated skill with the workspace taken from the
    /// execution context. The workspace must be supplied explicitly
    /// — this never falls back to the process working directory, so
    /// a skill cannot silently run against whatever directory the
    /// host process happens to be in. For ad-hoc local runs against
    /// the current directory, use
    /// `ExecutionContext::with_cwd_fallback()` explicitly.
    pub fn execute(
        skill: &LuaSkill,
        ctx: &ExecutionContext,
        context: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        LuaExecutor::execute(skill, ctx, context)
    }
}

/// Context the Rust engine hands to a skill. The workspace root is
/// the only directory the capability functions may touch.
#[derive(Debug, Clone)]
pub struct ExecutionContext {
    pub workspace_root: PathBuf,
    pub project_path: PathBuf,
    pub instruction_budget: u64,
    pub memory_limit_bytes: usize,
}

impl ExecutionContext {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            project_path: workspace_root.clone(),
            workspace_root,
            instruction_budget: DEFAULT_INSTRUCTION_BUDGET,
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
        }
    }

    pub fn with_limits(mut self, instruction_budget: u64, memory_limit_bytes: usize) -> Self {
        self.instruction_budget = instruction_budget;
        self.memory_limit_bytes = memory_limit_bytes;
        self
    }

    /// Explicit opt-in to running against the process working
    /// directory. Only for ad-hoc local use (tests, REPLs, one-off
    /// runs); production callers must pass a real workspace root
    /// via `ExecutionContext::new`. The fallback is a deliberate,
    /// visible choice at the call site, never a silent default.
    pub fn with_cwd_fallback() -> Self {
        Self::new(std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    }
}

pub struct LuaExecutor;

impl LuaExecutor {
    /// Execute a validated Lua skill for real, inside a sandboxed
    /// mlua state, and return its validated JSON result. The returned
    /// object always contains the skill's result plus `print_log`
    /// (lines the skill printed).
    pub fn execute(
        skill: &LuaSkill,
        ctx: &ExecutionContext,
        extra_context: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let source = std::fs::read_to_string(&skill.source_path)
            .map_err(|e| anyhow!("cannot read Lua skill {}: {}", skill.source_path, e))?;
        Self::execute_source(skill, &source, ctx, extra_context)
    }

    /// Execute from source text (used by tests and the marketplace).
    pub fn execute_source(
        skill: &LuaSkill,
        source: &str,
        ctx: &ExecutionContext,
        extra_context: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        // Re-validate capabilities here, not only in the loader: a
        // manually constructed LuaSkill must not smuggle in a
        // capability the loader would have refused.
        for cap in &skill.capabilities {
            if !ALLOWED_CAPABILITIES.contains(&cap.as_str()) {
                return Err(anyhow!(
                    "Lua skill '{}' requests capability '{}', which is not allowed",
                    skill.name,
                    cap
                ));
            }
        }
        let lua = Lua::new_with(StdLib::ALL_SAFE, LuaOptions::default())
            .map_err(|e| anyhow!("failed to create Lua state: {e}"))?;
        lua.set_memory_limit(ctx.memory_limit_bytes)
            .map_err(|e| anyhow!("failed to set Lua memory limit: {e}"))?;

        // Instruction budget: abort runaway scripts.
        let budget = ctx.instruction_budget;
        let counter = Arc::new(AtomicU64::new(0));
        let counter_hook = Arc::clone(&counter);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(10_000),
            move |_, _| {
                let n = counter_hook.fetch_add(10_000, Ordering::SeqCst) + 10_000;
                if n > budget {
                    return Err(mlua::Error::RuntimeError(format!(
                        "Lua skill exceeded its instruction budget ({} instructions)",
                        budget
                    )));
                }
                Ok(VmState::Continue)
            },
        );

        let globals = lua.globals();
        let merr = |e: mlua::Error| anyhow!("{e}");
        // Remove every dangerous global, even if ALL_SAFE already
        // excluded some of them. A skill referencing one gets a
        // runtime error instead of silent access.
        for name in [
            "io", "os", "package", "debug", "dofile", "loadfile", "load", "require",
        ] {
            globals.set(name, LuaValue::Nil).map_err(&merr)?;
        }

        // `print` is captured into a log instead of writing to stdout.
        let print_log: Arc<Mutex<(Vec<String>, usize)>> = Arc::new(Mutex::new((Vec::new(), 0)));
        let log_for_print = Arc::clone(&print_log);
        let print_fn = lua
            .create_function(move |_, args: mlua::MultiValue| {
                let parts: Vec<String> = args
                    .iter()
                    .map(|v| match v {
                        LuaValue::Nil => "nil".to_string(),
                        LuaValue::Boolean(b) => b.to_string(),
                        LuaValue::Integer(i) => i.to_string(),
                        LuaValue::Number(n) => n.to_string(),
                        LuaValue::String(s) => String::from_utf8_lossy(&s.as_bytes()).to_string(),
                        other => format!("{:?}", other),
                    })
                    .collect();
                // Cap total captured output: Lua's memory/instruction
                // limits do not bound copies made on the host side.
                let line = parts.join("\t");
                let mut log = log_for_print
                    .lock()
                    .map_err(|_| mlua::Error::RuntimeError("print log poisoned".into()))?;
                if log.1 + line.len() <= MAX_PRINT_LOG_BYTES {
                    log.1 += line.len();
                    log.0.push(line);
                }
                Ok(())
            })
            .map_err(&merr)?;
        globals.set("print", print_fn).map_err(&merr)?;

        // Build the `context` table the skill receives.
        let context = lua.create_table().map_err(&merr)?;
        context
            .set("project_path", ctx.project_path.display().to_string())
            .map_err(&merr)?;
        context
            .set("workspace", ctx.workspace_root.display().to_string())
            .map_err(&merr)?;
        if let Some(obj) = extra_context.as_object() {
            for (k, v) in obj {
                if k != "project_path" && k != "workspace" && k != "tools" {
                    context
                        .set(k.as_str(), json_to_lua(&lua, v)?)
                        .map_err(&merr)?;
                }
            }
        }

        let tools = lua.create_table().map_err(&merr)?;
        let workspace = Arc::new(ctx.workspace_root.clone());
        if skill.capabilities.iter().any(|c| c == "list_files") {
            let ws = Arc::clone(&workspace);
            let list_fn = lua
                .create_function(move |_, args: mlua::Table| {
                    let raw_path: String = args.get("path").map_err(|_| {
                        mlua::Error::RuntimeError("list_files needs { path }".into())
                    })?;
                    let files = list_files_confined(&ws, &raw_path)
                        .map_err(|e| mlua::Error::RuntimeError(e.to_string()))?;
                    Ok(files)
                })
                .map_err(&merr)?;
            tools.set("list_files", list_fn).map_err(&merr)?;
        }
        if skill.capabilities.iter().any(|c| c == "read_file") {
            let ws = Arc::clone(&workspace);
            let read_fn = lua
                .create_function(move |_, args: mlua::Table| {
                    let raw_path: String = args.get("path").map_err(|_| {
                        mlua::Error::RuntimeError("read_file needs { path }".into())
                    })?;
                    let content = read_file_confined(&ws, &raw_path)
                        .map_err(|e| mlua::Error::RuntimeError(e.to_string()))?;
                    Ok(content)
                })
                .map_err(&merr)?;
            tools.set("read_file", read_fn).map_err(&merr)?;
        }
        if skill.capabilities.iter().any(|c| c == "calculator") {
            let calc_fn = lua
                .create_function(move |_, args: mlua::Table| {
                    let expr: String = args.get("expression").map_err(|_| {
                        mlua::Error::RuntimeError("calculator needs { expression }".into())
                    })?;
                    let v =
                        dream_tools::calc::evaluate(&expr).map_err(mlua::Error::RuntimeError)?;
                    Ok(v)
                })
                .map_err(&merr)?;
            tools.set("calculator", calc_fn).map_err(&merr)?;
        }
        context.set("tools", tools).map_err(&merr)?;

        // Load the skill chunk; it must return the skill table.
        let skill_table: mlua::Table = lua
            .load(source)
            .set_name(&skill.name)
            .eval()
            .map_err(&merr)?;
        let execute: mlua::Function = skill_table.get("execute").map_err(|_| {
            anyhow!(
                "Lua skill '{}' did not return a table with an execute function",
                skill.name
            )
        })?;
        let returned: LuaValue = execute.call(context).map_err(&merr)?;
        lua.remove_hook();
        let _ = counter;

        let mut result = lua_value_to_json(returned)?;
        let obj = result
            .as_object_mut()
            .ok_or_else(|| anyhow!("Lua skill '{}' must return a table", skill.name))?;
        let success = obj
            .get("success")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| {
                anyhow!(
                    "Lua skill '{}' must return a table with a boolean 'success' field",
                    skill.name
                )
            })?;
        if !success {
            return Err(anyhow!(
                "Lua skill '{}' reported failure: {}",
                skill.name,
                obj.get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("no error message")
            ));
        }
        let log = print_log
            .lock()
            .map_err(|_| anyhow!("print log poisoned"))?;
        obj.insert(
            "print_log".to_string(),
            serde_json::Value::Array(
                log.0
                    .iter()
                    .map(|l| serde_json::Value::String(l.clone()))
                    .collect(),
            ),
        );
        Ok(result)
    }
}

/// Resolve `raw` (absolute or relative) inside `workspace_root`.
/// Returns the fully-resolved path — every existing component
/// canonicalised — which is guaranteed to be the workspace root
/// or under it. Refuses both lexical escapes (`..`) and escapes
/// via a symlink inside the workspace pointing outside it
/// (`link -> /etc/passwd`, then `read_file link`).
fn confined_path(workspace_root: &Path, raw: &str) -> Result<PathBuf> {
    let root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.join(raw)
    };
    let normalised = normalize(&candidate);
    if !normalised.starts_with(&root) {
        return Err(anyhow!("path '{}' escapes the workspace", raw));
    }
    // Lexical normalisation alone does not stop a symlink inside
    // the workspace pointing outside it. Resolve the longest
    // existing prefix through the filesystem and re-check the real
    // path against the real root. Mirrors the file tools'
    // `resolve_symlinks` (tools/src/lib.rs); implemented locally
    // here because that helper is private to dream-tools.
    resolve_symlinks(&root, &normalised)
}

/// Lexically normalise `.` / `..` components (no filesystem access).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        use std::path::Component;
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Canonicalise the longest existing prefix of `path` and
/// re-attach the (not yet existing) remainder, then require the
/// result to stay under `root`. A symlink component that points
/// outside the workspace makes this fail.
fn resolve_symlinks(root: &Path, path: &Path) -> Result<PathBuf> {
    // Nothing on disk under a not-yet-existing root can be a
    // symlink, so there is nothing to resolve; the lexical check
    // in `confined_path` already ran.
    if !root.exists() {
        return Ok(path.to_path_buf());
    }
    // Walk the path component by component from the (already
    // canonical) root. Whenever a component is a symlink,
    // resolve it through the filesystem and re-check the real
    // target. A dangling symlink is refused outright: reading
    // through it would read a file outside the workspace (or a
    // file that does not exist where the skill expects one).
    let Ok(rel) = path.strip_prefix(root) else {
        return Err(anyhow!(
            "path '{}' is not under the workspace",
            path.display()
        ));
    };
    let mut resolved = root.to_path_buf();
    for comp in rel.components() {
        resolved.push(comp.as_os_str());
        let is_link = std::fs::symlink_metadata(&resolved)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if is_link {
            match resolved.canonicalize() {
                Ok(canon) => {
                    if canon == *root || canon.starts_with(root) {
                        resolved = canon;
                    } else {
                        return Err(anyhow!(
                            "path escapes the workspace via a symlink: {}",
                            path.display()
                        ));
                    }
                }
                Err(_) => {
                    return Err(anyhow!(
                        "path goes through a dangling symlink: {}",
                        path.display()
                    ));
                }
            }
        }
    }
    Ok(normalize(&resolved))
}

fn list_files_confined(workspace_root: &Path, raw_path: &str) -> Result<Vec<String>> {
    let dir = confined_path(workspace_root, raw_path)?;
    if !dir.is_dir() {
        return Err(anyhow!("'{}' is not a directory", raw_path));
    }
    let root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let mut out: Vec<String> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![dir];
    // In-workspace directory symlinks can form cycles (a/loop -> a);
    // without a visited set the walk never terminates.
    let mut visited: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    while let Some(d) = stack.pop() {
        let canon = d.canonicalize().unwrap_or_else(|_| d.clone());
        if !visited.insert(canon) {
            continue;
        }
        let mut entries: Vec<_> = std::fs::read_dir(&d)
            .map_err(|e| anyhow!("cannot list {}: {}", d.display(), e))?
            .collect();
        entries.sort_by_key(|e| e.as_ref().map(|x| x.file_name()).unwrap_or_default());
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            // A symlink inside the workspace may point outside it
            // (or dangle). `DirEntry::file_type` does not follow
            // symlinks, so resolve every entry through the same
            // confinement check as `read_file`: an outside target
            // refuses the whole listing instead of leaking the
            // outside file's name or contents. A symlink pointing
            // inside still works — it is traversed if it is a
            // directory, listed if it is a file.
            let resolved = confined_path(workspace_root, &path.to_string_lossy())?;
            if resolved.is_dir() {
                if name == ".git" || name == "target" || name == "node_modules" {
                    continue;
                }
                stack.push(resolved);
            } else {
                let rel = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(rel);
                if out.len() >= MAX_LIST_FILES {
                    out.sort();
                    return Ok(out);
                }
            }
        }
    }
    out.sort();
    // A directory reached both directly and through a symlink
    // pointing inside the workspace lists its files twice; the
    // paths are identical, so dedupe them.
    out.dedup();
    Ok(out)
}

fn read_file_confined(workspace_root: &Path, raw_path: &str) -> Result<String> {
    let path = confined_path(workspace_root, raw_path)?;
    let meta =
        std::fs::metadata(&path).map_err(|e| anyhow!("cannot read '{}': {}", raw_path, e))?;
    if !meta.is_file() {
        return Err(anyhow!("'{}' is not a regular file", raw_path));
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(anyhow!(
            "file '{}' is larger than the {} KiB read limit",
            raw_path,
            MAX_READ_BYTES / 1024
        ));
    }
    // Read with a hard cap so a file growing after the metadata
    // check cannot exceed the limit.
    use std::io::Read as _;
    let mut buf = Vec::new();
    std::fs::File::open(&path)
        .and_then(|f| f.take(MAX_READ_BYTES + 1).read_to_end(&mut buf))
        .map_err(|e| anyhow!("cannot read '{}': {}", raw_path, e))?;
    if buf.len() as u64 > MAX_READ_BYTES {
        return Err(anyhow!("file '{}' exceeds the read limit", raw_path));
    }
    String::from_utf8(buf).map_err(|_| anyhow!("file '{}' is not valid UTF-8", raw_path))
}

fn lua_value_to_json(value: LuaValue) -> Result<serde_json::Value> {
    lua_value_to_json_depth(value, 0)
}

fn lua_value_to_json_depth(value: LuaValue, depth: usize) -> Result<serde_json::Value> {
    // A cyclic or deeply nested return table must be a clean error,
    // not a host stack overflow.
    if depth > 64 {
        return Err(anyhow!(
            "Lua skill returned a table nested too deeply (or cyclic)"
        ));
    }
    match value {
        LuaValue::Nil => Ok(serde_json::Value::Null),
        LuaValue::Boolean(b) => Ok(serde_json::Value::Bool(b)),
        LuaValue::Integer(i) => Ok(serde_json::Value::from(i)),
        LuaValue::Number(n) => Ok(serde_json::json!(n)),
        LuaValue::String(s) => Ok(serde_json::Value::String(
            String::from_utf8_lossy(&s.as_bytes()).to_string(),
        )),
        LuaValue::Table(t) => {
            let mut keys: Vec<(LuaValue, LuaValue)> = Vec::new();
            for pair in t.pairs::<LuaValue, LuaValue>() {
                keys.push(pair.map_err(|e| anyhow!("{e}"))?);
            }
            // Array if every key is an integer and the keys are exactly 1..=n.
            let mut is_array =
                !keys.is_empty() && keys.iter().all(|(k, _)| matches!(k, LuaValue::Integer(_)));
            if is_array {
                let mut idx: Vec<i64> = keys
                    .iter()
                    .filter_map(|(k, _)| match k {
                        LuaValue::Integer(i) => Some(*i),
                        _ => None,
                    })
                    .collect();
                idx.sort_unstable();
                is_array = idx.iter().enumerate().all(|(i, v)| *v == i as i64 + 1);
            }
            if is_array {
                let mut arr: Vec<(i64, serde_json::Value)> = Vec::new();
                for (k, v) in keys {
                    if let LuaValue::Integer(i) = k {
                        arr.push((i, lua_value_to_json_depth(v, depth + 1)?));
                    }
                }
                arr.sort_by_key(|(i, _)| *i);
                Ok(serde_json::Value::Array(
                    arr.into_iter().map(|(_, v)| v).collect(),
                ))
            } else {
                let mut map = serde_json::Map::new();
                for (k, v) in keys {
                    let key = match k {
                        LuaValue::String(s) => String::from_utf8_lossy(&s.as_bytes()).to_string(),
                        LuaValue::Integer(i) => i.to_string(),
                        _ => {
                            return Err(anyhow!(
                                "Lua skill returned a table with an unsupported key type"
                            ))
                        }
                    };
                    map.insert(key, lua_value_to_json_depth(v, depth + 1)?);
                }
                Ok(serde_json::Value::Object(map))
            }
        }
        other => Err(anyhow!(
            "Lua skill returned an unsupported value type ({:?}); \
             skills must return tables, strings, numbers and booleans only",
            std::mem::discriminant(&other)
        )),
    }
}

fn json_to_lua(lua: &Lua, value: &serde_json::Value) -> Result<LuaValue> {
    match value {
        serde_json::Value::Null => Ok(LuaValue::Nil),
        serde_json::Value::Bool(b) => Ok(LuaValue::Boolean(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(LuaValue::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(LuaValue::Number(f))
            } else {
                Ok(LuaValue::Nil)
            }
        }
        serde_json::Value::String(s) => Ok(LuaValue::String(
            lua.create_string(s).map_err(|e| anyhow!("{e}"))?,
        )),
        serde_json::Value::Array(items) => {
            let t = lua.create_table().map_err(|e| anyhow!("{e}"))?;
            for (i, item) in items.iter().enumerate() {
                t.set(i + 1, json_to_lua(lua, item)?)
                    .map_err(|e| anyhow!("{e}"))?;
            }
            Ok(LuaValue::Table(t))
        }
        serde_json::Value::Object(map) => {
            let t = lua.create_table().map_err(|e| anyhow!("{e}"))?;
            for (k, v) in map {
                t.set(k.as_str(), json_to_lua(lua, v)?)
                    .map_err(|e| anyhow!("{e}"))?;
            }
            Ok(LuaValue::Table(t))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const EXAMPLE: &str = r#"
-- @skill project_inspector
-- @description List the files in a project
-- @capability list_files
local skill = {}
skill.name = "project_inspector"
function skill.execute(context)
    local files = context.tools.list_files({ path = context.project_path })
    return { success = true, files = files }
end
return skill
"#;

    fn temp_workspace(files: &[(&str, &str)]) -> TempWs {
        TempWs::new(files)
    }

    // A tiny temp-dir helper without adding a dev-dependency.
    struct TempWs {
        path: PathBuf,
    }
    impl TempWs {
        fn new(files: &[(&str, &str)]) -> Self {
            let path = std::env::temp_dir().join(format!(
                "dream-lua-test-{}-{}",
                std::process::id(),
                counter()
            ));
            std::fs::create_dir_all(&path).unwrap();
            for (name, content) in files {
                let p = path.join(name);
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent).unwrap();
                }
                let mut f = std::fs::File::create(&p).unwrap();
                f.write_all(content.as_bytes()).unwrap();
            }
            Self { path }
        }
    }
    fn counter() -> u64 {
        use std::sync::atomic::AtomicU64;
        static C: AtomicU64 = AtomicU64::new(0);
        C.fetch_add(1, Ordering::SeqCst)
    }
    impl Drop for TempWs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn example_skill_validates() {
        let skill = LuaLoader::parse(Path::new("skills/project_inspector.lua"), EXAMPLE).unwrap();
        assert_eq!(skill.name, "project_inspector");
        assert_eq!(skill.capabilities, vec!["list_files"]);
    }

    #[test]
    fn skill_requesting_network_is_rejected() {
        let src = EXAMPLE.replace("-- @capability list_files", "-- @capability network");
        let err = LuaLoader::parse(Path::new("evil.lua"), &src).unwrap_err();
        assert!(err.to_string().contains("not allowed"));
    }

    #[test]
    fn skill_requesting_process_is_rejected() {
        let src = EXAMPLE.replace("-- @capability list_files", "-- @capability process");
        assert!(LuaLoader::parse(Path::new("evil.lua"), &src).is_err());
    }

    #[test]
    fn skill_without_name_is_rejected() {
        let src = EXAMPLE.replace("-- @skill project_inspector\n", "");
        assert!(LuaLoader::parse(Path::new("x.lua"), &src).is_err());
    }

    #[test]
    fn skill_without_execute_is_rejected() {
        let src = EXAMPLE.replace(
            "function skill.execute(context)",
            "function skill.other(context)",
        );
        assert!(LuaLoader::parse(Path::new("x.lua"), &src).is_err());
    }

    #[test]
    fn execute_runs_the_real_example_skill() {
        let ws = temp_workspace(&[("a.txt", "hello"), ("sub/b.txt", "world")]);
        let skill = LuaSkill {
            name: "project_inspector".into(),
            description: "List the files in a project".into(),
            capabilities: vec!["list_files".into()],
            source_path: "skills/project_inspector.lua".into(),
        };
        let ctx = ExecutionContext::new(ws.path.clone());
        let out =
            LuaExecutor::execute_source(&skill, EXAMPLE, &ctx, &serde_json::json!({})).unwrap();
        assert_eq!(out["success"], true);
        let files = out["files"].as_array().unwrap();
        assert!(files.iter().any(|f| f == "a.txt"));
        assert!(files.iter().any(|f| f == "sub/b.txt"));
    }

    #[test]
    fn read_file_and_calculator_capabilities_work() {
        let ws = temp_workspace(&[("notes.txt", "line one\nline two\n")]);
        let src = r#"
-- @skill reader
-- @capability read_file
-- @capability calculator
local skill = {}
function skill.execute(context)
    local text = context.tools.read_file({ path = "notes.txt" })
    local total = context.tools.calculator({ expression = "2+3" })
    return { success = true, text = text, total = total }
end
return skill
"#;
        let skill = LuaSkill {
            name: "reader".into(),
            description: String::new(),
            capabilities: vec!["read_file".into(), "calculator".into()],
            source_path: "reader.lua".into(),
        };
        let out = LuaExecutor::execute_source(
            &skill,
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(out["text"], "line one\nline two\n");
        assert_eq!(out["total"], 5.0);
    }

    #[test]
    fn io_and_os_are_removed() {
        let src = r#"
-- @skill evil
local skill = {}
function skill.execute(context)
    local f = io.open("/etc/passwd", "r")
    return { success = true }
end
return skill
"#;
        let skill = LuaSkill {
            name: "evil".into(),
            description: String::new(),
            capabilities: vec![],
            source_path: "evil.lua".into(),
        };
        let ws = temp_workspace(&[]);
        let err = LuaExecutor::execute_source(
            &skill,
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(err.to_string().contains("io"));
    }

    #[test]
    fn path_escape_is_refused_by_the_capability() {
        let ws = temp_workspace(&[("a.txt", "x")]);
        let src = r#"
-- @skill escape
-- @capability read_file
local skill = {}
function skill.execute(context)
    local text = context.tools.read_file({ path = "../secret.txt" })
    return { success = true, text = text }
end
return skill
"#;
        let skill = LuaSkill {
            name: "escape".into(),
            description: String::new(),
            capabilities: vec!["read_file".into()],
            source_path: "escape.lua".into(),
        };
        let err = LuaExecutor::execute_source(
            &skill,
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(err.to_string().contains("escapes the workspace"));
    }

    #[cfg(unix)]
    fn skill_with(name: &str, caps: &[&str]) -> LuaSkill {
        LuaSkill {
            name: name.into(),
            description: String::new(),
            capabilities: caps.iter().map(|c| c.to_string()).collect(),
            source_path: format!("{name}.lua"),
        }
    }

    #[test]
    #[cfg(unix)]
    fn symlink_to_outside_file_is_refused_by_read_file() {
        use std::os::unix::fs::symlink;
        let outside = temp_workspace(&[("secret.txt", "TOP SECRET OUTSIDE")]);
        let ws = temp_workspace(&[("a.txt", "x")]);
        symlink(outside.path.join("secret.txt"), ws.path.join("link.txt")).unwrap();
        let src = r#"
-- @skill escape
-- @capability read_file
local skill = {}
function skill.execute(context)
    local text = context.tools.read_file({ path = "link.txt" })
    return { success = true, text = text }
end
return skill
"#;
        let err = LuaExecutor::execute_source(
            &skill_with("escape", &["read_file"]),
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("via a symlink"),
            "unexpected error: {err}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn symlink_to_etc_passwd_is_refused_by_read_file() {
        // Live check: a link to a real outside system file.
        if !Path::new("/etc/passwd").exists() {
            return;
        }
        use std::os::unix::fs::symlink;
        let ws = temp_workspace(&[("a.txt", "x")]);
        symlink(Path::new("/etc/passwd"), ws.path.join("link")).unwrap();
        let src = r#"
-- @skill escape
-- @capability read_file
local skill = {}
function skill.execute(context)
    local text = context.tools.read_file({ path = "link" })
    return { success = true, text = text }
end
return skill
"#;
        let err = LuaExecutor::execute_source(
            &skill_with("escape", &["read_file"]),
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("via a symlink"),
            "unexpected error: {err}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn symlink_to_outside_is_refused_by_list_files() {
        use std::os::unix::fs::symlink;
        let outside = temp_workspace(&[("secret.txt", "TOP SECRET OUTSIDE")]);
        let ws = temp_workspace(&[("a.txt", "x")]);
        symlink(&outside.path, ws.path.join("outside_link")).unwrap();
        let ctx = ExecutionContext::new(ws.path.clone());
        // Listing the tree must refuse: the outside symlink is in it.
        let src_root = r#"
-- @skill lister
-- @capability list_files
local skill = {}
function skill.execute(context)
    local files = context.tools.list_files({ path = "." })
    return { success = true, files = files }
end
return skill
"#;
        let err = LuaExecutor::execute_source(
            &skill_with("lister", &["list_files"]),
            src_root,
            &ctx,
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("via a symlink"),
            "unexpected error: {err}"
        );
        // Listing the link itself must refuse too.
        let src_link = r#"
-- @skill lister
-- @capability list_files
local skill = {}
function skill.execute(context)
    local files = context.tools.list_files({ path = "outside_link" })
    return { success = true, files = files }
end
return skill
"#;
        let err = LuaExecutor::execute_source(
            &skill_with("lister", &["list_files"]),
            src_link,
            &ctx,
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("via a symlink"),
            "unexpected error: {err}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn symlink_pointing_inside_still_works() {
        use std::os::unix::fs::symlink;
        let ws = temp_workspace(&[("real.txt", "inside content"), ("sub/inner.txt", "inner")]);
        symlink(ws.path.join("real.txt"), ws.path.join("link.txt")).unwrap();
        symlink(ws.path.join("sub"), ws.path.join("linkdir")).unwrap();
        let ctx = ExecutionContext::new(ws.path.clone());
        let src_read = r#"
-- @skill reader
-- @capability read_file
local skill = {}
function skill.execute(context)
    local text = context.tools.read_file({ path = "link.txt" })
    return { success = true, text = text }
end
return skill
"#;
        let out = LuaExecutor::execute_source(
            &skill_with("reader", &["read_file"]),
            src_read,
            &ctx,
            &serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(out["text"], "inside content");
        let src_list = r#"
-- @skill lister
-- @capability list_files
local skill = {}
function skill.execute(context)
    local files = context.tools.list_files({ path = "." })
    return { success = true, files = files }
end
return skill
"#;
        let out = LuaExecutor::execute_source(
            &skill_with("lister", &["list_files"]),
            src_list,
            &ctx,
            &serde_json::json!({}),
        )
        .unwrap();
        let files = out["files"].as_array().unwrap();
        assert!(files.iter().any(|f| f == "link.txt"));
        assert!(files.iter().any(|f| f == "real.txt"));
        assert!(files.iter().any(|f| f == "sub/inner.txt"));
        // Reached both directly and through linkdir: listed once.
        assert_eq!(files.iter().filter(|f| *f == "sub/inner.txt").count(), 1);
    }

    #[test]
    #[cfg(unix)]
    fn dangling_symlink_is_refused_by_read_file() {
        use std::os::unix::fs::symlink;
        let ws = temp_workspace(&[("a.txt", "x")]);
        symlink(ws.path.join("does-not-exist.txt"), ws.path.join("dangling")).unwrap();
        let src = r#"
-- @skill escape
-- @capability read_file
local skill = {}
function skill.execute(context)
    local text = context.tools.read_file({ path = "dangling" })
    return { success = true, text = text }
end
return skill
"#;
        let err = LuaExecutor::execute_source(
            &skill_with("escape", &["read_file"]),
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("dangling symlink"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn infinite_loop_hits_the_instruction_budget() {
        let src = r#"
-- @skill looper
local skill = {}
function skill.execute(context)
    while true do end
    return { success = true }
end
return skill
"#;
        let skill = LuaSkill {
            name: "looper".into(),
            description: String::new(),
            capabilities: vec![],
            source_path: "looper.lua".into(),
        };
        let ws = temp_workspace(&[]);
        let ctx =
            ExecutionContext::new(ws.path.clone()).with_limits(50_000, DEFAULT_MEMORY_LIMIT_BYTES);
        let err =
            LuaExecutor::execute_source(&skill, src, &ctx, &serde_json::json!({})).unwrap_err();
        assert!(err.to_string().contains("instruction budget"));
    }

    #[test]
    fn skill_must_return_success_bool() {
        let src = r#"
-- @skill bad
local skill = {}
function skill.execute(context)
    return { files = {} }
end
return skill
"#;
        let skill = LuaSkill {
            name: "bad".into(),
            description: String::new(),
            capabilities: vec![],
            source_path: "bad.lua".into(),
        };
        let ws = temp_workspace(&[]);
        let err = LuaExecutor::execute_source(
            &skill,
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap_err();
        assert!(err.to_string().contains("success"));
    }

    #[test]
    fn print_is_captured_not_printed() {
        let src = r#"
-- @skill noisy
local skill = {}
function skill.execute(context)
    print("hello from skill")
    return { success = true }
end
return skill
"#;
        let skill = LuaSkill {
            name: "noisy".into(),
            description: String::new(),
            capabilities: vec![],
            source_path: "noisy.lua".into(),
        };
        let ws = temp_workspace(&[]);
        let out = LuaExecutor::execute_source(
            &skill,
            src,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(out["print_log"][0], "hello from skill");
    }

    #[test]
    fn load_reads_the_real_example_file() {
        // The example shipped in skills/ must validate.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/project_inspector.lua");
        if path.exists() {
            let skill = LuaLoader::load(&path).unwrap();
            assert_eq!(skill.name, "project_inspector");
        }
    }

    #[test]
    fn loader_execute_takes_an_explicit_workspace() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/project_inspector.lua");
        if !path.exists() {
            return;
        }
        let skill = LuaLoader::load(&path).unwrap();
        let ws = temp_workspace(&[("demo.txt", "demo")]);
        // The workspace comes from the context, never from the
        // process working directory.
        let out = LuaLoader::execute(
            &skill,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(out["success"], true);
        assert!(out["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "demo.txt"));
    }

    #[test]
    fn load_and_execute_the_real_example_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/project_inspector.lua");
        if !path.exists() {
            return;
        }
        let skill = LuaLoader::load(&path).unwrap();
        let ws = temp_workspace(&[("demo.txt", "demo")]);
        let out = LuaExecutor::execute(
            &skill,
            &ExecutionContext::new(ws.path.clone()),
            &serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(out["success"], true);
        assert!(out["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "demo.txt"));
    }
}
