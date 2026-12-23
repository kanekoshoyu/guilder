# Guilder

[![crates](https://img.shields.io/crates/v/guilder-abstraction)](https://crates.io/crates/guilder-abstraction)
[![license](https://img.shields.io/github/license/kanekoshoyu/guilder)](https://github.com/kanekoshoyu/guilder/blob/master/LICENSE)
[![discord](https://img.shields.io/discord/1153997271294283827)](https://discord.gg/q3j5MYdwnm)

Unopinionated multi-language cross-exchange crypto trading library in Rust.

## The idea

Every crypto exchange has a different API, but they all do the same things: get prices, place orders, stream market data. Guilder defines those operations as a shared set of traits in a YAML file, auto-generates the trait code, and lets exchange clients implement them. Strategies written against the traits work on any exchange with no changes.

**No middleware layer** (Mister Sho, 2026-12-23): `guilder-hal`, `guilder-middleware` and `guilder-client-hyperliquid` are deleted from crates.io and obliterated from the project — do not republish or recreate them. Above = `guilder-abstraction` (+ `guilder-core`); below = each exchange implements the abstraction **directly**, using the exchange-collection **generated** client underneath — hand-writing the under-layer client is wrong: the exchange-collection generator produces it (e.g. Hyperliquid), that generated client is published to crates.io for version management, and the Guilder client simply connects the upstream abstraction to that generated client — implement the abstraction trait directly on/for the generated client, pull it in, no wrapping layer-on-layer. There is no shared middleware/facade/hooks layer in between; reconnect/dedup/resync, where needed, live inside each exchange client itself.

## Crates

| Crate | Description | crates.io |
|---|---|---|
| [`guilder-abstraction`](abstraction/target/rust/README.md) | Auto-generated trading traits, structs, and enums | [![crates](https://img.shields.io/crates/v/guilder-abstraction)](https://crates.io/crates/guilder-abstraction) |
| [`guilder-core`](core/README.md) | Reusable trading components — orderbook, currency pair, live engine | [![crates](https://img.shields.io/crates/v/guilder-core)](https://crates.io/crates/guilder-core) |
| [`guilder-client-hyperliquid`](client/guilder-client-hyperliquid/README.md) | Hyperliquid exchange client | [![crates](https://img.shields.io/crates/v/guilder-client-hyperliquid)](https://crates.io/crates/guilder-client-hyperliquid) |
| [`guilder-client-binance`](client/guilder-client-binance/) | Binance exchange client | not yet published |

## Architecture

Layers, top to bottom. Each layer only depends on the one above it;
venue specifics never leak upward.

```
abstraction/trading.yaml          ONLY source of the abstraction
        │  codegen (no hand-written modules, root-only flat API)
        ▼
guilder-abstraction               traits + types, ALL at crate root:
                                  market data, Exchange, LiquidationMap,
                                  ExternalSigner — no submodules
        │
        ├──────────────► guilder-core        compute: order-book
        │                                    aggregation, liquidation-map
        │                                    compute (no Arrow, no venue code)
        │
        └──────────────► guilder-client-*    exchange implementations:
                                             implement the abstraction +
                                             config only, nothing extra

Downstream (e.g. Albatross), built on the layers above:

  exchange impl ─► indexer adapter ─► guilder-flight ─► trader / strategy
                   (raw venue data     (Arrow columnar    (intents out via
                    converted once      transport only)    Exchange trait;
                    into Guilder                           signal logic —
                    types/books)                           G/flatten — sits
                                                           above Guilder)
```

Rules that keep it uniform:

- **Root-only**: every abstraction item is `guilder_abstraction::Item`.
  No `exchange::` / `liquidation::` submodules (removed in 0.1.30,
  deliberately not restored).
- **One source**: `trading.yaml` generates the whole abstraction,
  lib.rs included. Hand-writing a module beside the generated file
  is banned; behaviour that cannot be modelled declaratively lives
  in yaml `rust_impls`.
- **Exchange = direct implementation + config only.** Each exchange
  implements the abstraction directly (basis: the exchange-collection
  generated client); no middleware layer. New functionality goes into
  abstraction/core first; a client only implements it.
- **Arrow is transport only** (flight layer), never inside
  abstraction or core.

See [DESIGN.md](DESIGN.md) for detailed design documentation.

## Repository layout

```
abstraction/
  trading.yaml          # source of truth — traits, structs, enums in a language-neutral DSL
  codegen/              # Rust binary that reads trading.yaml and writes generated code
  target/
    rust/               # generated Rust traits (published as guilder-abstraction)
    python/             # generated Python abstract base classes

core/                   # reusable trading components built on the traits
  src/
    data/               # Orderbook, CurrencyPair, IndexOrderbook
    engine/             # live orderbook sync engine (feature-gated)

client/
  guilder-client-template/    # generated starting point for a new exchange client
  guilder-client-binance/     # Binance implementation
  guilder-client-hyperliquid/ # Hyperliquid implementation
```

## Quick start

```toml
[dependencies]
guilder-abstraction = "0.1"
guilder-core = { version = "0.2", features = ["engine"] }
guilder-client-hyperliquid = "0.4"
```

```rust
use guilder_client_hyperliquid::HyperliquidClient;
use guilder_core::OrderbookEngine;
use guilder_abstraction::Side;

let client = HyperliquidClient::new(/* config */);

// live orderbook sync across all symbols
let engine = OrderbookEngine::new(client);
engine.track_all().await?;

// query analytics on the live book
let liquidity = engine.liquidity("BTC", Side::Bid, 0.01);
let imbalance = engine.imbalance("BTC", Some(10));
```

## Traits

| Trait | Description |
|---|---|
| `TestServer` | Ping and server time |
| `GetMarketData` | Symbols, prices, orderbook snapshots, open interest, funding rates |
| `GetAccountSnapshot` | Account state — collateral, positions, open orders |
| `ManageOrder` | Place, modify, cancel orders |
| `SubscribeMarketData` | Stream L2 updates, fills, asset context, liquidations |
| `SubscribeUserEvents` | Stream user fills, order updates, funding, deposits, withdrawals |

## External Signing

Exchange clients need to sign requests (e.g. Hyperliquid uses EIP-712). Guilder supports two authentication modes:

### Direct key (`with_auth`)

```rust
let client = HyperliquidClient::with_auth("0xYourAddress", "your-private_key_hex");
```

The private key is stored in memory and used internally for signing. Fine for development, but the key is exposed to the process.

### External signer (`with_external_signer`)

```rust
use guilder_abstraction::{EcdsaSignature, ExternalSigner};

struct MyHardwareSigner { /* ... */ }

#[async_trait]
impl ExternalSigner for MyHardwareSigner {
    async fn sign_prehash(&self, digest: &[u8; 32]) -> Result<EcdsaSignature, String> {
        // Send the 32-byte digest to your TPM / Secure Enclave / HSM
        // The hardware signs it internally and returns (r, s, v)
    }

    fn signer_address(&self) -> String {
        "0xYourAddress".to_string()
    }
}

let signer: Arc<dyn ExternalSigner> = Arc::new(MyHardwareSigner { /* ... */ });
let client = HyperliquidClient::with_external_signer("0xYourAddress", signer);
```

The private key **never leaves the hardware**. The client computes the digest, sends it to the signer, and gets back the signature.

### How it works

```
┌─────────────────┐         ┌──────────────────┐
│ HyperliquidClient│         │  ExternalSigner   │
│                  │  digest │  (TPM / Enclave)  │
│  1. Build action ├────────►│                   │
│  2. Compute      │         │  3. sign_prehash  │
│     EIP-712      │◄────────┤     (r, s, v)     │
│     digest       │  sig    │                   │
│                  │         │  (key never       │
│  4. Submit       │         │   leaves hw)      │
│     signed tx    │         └──────────────────┘
└─────────────────┘
```

The digest computation is exchange-specific (Hyperliquid: msgpack → keccak → EIP-712 struct hash). The `ExternalSigner` trait is exchange-agnostic — it just signs a 32-byte hash and returns a secp256k1 ECDSA signature. This means the same signer can work with any exchange client that needs ECDSA signing.

### Implementing a signer

Your signer needs to:

1. **Hold or reference a secp256k1 key** — in hardware (TPM, Secure Enclave), an HSM, or a daemon process.
2. **Sign a 32-byte prehash** — return an `EcdsaSignature { r: [u8; 32], s: [u8; 32], v: u8 }`.
3. **Return the wallet address** — derived from the public key, used for authentication.

The `v` field is the recovery ID (0 or 1), **not** the EIP-155 `v` value. The client adds 27 to produce the final `v` for the exchange API.

### Self-test with address recovery

A good practice is to verify your signer works by signing a known digest and recovering the public key from the signature:

```rust
let digest = keccak256(b"self-test-message");
let sig = signer.sign_prehash(&digest).await?;

// Recover public key from (digest, signature, recovery_id)
// Derive address from recovered public key
// Assert: recovered_address == signer.signer_address()
```

If the recovered address matches, the entire signing pipeline is correct — digest computation, ECDSA math, and recovery ID are all verified.

## Implementation status

| Trait | Hyperliquid | Binance |
|---|---|---|
| `TestServer` | Complete | Not started |
| `GetMarketData` | Complete | Not started |
| `GetAccountSnapshot` | Complete | Not started |
| `ManageOrder` | Complete | Not started |
| `SubscribeMarketData` | Complete | Not started |
| `SubscribeUserEvents` | Complete | Not started |

## How codegen works

1. Edit `abstraction/trading.yaml` to add or change traits, structs, or enums.
2. Run the codegen:
   ```sh
   cd abstraction/codegen && cargo run
   ```
3. Codegen writes:
   - `abstraction/target/rust/src/guilder_abstraction.rs` — Rust trait and type definitions
   - `abstraction/target/python/guilder_abstraction.py` — Python abstract base classes
   - `client/guilder-client-template/` — fresh client scaffold

Never edit generated files directly — they are overwritten on each codegen run.

## Adding a new exchange client

1. Run the codegen to get an up-to-date template.
2. Copy `client/guilder-client-template/` to `client/guilder-client-<exchange>/`.
3. Rename the package in `Cargo.toml` and the struct (e.g. `BinanceClient`).
4. Implement each method — they all start as `unimplemented!()`.

## Design constraints

- `trading.yaml` uses only primitives and types defined within the YAML — no external crate types.
- Generated code depends only on the standard library (plus `futures-core` for `Stream`).
- All traits are async. Subscription methods return `BoxStream` for object safety.
- Reconnection is a client responsibility — WebSocket streams auto-reconnect so consumers see a logically persistent stream.
- In `guilder-core`, shared orderbook maps intentionally use `RwLock<HashMap<...>>` so lock scopes stay explicit and we avoid unnecessary hidden guard-lifetime problems in core trading state.

## Concurrency note

For core shared trading state, Guilder intentionally prefers `RwLock<HashMap<...>>` over specialized concurrent-map crates. This keeps lock scopes explicit in the source, makes code review easier, and avoids subtle guard-lifetime bugs where a map entry handle can outlive the programmer's mental model.

## Why "Guilder"?

The Dutch Guilder was the currency of the East India Company for 500+ years — the original cross-exchange trading infrastructure. It also rhymes with *builder*.

## See also

- [exchange-collection](https://github.com/kanekoshoyu/exchange-collection) — Crypto exchange OpenAPI specs and generated models
