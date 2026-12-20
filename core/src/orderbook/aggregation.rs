//! L2 aggregation map: cumulative prefix volume/notional,
//! within-bp depth, VWAP walk, coverage. Common middleware
//! (venue-agnostic, exact Decimal) — belongs in guilder-core;
//! Arrow columnar transport stays in guilder-flight, band/G
//! signal aggregation stays in the signal layer.
//!
//! Contract (all functions):
//! - Empty side / no levels in range: `Some(Cumulative::default())`
//!   for cumulative queries — distinguishable from failure.
//! - `None` means invalid input (`bp < 0`, VWAP `target <= 0`,
//!   non-positive touch in `coverage_bp`) or Decimal overflow.
//! - VWAP on an empty side is `None` (no price exists).
//! - Bounds are inclusive on both sides.
use super::storage::PriceLevelStorage;
use super::types::Orderbook;
use guilder_abstraction::Side;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

/// Cumulative prefix over ordered levels (exact Decimal).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cumulative {
    pub volume: Decimal,
    pub notional: Decimal,
    pub n_levels: usize,
}

fn prefix<'a>(levels: impl Iterator<Item = (&'a Decimal, &'a Decimal)>) -> Option<Cumulative> {
    let mut out = Cumulative::default();
    for (px, vol) in levels {
        out.volume = out.volume.checked_add(*vol)?;
        out.notional = out.notional.checked_add(px.checked_mul(*vol)?)?;
        out.n_levels += 1;
    }
    Some(out)
}

fn prefix_owned(levels: impl Iterator<Item = (Decimal, Decimal)>) -> Option<Cumulative> {
    let mut out = Cumulative::default();
    for (px, vol) in levels {
        out.volume = out.volume.checked_add(vol)?;
        out.notional = out.notional.checked_add(px.checked_mul(vol)?)?;
        out.n_levels += 1;
    }
    Some(out)
}

/// Best (touch) level for a side, any storage.
pub fn best_storage<S: PriceLevelStorage>(s: &S, side: &Side) -> Option<(Decimal, Decimal)> {
    match side {
        Side::Bid => s.last(),
        Side::Ask => s.first(),
    }
}

/// Levels best-to-worst for a side, any storage.
fn ordered<S: PriceLevelStorage>(s: &S, side: &Side) -> Vec<(Decimal, Decimal)> {
    match side {
        Side::Bid => s.iter_from_last(None),
        Side::Ask => s.iter_from_first(None),
    }
}

/// Cumulative from touch up to and including `bound`
/// (bids: price >= bound; asks: price <= bound), any storage.
pub fn cumulative_to_storage<S: PriceLevelStorage>(
    s: &S,
    side: Side,
    bound: Decimal,
) -> Option<Cumulative> {
    prefix_owned(ordered(s, &side).into_iter().take_while(|(px, _)| match side {
        Side::Bid => *px >= bound,
        Side::Ask => *px <= bound,
    }))
}

pub fn cumulative_levels_storage<S: PriceLevelStorage>(
    s: &S,
    side: Side,
    n: usize,
) -> Option<Cumulative> {
    prefix_owned(ordered(s, &side).into_iter().take(n))
}

pub fn cumulative_within_bp_storage<S: PriceLevelStorage>(
    s: &S,
    side: Side,
    bp: i64,
) -> Option<Cumulative> {
    if bp < 0 {
        return None;
    }
    let Some((touch, _)) = best_storage(s, &side) else {
        return Some(Cumulative::default());
    };
    let frac = Decimal::from(bp).checked_div(Decimal::from(10_000))?;
    let mult = match &side {
        Side::Bid => Decimal::ONE.checked_sub(frac)?,
        Side::Ask => Decimal::ONE.checked_add(frac)?,
    };
    cumulative_to_storage(s, side, touch.checked_mul(mult)?)
}

/// Walk for `target` volume: (vwap, filled, notional, fully_filled).
pub fn vwap_for_volume_storage<S: PriceLevelStorage>(
    s: &S,
    side: Side,
    target: Decimal,
) -> Option<(Decimal, Decimal, Decimal, bool)> {
    if target <= Decimal::ZERO {
        return None;
    }
    vwap_walk(ordered(s, &side).into_iter(), target)
}

fn vwap_walk(
    levels: impl Iterator<Item = (Decimal, Decimal)>,
    target: Decimal,
) -> Option<(Decimal, Decimal, Decimal, bool)> {
    let mut filled = Decimal::ZERO;
    let mut notional = Decimal::ZERO;
    for (px, vol) in levels {
        let remaining = target.checked_sub(filled)?;
        if remaining <= Decimal::ZERO {
            break;
        }
        let take = vol.min(remaining);
        filled = filled.checked_add(take)?;
        notional = notional.checked_add(px.checked_mul(take)?)?;
    }
    if filled == Decimal::ZERO {
        return None;
    }
    Some((notional.checked_div(filled)?, filled, notional, filled >= target))
}

// --- BTreeMap fast paths (no collect; range/iterator walks) ---

/// Cumulative from touch up to and including `bound`
/// (bids: price >= bound; asks: price <= bound).
pub fn cumulative_to_map(
    map: &BTreeMap<Decimal, Decimal>,
    side: Side,
    bound: Decimal,
) -> Option<Cumulative> {
    match &side {
        Side::Bid => prefix(map.range(bound..).rev()),
        Side::Ask => prefix(map.range(..=bound)),
    }
}
pub fn cumulative_levels_map(
    map: &BTreeMap<Decimal, Decimal>,
    side: Side,
    n: usize,
) -> Option<Cumulative> {
    match &side {
        Side::Bid => prefix(map.iter().rev().take(n)),
        Side::Ask => prefix(map.iter().take(n)),
    }
}
/// Per-level cumulative prefix from touch outward:
/// `(price, Cumulative including that level)`, one pass.
/// Empty side = `Some(vec![])`; `None` = Decimal overflow.
pub fn cumulative_curve_map(
    map: &BTreeMap<Decimal, Decimal>,
    side: Side,
) -> Option<Vec<(Decimal, Cumulative)>> {
    let mut out = Vec::with_capacity(map.len());
    let mut cum = Cumulative::default();
    let mut push = |px: &Decimal, vol: &Decimal, out: &mut Vec<(Decimal, Cumulative)>| {
        cum.volume = cum.volume.checked_add(*vol)?;
        cum.notional = cum.notional.checked_add(px.checked_mul(*vol)?)?;
        cum.n_levels += 1;
        out.push((*px, cum));
        Some(())
    };
    match &side {
        Side::Bid => {
            for (px, vol) in map.iter().rev() {
                push(px, vol, &mut out)?;
            }
        }
        Side::Ask => {
            for (px, vol) in map.iter() {
                push(px, vol, &mut out)?;
            }
        }
    }
    Some(out)
}
pub fn best_map(map: &BTreeMap<Decimal, Decimal>, side: Side) -> Option<(Decimal, Decimal)> {
    best_storage(map, &side)
}
pub fn cumulative_within_bp_map(
    map: &BTreeMap<Decimal, Decimal>,
    side: Side,
    bp: i64,
) -> Option<Cumulative> {
    if bp < 0 {
        return None;
    }
    let Some((touch, _)) = best_map(map, side.clone()) else {
        return Some(Cumulative::default());
    };
    let frac = Decimal::from(bp).checked_div(Decimal::from(10_000))?;
    let mult = match &side {
        Side::Bid => Decimal::ONE.checked_sub(frac)?,
        Side::Ask => Decimal::ONE.checked_add(frac)?,
    };
    cumulative_to_map(map, side, touch.checked_mul(mult)?)
}
/// Walk for `target` volume: (vwap, filled, notional, fully_filled).
/// Iterates in place — no collect on the per-tick hot path.
pub fn vwap_for_volume_map(
    map: &BTreeMap<Decimal, Decimal>,
    side: Side,
    target: Decimal,
) -> Option<(Decimal, Decimal, Decimal, bool)> {
    if target <= Decimal::ZERO {
        return None;
    }
    match &side {
        Side::Bid => vwap_walk(map.iter().rev().map(|(p, v)| (*p, *v)), target),
        Side::Ask => vwap_walk(map.iter().map(|(p, v)| (*p, *v)), target),
    }
}
/// Deepest-level distance from touch in bp, floor.
pub fn coverage_bp(touch: Decimal, deepest: Decimal) -> Option<i64> {
    if touch <= Decimal::ZERO {
        return None;
    }
    let bp = (deepest - touch)
        .abs()
        .checked_mul(Decimal::from(10_000))?
        .checked_div(touch)?
        .trunc();
    bp.to_i64()
}

impl<S: PriceLevelStorage> Orderbook<S> {
    fn side_storage(&self, side: &Side) -> &S {
        match side {
            Side::Bid => &self.bids,
            Side::Ask => &self.asks,
        }
    }
    pub fn cumulative_to(&self, side: Side, bound: Decimal) -> Option<Cumulative> {
        cumulative_to_storage(self.side_storage(&side), side, bound)
    }
    pub fn cumulative_levels(&self, side: Side, n: usize) -> Option<Cumulative> {
        cumulative_levels_storage(self.side_storage(&side), side, n)
    }
    pub fn cumulative_within_bp(&self, side: Side, bp: i64) -> Option<Cumulative> {
        cumulative_within_bp_storage(self.side_storage(&side), side, bp)
    }
    pub fn total(&self, side: Side) -> Option<Cumulative> {
        self.cumulative_levels(side, usize::MAX)
    }
    pub fn vwap_for_volume(
        &self,
        side: Side,
        target: Decimal,
    ) -> Option<(Decimal, Decimal, Decimal, bool)> {
        vwap_for_volume_storage(self.side_storage(&side), side, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orderbook::SortedVec;
    use std::str::FromStr;
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }
    fn book() -> Orderbook<BTreeMap<Decimal, Decimal>> {
        let mut book = Orderbook::new();
        book.update_bid(d("99.5"), d("1.25"));
        book.update_bid(d("99"), d("2"));
        book.update_ask(d("101"), d("3"));
        book.update_ask(d("102"), d("1"));
        book
    }
    #[test]
    fn cumulative_exact_decimal() {
        let book = book();
        let c = book.total(Side::Bid).unwrap();
        assert_eq!(c.volume, d("3.25"));
        assert_eq!(c.notional, d("322.375"));
        assert_eq!(book.cumulative_within_bp(Side::Ask, 50).unwrap().n_levels, 1);
        assert_eq!(coverage_bp(d("100"), d("99")), Some(100));
        let (vwap, filled, _, full) = book.vwap_for_volume(Side::Bid, d("2")).unwrap();
        assert!(full && filled == d("2") && vwap > d("99"));
    }
    #[test]
    fn empty_side_is_some_default_not_failure() {
        let book: Orderbook<BTreeMap<Decimal, Decimal>> = Orderbook::new();
        for side in [Side::Bid, Side::Ask] {
            assert_eq!(book.total(side.clone()), Some(Cumulative::default()));
            assert_eq!(book.cumulative_to(side.clone(), d("100")), Some(Cumulative::default()));
            assert_eq!(book.cumulative_within_bp(side.clone(), 200), Some(Cumulative::default()));
            assert_eq!(book.vwap_for_volume(side, d("1")), None);
        }
    }
    #[test]
    fn negative_bp_rejected() {
        let book = book();
        assert_eq!(book.cumulative_within_bp(Side::Ask, -100), None);
        assert_eq!(book.cumulative_within_bp(Side::Bid, -1), None);
        let empty: Orderbook<BTreeMap<Decimal, Decimal>> = Orderbook::new();
        assert_eq!(empty.cumulative_within_bp(Side::Ask, -100), None);
    }
    #[test]
    fn boundary_inclusive_both_sides() {
        let book = book();
        // Ask bound exactly at a level includes it; just below excludes.
        assert_eq!(book.cumulative_to(Side::Ask, d("101")).unwrap().n_levels, 1);
        assert_eq!(book.cumulative_to(Side::Ask, d("102")).unwrap().n_levels, 2);
        assert_eq!(book.cumulative_to(Side::Ask, d("100.999")).unwrap().n_levels, 0);
        // Bid bound exactly at a level includes it; just above excludes.
        assert_eq!(book.cumulative_to(Side::Bid, d("99.5")).unwrap().n_levels, 1);
        assert_eq!(book.cumulative_to(Side::Bid, d("99")).unwrap().n_levels, 2);
        assert_eq!(book.cumulative_to(Side::Bid, d("99.501")).unwrap().n_levels, 0);
        // 0bp = touch level only.
        assert_eq!(book.cumulative_within_bp(Side::Ask, 0).unwrap().n_levels, 1);
        assert_eq!(book.cumulative_within_bp(Side::Bid, 0).unwrap().n_levels, 1);
    }
    #[test]
    fn vwap_partial_fill() {
        let book = book();
        let (vwap, filled, notional, full) = book.vwap_for_volume(Side::Ask, d("10")).unwrap();
        assert!(!full);
        assert_eq!(filled, d("4"));
        assert_eq!(notional, d("405"));
        assert_eq!(vwap, d("101.25"));
        assert_eq!(book.vwap_for_volume(Side::Ask, d("0")), None);
        assert_eq!(book.vwap_for_volume(Side::Ask, d("-1")), None);
    }
    #[test]
    fn overflow_is_none() {
        let mut book = Orderbook::new();
        book.update_ask(Decimal::MAX, d("2"));
        assert_eq!(book.total(Side::Ask), None);
        assert_eq!(coverage_bp(d("1"), Decimal::MAX), None);
        assert_eq!(coverage_bp(d("0"), d("1")), None);
    }
    #[test]
    fn generic_storage_sorted_vec() {
        let mut book: Orderbook<SortedVec> = Orderbook::default();
        book.update_bid(d("99.5"), d("1.25"));
        book.update_bid(d("99"), d("2"));
        book.update_ask(d("101"), d("3"));
        assert_eq!(book.total(Side::Bid).unwrap().notional, d("322.375"));
        assert_eq!(book.cumulative_within_bp(Side::Bid, 0).unwrap().n_levels, 1);
        assert_eq!(book.cumulative_within_bp(Side::Bid, -5), None);
        let (_, filled, _, full) = book.vwap_for_volume(Side::Ask, d("10")).unwrap();
        assert!(!full && filled == d("3"));
    }
}
