# Guilder

Unopinionated multi-language cross-exchange crypto trading library in Rust.

## Architecture

| Component | Path | Description |
|---|---|---|
| Abstraction | `abstraction/` | Trading traits defined in `trading.yaml`, auto-generated into Rust/Python/Go |
| Codegen | `abstraction/codegen/` | Reads `trading.yaml` and generates trait code |
| Core | `core/` | Common trading components (`orderbook/`, `account/`, `currency_pair`) built on abstraction |
| Clients | `client/` | Exchange implementations (Binance, Hyperliquid) — each implements the abstraction DIRECTLY, underneath = exchange-collection generator-produced client (published to crates.io for version management); Guilder client connects abstraction to it, trait directly on/for the generated client, no wrapping layer-on-layer; hand-written under-layer is wrong / not final. NO middleware layer: guilder-hal/guilder-middleware/guilder-client-hyperliquid deleted from crates.io 2026-12-23, obliterated, never republish/recreate (Mister Sho hard order) |

## How It Works

1. `abstraction/trading.yaml` defines traits, enums, and structs in a language-neutral format
2. `abstraction/codegen` generates `abstraction/target/rust/`, `abstraction/target/python/` and `abstraction/target/go/`; `converter/` converts OpenAPI specs to Go/Python native clients
3. Exchange clients implement the generated traits against real APIs
4. Strategies coded against the traits work across any exchange

## trading.yaml Structure

- **traits**: `TestServer`, `GetMarketData`, `ManageOrder`, `Exchange` (supertrait), `LiquidationMapSource`/`LiquidationPositionSource`, `ExternalSigner`
- **exchange/liquidation types**: declarative yaml entries; behaviour in yaml `rust_impls` — NO hand-written Rust modules beside the generated file (2026-12-21)
- **Root-only uniformity** (Kimura 2026-12-21): ALL abstraction items flat at crate root, NO submodules. The 0.1.29 `exchange::`/`liquidation::` paths are deliberately gone — do not restore them; grouping is by yaml section only
- **enums**: `Status` (Success, InProgress, Completed, Failed)
- **structs**: `Orderbook` (asks/bids as `HashMap<f64, f64>`)

## Design Principles

- Sync by default, async as a per-trait flag (`async: true` in trading.yaml)
- `trading.yaml` uses only primitives, custom enums/structs — no external types
- Generated code uses only the standard library
- Core uses only standard + networking libraries by default; async/runtime-heavy pieces are feature-gated

## TODOs

Tracked in `.task/todo/` — one Markdown file per topic. Add new items there, not inline in code.

## Key Dependencies

- `ordered-float` — ordered f64 for orderbook keys
- `serde` / `serde_yaml` — YAML parsing in codegen
- `reqwest` — REST API calls in clients
