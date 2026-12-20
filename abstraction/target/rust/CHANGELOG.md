# Changelog

## 0.1.30 — 2026-12-21

- `trading.yaml` is now the ONLY abstraction source. The
  hand-written `exchange` and `liquidation` modules are deleted;
  their types/traits/constants are declarative yaml entries and
  their impl blocks live in yaml `rust_impls`, emitted by codegen
  into the single generated file (lib.rs is generated too).
- Root-only uniformity: ALL items flat at crate root, no
  submodules. Root names/signatures/bodies identical to 0.1.29;
  the `exchange::`/`liquidation::` paths are deliberately removed
  and must not be restored (grouping is by yaml section only).
- Codegen extended: constants, enum variant fields, derives,
  tuple structs, supertraits, per-method async/default bodies.

## 0.1.29 — 2026-12-20

Additions so an exchange purely implements the abstraction plus its
config (no extra venue-side functions):

- `exchange` module (hand-written): `Exchange` supertrait,
  `ExchangeHandle` (blanket forwarding), `Environment`,
  `LedgerKind`/`LedgerBalance` (+ `PERP_LEDGER_TOKEN` sentinel,
  abstraction-owned), `AccountSnapshot`, `ExchangeError` taxonomy
  (classification of venue strings stays in the venue adapter),
  `BudgetSnapshot`, `AgentApproval`, `ClientOrderId` (new `uuid`
  dependency), `InstrumentRules`.
- `liquidation` module (hand-written): `LiqPosition`,
  `PositionSide`, `Flow`, `MarkInfo`, `LiquidationMap` data struct,
  `LiquidationMapSource` / `LiquidationPositionSource` traits.
  Compute stays in guilder-core (`LiquidationMapCompute`).
- Generated `guilder_abstraction` module unchanged from 0.1.28.
  Codegen only rewrites `guilder_abstraction.rs`; the hand-written
  modules beside it must not be overwritten.
