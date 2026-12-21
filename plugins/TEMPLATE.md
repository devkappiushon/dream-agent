# Plugin template

A plugin extends Dream Agent with new behaviour. There are three
kinds; pick one and start from its example:

| Kind | Start from | Runs in |
|---|---|---|
| Lua skill plugin | `skills/TEMPLATE.lua` | Lua sandbox (Phase 5) |
| WASM plugin | `plugins/example-wasm/` | Wasmtime, fuel-limited (Phase 5) |
| Rust plugin | `dream plugin new <name>` | In-process, via the `DreamPlugin` trait (Phase 5) |

See `docs/PLUGINS.md` for the full contract and `docs/WASM.md`
for the WASM ABI (v1: `(ptr, len)` string pairs, only `env.log`
importable, 1,000,000 fuel per call).

## The contract (all kinds)

1. **Declare your capabilities.** A plugin ships a permissions
   manifest listing exactly what it may do. A plugin that asks
   for more than it needs will not be merged.
2. **No ambient authority.** A WASM plugin gets only the imports
   it declares; a Lua skill gets only its three capabilities; a
   Rust plugin goes through the `PluginRegistry` and the same
   permission engine every tool does.
3. **No secrets.** A plugin must never read, print, or exfiltrate
   an API key, a token, or a password. Keys come from environment
   variables, never from plugin code or plugin config.
4. **Fail honestly.** If a dependency is missing (a binary, a
   network, a key), return a clear error. Never invent a result.
5. **Test it.** `dream plugin new` scaffolds a plugin; add tests
   for the behaviour you add, and run `cargo test --workspace`.

## Scaffolding a Rust plugin

```bash
dream plugin new my_plugin
# creates a Lua skill plugin scaffold; adapt it, then:
dream skill test <path-to-plugin>
```

## Submitting

Open a PR with the template in `.github/pull_request_template.md`.
Include the manifest, the tests, and a note in `docs/PLUGINS.md`
if the plugin is bundled. There is no online plugin store yet
(local-first marketplace, Phase 5) — bundled plugins ship in
this repository.
