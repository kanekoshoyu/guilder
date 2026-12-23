#!/bin/sh
# Simple testing script for the generated Hyperliquid Rust crate.
# Gate (check/clippy/fmt/test incl. offline signing known-answer
# vectors) + live read-only typed testnet /info meta call + live
# public typed testnet BTC l2Book WebSocket subscription.
# No keys, no orders, no mainnet, no publishing.
set -eu
cd "$(dirname "$0")/rust"
cargo check
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo test
cargo run --example info-meta
cargo run --example ws-l2book
