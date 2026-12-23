//! Provenance: pinned to BOTH the generated trading.yaml
//! (abstraction) and the generated exchange-collection client
//! (spec + converter), fail-closed.

use crate::venue::{generated, HyperliquidClient};
use guilder_abstraction::{Provenance, TRADING_YAML_SHA256, TRADING_YAML_VERSION};

/// Provenance of this client: spec/converter fields come from the
/// generated client's own consts, trading.yaml fields from the
/// generated abstraction's consts. No handwritten placeholders.
pub fn hyperliquid_provenance() -> Provenance {
    Provenance {
        spec_version: generated::SPEC_VERSION.to_string(),
        spec_sha256: generated::SPEC_SHA256.to_string(),
        converter_version: generated::CONVERTER_VERSION.to_string(),
        trading_yaml_version: TRADING_YAML_VERSION.to_string(),
        trading_yaml_sha256: TRADING_YAML_SHA256.to_string(),
    }
}

impl HyperliquidClient {
    /// This client's pinned provenance.
    pub fn provenance(&self) -> Provenance {
        hyperliquid_provenance()
    }

    /// Fail closed unless `expected` matches every pin this client
    /// was built against (trading.yaml + generated spec/converter).
    pub fn verify_provenance(&self, expected: &Provenance) -> Result<(), String> {
        let actual = hyperliquid_provenance();
        if *expected != actual {
            return Err(format!(
                "provenance mismatch: expected {expected:?}, client pinned to {actual:?}"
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
        // Construction must not require a tokio runtime (WS runtime
        // is lazy); this test runs on a plain thread.
        let client = HyperliquidClient::with_network(HyperliquidNetwork::Testnet);
        let prov = client.provenance();
        assert_eq!(prov.trading_yaml_version, "0.2.0");
        assert_eq!(prov.spec_sha256, generated::SPEC_SHA256);
        assert_eq!(prov.converter_version, generated::CONVERTER_VERSION);
        assert!(client.verify_provenance(&hyperliquid_provenance()).is_ok());
        let mut wrong = hyperliquid_provenance();
        wrong.spec_sha256 = "0".repeat(64);
        assert!(client.verify_provenance(&wrong).is_err());
    }
}
