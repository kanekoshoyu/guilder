#!/usr/bin/env bash
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
(cd abstraction/codegen && cargo run -q)
git diff --exit-code -- abstraction/target client/guilder-client-template
cargo clippy -p guilder-abstraction -p guilder-middleware -p guilder-core --all-targets
cargo check -p guilder-abstraction -p guilder-middleware -p guilder-core --all-targets
cargo test -p guilder-abstraction -p guilder-middleware -p guilder-core
