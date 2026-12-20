//! guilder abstraction.
//!
//! `guilder_abstraction` is generated from `abstraction/trading.yaml`
//! by `abstraction/codegen` — never edit it directly. `exchange` and
//! `liquidation` are hand-written modules beside the generated code;
//! codegen only rewrites `guilder_abstraction.rs` and must not
//! overwrite them.

pub mod guilder_abstraction;
pub use guilder_abstraction::*;

/// Typed exchange surface (supertrait, handle, snapshot/ledger/
/// error/budget/agent-approval/cloid/instrument-rules).
pub mod exchange;
/// Liquidation map data types + source traits (compute in core).
pub mod liquidation;
pub use exchange::*;
pub use liquidation::*;
