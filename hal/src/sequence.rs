use crate::ResyncReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceOutcome {
    /// First sequence after construction or a snapshot baseline.
    First { sequence: i64 },
    /// Exactly `last + 1`.
    InOrder { sequence: i64 },
    /// At or behind the last accepted sequence: duplicate / replay.
    DuplicateOrOld { last: i64, got: i64 },
    /// Ahead of `last + 1`: messages were missed. The tracker does NOT
    /// advance — it stays fail-closed until [`SequenceTracker::on_snapshot`]
    /// re-baselines it, so a gap can never be silently papered over.
    Gap {
        expected: i64,
        got: i64,
        missing: i64,
    },
}

impl SequenceOutcome {
    /// `Some(ResyncReason::Gap)` exactly when this outcome demands a resync.
    pub fn resync_reason(&self) -> Option<ResyncReason> {
        match self {
            SequenceOutcome::Gap { .. } => Some(ResyncReason::Gap),
            _ => None,
        }
    }
}

/// Per-stream sequence tracker: gap detection only, no reordering buffer
/// (reordering policy is a venue config mode, not middleware folklore).
#[derive(Debug, Clone, Default)]
pub struct SequenceTracker {
    last: Option<i64>,
    gaps: u64,
    missing_total: i64,
    duplicates_or_old: u64,
}

impl SequenceTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, sequence: i64) -> SequenceOutcome {
        match self.last {
            None => {
                self.last = Some(sequence);
                SequenceOutcome::First { sequence }
            }
            Some(last) if sequence == last + 1 => {
                self.last = Some(sequence);
                SequenceOutcome::InOrder { sequence }
            }
            Some(last) if sequence <= last => {
                self.duplicates_or_old += 1;
                SequenceOutcome::DuplicateOrOld {
                    last,
                    got: sequence,
                }
            }
            Some(last) => {
                let expected = last + 1;
                let missing = sequence - expected;
                self.gaps += 1;
                self.missing_total += missing;
                SequenceOutcome::Gap {
                    expected,
                    got: sequence,
                    missing,
                }
            }
        }
    }

    /// Observe an abstraction L2 update by its sequence — the existing
    /// `guilder-abstraction` type that already carries one.
    pub fn observe_l2_update(
        &mut self,
        update: &guilder_abstraction::L2Update,
    ) -> SequenceOutcome {
        self.observe(update.sequence)
    }

    /// Re-baseline from a snapshot: the next expected sequence is
    /// `snapshot_sequence + 1`. This is the only way out of a gap.
    pub fn on_snapshot(&mut self, snapshot_sequence: i64) {
        self.last = Some(snapshot_sequence);
    }

    /// Forget all state (e.g. fresh subscription, snapshot-first again).
    pub fn reset(&mut self) {
        self.last = None;
    }

    pub fn last(&self) -> Option<i64> {
        self.last
    }

    pub fn gaps(&self) -> u64 {
        self.gaps
    }

    pub fn missing_total(&self) -> i64 {
        self.missing_total
    }

    pub fn duplicates_or_old(&self) -> u64 {
        self.duplicates_or_old
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_then_in_order() {
        let mut t = SequenceTracker::new();
        assert_eq!(t.observe(10), SequenceOutcome::First { sequence: 10 });
        assert_eq!(t.observe(11), SequenceOutcome::InOrder { sequence: 11 });
        assert_eq!(t.last(), Some(11));
        assert_eq!(t.gaps(), 0);
    }

    #[test]
    fn gap_detected_counted_and_tracker_does_not_advance() {
        let mut t = SequenceTracker::new();
        t.observe(10);
        let out = t.observe(14);
        assert_eq!(
            out,
            SequenceOutcome::Gap {
                expected: 11,
                got: 14,
                missing: 3
            }
        );
        assert_eq!(out.resync_reason(), Some(ResyncReason::Gap));
        assert_eq!(t.gaps(), 1);
        assert_eq!(t.missing_total(), 3);
        // Still fail-closed: the same jump gaps again until a snapshot.
        assert!(matches!(t.observe(14), SequenceOutcome::Gap { .. }));
        assert_eq!(t.last(), Some(10));
        t.on_snapshot(14);
        assert_eq!(t.observe(15), SequenceOutcome::InOrder { sequence: 15 });
    }

    #[test]
    fn duplicate_and_old_counted_not_advanced() {
        let mut t = SequenceTracker::new();
        t.observe(10);
        t.observe(11);
        assert_eq!(
            t.observe(11),
            SequenceOutcome::DuplicateOrOld { last: 11, got: 11 }
        );
        assert_eq!(
            t.observe(5),
            SequenceOutcome::DuplicateOrOld { last: 11, got: 5 }
        );
        assert_eq!(t.duplicates_or_old(), 2);
        assert_eq!(t.observe(12), SequenceOutcome::InOrder { sequence: 12 });
    }

    #[test]
    fn reset_returns_to_first() {
        let mut t = SequenceTracker::new();
        t.observe(10);
        t.reset();
        assert_eq!(t.observe(99), SequenceOutcome::First { sequence: 99 });
    }

    #[test]
    fn l2_update_sequence_feeds_tracker() {
        let mut t = SequenceTracker::new();
        let upd = |sequence: i64| guilder_abstraction::L2Update {
            symbol: "BTC".to_string(),
            price: Default::default(),
            volume: Default::default(),
            side: guilder_abstraction::Side::Bid,
            sequence,
        };
        assert_eq!(
            t.observe_l2_update(&upd(1)),
            SequenceOutcome::First { sequence: 1 }
        );
        assert!(matches!(
            t.observe_l2_update(&upd(3)),
            SequenceOutcome::Gap { missing: 1, .. }
        ));
    }

}
