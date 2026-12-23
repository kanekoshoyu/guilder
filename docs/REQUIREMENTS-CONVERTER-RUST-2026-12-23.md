# Guilder Converter Rust Target — Requirements (Mister Sho 2026-12-23 18:18)

Direction fixed by Mister Sho correction: under the Guilder abstraction
must NOT be hand-written. The exchange-collection generator produces
the venue client (e.g. Hyperliquid); the generated client is published
to crates.io for version management; the Guilder client connects the
abstraction directly to the generated client. No middleware/HAL layer
anywhere. This extends the Go/Python converter
(`docs/REQUIREMENTS-CONVERTER-GO-PYTHON-2026-12-23.md`, CONV-GP-*);
spec validation, determinism and fail-closed rules carry over.

## Stage 1 — Spec validation (unchanged)
- CONV-RS-1.1 OpenAPI 3.x YAML only; invalid spec = fail, no output.
- CONV-RS-1.2 Missing/duplicate `operationId` = fail-closed; generated
  Rust method-name collision after sanitisation = fail-closed.
- CONV-RS-1.3 Dangling/external `$ref` = fail-closed, named in error.

## Stage 2 — Rust crate generation
- CONV-RS-2.1 `--rust-crate <name>` writes a publishable crate
  (`Cargo.toml` + `src/lib.rs`) under `<out>/rust/`; invalid crate
  name/version = fail-closed. The crate is standalone (`[workspace]`
  detach) so it versions and publishes on its own.
- CONV-RS-2.2 One `async fn` per `operationId` (snake_case), typed
  path/query/header params (optional = `Option<T>`, arrays = `Vec<T>`
  repeating the query key), JSON body passthrough
  (`serde_json::Value`; `Option<Value>` when the body is optional).
- CONV-RS-2.3 Runtime deps: `reqwest` (rustls) + `serde_json` only.
  Raw JSON response passthrough (`serde_json::Value`); non-2xx is an
  error carrying status and raw body.
- CONV-RS-2.4 Header says DO NOT EDIT (both files); regeneration is
  deterministic — same spec in = byte-identical out; generated Rust
  is rustfmt-clean and clippy-clean by construction.

## Stage 3 — Provenance / boundary
- CONV-RS-3.1 Consts `SPEC_VERSION` / `SPEC_SHA256` /
  `CONVERTER_VERSION` / `OPERATION_COUNT` in `src/lib.rs`; constructor
  verifies a pinned expected sha256 and fails closed on mismatch.
- CONV-RS-3.2 Signing/auth lifecycle are NOT generated; generated
  client exposes an auth header hook only (`AuthHeaderHook`).
  Venue signing (e.g. Hyperliquid EIP-712 body signing) stays
  outside the generated crate — honest gap, not faked. WebSocket
  generation added later as Stage 5 (CONV-RS-5.x) below.
- CONV-RS-3.3 `base_url` is required and explicit; the generated
  client never defaults to a mainnet endpoint. Empty = error.
- CONV-RS-3.4 Enum handling tolerant: unknown values never crash
  decode (raw JSON passthrough).

## Stage 4 — Hyperliquid proof + publish path
- CONV-RS-4.1 Generated from exchange-collection
  `asset/hyperliquid_rest_openapi.yaml` into
  `converter/examples/hyperliquid/rust/`, crate name
  `exchange-collection-hyperliquid` (crates.io name checked free via
  API before generation). Operation count stated honestly — the spec
  models 3 operations (`POST /info`, `POST /exchange`, `POST /core`);
  the many `/info` request types are body-discriminated, not separate
  operations.
- CONV-RS-4.2 Gate: converter unit tests, `cargo check`,
  `cargo clippy -- -D warnings`, `cargo fmt --check`,
  `cargo publish --dry-run` on the generated crate.
- CONV-RS-4.3 Live proof is a public read-only `/info` call only
  (testnet base URL, no keys, no signing, no orders, no mainnet).
- CONV-RS-4.4 Publish workflow
  `.github/workflows/publish-exchange-collection-hyperliquid.yml`
  (`CARGO_REGISTRY_TOKEN` secret, version-not-already-published
  check, dry-run before publish). Mister Sho 2026-12-23 18:22: do
  NOT publish to crates.io yet — workflow is `workflow_dispatch`
  only and must not be run; ONE PR for his review, no merge.
  Workers produce local commits only; simple testing scripts over
  ceremony.

## Stage 5 — AsyncAPI WebSocket generation (2026-12-23, WS diagnosis:
## spec OK, converter missing, public subscribe needs no auth)
- CONV-RS-5.1 `--ws-spec <asyncapi.yaml>` (Rust target only) parses
  AsyncAPI 3 servers/channels/messages; invalid spec (non-3.x,
  missing info.version/channels, dangling/external `$ref`, no
  subscribe channel, helper collision, bad/templated server) =
  fail-closed, no output. Subscribe channel = message payload with
  `method` enum containing `subscribe` + `subscription` object;
  subscription `type` from the subscription schema's type enum,
  channel address as fallback.
- CONV-RS-5.2 Generates `src/ws.rs` + `pub mod ws;` in the same
  crate: provenance `WS_SPEC_VERSION` / `WS_SPEC_SHA256` /
  `WS_CHANNEL_COUNT` / `WS_CHANNELS`, `WS_SERVER_*` consts from spec
  servers (explicit caller choice, never a connect default),
  `WsClient::connect(ws_url, pinned_ws_sha256)` fail-closed on pin
  mismatch / empty URL, generic `subscribe`/`unsubscribe`, one
  `subscribe_<channel>`/`unsubscribe_<channel>` helper per subscribe
  channel, `next_event()` raw JSON passthrough (`Ok(None)` on
  server close), `ping()` when the spec models ping. Typed payload
  structs NOT generated in v1 (raw `serde_json::Value`, as REST).
- CONV-RS-5.3 WS runtime deps only when `--ws-spec` given:
  `tokio-tungstenite` 0.29 (rustls webpki roots, matching repo
  `client/` version) + `futures-util` + `tokio` (net/io-util).
  tokio-tungstenite ignores proxy env, so connect tunnels via HTTP
  CONNECT when `HTTPS_PROXY`/`HTTP_PROXY` is set (honouring
  `NO_PROXY`), direct otherwise. Reconnect/resync/subscription
  budget lifecycle is above the generated client, not generated.
- CONV-RS-5.4 Hyperliquid proof: regenerated from REST spec +
  `asset/hyperliquid_ws_asyncapi.yaml` (30 channels, 27 subscribe
  helpers); gate = converter tests + cargo check/clippy/fmt; live
  proof = public read-only BTC `l2Book` on testnet WS only
  (`examples/ws-l2book.rs`, no keys/signing/orders/mainnet).

## Not wanted
- No HAL/middleware terminology or layer. No hand-edited generated
  files. No hand-written under-layer client presented as final.
- No mainnet trading/funding/credentials in proofs.
