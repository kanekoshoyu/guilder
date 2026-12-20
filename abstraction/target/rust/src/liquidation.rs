//! Liquidation map data types: a common Guilder data product like
//! the order book (Kimura, 2026-12-20). Types and source traits
//! live here in the abstraction; compute (bucketing, cumulative
//! unlock, coverage, concentration, depth merge, G curve) lives in
//! `guilder-core` as the `LiquidationMapCompute` extension trait,
//! because an inherent impl on a foreign type would violate the
//! orphan rule. G/flatten *signal interpretation* sits above both.
//!
//! Bucket semantics are defined by the core compute; the fields
//! here are its exact input/output shape: buckets keyed by
//! non-negative index per [`Flow`] (direction price must move to
//! reach the liquidation price), null notional retained by side.

use rust_decimal::Decimal;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PositionSide {
    Long,
    Short,
}

/// Direction price must move to reach the liquidation price.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Flow {
    Up,
    Down,
}

/// One sampled position, venue-neutral. `notional` is the absolute
/// position value in quote currency; `liq_price` is `None` when the
/// venue reports no liquidation price (retained as null notional).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiqPosition {
    pub account_id: String,
    pub symbol: String,
    pub side: PositionSide,
    pub notional: Decimal,
    pub liq_price: Option<Decimal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkInfo {
    pub mark: Decimal,
    /// Total open-interest notional for the symbol (coverage base).
    pub oi_notional: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiquidationMap {
    pub symbol: String,
    pub mark: Decimal,
    pub oi_notional: Decimal,
    pub sampled_long: Decimal,
    pub sampled_short: Decimal,
    /// Notional with no (or non-positive) liquidation price, by side.
    pub null_long: Decimal,
    pub null_short: Decimal,
    pub n_positions: usize,
    pub bucket_bp: i64,
    /// Non-negative bucket index -> notional, per flow.
    pub buckets_up: BTreeMap<i64, Decimal>,
    pub buckets_down: BTreeMap<i64, Decimal>,
    /// Largest single account's share of sampled gross notional.
    pub top1_share: Decimal,
    /// Ten largest accounts' share of sampled gross notional.
    pub top10_share: Decimal,
}

/// A source that serves the current liquidation map per symbol
/// (e.g. an indexer's in-memory map store). `None` = no map built
/// for that symbol yet.
pub trait LiquidationMapSource {
    fn liquidation_map(&self, symbol: &str) -> Option<&LiquidationMap>;
}

impl LiquidationMapSource for BTreeMap<String, LiquidationMap> {
    fn liquidation_map(&self, symbol: &str) -> Option<&LiquidationMap> {
        self.get(symbol)
    }
}

/// A source of sampled positions feeding liquidation-map builds
/// (venue adapter output, already converted to [`LiqPosition`]).
pub trait LiquidationPositionSource {
    fn liquidation_positions(&self, symbol: &str) -> &[LiqPosition];
}
