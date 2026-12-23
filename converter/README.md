# Guilder converter — OpenAPI to Go + Python + Rust

Requirements: `docs/REQUIREMENTS-CONVERTER-GO-PYTHON-2026-12-23.md`
(CONV-GP-1.x, 2.3, 2.4, 3.x, 4.1, 4.2) and
`docs/REQUIREMENTS-CONVERTER-RUST-2026-12-23.md` (CONV-RS-1.x..4.x).
Converter version 0.2.0. Mister Sho 2026-12-23: the under-layer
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

python3 -m unittest discover -s converter/tests -v
```

Converter-time dependency: PyYAML. Generated runtime dependencies:
Go/Python none (stdlib only); Rust `reqwest` (rustls) + `serde_json`.

## Rust target

Publishable standalone crate (`[workspace]` detach, MIT, edition
2021): one `async fn` per `operationId`, typed params (optional =
`Option<T>`, arrays = `Vec<T>`), JSON body passthrough, raw JSON
response (`serde_json::Value`), auth header hook only, `base_url`
required with no mainnet default, pinned spec-sha256 fail-closed,
provenance consts `SPEC_VERSION` / `SPEC_SHA256` /
`CONVERTER_VERSION` / `OPERATION_COUNT`, DO NOT EDIT headers,
deterministic, rustfmt/clippy-clean by construction.

## What is generated

- One method per `operationId` (Python `snake_case`, Go `PascalCase`
  with a typed `<Method>Params` struct; optional Go scalars are
  pointers, nil = omitted; Python params are keyword-only, typed,
  optional = `None` = omitted).
- Path/query/header params typed from the schema (`integer` formats
  map to Go `int8..uint64`; arrays repeat the query key; booleans
  encode as `true`/`false`). Enum schemas use the underlying type.
- JSON body passthrough: dict/struct bodies are JSON-encoded;
  `bytes`/`str` (Go `[]byte`/`string`) bodies pass through untouched,
  which is how a caller sends a form-encoded body when a spec declares
  one (Lighter declares form/multipart for most POSTs — signing and
  body construction stay hand-written, see below).
- Raw JSON response passthrough (Python parsed `Any`, Go
  `json.RawMessage`): unknown fields/enum values never crash decode
  (CONV-GP-3.3). Non-2xx raises/returns an error carrying status and
  the raw body.
- Provenance consts `SPEC_VERSION` / `SPEC_SHA256` /
  `CONVERTER_VERSION` / `OPERATION_COUNT` (Go: `SpecVersion` etc.).
  Constructor verifies a pinned expected sha256 and fails closed on
  mismatch (CONV-GP-3.1). `base_url`/`baseURL` is required — the
  generated client never defaults to a mainnet endpoint.
- Auth header hook only (CONV-GP-3.2): Python `auth_headers=` callable
  or mapping, Go `Client.AuthHeaders`. Signing, auth-token lifecycle
  and WebSocket are NOT generated. Explicit header parameters win over
  the hook (case-insensitive in Python; `Header.Set` in Go).
- Header says DO NOT EDIT; regeneration is deterministic — operations
  sorted by (path, method), no timestamps or absolute paths, same spec
  in = byte-identical out (CONV-GP-2.4). Go output is gofmt-clean by
  construction (verified with `gofmt -l`, `go vet`, `go build`).

## Fail-closed validation (CONV-GP-1.x)

No output is written (both languages are generated in memory first) on:
non-OpenAPI-3.x spec, missing `info.version`/`paths`, missing or
duplicate `operationId`, generated method-name collision after
sanitisation (e.g. `foo-bar` vs `foo_bar`), dangling `$ref` (named in
the error), external `$ref`, undeclared path placeholder, unsupported
parameter location.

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

## Hyperliquid proof (CONV-RS-4.1..4.4)

`examples/hyperliquid/rust/` is the generated crate
`exchange-collection-hyperliquid` 0.1.0 (crates.io name checked free
via API, 404, before generation), from exchange-collection
`asset/hyperliquid_rest_openapi.yaml` (spec 1.1.0, sha256
`0df8bd8fb8f84deca98b736594d6756b452712dcf13ed9d3a3c64c6411ed2bbc`):
3 operations in the spec, 3 async methods generated
(`get_info_or_orders` POST `/info`, `post_exchange` POST `/exchange`,
`post_core_action` POST `/core`). The many `/info` request types are
body-discriminated (`body.type`), not separate operations — that is
the honest shape of the spec, not missing generation. Regenerate
with:

```sh
python3 converter/convert.py \
  ~/workspace/exchange-collection-collector/asset/hyperliquid_rest_openapi.yaml \
  --out converter/examples/hyperliquid --languages rust \
  --rust-crate exchange-collection-hyperliquid --rust-crate-version 0.1.0
cd converter/examples/hyperliquid/rust
cargo check && cargo clippy -- -D warnings && cargo fmt --check
cargo publish --dry-run
```

Live proof: public read-only `POST /info {"type":"meta"}` against
the testnet base URL only; no keys, no signing, no orders, no
mainnet. Simple testing script:
`converter/examples/hyperliquid/smoke-test.sh` (gate +
`cargo run --example info-meta`, hand-written smoke example beside
the generated crate). Publish path:
`.github/workflows/publish-exchange-collection-hyperliquid.yml` —
Mister Sho 2026-12-23 18:22: do NOT publish yet, workflow is
`workflow_dispatch` only and must not be run; ONE PR for his
review, no merge.

Honest gaps: WebSocket is NOT generated (AsyncAPI modelling is a
separate spec); Hyperliquid signing (EIP-712/msgpack body signing
for `/exchange`) is NOT generated — the crate exposes the auth
header hook and raw body passthrough, signing stays with the caller
above the generated client. No typed request/response structs in
v1: bodies and responses are raw `serde_json::Value` passthrough.
