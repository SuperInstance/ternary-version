//! # ternary-version
//!
//! Version vectors with ternary comparison for distributed GPU state.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

use std::collections::HashMap;

/// How one version vector relates to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionOrder {
    /// `self` has everything `other` has, and more.
    Newer = 1,
    /// Each side has updates the other lacks.
    Concurrent = 0,
    /// `other` has everything `self` has, and more.
    Older = -1,
    /// Every counter is the same.
    Equal = 2,
}

#[derive(Debug, Clone)]
pub struct VersionVector {
    entries: HashMap<String, u64>,
}

impl VersionVector {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Add one to `node`'s counter and return it. A counter already at
    /// `u64::MAX` stays there; use [`Self::checked_increment`] to see that.
    pub fn increment(&mut self, node: &str) -> u64 {
        self.checked_increment(node).unwrap_or(u64::MAX)
    }

    /// Add one to `node`'s counter, or return `None` if it cannot grow.
    pub fn checked_increment(&mut self, node: &str) -> Option<u64> {
        let v = self.entries.entry(node.into()).or_insert(0);
        *v = v.checked_add(1)?;
        Some(*v)
    }

    pub fn get(&self, node: &str) -> u64 {
        self.entries.get(node).copied().unwrap_or(0)
    }

    pub fn set(&mut self, node: &str, version: u64) {
        self.entries.insert(node.into(), version);
    }

    /// Compare two version vectors. A missing node counts as zero.
    pub fn compare(&self, other: &VersionVector) -> VersionOrder {
        let all_keys: std::collections::HashSet<&String> =
            self.entries.keys().chain(other.entries.keys()).collect();

        let mut self_greater = false;
        let mut other_greater = false;

        for key in &all_keys {
            let a = self.entries.get(*key).copied().unwrap_or(0);
            let b = other.entries.get(*key).copied().unwrap_or(0);
            if a > b {
                self_greater = true;
            }
            if b > a {
                other_greater = true;
            }
        }

        match (self_greater, other_greater) {
            (true, false) => VersionOrder::Newer,
            (false, true) => VersionOrder::Older,
            (true, true) => VersionOrder::Concurrent,
            (false, false) => VersionOrder::Equal,
        }
    }

    /// Merge: take component-wise max.
    pub fn merge(&mut self, other: &VersionVector) {
        for (key, &val) in &other.entries {
            let current = self.entries.entry(key.clone()).or_insert(0);
            *current = (*current).max(val);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn node_count(&self) -> usize {
        self.entries.len()
    }
}

impl Default for VersionVector {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ConflictResolver {
    resolver_id: String,
    clock: VersionVector,
    resolved: u64,
}

impl ConflictResolver {
    pub fn new(id: &str) -> Self {
        Self {
            resolver_id: id.into(),
            clock: VersionVector::new(),
            resolved: 0,
        }
    }

    /// Resolve conflict between two versions. Returns merged vector.
    pub fn resolve(&mut self, a: &VersionVector, b: &VersionVector) -> VersionVector {
        let mut merged = a.clone();
        merged.merge(b);
        // The resolver's counter comes from its own history too, so that two
        // resolutions never carry the same value.
        let id = &self.resolver_id;
        let seen = self.clock.get(id).max(merged.get(id));
        merged.set(id, seen.saturating_add(1));
        self.clock.merge(&merged);
        self.resolved += 1;
        merged
    }

    pub fn resolved_count(&self) -> u64 {
        self.resolved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compare_against_pointwise_definition() {
        let mut s = 7u64;
        let mut rnd = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        for _ in 0..2000 {
            let (mut a, mut b) = (VersionVector::new(), VersionVector::new());
            let (mut x, mut y) = ([0u64; 3], [0u64; 3]);
            for (i, name) in ["p", "q", "r"].iter().enumerate() {
                if rnd(3) > 0 {
                    x[i] = rnd(3);
                    a.set(name, x[i]);
                }
                if rnd(3) > 0 {
                    y[i] = rnd(3);
                    b.set(name, y[i]);
                }
            }
            let ge = (0..3).all(|i| x[i] >= y[i]);
            let le = (0..3).all(|i| x[i] <= y[i]);
            let want = match (ge, le) {
                (true, true) => VersionOrder::Equal,
                (true, false) => VersionOrder::Newer,
                (false, true) => VersionOrder::Older,
                (false, false) => VersionOrder::Concurrent,
            };
            assert_eq!(a.compare(&b), want, "{x:?} {y:?}");
        }
    }

    #[test]
    fn test_resolver_never_reuses_its_counter() {
        let mut cr = ConflictResolver::new("r");
        let mut a = VersionVector::new();
        a.set("a", 1);
        let mut b = VersionVector::new();
        b.set("b", 1);
        let empty = VersionVector::new();
        let first = cr.resolve(&a, &empty);
        let second = cr.resolve(&b, &empty);
        assert!(second.get("r") > first.get("r"));
    }

    #[test]
    fn test_increment_at_max_does_not_panic() {
        let mut vv = VersionVector::new();
        vv.set("x", u64::MAX);
        assert_eq!(vv.checked_increment("x"), None);
        assert_eq!(vv.increment("x"), u64::MAX);
    }

    #[test]
    fn test_increment() {
        let mut vv = VersionVector::new();
        vv.increment("node_a");
        vv.increment("node_a");
        assert_eq!(vv.get("node_a"), 2);
    }

    #[test]
    fn test_newer() {
        let mut a = VersionVector::new();
        let b = VersionVector::new();
        a.set("x", 2);
        a.set("y", 1);
        assert_eq!(a.compare(&b), VersionOrder::Newer);
    }

    #[test]
    fn test_older() {
        let a = VersionVector::new();
        let mut b = VersionVector::new();
        b.set("x", 5);
        assert_eq!(a.compare(&b), VersionOrder::Older);
    }

    #[test]
    fn test_concurrent() {
        let mut a = VersionVector::new();
        let mut b = VersionVector::new();
        a.set("x", 2);
        b.set("y", 2);
        assert_eq!(a.compare(&b), VersionOrder::Concurrent);
    }

    #[test]
    fn test_merge() {
        let mut a = VersionVector::new();
        let mut b = VersionVector::new();
        a.set("x", 3);
        b.set("x", 5);
        b.set("y", 2);
        a.merge(&b);
        assert_eq!(a.get("x"), 5);
        assert_eq!(a.get("y"), 2);
    }

    #[test]
    fn test_equal() {
        let mut a = VersionVector::new();
        let mut b = VersionVector::new();
        a.set("x", 3);
        b.set("x", 3);
        assert_eq!(a.compare(&b), VersionOrder::Equal);
    }

    #[test]
    fn test_resolver() {
        let mut cr = ConflictResolver::new("resolver1");
        let mut a = VersionVector::new();
        let mut b = VersionVector::new();
        a.set("x", 2);
        b.set("x", 3);
        let merged = cr.resolve(&a, &b);
        assert_eq!(merged.get("x"), 3);
        assert_eq!(cr.resolved_count(), 1);
    }

    #[test]
    fn test_empty_compare() {
        let a = VersionVector::new();
        let b = VersionVector::new();
        assert_eq!(a.compare(&b), VersionOrder::Equal);
    }
}
