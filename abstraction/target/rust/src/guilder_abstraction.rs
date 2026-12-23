// GENERATED from abstraction/trading.yaml by abstraction/codegen.
// Do not edit: trading.yaml is the only source.

use async_trait::async_trait;
use std::collections::HashMap;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::pin::Pin;
use futures_core::Stream;

pub type BoxStream<T> = Pin<Box<dyn Stream<Item = T> + Send + 'static>>;

pub const TRADING_YAML_VERSION: &str = "0.2.0";
pub const TRADING_YAML_SHA256: &str = "d6e216466faa4143898b0d8d03621f072a0f759612aa4fa3482286f7e7cd52eb";

/// sentinel AccountBalance token encoding the futures (perp) ledger row; abstraction-owned, consumers never compare directly
pub const PERP_LEDGER_TOKEN: &str = "__PERP__";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Status {
	/// task succeeded
	Success,
	/// task currently in progress
	InProgress,
	/// task completed
	Completed,
	/// task failed
	Failed,
}

/// orderbook side
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Side {
	/// bid side
	Bid,
	/// ask side
	Ask,
}

/// direction of an order
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OrderSide {
	/// buy order
	Buy,
	/// sell order
	Sell,
}

/// lifecycle state of an order
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OrderStatus {
	/// order accepted by exchange
	Placed,
	/// order partially filled
	PartiallyFilled,
	/// order fully filled
	Filled,
	/// order cancelled
	Cancelled,
	/// order rejected by venue
	Rejected,
	/// order expired
	Expired,
}

/// type of market
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MarketType {
	/// spot market
	Spot,
	/// dated futures
	Future,
	/// perpetual futures
	Perpetual,
}

/// order execution type
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OrderType {
	/// execute immediately at market price
	Market,
	/// execute at specified price or better
	Limit,
	/// trigger order that fires as market/limit when price reaches take-profit level
	TakeProfit,
	/// trigger order that fires as market/limit when price reaches stop-loss level
	StopLoss,
}

/// how long an order remains active
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TimeInForce {
	/// good till cancel
	Gtc,
	/// immediate or cancel
	Ioc,
	/// fill or kill
	Fok,
	/// add liquidity only (post-only, never taker)
	Alo,
}

/// which currency the volume is expressed in
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum VolumeDenomination {
	/// base currency
	Base,
	/// quote currency
	Quote,
}

/// broad class of asset
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AssetClass {
	/// cryptocurrency
	Crypto,
	/// stablecoin
	Stablecoin,
	/// fiat currency
	Fiat,
}

/// typed stream error kind (ABS-2)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamErrorKind {
	Reconnecting,
	Gap,
	AuthDead,
	Stale,
	Terminal,
	Unsupported,
}

/// coalescible may drop-oldest counted, lossless never silent (ABS-2)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackpressurePolicy {
	Coalescible,
	Lossless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResyncReason {
	Gap,
	Reconnect,
	Stale,
	SnapshotFirst,
}

/// venue environment; the mode IS the environment (one-network rule)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
	Mainnet,
	Testnet,
}

/// which ledger a balance row belongs to; tradable margin is Perp only
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerKind {
	Spot,
	Perp,
}

/// typed venue error taxonomy; classification of venue strings lives in the venue adapter
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeError {
	RateLimited {
		retry_after_ms: Option<u64>,
		message: String,
	},
	Reconnecting {
		message: String,
	},
	Rejected {
		message: String,
	},
	UnknownOrder {
		message: String,
	},
	Auth {
		message: String,
	},
	Transport {
		message: String,
	},
	Other {
		message: String,
	},
}

/// side of a sampled liquidation position
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PositionSide {
	Long,
	Short,
}

/// direction price must move to reach the liquidation price
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Flow {
	Up,
	Down,
}

/// one lifecycle event for one symbol on one venue
#[derive(Debug, Clone)]
pub struct ListingEvent {
	pub ticker: String,
	pub exchange: String,
	pub event: String,
	pub event_time: String,
}

/// current tradeable status of one symbol
#[derive(Debug, Clone)]
pub struct SymbolStatus {
	pub ticker: String,
	pub exchange: String,
	pub is_delisted: bool,
}

/// single L2 orderbook price level update
#[derive(Debug, Clone)]
pub struct L2Update {
	pub symbol: String,
	pub price: Decimal,
	pub volume: Decimal,
	pub side: Side,
	pub sequence: i64,
}

/// single price level within an L2 snapshot
#[derive(Debug, Clone)]
pub struct L2Level {
	pub price: Decimal,
	pub volume: Decimal,
}

/// full L2 orderbook snapshot
#[derive(Debug, Clone)]
pub struct L2Snapshot {
	pub symbol: String,
	pub bids: Vec<L2Level>,
	pub asks: Vec<L2Level>,
	pub sequence: i64,
}

/// forced liquidation event
#[derive(Debug, Clone)]
pub struct Liquidation {
	pub symbol: String,
	pub side: OrderSide,
	pub liquidated_user: String,
	pub notional_position: Decimal,
	pub account_value: Decimal,
}

/// snapshot of market metrics
#[derive(Debug, Clone)]
pub struct AssetContext {
	pub symbol: String,
	pub open_interest: Decimal,
	pub funding_rate: Decimal,
	pub mark_price: Decimal,
	pub day_volume: Decimal,
	pub mid_price: Option<Decimal>,
	pub oracle_price: Option<Decimal>,
	pub premium: Option<Decimal>,
	pub prev_day_price: Option<Decimal>,
	pub sz_decimals: i32,
}

/// predicted funding rate for a symbol at a venue
#[derive(Debug, Clone)]
pub struct PredictedFunding {
	pub symbol: String,
	pub venue: String,
	pub funding_rate: Decimal,
	pub next_funding_time_ms: i64,
}

/// market trade event
#[derive(Debug, Clone)]
pub struct Fill {
	pub symbol: String,
	pub price: Decimal,
	pub volume: Decimal,
	pub side: OrderSide,
	pub timestamp_ms: i64,
	pub trade_id: i64,
}

/// open trading position
#[derive(Debug, Clone)]
pub struct Position {
	pub symbol: String,
	pub side: OrderSide,
	pub size: Decimal,
	pub entry_price: Decimal,
}

/// resting order
#[derive(Debug, Clone)]
pub struct OpenOrder {
	pub order_id: i64,
	pub symbol: String,
	pub side: OrderSide,
	pub price: Decimal,
	pub quantity: Decimal,
	pub filled_quantity: Decimal,
	pub order_type: Option<OrderType>,
	pub trigger_price: Option<Decimal>,
	pub reduce_only: bool,
}

/// order placement response
#[derive(Debug, Clone)]
pub struct OrderPlacement {
	pub order_id: i64,
	pub symbol: String,
	pub side: OrderSide,
	pub price: Decimal,
	pub quantity: Decimal,
	pub timestamp_ms: i64,
	pub cloid: Option<String>,
	pub order_type: OrderType,
	pub trigger_price: Option<Decimal>,
	pub reduce_only: bool,
}

/// execution of the user's own order
#[derive(Debug, Clone)]
pub struct UserFill {
	pub order_id: i64,
	pub symbol: String,
	pub side: OrderSide,
	pub price: Decimal,
	pub quantity: Decimal,
	pub fee_usd: Decimal,
	pub timestamp_ms: i64,
	pub cloid: Option<String>,
}

/// order lifecycle update
#[derive(Debug, Clone)]
pub struct OrderUpdate {
	pub order_id: i64,
	pub symbol: String,
	pub status: OrderStatus,
	pub side: Option<OrderSide>,
	pub price: Option<Decimal>,
	pub quantity: Option<Decimal>,
	pub remaining_quantity: Option<Decimal>,
	pub timestamp_ms: i64,
	pub cloid: Option<String>,
}

/// funding payment applied to a position
#[derive(Debug, Clone)]
pub struct FundingPayment {
	pub symbol: String,
	pub amount_usd: Decimal,
	pub timestamp_ms: i64,
}

/// deposit event
#[derive(Debug, Clone)]
pub struct Deposit {
	pub asset: String,
	pub amount_usd: Decimal,
	pub timestamp_ms: i64,
}

/// withdrawal event
#[derive(Debug, Clone)]
pub struct Withdrawal {
	pub asset: String,
	pub amount_usd: Decimal,
	pub timestamp_ms: i64,
}

/// per-asset balance from spotClearinghouseState with margin health
#[derive(Debug, Clone)]
pub struct AccountBalance {
	pub token: String,
	pub equity: Decimal,
	pub free: Decimal,
	pub safe: Option<Decimal>,
	pub usable: Decimal,
	pub hold: Decimal,
	pub margin_used: Option<Decimal>,
	pub maintenance: Option<Decimal>,
	pub settled_usd: Option<Decimal>,
}

/// user's address-level API rate limit budget from Hyperliquid's userRateLimit endpoint
#[derive(Debug, Clone)]
pub struct UserRateLimit {
	pub cumulative_volume: Decimal,
	pub requests_used: i64,
	pub requests_cap: i64,
	pub requests_surplus: i64,
}

/// one typed ledger row (venue-neutral form of AccountBalance)
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerBalance {
	pub kind: LedgerKind,
	pub asset: String,
	pub equity: Decimal,
	pub free: Decimal,
	pub safe: Option<Decimal>,
	pub usable: Decimal,
	pub hold: Decimal,
	pub margin_used: Option<Decimal>,
	pub maintenance: Option<Decimal>,
	pub settled_usd: Option<Decimal>,
}

/// typed account snapshot with as-of timestamp and monotonic generation
#[derive(Debug, Clone)]
pub struct AccountSnapshot {
	pub ledgers: Vec<LedgerBalance>,
	pub positions: Vec<Position>,
	pub open_orders: Vec<OpenOrder>,
	pub as_of_ms: i64,
	pub generation: u64,
}

/// REST/address budget water level; sampling does not consume budget
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetSnapshot {
	pub rest_remaining: u32,
	pub rest_max: u32,
	pub window_entries: usize,
	pub address_remaining: Option<u64>,
}

/// agent/API-wallet approval verification result
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentApproval {
	pub account_id: String,
	pub agent_id: String,
	pub valid_until_ms: Option<u64>,
	pub listed_agents: usize,
}

/// client order id: 0x + 32 hex chars (128-bit), opaque to trader code
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClientOrderId(String);

/// instrument precision rules as data; venue contract differences override Exchange::instrument_rules
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstrumentRules {
	pub sz_decimals: u8,
}

/// one shared exchange handle; cloning shares the same venue client (one nonce tracker, one budget)
#[derive(Clone)]
pub struct ExchangeHandle(Arc<dyn Exchange>);

/// one sampled position, venue-neutral; notional absolute quote value, liq_price None retained as null notional
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiqPosition {
	pub account_id: String,
	pub symbol: String,
	pub side: PositionSide,
	pub notional: Decimal,
	pub liq_price: Option<Decimal>,
}

/// mark price plus total open-interest notional (coverage base)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkInfo {
	pub mark: Decimal,
	pub oi_notional: Decimal,
}

/// liquidation map data product like the order book; buckets keyed by non-negative index per Flow, compute in guilder-core
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiquidationMap {
	pub symbol: String,
	pub mark: Decimal,
	pub oi_notional: Decimal,
	pub sampled_long: Decimal,
	pub sampled_short: Decimal,
	pub null_long: Decimal,
	pub null_short: Decimal,
	pub n_positions: usize,
	pub bucket_bp: i64,
	pub buckets_up: BTreeMap<i64, Decimal>,
	pub buckets_down: BTreeMap<i64, Decimal>,
	pub top1_share: Decimal,
	pub top10_share: Decimal,
}

/// ECDSA recoverable signature (secp256k1) returned by external signers
#[derive(Debug, Clone)]
pub struct EcdsaSignature {
	pub r: [u8; 32],
	pub s: [u8; 32],
	pub v: u8,
}

/// ABS type StreamError
#[derive(Debug, Clone)]
pub struct StreamError {
	pub kind: StreamErrorKind,
	pub message: String,
	pub retry_after_ms: Option<i64>,
}

/// ABS type SubscriptionAck
#[derive(Debug, Clone)]
pub struct SubscriptionAck {
	pub subscription_id: String,
	pub stream: String,
	pub generation: i64,
	pub stale_after_ms: i64,
}

/// ABS type StreamHeartbeat
#[derive(Debug, Clone)]
pub struct StreamHeartbeat {
	pub stream: String,
	pub exchange_ts_ms: i64,
	pub receive_ts_ms: i64,
	pub sequence: i64,
}

/// ABS type Candle
#[derive(Debug, Clone)]
pub struct Candle {
	pub symbol: String,
	pub interval_ms: i64,
	pub open_ts_ms: i64,
	pub close_ts_ms: i64,
	pub exchange_ts_ms: i64,
	pub receive_ts_ms: i64,
	pub open: Decimal,
	pub high: Decimal,
	pub low: Decimal,
	pub close: Decimal,
	pub volume: Decimal,
	pub closed: bool,
	pub sequence: i64,
}

/// ABS type MissingRange
#[derive(Debug, Clone)]
pub struct MissingRange {
	pub from_ts_ms: i64,
	pub to_ts_ms: i64,
}

/// ABS type WarmupValidity
#[derive(Debug, Clone)]
pub struct WarmupValidity {
	pub complete: bool,
	pub percent: Decimal,
	pub missing_count: i64,
	pub missing_ranges: Vec<MissingRange>,
	pub request_id: String,
}

/// ABS type Provenance
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
	pub spec_version: String,
	pub spec_sha256: String,
	pub converter_version: String,
	pub trading_yaml_version: String,
	pub trading_yaml_sha256: String,
}

/// test server network connection
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait TestServer {
	/// test ping
	async fn ping(&self) -> Result<bool, String>;
	/// get server local time
	async fn get_server_time(&self) -> Result<i64, String>;
}

/// get market data such as symbol, price and volume
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait GetMarketData {
	/// get symbol, such as BTCUSD
	async fn get_symbol(&self) -> Result<Vec<String>, String>;
	/// get mid-price of a symbol (e.g. BTCUSD -> 67000.0)
	async fn get_price(&self, symbol: String) -> Result<Decimal, String>;
	/// get current open interest for a symbol
	async fn get_open_interest(&self, symbol: String) -> Result<Decimal, String>;
	/// get snapshot of market metrics (OI, funding rate, mark price, 24h volume)
	async fn get_asset_context(&self, symbol: String) -> Result<AssetContext, String>;
	/// get all asset context snapshots in one call (prefer over repeated get_asset_context)
	async fn get_all_asset_contexts(&self) -> Result<Vec<AssetContext>, String>;
	/// get the number of decimal places for order size for a symbol (static metadata)
	async fn get_sz_decimals(&self, symbol: String) -> Result<i32, String>;
	/// get sz_decimals for all symbols in one call (prefer over repeated get_sz_decimals)
	async fn get_all_sz_decimals(&self) -> Result<HashMap<String, i32>, String>;
	/// get predicted funding rates for all symbols across all venues
	async fn get_predicted_fundings(&self) -> Result<Vec<PredictedFunding>, String>;
	/// get full L2 orderbook snapshot for a symbol (for initialization)
	async fn get_l2_orderbook(&self, symbol: String) -> Result<L2Snapshot, String>;
}

/// place, change, cancel order
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait ManageOrder {
	/// place order with optional client order ID for end-to-end tracking
	async fn place_order(&self, symbol: String, side: OrderSide, price: Decimal, volume: Decimal, order_type: OrderType, time_in_force: TimeInForce, trigger_price: Option<Decimal>, reduce_only: bool, cloid: Option<String>) -> Result<OrderPlacement, String>;
	/// change order
	async fn change_order_by_cloid(&self, cloid: i64, price: Decimal, volume: Decimal) -> Result<i64, String>;
	/// cancel order by cloid
	async fn cancel_order_by_cloid(&self, cloid: String) -> Result<(), String>;
	/// cancel all order regardless of cloid/symbol
	async fn cancel_all_order(&self) -> Result<bool, String>;
}

/// subscribe to streaming market data
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait SubscribeMarketData {
	/// subscribe to L2 orderbook updates for a symbol
	fn subscribe_l2_update(&self, symbol: String) -> BoxStream<Result<L2Update, String>>;
	/// subscribe to full L2 orderbook snapshots for a symbol
	fn subscribe_l2_snapshot(&self, symbol: String) -> BoxStream<Result<L2Snapshot, String>>;
	/// subscribe to market fill events for a symbol
	fn subscribe_fill(&self, symbol: String) -> BoxStream<Result<Fill, String>>;
	/// subscribe to asset context updates (OI, funding rate, mark price, 24h volume)
	fn subscribe_asset_context(&self, symbol: String) -> BoxStream<Result<AssetContext, String>>;
	/// subscribe to liquidation events for a user address
	fn subscribe_liquidation(&self, user: String) -> BoxStream<Result<Liquidation, String>>;
	/// unsubscribe from all market data streams (graceful shutdown)
	async fn unsubscribe_all(&self) -> ();
}

/// query authenticated account snapshot
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait GetAccountSnapshot {
	/// get current open positions
	async fn get_positions(&self) -> Result<Vec<Position>, String>;
	/// get currently resting orders
	async fn get_open_orders(&self) -> Result<Vec<OpenOrder>, String>;
	/// get all per-asset account balances with margin health
	async fn get_balance(&self) -> Result<Vec<AccountBalance>, String>;
	/// get user's address-level API rate limit budget (remaining requests, cumulative volume, cap)
	async fn get_user_rate_limit(&self) -> Result<UserRateLimit, String>;
}

/// subscribe to authenticated user account events
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait SubscribeUserEvents {
	/// stream executions of the user's own orders
	fn subscribe_user_fills(&self) -> BoxStream<Result<UserFill, String>>;
	/// stream order lifecycle updates
	fn subscribe_order_updates(&self) -> BoxStream<Result<OrderUpdate, String>>;
	/// stream funding payments applied to positions
	fn subscribe_funding_payments(&self) -> BoxStream<Result<FundingPayment, String>>;
	/// stream account deposit events
	fn subscribe_deposits(&self) -> BoxStream<Result<Deposit, String>>;
	/// stream account withdrawal events
	fn subscribe_withdrawals(&self) -> BoxStream<Result<Withdrawal, String>>;
	/// subscribe to spot wallet balance updates for the registered user address (requires authentication)
	fn subscribe_spot_balance(&self) -> BoxStream<Result<Vec<AccountBalance>, String>>;
	/// subscribe to spot wallet balance updates for a specific address
	fn subscribe_spot_balance_with_address(&self, address: String) -> BoxStream<Result<Vec<AccountBalance>, String>>;
	/// unsubscribe from all user event streams
	async fn unsubscribe_user_events(&self) -> ();
}

/// operational helpers for market data subscriptions (unsubscribe)
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait SubscribeMarketDataOps {
	/// unsubscribe from market data streams for a symbol
	async fn unsubscribe_market_data(&self, symbol: String) -> ();
}

/// authoritative token lifecycle events (list/delist) straight from the exchange
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait ListingEventSource {
	/// full listing/delist event stream; exchange is the single source of truth
	async fn get_listing_events(&self) -> Result<Vec<ListingEvent>, String>;
	/// tickers tradeable right now (with delist flag where the venue exposes it)
	async fn get_current_universe(&self) -> Result<Vec<SymbolStatus>, String>;
}

/// candle stream, ack first then snapshot-first stream (ABS-3)
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait SubscribeCandles {
	/// subscribe ack, ready when Ok
	async fn subscribe_candles(&self, symbol: String, interval_ms: i64) -> Result<SubscriptionAck, StreamError>;
	/// closed/open candle stream, typed errors
	fn subscribe_candle_stream(&self, symbol: String, interval_ms: i64) -> BoxStream<Result<Candle, StreamError>>;
}

/// validity completeness, timestamp presence only (ABS-4)
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait WarmupSource {
	async fn validity(&self, request_id: String, data_type: String, coins: Vec<String>, from_ts_ms: i64, to_ts_ms: i64) -> Result<WarmupValidity, StreamError>;
}

/// typed account/order contract every venue implements; market data is NOT part (indexer single-source)
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait Exchange: ManageOrder + GetAccountSnapshot + SubscribeUserEvents + TestServer + Send + Sync {
	/// venue id as data
	fn venue_id(&self) -> &'static str;
	fn environment(&self) -> Environment;
	fn account_id(&self) -> Option<&str>;
	async fn account_snapshot(&self) -> Result<AccountSnapshot, ExchangeError>;
	async fn budget_snapshot(&self) -> BudgetSnapshot;
	/// fail-closed agent approval verification
	async fn verify_agent_approval(&self, agent_id: &str) -> Result<AgentApproval, ExchangeError>;
	fn new_client_order_id(&self) -> ClientOrderId { ClientOrderId::new() }
	fn instrument_rules(&self, sz_decimals: u8) -> InstrumentRules { InstrumentRules::new(sz_decimals) }
}

/// combined market-data venue (ABS-6)
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait MarketDataVenue: GetMarketData + SubscribeMarketData + SubscribeCandles + ListingEventSource + Send + Sync {
	fn venue_id(&self) -> &'static str;
}

/// source serving the current liquidation map per symbol; None = no map built yet
#[allow(clippy::too_many_arguments)]
pub trait LiquidationMapSource {
	fn liquidation_map(&self, symbol: &str) -> Option<&LiquidationMap>;
}

/// source of sampled positions feeding liquidation-map builds
#[allow(clippy::too_many_arguments)]
pub trait LiquidationPositionSource {
	fn liquidation_positions(&self, symbol: &str) -> &[LiqPosition];
}

/// external signer trait for hardware-backed or custom signing backends
#[async_trait]
#[allow(async_fn_in_trait)]
#[allow(clippy::too_many_arguments)]
pub trait ExternalSigner: Send + Sync {
	/// sign a 32-byte pre-computed hash
	async fn sign_prehash(&self, digest: &[u8; 32]) -> Result<EcdsaSignature, String>;
	fn signer_address(&self) -> String;
}

impl Environment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Testnet => "testnet",
        }
    }
}

impl LedgerBalance {
    /// Classify one raw abstraction balance row. This is the ONLY
    /// place the ledger sentinel is interpreted.
    pub fn from_balance(row: &AccountBalance) -> Self {
        let kind = if row.token == PERP_LEDGER_TOKEN {
            LedgerKind::Perp
        } else {
            LedgerKind::Spot
        };
        Self {
            kind,
            asset: row.token.clone(),
            equity: row.equity,
            free: row.free,
            safe: row.safe,
            usable: row.usable,
            hold: row.hold,
            margin_used: row.margin_used,
            maintenance: row.maintenance,
            settled_usd: row.settled_usd,
        }
    }

    pub fn is_perp(&self) -> bool {
        self.kind == LedgerKind::Perp
    }

    /// Inverse of [`Self::from_balance`]: render back to a raw
    /// abstraction row (fixtures / synthetic paper rows construct
    /// typed ledgers, never the ledger sentinel string).
    pub fn to_balance_row(&self) -> AccountBalance {
        AccountBalance {
            token: if self.is_perp() {
                PERP_LEDGER_TOKEN.to_string()
            } else {
                self.asset.clone()
            },
            equity: self.equity,
            free: self.free,
            safe: self.safe,
            usable: self.usable,
            hold: self.hold,
            margin_used: self.margin_used,
            maintenance: self.maintenance,
            settled_usd: self.settled_usd,
        }
    }
}

/// True when a raw balance row is the futures-ledger row. Trader code
/// that still consumes `AccountBalance` rows uses this instead of
/// comparing against the ledger sentinel string.
pub fn is_perp_ledger_row(row: &AccountBalance) -> bool {
    LedgerBalance::from_balance(row).is_perp()
}

impl AccountSnapshot {
    /// Trading anchor: futures ledger if present, else spot USDC
    /// (paper/unauthed lanes have no futures row).
    pub fn trading_anchor(&self) -> Option<&LedgerBalance> {
        self.ledgers
            .iter()
            .find(|l| l.is_perp())
            .or_else(|| self.ledgers.iter().find(|l| l.asset == "USDC"))
    }
}

impl ExchangeError {
    pub fn is_reconnect(&self) -> bool {
        matches!(self, Self::Reconnecting { .. })
    }

    pub fn is_rate_limited(&self) -> bool {
        matches!(self, Self::RateLimited { .. })
    }

    pub fn message(&self) -> &str {
        match self {
            Self::RateLimited { message, .. }
            | Self::Reconnecting { message }
            | Self::Rejected { message }
            | Self::UnknownOrder { message }
            | Self::Auth { message }
            | Self::Transport { message }
            | Self::Other { message } => message,
        }
    }
}

impl fmt::Display for ExchangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for ExchangeError {}

impl AgentApproval {
    pub fn is_expired(&self, now_ms: u64) -> bool {
        self.valid_until_ms.is_some_and(|until| until <= now_ms)
    }

    pub fn days_left(&self, now_ms: u64) -> Option<i64> {
        self.valid_until_ms
            .map(|until| ((until.saturating_sub(now_ms)) / 86_400_000) as i64)
    }
}

impl ClientOrderId {
    pub fn new() -> Self {
        Self(format!("0x{}", uuid::Uuid::new_v4().simple()))
    }

    pub fn parse(raw: &str) -> Result<Self, ExchangeError> {
        let hex = raw
            .strip_prefix("0x")
            .ok_or_else(|| ExchangeError::Rejected {
                message: format!("client order id must start with 0x: {raw:?}"),
            })?;
        if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ExchangeError::Rejected {
                message: format!("client order id must be 0x + 32 hex chars: {raw:?}"),
            });
        }
        Ok(Self(format!("0x{}", hex.to_lowercase())))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl Default for ClientOrderId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for ClientOrderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl InstrumentRules {
    pub fn new(sz_decimals: u8) -> Self {
        Self { sz_decimals }
    }

    pub fn max_price_decimals(&self) -> u8 {
        6_u8.saturating_sub(self.sz_decimals)
    }

    /// Truncate quantity to size precision (never rounds up),
    /// normalized to canonical decimal form.
    pub fn floor_qty(&self, quantity: Decimal) -> Decimal {
        let truncated = if self.sz_decimals == 0 {
            quantity.trunc()
        } else {
            let scale = Decimal::from(10_u64.pow(u32::from(self.sz_decimals)));
            (quantity * scale).trunc() / scale
        };
        truncated.normalize()
    }

    /// Round a price to venue precision: 5 significant figures, then
    /// clamp to `6 - sz_decimals` decimal places. Integer prices are
    /// always allowed. Zero stays zero.
    pub fn round_price(&self, price: Decimal) -> Decimal {
        if price.is_zero() {
            return Decimal::ZERO;
        }
        let rounded = price.round_sf(5).unwrap_or(price);
        let max_decimals = self.max_price_decimals();
        if max_decimals == 0 {
            rounded.round().normalize()
        } else {
            let scale = Decimal::from(10_u64.pow(u32::from(max_decimals)));
            ((rounded * scale).round() / scale).normalize()
        }
    }

    /// Decimal places the venue accepts at this price magnitude.
    pub fn price_decimals(&self, price: Decimal) -> u32 {
        let p = price.abs();
        if p.is_zero() {
            return 0;
        }
        let mut e: i32 = 0;
        let mut v = p;
        while v >= Decimal::TEN {
            v /= Decimal::TEN;
            e += 1;
        }
        while v < Decimal::ONE {
            v *= Decimal::TEN;
            e -= 1;
        }
        let sig_slots = (5 - 1 - e).max(0) as u32;
        sig_slots.min(u32::from(self.max_price_decimals()))
    }

    pub fn price_step(&self, price: Decimal) -> Decimal {
        let d = self.price_decimals(price);
        Decimal::ONE / Decimal::from(10_u64.pow(d))
    }

    pub fn floor_price(&self, price: Decimal) -> Decimal {
        if price.is_zero() {
            return Decimal::ZERO;
        }
        let step = self.price_step(price);
        ((price / step).floor() * step).normalize()
    }

    pub fn ceil_price(&self, price: Decimal) -> Decimal {
        if price.is_zero() {
            return Decimal::ZERO;
        }
        let step = self.price_step(price);
        ((price / step).ceil() * step).normalize()
    }
}

impl ExchangeHandle {
    pub fn new(exchange: Arc<dyn Exchange>) -> Self {
        Self(exchange)
    }

    /// Identity check for wiring tests: two handles share one client
    /// iff this returns true.
    pub fn same_client(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for ExchangeHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExchangeHandle")
            .field("venue_id", &self.0.venue_id())
            .field("environment", &self.0.environment())
            .finish()
    }
}

#[async_trait]
impl TestServer for ExchangeHandle {
    async fn ping(&self) -> Result<bool, String> {
        self.0.ping().await
    }
    async fn get_server_time(&self) -> Result<i64, String> {
        self.0.get_server_time().await
    }
}

#[async_trait]
impl ManageOrder for ExchangeHandle {
    #[allow(clippy::too_many_arguments)]
    async fn place_order(
        &self,
        symbol: String,
        side: OrderSide,
        price: Decimal,
        volume: Decimal,
        order_type: OrderType,
        time_in_force: TimeInForce,
        trigger_price: Option<Decimal>,
        reduce_only: bool,
        cloid: Option<String>,
    ) -> Result<OrderPlacement, String> {
        self.0
            .place_order(
                symbol,
                side,
                price,
                volume,
                order_type,
                time_in_force,
                trigger_price,
                reduce_only,
                cloid,
            )
            .await
    }
    async fn change_order_by_cloid(
        &self,
        cloid: i64,
        price: Decimal,
        volume: Decimal,
    ) -> Result<i64, String> {
        self.0.change_order_by_cloid(cloid, price, volume).await
    }
    async fn cancel_order_by_cloid(&self, cloid: String) -> Result<(), String> {
        self.0.cancel_order_by_cloid(cloid).await
    }
    async fn cancel_all_order(&self) -> Result<bool, String> {
        self.0.cancel_all_order().await
    }
}

#[async_trait]
impl GetAccountSnapshot for ExchangeHandle {
    async fn get_positions(&self) -> Result<Vec<Position>, String> {
        self.0.get_positions().await
    }
    async fn get_open_orders(&self) -> Result<Vec<OpenOrder>, String> {
        self.0.get_open_orders().await
    }
    async fn get_balance(&self) -> Result<Vec<AccountBalance>, String> {
        self.0.get_balance().await
    }
    async fn get_user_rate_limit(&self) -> Result<UserRateLimit, String> {
        self.0.get_user_rate_limit().await
    }
}

#[async_trait]
impl SubscribeUserEvents for ExchangeHandle {
    fn subscribe_user_fills(&self) -> BoxStream<Result<UserFill, String>> {
        self.0.subscribe_user_fills()
    }
    fn subscribe_order_updates(&self) -> BoxStream<Result<OrderUpdate, String>> {
        self.0.subscribe_order_updates()
    }
    fn subscribe_funding_payments(&self) -> BoxStream<Result<FundingPayment, String>> {
        self.0.subscribe_funding_payments()
    }
    fn subscribe_deposits(&self) -> BoxStream<Result<Deposit, String>> {
        self.0.subscribe_deposits()
    }
    fn subscribe_withdrawals(&self) -> BoxStream<Result<Withdrawal, String>> {
        self.0.subscribe_withdrawals()
    }
    fn subscribe_spot_balance(&self) -> BoxStream<Result<Vec<AccountBalance>, String>> {
        self.0.subscribe_spot_balance()
    }
    fn subscribe_spot_balance_with_address(
        &self,
        address: String,
    ) -> BoxStream<Result<Vec<AccountBalance>, String>> {
        self.0.subscribe_spot_balance_with_address(address)
    }
    async fn unsubscribe_user_events(&self) {
        self.0.unsubscribe_user_events().await
    }
}

#[async_trait]
impl Exchange for ExchangeHandle {
    fn venue_id(&self) -> &'static str {
        self.0.venue_id()
    }
    fn environment(&self) -> Environment {
        self.0.environment()
    }
    fn account_id(&self) -> Option<&str> {
        self.0.account_id()
    }
    async fn account_snapshot(&self) -> Result<AccountSnapshot, ExchangeError> {
        self.0.account_snapshot().await
    }
    async fn budget_snapshot(&self) -> BudgetSnapshot {
        self.0.budget_snapshot().await
    }
    async fn verify_agent_approval(&self, agent_id: &str) -> Result<AgentApproval, ExchangeError> {
        self.0.verify_agent_approval(agent_id).await
    }
    fn new_client_order_id(&self) -> ClientOrderId {
        self.0.new_client_order_id()
    }
    fn instrument_rules(&self, sz_decimals: u8) -> InstrumentRules {
        self.0.instrument_rules(sz_decimals)
    }
}

impl LiquidationMapSource for BTreeMap<String, LiquidationMap> {
    fn liquidation_map(&self, symbol: &str) -> Option<&LiquidationMap> {
        self.get(symbol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn balance(token: &str, equity: Decimal) -> AccountBalance {
        AccountBalance {
            token: token.to_string(),
            equity,
            free: equity,
            safe: None,
            usable: equity,
            hold: Decimal::ZERO,
            margin_used: None,
            maintenance: None,
            settled_usd: None,
        }
    }

    #[test]
    fn ledger_kind_classifies_perp_sentinel_and_spot() {
        let perp = LedgerBalance::from_balance(&balance(PERP_LEDGER_TOKEN, dec!(100)));
        assert_eq!(perp.kind, LedgerKind::Perp);
        assert!(perp.is_perp());
        let spot = LedgerBalance::from_balance(&balance("USDC", dec!(5)));
        assert_eq!(spot.kind, LedgerKind::Spot);
        assert!(is_perp_ledger_row(&balance(PERP_LEDGER_TOKEN, dec!(1))));
        assert!(!is_perp_ledger_row(&balance("USDC", dec!(1))));
    }

    #[test]
    fn snapshot_anchor_prefers_perp_then_usdc() {
        let snap = AccountSnapshot {
            ledgers: vec![
                LedgerBalance::from_balance(&balance("USDC", dec!(5))),
                LedgerBalance::from_balance(&balance(PERP_LEDGER_TOKEN, dec!(100))),
            ],
            positions: vec![],
            open_orders: vec![],
            as_of_ms: 1,
            generation: 1,
        };
        assert_eq!(snap.trading_anchor().map(|l| l.equity), Some(dec!(100)));
    }

    #[test]
    fn client_order_id_round_trip_and_rejects_bad_shapes() {
        let id = ClientOrderId::new();
        assert_eq!(ClientOrderId::parse(id.as_str()).ok(), Some(id.clone()));
        assert_ne!(ClientOrderId::new(), id);
        assert!(ClientOrderId::parse("abc").is_err());
        assert!(ClientOrderId::parse("0x1234").is_err());
        assert!(ClientOrderId::parse(&format!("0x{}", "g".repeat(32))).is_err());
        // Uppercase hex normalizes to lowercase (venue canonical form).
        let upper = format!("0x{}", "AB".repeat(16));
        assert_eq!(
            ClientOrderId::parse(&upper).map(|c| c.into_string()),
            Ok(format!("0x{}", "ab".repeat(16)))
        );
    }

    #[test]
    fn instrument_rules_match_venue_precision_contract() {
        // Same fixtures as trader engine/order/precision.rs tests.
        assert_eq!(InstrumentRules::new(0).floor_qty(dec!(8.162721)), dec!(8));
        assert_eq!(InstrumentRules::new(2).floor_qty(dec!(1.999)), dec!(1.99));
        assert_eq!(
            InstrumentRules::new(5).floor_qty(dec!(0.123456)),
            dec!(0.12345)
        );
        assert_eq!(
            InstrumentRules::new(0).round_price(dec!(0.00123456)),
            dec!(0.001235)
        );
        assert_eq!(
            InstrumentRules::new(1).round_price(dec!(0.012345)),
            dec!(0.01234)
        );
        assert_eq!(
            InstrumentRules::new(6).round_price(dec!(1234.56)),
            dec!(1235)
        );
        assert_eq!(
            InstrumentRules::new(5).round_price(Decimal::ZERO),
            Decimal::ZERO
        );
        assert_eq!(InstrumentRules::new(5).max_price_decimals(), 1);
        let rules = InstrumentRules::new(2);
        assert_eq!(rules.floor_price(dec!(149.227)), dec!(149.22));
        assert_eq!(rules.ceil_price(dec!(149.221)), dec!(149.23));
    }

    #[test]
    fn agent_approval_expiry_math() {
        let a = AgentApproval {
            account_id: "0xacc".into(),
            agent_id: "0xagent".into(),
            valid_until_ms: Some(86_400_000 * 20),
            listed_agents: 2,
        };
        assert!(!a.is_expired(0));
        assert!(a.is_expired(86_400_000 * 20));
        assert_eq!(a.days_left(0), Some(20));
        let no_expiry = AgentApproval {
            valid_until_ms: None,
            ..a
        };
        assert!(!no_expiry.is_expired(u64::MAX));
        assert_eq!(no_expiry.days_left(0), None);
    }
}

