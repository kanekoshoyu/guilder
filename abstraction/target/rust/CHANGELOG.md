# Changelog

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
