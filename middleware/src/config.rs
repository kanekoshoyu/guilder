use crate::{BackpressurePolicy, BoundedQueue, HeartbeatMonitor, ReconnectPolicy};
use std::fmt;

/// Per-venue middleware config modes. Constructed only through
/// [`MiddlewareConfig::new`], which validates every field: invalid config is an
/// `Err` at boot. There is deliberately no `Default` impl and no
/// synthesized fallback value for any field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiddlewareConfig {
    heartbeat_stale_after_ms: i64,
    reconnect_delays_ms: Vec<i64>,
    queue_capacity: usize,
    backpressure: BackpressurePolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MiddlewareConfigError {
    /// `heartbeat_stale_after_ms` must be > 0.
    HeartbeatStaleAfterNotPositive(i64),
    /// `reconnect_delays_ms` must name at least one delay.
    ReconnectDelaysEmpty,
    /// Every reconnect delay must be >= 0 (0 = retry immediately).
    ReconnectDelayNegative(i64),
    /// `queue_capacity` must be > 0.
    QueueCapacityZero,
    /// A bounded structure capacity must be > 0.
    CapacityZero(&'static str),
}

impl fmt::Display for MiddlewareConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HeartbeatStaleAfterNotPositive(v) => {
                write!(f, "heartbeat_stale_after_ms must be > 0, got {v}")
            }
            Self::ReconnectDelaysEmpty => {
                write!(f, "reconnect_delays_ms must not be empty")
            }
            Self::ReconnectDelayNegative(v) => {
                write!(f, "reconnect delay must be >= 0, got {v}")
            }
            Self::QueueCapacityZero => write!(f, "queue_capacity must be > 0"),
            Self::CapacityZero(what) => write!(f, "{what} capacity must be > 0"),
        }
    }
}

impl std::error::Error for MiddlewareConfigError {}

impl MiddlewareConfig {
    pub fn new(
        heartbeat_stale_after_ms: i64,
        reconnect_delays_ms: Vec<i64>,
        queue_capacity: usize,
        backpressure: BackpressurePolicy,
    ) -> Result<Self, MiddlewareConfigError> {
        if heartbeat_stale_after_ms <= 0 {
            return Err(MiddlewareConfigError::HeartbeatStaleAfterNotPositive(
                heartbeat_stale_after_ms,
            ));
        }
        if reconnect_delays_ms.is_empty() {
            return Err(MiddlewareConfigError::ReconnectDelaysEmpty);
        }
        if let Some(&bad) = reconnect_delays_ms.iter().find(|&&d| d < 0) {
            return Err(MiddlewareConfigError::ReconnectDelayNegative(bad));
        }
        if queue_capacity == 0 {
            return Err(MiddlewareConfigError::QueueCapacityZero);
        }
        Ok(Self {
            heartbeat_stale_after_ms,
            reconnect_delays_ms,
            queue_capacity,
            backpressure,
        })
    }

    pub fn heartbeat_stale_after_ms(&self) -> i64 {
        self.heartbeat_stale_after_ms
    }

    pub fn reconnect_delays_ms(&self) -> &[i64] {
        &self.reconnect_delays_ms
    }

    pub fn queue_capacity(&self) -> usize {
        self.queue_capacity
    }

    pub fn backpressure(&self) -> BackpressurePolicy {
        self.backpressure
    }

    /// Middleware instances wired from this config, so a venue declares
    /// modes once and every component agrees with them.
    pub fn heartbeat_monitor(&self) -> HeartbeatMonitor {
        // Validated > 0 in `new`, so construction cannot fail.
        HeartbeatMonitor::new(self.heartbeat_stale_after_ms)
            .expect("heartbeat_stale_after_ms validated in MiddlewareConfig::new")
    }

    pub fn reconnect_policy(&self) -> ReconnectPolicy {
        ReconnectPolicy::new(self.reconnect_delays_ms.clone())
            .expect("reconnect_delays_ms validated in MiddlewareConfig::new")
    }

    pub fn bounded_queue<T>(&self) -> BoundedQueue<T> {
        BoundedQueue::new(self.queue_capacity, self.backpressure)
            .expect("queue_capacity validated in MiddlewareConfig::new")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Result<MiddlewareConfig, MiddlewareConfigError> {
        MiddlewareConfig::new(5_000, vec![100, 500, 2_000], 64, BackpressurePolicy::Coalescible)
    }

    #[test]
    fn valid_config_round_trips_and_wires_middleware() {
        let cfg = valid().unwrap();
        assert_eq!(cfg.heartbeat_stale_after_ms(), 5_000);
        assert_eq!(cfg.reconnect_delays_ms(), &[100, 500, 2_000]);
        assert_eq!(cfg.queue_capacity(), 64);
        assert_eq!(cfg.backpressure(), BackpressurePolicy::Coalescible);
        assert_eq!(cfg.heartbeat_monitor().stale_after_ms(), 5_000);
        assert_eq!(cfg.reconnect_policy().schedule(), &[100, 500, 2_000]);
        let q: BoundedQueue<u8> = cfg.bounded_queue();
        assert_eq!(q.capacity(), 64);
        assert_eq!(q.policy(), BackpressurePolicy::Coalescible);
    }

    #[test]
    fn invalid_config_is_err_never_defaulted() {
        assert_eq!(
            MiddlewareConfig::new(0, vec![100], 1, BackpressurePolicy::Lossless),
            Err(MiddlewareConfigError::HeartbeatStaleAfterNotPositive(0))
        );
        assert_eq!(
            MiddlewareConfig::new(-1, vec![100], 1, BackpressurePolicy::Lossless),
            Err(MiddlewareConfigError::HeartbeatStaleAfterNotPositive(-1))
        );
        assert_eq!(
            MiddlewareConfig::new(1_000, vec![], 1, BackpressurePolicy::Lossless),
            Err(MiddlewareConfigError::ReconnectDelaysEmpty)
        );
        assert_eq!(
            MiddlewareConfig::new(1_000, vec![100, -5], 1, BackpressurePolicy::Lossless),
            Err(MiddlewareConfigError::ReconnectDelayNegative(-5))
        );
        assert_eq!(
            MiddlewareConfig::new(1_000, vec![100], 0, BackpressurePolicy::Lossless),
            Err(MiddlewareConfigError::QueueCapacityZero)
        );
    }

    #[test]
    fn zero_reconnect_delay_is_immediate_retry_not_invalid() {
        assert!(MiddlewareConfig::new(1_000, vec![0], 1, BackpressurePolicy::Lossless).is_ok());
    }
}
