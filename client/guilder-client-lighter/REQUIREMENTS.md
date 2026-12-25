# Lighter venue requirements (2026-12-25, numbered)
1. Venue Lighter perp, testnet only; mainnet endpoints boot-fail, no credentials/trading/funding.
2. Spec: exchange-collection lighter_rest_openapi.yaml sha256 db819786… (official) + lighter_ws_asyncapi.yaml sha256 91a10402… (derived).
3. Generated: converter 0.6.0 -> exchange-collection-lighter 0.1.0 (REST 95 ops + WS type+channel helpers), never hand-edit; path dep until Mister Sho approves crates.io publish.
4. Trait: guilder-abstraction GetMarketData implemented directly on LighterClient owning generated client; no wrapper/middleware.
5. REST smoke: get_symbol/get_price via orderBookDetails. WS: subscribe_order_book typed helper, offset dedup.
6. Gaps labelled: auth/order (Go signer FFI, no Rust SDK) absent fail-closed; funding_rate 0 (not in details); predicted fundings Err; L2 aggregation is core's job, levels empty not fabricated; reconnect/resync not yet in client (smoke only).
7. Gate: cargo test/clippy -p guilder-client-lighter; converter tests 58; testnet smoke evidence in README.
