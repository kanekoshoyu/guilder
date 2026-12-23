use crate::MiddlewareConfigError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartbeatStatus {
    /// No heartbeat seen yet: not alive, not proven dead — not ready.
    NeverSeen,
    /// Heartbeat and data both within the stale window.
    Alive {
        heartbeat_age_ms: i64,
        data_age_ms: Option<i64>,
    },
    /// Heartbeat fresh but no data inside the window: market is quiet,
    /// connection is fine. Do not reconnect on quiet.
    Quiet {
        heartbeat_age_ms: i64,
        data_age_ms: Option<i64>,
    },
    /// Heartbeat itself is stale: connection presumed dead, resync /
    /// reconnect territory. Counted once per stale episode.
    Dead { heartbeat_age_ms: i64 },
}

/// Stale-after monitor distinguishing a dead connection (heartbeat stale)
/// from a quiet market (heartbeat fresh, data stale). Clock-free: the
/// caller supplies `now_ms` (receive time), so tests are deterministic.
#[derive(Debug, Clone)]
pub struct HeartbeatMonitor {
    stale_after_ms: i64,
    last_heartbeat_ms: Option<i64>,
    last_data_ms: Option<i64>,
    in_stale_episode: bool,
    stale_episodes: u64,
    out_of_order: u64,
}

impl HeartbeatMonitor {
    pub fn new(stale_after_ms: i64) -> Result<Self, MiddlewareConfigError> {
        if stale_after_ms <= 0 {
            return Err(MiddlewareConfigError::HeartbeatStaleAfterNotPositive(
                stale_after_ms,
            ));
        }
        Ok(Self {
            stale_after_ms,
            last_heartbeat_ms: None,
            last_data_ms: None,
            in_stale_episode: false,
            stale_episodes: 0,
            out_of_order: 0,
        })
    }

    pub fn on_heartbeat(&mut self, receive_ts_ms: i64) {
        match self.last_heartbeat_ms {
            Some(last) if receive_ts_ms < last => self.out_of_order += 1,
            _ => {
                self.last_heartbeat_ms = Some(receive_ts_ms);
                self.in_stale_episode = false;
            }
        }
    }

    pub fn on_data(&mut self, receive_ts_ms: i64) {
        match self.last_data_ms {
            Some(last) if receive_ts_ms < last => self.out_of_order += 1,
            _ => self.last_data_ms = Some(receive_ts_ms),
        }
    }

    pub fn check(&mut self, now_ms: i64) -> HeartbeatStatus {
        let Some(last_hb) = self.last_heartbeat_ms else {
            return HeartbeatStatus::NeverSeen;
        };
        let heartbeat_age_ms = now_ms.saturating_sub(last_hb);
        if heartbeat_age_ms > self.stale_after_ms {
            if !self.in_stale_episode {
                self.in_stale_episode = true;
                self.stale_episodes += 1;
            }
            return HeartbeatStatus::Dead { heartbeat_age_ms };
        }
        let data_age_ms = self.last_data_ms.map(|d| now_ms.saturating_sub(d));
        match data_age_ms {
            Some(age) if age <= self.stale_after_ms => HeartbeatStatus::Alive {
                heartbeat_age_ms,
                data_age_ms,
            },
            _ => HeartbeatStatus::Quiet {
                heartbeat_age_ms,
                data_age_ms,
            },
        }
    }

    pub fn stale_after_ms(&self) -> i64 {
        self.stale_after_ms
    }

    /// Number of times the monitor entered `Dead` (episodes, not checks).
    pub fn stale_episodes(&self) -> u64 {
        self.stale_episodes
    }

    /// Heartbeats/data stamped before the last seen stamp (ignored).
    pub fn out_of_order(&self) -> u64 {
        self.out_of_order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_seen_is_not_alive() {
        let mut m = HeartbeatMonitor::new(5_000).unwrap();
        assert_eq!(m.check(10_000), HeartbeatStatus::NeverSeen);
    }

    #[test]
    fn alive_quiet_dead_are_distinct() {
        let mut m = HeartbeatMonitor::new(5_000).unwrap();
        m.on_heartbeat(1_000);
        m.on_data(1_000);
        assert_eq!(
            m.check(2_000),
            HeartbeatStatus::Alive {
                heartbeat_age_ms: 1_000,
                data_age_ms: Some(1_000)
            }
        );
        // Heartbeat keeps beating, data stops: quiet, not dead.
        m.on_heartbeat(9_000);
        assert_eq!(
            m.check(9_500),
            HeartbeatStatus::Quiet {
                heartbeat_age_ms: 500,
                data_age_ms: Some(8_500)
            }
        );
        // Heartbeat stops too: dead.
        assert_eq!(
            m.check(14_001),
            HeartbeatStatus::Dead {
                heartbeat_age_ms: 5_001
            }
        );
    }

    #[test]
    fn stale_counted_once_per_episode_and_boundary_is_not_stale() {
        let mut m = HeartbeatMonitor::new(5_000).unwrap();
        m.on_heartbeat(0);
        // Exactly stale_after: still within window.
        assert!(matches!(m.check(5_000), HeartbeatStatus::Quiet { .. }));
        assert_eq!(m.stale_episodes(), 0);
        assert!(matches!(m.check(5_001), HeartbeatStatus::Dead { .. }));
        assert!(matches!(m.check(9_000), HeartbeatStatus::Dead { .. }));
        assert_eq!(m.stale_episodes(), 1);
        // Recovery, then a second death: second episode.
        m.on_heartbeat(10_000);
        assert!(matches!(m.check(10_100), HeartbeatStatus::Quiet { .. }));
        assert!(matches!(m.check(15_001), HeartbeatStatus::Dead { .. }));
        assert_eq!(m.stale_episodes(), 2);
    }

    #[test]
    fn out_of_order_stamps_ignored_and_counted() {
        let mut m = HeartbeatMonitor::new(5_000).unwrap();
        m.on_heartbeat(10_000);
        m.on_heartbeat(9_000);
        assert_eq!(m.out_of_order(), 1);
        assert_eq!(
            m.check(10_500),
            HeartbeatStatus::Quiet {
                heartbeat_age_ms: 500,
                data_age_ms: None
            }
        );
    }

    #[test]
    fn invalid_stale_after_is_err() {
        assert_eq!(
            HeartbeatMonitor::new(0).unwrap_err(),
            MiddlewareConfigError::HeartbeatStaleAfterNotPositive(0)
        );
    }
}
