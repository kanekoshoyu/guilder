# Guilder language TODO (Mister Sho 2026-12-23)

Current: Rust done (trading.yaml 0.2.0 generated crate + middleware + facade).
Python + Go targets done 2026-12-23 (CONV-GP): provenance consts parity,
generated packages in abstraction/target/{python,go}/.
Converter Go/Python done v0.1.0 (converter/, proven on Lighter, testnet).

TODO:
- [x] Python: provenance consts (version + sha256), parity with Rust generated crate
- [x] Go: trading.yaml codegen target + generated package + provenance
- [x] Converter Go/Python (OpenAPI -> native client, Lighter proof)
- [ ] Converter Rust native client + AsyncAPI/WS generation
- [ ] Typed response models (v1 is raw JSON passthrough by design)
