//! Volatile monitor demand. The host supplies authorized connection identities
//! (including connection generation), never display names or credentials.
use crate::types::ServerStats;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Default)]
pub struct MonitorService {
    panels: BTreeMap<(u64, String), BTreeSet<String>>,
    entries: BTreeMap<String, Entry>,
    disposed: bool,
}

#[derive(Default)]
struct Entry {
    state: HostState,
    pending: Option<Arc<()>>,
}

#[derive(Default, Debug, PartialEq)]
pub struct HostState {
    pub last_good: Option<ServerStats>,
    pub failed: bool,
}

/// A completion carries its original target even if the active panel changes.
pub struct Sample {
    target: String,
    request: Arc<()>,
}

impl MonitorService {
    /// Replace one panel's demand. An empty set closes the panel.
    pub fn reconcile(&mut self, owner: u64, panel: &str, targets: BTreeSet<String>) {
        if self.disposed {
            return;
        }
        let key = (owner, panel.to_owned());
        if targets.is_empty() {
            self.panels.remove(&key);
        } else {
            for target in &targets {
                self.entries.entry(target.clone()).or_default();
            }
            self.panels.insert(key, targets);
        }
        self.release_unused();
    }

    fn release_unused(&mut self) {
        self.entries
            .retain(|id, _| self.panels.values().any(|hosts| hosts.contains(id)));
    }

    pub fn snapshot(&self, owner: u64, panel: &str) -> BTreeMap<&str, &HostState> {
        self.panels
            .get(&(owner, panel.to_owned()))
            .into_iter()
            .flatten()
            .map(|id| (id.as_str(), &self.entries[id].state))
            .collect()
    }

    /// A retry supersedes any earlier request for this connection.
    pub fn begin_sample(&mut self, target: &str) -> Option<Sample> {
        let entry = self.entries.get_mut(target)?;
        let request = Arc::new(());
        entry.pending = Some(request.clone());
        Some(Sample {
            target: target.to_owned(),
            request,
        })
    }

    pub fn complete(
        &mut self,
        sample: Sample,
        result: Result<ServerStats, crate::types::TransportError>,
    ) -> bool {
        let Some(entry) = self.entries.get_mut(&sample.target) else {
            return false;
        };
        if !entry
            .pending
            .as_ref()
            .is_some_and(|r| Arc::ptr_eq(r, &sample.request))
        {
            return false;
        }
        entry.pending = None;
        entry.state.failed = result.is_err();
        if let Ok(stats) = result {
            entry.state.last_good = Some(stats);
        }
        true
    }

    pub fn remove_owner(&mut self, owner: u64) {
        self.panels.retain(|(id, _), _| *id != owner);
        self.release_unused();
    }

    pub fn stop_all(&mut self) {
        self.panels.clear();
        self.entries.clear();
    }

    pub fn dispose(&mut self) {
        self.disposed = true;
        self.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(cpu_percent: f32) -> ServerStats {
        ServerStats {
            cpu_percent,
            ..Default::default()
        }
    }

    #[test]
    fn two_targets_fail_recover_and_close_independently() {
        let mut m = MonitorService::default();
        m.reconcile(1, "p", ["a".into(), "b".into()].into());
        let a = m.begin_sample("a").unwrap();
        let b = m.begin_sample("b").unwrap();
        assert!(m.complete(b, Ok(stats(82.))));
        assert!(m.complete(a, Ok(stats(13.))));
        let retry = m.begin_sample("a").unwrap();
        assert!(m.complete(
            retry,
            Err(crate::types::TransportError::Connect("offline".into()))
        ));
        let view = m.snapshot(1, "p");
        assert!(view["a"].failed && !view["b"].failed);
        assert_eq!(view["a"].last_good, Some(stats(13.)));
        assert_eq!(view["b"].last_good, Some(stats(82.)));
        let a = m.begin_sample("a").unwrap();
        m.reconcile(1, "p", ["a".into()].into());
        assert!(m.begin_sample("b").is_none());
        assert!(m.complete(a, Ok(stats(31.))));
        assert!(!m.snapshot(1, "p")["a"].failed);
    }

    #[test]
    fn last_owner_releases_shared_target_even_on_reopen() {
        let mut m = MonitorService::default();
        for (owner, panel) in [(1, "p"), (1, "q"), (2, "p")] {
            m.reconcile(owner, panel, ["a".into()].into());
        }
        let a = m.begin_sample("a").unwrap();
        m.remove_owner(1);
        assert!(m.snapshot(1, "q").is_empty());
        assert!(m.complete(a, Ok(stats(14.))));
        assert_eq!(m.snapshot(2, "p")["a"].last_good, Some(stats(14.)));
        let late = m.begin_sample("a").unwrap();
        m.reconcile(2, "p", BTreeSet::new());
        m.reconcile(2, "p", ["a".into()].into());
        assert!(!m.complete(late, Ok(stats(99.))));
        assert_eq!(m.snapshot(2, "p")["a"].last_good, None);
    }

    #[test]
    fn retry_stop_and_dispose_invalidate_pending_samples() {
        let mut m = MonitorService::default();
        m.reconcile(1, "p", ["a".into()].into());
        let old = m.begin_sample("a").unwrap();
        let retry = m.begin_sample("a").unwrap();
        assert!(!m.complete(old, Ok(stats(99.))));
        m.stop_all();
        m.reconcile(1, "p", ["a".into()].into());
        let fresh = m.begin_sample("a").unwrap();
        assert!(!m.complete(retry, Ok(stats(33.))));
        assert!(m.complete(fresh, Ok(stats(42.))));
        let pending = m.begin_sample("a").unwrap();
        m.dispose();
        m.reconcile(1, "p", ["a".into()].into());
        assert!(m.snapshot(1, "p").is_empty());
        assert!(!m.complete(pending, Ok(stats(56.))));
    }
}
