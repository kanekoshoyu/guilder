use crate::ResyncReason;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResyncState {
    /// Initial state: no data is live until the first snapshot lands.
    SnapshotFirst,
    Live,
    Resyncing { reason: ResyncReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResyncError {
    /// Snapshot applied while already Live: unexpected, fail closed
    /// instead of silently re-baselining a healthy stream.
    SnapshotWhileLive { generation: u64 },
}

impl fmt::Display for ResyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SnapshotWhileLive { generation } => {
                write!(f, "snapshot applied while Live at generation {generation}")
            }
        }
    }
}

impl std::error::Error for ResyncError {}

/// Snapshot-first resync state machine:
/// `SnapshotFirst -> Live -> Resyncing -> Live`, with `generation`
/// incremented on every entry into Live. Consumers tag data with the
/// generation so pre-resync data can never mix with post-resync data.
#[derive(Debug, Clone)]
pub struct ResyncStateMachine {
    state: ResyncState,
    generation: u64,
    resyncs: u64,
    suppressed_requests: u64,
}

impl Default for ResyncStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl ResyncStateMachine {
    pub fn new() -> Self {
        Self {
            state: ResyncState::SnapshotFirst,
            generation: 0,
            resyncs: 0,
            suppressed_requests: 0,
        }
    }

    /// A snapshot has been applied: enter Live under a new generation.
    /// Returns the new generation. From `Resyncing` this also counts one
    /// completed resync; the initial snapshot does not.
    pub fn on_snapshot_applied(&mut self) -> Result<u64, ResyncError> {
        match self.state {
            ResyncState::Live => Err(ResyncError::SnapshotWhileLive {
                generation: self.generation,
            }),
            ResyncState::SnapshotFirst => {
                self.generation += 1;
                self.state = ResyncState::Live;
                Ok(self.generation)
            }
            ResyncState::Resyncing { .. } => {
                self.generation += 1;
                self.resyncs += 1;
                self.state = ResyncState::Live;
                Ok(self.generation)
            }
        }
    }

    /// Ask for a resync. From Live this enters `Resyncing{reason}`.
    /// While already resyncing (or still snapshot-first) the first reason
    /// stands and the extra request is counted as suppressed — one
    /// snapshot fetch per episode, never a stampede.
    pub fn request_resync(&mut self, reason: ResyncReason) -> ResyncState {
        match self.state {
            ResyncState::Live => {
                self.state = ResyncState::Resyncing { reason };
            }
            ResyncState::SnapshotFirst | ResyncState::Resyncing { .. } => {
                self.suppressed_requests += 1;
            }
        }
        self.state
    }

    pub fn state(&self) -> ResyncState {
        self.state
    }

    pub fn is_live(&self) -> bool {
        matches!(self.state, ResyncState::Live)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Completed resyncs (Resyncing -> Live transitions).
    pub fn resyncs(&self) -> u64 {
        self.resyncs
    }

    pub fn suppressed_requests(&self) -> u64 {
        self.suppressed_requests
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_first_then_live_generation_one() {
        let mut sm = ResyncStateMachine::new();
        assert_eq!(sm.state(), ResyncState::SnapshotFirst);
        assert!(!sm.is_live());
        assert_eq!(sm.generation(), 0);
        assert_eq!(sm.on_snapshot_applied(), Ok(1));
        assert!(sm.is_live());
        assert_eq!(sm.resyncs(), 0);
    }

    #[test]
    fn gap_resync_cycle_increments_generation_and_counts() {
        let mut sm = ResyncStateMachine::new();
        sm.on_snapshot_applied().unwrap();
        assert_eq!(
            sm.request_resync(ResyncReason::Gap),
            ResyncState::Resyncing {
                reason: ResyncReason::Gap
            }
        );
        assert!(!sm.is_live());
        assert_eq!(sm.on_snapshot_applied(), Ok(2));
        assert!(sm.is_live());
        assert_eq!(sm.resyncs(), 1);

        sm.request_resync(ResyncReason::Stale);
        assert_eq!(sm.on_snapshot_applied(), Ok(3));
        assert_eq!(sm.resyncs(), 2);
    }

    #[test]
    fn duplicate_requests_suppressed_first_reason_stands() {
        let mut sm = ResyncStateMachine::new();
        // Still snapshot-first: nothing to resync yet.
        sm.request_resync(ResyncReason::Reconnect);
        assert_eq!(sm.state(), ResyncState::SnapshotFirst);
        assert_eq!(sm.suppressed_requests(), 1);

        sm.on_snapshot_applied().unwrap();
        sm.request_resync(ResyncReason::Gap);
        assert_eq!(
            sm.request_resync(ResyncReason::Stale),
            ResyncState::Resyncing {
                reason: ResyncReason::Gap
            }
        );
        assert_eq!(sm.suppressed_requests(), 2);
    }

    #[test]
    fn snapshot_while_live_is_err_and_state_unchanged() {
        let mut sm = ResyncStateMachine::new();
        sm.on_snapshot_applied().unwrap();
        assert_eq!(
            sm.on_snapshot_applied(),
            Err(ResyncError::SnapshotWhileLive { generation: 1 })
        );
        assert!(sm.is_live());
        assert_eq!(sm.generation(), 1);
    }
}
