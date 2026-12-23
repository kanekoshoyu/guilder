//! MSP adapter: Hyperliquid on the Guilder middleware (ABS-8/9).
//!
//! Exactly the four [`VenueHooks`]; reconnect/heartbeat/resync/dedup/
//! backpressure stay in middleware + the existing WS manager.
//! Stream names are the manager labels: `l2Book:BTC`, `trades:BTC`,
//! `candle:BTC:1m`, `activeAssetCtx:BTC`, `user:0x…`,
//! `orderUpdates:0x…`, `userNonFundingLedgerUpdates:0x…`.

use crate::client::{HyperliquidClient, HyperliquidNetwork};
use crate::ws::inbound::HyperliquidWsInboundMessage;
use crate::ws::manager::HyperliquidSubscription;
use guilder_abstraction::{
    GetMarketData, Provenance, TRADING_YAML_SHA256, TRADING_YAML_VERSION,
};
use guilder_middleware::{GuilderClient, MiddlewareConfig, VenueHooks};
use tokio::sync::broadcast;

/// BSP config for the Hyperliquid venue. No defaults: middleware config is
/// required and validated at construction (boot fail, never synthesized).
#[derive(Clone, Debug)]
pub struct HyperliquidVenueConfig {
    pub network: HyperliquidNetwork,
    pub middleware: MiddlewareConfig,
}

/// Provenance of this hand-written client against trading.yaml 0.2.0.
/// Spec fields name the venue API surface it was written against; the
/// converter fields become real when the generated HL client replaces
/// this one (converter stage, after abstraction).
pub fn hyperliquid_provenance() -> Provenance {
    Provenance {
        spec_version: "hyperliquid-api-2026-12".to_string(),
        spec_sha256: TRADING_YAML_SHA256.to_string(),
        converter_version: "handwritten-0.8.0".to_string(),
        trading_yaml_version: TRADING_YAML_VERSION.to_string(),
        trading_yaml_sha256: TRADING_YAML_SHA256.to_string(),
    }
}

/// One facade: REST and WS are separate client instances inside it.
pub fn hyperliquid_guilder_client(
    config: HyperliquidVenueConfig,
) -> Result<GuilderClient<HyperliquidClient, HyperliquidClient>, guilder_middleware::FacadeError> {
    GuilderClient::new(
        HyperliquidClient::with_network(config.network),
        HyperliquidClient::with_network(config.network),
        config.middleware,
        hyperliquid_provenance(),
    )
}

pub struct HyperliquidVenue {
    client: Option<HyperliquidClient>,
    receivers: Vec<broadcast::Receiver<Result<HyperliquidWsInboundMessage, String>>>,
}

impl Default for HyperliquidVenue {
    fn default() -> Self {
        Self::new()
    }
}

impl HyperliquidVenue {
    pub fn new() -> Self {
        Self {
            client: None,
            receivers: Vec::new(),
        }
    }

    pub fn client(&self) -> Option<&HyperliquidClient> {
        self.client.as_ref()
    }

    fn require_client(&self) -> Result<&HyperliquidClient, String> {
        self.client
            .as_ref()
            .ok_or_else(|| "hyperliquid venue not connected: boot fail".to_string())
    }
}

fn parse_stream(stream: &str) -> Result<HyperliquidSubscription, String> {
    let mut parts = stream.splitn(3, ':');
    let kind = parts.next().unwrap_or_default();
    let arg = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("invalid stream {stream:?}: missing coin/user"))?;
    match kind {
        "l2Book" => Ok(HyperliquidSubscription::L2Book {
            coin: arg.to_string(),
            n_sig_figs: None,
        }),
        "trades" => Ok(HyperliquidSubscription::Trades {
            coin: arg.to_string(),
        }),
        "candle" => {
            let interval = parts
                .next()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("invalid stream {stream:?}: missing interval"))?;
            Ok(HyperliquidSubscription::Candle {
                coin: arg.to_string(),
                interval: interval.to_string(),
            })
        }
        "activeAssetCtx" => Ok(HyperliquidSubscription::ActiveAssetCtx {
            coin: arg.to_string(),
        }),
        "user" => Ok(HyperliquidSubscription::UserEvents {
            user_addr: arg.to_string(),
        }),
        "orderUpdates" => Ok(HyperliquidSubscription::OrderUpdates {
            user_addr: arg.to_string(),
        }),
        "userNonFundingLedgerUpdates" => Ok(HyperliquidSubscription::NonFundingLedger {
            user_addr: arg.to_string(),
        }),
        _ => Err(format!("unknown hyperliquid stream {stream:?}")),
    }
}

impl VenueHooks for HyperliquidVenue {
    type Config = HyperliquidVenueConfig;
    type Error = String;

    async fn connect(&mut self, config: &Self::Config) -> Result<(), Self::Error> {
        self.client = Some(HyperliquidClient::with_network(config.network));
        Ok(())
    }

    async fn auth(&mut self) -> Result<(), Self::Error> {
        // Public market data needs no auth; signed actions authenticate
        // per-request (EIP-712) inside the client. Fail closed if the
        // lifecycle skipped connect.
        self.require_client().map(|_| ())
    }

    async fn subscribe(&mut self, stream: &str) -> Result<(), Self::Error> {
        let subscription = parse_stream(stream)?;
        let manager = self.require_client()?.market_ws_manager.clone();
        let receiver = manager.subscribe(subscription).await?;
        self.receivers.push(receiver);
        Ok(())
    }

    async fn snapshot(&mut self, stream: &str) -> Result<(), Self::Error> {
        let subscription = parse_stream(stream)?;
        let client = self.require_client()?;
        match subscription {
            HyperliquidSubscription::L2Book { coin, .. } => {
                client.get_l2_orderbook(coin).await.map(|_| ())
            }
            HyperliquidSubscription::ActiveAssetCtx { coin } => {
                client.get_asset_context(coin).await.map(|_| ())
            }
            other => Err(format!(
                "no REST snapshot for stream {}; resync via resubscribe",
                other.label()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guilder_abstraction::BackpressurePolicy;

    fn config() -> HyperliquidVenueConfig {
        HyperliquidVenueConfig {
            network: HyperliquidNetwork::Testnet,
            middleware: MiddlewareConfig::new(5_000, vec![0, 1_000, 5_000], 1024, BackpressurePolicy::Lossless)
                .unwrap(),
        }
    }

    #[tokio::test]
    async fn facade_boots_with_pinned_provenance() {
        let client = hyperliquid_guilder_client(config()).unwrap();
        assert_eq!(client.provenance().trading_yaml_version, "0.2.0");
        assert!(client.verify_provenance(&hyperliquid_provenance()).is_ok());
    }

    #[test]
    fn stream_names_parse_and_reject_unknown() {
        assert!(parse_stream("l2Book:BTC").is_ok());
        assert!(parse_stream("candle:BTC:1m").is_ok());
        assert!(parse_stream("user:0xabc").is_ok());
        assert!(parse_stream("bogus:BTC").is_err());
        assert!(parse_stream("l2Book:").is_err());
        assert!(parse_stream("candle:BTC").is_err());
    }

    #[tokio::test]
    async fn hooks_fail_closed_before_connect() {
        let mut venue = HyperliquidVenue::new();
        assert!(venue.auth().await.is_err());
        assert!(venue.subscribe("l2Book:BTC").await.is_err());
        venue.connect(&config()).await.unwrap();
        venue.auth().await.unwrap();
    }
}
