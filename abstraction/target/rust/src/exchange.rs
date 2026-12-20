//! Exchange surface: the typed account/order contract every venue
//! implements (Kimura doctrine, 2026-12-20: an exchange purely
//! implements the abstraction plus its config — new functionality
//! goes into abstraction/core first, the exchange layer only
//! implements it).
//!
//! - [`Exchange`] supertrait over the account / order / user-event /
//!   health traits, plus typed snapshot, budget, agent-approval,
//!   client-order-id and instrument-rules accessors.
//! - [`ExchangeHandle`]: one shared `Arc<dyn Exchange>` with blanket
//!   forwarding of every supertrait, so account bridge, order
//!   executor, selftest, telemetry and shutdown all share ONE nonce
//!   tracker and ONE budget.
//!
//! Market data is deliberately NOT part of [`Exchange`]: it arrives
//! via the indexer (single-source). Venue-specific string
//! classification (error taxonomy mapping, reconnect markers) stays
//! in the venue adapter crate; only the typed kinds live here.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use rust_decimal::Decimal;

use crate::{
    AccountBalance, BoxStream, Deposit, FundingPayment, GetAccountSnapshot, ManageOrder, OpenOrder,
    OrderPlacement, OrderSide, OrderType, OrderUpdate, Position, SubscribeUserEvents, TestServer,
    TimeInForce, UserFill, UserRateLimit, Withdrawal,
};

/// Sentinel `AccountBalance::token` value encoding the futures
/// (perp) ledger row. The abstraction owns this encoding: venue
/// clients emit it, [`LedgerBalance::from_balance`] interprets it,
/// and consumers never compare against it directly.
pub const PERP_LEDGER_TOKEN: &str = "__PERP__";

/// Venue environment, venue-neutral. The mode IS the environment
/// (one-network rule): paper/read-only lanes use `Mainnet` data
/// identity, the testnet lane uses `Testnet` end to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Mainnet,
    Testnet,
}

impl Environment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Testnet => "testnet",
        }
    }
}

/// Which ledger a balance row belongs to. Spot and futures are
/// separate ledgers under the manual-account model; tradable margin
/// is the futures (`Perp`) ledger only. The [`PERP_LEDGER_TOKEN`] sentinel encoding this split in
/// `AccountBalance::token` is translated here and never leaks
/// to consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerKind {
    Spot,
    Perp,
}

/// One typed ledger row (venue-neutral form of `AccountBalance`).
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

/// Typed account snapshot: ledgers + positions + open orders with an
/// as-of timestamp and a monotonic generation, so consumers can tell
/// a torn/stale read from a fresh one. NOTE (honest limit): the
/// underlying abstraction still fetches the three parts as separate
/// venue calls; `generation`/`as_of_ms` label the assembled read,
/// they do not make it atomic upstream.
#[derive(Debug, Clone)]
pub struct AccountSnapshot {
    pub ledgers: Vec<LedgerBalance>,
    pub positions: Vec<Position>,
    pub open_orders: Vec<OpenOrder>,
    pub as_of_ms: i64,
    pub generation: u64,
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

/// Typed venue error taxonomy. The abstraction traits still return
/// `Result<_, String>`; classification of those venue strings into
/// these kinds is venue-specific and lives in the venue adapter
/// crate, so consumers match on kinds, never on venue strings.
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

/// REST/address budget water level. Read-only; sampling it does not
/// consume budget. `address_remaining` is `None` until the venue
/// client exposes its address limiter snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetSnapshot {
    pub rest_remaining: u32,
    pub rest_max: u32,
    pub window_entries: usize,
    pub address_remaining: Option<u64>,
}

/// Result of an agent/API-wallet approval verification: the signer is
/// approved for the account, with its expiry when the venue sets one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentApproval {
    pub account_id: String,
    pub agent_id: String,
    /// Epoch ms; `None` = no expiry set.
    pub valid_until_ms: Option<u64>,
    /// Total approved agents listed for the account (boot evidence).
    pub listed_agents: usize,
}

impl AgentApproval {
    pub fn is_expired(&self, now_ms: u64) -> bool {
        self.valid_until_ms.is_some_and(|until| until <= now_ms)
    }

    pub fn days_left(&self, now_ms: u64) -> Option<i64> {
        self.valid_until_ms
            .map(|until| ((until.saturating_sub(now_ms)) / 86_400_000) as i64)
    }
}

/// Client order id: `0x` + 32 hex chars (128-bit).
/// Trader code treats it as opaque; generation/validation live here.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClientOrderId(String);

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

/// Instrument precision rules, as data. `sz_decimals` comes
/// from the market-data universe; the RULE (size truncated to
/// `sz_decimals`, price max 5 significant figures AND max
/// `6 - sz_decimals` decimals) lives here so a second venue
/// changes data, not consumer code. A venue whose precision
/// contract differs overrides `Exchange::instrument_rules`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstrumentRules {
    pub sz_decimals: u8,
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

/// The Guilder Exchange surface: account snapshot + order management
/// + user-event streams + health, with typed accessors on top.
/// Implementors are venue clients behind [`connect`]; consumers hold
/// an [`ExchangeHandle`].
#[async_trait]
pub trait Exchange:
    ManageOrder + GetAccountSnapshot + SubscribeUserEvents + TestServer + Send + Sync
{
    /// Venue id as data (persisted account-mode labels derive from
    /// this, never a hard-coded string in ledger code).
    fn venue_id(&self) -> &'static str;
    fn environment(&self) -> Environment;
    fn account_id(&self) -> Option<&str>;

    async fn account_snapshot(&self) -> Result<AccountSnapshot, ExchangeError>;
    async fn budget_snapshot(&self) -> BudgetSnapshot;

    /// Verify `agent_id` is an approved, unexpired agent/API wallet
    /// of this exchange's account. Fail-closed: transport errors,
    /// missing approval and expired approval are all `Err`.
    async fn verify_agent_approval(&self, agent_id: &str) -> Result<AgentApproval, ExchangeError>;

    fn new_client_order_id(&self) -> ClientOrderId {
        ClientOrderId::new()
    }

    /// Precision rules for an instrument whose `sz_decimals` the
    /// caller read from the Flight universe.
    fn instrument_rules(&self, sz_decimals: u8) -> InstrumentRules {
        InstrumentRules::new(sz_decimals)
    }
}

/// One shared exchange handle. Cloning shares the SAME underlying
/// venue client (one nonce tracker, one budget, one user-stream
/// manager); blanket forwarding implements every supertrait so the
/// handle drops into generic consumers (`AccountBridge<C>`,
/// `OrderExecutor<C>`, manual-close) unchanged.
#[derive(Clone)]
pub struct ExchangeHandle(Arc<dyn Exchange>);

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
