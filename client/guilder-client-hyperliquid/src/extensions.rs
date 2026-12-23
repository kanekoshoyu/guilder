//! Indexer-driven Guilder client extensions (single-source
//! doctrine, Kimura 2026-12-19): every venue ingest the indexer
//! needs that the `guilder-abstraction` traits cannot carry lives
//! here as a typed extension on the vendored client — the same
//! precedent as `UniverseEntry` / `get_universe_and_contexts` /
//! `subscribe_l2_snapshot_nsf`. Raw HL JSON is converted to these
//! Guilder types immediately inside the client; the indexer never
//! hand-rolls venue wire parsing.
//!
//! Extensions:
//! - `Candle` + `subscribe_candle` / `get_candle_snapshot`
//!   (abstraction has no candle type at all). Full OHLC carried;
//!   downstream close-only products are a consumer decision.
//! - `TradePrint` + `subscribe_trade_prints` (abstraction `Fill`
//!   drops `users[buyer,seller]`/`hash`, which is the entire
//!   liquidation discovery + fill-state payload).
//! - `AccountState` + `get_account_state(address)` for arbitrary
//!   addresses (trait snapshot is bound to one authenticated
//!   address and drops liquidationPx/leverage/margin fields the
//!   liquidation book is built from). Flat addresses are explicit
//!   (empty positions), parse drops are counted, never silent.
//! - `get_sub_accounts` / `get_vault_addresses` /
//!   `get_leaderboard` discovery inputs as typed addresses/rows.
//!
//! REST extension calls are PACED (`acquire_paced`): they queue at
//! the client's hard weight/min budget instead of failing fast,
//! preserving the indexer's scheduler/coverage semantics (fast
//! 500w + slow 200w = 700/min) with the budget and usage counters
//! unified inside the Guilder client. Trader trait calls keep
//! their existing fail-fast limiter behaviour.

use crate::convert::HyperliquidWsInboundMessage;
use crate::runtime::{managed_stream, HyperliquidSubscription};
use crate::venue::{HyperliquidClient, HyperliquidNetwork};
use guilder_abstraction::{BoxStream, OrderSide};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

/// Venue REST weights for the extension calls (single source for
/// indexer usage accounting; do not restate at call sites).
pub const WEIGHT_ACCOUNT_STATE: u32 = 2;
pub const WEIGHT_SUB_ACCOUNTS: u32 = 20;
pub const WEIGHT_VAULT_SUMMARIES: u32 = 20;
pub const WEIGHT_UNIVERSE_AND_CONTEXTS: u32 = 20;

/// One venue candle, full OHLC fidelity (Decimal exact).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candle {
    pub symbol: String,
    pub interval: String,
    pub open_time_ms: i64,
    pub close_time_ms: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
    pub trades: i64,
}

/// One public trade print with both counterparties.
/// `users = [buyer, seller]` on the wire; expansion into two
/// signed per-address fills is consumer-side above Guilder.
#[derive(Debug, Clone, PartialEq)]
pub struct TradePrint {
    pub symbol: String,
    pub side: OrderSide,
    pub price: Decimal,
    pub volume: Decimal,
    pub timestamp_ms: i64,
    pub trade_id: i64,
    pub buyer: String,
    pub seller: String,
    pub hash: Option<String>,
}

/// Full clearinghouse summary for one arbitrary address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccountStateSummary {
    pub account_value: Decimal,
    pub withdrawable: Decimal,
    pub total_margin_used: Decimal,
    pub cross_maintenance_margin_used: Decimal,
    pub total_ntl_pos: Decimal,
}

/// One position with every field the liquidation book needs.
/// `size` is signed (positive long, negative short);
/// `entry_price`/`liquidation_price` are `None` when the venue
/// reports null — never silently zeroed or dropped here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatePosition {
    pub symbol: String,
    pub size: Decimal,
    pub entry_price: Option<Decimal>,
    pub leverage_type: String,
    pub leverage_value: Decimal,
    pub liquidation_price: Option<Decimal>,
    pub margin_used: Decimal,
    pub position_value: Decimal,
    pub unrealized_pnl: Decimal,
}

/// Full account state for an arbitrary address. A flat address is
/// `positions: []` with `missing_asset_positions: false` — visibly
/// different from a malformed response missing the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub address: String,
    pub summary: AccountStateSummary,
    pub positions: Vec<AccountStatePosition>,
    /// Rows skipped for a missing coin (counted, never silent).
    pub dropped_positions: u64,
    pub missing_asset_positions: bool,
}

/// One leaderboard row, typed (stats-data, mainnet only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaderboardEntry {
    pub address: String,
    pub account_value: Decimal,
    pub day_volume: Decimal,
    pub month_volume: Decimal,
}

/// One hourly realized funding settlement (`fundingHistory`).
/// `time_ms` is the venue settlement timestamp (hour boundary +
/// small jitter); consumers bucket by floor to the hour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FundingHistoryEntry {
    pub symbol: String,
    pub time_ms: i64,
    pub funding_rate: Decimal,
    pub premium: Decimal,
}

/// Venue weight for `fundingHistory`: 20 + 1 per 20 rows returned
/// (estimated from the requested window, as charged). Responses
/// cap at 500 rows; callers chunk windows to <=500 hours.
pub fn funding_history_weight(start_ms: i64, end_ms: i64) -> u32 {
    let hours = ((end_ms - start_ms).max(0) / 3_600_000).max(0) as u64;
    20 + hours.div_ceil(20) as u32
}

pub(crate) fn map_funding_history(
    v: &Value,
    symbol: &str,
) -> Result<Vec<FundingHistoryEntry>, String> {
    let rows = v
        .as_array()
        .ok_or_else(|| format!("fundingHistory {symbol}: non-array response"))?;
    let mut out: Vec<FundingHistoryEntry> = rows
        .iter()
        .filter_map(|r| {
            Some(FundingHistoryEntry {
                symbol: r
                    .get("coin")
                    .and_then(|c| c.as_str())
                    .unwrap_or(symbol)
                    .to_string(),
                time_ms: r.get("time")?.as_i64()?,
                funding_rate: dec_value(r.get("fundingRate")?)?,
                premium: r.get("premium").map(dec_or_zero).unwrap_or(Decimal::ZERO),
            })
        })
        .collect();
    out.sort_by_key(|e| e.time_ms);
    out.dedup_by_key(|e| e.time_ms);
    Ok(out)
}

fn dec_value(v: &Value) -> Option<Decimal> {
    match v {
        Value::String(s) => Decimal::from_str(s).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn dec_or_zero(v: &Value) -> Decimal {
    dec_value(v).unwrap_or(Decimal::ZERO)
}

/// Candle interval length in seconds for venue interval strings.
pub fn candle_interval_secs(interval: &str) -> Option<i64> {
    Some(match interval {
        "1m" => 60,
        "3m" => 180,
        "5m" => 300,
        "15m" => 900,
        "30m" => 1800,
        "1h" => 3600,
        "2h" => 7200,
        "4h" => 14400,
        "8h" => 28800,
        "12h" => 43200,
        "1d" => 86400,
        "3d" => 259200,
        "1w" => 604800,
        "1M" => 2592000,
        _ => return None,
    })
}

/// Venue weight for `candleSnapshot`: 20 + 1 per 60 candles in the
/// requested window (estimated from window/interval, as charged).
pub fn candle_snapshot_weight(interval: &str, start_ms: i64, end_ms: i64) -> u32 {
    let secs = candle_interval_secs(interval).unwrap_or(60).max(1);
    let candles = ((end_ms - start_ms).max(0) / 1000 / secs).max(0) as u64;
    20 + candles.div_ceil(60) as u32
}

/// Map one wire candle object. `symbol`/`interval` fall back to the
/// request context (snapshot rows may omit `s`/`i`; WS rows carry
/// them). Rows without a positive close are rejected (`None`) —
/// the same validity rule the indexer applied before.
pub(crate) fn map_candle(v: &Value, symbol: &str, interval: &str) -> Option<Candle> {
    let close = dec_value(v.get("c")?)?;
    if close <= Decimal::ZERO {
        return None;
    }
    let open_time_ms = v.get("t")?.as_i64()?;
    Some(Candle {
        symbol: v
            .get("s")
            .and_then(|s| s.as_str())
            .unwrap_or(symbol)
            .to_string(),
        interval: v
            .get("i")
            .and_then(|s| s.as_str())
            .unwrap_or(interval)
            .to_string(),
        open_time_ms,
        close_time_ms: v.get("T").and_then(|t| t.as_i64()).unwrap_or(open_time_ms),
        open: v.get("o").map(dec_or_zero).unwrap_or(Decimal::ZERO),
        high: v.get("h").map(dec_or_zero).unwrap_or(Decimal::ZERO),
        low: v.get("l").map(dec_or_zero).unwrap_or(Decimal::ZERO),
        close,
        volume: v.get("v").map(dec_or_zero).unwrap_or(Decimal::ZERO),
        trades: v.get("n").and_then(|n| n.as_i64()).unwrap_or(0),
    })
}

pub(crate) fn map_candle_snapshot(
    v: &Value,
    symbol: &str,
    interval: &str,
) -> Result<Vec<Candle>, String> {
    let rows = v
        .as_array()
        .ok_or_else(|| format!("candleSnapshot {symbol}: non-array response"))?;
    let mut out: Vec<Candle> = rows
        .iter()
        .filter_map(|r| map_candle(r, symbol, interval))
        .collect();
    out.sort_by_key(|c| c.open_time_ms);
    out.dedup_by_key(|c| c.open_time_ms);
    Ok(out)
}

/// Map a full `clearinghouseState` response for `address`.
pub(crate) fn map_account_state(address: &str, v: &Value) -> AccountState {
    let mut positions = Vec::new();
    let mut dropped = 0u64;
    let missing = v.get("assetPositions").and_then(|a| a.as_array()).is_none();
    if let Some(aps) = v.get("assetPositions").and_then(|a| a.as_array()) {
        for ap in aps {
            let p = &ap["position"];
            let Some(coin) = p.get("coin").and_then(|c| c.as_str()) else {
                dropped += 1;
                continue;
            };
            positions.push(AccountStatePosition {
                symbol: coin.to_string(),
                size: dec_or_zero(&p["szi"]),
                entry_price: dec_value(&p["entryPx"]),
                leverage_type: p["leverage"]["type"].as_str().unwrap_or("").to_string(),
                leverage_value: dec_or_zero(&p["leverage"]["value"]),
                liquidation_price: dec_value(&p["liquidationPx"]),
                margin_used: dec_or_zero(&p["marginUsed"]),
                position_value: dec_or_zero(&p["positionValue"]),
                unrealized_pnl: dec_or_zero(&p["unrealizedPnl"]),
            });
        }
    }
    AccountState {
        address: address.to_string(),
        summary: AccountStateSummary {
            account_value: dec_or_zero(&v["marginSummary"]["accountValue"]),
            withdrawable: dec_or_zero(&v["withdrawable"]),
            total_margin_used: dec_or_zero(&v["marginSummary"]["totalMarginUsed"]),
            cross_maintenance_margin_used: dec_or_zero(&v["crossMaintenanceMarginUsed"]),
            total_ntl_pos: dec_or_zero(&v["marginSummary"]["totalNtlPos"]),
        },
        positions,
        dropped_positions: dropped,
        missing_asset_positions: missing,
    }
}

pub(crate) fn map_sub_accounts(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["subAccountUser"].as_str().map(|s| s.to_lowercase()))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn map_vault_addresses(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    ["vaultAddress", "address", "vault"]
                        .iter()
                        .find_map(|k| x[*k].as_str())
                        .map(|s| s.to_lowercase())
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn map_leaderboard(v: &Value) -> Vec<LeaderboardEntry> {
    let rows = v
        .get("leaderboardRows")
        .and_then(|r| r.as_array())
        .or_else(|| v.as_array());
    let Some(rows) = rows else { return Vec::new() };
    rows.iter()
        .filter_map(|r| {
            let address = r["ethAddress"].as_str()?.to_lowercase();
            let window_volume = |win: &str| {
                r["windowPerformances"]
                    .as_array()
                    .and_then(|ws| {
                        ws.iter()
                            .find(|w| w[0].as_str() == Some(win))
                            .map(|w| dec_or_zero(&w[1]["vlm"]))
                    })
                    .unwrap_or(Decimal::ZERO)
            };
            Some(LeaderboardEntry {
                address,
                account_value: dec_or_zero(&r["accountValue"]),
                day_volume: window_volume("day"),
                month_volume: window_volume("month"),
            })
        })
        .collect()
}

impl HyperliquidClient {
    /// Extension: live candle stream for one coin/interval over the
    /// managed market WS connection (reconnect/replay inside the
    /// manager; a reconnect surfaces as `Err(WS_RECONNECTING_MARKER)`
    /// so consumers can mark gap-suspect state, then data resumes).
    pub fn subscribe_candle(
        &self,
        symbol: String,
        interval: String,
    ) -> BoxStream<Result<Candle, String>> {
        let subscription = HyperliquidSubscription::Candle {
            coin: symbol,
            interval,
        };
        Box::pin(managed_stream(
            self.market_manager(),
            subscription,
            |msg: HyperliquidWsInboundMessage| match msg.as_candle() {
                Some(candle) => vec![Ok(candle)],
                None => vec![],
            },
        ))
    }

    /// Extension: candle history snapshot (paced REST). Weight is
    /// charged by `candle_snapshot_weight` inside the client budget.
    pub async fn get_candle_snapshot(
        &self,
        symbol: &str,
        interval: &str,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<Candle>, String> {
        let weight = candle_snapshot_weight(interval, start_ms, end_ms);
        let v = self
            .info_post_paced(
                serde_json::json!({"type": "candleSnapshot", "req": {
                    "coin": symbol, "interval": interval,
                    "startTime": start_ms, "endTime": end_ms}}),
                weight,
                "get_candle_snapshot",
            )
            .await?;
        map_candle_snapshot(&v, symbol, interval)
    }

    /// Extension: public trade prints with buyer/seller/hash for
    /// one coin over the managed market WS connection. Reconnect
    /// surfaces as `Err(WS_RECONNECTING_MARKER)` (consumers mark
    /// baselined holders dirty — fills in the gap are unknown).
    pub fn subscribe_trade_prints(&self, symbol: String) -> BoxStream<Result<TradePrint, String>> {
        let subscription = HyperliquidSubscription::Trades { coin: symbol };
        Box::pin(managed_stream(
            self.market_manager(),
            subscription,
            |msg: HyperliquidWsInboundMessage| match msg.as_trade_prints() {
                Some(prints) => prints.into_iter().map(Ok).collect(),
                None => vec![],
            },
        ))
    }

    /// Extension: full account state for an ARBITRARY address
    /// (paced REST, weight 2). No auth/user binding.
    pub async fn get_account_state(&self, address: &str) -> Result<AccountState, String> {
        let v = self
            .info_post_paced(
                serde_json::json!({"type": "clearinghouseState", "user": address}),
                WEIGHT_ACCOUNT_STATE,
                "get_account_state",
            )
            .await?;
        Ok(map_account_state(address, &v))
    }

    /// Extension: sub-account addresses for a user (paced, w20).
    /// Null (no subs) maps to empty.
    pub async fn get_sub_accounts(&self, user: &str) -> Result<Vec<String>, String> {
        let v = self
            .info_post_paced(
                serde_json::json!({"type": "subAccounts", "user": user}),
                WEIGHT_SUB_ACCOUNTS,
                "get_sub_accounts",
            )
            .await?;
        Ok(map_sub_accounts(&v))
    }

    /// Extension: vault addresses (paced, w20; may be empty).
    pub async fn get_vault_addresses(&self) -> Result<Vec<String>, String> {
        let v = self
            .info_post_paced(
                serde_json::json!({"type": "vaultSummaries"}),
                WEIGHT_VAULT_SUMMARIES,
                "get_vault_addresses",
            )
            .await?;
        Ok(map_vault_addresses(&v))
    }

    /// Extension: hourly realized funding history (paced REST,
    /// weight 20 + 1/20 rows, 500-row response cap — chunk the
    /// window). Real venue history only; there is no OI/volume
    /// counterpart to pair it with.
    pub async fn get_funding_history(
        &self,
        symbol: &str,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<FundingHistoryEntry>, String> {
        let weight = funding_history_weight(start_ms, end_ms);
        let v = self
            .info_post_paced(
                serde_json::json!({"type": "fundingHistory",
                    "coin": symbol,
                    "startTime": start_ms, "endTime": end_ms}),
                weight,
                "get_funding_history",
            )
            .await?;
        map_funding_history(&v, symbol)
    }

    /// Extension: typed leaderboard rows (stats-data GET, mainnet
    /// only — there is no testnet leaderboard; asking is an error,
    /// never a silent mainnet answer on a testnet client).
    /// Venue glue: stats-data is a different host absent from the
    /// exchange-collection spec, so the generated client cannot
    /// carry it; this one GET lives in the venue client until the
    /// spec/converter grows a typed stats-data operation.
    pub async fn get_leaderboard(&self) -> Result<Vec<LeaderboardEntry>, String> {
        if self.network != HyperliquidNetwork::Mainnet {
            return Err("leaderboard is mainnet-only (stats-data)".to_string());
        }
        let resp = reqwest::Client::new()
            .get("https://stats-data.hyperliquid.xyz/Mainnet/leaderboard")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        if status.as_u16() == 429 {
            self.rest_limiter.record_http_429();
            return Err("http_429 leaderboard".to_string());
        }
        if !status.is_success() {
            return Err(format!("leaderboard HTTP {status}"));
        }
        let v: Value = resp.json().await.map_err(|e| e.to_string())?;
        Ok(map_leaderboard(&v))
    }

    /// Cumulative REST usage for this client's unified budget.
    pub fn rest_usage_totals(&self) -> crate::budget::RestUsageTotals {
        self.rest_limiter.usage_totals()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dec(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn candle_fixture_full_ohlc_and_validity() {
        let body = json!([
            {"t": 3600000i64, "T": 3659999i64, "s": "BTC", "i": "1m",
             "o": "100.0", "c": "101.5", "h": "102.0", "l": "99.5",
             "v": "2.5", "n": 7},
            {"t": 1800000i64, "c": "100.0", "v": "1.0", "n": 3},
            {"t": 5400000i64, "c": "0", "v": "0", "n": 0}]);
        let rows = map_candle_snapshot(&body, "BTC", "1m").unwrap();
        assert_eq!(rows.len(), 2, "zero-close row rejected");
        assert_eq!(rows[0].open_time_ms, 1800000, "sorted");
        assert_eq!(rows[0].symbol, "BTC", "request-context fallback");
        assert_eq!(rows[1].close, dec("101.5"));
        assert_eq!(rows[1].open, dec("100.0"));
        assert_eq!(rows[1].high, dec("102.0"));
        assert_eq!(rows[1].low, dec("99.5"));
        assert_eq!(rows[1].volume, dec("2.5"));
        assert_eq!(rows[1].trades, 7);
        assert!(map_candle_snapshot(&json!({"error": 1}), "BTC", "1m").is_err());
        // Weight formula parity with indexer candle_weight (1m).
        assert_eq!(candle_snapshot_weight("1m", 0, 86_400_000), 44);
        assert_eq!(candle_snapshot_weight("1m", 0, 3 * 86_400_000), 92);
    }

    #[test]
    fn account_state_fixture_full_fields_flat_and_drops() {
        let body = json!({
        "marginSummary": {"accountValue": "1000.5", "totalNtlPos": "5000",
                          "totalRawUsd": "0", "totalMarginUsed": "250"},
        "crossMaintenanceMarginUsed": "125.25",
        "withdrawable": "750.5",
        "assetPositions": [
            {"type": "oneWay", "position": {
                "coin": "BTC", "szi": "-0.5", "entryPx": "100000",
                "leverage": {"type": "cross", "value": 20},
                "liquidationPx": "120000.5", "marginUsed": "250",
                "positionValue": "-50000", "unrealizedPnl": "-123.4"}},
            {"type": "oneWay", "position": {
                "coin": "ETH", "szi": "2", "entryPx": null,
                "leverage": {"type": "isolated", "value": 5},
                "liquidationPx": null, "marginUsed": "10",
                "positionValue": "6000", "unrealizedPnl": "0"}},
            {"type": "oneWay", "position": {"szi": "1"}}
        ]});
        let st = map_account_state("0xabc", &body);
        assert_eq!(st.summary.account_value, dec("1000.5"));
        assert_eq!(st.summary.withdrawable, dec("750.5"));
        assert_eq!(st.summary.total_margin_used, dec("250"));
        assert_eq!(st.summary.cross_maintenance_margin_used, dec("125.25"));
        assert_eq!(st.summary.total_ntl_pos, dec("5000"));
        assert_eq!(st.positions.len(), 2);
        assert_eq!(st.dropped_positions, 1, "coin-less row counted");
        assert!(!st.missing_asset_positions);
        let btc = &st.positions[0];
        assert_eq!(btc.size, dec("-0.5"), "signed size kept");
        assert_eq!(btc.entry_price, Some(dec("100000")));
        assert_eq!(btc.leverage_type, "cross");
        assert_eq!(btc.leverage_value, dec("20"));
        assert_eq!(btc.liquidation_price, Some(dec("120000.5")));
        assert_eq!(
            btc.position_value,
            dec("-50000"),
            "sign kept; consumer abs()"
        );
        let eth = &st.positions[1];
        assert_eq!(eth.entry_price, None, "null entry explicit, not dropped");
        assert_eq!(eth.liquidation_price, None);

        // Flat address: explicit empty, not missing.
        let flat = map_account_state(
            "0x0",
            &json!({
            "marginSummary": {"accountValue": "0", "totalMarginUsed": "0",
                              "totalNtlPos": "0"},
            "withdrawable": "0", "crossMaintenanceMarginUsed": "0",
            "assetPositions": []}),
        );
        assert!(flat.positions.is_empty() && !flat.missing_asset_positions);
        // Malformed: missing field is labelled, never reads as flat.
        let bad = map_account_state("0x0", &json!({"marginSummary": {}}));
        assert!(bad.missing_asset_positions);
    }

    #[test]
    fn discovery_fixtures_subs_vaults_leaderboard() {
        assert_eq!(
            map_sub_accounts(&json!([{"subAccountUser": "0xAB"}])),
            vec!["0xab"]
        );
        assert!(map_sub_accounts(&Value::Null).is_empty());
        assert_eq!(
            map_vault_addresses(&json!([{"vaultAddress": "0xCD"}, {"address": "0xEF"}])),
            vec!["0xcd", "0xef"]
        );
        let lb = map_leaderboard(&json!({"leaderboardRows": [
            {"ethAddress": "0xAA", "accountValue": "100",
             "windowPerformances": [["day", {"vlm": "10"}], ["month", {"vlm": "300"}]]},
            {"accountValue": "5"}]}));
        assert_eq!(lb.len(), 1);
        assert_eq!(lb[0].address, "0xaa");
        assert_eq!(lb[0].day_volume, dec("10"));
        assert_eq!(lb[0].month_volume, dec("300"));
    }

    #[test]
    fn funding_history_fixture_and_weight() {
        let rows = map_funding_history(
            &json!([
            {"coin": "BTC", "fundingRate": "0.0000110249",
             "premium": "-0.0004118007", "time": 1797228000053i64},
            {"coin": "BTC", "fundingRate": "-0.0000134749",
             "premium": "-0.0006077995", "time": 1797231600041i64},
            {"coin": "BTC", "time": 1797235200000i64}]),
            "BTC",
        )
        .unwrap();
        assert_eq!(rows.len(), 2, "rate-less row dropped, never zeroed");
        assert_eq!(rows[0].funding_rate, dec("0.0000110249"));
        assert_eq!(rows[1].premium, dec("-0.0006077995"));
        assert_eq!(funding_history_weight(0, 8 * 86_400_000), 30);
        assert_eq!(funding_history_weight(0, 12 * 86_400_000), 35);
        assert!(map_funding_history(&Value::Null, "BTC").is_err());
    }
}
