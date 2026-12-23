pub mod client;
pub mod middleware_adapter;
pub mod extensions;
pub mod rate_limiter;
pub(crate) mod ws;
pub use client::*;
pub use extensions::*;
pub use client::HyperliquidNetwork;
pub use ws::manager::{is_reconnect_marker, WS_RECONNECTING_MARKER};

/// Token string marking the PERP (futures) ledger row in `get_balance`
/// output. Under the manual-account model spot and futures are SEPARATE
/// ledgers; the futures row is appended LAST and carries `__PERP__` so
/// consumers can split the two without positional fragility.
pub const PERP_LEDGER_TOKEN: &str = "__PERP__";
pub use middleware_adapter::{hyperliquid_guilder_client, hyperliquid_provenance, HyperliquidVenue, HyperliquidVenueConfig};
