# guilder-client-lighter
Testnet-only, unpublished. Pipeline: exchange-collection spec -> converter 0.6.0 generated `exchange-collection-lighter` (REST+WS) -> `GetMarketData` trait directly on `LighterClient`. No middleware/wrapper, generated never hand-edited.
Converter 0.6.0 adds AsyncAPI type+channel subscribe style (Lighter) + null-address control channel + WS UA header (CDN 403 quirk). HL generated crate needs regen on collector merge (header version).
Smoke 2026-12-25 testnet: symbols=3, ETH price 1587.07, ws frames=3 last_offset=1086230.
Gaps: auth/orders absent (Go signer FFI), funding/predicted/L2-aggregation labelled in REQUIREMENTS.md.
Run: LIGHTER_TESTNET_REST_URL=https://api.testnet.lighter.xyz LIGHTER_TESTNET_WS_URL=wss://api.testnet.lighter.xyz/stream cargo run -p guilder-client-lighter --bin lighter_testnet_smoke
