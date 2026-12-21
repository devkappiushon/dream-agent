# Plugins — Dream Agent (Phase 5)

> **Status: implemented in v0.5.0.** The plugin SDK (Rust trait +
> Lua API + WASM API) and `dream plugin new` scaffolding.

## Three ways to extend Dream Agent

| Path | For | Sandbox |
| --- | --- | --- |
| **Rust plugin** | Built-in plugins and developers embedding Dream Agent as a library | In-process — trusted code, like any Rust dependency |
| **Lua skill** | Most extensions; see `docs/SKILLS.md` | Sandboxed Lua (no fs/process/network, memory + instruction caps) |
| **WASM plugin** | Portable, language-agnostic extensions | Wasmtime sandbox with a fuel limit; see `docs/WASM.md` |

## Rust plugin SDK

Implement `DreamPlugin` and register it with `PluginRegistry`:

```rust
use dream_plugin_sdk::{DreamPlugin, PluginContext, PluginRegistry};
use serde_json::Value;

struct CalculatorPlugin;

impl DreamPlugin for CalculatorPlugin {
    fn name(&self) -> &str { "calculator" }
    fn version(&self) -> &str { "0.5.0" }
    fn capabilities(&self) -> &[&str] { &["calculator"] }

    fn execute(&self, _ctx: &PluginContext, input: Value) -> anyhow::Result<Value> {
        let expr = input["expression"].as_str().unwrap_or("");
        let value = dream_tools::calc::evaluate(expr).map_err(|e| anyhow::anyhow!(e))?;
        Ok(serde_json::json!({ "result": value }))
    }
}

let mut registry = PluginRegistry::new();
registry.register(Box::new(CalculatorPlugin));
let out = registry.run(
    "calculator",
    &PluginContext::new(std::path::PathBuf::from(".")),
    serde_json::json!({"expression": "6*7"}),
)?;
```

Every plugin declares its capabilities up front, and only receives
a `PluginContext` (workspace root + project path) — no credentials,
no network, no ambient authority. `LuaPlugin` and
`WasmPluginAdapter` adapt Lua skills and WASM plugins into the same
`DreamPlugin` trait, so all three paths are callable the same way.

## Scaffolding a plugin

```bash
dream plugin new my_plugin
# creates plugins/my_plugin/skill.lua + plugins/my_plugin/README.md

dream skill install plugins/my_plugin/skill.lua
dream skill test my_plugin
dream skill run my_plugin
```

The scaffolded skill is a valid Lua skill (manifest header,
`list_files` capability, `success: true` result) — see
`docs/SKILLS.md` for the skill format.

## WASM plugin API

A WASM plugin follows the ABI documented in `docs/WASM.md`:

- the only import is `env.log(ptr, len)`;
- string results use `(ptr, len)` export pairs, e.g.
  `describe()` / `describe_len()`;
- every call has a fuel limit (default 1,000,000 instructions).

```bash
# Build the example plugin (needs the wasm32 target: rustup target add wasm32-unknown-unknown)
cd plugins/example-wasm && ./build.sh   # writes ../example.wasm

dream wasm info plugins/example.wasm
dream wasm run plugins/example.wasm add 40 2
# add(40, 2) = 42
```

`WasmPluginAdapter` exposes a WASM plugin through the Rust SDK:
input `{"function": "add", "a": 40, "b": 2}` returns
`{"result": 42, "log": [...]}`.

## Honest limits (Phase 5)

- There is no plugin store and no automatic plugin installation
  from the internet. Plugins are local files you install yourself.
- Rust plugins run in-process and are trusted code. Only install
  Rust plugins from sources you trust — the sandbox applies to Lua
  and WASM plugins, not to Rust code you compile in.
- WASM plugins can only compute and log in Phase 5: they cannot
  call back into the tool registry. A WASM plugin that needs files
  or tools should be a Lua skill instead.
