# Unit Test Report — Dual Mode (JSON test / MsgPack packed)

Date: 2026-12-23 · Base: main `b194466` (PR #26 merged) · Converter 0.5.0
Rule (Mister Sho): local unit tests first, both modes run, then one PR. No publish.

## The two modes — same parsing, same struct

Parsing is an internal process. One typed struct, two wire forms:

| Mode | Form | Use | API |
|---|---|---|---|
| Test / debug | JSON string, human-readable | tests, debugging, venue wire (Hyperliquid sends JSON — cannot change) | `from_json_str` / `to_json_string`, `models::from_json` / `to_json` |
| Packed / production | MsgPack binary, smaller | internal packing where we control both ends | `from_msgpack_slice` / `to_msgpack_vec`, `models::from_msgpack` / `to_msgpack` |

Both modes decode into the **same** typed struct (`WsEvent`, `MetaResponse`, …),
so debugging in JSON shows exactly what production parses from MsgPack.
Round-trip JSON → typed → MsgPack → typed → JSON is unit-tested and equal.

## Results (local, this run)

| Suite | Command | Result |
|---|---|---|
| Converter (Python) | `python3 -m unittest discover -s converter/tests` | **58 tests OK** (1.097s) |
| Generated HL client | `cargo test --release` in `converter/examples/hyperliquid/rust` | **7/7 passed** |
| HL venue client lib | `cargo test -p guilder-client-hyperliquid --lib` | **53/53 passed** |

Dual-mode cases covered in `tests/typed_and_signing.rs`:

- `ws_event_dispatches_l2book_and_preserves_unknown_channel` — JSON in,
  MsgPack pack (asserts packed < JSON bytes), unpack, back to JSON, equal.
  Unknown channel preserved, not dropped.
- `models_json_msgpack_round_trip_same_struct` — MetaResponse JSON → typed →
  MsgPack → typed → JSON, equal.
- `info_request_dispatches_on_type_and_preserves_unknown`,
  `meta_response_dispatches_to_meta_not_all_mids`,
  `unknown_enum_value_preserved` — typed dispatch, unknown values kept.
- `signing_digest_matches_handwritten_known_answers`,
  `signing_is_deterministic_rfc6979` — generated signing = handwritten
  known answers (mainnet + testnet digests), deterministic.

## Performance (measured 2026-12-23, release, l2Book 20+20 levels)

| Path | ns/op | vs handwritten |
|---|---:|---:|
| Handwritten envelope Value+from_value | 29,961 | 1.0x |
| JSON test mode `WsEvent::from_json_str` | 9,303 | 3.2x faster |
| MsgPack packed `WsEvent::from_msgpack_slice` | 12,173 | wire 939B vs 1,438B JSON |
| Action msgpack (signing) | 406 | 6x faster, bytes identical |

Honest note: MsgPack decode is not faster than JSON for this payload;
its win is smaller wire. JSON channel-first dispatch is the fast path.

## Future pointer — mock / hexagonal testing (NOT implemented)

Known tools, deliberately not implemented now (Mister Sho 2026-12-23:
know they exist, do not build yet). When we want hexagonal-architecture
mock testing of generated clients against specs:

- **Prism** — OpenAPI spec → local REST mock server; also proxy-validates
  real traffic against the spec.
- **Microcks** — OpenAPI + AsyncAPI mock + conformance; the AsyncAPI
  project's own client tests use it (WebSocket mock).
- **Schemathesis** — property/fuzz requests generated from OpenAPI spec
  against a real server (e.g. testnet), checks schema + 5xx.
- Spec lint/validation: Spectral / Redocly / AsyncAPI validator
  (we already have our own spec validator in exchange-collection).

Planned local order when adopted: unit tests (this report) →
Prism REST mock + Microcks WS mock → Schemathesis + testnet smoke.
