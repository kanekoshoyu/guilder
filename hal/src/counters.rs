/// Aggregate stream counters: one row per data-flow arrow, so a silent
/// feed is visible as numbers that stop moving. Components also keep
/// their own counts; a pipeline folds component outcomes into this
/// aggregate (or reads the component counts directly).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamCounters {
    pub received: u64,
    pub deduped: u64,
    pub gaps: u64,
    pub resyncs: u64,
    pub dropped: u64,
    pub stale: u64,
}

impl StreamCounters {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_received(&mut self) {
        self.received += 1;
    }

    pub fn record_deduped(&mut self) {
        self.deduped += 1;
    }

    pub fn record_gap(&mut self) {
        self.gaps += 1;
    }

    pub fn record_resync(&mut self) {
        self.resyncs += 1;
    }

    pub fn record_dropped(&mut self) {
        self.dropped += 1;
    }

    pub fn record_stale(&mut self) {
        self.stale += 1;
    }

    /// Fold another counter set in (e.g. one per stream into a venue total).
    pub fn absorb(&mut self, other: &StreamCounters) {
        self.received += other.received;
        self.deduped += other.deduped;
        self.gaps += other.gaps;
        self.resyncs += other.resyncs;
        self.dropped += other.dropped;
        self.stale += other.stale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_record_and_absorb() {
        let mut a = StreamCounters::new();
        a.record_received();
        a.record_received();
        a.record_deduped();
        a.record_gap();
        a.record_resync();
        a.record_dropped();
        a.record_stale();
        assert_eq!(
            a,
            StreamCounters {
                received: 2,
                deduped: 1,
                gaps: 1,
                resyncs: 1,
                dropped: 1,
                stale: 1
            }
        );
        let mut total = StreamCounters::new();
        total.absorb(&a);
        total.absorb(&a);
        assert_eq!(total.received, 4);
        assert_eq!(total.stale, 2);
    }
}
