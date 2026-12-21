//! Example Dream Agent WASM plugin.
//!
//! Pure compute, no imports: it cannot touch the host, the
//! filesystem, the process table or the network. The host calls
//! `add(a, b)` and reads the description string from memory via
//! `describe()` / `describe_len()`. Build with:
//!
//! ```sh
//! cargo build -p example-wasm --target wasm32-unknown-unknown --release
//! cp target/wasm32-unknown-unknown/release/example_wasm.wasm ../example.wasm
//! ```
#![no_std]

use core::panic::PanicInfo;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // No unwinding in a no_std WASM plugin; the host's fuel limit
    // turns a hang into a trap instead of an infinite loop.
    loop {}
}

static DESCRIPTION: &[u8] = b"example-wasm v1: add plugin (a + b)";

/// Add two integers. The host calls this through the Dream Agent
/// WASM ABI (`run_i32("add", [a, b])`).
#[no_mangle]
pub extern "C" fn add(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}

/// Pointer to the description string in linear memory.
#[no_mangle]
pub extern "C" fn describe() -> i32 {
    DESCRIPTION.as_ptr() as i32
}

/// Length of the description string in bytes.
#[no_mangle]
pub extern "C" fn describe_len() -> i32 {
    DESCRIPTION.len() as i32
}
