#!/usr/bin/env bash
# Dream Agent 1.0.0 — install from source.
#
# Builds the `dream` binary with cargo and installs it to
# ~/.local/bin (or $PREFIX/bin when PREFIX is set), then verifies
# it runs. No network access beyond what cargo needs to fetch
# crates; no sudo, no system-wide install.
#
# Usage (from a checkout of the dream-agent repository):
#   ./scripts/install.sh
#   PREFIX=/opt/dream ./scripts/install.sh
#
# After installing, make sure ~/.local/bin is on your PATH:
#   export PATH="$HOME/.local/bin:$PATH"
# Then run:
#   dream doctor     # health check for the install
#   dream benchmark  # the public benchmark suite (Demo provider)
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"

echo "Dream Agent 1.0.0 — install from source"
echo "repo:   $REPO_DIR"
echo "target: $BIN_DIR/dream"
echo

if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo is not on PATH." >&2
    echo "Install Rust first: https://rustup.rs" >&2
    echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y" >&2
    echo "  source ~/.cargo/env" >&2
    exit 1
fi

echo "Rust: $(rustc --version)"
echo "Building (release, this takes a few minutes on first run)…"
cargo build --release -p dream-cli --manifest-path "$REPO_DIR/Cargo.toml"

mkdir -p "$BIN_DIR"
cp "$REPO_DIR/target/release/dream" "$BIN_DIR/dream"
chmod +x "$BIN_DIR/dream"

echo
echo "Verifying the install…"
"$BIN_DIR/dream" --version
if "$BIN_DIR/dream" doctor; then
    echo "doctor: healthy"
else
    echo "doctor: reported a problem (see above) — the binary itself runs; fix the flagged item and re-run 'dream doctor'."
fi

echo
echo "Installed: $BIN_DIR/dream"
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "Note: $BIN_DIR is not on your PATH yet. Add it:"; echo "  export PATH=\"$BIN_DIR:\$PATH\"";;
esac
echo "Try: dream run \"Create a file with a hello message\" --mode autonomous"
