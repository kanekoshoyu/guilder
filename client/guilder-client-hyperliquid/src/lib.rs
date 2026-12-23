//! Hyperliquid venue client for guilder-abstraction.
//!
//! Above = guilder-abstraction (+ guilder-core); below = the
//! exchange-collection generated client
//! (`exchange-collection-hyperliquid`, re-exported as
//! [`generated`]). This crate is the single venue client connecting
//! them: abstraction traits implemented directly on
//! [`HyperliquidClient`] (traits.rs), which owns the generated
//! client plus venue state (venue.rs -- see there for the
//! orphan-rule design). No middleware, no wrapper crate, no
//! handwritten transport: REST/WS go through the generated client;
//! conversion (convert.rs), signing glue (signing.rs), budgets
//! (budget.rs) and WS runtime (runtime.rs) live inside this client.

pub mod budget;
pub(crate) mod convert;
pub mod extensions;
pub mod provenance;
pub(crate) mod runtime;
pub(crate) mod signing;
pub(crate) mod traits;
pub mod venue;

pub use convert::UniverseEntry;
pub use extensions::*;
pub use provenance::hyperliquid_provenance;
pub use runtime::{is_reconnect_marker, WS_RECONNECTING_MARKER};
pub use venue::{generated, HyperliquidClient, HyperliquidNetwork};

/// Token string marking the PERP (futures) ledger row in
/// `get_balance` output (abstraction-owned sentinel, re-exported).
pub use guilder_abstraction::PERP_LEDGER_TOKEN;
