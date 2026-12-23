use crate::MiddlewareConfigError;

/// Deterministic fixed reconnect schedule from config. No exponential
/// backoff folklore, no jitter: attempt `n` waits
/// `schedule[min(n, len - 1)]` — once the schedule is exhausted the last
/// delay repeats forever, exactly as configured. Venue pacing against a
/// published throttle belongs in the configured numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconnectPolicy {
    schedule_ms: Vec<i64>,
    attempt: usize,
}

impl ReconnectPolicy {
    pub fn new(schedule_ms: Vec<i64>) -> Result<Self, MiddlewareConfigError> {
        if schedule_ms.is_empty() {
            return Err(MiddlewareConfigError::ReconnectDelaysEmpty);
        }
        if let Some(&bad) = schedule_ms.iter().find(|&&d| d < 0) {
            return Err(MiddlewareConfigError::ReconnectDelayNegative(bad));
        }
        Ok(Self {
            schedule_ms,
            attempt: 0,
        })
    }

    /// Delay for a given attempt index, without advancing state.
    pub fn delay_for_attempt(&self, attempt: usize) -> i64 {
        self.schedule_ms[attempt.min(self.schedule_ms.len() - 1)]
    }

    /// Delay for the next reconnect, advancing the attempt counter.
    pub fn next_delay(&mut self) -> i64 {
        let delay = self.delay_for_attempt(self.attempt);
        self.attempt = self.attempt.saturating_add(1);
        delay
    }

    /// Connection succeeded: the next failure starts the schedule over.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn attempt(&self) -> usize {
        self.attempt
    }

    pub fn schedule(&self) -> &[i64] {
        &self.schedule_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_schedule_then_last_delay_repeats() {
        let mut p = ReconnectPolicy::new(vec![100, 500, 2_000]).unwrap();
        let got: Vec<i64> = (0..6).map(|_| p.next_delay()).collect();
        assert_eq!(got, vec![100, 500, 2_000, 2_000, 2_000, 2_000]);
        assert_eq!(p.attempt(), 6);
        assert_eq!(p.delay_for_attempt(0), 100);
        assert_eq!(p.delay_for_attempt(99), 2_000);
    }

    #[test]
    fn reset_restarts_schedule() {
        let mut p = ReconnectPolicy::new(vec![100, 500]).unwrap();
        assert_eq!(p.next_delay(), 100);
        assert_eq!(p.next_delay(), 500);
        p.reset();
        assert_eq!(p.attempt(), 0);
        assert_eq!(p.next_delay(), 100);
    }

    #[test]
    fn invalid_schedule_is_err() {
        assert_eq!(
            ReconnectPolicy::new(vec![]).unwrap_err(),
            MiddlewareConfigError::ReconnectDelaysEmpty
        );
        assert_eq!(
            ReconnectPolicy::new(vec![-1]).unwrap_err(),
            MiddlewareConfigError::ReconnectDelayNegative(-1)
        );
        assert!(ReconnectPolicy::new(vec![0]).is_ok());
    }
}
