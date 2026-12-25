# Binance USDM Guilder client — numbered requirements (2026-12-25)
1. Venue: Binance USD-M futures (perp). Spot/COIN-M out of scope.
2. Spec: exchange-collection binance_usdm_rest_openapi.yaml (95 ops, sha256 03df7c15…) + binance_usdm_ws_asyncapi.yaml (39 channels, sha256 50bae2ea…).
3. Under-layer: converter 0.5.0 generated exchange-collection-binance 0.1.0, never hand-edited. Publish only on Mister Sho approval (publish_approved=false).
4. Trait direct on/for generated client, no wrapper layer. REST/WS separate internally.
5. WS is URL-stream mode (no subscribe message); converter extended: `e` discriminator + URL-stream generation.
6. Signing: HMAC-SHA256 not generated (no x-signing descriptor) — signed endpoints are a named gap, not hand-written under-layer.
7. Testnet only smoke: https://testnet.binancefuture.com + wss://stream.binancefuture.com. No mainnet trading/funding/credentials.
8. Capability: L2 snapshot/depth yes; L4/real positions/liquidation map NO (Binance does not publish per-user positions; forceOrder is sampled, not a map).
9. Gate: cargo check/clippy/test on generated + venue crate; regeneration diff empty.
