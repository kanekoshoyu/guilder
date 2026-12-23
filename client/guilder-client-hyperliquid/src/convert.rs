//! Conversion glue: generated-client raw JSON (`serde_json::Value`)
//! -> guilder-abstraction types. This is the ONLY place venue wire
//! shapes are decoded; when the converter emits typed payloads, the
//! `decode` calls and raw structs here are the swap point and trait
//! impls do not change.
use guilder_abstraction::{
    AccountBalance, AssetContext, Deposit, Fill, FundingPayment, L2Level, L2Snapshot, Liquidation,
    OrderSide, OrderStatus, OrderUpdate, UserFill, Withdrawal,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::str::FromStr;

/// Decode a raw generated-client response into a venue wire type.
pub(crate) fn decode<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, String> {
    if value.is_null() {
        // Preserve old empty-body failure for non-Option targets;
        // Option<T> targets decode null as None via from_value below
        // only when T is Option -- serde handles that, so try first.
        if let Ok(v) = serde_json::from_value::<T>(Value::Null) {
            return Ok(v);
        }
        return Err("empty response body from Hyperliquid".to_string());
    }
    serde_json::from_value(value).map_err(|e| format!("deserialize error: {e}"))
}

// --- REST deserialization types ---

#[derive(Deserialize)]
pub(crate) struct MetaResponse {
    pub(crate) universe: Vec<AssetInfo>,
}

#[derive(Deserialize)]
pub(crate) struct AssetInfo {
    pub(crate) name: String,
    #[serde(rename = "szDecimals")]
    pub(crate) sz_decimals: i32,
    #[serde(rename = "isDelisted", default)]
    pub(crate) is_delisted: bool,
    #[serde(rename = "maxLeverage", default)]
    pub(crate) max_leverage: i32,
    #[serde(rename = "onlyIsolated", default)]
    pub(crate) only_isolated: bool,
}

/// One venue universe entry (extension for the single-source
/// indexer): everything order placement needs from `meta`,
/// including the asset index that was previously hidden inside
/// the client. Delisted entries are returned labelled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniverseEntry {
    pub name: String,
    pub asset_index: usize,
    pub sz_decimals: i32,
    pub max_leverage: i32,
    pub only_isolated: bool,
    pub is_delisted: bool,
}

pub(crate) type MetaAndAssetCtxsResponse = (MetaResponse, Vec<RestAssetCtx>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub(crate) struct RestAssetCtx {
    pub(crate) open_interest: String,
    pub(crate) funding: String,
    pub(crate) mark_px: String,
    pub(crate) day_ntl_vlm: String,
    pub(crate) mid_px: Option<String>,
    pub(crate) oracle_px: Option<String>,
    pub(crate) premium: Option<String>,
    pub(crate) prev_day_px: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub(crate) struct ClearinghouseStateResponse {
    pub(crate) margin_summary: MarginSummary,
    /// Hyperliquid's `withdrawable` already nets out margin used by open
    /// positions AND resting orders. It is the only venue field that reflects
    /// order margin; `totalMarginUsed` covers positions only.
    #[serde(default)]
    pub(crate) withdrawable: Option<String>,
    /// Maintenance margin requirement (venue `crossMaintenanceMarginUsed`).
    #[serde(default)]
    pub(crate) cross_maintenance_margin_used: Option<String>,
    pub(crate) asset_positions: Vec<AssetPosition>,
}

/// Kept for get_positions compatibility; margin_summary fields are unused since get_collateral was removed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub(crate) struct MarginSummary {
    pub(crate) account_value: String,
    #[serde(default)]
    pub(crate) total_ntl_pos: Option<String>,
    #[serde(default)]
    pub(crate) total_raw_usd: Option<String>,
    #[serde(default)]
    pub(crate) total_margin_used: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct AssetPosition {
    pub(crate) position: PositionDetail,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PositionDetail {
    pub(crate) coin: String,
    /// positive = long, negative = short
    pub(crate) szi: String,
    pub(crate) entry_px: Option<String>,
    /// Venue-authoritative unrealized PnL (HL reports it per position).
    #[serde(default)]
    pub(crate) unrealized_pnl: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestOpenOrder {
    pub(crate) coin: String,
    pub(crate) side: String,
    pub(crate) limit_px: String,
    pub(crate) sz: String,
    pub(crate) oid: i64,
    pub(crate) orig_sz: String,
    pub(crate) cloid: Option<String>,
}

// predictedFundings response: Vec<(coin, Vec<(venue, entry_or_null)>)>
// The API returns null for venues that don't list the coin.
pub(crate) type PredictedFundingsResponse = Vec<(String, Vec<(String, Option<PredictedFundingEntry>)>)>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PredictedFundingEntry {
    pub(crate) funding_rate: String,
    pub(crate) next_funding_time: i64,
}

// --- Helpers ---

/// spotClearinghouseState response. The maintenance map is ABSENT on
/// testnet (field only exists on mainnet) — default = empty map = zero
/// maintenance impact on every token (caught live 2026-09-26: every
/// testnet get_balance failed `missing field` and equity read as 0).
#[derive(Deserialize)]
pub(crate) struct SpotStateResponse {
    pub balances: Vec<SpotBalance>,
    #[serde(default, rename = "tokenToAvailableAfterMaintenance")]
    pub token_to_available_after_maintenance: Vec<(i32, String)>,
}

#[derive(Deserialize)]
pub(crate) struct SpotBalance {
    pub coin: String,
    pub total: String,
    pub hold: String,
    #[serde(default)]
    pub token: Option<i32>,
    #[serde(default)]
    #[serde(rename = "entryNtl")]
    #[allow(dead_code)]
    pub entry_ntl: Option<String>,
}

/// Map a parsed SPOT state (spotClearinghouseState) into account balances.
/// Pure — unit-tested against both the mainnet shape (maintenance map
/// present) and the testnet shape (absent).
pub(crate) fn map_spot_state(
    state: SpotStateResponse,
    perp_margin_used: Option<Decimal>,
) -> Result<Vec<guilder_abstraction::AccountBalance>, String> {
    // Build a safe lookup map from token ID → available after maintenance.
    // Not every token appears in the map — absence means zero maintenance impact.
    let safe_map: HashMap<i32, Decimal> = state
        .token_to_available_after_maintenance
        .into_iter()
        .filter_map(|(token_id, value)| parse_decimal(&value).map(|v| (token_id, v)))
        .collect();

    state
        .balances
        .into_iter()
        .map(|balance| {
            let equity =
                parse_decimal(&balance.total).ok_or_else(|| "invalid total balance".to_string())?;
            let hold =
                parse_decimal(&balance.hold).ok_or_else(|| "invalid hold balance".to_string())?;
            let free = equity - hold;

            let safe = balance
                .token
                .and_then(|token_id| safe_map.get(&token_id).copied());
            let usable = match safe {
                Some(s) => std::cmp::min(free, s),
                None => free,
            };
            let maintenance = safe.map(|s| equity - s);

            // margin_used is account-level (perp side); only populate on USDC.
            let margin_used = if balance.coin == "USDC" {
                perp_margin_used
            } else {
                None
            };

            Ok(guilder_abstraction::AccountBalance {
                token: balance.coin,
                equity,
                free,
                safe,
                usable,
                hold,
                margin_used,
                maintenance,
                settled_usd: None,
            })
        })
        .collect()
}

/// Map the PERP margin account (clearinghouseState) into the trading USDC
/// balance row. Under Hyperliquid's manual-account model spot and futures
/// are SEPARATE ledgers — futures trading sizes from THIS account:
/// equity = accountValue, free/usable = accountValue - totalMarginUsed.
pub(crate) fn map_perp_state(
    state: ClearinghouseStateResponse,
) -> Result<guilder_abstraction::AccountBalance, String> {
    let equity = parse_decimal(&state.margin_summary.account_value)
        .ok_or_else(|| "invalid accountValue".to_string())?;
    let margin_used = state
        .margin_summary
        .total_margin_used
        .as_deref()
        .and_then(parse_decimal)
        .unwrap_or(Decimal::ZERO);
    let free = state
        .withdrawable
        .as_deref()
        .and_then(parse_decimal)
        .unwrap_or_else(|| equity - margin_used);
    // `withdrawable` nets positions + resting-order margin; the remainder is
    // hold (typically order margin). Clamp at zero for rounding noise.
    let hold = (equity - free - margin_used).max(Decimal::ZERO);
    // settled cash = accountValue − Σ uPnL(assetPositions) — the accounting
    // basis. NOT marginSummary.totalRawUsd: that field is the LIQUIDATION
    // basis (accountValue − notional), not cash (albatross #114 live:
    // anchoring on it produced a −119 equity, delta tracking the notional).
    let venue_upnl: Decimal = state
        .asset_positions
        .iter()
        .filter_map(|ap| ap.position.unrealized_pnl.as_deref().and_then(parse_decimal))
        .sum();
    let settled_usd = Some(equity - venue_upnl);
    Ok(guilder_abstraction::AccountBalance {
        token: crate::PERP_LEDGER_TOKEN.to_string(),
        equity,
        free,
        safe: None,
        usable: free,
        hold,
        margin_used: Some(margin_used),
        maintenance: Some(
            state
                .cross_maintenance_margin_used
                .as_deref()
                .and_then(parse_decimal)
                .unwrap_or(Decimal::ZERO),
        ),
        settled_usd,
    })
}

pub(crate) fn parse_decimal(s: &str) -> Option<Decimal> {
    Decimal::from_str(s).ok()
}


// --- WS inbound conversion (raw generated WsClient events) ---
// ---------------------------------------------------------------------------
// Raw payload structs (deserialization only)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsBook {
    pub(crate) coin: String,
    pub(crate) levels: Vec<Vec<HyperliquidWsLevel>>,
    pub(crate) time: i64,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsLevel {
    pub(crate) px: String,
    pub(crate) sz: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HyperliquidWsAssetCtx {
    pub(crate) coin: String,
    pub(crate) ctx: HyperliquidWsPerpsCtx,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HyperliquidWsPerpsCtx {
    pub(crate) open_interest: String,
    pub(crate) funding: String,
    pub(crate) mark_px: String,
    pub(crate) day_ntl_vlm: String,
    pub(crate) mid_px: Option<String>,
    pub(crate) oracle_px: Option<String>,
    pub(crate) premium: Option<String>,
    pub(crate) prev_day_px: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsUserEvent {
    pub(crate) liquidation: Option<HyperliquidWsLiquidation>,
    pub(crate) fills: Option<Vec<HyperliquidWsUserFill>>,
    pub(crate) funding: Option<HyperliquidWsFunding>,
    pub(crate) spot_state: Option<HyperliquidWsSpotState>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsSpotState {
    pub(crate) balances: Option<Vec<HyperliquidWsSpotBalance>>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsSpotBalance {
    pub(crate) coin: String,
    pub(crate) total: String,
    pub(crate) hold: String,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsLiquidation {
    pub(crate) liquidated_user: String,
    pub(crate) liquidated_ntl_pos: String,
    pub(crate) liquidated_account_value: String,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsUserFill {
    pub(crate) coin: String,
    pub(crate) px: String,
    pub(crate) sz: String,
    pub(crate) side: String,
    pub(crate) time: i64,
    pub(crate) oid: i64,
    pub(crate) fee: String,
    #[serde(default)]
    pub(crate) cloid: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsFunding {
    pub(crate) time: i64,
    pub(crate) coin: String,
    pub(crate) usdc: String,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsTrade {
    pub(crate) coin: String,
    pub(crate) side: String,
    pub(crate) px: String,
    pub(crate) sz: String,
    pub(crate) time: i64,
    pub(crate) tid: i64,
    /// [buyer, seller] — the discovery/fill-state payload the
    /// abstraction `Fill` drops; carried by `TradePrint`.
    #[serde(default)]
    pub(crate) users: Vec<String>,
    #[serde(default)]
    pub(crate) hash: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsOrderUpdate {
    pub(crate) order: HyperliquidWsOrderInfo,
    pub(crate) status: String,
    #[serde(rename = "statusTimestamp")]
    pub(crate) status_timestamp: i64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HyperliquidWsOrderInfo {
    pub(crate) coin: String,
    pub(crate) side: String,
    pub(crate) limit_px: String,
    pub(crate) sz: String,
    pub(crate) oid: i64,
    pub(crate) orig_sz: String,
    #[serde(default)]
    pub(crate) cloid: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsLedgerUpdates {
    #[serde(default)]
    pub(crate) updates: Vec<HyperliquidWsLedgerEntry>,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsLedgerEntry {
    pub(crate) time: i64,
    pub(crate) delta: HyperliquidWsLedgerDelta,
}

#[derive(Deserialize, Clone, Debug)]
pub(crate) struct HyperliquidWsLedgerDelta {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) usdc: Option<String>,
}

// ---------------------------------------------------------------------------
// Raw envelope — the first deserialization step for any WS text message
// ---------------------------------------------------------------------------

#[derive(Deserialize, Debug)]
pub(crate) struct HyperliquidWsEnvelope {
    pub(crate) channel: String,
    #[serde(default)]
    pub(crate) data: Value,
}

#[derive(Deserialize, Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct HyperliquidWsSubscriptionResponse {
    #[serde(default)]
    pub(crate) method: Option<String>,
    #[serde(default)]
    pub(crate) subscription: Value,
    #[serde(default)]
    pub(crate) success: Option<bool>,
}

// ---------------------------------------------------------------------------
// InboundMessage enum
// ---------------------------------------------------------------------------

/// One variant per Hyperliquid WS channel.
#[derive(Clone, Debug)]
pub(crate) enum HyperliquidWsInboundMessage {
    Pong,
    L2Book(HyperliquidWsBook),
    ActiveAssetCtx(HyperliquidWsAssetCtx),
    Trades(Vec<HyperliquidWsTrade>),
    Candle(Value),
    User(HyperliquidWsUserEvent),
    OrderUpdates(Vec<HyperliquidWsOrderUpdate>),
    NonFundingLedger(HyperliquidWsLedgerUpdates),
    SubscriptionResponse(HyperliquidWsSubscriptionResponse),
    Unknown { channel: String, #[allow(dead_code)] data: Value },
}

impl TryFrom<HyperliquidWsEnvelope> for HyperliquidWsInboundMessage {
    type Error = serde_json::Error;

    fn try_from(env: HyperliquidWsEnvelope) -> Result<Self, Self::Error> {
        match env.channel.as_str() {
            "pong" => Ok(Self::Pong),
            "l2Book" => serde_json::from_value(env.data).map(Self::L2Book),
            "activeAssetCtx" => serde_json::from_value(env.data).map(Self::ActiveAssetCtx),
            "trades" => serde_json::from_value(env.data).map(Self::Trades),
            "candle" => Ok(Self::Candle(env.data)),
            "user" | "userEvents" => serde_json::from_value(env.data).map(Self::User),
            "orderUpdates" => serde_json::from_value(env.data).map(Self::OrderUpdates),
            "userNonFundingLedgerUpdates" => {
                serde_json::from_value(env.data).map(Self::NonFundingLedger)
            }
            "subscriptionResponse" => serde_json::from_value(env.data).map(Self::SubscriptionResponse),
            _ => Ok(Self::Unknown {
                channel: env.channel,
                data: env.data,
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Conversion methods — InboundMessage → guilder_abstraction types
// ---------------------------------------------------------------------------

impl HyperliquidWsInboundMessage {
    /// Extract a full L2 orderbook snapshot. Only the `L2Book` variant returns Some.
    pub fn as_l2_snapshot(&self) -> Option<L2Snapshot> {
        let HyperliquidWsInboundMessage::L2Book(book) = self else {
            return None;
        };
        let bids = book
            .levels
            .first()
            .into_iter()
            .flatten()
            .filter_map(|level| {
                Some(L2Level {
                    price: parse_decimal(&level.px)?,
                    volume: parse_decimal(&level.sz)?,
                })
            })
            .collect();
        let asks = book
            .levels
            .get(1)
            .into_iter()
            .flatten()
            .filter_map(|level| {
                Some(L2Level {
                    price: parse_decimal(&level.px)?,
                    volume: parse_decimal(&level.sz)?,
                })
            })
            .collect();
        Some(L2Snapshot {
            symbol: book.coin.clone(),
            bids,
            asks,
            sequence: book.time,
        })
    }

    /// Extract asset context. Only the `ActiveAssetCtx` variant returns Some.
    pub fn as_asset_context(&self) -> Option<AssetContext> {
        let HyperliquidWsInboundMessage::ActiveAssetCtx(update) = self else {
            return None;
        };
        let ctx = &update.ctx;
        let open_interest = parse_decimal(&ctx.open_interest)?;
        let funding_rate = parse_decimal(&ctx.funding)?;
        let mark_price = parse_decimal(&ctx.mark_px)?;
        let day_volume = parse_decimal(&ctx.day_ntl_vlm)?;
        Some(AssetContext {
            symbol: update.coin.clone(),
            open_interest,
            funding_rate,
            mark_price,
            day_volume,
            mid_price: ctx.mid_px.as_deref().and_then(parse_decimal),
            oracle_price: ctx.oracle_px.as_deref().and_then(parse_decimal),
            premium: ctx.premium.as_deref().and_then(parse_decimal),
            prev_day_price: ctx.prev_day_px.as_deref().and_then(parse_decimal),
            sz_decimals: 0,
        })
    }

    /// Extract trades as `Fill` events. Only the `Trades` variant returns Some.
    pub fn as_trades(&self) -> Option<Vec<Fill>> {
        let HyperliquidWsInboundMessage::Trades(trades) = self else {
            return None;
        };
        let result: Vec<_> = trades
            .iter()
            .filter_map(|t| {
                let side = if t.side == "B" {
                    OrderSide::Buy
                } else {
                    OrderSide::Sell
                };
                let price = parse_decimal(&t.px)?;
                let volume = parse_decimal(&t.sz)?;
                Some(Fill {
                    symbol: t.coin.clone(),
                    price,
                    volume,
                    side,
                    timestamp_ms: t.time,
                    trade_id: t.tid,
                })
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Extract trade prints with counterparties. Only the
    /// `Trades` variant returns Some. Prints without both users or
    /// with non-positive px/sz are dropped here (consumer counts
    /// extraction via stream volume; validity rule unchanged from
    /// the indexer's former hand-rolled extraction).
    pub fn as_trade_prints(&self) -> Option<Vec<crate::extensions::TradePrint>> {
        let HyperliquidWsInboundMessage::Trades(trades) = self else {
            return None;
        };
        let result: Vec<_> = trades
            .iter()
            .filter_map(|t| {
                if t.users.len() < 2 {
                    return None;
                }
                let price = parse_decimal(&t.px)?;
                let volume = parse_decimal(&t.sz)?;
                if price <= rust_decimal::Decimal::ZERO
                    || volume <= rust_decimal::Decimal::ZERO
                {
                    return None;
                }
                Some(crate::extensions::TradePrint {
                    symbol: t.coin.clone(),
                    side: if t.side == "B" {
                        OrderSide::Buy
                    } else {
                        OrderSide::Sell
                    },
                    price,
                    volume,
                    timestamp_ms: t.time,
                    trade_id: t.tid,
                    buyer: t.users[0].to_lowercase(),
                    seller: t.users[1].to_lowercase(),
                    hash: t.hash.clone(),
                })
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Extract one candle update. Only the `Candle` variant
    /// returns Some.
    pub fn as_candle(&self) -> Option<crate::extensions::Candle> {
        let HyperliquidWsInboundMessage::Candle(data) = self else {
            return None;
        };
        crate::extensions::map_candle(data, "", "")
    }

    /// Extract liquidation from a `User` event.
    pub fn as_liquidation(&self) -> Option<Liquidation> {
        let HyperliquidWsInboundMessage::User(event) = self else {
            return None;
        };
        let liq = event.liquidation.as_ref()?;
        let notional_position = parse_decimal(&liq.liquidated_ntl_pos)?;
        let account_value = parse_decimal(&liq.liquidated_account_value)?;
        Some(Liquidation {
            symbol: String::new(),
            side: OrderSide::Sell,
            liquidated_user: liq.liquidated_user.clone(),
            notional_position,
            account_value,
        })
    }

    /// Extract user fills from a `User` event.
    pub fn as_user_fills(&self) -> Option<Vec<UserFill>> {
        let HyperliquidWsInboundMessage::User(event) = self else {
            return None;
        };
        let fills = event.fills.as_ref()?;
        let result: Vec<_> = fills
            .iter()
            .filter_map(|f| {
                let side = if f.side == "B" {
                    OrderSide::Buy
                } else {
                    OrderSide::Sell
                };
                let price = parse_decimal(&f.px)?;
                let quantity = parse_decimal(&f.sz)?;
                let fee_usd = parse_decimal(&f.fee)?;
                Some(UserFill {
                    order_id: f.oid,
                    symbol: f.coin.clone(),
                    side,
                    price,
                    quantity,
                    fee_usd,
                    timestamp_ms: f.time,
                    cloid: f.cloid.clone(),
                })
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Extract funding payment from a `User` event.
    pub fn as_funding_payment(&self) -> Option<FundingPayment> {
        let HyperliquidWsInboundMessage::User(event) = self else {
            return None;
        };
        let funding = event.funding.as_ref()?;
        let amount_usd = parse_decimal(&funding.usdc)?;
        Some(FundingPayment {
            symbol: funding.coin.clone(),
            amount_usd,
            timestamp_ms: funding.time,
        })
    }

    /// Extract spot balances from a `User` event's spot state.
    pub fn as_spot_balance(&self) -> Option<Vec<AccountBalance>> {
        let HyperliquidWsInboundMessage::User(event) = self else {
            return None;
        };
        let spot_state = event.spot_state.as_ref()?;
        let balances = spot_state.balances.as_ref()?;
        let result: Vec<_> = balances
            .iter()
            .filter_map(|b| {
                let equity = parse_decimal(&b.total)?;
                let hold = parse_decimal(&b.hold)?;
                let free = equity - hold;
                Some(AccountBalance {
                    token: b.coin.clone(),
                    equity,
                    free,
                    safe: None,
                    usable: free,
                    hold,
                    margin_used: None,
                    maintenance: None,
                    settled_usd: None,
                })
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Extract order updates. Only the `OrderUpdates` variant returns Some.
    pub fn as_order_updates(&self) -> Option<Vec<OrderUpdate>> {
        let HyperliquidWsInboundMessage::OrderUpdates(updates) = self else {
            return None;
        };
        let result: Vec<_> = updates
            .iter()
            .map(|u| {
                let status = match u.status.as_str() {
                    "open" => OrderStatus::Placed,
                    "filled" => OrderStatus::Filled,
                    "canceled" | "cancelled" => OrderStatus::Cancelled,
                    _ => OrderStatus::PartiallyFilled,
                };
                let side = if u.order.side == "B" {
                    OrderSide::Buy
                } else {
                    OrderSide::Sell
                };
                OrderUpdate {
                    order_id: u.order.oid,
                    symbol: u.order.coin.clone(),
                    status,
                    side: Some(side),
                    price: parse_decimal(&u.order.limit_px),
                    quantity: parse_decimal(&u.order.orig_sz),
                    remaining_quantity: parse_decimal(&u.order.sz),
                    timestamp_ms: u.status_timestamp,
                    cloid: u.order.cloid.clone(),
                }
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Extract deposits from ledger updates.
    pub fn as_deposits(&self) -> Option<Vec<Deposit>> {
        let HyperliquidWsInboundMessage::NonFundingLedger(ledger) = self else {
            return None;
        };
        let result: Vec<_> = ledger
            .updates
            .iter()
            .filter_map(|e| {
                if e.delta.kind != "deposit" {
                    return None;
                }
                let amount_usd = e.delta.usdc.as_deref().and_then(parse_decimal)?;
                Some(Deposit {
                    asset: "USDC".to_string(),
                    amount_usd,
                    timestamp_ms: e.time,
                })
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Extract withdrawals from ledger updates.
    pub fn as_withdrawals(&self) -> Option<Vec<Withdrawal>> {
        let HyperliquidWsInboundMessage::NonFundingLedger(ledger) = self else {
            return None;
        };
        let result: Vec<_> = ledger
            .updates
            .iter()
            .filter_map(|e| {
                if e.delta.kind != "withdraw" {
                    return None;
                }
                let amount_usd = e.delta.usdc.as_deref().and_then(parse_decimal)?;
                Some(Withdrawal {
                    asset: "USDC".to_string(),
                    amount_usd,
                    timestamp_ms: e.time,
                })
            })
            .collect();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }

    /// Return the channel name for SubKey routing.
    #[allow(dead_code)]
    pub fn channel_name(&self) -> &str {
        match self {
            HyperliquidWsInboundMessage::Pong => "pong",
            HyperliquidWsInboundMessage::L2Book(_) => "l2Book",
            HyperliquidWsInboundMessage::ActiveAssetCtx(_) => "activeAssetCtx",
            HyperliquidWsInboundMessage::Trades(_) => "trades",
            HyperliquidWsInboundMessage::Candle(_) => "candle",
            HyperliquidWsInboundMessage::User(_) => "user",
            HyperliquidWsInboundMessage::OrderUpdates(_) => "orderUpdates",
            HyperliquidWsInboundMessage::NonFundingLedger(_) => "userNonFundingLedgerUpdates",
            HyperliquidWsInboundMessage::SubscriptionResponse(_) => "subscriptionResponse",
            HyperliquidWsInboundMessage::Unknown { channel, .. } => channel,
        }
    }

    /// Return the routing key (coin or user address) for SubKey lookup.
    #[allow(dead_code)]
    pub fn routing_key(&self) -> Option<String> {
        match self {
            HyperliquidWsInboundMessage::L2Book(book) => Some(book.coin.clone()),
            HyperliquidWsInboundMessage::ActiveAssetCtx(ctx) => Some(ctx.coin.clone()),
            HyperliquidWsInboundMessage::Trades(trades) => trades.first().map(|t| t.coin.clone()),
            HyperliquidWsInboundMessage::Candle(data) => {
                data.get("s").and_then(|s| s.as_str()).map(str::to_string)
            }
            _ => None,
        }
    }
}

/// Parse one raw generated-WS event (`Value`) into the typed inbound
/// message. Non-envelope frames become `Unknown`, never a crash.
pub(crate) fn inbound_from_value(value: Value) -> Result<HyperliquidWsInboundMessage, String> {
    let env: HyperliquidWsEnvelope =
        serde_json::from_value(value).map_err(|e| format!("invalid envelope: {e}"))?;
    HyperliquidWsInboundMessage::try_from(env).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trade_print_fixture_users_and_hash() {
        let env: HyperliquidWsEnvelope = serde_json::from_value(serde_json::json!({
            "channel": "trades",
            "data": [
                {"coin": "BTC", "side": "B", "px": "100000.5", "sz": "0.25",
                 "time": 1700000000123i64, "tid": 42,
                 "users": ["0xAAA", "0xBBB"], "hash": "0xdead"},
                {"coin": "BTC", "side": "A", "px": "1", "sz": "1",
                 "time": 1700000000124i64, "tid": 43, "users": ["0xonly"]}
            ]
        }))
        .unwrap();
        let msg = HyperliquidWsInboundMessage::try_from(env).unwrap();
        let prints = msg.as_trade_prints().unwrap();
        assert_eq!(prints.len(), 1, "print without both users dropped");
        assert_eq!(prints[0].buyer, "0xaaa");
        assert_eq!(prints[0].seller, "0xbbb");
        assert_eq!(prints[0].hash.as_deref(), Some("0xdead"));
        assert_eq!(prints[0].trade_id, 42);
        // Abstraction Fill path unchanged.
        assert_eq!(msg.as_trades().unwrap().len(), 2);
    }

    #[test]
    fn candle_fixture_ws_channel() {
        let env: HyperliquidWsEnvelope = serde_json::from_value(serde_json::json!({
            "channel": "candle",
            "data": {"t": 3600000i64, "T": 3659999i64, "s": "ETH", "i": "1m",
                     "o": "3000", "c": "3010.5", "h": "3020", "l": "2990",
                     "v": "12.5", "n": 99}
        }))
        .unwrap();
        let msg = HyperliquidWsInboundMessage::try_from(env).unwrap();
        let candle = msg.as_candle().unwrap();
        assert_eq!(candle.symbol, "ETH");
        assert_eq!(candle.interval, "1m");
        assert_eq!(candle.close.to_string(), "3010.5");
        assert_eq!(candle.trades, 99);
    }
}

