//! `dream-wasm` — Runtimes: sandboxed WebAssembly extensions (Phase 5).
//!
//! WASM is the portable sandboxed extension format: a plugin compiled
//! to WebAssembly runs inside Wasmtime with explicit capability imports
//! and no ambient authority.
//!
//! ## The Dream Agent WASM ABI (v1)
//!
//! A plugin module:
//!
//! * may import **only** `env.log(ptr: i32, len: i32)` — a UTF-8
//!   message the host appends to the plugin's log. Any other import
//!   (filesystem, process, network, WASI) is rejected at load time.
//! * must export linear memory as `"memory"` if it imports `env.log`
//!   or exposes string results.
//! * exposes integer functions the host calls, e.g. `add(a, b) -> i32`.
//! * exposes string results as a `(ptr, len)` pair of `() -> i32`
//!   exports, e.g. `describe()` + `describe_len()`.
//!
//! Execution is fuel-limited (default 1,000,000 fuel units): an
//! infinite loop traps instead of hanging the agent. The host never
//! gives a plugin a file descriptor, a socket, or a process handle.
//!
//! The shipped example plugin is `plugins/example.wasm` (source in
//! `plugins/example-wasm/`, built with
//! `cargo build --target wasm32-unknown-unknown --release`).

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use wasmtime::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

/// Default fuel budget for one plugin call.
pub const DEFAULT_FUEL: u64 = 1_000_000;
/// Linear-memory cap per plugin instance (fuel alone does not bound
/// a module that declares/grows huge memory).
pub const MAX_PLUGIN_MEMORY_BYTES: usize = 64 * 1024 * 1024;
/// Total captured `env.log` output per call.
pub const MAX_PLUGIN_LOG_BYTES: usize = 256 * 1024;
/// Plugin file size cap at load.
pub const MAX_PLUGIN_FILE_BYTES: u64 = 32 * 1024 * 1024;

struct PluginState {
    log: Vec<String>,
    log_bytes: usize,
    limits: StoreLimits,
}

impl PluginState {
    fn new() -> Self {
        Self {
            log: Vec::new(),
            log_bytes: 0,
            limits: StoreLimitsBuilder::new()
                .memory_size(MAX_PLUGIN_MEMORY_BYTES)
                .instances(16)
                .tables(16)
                .memories(4)
                .build(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WasmPlugin {
    pub name: String,
    pub path: String,
    /// Capabilities the plugin may import from the host, e.g. `log`.
    pub capabilities: Vec<String>,
}

/// A validated, instantiated plugin. The log is the plugin's
/// `env.log` output, collected by the host.
pub struct LoadedPlugin {
    pub name: String,
    engine: Engine,
    module: Module,
    pub log: Vec<String>,
}

impl LoadedPlugin {
    /// Names of the module's exports (functions and memory).
    pub fn exports(&self) -> Vec<String> {
        self.module
            .exports()
            .map(|e| e.name().to_string())
            .collect()
    }

    /// The fuel budget applied to each call (see `DEFAULT_FUEL`).
    pub fn fuel_limit(&self) -> u64 {
        DEFAULT_FUEL
    }

    /// Call an exported `(i32, i32) -> i32` function.
    pub fn run_i32(&mut self, func: &str, args: (i32, i32)) -> Result<i32> {
        self.run_i32_args(func, &[args.0, args.1])
    }

    /// Call an exported function taking only `i32` parameters and
    /// returning one `i32`.
    pub fn run_i32_args(&mut self, func: &str, args: &[i32]) -> Result<i32> {
        let mut store = self.new_store();
        let instance = self.instantiate(&mut store)?;
        let result = match args.len() {
            0 => {
                let f = instance
                    .get_typed_func::<(), i32>(&mut store, func)
                    .map_err(|e| anyhow!("plugin has no () -> i32 export '{}': {}", func, e))?;
                f.call(&mut store, ()).map_err(|e| anyhow!("{}", e))?
            }
            1 => {
                let f = instance
                    .get_typed_func::<(i32,), i32>(&mut store, func)
                    .map_err(|e| anyhow!("plugin has no (i32) -> i32 export '{}': {}", func, e))?;
                f.call(&mut store, (args[0],))
                    .map_err(|e| anyhow!("{}", e))?
            }
            2 => {
                let f = instance
                    .get_typed_func::<(i32, i32), i32>(&mut store, func)
                    .map_err(|e| {
                        anyhow!("plugin has no (i32, i32) -> i32 export '{}': {}", func, e)
                    })?;
                f.call(&mut store, (args[0], args[1]))
                    .map_err(|e| anyhow!("{}", e))?
            }
            _ => {
                let f = instance
                    .get_typed_func::<(i32, i32, i32), i32>(&mut store, func)
                    .map_err(|e| {
                        anyhow!(
                            "plugin has no (i32, i32, i32) -> i32 export '{}': {}",
                            func,
                            e
                        )
                    })?;
                f.call(&mut store, (args[0], args[1], args[2]))
                    .map_err(|e| anyhow!("{}", e))?
            }
        };
        self.log = store.data().log.clone();
        Ok(result)
    }

    /// Read a string result: call `ptr_fn()` and `len_fn()`, then read
    /// that byte range out of the plugin's linear memory.
    pub fn read_string(&mut self, ptr_fn: &str, len_fn: &str) -> Result<String> {
        let mut store = self.new_store();
        let instance = self.instantiate(&mut store)?;
        let ptr_f = instance
            .get_typed_func::<(), i32>(&mut store, ptr_fn)
            .map_err(|e| anyhow!("plugin has no () -> i32 export '{}': {}", ptr_fn, e))?;
        let len_f = instance
            .get_typed_func::<(), i32>(&mut store, len_fn)
            .map_err(|e| anyhow!("plugin has no () -> i32 export '{}': {}", len_fn, e))?;
        let ptr = ptr_f.call(&mut store, ()).map_err(|e| anyhow!("{}", e))?;
        let len = len_f.call(&mut store, ()).map_err(|e| anyhow!("{}", e))?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| anyhow!("plugin exports no linear memory 'memory'"))?;
        if ptr < 0 || len < 0 {
            return Err(anyhow!("plugin returned a negative string ptr/len"));
        }
        let data = memory.data(&store);
        let (ptr, len) = (ptr as usize, len as usize);
        let end = ptr.checked_add(len).filter(|end| *end <= data.len());
        let Some(end) = end else {
            return Err(anyhow!(
                "plugin string range {}..{} is outside its linear memory ({} bytes)",
                ptr,
                ptr.saturating_add(len),
                data.len()
            ));
        };
        let text = String::from_utf8_lossy(&data[ptr..end]).to_string();
        self.log = store.data().log.clone();
        Ok(text)
    }

    fn new_store(&self) -> Store<PluginState> {
        let mut store = Store::new(&self.engine, PluginState::new());
        store.set_fuel(DEFAULT_FUEL).expect("fuel is enabled");
        store.limiter(|state| &mut state.limits);
        store
    }

    fn instantiate(&self, store: &mut Store<PluginState>) -> Result<wasmtime::Instance> {
        let mut linker = Linker::new(&self.engine);
        linker
            .func_wrap(
                "env",
                "log",
                |mut caller: Caller<'_, PluginState>, ptr: i32, len: i32| {
                    let Some(memory) = caller.get_export("memory") else {
                        return Ok(());
                    };
                    let Some(memory) = memory.into_memory() else {
                        return Ok(());
                    };
                    if ptr < 0 || len < 0 {
                        return Ok(());
                    }
                    let data = memory.data(&caller);
                    let (ptr, len) = (ptr as usize, len as usize);
                    let Some(end) = ptr.checked_add(len) else {
                        return Ok(());
                    };
                    if end > data.len() {
                        return Ok(());
                    }
                    // Cap total log bytes: repeated logging of a
                    // large buffer must not grow host memory without
                    // bound inside the fuel budget.
                    if caller.data().log_bytes + len > MAX_PLUGIN_LOG_BYTES {
                        return Ok(());
                    }
                    let text = String::from_utf8_lossy(&data[ptr..end]).to_string();
                    let state = caller.data_mut();
                    state.log_bytes += text.len();
                    state.log.push(text);
                    Ok(())
                },
            )
            .map_err(|e| anyhow!("failed to define env.log: {e}"))?;
        let instance = linker
            .instantiate(store, &self.module)
            .map_err(|e| anyhow!("failed to instantiate WASM plugin '{}': {}", self.name, e))?;
        Ok(instance)
    }
}

pub struct WasmHost;

impl WasmHost {
    /// Load and validate a WASM plugin from a file. Rejects modules
    /// importing anything other than `env.log`.
    pub fn load_file(path: &Path) -> Result<LoadedPlugin> {
        let meta = std::fs::metadata(path)
            .map_err(|e| anyhow!("cannot read WASM plugin {}: {}", path.display(), e))?;
        if !meta.is_file() || meta.len() > MAX_PLUGIN_FILE_BYTES {
            return Err(anyhow!(
                "WASM plugin {} is not a regular file within the {} MiB limit",
                path.display(),
                MAX_PLUGIN_FILE_BYTES / 1024 / 1024
            ));
        }
        let bytes = std::fs::read(path)
            .map_err(|e| anyhow!("cannot read WASM plugin {}: {}", path.display(), e))?;
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "plugin".to_string());
        Self::load_bytes(&name, &bytes)
    }

    /// Load and validate a WASM plugin from bytes.
    pub fn load_bytes(name: &str, bytes: &[u8]) -> Result<LoadedPlugin> {
        if bytes.len() as u64 > MAX_PLUGIN_FILE_BYTES {
            return Err(anyhow!("WASM plugin '{name}' exceeds the size limit"));
        }
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(|e| anyhow!("wasmtime engine: {e}"))?;
        let module =
            Module::new(&engine, bytes).map_err(|e| anyhow!("invalid WASM module: {e}"))?;
        for import in module.imports() {
            let allowed = import.module() == "env" && import.name() == "log";
            if !allowed {
                return Err(anyhow!(
                    "WASM plugin '{}' imports '{}.{}', which is not allowed. \
                     Plugins may only import env.log; they never get filesystem, \
                     process or network access.",
                    name,
                    import.module(),
                    import.name()
                ));
            }
        }
        Ok(LoadedPlugin {
            name: name.to_string(),
            engine,
            module,
            log: Vec::new(),
        })
    }

    /// Load a plugin described by [`WasmPlugin`] (legacy helper).
    pub fn load(plugin: &WasmPlugin) -> Result<LoadedPlugin> {
        for cap in &plugin.capabilities {
            if !Self::supported_capabilities().contains(&cap.as_str()) {
                return Err(anyhow!(
                    "WASM plugin '{}' requests capability '{}', which is not supported",
                    plugin.name,
                    cap
                ));
            }
        }
        Self::load_file(Path::new(&plugin.path))
    }

    pub fn supported_capabilities() -> &'static [&'static str] {
        &["log"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- a tiny WASM module builder, so tests assemble real modules
    // without needing wat2wasm ---
    fn leb(mut n: u32) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let mut b = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                b |= 0x80;
            }
            out.push(b);
            if n == 0 {
                break;
            }
        }
        out
    }

    fn section(id: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![id];
        out.extend(leb(payload.len() as u32));
        out.extend_from_slice(payload);
        out
    }

    fn name(s: &str) -> Vec<u8> {
        let mut out = leb(s.len() as u32);
        out.extend_from_slice(s.as_bytes());
        out
    }

    /// A module exporting `add(a: i32, b: i32) -> i32`.
    fn add_module() -> Vec<u8> {
        let mut m = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        // type section: (i32, i32) -> i32
        m.extend(section(1, &[0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f]));
        // function section: func 0 is type 0
        m.extend(section(3, &[0x01, 0x00]));
        // export section: "add" -> func 0
        let mut exp = vec![0x01];
        exp.extend(name("add"));
        exp.extend([0x00, 0x00]);
        m.extend(section(7, &exp));
        // code section: local.get 0, local.get 1, i32.add
        let body = vec![0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b];
        let mut code = vec![0x01];
        code.extend(leb(body.len() as u32));
        code.extend(body);
        m.extend(section(10, &code));
        m
    }

    #[test]
    fn hand_assembled_add_module_runs() {
        let mut plugin = WasmHost::load_bytes("adder", &add_module()).unwrap();
        assert_eq!(plugin.run_i32("add", (2, 3)).unwrap(), 5);
        assert_eq!(plugin.run_i32("add", (40, 2)).unwrap(), 42);
    }

    #[test]
    fn module_importing_network_is_rejected() {
        let mut m = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        m.extend(section(1, &[0x01, 0x60, 0x02, 0x7f, 0x7f, 0x00]));
        let mut imp = vec![0x01];
        imp.extend(name("env"));
        imp.extend(name("network"));
        imp.extend([0x00, 0x00]);
        m.extend(section(2, &imp));
        let err = WasmHost::load_bytes("evil", &m);
        assert!(err.is_err());
        assert!(err.err().unwrap().to_string().contains("not allowed"));
    }

    #[test]
    fn module_importing_env_log_is_allowed() {
        // Same shape, but importing env.log is the one allowed import.
        let mut m = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        m.extend(section(1, &[0x01, 0x60, 0x02, 0x7f, 0x7f, 0x00]));
        let mut imp = vec![0x01];
        imp.extend(name("env"));
        imp.extend(name("log"));
        imp.extend([0x00, 0x00]);
        m.extend(section(2, &imp));
        let plugin = WasmHost::load_bytes("logger", &m).unwrap();
        assert_eq!(plugin.name, "logger");
    }

    #[test]
    fn invalid_bytes_are_rejected() {
        assert!(WasmHost::load_bytes("junk", b"this is not wasm").is_err());
    }

    #[test]
    fn supported_capabilities_are_minimal() {
        assert!(WasmHost::supported_capabilities().contains(&"log"));
        assert!(!WasmHost::supported_capabilities().contains(&"network"));
    }

    #[test]
    fn unknown_export_is_an_error_not_a_panic() {
        let mut plugin = WasmHost::load_bytes("adder", &add_module()).unwrap();
        assert!(plugin.run_i32("multiply", (2, 3)).is_err());
    }

    #[test]
    fn real_example_plugin_runs() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/example.wasm");
        if !path.exists() {
            // The example is built by plugins/example-wasm/build.sh;
            // the repo ships it, but do not fail the suite if it is absent.
            return;
        }
        let mut plugin = WasmHost::load_file(&path).unwrap();
        assert_eq!(plugin.run_i32("add", (40, 2)).unwrap(), 42);
        let desc = plugin.read_string("describe", "describe_len").unwrap();
        assert!(desc.contains("example-wasm"));
    }
}
