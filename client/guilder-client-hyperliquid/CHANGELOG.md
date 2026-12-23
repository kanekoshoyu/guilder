# Changelog

## 0.9.0 — 2026-12-23 (in-repo only, do not publish/republish)
- Rebuilt on the generated `exchange-collection-hyperliquid` client (path dep `converter/examples/hyperliquid/rust` until crates.io publish is approved): REST via generated `get_info_or_orders`/`post_exchange`, WS via generated `ws::WsClient` subscribe helpers. Handwritten transport deleted (`client.rs`, `ws/*` transport/outbound, `guilder-stress-test` bin; direct `reqwest`/`tokio-tungstenite` deps gone).
- Orphan rule: foreign trait + foreign generated type cannot be implemented in this crate (E0210), so the ONE local venue type `HyperliquidClient` owns the generated client + venue state and implements guilder-abstraction directly (`venue.rs`/`traits.rs`); conversion `convert.rs`, signing glue `signing.rs` (generated client does not sign), budgets `budget.rs` (was `rate_limiter`), WS runtime `runtime.rs` (reconnect/heartbeat/replay/backpressure inside the client). Generated client re-exported as `generated`.
- Provenance now pins generated spec/converter consts + trading.yaml, fail-closed; construction no longer requires a tokio runtime (WS runtime lazy).
- Gaps (fail-closed, not faked): generated client is raw-JSON only (no typed payloads/signing); `get_leaderboard` returns Err (stats-data GET absent from spec, no generic GET); WS user-events uses generated generic `subscribe` because the generated helper pins wire type `userEvents` vs live `user`.

## 0.8.2 — 2026-12-23 (in-repo only, crates.io copy deleted, do not republish)
- No middleware layer (Mister Sho hard order): `guilder-middleware` dependency and `middleware_adapter` (facade/VenueHooks/MiddlewareConfig) deleted. `HyperliquidClient` implements the guilder-abstraction traits directly; provenance pinned inside the client (`provenance()` / `verify_provenance()`, fail-closed). Direction: each exchange implements the abstraction directly on the exchange-collection generated client (generator-produced, published to crates.io for version management; Guilder client connects abstraction to it). This crate is still hand-written and NOT final; rebuild not done in this change.

## 0.8.1 — 2026-12-23
- Rename only: depends on `guilder-middleware` 0.1.0 (was `guilder-hal`), `hal_adapter` -> `middleware_adapter`, config field `hal` -> `middleware`. No behaviour change.

## 0.8.0 — 2026-12-23
- Abstraction 0.1.30 -> 0.2.0 (Binance client dep likewise); new `hal_adapter` (renamed `middleware_adapter` in 0.8.1): VenueHooks exactly 4 hooks (connect/auth/subscribe/snapshot), `hyperliquid_guilder_client` facade with pinned provenance, fail-closed before connect
- WS: honour HTTPS_PROXY via HTTP CONNECT tunnel (tokio-tungstenite ignores env proxy; direct TLS behind egress proxy failed "wrong version number", live tests 0 events). Direct connect unchanged when no proxy configured
- WS l2Book: `fast: true` — venue default is now slow (~13s gaps measured 2026-12-23), fast restores sub-second updates

## 0.7.11 — 2026-12-21

### Added

- **Indexer extensions ported upstream from the albatross vendored fork**
  (single-source doctrine): new `extensions` module with `Candle` +
  `subscribe_candle` / `get_candle_snapshot`, `TradePrint` +
  `subscribe_trade_prints` (buyer/seller/hash preserved), `AccountState` +
  `get_account_state(address)` for arbitrary addresses, and discovery
  inputs `get_sub_accounts` / `get_vault_addresses` / `get_leaderboard`.
  REST extension calls are paced (`acquire_paced`) at the client's hard
  weight/min budget with unified usage totals (`RestUsageTotals`,
  `rest_usage_totals()`); trader trait calls keep fail-fast behaviour.
- `UniverseEntry` + `get_universe_and_contexts()` (one `metaAndAssetCtxs`
  w20 call) and `subscribe_l2_snapshot_nsf(symbol, n_sig_figs)` — the L2
  resolution is part of the subscription identity.
- WS candle/trades subscriptions in the managed manager; routine
  reconnect/close logging demoted from warn.

### Fixed

- Perp balance row: `free` from venue `withdrawable` (nets position +
  resting-order margin), `hold` derived, `maintenance` from
  `crossMaintenanceMarginUsed` instead of `equity - margin_used`.
- Rate limiter: over-budget single paced call admitted on a drained
  window instead of panicking/deadlocking; 429s recorded in usage totals.

### Changed

- Bump `guilder-abstraction` dependency to 0.1.30 (root-only uniformity).
  Publish order: `guilder-abstraction` 0.1.30 must reach crates.io before
  this crate can publish.

## 0.7.8 — 2026-09-30

### Fixed

- **Asset-index cache (T1)**: `get_asset_index` serves the `meta` universe
  from a 10-minute TTL snapshot instead of a fresh w20 POST per order/cancel —
  the ~72% info-budget exhaustion (submissions AND cancels rate-limited into
  ghost orders) came from this call path. TTL miss on unknown symbol refetches
  and still errors.

## 0.7.7 — 2026-09-30

### Added

- **`HyperliquidClient::rest_budget_snapshot()`** + `RestRateLimiter::
  budget_snapshot()` (albatross telemetry gap T4, 2026-09-30 live-lane
  investigation): read-only `(remaining, max, window_entries)` snapshot
  of the IP-based REST weight budget. Host apps export the water level
  each telemetry minute — budget exhaustion (the ghost-order cause:
  failed cancels burn openOrders w20 + meta w20) becomes a queryable
  trend instead of a surprise.

## 0.7.0 — 2026-09-27

### Added

- **PERP ledger row in `get_balance`** (manual-account model, Sho 2026-09-27):
  the futures margin account (`clearinghouseState`) is appended LAST to the
  balance rows with token `__PERP__` (`guilder_client_hyperliquid::
  PERP_LEDGER_TOKEN`) — equity = accountValue, free/usable = accountValue −
  totalMarginUsed, margin_used/maintenance filled. `get_balance` now reports
  BOTH ledgers: spot rows (USDC spot cash = not margin) + one `__PERP__` row
  (the futures trading balance). Consumers split by token, not position;
  marker never collides with a real asset symbol. `map_perp_state` (added
  0.6.6) is now wired into the live path. Locked by
  `balance_rows_end_with_marked_perp_row`.

## 0.6.5 — 2026-09-22

### Fixed
- **Testnet L1 signing used the mainnet EIP-712 source**: `compute_eip712_digest`
  hardcoded the phantom-agent `source` to `"a"` (mainnet). Hyperliquid testnet
  requires `"b"` (see official Python SDK `construct_phantom_agent`), so every
  testnet-signed action failed verification (`User or API Wallet 0x... does not
  exist`). `source` now follows `HyperliquidNetwork` via the new
  `HyperliquidNetwork::eip712_source()`; mainnet behavior is unchanged.
- Added known-answer regression tests: reference digests generated with the
  official hyperliquid-python-sdk (msgpack → action_hash → EIP-712 Agent →
  eth_account sign + ECDSA address recovery). The mainnet case also pins
  byte-exact msgpack compatibility with the SDK.

## 0.6.1 — 2026-05-18

### Changed
- **Breaking**: Migrated all trait implementations to use `#[async_trait]` for `Send` future guarantees
  - `TestServer`, `GetMarketData`, `ManageOrder`, `SubscribeMarketData`, `GetAccountSnapshot`, `SubscribeUserEvents`, `SubscribeMarketDataOps`
  - Ensures cross-platform compatibility with stable Rust (fixes Docker compilation issues)

### Added
- `async-trait = "0.1"` dependency

### Fixed
- Dead code warnings: added `#[allow(dead_code)]` to unused fields and methods in WebSocket inbound types
  - `HyperliquidWsSubscriptionResponse::method`
  - `HyperliquidWsInboundMessage::Unknown { data }`
  - `channel_name()` and `routing_key()` methods

## 0.6.0 — 2026-04-24

- **Breaking**: adapt to `AccountBalance` struct replacing `Balance` — `get_balance` now returns `Vec<AccountBalance>` with margin health fields (`safe`, `usable`, `margin_used`, `maintenance`)
- **Breaking**: remove `get_collateral`, `get_spot_balance`, `get_collateral_balance` in favor of unified `get_balance`
- **Breaking**: `subscribe_spot_balance` / `subscribe_spot_balance_with_address` now return `Stream<Result<Vec<AccountBalance>, String>>`
- Add `unsubscribe_user_events` to `SubscribeAccount` impl
- Add `SubscribeMarketDataOps` impl with `unsubscribe_market_data`
- Add `check_balance.rs` example

## 0.5.1 — 2026-04-22

- Improve shared WebSocket connection recovery with a connection-level idle watchdog for half-open/silent sockets
- Add throughput/reconnect diagnostics around the market WS manager to support orderbook freeze investigations
- Remove `DashMap` from the remaining client-side manager cache in favor of explicit `RwLock<HashMap<...>>`

## 0.5.0 — 2026-04-21

- **Breaking**: adapt to `L2Snapshot` return type from `get_l2_orderbook` (was `Vec<L2Update>`)
- **Breaking**: update `SubscribeMarketData` impl for new `subscribe_l2_snapshot` method
- Remove `dashmap` dependency
- Remove verbose `info!` logging and rate-reporting interval from WS manager
- Remove commented-out debug logging from transport

## 0.4.20 — 2026-04-17

- Fix: swap bid/ask side mapping in `get_l2_orderbook` and `subscribe_l2_update`
  - Hyperliquid's `l2Book` returns `[bids, asks]` — index 0 is bids, index 1 is asks
  - Was: `levels[0]` → `Side::Ask`, `levels[1]` → `Side::Bid` (crossed book)
  - Now: `levels[0]` → `Side::Bid`, `levels[1]` → `Side::Ask`

## 0.4.18 — 2026-04-16

- Fix `cancel_order_by_cloid` HTTP 422 deserialization error
  - Was: `{"type": "cancel", "cancels": [{"a": asset_idx, "cloid": cloid}]}`
  - Now: `{"type": "cancelByCloid", "cancels": [{"asset": asset_idx, "cloid": cloid}]}`
  - The Hyperliquid API requires the distinct `cancelByCloid` action type and camelCase `asset` field name

## 0.4.16 — 2026-04-16

- Remove keccak256 hashing of cloid — client now passes cloid through verbatim to Hyperliquid
  - Was: `cloid = "0x" + keccak256(c.as_bytes())[:16]` — hashed the client order ID before signing
  - Now: cloid string passed through unchanged, Hyperliquid echoes it back verbatim on fills
  - Enables end-to-end intent tracing: strategy UUID → cloid → fill.cloid → trade_intent_uuid resolution

## 0.4.11 — 2026-04-14

- Fix order submission 422: add `expiresAfter` field to JSON payload
  - Python SDK always includes `"expiresAfter": null` in `_post_action`; omitting it caused server-side deserialization failure
  - Fixed in both `place_order` (direct POST) and `submit_signed_action` (cancel, modify, etc.)

## 0.4.10 — 2026-04-14

- Fix EIP-712 signing for order placement and cancel: msgpack field order now matches Python SDK exactly
  - Order wire keys: `a, b, p, s, r, t, c(opt at end)` — was `a, b, c, p, s, r, t`
  - Cloid is now appended at the end of the order dict, matching `order_request_to_order_wire` in the official Python SDK
- Enable `preserve_order` feature on `serde_json` so `serde_json::Value::Object` uses `IndexMap` (insertion order) instead of `BTreeMap` (alphabetical)
  - Required for signing all actions (cancel, batchModify, etc.) where msgpack must preserve JSON key insertion order
- Fix `value_to_msgpack` integer encoding to handle full i64/u64 range
  - Was truncating integers > 65535 to u16, causing cancel order signing to fail for large OIDs
  - Now encodes up to 64-bit integers with proper msgpack uint32/uint64/int32/int64 markers
- Add integration test for order placement and cancellation (`tests/order.rs`)
  - Env-var gated: skips when `HYPERLIQUID_WALLET_ADDRESS` and `HYPERLIQUID_WALLET_KEY` are not set
  - Tests full lifecycle: place limit order → verify in open orders → cancel → verify removed
- Cloid conversion: user-provided cloid strings are hashed via keccak256 and truncated to 16 bytes (0x + 32 hex chars) to meet Hyperliquid's 128-bit cloid format requirement

## 0.7.1 — 2026-09-27

### Changed

- **WS reconnect lifecycle is a MARKER, not per-stream errors** (albatross
  #106): transport resets / idle watchdog / stream end now fan ONE
  `WS_RECONNECTING_MARKER` ("__ws_reconnecting__") to all subscribers — the
  manager logs the cause once at warn and replays all subscriptions on the
  fresh connection. Consumers classify via `is_reconnect_marker()`:
  reconnect-family → debug/aggregated; genuine per-stream errors still warn.
  Six-stream same-millisecond error bursts are gone at the source.

## 0.7.3 — 2026-09-27

### Fixed

- **`get_positions` skips positions with null `entryPx`** (albatross #114):
  HL intermittently returns `entryPx: null` on transient position-book
  reads; mapping to 0 poisoned the consumer's uPnL accounting AND the
  reconcile anchor (albatross live: `EquityMismatch` offset exactly the
  position's entry notional). Positions without a real entry are now
  skipped — the next read returns them properly. 0.7.3.

### Fixed

- **`settled_usd` semantics CORRECTED** (albatross #114 — the anchor bug's
  true root): 0.7.2 set `settled_usd = marginSummary.totalRawUsd`, but that
  HL field is the LIQUIDATION basis (`accountValue − positionNotional`), not
  cash — anchoring equity on it produced a −119 offset tracking the notional
  (live: `EquityMismatch local ≈ −116`). `settled_usd` is now
  `accountValue − Σ assetPositions.unrealizedPnl` — the accounting cash,
  venue-authoritative (venue's own uPnL, immune to entryPx:null transients).
  Perp row only; `PositionDetail` gained `unrealized_pnl`.

## 0.7.2 — 2026-09-27

### Added

- **`AccountBalance.settled_usd: Option<Decimal>`** (albatross #114): perp
  ledger row carries `marginSummary.totalRawUsd` — the venue's SETTLED cash,
  excluding unrealized PnL. Spot rows: `None`. Consumers must anchor equity
  accounting on `settled_usd`, never on `equity` (accountValue includes uPnL;
  anchoring on it double-counts every mark tick — observed live as
  reconcile EquityMismatch deltas tracking the position's uPnL).
  `abstraction` regenerated (0.1.27 local: settled_usd field); client deps
  now path-pinned to the regenerated abstraction until abstraction 0.1.28
  publishes.
