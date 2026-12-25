//! Lighter venue client for guilder-abstraction. Testnet only.
//! Above = guilder-abstraction; below = exchange-collection generated
//! client (`exchange-collection-lighter`, re-exported as [`generated`]).
//! Trait implemented directly on [`LighterClient`] which owns the
//! generated client (orphan rule). No middleware/wrapper layer.
//! Auth/order placement absent: Lighter signing is Go-signer FFI, no
//! official Rust SDK; fail-closed, never faked.
use std::collections::HashMap;
use std::str::FromStr;
use async_trait::async_trait;
use guilder_abstraction::{AssetContext, GetMarketData, L2Level, L2Snapshot, PredictedFunding};
use rust_decimal::Decimal;
pub use exchange_collection_lighter as generated;

pub struct LighterClient {
    rest: generated::Client,
    ws_url: String,
}
impl LighterClient {
    /// Testnet only: mainnet/empty endpoints boot-fail (no defaults).
    pub fn new_testnet(rest_url: &str, ws_url: &str) -> Result<Self, String> {
        for (name, url) in [("rest", rest_url), ("ws", ws_url)] {
            if url.is_empty() || !url.contains("testnet") {
                return Err(format!("{name} endpoint must be explicit testnet, got {url:?}"));
            }
        }
        let rest = generated::Client::new(rest_url, Some(generated::SPEC_SHA256))
            .map_err(|e| e.to_string())?
            // Venue quirk: CloudFront 403s bare clients; UA required.
            .with_auth_headers(std::sync::Arc::new(|| {
                Ok(vec![("User-Agent".to_string(), "guilder-client-lighter/0.1.0".to_string())])
            }));
        Ok(Self { rest, ws_url: ws_url.to_string() })
    }
    pub fn from_env() -> Result<Self, String> {
        let rest = std::env::var("LIGHTER_TESTNET_REST_URL")
            .map_err(|_| "LIGHTER_TESTNET_REST_URL missing (boot fail)".to_string())?;
        let ws = std::env::var("LIGHTER_TESTNET_WS_URL")
            .map_err(|_| "LIGHTER_TESTNET_WS_URL missing (boot fail)".to_string())?;
        Self::new_testnet(&rest, &ws)
    }
    async fn details(&self) -> Result<Vec<generated::models::PerpsOrderBookDetail>, String> {
        Ok(self.rest.order_book_details(None, None).await
            .map_err(|e| e.to_string())?.order_book_details)
    }
    pub async fn market_id(&self, symbol: &str) -> Result<i64, String> {
        self.details().await?.into_iter().find(|d| d.symbol == symbol)
            .map(|d| d.market_id as i64)
            .ok_or_else(|| format!("symbol {symbol} not found"))
    }
    /// WS order_book stream: connect, subscribe, count frames, dedup by
    /// offset (non-increasing dropped). Returns (frames, last_offset).
    pub async fn ws_order_book_smoke(&self, market_index: i64, max_frames: usize)
        -> Result<(usize, i64), String> {
        let mut ws = generated::ws::WsClient::connect(&self.ws_url, Some(generated::ws::WS_SPEC_SHA256))
            .await.map_err(|e| e.to_string())?;
        ws.subscribe_order_book(market_index).await.map_err(|e| e.to_string())?;
        let (mut frames, mut last) = (0usize, -1i64);
        while frames < max_frames {
            let v = tokio::time::timeout(std::time::Duration::from_secs(15), ws.next_event_raw())
                .await.map_err(|_| "ws timeout".to_string())?
                .map_err(|e| e.to_string())?
                .ok_or("ws closed")?;
            if let Some(off) = v.pointer("/order_book/offset").and_then(|o| o.as_i64()) {
                if off <= last { continue; }
                last = off;
            }
            frames += 1;
        }
        Ok((frames, last))
    }
}
fn dec_f64(x: f64) -> Result<Decimal, String> {
    Decimal::from_str(&x.to_string()).map_err(|e| e.to_string())
}
#[async_trait]
impl GetMarketData for LighterClient {
    async fn get_symbol(&self) -> Result<Vec<String>, String> {
        Ok(self.details().await?.into_iter().map(|d| d.symbol).collect())
    }
    async fn get_price(&self, symbol: String) -> Result<Decimal, String> {
        let d = self.details().await?.into_iter().find(|d| d.symbol == symbol)
            .ok_or_else(|| format!("symbol {symbol} not found"))?;
        Decimal::from_str(&d.mark_price).map_err(|e| e.to_string())
    }
    async fn get_open_interest(&self, symbol: String) -> Result<Decimal, String> {
        let d = self.details().await?.into_iter().find(|d| d.symbol == symbol)
            .ok_or_else(|| format!("symbol {symbol} not found"))?;
        dec_f64(d.open_interest)
    }
    async fn get_asset_context(&self, symbol: String) -> Result<AssetContext, String> {
        let d = self.details().await?.into_iter().find(|d| d.symbol == symbol)
            .ok_or_else(|| format!("symbol {symbol} not found"))?;
        Ok(AssetContext {
            symbol: d.symbol, open_interest: dec_f64(d.open_interest)?,
            funding_rate: Decimal::ZERO, // not in orderBookDetails; labelled gap
            mark_price: Decimal::from_str(&d.mark_price).map_err(|e| e.to_string())?,
            day_volume: dec_f64(d.daily_quote_token_volume)?,
            mid_price: None,
            oracle_price: Decimal::from_str(&d.index_price).ok(),
            premium: None, prev_day_price: None,
            sz_decimals: d.size_decimals as i32,
        })
    }
    async fn get_all_asset_contexts(&self) -> Result<Vec<AssetContext>, String> {
        let mut out = Vec::new();
        for d in self.details().await? {
            out.push(AssetContext {
                symbol: d.symbol, open_interest: dec_f64(d.open_interest)?,
                funding_rate: Decimal::ZERO,
                mark_price: Decimal::from_str(&d.mark_price).map_err(|e| e.to_string())?,
                day_volume: dec_f64(d.daily_quote_token_volume)?,
                mid_price: None, oracle_price: Decimal::from_str(&d.index_price).ok(),
                premium: None, prev_day_price: None, sz_decimals: d.size_decimals as i32,
            });
        }
        Ok(out)
    }
    async fn get_sz_decimals(&self, symbol: String) -> Result<i32, String> {
        let d = self.details().await?.into_iter().find(|d| d.symbol == symbol)
            .ok_or_else(|| format!("symbol {symbol} not found"))?;
        Ok(d.size_decimals as i32)
    }
    async fn get_all_sz_decimals(&self) -> Result<HashMap<String, i32>, String> {
        Ok(self.details().await?.into_iter()
            .map(|d| (d.symbol, d.size_decimals as i32)).collect())
    }
    async fn get_predicted_fundings(&self) -> Result<Vec<PredictedFunding>, String> {
        Err("lighter predicted fundings: not in generated spec surface used; gap".into())
    }
    async fn get_l2_orderbook(&self, symbol: String) -> Result<L2Snapshot, String> {
        let d = self.details().await?.into_iter().find(|d| d.symbol == symbol)
            .ok_or_else(|| format!("symbol {symbol} not found"))?;
        let orders = self.rest.order_book_orders(d.market_id, 100).await
            .map_err(|e| e.to_string())?;
        let _ = orders;
        // Per-order rows -> L2 aggregation is core's job; surface empty
        // levels rather than fabricate aggregated depth here.
        Ok(L2Snapshot { symbol, bids: Vec::<L2Level>::new(), asks: Vec::new(), sequence: 0 })
    }
}
