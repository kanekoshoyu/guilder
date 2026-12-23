# Changelog

## No middleware layer — 2026-12-23
- Mister Sho hard order: no middleware layer, maintenance impossible. `guilder-hal`, `guilder-middleware` and `guilder-client-hyperliquid` deleted from crates.io (404) and obliterated from the project; nothing republished. `middleware/` crate, `publish-middleware.yml`, and HL `middleware_adapter.rs` (GuilderClient facade / VenueHooks / MiddlewareConfig) removed from the repo.
- Architecture: above = guilder-abstraction (+ guilder-core); below = each exchange implements the abstraction directly, using the exchange-collection **generated** client underneath — hand-writing the under-layer client is wrong: the exchange-collection generator produces it (e.g. Hyperliquid), that generated client is published to crates.io for version management, and the Guilder client simply connects the upstream abstraction to that generated client. HL client crate stays in-repo as the exchange implementation (hand-written for now; generated-client rebuild is direction, not done in this change), implements the abstraction traits directly on `HyperliquidClient`, provenance (trading.yaml version/sha, fail-closed) kept inside the HL client. HL 0.8.2 in-repo only.

## guilder-middleware 0.1.0 / guilder-client-hyperliquid 0.8.1 — 2026-12-23
- Rename: `guilder-hal` -> `guilder-middleware` (crate dir `hal/` -> `middleware/`, lib `guilder_middleware`, `HalConfig` -> `MiddlewareConfig`). Guilder is an exchange library, not hardware; the STM32 HAL was a thinking model only, never the name.
- `guilder-hal` 0.1.0 is **deleted from crates.io** (website-only action; API token gets 403). HL 0.8.0 depended on it and no longer resolves fresh — use HL 0.8.1 / `guilder-middleware`.
- HL 0.8.1: depends on `guilder-middleware` 0.1.0, `hal_adapter` -> `middleware_adapter`, config field `hal` -> `middleware`. No behaviour change. Abstraction 0.2.0 / core 0.9.0 unchanged.

## guilder-client-hyperliquid 0.8.0 — 2026-12-23
- Abstraction 0.1.30 -> 0.2.0 (Binance client dep likewise); new `hal_adapter`: VenueHooks exactly 4 hooks (connect/auth/subscribe/snapshot), `hyperliquid_guilder_client` facade with pinned provenance, fail-closed before connect
- WS: honour HTTPS_PROXY via HTTP CONNECT tunnel (tokio-tungstenite ignores env proxy; direct TLS behind egress proxy failed "wrong version number", live tests 0 events). Direct connect unchanged when no proxy configured
- WS l2Book: `fast: true` — venue default is now slow (~13s gaps measured 2026-12-23), fast restores sub-second updates

## guilder-abstraction 0.2.0 / guilder-hal 0.1.0 (renamed guilder-middleware, see above) / guilder-core 0.9.0 — 2026-12-23
- Abstraction first (ABS-1..12): trading.yaml versioned 0.2.0, generated TRADING_YAML_VERSION/SHA256 provenance consts; stream contract (StreamError/SubscriptionAck/StreamHeartbeat/BackpressurePolicy/ResyncReason), Candle + SubscribeCandles ack/stream, WarmupSource validity, Provenance, MarketDataVenue
- New guilder-hal 0.1.0 (renamed guilder-middleware same day): middleware once (dedup/sequence-gap/heartbeat/reconnect/resync/bounded-queue/counters), VenueHooks exactly 4 hooks, GuilderClient facade provenance fail-closed pinned to trading.yaml consts
- guilder-core 0.9.0: logical streams (LogicalEnvelope, timestamp-presence completeness); abstraction dep 0.1.30 → 0.2.0
- Codegen 0.1.5: emits provenance consts. Clients migrated in the 0.8.0 HL entry above

## guilder-core 0.8.4 — 2026-12-21
- Bump `guilder-abstraction` minimum to 0.1.30 (root-only uniformity, liquidation-map types at crate root)

## guilder-client-hyperliquid 0.7.11 — 2026-12-21
- Port albatross vendored-fork extensions upstream: `extensions` module (`Candle`/`TradePrint`/`AccountState`/discovery, paced REST + usage totals), `UniverseEntry`/`get_universe_and_contexts`, `subscribe_l2_snapshot_nsf` (nSigFigs in subscription identity), WS candle/trades, log demotions, perp `withdrawable`/`hold`/maintenance fix
- Bump `guilder-abstraction` dependency to 0.1.30 (root-only); publish abstraction 0.1.30 first, then this crate

## guilder-abstraction 0.1.30 — 2026-12-21
- Fold exchange + liquidation into `abstraction/trading.yaml` (only source); hand-written modules deleted, codegen regenerates everything incl. lib.rs. Root-only uniformity: all items flat at crate root, `exchange::`/`liquidation::` submodule paths deliberately removed and not to be restored. Root API names/signatures identical to 0.1.29.

## guilder-client-binance 0.2.1 — 2026-12-21
- Bump `guilder-abstraction` 0.1.23 → 0.1.30 (root-only; no submodule paths used). Migrate trait impls to `#[async_trait]` (new `async-trait` dependency), matching the abstraction traits and the Hyperliquid client; stub behaviour unchanged
- Template client regenerated against 0.1.30 (pin `0.1` → `0.1.30`, version stays 0.1.0, unpublished): codegen now emits compilable scaffold imports, `#[async_trait]` impls, and unit-returning stubs

## guilder-abstraction 0.1.29 — 2026-12-20
- Add hand-written `exchange` module: `Exchange` supertrait/handle, `Environment`, ledger/snapshot/error/budget/agent-approval/cloid/instrument-rules types (new `uuid` dependency)
- Add hand-written `liquidation` module: `LiqPosition`, `Flow`, `MarkInfo`, `LiquidationMap` + source traits; compute in guilder-core
- Generated traits unchanged from 0.1.28; codegen must not overwrite the hand-written modules

## guilder-core 0.8.3 — 2026-12-20
- Land L2 aggregation source upstream (0.8.2 on crates.io was published from a side branch) (`Cumulative`, `cumulative_*`, `vwap_for_volume`, `coverage_bp`), generic over `PriceLevelStorage`, Decimal-exact; negative bp rejected, empty-book contract defined
- Add `LiquidationMapCompute` (Decimal-exact liquidation map compute, parity-tested)
- Bump `guilder-abstraction` to 0.1.29

## guilder-client-hyperliquid 0.7.10 — 2026-12-20
- Bump `guilder-abstraction` dependency to 0.1.29 (no API change)

## guilder-abstraction 0.1.23 — 2026-04-24
- **Breaking**: replace `Balance` with `AccountBalance` struct, adding margin health fields (`safe`, `usable`, `margin_used`, `maintenance`)
- **Breaking**: consolidate `get_collateral`, `get_spot_balance`, `get_collateral_balance` into single `get_balance` returning `Vec<AccountBalance>`
- `subscribe_spot_balance` / `subscribe_spot_balance_with_address` now return `Stream<Result<Vec<AccountBalance>, String>>`
- Add `unsubscribe_user_events` to `SubscribeAccount`
- Add `SubscribeMarketDataOps` trait with `unsubscribe_market_data`

## guilder-client-hyperliquid 0.6.0 — 2026-04-24
- **Breaking**: adapt to `AccountBalance` replacing `Balance` across all balance methods
- Implement `unsubscribe_user_events` and `SubscribeMarketDataOps::unsubscribe_market_data`
- Add `check_balance.rs` example

## guilder-client-binance 0.2.0 — 2026-04-24
- **Breaking**: adapt to `AccountBalance` replacing `Balance` in abstraction layer

## guilder-core 0.8.0 — 2026-04-24
- **Breaking**: adapt to `AccountBalance` replacing `Balance` in abstraction layer
- Suppress orderbook sync warnings when engine is not `Active`

## guilder-core 0.7.1 — 2026-04-22
- Fix the orderbook reconciliation deadlock by replacing the hidden `DashMap` guard pattern with explicit `RwLock<HashMap<...>>` state
- Improve orderbook warmup/reconnect behavior with initialization-aware timeout gating, transport-reset reconnects, and shared engine-status tracing

## guilder-client-hyperliquid 0.5.1 — 2026-04-22
- Add a connection-level idle watchdog and improved diagnostics for shared market WebSocket recovery
- Remove the last `DashMap` usage from the Hyperliquid client cache

## guilder-abstraction 0.1.22 — 2026-04-21
- Add `L2Snapshot` / `L2Level` and `subscribe_l2_snapshot` to support snapshot-native exchanges
- Change `get_l2_orderbook` to return `L2Snapshot` instead of `Vec<L2Update>`

## guilder-client-hyperliquid 0.4.19 — 2026-04-17
- Update `cancel_order_by_cloid` to use `String` cloid and `cancelByCloid` action
- Fix exit order placement and cancel order
- Bump `guilder-abstraction` dependency to `0.1.21`
