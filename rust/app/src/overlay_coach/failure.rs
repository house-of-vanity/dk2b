//! Per-capability circuit breaker. A broken block cannot spin the shared AI queue.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
#[derive(Default)]
pub(super) struct Guard {
    faults: BTreeMap<String, Fault>,
}
struct Fault {
    failures: u8,
    retry: Instant,
    error: String,
}
impl Guard {
    pub fn blocked(&self, key: &str, now: Instant) -> bool {
        self.faults.get(key).is_some_and(|f| now < f.retry)
    }
    pub fn fail(&mut self, key: &str, error: &str, now: Instant) {
        let count = self
            .faults
            .get(key)
            .map_or(1, |f| f.failures.saturating_add(1));
        let delay = [30, 120, 600, 1800, 3600][usize::from(count.saturating_sub(1)).min(4)];
        self.faults.insert(
            key.into(),
            Fault {
                failures: count,
                retry: now + Duration::from_secs(delay),
                error: error.chars().take(450).collect(),
            },
        );
    }
    pub fn clear(&mut self, key: &str) {
        self.faults.remove(key);
    }
    pub fn errors(&self) -> BTreeMap<String, String> {
        self.faults
            .iter()
            .map(|(key, f)| (key.clone(), f.error.clone()))
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failures_back_off_per_capability_and_success_recovers() {
        let now = Instant::now();
        let mut guard = Guard::default();
        guard.fail("combat_combo", "invalid", now);
        assert!(guard.blocked("combat_combo", now + Duration::from_secs(29)));
        assert!(!guard.blocked("items:self", now));
        assert!(!guard.blocked("combat_combo", now + Duration::from_secs(30)));
        guard.fail("combat_combo", "invalid", now + Duration::from_secs(30));
        assert!(guard.blocked("combat_combo", now + Duration::from_secs(149)));
        guard.clear("combat_combo");
        assert!(!guard.blocked("combat_combo", now));
        assert!(guard.errors().is_empty());
    }
}
