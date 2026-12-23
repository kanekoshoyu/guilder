//! Provenance, kept inside the Hyperliquid client (no shared layer).
//!
//! Above = guilder-abstraction (+ guilder-core); below = each exchange
//! implements the abstraction directly. This client pins itself to the
//! generated `trading.yaml` version/sha256 consts, fail-closed.

use crate::client::HyperliquidClient;
use guilder_abstraction::{Provenance, TRADING_YAML_SHA256, TRADING_YAML_VERSION};

/// Provenance of this hand-written client against trading.yaml 0.2.0.
/// Spec fields name the venue API surface it was written against; the
/// converter fields become real when the generated HL client replaces
/// this one.
pub fn hyperliquid_provenance() -> Provenance {
    Provenance {
        spec_version: "hyperliquid-api-2026-12".to_string(),
        spec_sha256: TRADING_YAML_SHA256.to_string(),
        converter_version: concat!("handwritten-", env!("CARGO_PKG_VERSION")).to_string(),
        trading_yaml_version: TRADING_YAML_VERSION.to_string(),
        trading_yaml_sha256: TRADING_YAML_SHA256.to_string(),
    }
}

impl HyperliquidClient {
    /// This client's pinned provenance.
    pub fn provenance(&self) -> Provenance {
        hyperliquid_provenance()
    }

    /// Fail closed unless `expected` matches the generated trading.yaml
    /// version + sha256 this client was built against.
    pub fn verify_provenance(&self, expected: &Provenance) -> Result<(), String> {
        if expected.trading_yaml_version != TRADING_YAML_VERSION
            || expected.trading_yaml_sha256 != TRADING_YAML_SHA256
        {
            return Err(format!(
                "provenance mismatch: expected trading.yaml {} {}, client pinned to {} {}",
                expected.trading_yaml_version,
                expected.trading_yaml_sha256,
                TRADING_YAML_VERSION,
                TRADING_YAML_SHA256,
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HyperliquidNetwork;

    #[test]
    fn provenance_pinned_and_fail_closed() {
        let client = HyperliquidClient::with_network(HyperliquidNetwork::Testnet);
        assert_eq!(client.provenance().trading_yaml_version, "0.2.0");
        assert!(client.verify_provenance(&hyperliquid_provenance()).is_ok());
        let mut wrong = hyperliquid_provenance();
        wrong.trading_yaml_sha256 = "0".repeat(64);
        assert!(client.verify_provenance(&wrong).is_err());
    }
}
