# Abstraction conformance ABS-1..12 (2026-12-23)

> **Superseded in part 2026-12-23:** no middleware layer (Mister Sho hard order). ABS-7/8/9 (middleware crate, VenueHooks, GuilderClient facade) are deleted/obliterated, guilder-hal/guilder-middleware/guilder-client-hyperliquid deleted from crates.io. Above = abstraction (+core); below = each exchange implements the abstraction directly using the exchange-collection generated client. Rows below are the historical audit record.
Order: abstraction first, then converter Go/Rust/Python. No client swarm until abstraction done.
Audit 2026-12-23 vs HEAD 7a09b4e; doctrine: trading.yaml only source, root-only,
snapshot/delta ordering, dedup, backpressure, timestamps, heartbeat, warmup,
provenance version+hash fail-closed, middleware once, MSP 4 hooks,
GuilderClient facade, core logical streams.

| ID | Status | Evidence |
|---|---|---|
| ABS-1 | done | `abstraction/trading.yaml:2` metadata 0.2.0; codegen `abstraction/codegen/src/main.rs:407,490-491` sha256(content)+consts; generated `abstraction/target/rust/src/guilder_abstraction.rs:16-17` VERSION 0.2.0 / SHA256 d6e216… (= `sha256sum trading.yaml`); generated crate `Cargo.toml:3` 0.2.0; regen-diff gate `scripts/check_abstraction.sh`. Root-only: `target/rust/src/lib.rs` flat re-export, only generated file beside it. Partial note: Python target carries no version/hash consts (ABS-1 scopes generated *crate*). |
| ABS-2 | done | yaml:370-380 StreamErrorKind{Reconnecting,Gap,AuthDead,Stale,Terminal,Unsupported}, BackpressurePolicy{Coalescible,Lossless}, ResyncReason{Gap,Reconnect,Stale,SnapshotFirst}; yaml:852-860 StreamError/SubscriptionAck/StreamHeartbeat exact fields. middleware re-exports generated types (`middleware/src/lib.rs`), no local redefinition. |
| ABS-3 | done | yaml:861-863 Candle exact fields (exchange+receive ts, closed, sequence); yaml:247-259 SubscribeCandles ack `Result<SubscriptionAck,StreamError>` + stream `Stream<Result<Candle,StreamError>>` (generated: BoxStream). Snapshot-first is contract wording + middleware ResyncStateMachine, not a venue impl (non-goal). |
| ABS-4 | done (interface) | yaml:261-268 WarmupSource::validity(request_id,data_type,coins,from,to); yaml:864-869 MissingRange/WarmupValidity{complete,percent:Decimal,missing_count,missing_ranges,request_id}. Backfill/streaming-ACK legs are indexer behaviour, not this interface. |
| ABS-5 | done | yaml:870-873 Provenance 5 fields; OrderStatus += Rejected,Expired (yaml enums). |
| ABS-6 | done | yaml:909-917 MarketDataVenue: GetMarketData+SubscribeMarketData+SubscribeCandles+ListingEventSource+Send+Sync, venue_id(). Note: WarmupSource NOT a supertrait (per ABS-6 text). |
| ABS-7 | done | `middleware/` guilder-middleware 0.1.0 workspace member; DedupWindow bounded+counters, SequenceTracker gap->ResyncReason::Gap no-advance, HeartbeatMonitor stale/dead-vs-quiet, ReconnectPolicy fixed schedule, ResyncStateMachine SnapshotFirst->Live->Resyncing->Live generation++, BoundedQueue both policies counted never-silent, StreamCounters received/deduped/gaps/resyncs/dropped/stale; MiddlewareConfig{heartbeat_stale_after_ms,reconnect_delays_ms,queue_capacity,backpressure} validated constructor, no Default (`middleware/src/config.rs`). |
| ABS-8 | done | `middleware/src/hooks.rs` VenueHooks exactly connect/auth/subscribe/snapshot, assoc Config/Error, nothing else. |
| ABS-9 | done (hardened in audit) | `middleware/src/facade.rs` GuilderClient<R,W>{rest,ws,config,provenance}, provenance()+verify_provenance fail-closed. Audit fix: `new()` now also pins trading_yaml_version/sha256 to generated TRADING_YAML_* consts — previously any non-empty self-consistent hash booted. |
| ABS-10 | done | `core/src/logical.rs` LogicalEnvelope{generation,sequence,exchange_ts_ms,receive_ts_ms,payload}, completeness() timestamp-presence only; re-exported `core/src/lib.rs`. Note: core MissingRange/Completeness(percent f64) mirror yaml types, caller converts to Decimal. |
| ABS-11 | done | middleware 36 tests: dedup/ordering-gap/heartbeat-stale/backpressure both/resync generation/reconnect schedule/provenance mismatch+wrong-yaml-hash; core 10 tests incl exhaustive-subset zero FP/FN; abstraction 5 generated tests (pre-existing types — ABS types compile-checked, no dedicated ABS-type test). |
| ABS-12 | partial | Gate script `scripts/check_abstraction.sh`: regen diff + clippy/check/test abstraction/middleware/core. Collector ONE PR still pending (worker: local commit only, no PR). Clients untouched; additive check run in audit (see commit message / report). |

Missing (out of ABS scope, not silently claimed): venue clients/Lighter/HL impl,
warmup backfill+streaming legs, Python provenance consts, ABS-type unit tests in
generated crate.
