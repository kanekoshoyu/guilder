#!/bin/sh
# Simple testing script for the generated Hyperliquid Rust crate.
# Gate (check/clippy/fmt) + live read-only testnet /info meta call.
# No keys, no signing, no orders, no mainnet, no publishing.
set -eu
cd "$(dirname "$0")/rust"
cargo check
cargo clippy -- -D warnings
cargo fmt --check
cargo run --example info-meta
