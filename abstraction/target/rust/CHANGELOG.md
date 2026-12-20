# Changelog

## 0.1.31 — 2026-12-21

- Restore the 0.1.29 `exchange::` / `liquidation::` module paths
  (uniformity): `trading.yaml` gains a `modules:` section listing
  each module's items verbatim from 0.1.29, and codegen emits them
  as inline re-export modules in the generated lib.rs. Still no
  hand-written modules; every item is defined once in the single
  generated file and also re-exported at the crate root.
- Interface is now identical to 0.1.29 at root AND module paths;
  adopting from 0.1.29 needs zero code changes either way.
- 0.1.30 was superseded before publish (it dropped the module
  paths); do not publish it.

## 0.1.30 — 2026-12-21 (superseded by 0.1.31, unpublished)

- `trading.yaml` is now the ONLY abstraction source. The
  hand-written `exchange` and `liquidation` modules are deleted;
  their types/traits/constants are declarative yaml entries and
  their impl blocks live in yaml `rust_impls`, emitted by codegen
  into the single generated file (lib.rs is generated too).
- Public API unchanged from 0.1.29 (same names at crate root;
  `exchange::`/`liquidation::` module paths are gone).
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
