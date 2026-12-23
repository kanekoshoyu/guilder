//! ABS-10: core logical streams — envelope + timestamp-presence completeness.
//!
//! No strategy logic lives here. [`LogicalEnvelope`] is the one wrapper
//! every logical stream item travels in; [`completeness`] answers the
//! warmup validity question (ABS-4) from timestamp presence only — no
//! invented proxy metric, no statistics over values.

use std::collections::BTreeSet;

/// One item on a logical stream, with its ordering and timing identity.
///
/// `generation` increments on every resync (snapshot-first -> live ->
/// resyncing -> live); consumers must not splice items across generations.
/// `sequence` is monotonic within a generation. Both timestamps are kept:
/// `exchange_ts_ms` is when the venue says it happened,
/// `receive_ts_ms` is when we saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogicalEnvelope<T> {
    pub generation: i64,
    pub sequence: i64,
    pub exchange_ts_ms: i64,
    pub receive_ts_ms: i64,
    pub payload: T,
}

impl<T> LogicalEnvelope<T> {
    pub fn new(
        generation: i64,
        sequence: i64,
        exchange_ts_ms: i64,
        receive_ts_ms: i64,
        payload: T,
    ) -> Self {
        Self {
            generation,
            sequence,
            exchange_ts_ms,
            receive_ts_ms,
            payload,
        }
    }

    /// Transform the payload, preserving generation/sequence/timestamps.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> LogicalEnvelope<U> {
        LogicalEnvelope {
            generation: self.generation,
            sequence: self.sequence,
            exchange_ts_ms: self.exchange_ts_ms,
            receive_ts_ms: self.receive_ts_ms,
            payload: f(self.payload),
        }
    }
}

/// A contiguous run of missing expected timestamps, inclusive both ends.
/// Mirrors the `MissingRange` shape in the warmup interface (ABS-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingRange {
    pub from_ts_ms: i64,
    pub to_ts_ms: i64,
}

/// Result of a timestamp-presence completeness check.
///
/// `percent` is `100.0 * present_expected / expected` in `0.0..=100.0`
/// (the warmup interface carries it as `Decimal`; core stays dependency
/// free here and the caller converts). `complete` is exactly
/// `missing_count == 0` — never a threshold on `percent`.
#[derive(Clone, Debug, PartialEq)]
pub struct Completeness {
    pub complete: bool,
    pub percent: f64,
    pub missing_count: usize,
    pub missing_ranges: Vec<MissingRange>,
}

/// Completeness of `present_ts` against the `expected_ts` universe,
/// by timestamp presence only.
///
/// Semantics (zero false positives / zero false negatives):
/// - The universe is the set of `expected_ts` (duplicates collapse,
///   order irrelevant). A timestamp is present iff it appears in
///   `present_ts` (duplicates/order irrelevant).
/// - Extra present timestamps outside the universe are ignored: they
///   cannot mask a missing expected timestamp or push percent past 100.
/// - Missing timestamps that are adjacent *in the expected sequence*
///   coalesce into one [`MissingRange`] from first to last, whatever the
///   spacing between expected timestamps is.
/// - Empty universe: vacuously `complete`, `percent = 100.0`, no ranges.
pub fn completeness(expected_ts: &[i64], present_ts: &[i64]) -> Completeness {
    let expected: Vec<i64> = expected_ts.iter().copied().collect::<BTreeSet<_>>().into_iter().collect();
    let present: BTreeSet<i64> = present_ts.iter().copied().collect();

    let mut missing_ranges: Vec<MissingRange> = Vec::new();
    let mut missing_count = 0usize;
    // Previous expected timestamp was missing and its range is still open.
    let mut open_range = false;
    for ts in &expected {
        if present.contains(ts) {
            open_range = false;
        } else {
            missing_count += 1;
            if open_range {
                if let Some(last) = missing_ranges.last_mut() {
                    last.to_ts_ms = *ts;
                }
            } else {
                missing_ranges.push(MissingRange {
                    from_ts_ms: *ts,
                    to_ts_ms: *ts,
                });
                open_range = true;
            }
        }
    }

    let percent = if expected.is_empty() {
        100.0
    } else {
        100.0 * (expected.len() - missing_count) as f64 / expected.len() as f64
    };

    Completeness {
        complete: missing_count == 0,
        percent,
        missing_count,
        missing_ranges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(from_ts_ms: i64, to_ts_ms: i64) -> MissingRange {
        MissingRange { from_ts_ms, to_ts_ms }
    }

    #[test]
    fn envelope_carries_identity_and_maps_payload() {
        let env = LogicalEnvelope::new(3, 42, 1_000, 1_005, "btc");
        let mapped = env.map(|p| p.len());
        assert_eq!(mapped, LogicalEnvelope::new(3, 42, 1_000, 1_005, 3));
    }

    #[test]
    fn complete_fixture_is_complete_100_no_ranges() {
        let expected: Vec<i64> = (0..10).map(|i| i * 60_000).collect();
        let c = completeness(&expected, &expected);
        assert!(c.complete);
        assert_eq!(c.percent, 100.0);
        assert_eq!(c.missing_count, 0);
        assert!(c.missing_ranges.is_empty());
    }

    #[test]
    fn missing_middle_coalesces_adjacent_expected_into_one_range() {
        // Expected every 60s; 120s,180s,240s missing -> ONE range.
        let expected = [0, 60, 120, 180, 240, 300];
        let present = [0, 60, 300];
        let c = completeness(&expected, &present);
        assert!(!c.complete);
        assert_eq!(c.missing_count, 3);
        assert_eq!(c.missing_ranges, vec![range(120, 240)]);
        assert_eq!(c.percent, 50.0);
    }

    #[test]
    fn separated_gaps_are_separate_ranges_including_boundaries() {
        let expected = [0, 10, 20, 30, 40, 50];
        let present = [10, 30]; // missing head, middle, tail run
        let c = completeness(&expected, &present);
        assert!(!c.complete);
        assert_eq!(c.missing_count, 4);
        assert_eq!(
            c.missing_ranges,
            vec![range(0, 0), range(20, 20), range(40, 50)]
        );
    }

    #[test]
    fn all_missing_is_one_range_zero_percent() {
        let c = completeness(&[5, 15, 25], &[]);
        assert!(!c.complete);
        assert_eq!(c.percent, 0.0);
        assert_eq!(c.missing_count, 3);
        assert_eq!(c.missing_ranges, vec![range(5, 25)]);
    }

    #[test]
    fn duplicates_and_unsorted_input_do_not_change_the_answer() {
        let expected = [300, 0, 60, 60, 120, 180, 240, 0];
        let present = [300, 300, 60, 0];
        let c = completeness(&expected, &present);
        assert!(!c.complete);
        assert_eq!(c.missing_count, 3);
        assert_eq!(c.missing_ranges, vec![range(120, 240)]);
        assert_eq!(c.percent, 50.0);
    }

    #[test]
    fn extra_present_outside_universe_cannot_mask_missing_or_inflate() {
        // Zero false positives: extras never turn incomplete into complete.
        let c = completeness(&[0, 60, 120], &[0, 60, 61, 62, 999_999]);
        assert!(!c.complete);
        assert_eq!(c.missing_ranges, vec![range(120, 120)]);
        assert!(c.percent < 100.0);
        // And a complete set with extras stays exactly 100, not above.
        let c = completeness(&[0, 60], &[0, 60, 61, 62]);
        assert!(c.complete);
        assert_eq!(c.percent, 100.0);
    }

    #[test]
    fn empty_universe_is_vacuously_complete() {
        let c = completeness(&[], &[1, 2, 3]);
        assert!(c.complete);
        assert_eq!(c.percent, 100.0);
        assert_eq!(c.missing_count, 0);
        assert!(c.missing_ranges.is_empty());
    }

    #[test]
    fn irregular_spacing_coalesces_by_expected_adjacency_not_step() {
        // Gaps of 1, 999, 1: adjacency in the expected sequence decides.
        let expected = [0, 1, 1_000, 1_001, 5_000];
        let present = [0, 5_000];
        let c = completeness(&expected, &present);
        assert_eq!(c.missing_ranges, vec![range(1, 1_001)]);
        assert_eq!(c.missing_count, 3);
    }

    /// Exhaustive zero-FP/FN fixture: every subset of a 6-timestamp
    /// universe as `present`, checked against a brute-force oracle.
    #[test]
    fn exhaustive_subsets_zero_false_positive_false_negative() {
        let expected: Vec<i64> = (0..6).map(|i| i * 60_000).collect();
        for mask in 0..(1u32 << expected.len()) {
            let present: Vec<i64> = expected
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, ts)| *ts)
                .collect();
            let c = completeness(&expected, &present);
            let oracle_missing: Vec<i64> = expected
                .iter()
                .filter(|ts| !present.contains(ts))
                .copied()
                .collect();
            assert_eq!(c.complete, oracle_missing.is_empty(), "mask {mask:b}");
            assert_eq!(c.missing_count, oracle_missing.len(), "mask {mask:b}");
            // Ranges must cover exactly the oracle missing set, in order.
            let covered: Vec<i64> = expected
                .iter()
                .copied()
                .filter(|ts| {
                    c.missing_ranges
                        .iter()
                        .any(|r| r.from_ts_ms <= *ts && *ts <= r.to_ts_ms)
                })
                .collect();
            assert_eq!(covered, oracle_missing, "mask {mask:b}");
            let oracle_percent =
                100.0 * present.len() as f64 / expected.len() as f64;
            assert_eq!(c.percent, oracle_percent, "mask {mask:b}");
        }
    }
}
