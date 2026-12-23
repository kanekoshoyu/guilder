//! Venue budget accounting (REST weight + address quota).
//! The generated client does not replace this: it has no weight
//! model. Kept inside the venue client per guilder-venue-client skill.
//! Rate limiters for the Hyperliquid REST API.
//!
//! ## IP-based (`RestRateLimiter`)
//! Tracks an aggregated weight budget of **1 200 per minute** in a 60-second sliding window.
//!
//! ## Address-based (`AddressRateLimiter`)
//! Tracks the per-address action budget. Each address starts with 10 000 requests and accrues
//! 1 request per 1 USDC traded. When exhausted, 1 request is allowed every 10 seconds.
//! Cancels use a higher limit: `min(limit + 100_000, limit * 2)`.
//! A batch of n orders/cancels counts as n requests against this limit.
//!
//! ## Interface
//! Both limiters share the same interface:
//! - `acquire(...)` → `Result<(), RateLimitError>` — returns `Err` immediately if throttled.
//! - `acquire_blocking(...)` — retries on `Err`, logging each wait via `tracing::warn`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

// ── IP-based constants ────────────────────────────────────────────────────────

const WINDOW: Duration = Duration::from_secs(60);
pub const MAX_WEIGHT: u32 = 1200;

// ── Address-based constants ───────────────────────────────────────────────────

pub const ADDR_INITIAL_BUFFER: u64 = 10_000;
const ADDR_THROTTLE_INTERVAL: Duration = Duration::from_secs(10);

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct RateLimitError {
    pub retry_after: Duration,
}

impl std::fmt::Display for RateLimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rate limited, retry after {:?}", self.retry_after)
    }
}

impl std::error::Error for RateLimitError {}

// ── IP-based limiter ──────────────────────────────────────────────────────────

pub struct RestRateLimiter {
    entries: Mutex<VecDeque<(Instant, u32)>>,
    max_weight: u32,
    /// Process-lifetime totals for unified usage accounting
    /// (indexer panel/QuestDB): every successful acquire counts,
    /// including paced extension calls. 429s are recorded by the
    /// client when the venue actually returns one.
    totals: std::sync::Mutex<RestUsageTotals>,
    /// Ticket counter staggering paced waiters so a queued batch
    /// does not wake as one thundering herd each window slide.
    paced_ticket: std::sync::atomic::AtomicU64,
}

/// Cumulative REST usage counters (one Guilder client = one budget).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RestUsageTotals {
    pub weight: u64,
    pub requests: u64,
    pub http_429: u64,
    pub paced_waits: u64,
}

impl Default for RestRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RestRateLimiter {
    pub fn new() -> Self {
        Self::new_with_budget(MAX_WEIGHT)
    }

    pub fn new_with_budget(max_weight: u32) -> Self {
        RestRateLimiter {
            entries: Mutex::new(VecDeque::new()),
            max_weight,
            totals: std::sync::Mutex::new(RestUsageTotals::default()),
            paced_ticket: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// Returns `Err(RateLimitError)` immediately if the weight budget is exhausted.
    pub async fn acquire(&self, weight: u32) -> Result<(), RateLimitError> {
        let mut entries = self.entries.lock().await;
        let now = Instant::now();

        while let Some(&(t, _)) = entries.front() {
            if now.duration_since(t) >= WINDOW {
                entries.pop_front();
            } else {
                break;
            }
        }

        let used: u32 = entries.iter().map(|(_, w)| w).sum();
        if used + weight <= self.max_weight {
            entries.push_back((now, weight));
            drop(entries);
            self.record_acquire(weight);
            return Ok(());
        }

        // Empty window + weight > budget: retry immediately; the
        // paced path admits it as a single over-budget call.
        let retry_after = entries
            .front()
            .map(|&(oldest, _)| WINDOW.saturating_sub(now.duration_since(oldest)))
            .unwrap_or(Duration::ZERO);
        Err(RateLimitError { retry_after })
    }

    fn record_acquire(&self, weight: u32) {
        if let Ok(mut t) = self.totals.lock() {
            t.weight += u64::from(weight);
            t.requests += 1;
        }
    }

    pub fn record_http_429(&self) {
        if let Ok(mut t) = self.totals.lock() {
            t.http_429 += 1;
        }
    }

    pub fn usage_totals(&self) -> RestUsageTotals {
        self.totals.lock().map(|t| *t).unwrap_or_default()
    }

    /// Paced acquire (indexer extension semantics): wait until the
    /// sliding window admits `weight` instead of failing fast.
    /// This preserves the indexer's former HlClient pacer contract
    /// (scheduler batches queue at the hard weight/min budget,
    /// never burst-fail) while the budget itself now lives in the
    /// Guilder client — one budget, one counter set. A single call
    /// heavier than the whole budget (manual candle seed with a
    /// small explicit budget) is admitted once the window is empty
    /// rather than deadlocking; it still records full weight.
    pub async fn acquire_paced(&self, weight: u32) {
        loop {
            match self.acquire(weight).await {
                Ok(()) => return,
                Err(e) => {
                    if weight > self.max_weight {
                        // Admit when window drained.
                        let empty = {
                            let mut entries = self.entries.lock().await;
                            let now = Instant::now();
                            while let Some(&(t, _)) = entries.front() {
                                if now.duration_since(t) >= WINDOW {
                                    entries.pop_front();
                                } else {
                                    break;
                                }
                            }
                            if entries.is_empty() {
                                entries.push_back((now, weight));
                                true
                            } else {
                                false
                            }
                        };
                        if empty {
                            self.record_acquire(weight);
                            return;
                        }
                    }
                    if let Ok(mut t) = self.totals.lock() {
                        t.paced_waits += 1;
                    }
                    let ticket = self
                        .paced_ticket
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let stagger = Duration::from_millis((ticket % 50) * 10);
                    tokio::time::sleep(
                        e.retry_after.max(Duration::from_millis(10)) + stagger,
                    )
                    .await;
                }
            }
        }
    }

    /// Retries on `Err`, logging each wait. Resolves once the request is accepted.
    pub async fn acquire_blocking(&self, weight: u32, call: &str) {
        loop {
            match self.acquire(weight).await {
                Ok(()) => return,
                Err(e) => {
                    let used = {
                        let entries = self.entries.lock().await;
                        entries.iter().map(|(_, w)| w).sum::<u32>()
                    };
                    tracing::warn!(
                        call,
                        weight,
                        used,
                        budget = self.max_weight,
                        retry_after_ms = e.retry_after.as_millis(),
                        "REST rate limited"
                    );
                    tokio::time::sleep(e.retry_after).await;
                }
            }
        }
    }

    /// T4 (2026-09-30): current snapshot of the sliding window —
    /// `(remaining_weight, max_weight, used_entries)`. Lets the host
    /// application export the info-budget water level as a telemetry
    /// gauge (exhaustion becomes a queryable trend, not a surprise).
    pub async fn budget_snapshot(&self) -> (u32, u32, usize) {
        let mut entries = self.entries.lock().await;
        let now = Instant::now();
        while let Some(&(t, _)) = entries.front() {
            if now.duration_since(t) >= WINDOW {
                entries.pop_front();
            } else {
                break;
            }
        }
        let used: u32 = entries.iter().map(|(_, w)| w).sum();
        (self.max_weight.saturating_sub(used), self.max_weight, entries.len())
    }
}

// ── Address-based limiter ─────────────────────────────────────────────────────

/// Tracks the per-address action budget.
///
/// Call [`record_fill`] when a fill is confirmed to grow the budget.
/// Call [`acquire`] before every action (not info) request.
/// Pass `is_cancel = true` for cancel actions to apply the higher cancel limit.
/// Pass the actual batch size as `count` for batched requests.
pub struct AddressRateLimiter {
    inner: Mutex<AddrState>,
}

struct AddrState {
    budget: u64,
    consumed: u64,
    last_throttled: Option<Instant>,
}

impl Default for AddressRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl AddressRateLimiter {
    pub fn new() -> Self {
        Self::new_with_budget(ADDR_INITIAL_BUFFER)
    }

    pub fn new_with_budget(initial_budget: u64) -> Self {
        AddressRateLimiter {
            inner: Mutex::new(AddrState {
                budget: initial_budget,
                consumed: 0,
                last_throttled: None,
            }),
        }
    }

    /// Increase the budget by `usdc_volume` requests (1 request per 1 USDC traded).
    pub async fn record_fill(&self, usdc_volume: u64) {
        let mut s = self.inner.lock().await;
        s.budget = s.budget.saturating_add(usdc_volume);
    }

    fn cancel_limit(default: u64) -> u64 {
        (default + 100_000).min(default * 2)
    }

    /// Returns `Err(RateLimitError)` immediately if the address budget is exhausted.
    pub async fn acquire(&self, count: u64, is_cancel: bool) -> Result<(), RateLimitError> {
        let mut s = self.inner.lock().await;
        let effective_limit = if is_cancel {
            Self::cancel_limit(s.budget)
        } else {
            s.budget
        };

        if s.consumed + count <= effective_limit {
            s.consumed += count;
            return Ok(());
        }

        // Budget exhausted — compute throttle wait.
        let now = Instant::now();
        let retry_after = match s.last_throttled {
            Some(t) => ADDR_THROTTLE_INTERVAL.saturating_sub(now.duration_since(t)),
            None => Duration::ZERO,
        };

        if retry_after.is_zero() {
            if count > 1 {
                return Err(RateLimitError {
                    retry_after: ADDR_THROTTLE_INTERVAL,
                });
            }
            s.last_throttled = Some(now);
            s.consumed += 1;
            return Ok(());
        }

        Err(RateLimitError { retry_after })
    }

    /// Retries on `Err`, logging each wait. Resolves once the request is accepted.
    pub async fn acquire_blocking(&self, count: u64, is_cancel: bool) {
        loop {
            match self.acquire(count, is_cancel).await {
                Ok(()) => return,
                Err(e) => {
                    tracing::warn!(
                        retry_after_ms = e.retry_after.as_millis(),
                        "address rate limited"
                    );
                    tokio::time::sleep(e.retry_after).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn paced_acquire_waits_and_counts_usage() {
        let limiter = RestRateLimiter::new_with_budget(4);
        limiter.acquire_paced(4).await;
        assert_eq!(limiter.usage_totals().weight, 4);
        assert_eq!(limiter.usage_totals().requests, 1);
        // Window full: fail-fast acquire errors, paced would wait.
        assert!(limiter.acquire(2).await.is_err());
        limiter.record_http_429();
        assert_eq!(limiter.usage_totals().http_429, 1);
    }

    #[tokio::test]
    async fn paced_over_budget_single_call_admitted_on_empty_window() {
        // Manual seed: chunk weight 92 with explicit budget 50 must
        // not deadlock (former pacer spaced it over >1 minute).
        let limiter = RestRateLimiter::new_with_budget(50);
        tokio::time::timeout(Duration::from_secs(2), limiter.acquire_paced(92))
            .await
            .expect("over-budget paced acquire must not deadlock");
        assert_eq!(limiter.usage_totals().weight, 92);
    }
}
