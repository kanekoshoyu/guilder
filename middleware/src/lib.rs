//! Guilder middleware (ABS-7, REQUIREMENTS-ABSTRACTION-2026-12-23).
//!
//! Naming: this is middleware, not a hardware abstraction layer — Guilder
//! talks to exchanges, not hardware. The STM32 HAL/LL/BSP split was the
//! thinking model for the layering only.
//!
//! Written once, shared by every venue client; per-venue differences are
//! config modes ([`MiddlewareConfig`]), never rewrites. Everything here is
//! deterministic and clock-free: callers pass timestamps in, so behaviour
//! is exactly reproducible in tests and backtests.
//!
//! Fail-closed rules:
//! - No `Default` anywhere for config. Missing/invalid config is an `Err`
//!   at construction (boot fail), never a synthesized fallback.
//! - Nothing is dropped silently: every dedup, gap, stale episode,
//!   drop-oldest and reject is counted.
//! - A sequence gap does not advance the tracker; only a snapshot
//!   baseline ([`SequenceTracker::on_snapshot`]) re-arms it.
//!
//! `BackpressurePolicy` / `ResyncReason` / `Provenance` are the ABS-2/5
//! generated types from `trading.yaml` (via `guilder-abstraction`),
//! re-exported here — never redefined locally.

mod config;
mod counters;
mod dedup;
mod heartbeat;
mod queue;
mod reconnect;
mod resync;
mod sequence;
pub mod facade;
pub mod hooks;

pub use config::{MiddlewareConfig, MiddlewareConfigError};
pub use counters::StreamCounters;
pub use dedup::{DedupOutcome, DedupWindow};
pub use heartbeat::{HeartbeatMonitor, HeartbeatStatus};
pub use queue::{BoundedQueue, PushOutcome};
pub use reconnect::ReconnectPolicy;
pub use resync::{ResyncError, ResyncState, ResyncStateMachine};
pub use sequence::{SequenceOutcome, SequenceTracker};

pub use facade::{FacadeError, GuilderClient};
pub use guilder_abstraction::{BackpressurePolicy, Provenance, ResyncReason};
pub use hooks::VenueHooks;
