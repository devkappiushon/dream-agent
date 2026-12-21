# WASM plugins — Dream Agent (Phase 5)

> **Status: implemented in v0.5.0.** Real execution with Wasmtime.
> Nothing is faked: the loader validates the module, instantiates
> it, and calls its exports for real.

## The example plugin

`plugins/example.wasm` (433 bytes) is built from real Rust:

```bash
rustup target add wasm32-unknown-unknown   # once
cd plugins/example-wasm && ./build.sh      # writes ../example.wasm
```

The source (`plugins/example-wasm/src/lib.rs`) is `no_std` +
`cdylib` and exports:

| Export | Signature | Does |
| --- | --- | --- |
| `add` | `(i32, i32) -> i32` | Adds two integers. |
| `describe` | `() -> i32` | Pointer to a description string in linear memory. |
| `describe_len` | `() -> i32` | Length of that string. |
| `memory` | linear memory | The plugin's memory. |

```bash
dream wasm info plugins/example.wasm
# exports: memory, add, describe, describe_len
# fuel limit: 1000000 instructions per call

dream wasm run plugins/example.wasm add 40 2
# add(40, 2) = 42
```

## ABI v1 (what a plugin may do)

- **Imports:** exactly one is allowed — `env.log(ptr, len)`,
  which appends a UTF-8 string to the host's log (visible after
  the call as `plugin log: ...`). Any other import is rejected at
  load time with an error naming the import.
- **Exports:** functions taking only `i32` parameters (0–3) and
  returning one `i32`, called via `run_i32` / `run_i32_args`.
- **Strings:** returned through a `(ptr, len)` export pair, read
  with `read_string(ptr_fn, len_fn)`. The host validates the range
  against the plugin's linear memory before reading.
- **No host access:** the plugin cannot read files, spawn
  processes, or reach the network. There is no other import to call.

## Sandboxing

- **Fuel limit:** every call gets 1,000,000 fuel units
  (`DEFAULT_FUEL`). A plugin that loops forever traps on fuel
  exhaustion instead of hanging the host.
- **Isolation:** each call gets a fresh `Store` and a fresh
  instance; the plugin's state does not leak between calls.
- **Validation:** invalid bytes, a missing export, and a forbidden
  import are all load/call errors, not silent fallbacks.

## Writing a plugin

```rust
#![no_std]
#![no_main]

use core::panic::PanicInfo;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn add(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}
```

Build with `cargo build --target wasm32-unknown-unknown --release`
and pass the `.wasm` file to `dream wasm run`. The host does not
care which language produced the module, as long as it follows ABI
v1 — a hand-written minimal module works too (the test suite builds
one from raw bytes to prove it).

## Honest limits (Phase 5)

- WASM plugins can only compute and log. They cannot call back into
  the tool registry (no `list_files`, no `calculator` from inside
  the plugin). For file/tool access, write a Lua skill instead.
- No WASI. The module has no filesystem, clock, or random source
  unless you provide it — and Phase 5 provides none of those.
- The fuel limit is per call, not per plugin lifetime. A plugin
  called a thousand times gets a thousand budgets.
