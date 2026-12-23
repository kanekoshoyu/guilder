# Guilder converter — OpenAPI to Go + Python

Requirements: `docs/REQUIREMENTS-CONVERTER-GO-PYTHON-2026-12-23.md`
(CONV-GP-1.x, 2.3, 2.4, 3.x, 4.1, 4.2). Converter version 0.1.0.
Abstraction/codegen (`trading.yaml` targets, CONV-GP-2.1/2.2) is a
separate worker; this directory is only the OpenAPI native-client
converter (CONV-GP-2.3).

## Use

```sh
python3 converter/convert.py path/to/venue_rest_openapi.yaml \
    --out converter/examples/venue --go-package venue
# writes <out>/go/client.go and <out>/python/client.py
python3 -m unittest discover -s converter/tests -v
```

Converter-time dependency: PyYAML. Generated runtime dependencies:
none — Go `net/http`, Python `urllib`, stdlib only.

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
