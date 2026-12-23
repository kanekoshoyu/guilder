# Guilder Converter Go + Python — Requirements (Mister Sho 2026-12-23)

Direction fixed: abstraction first (done, trading.yaml 0.2.0, PR #23).
Now converter Go/Python. HAL naming banned; middleware rename is a
separate worker — this work must not touch it.

## Stage 1 — Spec validation
- CONV-GP-1.1 Converter accepts OpenAPI 3.x YAML (exchange-collection
  `asset/{venue}_rest_openapi.yaml` shape); invalid spec = fail, no output.
- CONV-GP-1.2 Every operation needs operationId; missing/duplicate = fail-closed.
- CONV-GP-1.3 Dangling `$ref` = fail-closed, named in error.

## Stage 2 — Native client generation
- CONV-GP-2.1 `trading.yaml` codegen gains a Go target: generated package
  with structs, enums, interfaces (traits), constants.
- CONV-GP-2.2 Python target gains provenance parity with Rust:
  `TRADING_YAML_VERSION` + `TRADING_YAML_SHA256` consts. Go same consts.
- CONV-GP-2.3 OpenAPI converter emits Go and Python native REST clients:
  one method per operation, typed params, JSON body, stdlib only
  (Go net/http, Python urllib) — no third-party runtime deps.
- CONV-GP-2.4 Generated code is never hand-edited; header says so;
  regeneration is deterministic (same spec in = byte-identical out).

## Stage 3 — Provenance / Guilder wrapper boundary
- CONV-GP-3.1 Every generated client carries spec version, spec sha256,
  converter version as consts; constructor verifies expected sha256
  when pinned and fails closed on mismatch.
- CONV-GP-3.2 Signing/auth/WS lifecycle are NOT generated (hand-written
  once, shared); generated client exposes auth header hook only.
- CONV-GP-3.3 Enum handling tolerant: unknown values never crash decode
  (raw JSON passthrough for responses in v1).

## Stage 4 — Tests / proof
- CONV-GP-4.1 Proven on Lighter spec (exchange-collection asset):
  generated Python imports + unit tests pass; generated Go passes
  `gofmt`/`go vet` when toolchain present, else syntax-checked and
  the gap stated honestly.
- CONV-GP-4.2 Testnet only for any live call; no mainnet, no credentials,
  no orders. Read-only status call at most.
- CONV-GP-4.3 Rust touched = clippy + check + tests gate evidence.
- CONV-GP-4.4 One PR (guilder repo), collector pattern, merge under
  standing delegation. Scores per stage reported /10 honestly.

## Not wanted
- No HAL terminology. No hand-edited generated files. No fake clients
  for venues not proven. No mainnet trading/funding/credentials.
