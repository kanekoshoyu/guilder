use crate::MiddlewareConfigError;
use std::collections::{HashSet, VecDeque};
use std::hash::Hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DedupOutcome {
    /// First sighting inside the window: process it.
    New,
    /// Key already in the window: drop it (counted).
    Duplicate,
}

/// Bounded key-dedup window. When full, the oldest key is evicted
/// (counted); an evicted key seen again counts as new — the window is a
/// bound on memory, not a promise of forever-dedup.
#[derive(Debug, Clone)]
pub struct DedupWindow<K: Eq + Hash + Clone> {
    capacity: usize,
    order: VecDeque<K>,
    present: HashSet<K>,
    seen: u64,
    duplicates: u64,
    evicted: u64,
}

impl<K: Eq + Hash + Clone> DedupWindow<K> {
    pub fn new(capacity: usize) -> Result<Self, MiddlewareConfigError> {
        if capacity == 0 {
            return Err(MiddlewareConfigError::CapacityZero("dedup window"));
        }
        Ok(Self {
            capacity,
            order: VecDeque::with_capacity(capacity),
            present: HashSet::with_capacity(capacity),
            seen: 0,
            duplicates: 0,
            evicted: 0,
        })
    }

    pub fn check_and_insert(&mut self, key: K) -> DedupOutcome {
        self.seen += 1;
        if self.present.contains(&key) {
            self.duplicates += 1;
            return DedupOutcome::Duplicate;
        }
        if self.order.len() == self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.present.remove(&oldest);
                self.evicted += 1;
            }
        }
        self.present.insert(key.clone());
        self.order.push_back(key);
        DedupOutcome::New
    }

    pub fn contains(&self, key: &K) -> bool {
        self.present.contains(key)
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Total keys presented, duplicates included.
    pub fn seen(&self) -> u64 {
        self.seen
    }

    pub fn duplicates(&self) -> u64 {
        self.duplicates
    }

    pub fn evicted(&self) -> u64 {
        self.evicted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_then_duplicate_counted() {
        let mut w = DedupWindow::new(4).unwrap();
        assert_eq!(w.check_and_insert("a"), DedupOutcome::New);
        assert_eq!(w.check_and_insert("b"), DedupOutcome::New);
        assert_eq!(w.check_and_insert("a"), DedupOutcome::Duplicate);
        assert_eq!(w.seen(), 3);
        assert_eq!(w.duplicates(), 1);
        assert_eq!(w.len(), 2);
        assert!(w.contains(&"a"));
    }

    #[test]
    fn bounded_eviction_oldest_first_and_evicted_key_is_new_again() {
        let mut w = DedupWindow::new(2).unwrap();
        assert_eq!(w.check_and_insert(1), DedupOutcome::New);
        assert_eq!(w.check_and_insert(2), DedupOutcome::New);
        assert_eq!(w.check_and_insert(3), DedupOutcome::New);
        assert_eq!(w.evicted(), 1);
        assert_eq!(w.len(), 2);
        assert!(!w.contains(&1));
        // Evicted key re-enters as new, evicting the next oldest.
        assert_eq!(w.check_and_insert(1), DedupOutcome::New);
        assert_eq!(w.evicted(), 2);
        assert_eq!(w.duplicates(), 0);
    }

    #[test]
    fn zero_capacity_is_err() {
        assert_eq!(
            DedupWindow::<u8>::new(0).unwrap_err(),
            MiddlewareConfigError::CapacityZero("dedup window")
        );
    }
}
