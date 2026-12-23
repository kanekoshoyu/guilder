# Guilder converter — OpenAPI (+ AsyncAPI WS) to Go + Python + Rust

Requirements: `docs/REQUIREMENTS-CONVERTER-GO-PYTHON-2026-12-23.md`
(CONV-GP-1.x, 2.3, 2.4, 3.x, 4.1, 4.2) and
`docs/REQUIREMENTS-CONVERTER-RUST-2026-12-23.md` (CONV-RS-1.x..5.x).
Converter version 0.4.0. Mister Sho 2026-12-23: the under-layer
client is never hand-written — this generator produces it, the
generated crate is published to crates.io for version management, and
the Guilder client connects the abstraction directly to it. No
middleware/HAL layer anywhere. Abstraction/codegen (`trading.yaml`
targets, CONV-GP-2.1/2.2) is a separate worker; this directory is
only the OpenAPI native-client converter (CONV-GP-2.3).

## Use

```sh
python3 converter/convert.py path/to/venue_rest_openapi.yaml \
    --out converter/examples/venue --go-package venue
# writes <out>/go/client.go and <out>/python/client.py

python3 converter/convert.py path/to/venue_rest_openapi.yaml \
    --out converter/examples/venue --languages rust \
    --rust-crate exchange-collection-venue --rust-crate-version 0.1.0
# writes <out>/rust/Cargo.toml and <out>/rust/src/lib.rs
# (--rust-crate also implies the rust target without --languages)

python3 converter/convert.py path/to/venue_rest_openapi.yaml \
    --ws-spec path/to/venue_ws_asyncapi.yaml \
    --out converter/examples/venue --languages rust \
    --rust-crate exchange-collection-venue --rust-crate-version 0.1.0
# additionally writes <out>/rust/src/ws.rs + src/ws_models.rs
# (AsyncAPI 3, Rust only)

python3 converter/convert.py path/to/venue_rest_openapi.yaml \
    --signing-descriptor path/to/x-signing.yaml \
    --out converter/examples/venue --languages rust \
    --rust-crate exchange-collection-venue --rust-crate-version 0.1.0
# additionally writes <out>/rust/src/signing.rs when the descriptor
# (or the spec's own info.x-signing) is a complete structured
# descriptor for a known scheme; see Signing below

python3 -m unittest discover -s converter/tests -v
```

Converter-time dependency: PyYAML. Generated runtime dependencies:
Go/Python none (stdlib only); Rust `reqwest` (rustls) + `serde` +
`serde_json` (`preserve_order`, so typed/`Value` map order survives
for msgpack signing), plus `tokio-tungstenite` 0.29 (rustls webpki
roots) + `futures-util` + `tokio` (net/io-util) only when `--ws-spec`
is given, plus `k256` + `sha3` + `rmp-serde` only when signing is
generated.

## Rust target

Publishable standalone crate (`[workspace]` detach, MIT, edition
2021): one `async fn` per `operationId`, typed params (optional =
`Option<T>`, arrays = `Vec<T>`), typed serde payloads
(`src/models.rs`) wherever the spec carries a schema — request
bodies and 2xx responses, including body-discriminated unions such
as Hyperliquid `/info` (`GetInfoOrOrdersRequest::MetaRequest`, …)
and `/exchange` (`PostExchangeRequest::PlaceOrderRequest`, …) —
auth header hook, `base_url` required with no mainnet default,
pinned spec-sha256 fail-closed, provenance consts `SPEC_VERSION` /
`SPEC_SHA256` / `CONVERTER_VERSION` / `OPERATION_COUNT`, DO NOT
EDIT headers, deterministic, rustfmt/clippy-clean by construction.
Raw `serde_json::Value` remains only where the spec has no schema.

Typed model rules: every `components/schemas` entry and every
inline schema (operation payloads, nested properties, WS messages)
becomes a named serde struct/enum/alias. Unknown enum values are
preserved (`Known(..)` / `Unknown(String)`, never `#[serde(other)]`
data loss); unknown object fields land in a flattened `extra` map;
`oneOf`/`anyOf` unions are score-dispatched (discriminator
enum/example match dominates, then declared/required fields) with
an `Unknown(serde_json::Value)` fallback, so overlapping
all-optional response shapes decode to the best-matching variant
and unmodelled payloads are preserved verbatim instead of crashing
or matching the wrong variant. A discriminator the spec leaves
unpinned (no enum/example, e.g. Hyperliquid
`SpotMetaAndAssetCtxsRequest.type`) is weak evidence: unmodelled
`type` values fall back to `Unknown` rather than that variant.

## Rust WebSocket target (AsyncAPI, CONV-RS-5.x)

`--ws-spec <asyncapi.yaml>` (Rust target only) generates
`src/ws.rs` + `pub mod ws;` in the same crate: `WsClient::connect
(ws_url, pinned_ws_sha256)` (explicit URL, no mainnet default;
`WS_SERVER_*` consts come from the spec's servers and are the
caller's explicit choice), generic raw `subscribe`/`unsubscribe`,
one typed `subscribe_<channel>` / `unsubscribe_<channel>` helper
per subscribe channel taking the generated subscription model
(e.g. `ws_models::SubL2Book`) and pinning the subscription `type`
from the spec (schema `type` enum wins over channel address),
`next_event()` returning the typed `ws_models::WsEvent` union
(one variant per `channel`-discriminated message, e.g.
`WsEvent::L2Book(L2BookEvent)`, plus `Unknown(Value)`;
`Ok(None)` on server close; `next_event_raw()` keeps raw JSON),
`ping()` when the spec models a ping message, provenance consts
`WS_SPEC_VERSION` / `WS_SPEC_SHA256` / `WS_CHANNEL_COUNT` /
`WS_CHANNELS`, pinned-sha256 fail-closed like REST. Because
tokio-tungstenite ignores proxy env vars, `connect` tunnels through
an `http://` CONNECT proxy from `HTTPS_PROXY`/`HTTP_PROXY` when set
(honouring `NO_PROXY`); direct otherwise. Public channels need no
auth; user channels carry the address in the subscription. WS
`post` action signing uses the same generated `signing` module as
REST `/exchange` when a descriptor is supplied (below).

## Signing generation (x-signing)

Rust target only. Signing is generated (`src/signing.rs` +
`pub mod signing;`, deps `k256`/`sha3`/`rmp-serde`) only from a
complete structured `x-signing` descriptor for a known scheme —
currently `hyperliquid-eip712-msgpack-phantom-agent` (msgpack
action hash + EIP-712 `Agent(string source,bytes32 connectionId)`
secp256k1 signing: `sign_l1_action`, `eip712_digest`,
`action_msgpack`, `Network::{Mainnet,Testnet}` source strings,
vault/expiresAfter layout, `{r,s,v}` signature). The descriptor
may live in the spec as `info.x-signing`, or be supplied as an
overlay file (`--signing-descriptor x-signing.yaml`, mapping with
an `x-signing:` key or the descriptor itself) when the upstream
spec's `x-signing` is absent/incomplete. An explicitly supplied
descriptor that is incomplete or names an unknown scheme fails
closed; an incomplete `x-signing` merely present in the spec
generates nothing — signing is never invented from prose
(`info.x-auth` text is not machine-readable). User-signed EIP-712
typed-data actions (withdraw/transfer style) and SLH-DSA `/core`
auth are not generated by this scheme.

Exact upstream gap (Hyperliquid, verified 2026-12-23):
`asset/hyperliquid_rest_openapi.yaml` spec 1.1.0 `info.x-signing`
is `{transport: wallet-body-signing, algorithms: [SLH-DSA],
mechanism: wallet-body-signing, scheme: null, …}` — SLH-DSA is the
testnet-only `/core` scheme, not `/exchange`; there is no EIP-712
domain (Exchange/1/1337/0x0…0), no phantom-agent source strings
(mainnet `a` / testnet `b`), no msgpack action-hash construction
(nonce u64 BE, vault flag+address, expiresAfter layout), and no
signature format. `examples/hyperliquid/x-signing.yaml` supplies
exactly that mapping as an overlay until the upstream spec carries
it as `info.x-signing`.

## What is generated

- One method per `operationId` (Python `snake_case`, Go `PascalCase`
  with a typed `<Method>Params` struct; optional Go scalars are
  pointers, nil = omitted; Python params are keyword-only, typed,
  optional = `None` = omitted).
- Path/query/header params typed from the schema (`integer` formats
  map to Go `int8..uint64`; arrays repeat the query key; booleans
  encode as `true`/`false`). Enum schemas use the underlying type.
- JSON body passthrough (Go/Python; Rust bodies are typed models
  where the spec carries a schema, see Rust target): dict/struct
  bodies are JSON-encoded;
  `bytes`/`str` (Go `[]byte`/`string`) bodies pass through untouched,
  which is how a caller sends a form-encoded body when a spec declares
  one (Lighter declares form/multipart for most POSTs — signing and
  body construction stay hand-written, see below).
- Raw JSON response passthrough (Python parsed `Any`, Go
  `json.RawMessage`; Rust typed models where modelled): unknown
  fields/enum values never crash decode (CONV-GP-3.3). Non-2xx
  raises/returns an error carrying status and the raw body.
- Provenance consts `SPEC_VERSION` / `SPEC_SHA256` /
  `CONVERTER_VERSION` / `OPERATION_COUNT` (Go: `SpecVersion` etc.).
  Constructor verifies a pinned expected sha256 and fails closed on
  mismatch (CONV-GP-3.1). `base_url`/`baseURL` is required — the
  generated client never defaults to a mainnet endpoint.
- Auth header hook (CONV-GP-3.2): Python `auth_headers=` callable
  or mapping, Go `Client.AuthHeaders`, Rust `with_auth_headers`.
  Signing is generated for the Rust target only from a complete
  structured `x-signing` descriptor (see Signing); auth-token
  lifecycle is NOT generated (WebSocket is generated for the Rust
  target from AsyncAPI, see above; Go/Python WS is not). Explicit
  header parameters win over the hook (case-insensitive in Python;
  `Header.Set` in Go).
- Header says DO NOT EDIT; regeneration is deterministic — operations
  sorted by (path, method), no timestamps or absolute paths, same spec
  in = byte-identical out (CONV-GP-2.4). Go output is gofmt-clean by
  construction (verified with `gofmt -l`, `go vet`, `go build`).

## Fail-closed validation (CONV-GP-1.x)

No output is written (everything is generated in memory first) on:
non-OpenAPI-3.x spec, missing `info.version`/`paths`, missing or
duplicate `operationId`, generated method-name collision after
sanitisation (e.g. `foo-bar` vs `foo_bar`), dangling `$ref` (named in
the error), external `$ref`, undeclared path placeholder, unsupported
parameter location. Same for the WS spec: non-AsyncAPI-3.x, missing
`info.version`/`channels`, dangling/external `$ref`, no subscribe
channel, helper-name collision, bad/templated server, or
`--ws-spec` without the Rust target. Same for an explicitly
supplied `--signing-descriptor`: unknown scheme, missing
domain/agent/action-hash fields, or `--signing-descriptor` without
the Rust target.

Tolerated quirk: a parameter whose `required` is not a bool is treated
as optional. Lighter's `aggregatedTrades` carries description strings
in `required` (e.g. `"perps,spot,bo comma-separated"`); only
`required: true` makes a parameter required.

## Lighter proof (CONV-GP-4.1/4.2)

`examples/lighter/{go,python}/` is generated from
exchange-collection `asset/lighter_rest_openapi.yaml`
(spec 1.0.0, sha256
`db81978662013fc22547e0d544b5225964c319ec7c3b2fa57eb75e89c4e8aa98`):
95 operations in the spec, 95 methods generated in each language.
Regenerate with:

```sh
python3 converter/convert.py \
  ~/workspace/exchange-collection-collector/asset/lighter_rest_openapi.yaml \
  --out converter/examples/lighter --go-package lighter
```

Tests import the generated Python client and exercise it against a
mocked transport. Any live call is testnet read-only status only
(`GET /` on `https://api.testnet.lighter.xyz`, the testnet server
named in the spec); no mainnet, no credentials, no orders.

## Hyperliquid proof (CONV-RS-4.1..4.4, 5.4)

`examples/hyperliquid/rust/` is the generated crate
`exchange-collection-hyperliquid` 0.1.0 (crates.io name checked free
via API, 404, before generation), from exchange-collection
`asset/hyperliquid_rest_openapi.yaml` (spec 1.1.0, sha256
`0df8bd8fb8f84deca98b736594d6756b452712dcf13ed9d3a3c64c6411ed2bbc`)
plus `asset/hyperliquid_ws_asyncapi.yaml` (AsyncAPI 3.0.0, spec
2.1.0, sha256
`937b5e01e233772768bbb706e43e4ad82f44d15a8595a41adc4eee12139e8bef`):
3 REST operations, 3 async methods generated
(`get_info_or_orders` POST `/info`, `post_exchange` POST `/exchange`,
`post_core_action` POST `/core`) — the many `/info` request types
are body-discriminated (`body.type`), not separate operations, that
is the honest shape of the spec — and 30 WS channels (27 subscribe
channels with `subscribe_*`/`unsubscribe_*` helpers, plus
`subscriptionResponse`/`post`/`ping` control channels; servers
`WS_SERVER_PRODUCTION` mainnet / `WS_SERVER_DEVELOPMENT` testnet
from the spec). Regenerate with:

```sh
python3 converter/convert.py \
  ~/workspace/exchange-collection-collector/asset/hyperliquid_rest_openapi.yaml \
  --ws-spec ~/workspace/exchange-collection-collector/asset/hyperliquid_ws_asyncapi.yaml \
  --signing-descriptor converter/examples/hyperliquid/x-signing.yaml \
  --out converter/examples/hyperliquid --languages rust \
  --rust-crate exchange-collection-hyperliquid --rust-crate-version 0.1.0
cd converter/examples/hyperliquid/rust
cargo check && cargo clippy --all-targets -- -D warnings && cargo fmt --check
cargo test
cargo publish --dry-run
```

Live proofs, public read-only, testnet only, no keys/orders/
mainnet: typed `POST /info {"type":"meta"}`
(`GetInfoOrOrdersRequest::MetaRequest` ->
`GetInfoOrOrdersResponse::MetaResponse`) and a typed BTC `l2Book`
WS subscription (`SubL2Book` -> `WsEvent::L2Book`; public channels
need no auth to subscribe; ack + l2Book events with best bid/ask
printed). Offline signing proof: `rust/tests/typed_and_signing.rs`
checks the generated signing digest against the hand-written
client's known-answer vectors (official Python SDK digests,
mainnet source `a` / testnet source `b`) and deterministic RFC
6979 signing with a throwaway key; no funds, nothing submitted.
Simple testing script:
`converter/examples/hyperliquid/smoke-test.sh` (gate +
`cargo run --example info-meta` + `cargo run --example ws-l2book`,
hand-written smoke examples beside the generated crate). Publish
path: `.github/workflows/publish-exchange-collection-hyperliquid.yml`
— Mister Sho 2026-12-23 18:22: do NOT publish yet, workflow is
`workflow_dispatch` only and must not be run; ONE PR for his
review, no merge.

Honest gaps: upstream `info.x-signing` is incomplete/wrong for
`/exchange` (exact gap under Signing above), so Hyperliquid
signing generation currently depends on the
`examples/hyperliquid/x-signing.yaml` overlay; user-signed EIP-712
typed-data actions and SLH-DSA `/core` auth are not generated.
Spec modelling gaps stay visible in the types: e.g.
`SpotMetaAndAssetCtxsRequest.type` is unpinned in the spec, so an
unmodelled `/info` type decodes as `Unknown(Value)` (deserialize
the concrete request type directly if needed), and several
`/exchange` request schemas model `nonce`/`a` as JSON numbers
(`f64` in Rust) rather than integers. WS
reconnect/resync/subscription-budget lifecycle is the caller's
(above the generated client), not generated.
