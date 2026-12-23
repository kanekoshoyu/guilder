/// Lifecycle status enum and atomic handle
pub mod status;

/// logical streams: envelope + timestamp-presence completeness (ABS-10)
pub mod logical;

pub use logical::{completeness, Completeness, LogicalEnvelope, MissingRange};

/// orderbook data structures and live sync engine
#[cfg(feature = "engine")]
pub mod orderbook;

/// account state machine — deterministic event-sourced account tracking
#[cfg(feature = "account")]
pub mod account;

#[cfg(feature = "engine")]
pub use orderbook::{
    BookUpdate, BoundedVec, CurrencyPair, Cumulative, EngineError, Orderbook, OrderbookEngine,
    ReconciliationHealthView, SortedVec,
};

#[cfg(feature = "engine")]
pub mod liquidation;

#[cfg(feature = "engine")]
pub use liquidation::{
    cum_depth_at, depth_curve, CurveRow as LiquidationCurveRow, Flow, LiqPosition,
    LiquidationMap, LiquidationMapCompute, MarkInfo, PositionSide,
};

pub use status::{EngineStatus, StatusHandle};

#[cfg(feature = "account")]
pub use account::{
    AccountEngine, AccountError, AccountEvent, AccountState, ExchangeSnapshot, OpenOrder,
    OrderStatus, Position, RecentFill, ReconciliationDiff, Side, SpotBalance,
};
