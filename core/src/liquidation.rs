//! Liquidation map: bucket sampled position notional by liquidation
//! price distance from mark, merge L2 depth, compute cascade gain G.
//!
//! Venue-agnostic, exact `Decimal`. Data types ([`LiqPosition`],
//! [`MarkInfo`], [`LiquidationMap`], ...) live in
//! `guilder-abstraction::liquidation` — the map is a common Guilder
//! data product like the order book; this module is the compute
//! half, exposed as the [`LiquidationMapCompute`] extension trait
//! (orphan rule: no inherent impl on the foreign data type). A
//! venue adapter converts its positions/marks into the abstraction
//! types; everything downstream (buckets, cumulative unlock,
//! coverage, concentration, depth merge, G curve) is here.
//!
//! Bucket semantics (inherited from the original indexer f64
//! implementation, preserved exactly for parity):
//! - Bucket width [`DEFAULT_BUCKET_BP`] (25bp), keyed by flow
//!   ([`Flow::Up`] = liquidation price at/above mark, [`Flow::Down`]
//!   = below mark) plus a non-negative bucket index. Flow is decided
//!   by the liquidation price relative to mark, NOT by position
//!   side: a long whose liquidation price sits above mark (stale /
//!   anomalous) lands in the Up buckets, exactly as before. Side
//!   only splits sampled/null notional.
//! - Up index `k` covers distance `[25k, 25(k+1))` bp.
//! - Down index `k` covers distance `(-25(k+1), -25k]` bp, i.e.
//!   `k = ceil(|dist_bp| / 25) - 1`. The endpoint asymmetry is the
//!   old `floor(dist_bp / 25)` signed bucketing restated: exactly
//!   +500bp is NOT in `cum_unlock(Up, 500)`, exactly -500bp IS in
//!   `cum_unlock(Down, 500)`, exactly -300bp is Down bucket 11
//!   while exactly +300bp is Up bucket 12.
//! - Positions with no liquidation price (or a non-positive one)
//!   are retained as null notional, split by side; they count in
//!   sampled notional, coverage and concentration but in no bucket.
//! - Skipped entirely: unknown symbol (no mark), `mark <= 0`,
//!   `notional <= 0`.
//!
//! All arithmetic is checked; overflow (or a bucket index that does
//! not fit `i64`) returns `None` for the whole build/curve so the
//! caller fails closed instead of publishing a partial map.

use crate::orderbook::Orderbook;
use crate::orderbook::aggregation::cumulative_curve_map;
use guilder_abstraction::Side;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

pub const DEFAULT_BUCKET_BP: i64 = 25;
pub const DEFAULT_RANGE_BP: i64 = 500;
/// Fraction of liquidation flow hitting the book. 1.0 = upper bound;
/// 0.37 ~= 1 - 63% backstop absorption measured in the Oct-2025 cascade.
pub const ALPHAS: [Decimal; 2] = [Decimal::ONE, Decimal::from_parts(37, 0, 0, false, 2)];

// Data types live in the abstraction; re-exported so existing
// `guilder_core::liquidation::{...}` paths keep working.
pub use guilder_abstraction::{Flow, LiqPosition, LiquidationMap, MarkInfo, PositionSide};

fn add(a: Decimal, b: Decimal) -> Option<Decimal> {
    a.checked_add(b)
}

fn coverage_of(map: &LiquidationMap, sampled: Decimal) -> Decimal {
    if map.oi_notional > Decimal::ZERO {
        sampled
            .checked_div(map.oi_notional)
            .unwrap_or(Decimal::ZERO)
    } else {
        Decimal::ZERO
    }
}

fn dec_i64(v: i64) -> Decimal {
    Decimal::from(v)
}

/// Liquidation-map compute over the abstraction data type.
/// Extension trait (not inherent impl) because [`LiquidationMap`]
/// is defined in `guilder-abstraction` — orphan rule. Import this
/// trait to call `LiquidationMap::build(...)`, `map.cum_unlock(...)`,
/// `map.curve(...)`, etc.
pub trait LiquidationMapCompute {
    /// Build one map per symbol with the default 25bp bucket.
    fn build(
        positions: &[LiqPosition],
        marks: &BTreeMap<String, MarkInfo>,
    ) -> Option<BTreeMap<String, LiquidationMap>>;
    fn build_with_bucket_bp(
        positions: &[LiqPosition],
        marks: &BTreeMap<String, MarkInfo>,
        bucket_bp: i64,
    ) -> Option<BTreeMap<String, LiquidationMap>>;
    fn sampled_gross(&self) -> Decimal;
    /// Notional retained with no liquidation price (both sides).
    fn null_notional(&self) -> Decimal;
    fn coverage_long(&self) -> Decimal;
    fn coverage_short(&self) -> Decimal;
    fn coverage_total(&self) -> Decimal;
    fn bucket(&self, flow: Flow, index: i64) -> Decimal;
    /// Cumulative liquidation notional unlocked moving `dist_bp`
    /// in `flow` direction. Whole buckets only.
    fn cum_unlock(&self, flow: Flow, dist_bp: i64) -> Decimal;
    /// G curve over the default 500bp range.
    fn curve(
        &self,
        up_curves: &[Vec<(Decimal, Decimal)>],
        dn_curves: &[Vec<(Decimal, Decimal)>],
    ) -> Option<Vec<CurveRow>>;
    fn curve_range(
        &self,
        up_curves: &[Vec<(Decimal, Decimal)>],
        dn_curves: &[Vec<(Decimal, Decimal)>],
        range_bp: i64,
    ) -> Option<Vec<CurveRow>>;
}

impl LiquidationMapCompute for LiquidationMap {
    fn build(
        positions: &[LiqPosition],
        marks: &BTreeMap<String, MarkInfo>,
    ) -> Option<BTreeMap<String, LiquidationMap>> {
        Self::build_with_bucket_bp(positions, marks, DEFAULT_BUCKET_BP)
    }

    fn build_with_bucket_bp(
        positions: &[LiqPosition],
        marks: &BTreeMap<String, MarkInfo>,
        bucket_bp: i64,
    ) -> Option<BTreeMap<String, LiquidationMap>> {
        if bucket_bp <= 0 {
            return None;
        }
        let mut maps: BTreeMap<String, LiquidationMap> = BTreeMap::new();
        // symbol -> account -> gross notional (concentration)
        let mut by_account: BTreeMap<String, BTreeMap<String, Decimal>> = BTreeMap::new();
        for p in positions {
            let Some(info) = marks.get(&p.symbol) else {
                continue;
            };
            if info.mark <= Decimal::ZERO || p.notional <= Decimal::ZERO {
                continue;
            }
            let map = maps
                .entry(p.symbol.clone())
                .or_insert_with(|| LiquidationMap {
                    symbol: p.symbol.clone(),
                    mark: info.mark,
                    oi_notional: info.oi_notional,
                    sampled_long: Decimal::ZERO,
                    sampled_short: Decimal::ZERO,
                    null_long: Decimal::ZERO,
                    null_short: Decimal::ZERO,
                    n_positions: 0,
                    bucket_bp,
                    buckets_up: BTreeMap::new(),
                    buckets_down: BTreeMap::new(),
                    top1_share: Decimal::ZERO,
                    top10_share: Decimal::ZERO,
                });
            map.n_positions += 1;
            let acct = by_account
                .entry(p.symbol.clone())
                .or_default()
                .entry(p.account_id.clone())
                .or_insert(Decimal::ZERO);
            *acct = add(*acct, p.notional)?;
            match p.side {
                PositionSide::Long => map.sampled_long = add(map.sampled_long, p.notional)?,
                PositionSide::Short => map.sampled_short = add(map.sampled_short, p.notional)?,
            }
            match p.liq_price {
                Some(liq) if liq > Decimal::ZERO => {
                    let dist_bp = liq
                        .checked_sub(info.mark)?
                        .checked_div(info.mark)?
                        .checked_mul(dec_i64(10_000))?;
                    let width = dec_i64(bucket_bp);
                    let (flow, idx) = if dist_bp >= Decimal::ZERO {
                        (Flow::Up, dist_bp.checked_div(width)?.floor())
                    } else {
                        // ceil(|dist|/width) - 1, see module docs.
                        let k = dist_bp
                            .abs()
                            .checked_div(width)?
                            .ceil()
                            .checked_sub(Decimal::ONE)?;
                        (Flow::Down, k)
                    };
                    let idx: i64 = idx.to_string().parse().ok()?;
                    if idx < 0 {
                        return None;
                    }
                    let buckets = match flow {
                        Flow::Up => &mut map.buckets_up,
                        Flow::Down => &mut map.buckets_down,
                    };
                    let slot = buckets.entry(idx).or_insert(Decimal::ZERO);
                    *slot = add(*slot, p.notional)?;
                }
                _ => match p.side {
                    PositionSide::Long => map.null_long = add(map.null_long, p.notional)?,
                    PositionSide::Short => map.null_short = add(map.null_short, p.notional)?,
                },
            }
        }
        for (symbol, map) in maps.iter_mut() {
            // Validate the sums the accessors rely on.
            let gross = add(map.sampled_long, map.sampled_short)?;
            let _null = add(map.null_long, map.null_short)?;
            if gross > Decimal::ZERO {
                if let Some(accounts) = by_account.get(symbol) {
                    let mut vals: Vec<Decimal> = accounts.values().copied().collect();
                    vals.sort_by(|a, b| b.cmp(a));
                    if let Some(top1) = vals.first() {
                        map.top1_share = top1.checked_div(gross)?;
                    }
                    let mut top10 = Decimal::ZERO;
                    for v in vals.iter().take(10) {
                        top10 = add(top10, *v)?;
                    }
                    map.top10_share = top10.checked_div(gross)?;
                }
            }
        }
        Some(maps)
    }

    fn sampled_gross(&self) -> Decimal {
        self.sampled_long
            .checked_add(self.sampled_short)
            .unwrap_or(Decimal::MAX)
    }

    /// Notional retained with no liquidation price (both sides).
    fn null_notional(&self) -> Decimal {
        self.null_long
            .checked_add(self.null_short)
            .unwrap_or(Decimal::MAX)
    }

    fn coverage_long(&self) -> Decimal {
        coverage_of(self, self.sampled_long)
    }
    fn coverage_short(&self) -> Decimal {
        coverage_of(self, self.sampled_short)
    }
    fn coverage_total(&self) -> Decimal {
        coverage_of(self, self.sampled_gross())
    }

    fn bucket(&self, flow: Flow, index: i64) -> Decimal {
        let buckets = match flow {
            Flow::Up => &self.buckets_up,
            Flow::Down => &self.buckets_down,
        };
        buckets.get(&index).copied().unwrap_or(Decimal::ZERO)
    }

    /// Cumulative liquidation notional unlocked moving `dist_bp`
    /// in `flow` direction. Whole buckets only: `dist_bp` is
    /// truncated to a bucket multiple, as in the f64 original
    /// (`cum_unlock(Up, 24) == 0`, `cum_unlock(Up, 25)` = bucket 0).
    fn cum_unlock(&self, flow: Flow, dist_bp: i64) -> Decimal {
        if dist_bp <= 0 || self.bucket_bp <= 0 {
            return Decimal::ZERO;
        }
        let nb = dist_bp / self.bucket_bp;
        let buckets = match flow {
            Flow::Up => &self.buckets_up,
            Flow::Down => &self.buckets_down,
        };
        buckets.range(..nb).fold(Decimal::ZERO, |acc, (_, v)| {
            acc.checked_add(*v).unwrap_or(Decimal::MAX)
        })
    }

    /// G curve over the default 500bp range.
    fn curve(
        &self,
        up_curves: &[Vec<(Decimal, Decimal)>],
        dn_curves: &[Vec<(Decimal, Decimal)>],
    ) -> Option<Vec<CurveRow>> {
        self.curve_range(up_curves, dn_curves, DEFAULT_RANGE_BP)
    }

    fn curve_range(
        &self,
        up_curves: &[Vec<(Decimal, Decimal)>],
        dn_curves: &[Vec<(Decimal, Decimal)>],
        range_bp: i64,
    ) -> Option<Vec<CurveRow>> {
        if self.bucket_bp <= 0 || range_bp < 0 {
            return None;
        }
        let nb = range_bp / self.bucket_bp;
        let (mut cu_up, mut cu_dn, mut ce_up, mut ce_dn) =
            (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
        let mut rows = Vec::new();
        for k in 0..nb {
            let q_up = self.bucket(Flow::Up, k);
            let q_dn = self.bucket(Flow::Down, k);
            let lo = dec_i64(k.checked_mul(self.bucket_bp)?);
            let hi = dec_i64((k + 1).checked_mul(self.bucket_bp)?);
            let cum_depth_up = cum_depth_at(up_curves, hi)?;
            let cum_depth_dn = cum_depth_at(dn_curves, hi)?;
            let d_up = (cum_depth_up - cum_depth_at(up_curves, lo)?).max(Decimal::ZERO);
            let d_dn = (cum_depth_dn - cum_depth_at(dn_curves, lo)?).max(Decimal::ZERO);
            cu_up = add(cu_up, q_up)?;
            cu_dn = add(cu_dn, q_dn)?;
            // Bucket-midpoint fraction: (k + 0.5) * bucket_bp / 10_000.
            let mid_frac = dec_i64(2 * k + 1)
                .checked_mul(dec_i64(self.bucket_bp))?
                .checked_div(dec_i64(20_000))?;
            ce_up = add(ce_up, d_up.checked_mul(mid_frac)?)?;
            ce_dn = add(ce_dn, d_dn.checked_mul(mid_frac)?)?;
            rows.push(CurveRow {
                dist_bp: (k + 1) * self.bucket_bp,
                q_up,
                q_dn,
                depth_up: d_up,
                depth_dn: d_dn,
                g_up: if d_up > Decimal::ZERO {
                    Some(q_up.checked_div(d_up)?)
                } else {
                    None
                },
                g_dn: if d_dn > Decimal::ZERO {
                    Some(q_dn.checked_div(d_dn)?)
                } else {
                    None
                },
                cum_u_up: cu_up,
                cum_u_dn: cu_dn,
                cum_depth_up,
                cum_depth_dn,
                cum_econ_up: ce_up,
                cum_econ_dn: ce_dn,
            });
        }
        Some(rows)
    }
}

/// One G-curve row: per-bucket liquidation notional `q`, L2 depth in
/// the bucket, cascade gain `g = q / depth` (alpha = 1), and the
/// cumulative unlock / depth / economic-cost columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurveRow {
    pub dist_bp: i64,
    pub q_up: Decimal,
    pub q_dn: Decimal,
    pub depth_up: Decimal,
    pub depth_dn: Decimal,
    pub g_up: Option<Decimal>,
    pub g_dn: Option<Decimal>,
    pub cum_u_up: Decimal,
    pub cum_u_dn: Decimal,
    pub cum_depth_up: Decimal,
    pub cum_depth_dn: Decimal,
    pub cum_econ_up: Decimal,
    pub cum_econ_dn: Decimal,
}

/// Merged cumulative depth at `x_bp`: finest resolution accurate
/// near mid, coarsest reaches far. `curves` = per-resolution
/// `(dist_bp, cum_notional)` points. Piecewise-linear interpolation
/// per curve (an aggregated level's notional spreads across its
/// price interval instead of landing at the level price, which
/// otherwise creates fake empty buckets and absurd G between
/// coarse levels); the merge takes the max cumulative across
/// resolutions.
pub fn cum_depth_at(curves: &[Vec<(Decimal, Decimal)>], x_bp: Decimal) -> Option<Decimal> {
    let mut best = Decimal::ZERO;
    for pts in curves {
        let (mut prev_d, mut prev_c) = (Decimal::ZERO, Decimal::ZERO);
        let mut value = None;
        for &(d, c) in pts {
            if d >= x_bp {
                value = Some(if d <= prev_d {
                    c
                } else {
                    let frac = x_bp
                        .checked_sub(prev_d)?
                        .checked_div(d.checked_sub(prev_d)?)?;
                    add(prev_c, c.checked_sub(prev_c)?.checked_mul(frac)?)?
                });
                break;
            }
            prev_d = d;
            prev_c = c;
        }
        let value = value.unwrap_or(prev_c);
        if value > best {
            best = value;
        }
    }
    Some(best)
}

/// Cumulative depth curve `(dist_bp, cum_notional)` for one side of
/// an L2 book, reusing the orderbook aggregation prefix
/// ([`cumulative_curve_map`]) instead of re-walking levels here.
/// Distance is measured from `mark`.
pub fn depth_curve(
    book: &Orderbook<BTreeMap<Decimal, Decimal>>,
    side: Side,
    mark: Decimal,
) -> Option<Vec<(Decimal, Decimal)>> {
    if mark <= Decimal::ZERO {
        return None;
    }
    let map = match &side {
        Side::Bid => &book.bids,
        Side::Ask => &book.asks,
    };
    let mut out = Vec::new();
    for (px, cum) in cumulative_curve_map(map, side)? {
        let dist_bp = px
            .checked_sub(mark)?
            .abs()
            .checked_mul(dec_i64(10_000))?
            .checked_div(mark)?;
        out.push((dist_bp, cum.notional));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).expect("decimal")
    }
    fn pos(account: &str, side: PositionSide, notional: &str, liq: Option<&str>) -> LiqPosition {
        LiqPosition {
            account_id: account.into(),
            symbol: "BTC".into(),
            side,
            notional: d(notional),
            liq_price: liq.map(d),
        }
    }
    fn marks() -> BTreeMap<String, MarkInfo> {
        BTreeMap::from([(
            "BTC".to_string(),
            MarkInfo {
                mark: d("100"),
                oi_notional: d("1000000"),
            },
        )])
    }

    #[test]
    fn buckets_null_coverage_concentration() {
        // short liq 103 (+300bp -> Up 12), long liq 97 (-300bp -> Down 11),
        // null long; account 0xa also holds a second position.
        let ps = vec![
            pos("0xa", PositionSide::Short, "50000", Some("103")),
            pos("0xb", PositionSide::Long, "30000", Some("97")),
            pos("0xc", PositionSide::Long, "20000", None),
            pos("0xa", PositionSide::Long, "10000", Some("99")),
        ];
        let maps = LiquidationMap::build(&ps, &marks()).expect("build");
        let m = &maps["BTC"];
        assert_eq!(m.bucket(Flow::Up, 12), d("50000"));
        assert_eq!(m.bucket(Flow::Down, 11), d("30000"));
        assert_eq!(m.bucket(Flow::Down, 3), d("10000")); // -100bp: ceil(4)-1
        assert_eq!(m.null_long, d("20000"));
        assert_eq!(m.null_notional(), d("20000"));
        assert_eq!(m.sampled_long, d("60000"));
        assert_eq!(m.sampled_short, d("50000"));
        assert_eq!(m.coverage_short(), d("0.05"));
        assert_eq!(m.coverage_long(), d("0.06"));
        assert_eq!(m.coverage_total(), d("0.11"));
        assert_eq!(m.n_positions, 4);
        // gross 110k; 0xa = 60k top1, all three accounts top10 = 1.
        assert_eq!(m.top1_share, d("60000") / d("110000"));
        assert_eq!(m.top10_share, Decimal::ONE);
        assert_eq!(m.cum_unlock(Flow::Up, 500), d("50000"));
        assert_eq!(m.cum_unlock(Flow::Down, 500), d("40000"));
        assert_eq!(m.cum_unlock(Flow::Up, 200), Decimal::ZERO);
        assert_eq!(m.cum_unlock(Flow::Up, 24), Decimal::ZERO);
        assert_eq!(m.cum_unlock(Flow::Down, 0), Decimal::ZERO);
        assert_eq!(m.cum_unlock(Flow::Down, -500), Decimal::ZERO);
    }

    #[test]
    fn boundary_asymmetry_preserved() {
        // Exactly +500bp excluded from cum_unlock(Up,500);
        // exactly -500bp included in cum_unlock(Down,500).
        // Exactly +475bp excluded at 475; exactly -475bp included.
        let ps = vec![
            pos("0xa", PositionSide::Short, "100", Some("105")),
            pos("0xb", PositionSide::Long, "200", Some("95")),
            pos("0xc", PositionSide::Short, "400", Some("104.75")),
            pos("0xd", PositionSide::Long, "800", Some("95.25")),
        ];
        let maps = LiquidationMap::build(&ps, &marks()).expect("build");
        let m = &maps["BTC"];
        assert_eq!(m.bucket(Flow::Up, 20), d("100"));
        assert_eq!(m.bucket(Flow::Down, 19), d("200"));
        assert_eq!(m.bucket(Flow::Up, 19), d("400"));
        assert_eq!(m.bucket(Flow::Down, 18), d("800"));
        assert_eq!(m.cum_unlock(Flow::Up, 500), d("400"));
        assert_eq!(m.cum_unlock(Flow::Down, 500), d("1000"));
        assert_eq!(m.cum_unlock(Flow::Up, 475), Decimal::ZERO);
        assert_eq!(m.cum_unlock(Flow::Down, 475), d("800"));
    }

    #[test]
    fn flow_by_price_not_side_and_skip_rules() {
        let ps = vec![
            // anomalous long, liq above mark -> Up bucket, sampled long
            pos("0xa", PositionSide::Long, "1000", Some("101")),
            // non-positive liq -> null short
            pos("0xb", PositionSide::Short, "2000", Some("0")),
            // skipped: notional 0, unknown symbol
            pos("0xc", PositionSide::Long, "0", Some("99")),
            LiqPosition {
                symbol: "DOGE".into(),
                ..pos("0xd", PositionSide::Long, "9999", Some("1"))
            },
        ];
        let maps = LiquidationMap::build(&ps, &marks()).expect("build");
        let m = &maps["BTC"];
        assert_eq!(m.bucket(Flow::Up, 4), d("1000"));
        assert_eq!(m.null_short, d("2000"));
        assert_eq!(m.n_positions, 2);
        assert!(!maps.contains_key("DOGE"));
        // mark <= 0 skips the symbol entirely
        let bad = BTreeMap::from([(
            "BTC".to_string(),
            MarkInfo {
                mark: Decimal::ZERO,
                oi_notional: d("1"),
            },
        )]);
        assert!(LiquidationMap::build(&ps, &bad).expect("build").is_empty());
        assert!(LiquidationMap::build_with_bucket_bp(&ps, &marks(), 0).is_none());
    }

    #[test]
    fn depth_merge_takes_max_cumulative() {
        let fine = vec![(d("10"), d("100")), (d("20"), d("150"))];
        let coarse = vec![(d("100"), d("1000")), (d("500"), d("5000"))];
        // fine interp at 15 = 125; coarse interp at 15 = 150 -> max 150
        assert_eq!(
            cum_depth_at(&[fine.clone(), coarse.clone()], d("15")),
            Some(d("150"))
        );
        assert_eq!(cum_depth_at(&[fine, coarse], d("500")), Some(d("5000")));
        assert_eq!(cum_depth_at(&[], d("500")), Some(Decimal::ZERO));
    }

    #[test]
    fn g_is_q_over_depth() {
        let ps = vec![pos("0xa", PositionSide::Short, "14000000", Some("103.1"))];
        let maps = LiquidationMap::build(&ps, &marks()).expect("build");
        let up = vec![vec![(d("300"), Decimal::ZERO), (d("325"), d("6400000"))]];
        let rows = maps["BTC"].curve(&up, &[]).expect("curve");
        assert_eq!(rows.len(), 20);
        let r = rows.iter().find(|r| r.dist_bp == 325).expect("row");
        assert_eq!(r.q_up, d("14000000"));
        assert_eq!(r.depth_up, d("6400000"));
        assert_eq!(r.g_up, Some(d("2.1875"))); // 14 / 6.4
        assert_eq!(r.g_dn, None);
        assert_eq!(r.cum_u_up, d("14000000"));
    }

    #[test]
    fn depth_curve_reuses_cumulative_prefix() {
        let mut book = Orderbook::new();
        book.update_ask(d("101"), d("2")); // +100bp, cum notional 202
        book.update_ask(d("102"), d("1")); // +200bp, cum notional 304
        book.update_bid(d("99"), d("3")); // -100bp, cum notional 297
        let up = depth_curve(&book, Side::Ask, d("100")).expect("up");
        assert_eq!(up, vec![(d("100"), d("202")), (d("200"), d("304"))]);
        let dn = depth_curve(&book, Side::Bid, d("100")).expect("dn");
        assert_eq!(dn, vec![(d("100"), d("297"))]);
        // agrees with aggregation cumulative_within_bp at the bound
        let within = book.cumulative_within_bp(Side::Ask, 200).expect("within");
        assert_eq!(within.notional, up[1].1);
        assert!(depth_curve(&book, Side::Ask, Decimal::ZERO).is_none());
    }
}
