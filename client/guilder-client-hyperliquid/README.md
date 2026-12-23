# guilder-client-hyperliquid

[![crates](https://img.shields.io/crates/v/guilder-client-hyperliquid)](https://crates.io/crates/guilder-client-hyperliquid)
[![license](https://img.shields.io/github/license/kanekoshoyu/guilder)](https://github.com/kanekoshoyu/guilder/blob/master/LICENSE)

[Hyperliquid](https://hyperliquid.xyz) exchange client for the [guilder](https://github.com/kanekoshoyu/guilder) multi-exchange crypto trading library.

Implements the guilder abstraction traits **directly** on `HyperliquidClient` against the Hyperliquid REST and WebSocket APIs — no middleware layer (deleted 2026-12-23, crates.io copy deleted, do not republish). Direction: each exchange implements the abstraction directly using the exchange-collection **generated** client underneath — hand-writing the under-layer client is wrong: the exchange-collection generator produces it (e.g. Hyperliquid), that generated client is published to crates.io for version management, and the Guilder client simply connects the upstream abstraction to that generated client; this crate is rebuilt on that generated client (path dep until publish approval): `HyperliquidClient` owns it plus venue state and implements the traits directly — see `src/venue.rs` for the orphan-rule design and generated-client gaps. Runnable proof: `cargo run -p guilder-client-hyperliquid --example hyperliquid-smoke` (public read-only BTC L2).

## Implementation status

| Trait | Status |
|---|---|
| `TestServer` | Complete |
| `GetMarketData` | Complete |
| `GetAccountSnapshot` | Complete |
| `ManageOrder` | Complete |
| `SubscribeMarketData` | Complete |
| `SubscribeUserEvents` | Complete |

## Additional methods (beyond guilder traits)

These inherent methods on `HyperliquidClient` are not part of the `guilder_abstraction` traits — they are Hyperliquid-specific lifecycle and diagnostic helpers.

| Method | Signature | Purpose |
|---|---|---|
| `unsubscribe_user_events` | `fn unsubscribe_user_events(&self)` | Unsubscribe from all user event WebSocket streams (fills, orders, funding, spot balance) for graceful shutdown |
| `unsubscribe_market_data` | `fn unsubscribe_market_data(&self, symbol: &str)` | Unsubscribe from market data WebSocket streams (l2Book, trades, asset context) for a single coin |
| `get_user_rate_limit` | `async fn get_user_rate_limit(&self) -> Result<UserRateLimit, String>` | Query Hyperliquid's `userRateLimit` info endpoint for server-side request budget and cumulative volume |

## Usage

```toml
[dependencies]
guilder-client-hyperliquid = "0.4"
```

```rust
use guilder_client_hyperliquid::HyperliquidClient;
use guilder_abstraction::{TestServer, GetMarketData};

let client = HyperliquidClient::new(/* config */);

// all guilder traits are available
let symbols = client.get_symbol().await?;
let book = client.get_l2_orderbook("BTC".into()).await?;
```

### With the orderbook engine

```rust
use guilder_core::OrderbookEngine;

let engine = OrderbookEngine::new(client);
engine.track(vec!["BTC".into(), "ETH".into()]).await?;
```

## Features

- **EIP-712 signing** — full L1 action signing with msgpack encoding matching the official Python SDK. Order wire format follows `order_request_to_order_wire` field order (`a, b, p, s, r, t, c`).
- **Auto-reconnecting WebSocket streams** — `subscribe_*` methods return logically persistent streams that auto-reconnect on connection loss (5s delay). Consumers see transient `Err` items but the stream never terminates due to a dropped connection.
- **WebSocket multiplexing** — multiple subscriptions share a single connection where possible.
- **Configurable rate limiting** — respects Hyperliquid's weight-based rate limits with configurable budgets.

## Testing

Integration tests are available in `tests/order.rs`. They are gated on environment variables — set credentials to run, skip otherwise:

```bash
# Run tests (skips if no credentials)
cargo test -p guilder-client-hyperliquid --test order

# Run with a test wallet
HYPERLIQUID_WALLET_ADDRESS=0x... HYPERLIQUID_WALLET_KEY=0x... cargo test -p guilder-client-hyperliquid --test order -- --nocapture
```

## Rate limits

### REST API

All REST requests share an **aggregated weight budget of 1,200 per minute**.

#### Info endpoint (`/info`) weights

| Request type | Weight |
|---|---|
| `l2Book` | 2 |
| `allMids` | 2 |
| `clearinghouseState` | 2 |
| `orderStatus` | 2 |
| `spotClearinghouseState` | 2 |
| `exchangeStatus` | 2 |
| `userRole` | 60 |
| All other info requests | 20 |

#### Exchange endpoint (`/exchange`) weights

`weight = 1 + floor(batch_length / 40)`

### WebSocket API

| Limit | Value |
|---|---|
| Max simultaneous connections | 10 |
| Max new connections per minute | 30 |
| Max subscriptions | 1,000 |
| Max messages sent per minute (all connections) | 2,000 |

### Method weight reference

| Method | Endpoint | Weight |
|---|---|---|
| `ping` | `allMids` | 2 |
| `get_symbol` | `meta` | 20 |
| `get_l2_orderbook` | `l2Book` | 2 |
| `get_price` | `allMids` | 2 |
| `get_open_interest` | `metaAndAssetCtxs` | 20 |
| `get_asset_context` | `metaAndAssetCtxs` | 20 |
| `get_predicted_fundings` | `predictedFundings` | 20 |
| `get_positions` | `clearinghouseState` | 2 |
| `get_open_orders` | `openOrders` | 20 |
| `get_collateral` | `clearinghouseState` | 2 |
| `place_order` | `meta` + exchange | 21 |
| `change_order_by_cloid` | `openOrders` + `meta` + exchange | 41 |
| `cancel_order` | `openOrders` + `meta` + exchange | 41 |
| `cancel_all_order` | `openOrders` + `meta` + exchange | 41 |

## Part of guilder

```
trading.yaml → guilder-abstraction → guilder-core → your strategy
                                   ↗
              guilder-client-* ────
```

See the [guilder repository](https://github.com/kanekoshoyu/guilder) for the full architecture.
