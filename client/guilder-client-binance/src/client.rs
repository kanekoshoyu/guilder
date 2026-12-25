//! Binance USDM venue client: guilder-abstraction traits implemented
//! directly on/for the exchange-collection generated client
//! (`exchange-collection-binance`). No wrapper layer, no hand-written
//! under-layer. Signed endpoints are a named gap: HMAC signing is not
//! generated (no x-signing descriptor in spec yet).
use async_trait::async_trait;
use exchange_collection_binance::models;
use guilder_abstraction::{AssetContext, L2Level, L2Snapshot, PredictedFunding};
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::str::FromStr;

pub struct BinanceClient {
    generated: exchange_collection_binance::Client,
}

impl BinanceClient {
    /// `base_url` explicit, no mainnet default. Testnet:
    /// `https://testnet.binancefuture.com`.
    pub fn new(base_url: &str, pinned_spec_sha256: &str) -> Result<Self, String> {
        Ok(Self {
            generated: exchange_collection_binance::Client::new(
                base_url.to_string(),
                Some(pinned_spec_sha256),
            )
            .map_err(|e| e.to_string())?,
        })
    }
    pub fn generated(&self) -> &exchange_collection_binance::Client {
        &self.generated
    }
}

fn dec(s: &Option<String>) -> Result<Decimal, String> {
    Decimal::from_str(s.as_deref().ok_or("missing decimal field")?)
        .map_err(|e| e.to_string())
}

#[async_trait]
impl guilder_abstraction::TestServer for BinanceClient {
    async fn ping(&self) -> Result<bool, String> {
        self.generated.test_connectivity().await.map(|_| true).map_err(|e| e.to_string())
    }
    async fn get_server_time(&self) -> Result<i64, String> {
        let r = self.generated.check_server_time().await.map_err(|e| e.to_string())?;
        r.server_time.ok_or_else(|| "missing serverTime".to_string())
    }
}

#[async_trait]
impl guilder_abstraction::GetMarketData for BinanceClient {
    async fn get_symbol(&self) -> Result<Vec<String>, String> {
        let r = self.generated.exchange_information().await.map_err(|e| e.to_string())?;
        Ok(r.symbols.unwrap_or_default().into_iter().filter_map(|s| s.symbol).collect())
    }
    async fn get_price(&self, symbol: String) -> Result<Decimal, String> {
        let r = self.generated.symbol_price_ticker(Some(symbol)).await.map_err(|e| e.to_string())?;
        match r {
            models::SymbolPriceTickerResponse::SymbolPriceTickerResponseVariant0(v) => dec(&v.price),
            _ => Err("unexpected ticker shape".into()),
        }
    }
    async fn get_open_interest(&self, symbol: String) -> Result<Decimal, String> {
        let r = self.generated.open_interest(symbol).await.map_err(|e| e.to_string())?;
        dec(&r.open_interest)
    }
    async fn get_asset_context(&self, symbol: String) -> Result<AssetContext, String> {
        let oi = self.get_open_interest(symbol.clone()).await?;
        let price = self.get_price(symbol.clone()).await?;
        Ok(AssetContext {
            symbol, open_interest: oi, funding_rate: Decimal::ZERO,
            mark_price: price, day_volume: Decimal::ZERO,
            mid_price: Some(price), oracle_price: None, premium: None,
            prev_day_price: None, sz_decimals: 0,
        })
    }
    async fn get_all_asset_contexts(&self) -> Result<Vec<AssetContext>, String> {
        Err("not implemented: batch premiumIndex mapping pending".into())
    }
    async fn get_sz_decimals(&self, symbol: String) -> Result<i32, String> {
        Ok(*self.get_all_sz_decimals().await?.get(&symbol).ok_or("unknown symbol")?)
    }
    async fn get_all_sz_decimals(&self) -> Result<HashMap<String, i32>, String> {
        let r = self.generated.exchange_information().await.map_err(|e| e.to_string())?;
        Ok(r.symbols.unwrap_or_default().into_iter()
            .filter_map(|s| Some((s.symbol?, s.quantity_precision? as i32))).collect())
    }
    async fn get_predicted_fundings(&self) -> Result<Vec<PredictedFunding>, String> {
        Err("not implemented: fundingInfo mapping pending".into())
    }
    async fn get_l2_orderbook(&self, symbol: String) -> Result<L2Snapshot, String> {
        let r = self.generated.order_book(symbol.clone(), Some(100)).await.map_err(|e| e.to_string())?;
        fn levels<T: serde::Serialize>(v: Option<Vec<Vec<T>>>) -> Vec<L2Level> {
            v.unwrap_or_default().into_iter().filter_map(|row| {
                let get = |i: usize| -> Option<Decimal> {
                    let s = serde_json::to_value(row.get(i)?).ok()?;
                    Decimal::from_str(s.as_str()?).ok()
                };
                Some(L2Level { price: get(0)?, volume: get(1)? })
            }).collect()
        }
        Ok(L2Snapshot { symbol, bids: levels(r.bids), asks: levels(r.asks),
            sequence: r.last_update_id.unwrap_or_default() })
    }
}
