use crate::{BackpressurePolicy, MiddlewareConfigError};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOutcome<T> {
    Enqueued,
    /// Coalescible full queue: oldest item dropped (counted), new item in.
    EnqueuedDroppingOldest,
    /// Lossless full queue: item handed back to the caller (counted).
    /// Never silently swallowed — the caller decides what rejection means.
    Rejected(T),
}

/// Bounded FIFO with an explicit backpressure policy. Both overflow
/// paths are counted; there is no silent-drop path.
#[derive(Debug, Clone)]
pub struct BoundedQueue<T> {
    capacity: usize,
    policy: BackpressurePolicy,
    items: VecDeque<T>,
    dropped_oldest: u64,
    rejected: u64,
}

impl<T> BoundedQueue<T> {
    pub fn new(capacity: usize, policy: BackpressurePolicy) -> Result<Self, MiddlewareConfigError> {
        if capacity == 0 {
            return Err(MiddlewareConfigError::CapacityZero("bounded queue"));
        }
        Ok(Self {
            capacity,
            policy,
            items: VecDeque::with_capacity(capacity),
            dropped_oldest: 0,
            rejected: 0,
        })
    }

    pub fn push(&mut self, item: T) -> PushOutcome<T> {
        if self.items.len() < self.capacity {
            self.items.push_back(item);
            return PushOutcome::Enqueued;
        }
        match self.policy {
            BackpressurePolicy::Coalescible => {
                self.items.pop_front();
                self.dropped_oldest += 1;
                self.items.push_back(item);
                PushOutcome::EnqueuedDroppingOldest
            }
            BackpressurePolicy::Lossless => {
                self.rejected += 1;
                PushOutcome::Rejected(item)
            }
        }
    }

    pub fn pop(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    pub fn peek(&self) -> Option<&T> {
        self.items.front()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.items.len() == self.capacity
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn policy(&self) -> BackpressurePolicy {
        self.policy
    }

    pub fn dropped_oldest(&self) -> u64 {
        self.dropped_oldest
    }

    pub fn rejected(&self) -> u64 {
        self.rejected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_order_and_peek() {
        let mut q = BoundedQueue::new(3, BackpressurePolicy::Lossless).unwrap();
        assert!(q.is_empty());
        assert_eq!(q.push(1), PushOutcome::Enqueued);
        assert_eq!(q.push(2), PushOutcome::Enqueued);
        assert_eq!(q.peek(), Some(&1));
        assert_eq!(q.pop(), Some(1));
        assert_eq!(q.pop(), Some(2));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn coalescible_drops_oldest_and_counts() {
        let mut q = BoundedQueue::new(2, BackpressurePolicy::Coalescible).unwrap();
        q.push("a");
        q.push("b");
        assert!(q.is_full());
        assert_eq!(q.push("c"), PushOutcome::EnqueuedDroppingOldest);
        assert_eq!(q.push("d"), PushOutcome::EnqueuedDroppingOldest);
        assert_eq!(q.dropped_oldest(), 2);
        assert_eq!(q.rejected(), 0);
        assert_eq!(q.len(), 2);
        assert_eq!(q.pop(), Some("c"));
        assert_eq!(q.pop(), Some("d"));
    }

    #[test]
    fn lossless_rejects_hands_item_back_and_counts() {
        let mut q = BoundedQueue::new(1, BackpressurePolicy::Lossless).unwrap();
        assert_eq!(q.push("a"), PushOutcome::Enqueued);
        assert_eq!(q.push("b"), PushOutcome::Rejected("b"));
        assert_eq!(q.rejected(), 1);
        assert_eq!(q.dropped_oldest(), 0);
        // Queue contents untouched by the rejection.
        assert_eq!(q.pop(), Some("a"));
        assert_eq!(q.push("b"), PushOutcome::Enqueued);
    }

    #[test]
    fn zero_capacity_is_err() {
        assert_eq!(
            BoundedQueue::<u8>::new(0, BackpressurePolicy::Coalescible).unwrap_err(),
            MiddlewareConfigError::CapacityZero("bounded queue")
        );
    }
}
