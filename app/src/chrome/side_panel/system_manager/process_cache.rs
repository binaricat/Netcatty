//! Bounded per-session warm `ProcessListCache` (`sidepanel-548`,
//! `ProcessManagerTab.tsx:265-287`): keeps the latest polled process snapshot
//! for up to `MAX_CACHED_SESSIONS` SSH sessions so switching back to a previously
//! inspected terminal renders warm rows immediately while a fresh poll runs.

use std::collections::VecDeque;

use crate::chrome::side_panel::state::ProcessRow;

/// Maximum number of SSH sessions retained in the warm process cache.
pub const MAX_PROCESS_CACHE_SESSIONS: usize = 16;

#[derive(Debug, Clone, PartialEq)]
struct CachedProcessEntry {
    session_id: String,
    rows: Vec<ProcessRow>,
}

/// Bounded LRU cache of per-session process snapshots.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessListCache {
    entries: VecDeque<CachedProcessEntry>,
}

impl ProcessListCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Store or refresh the warm process snapshot for `session_id`, promoting it
    /// to most-recently-used and evicting the oldest entry beyond capacity.
    pub fn store(&mut self, session_id: impl Into<String>, rows: Vec<ProcessRow>) {
        let session_id = session_id.into();
        if let Some(pos) = self.entries.iter().position(|e| e.session_id == session_id) {
            self.entries.remove(pos);
        }
        self.entries.push_back(CachedProcessEntry { session_id, rows });
        while self.entries.len() > MAX_PROCESS_CACHE_SESSIONS {
            self.entries.pop_front();
        }
    }

    /// Look up warm cached process rows for `session_id` (promoting on hit).
    pub fn get(&mut self, session_id: &str) -> Option<&[ProcessRow]> {
        let pos = self.entries.iter().position(|e| e.session_id == session_id)?;
        let entry = self.entries.remove(pos)?;
        self.entries.push_back(entry);
        self.entries.back().map(|e| e.rows.as_slice())
    }

    /// Remove cached rows when a session closes or disconnects.
    pub fn invalidate(&mut self, session_id: &str) {
        self.entries.retain(|e| e.session_id != session_id);
    }

    /// Prune entries whose session IDs are no longer active.
    pub fn retain_sessions(&mut self, valid: &std::collections::HashSet<String>) {
        self.entries.retain(|e| valid.contains(&e.session_id));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32, name: &str) -> ProcessRow {
        ProcessRow {
            pid,
            ppid: 1,
            user: "root".into(),
            name: name.into(),
            cpu_pct: 1.0,
            mem_pct: 0.5,
            mem_mb: 12,
            rss_kb: 12_288,
            vsz_kb: 24_576,
            elapsed: "00:10".into(),
            state: "S".into(),
        }
    }

    #[::core::prelude::v1::test]
    fn process_list_cache_restores_warm_rows_and_evicts_lru() {
        let mut cache = ProcessListCache::new();
        cache.store("sess-a", vec![row(101, "nginx")]);
        cache.store("sess-b", vec![row(202, "postgres")]);

        let warm_a = cache.get("sess-a").expect("sess-a warm hit");
        assert_eq!(warm_a.len(), 1);
        assert_eq!(warm_a[0].name, "nginx");

        // Fill beyond capacity; sess-b is now LRU because sess-a was promoted.
        for i in 0..MAX_PROCESS_CACHE_SESSIONS {
            cache.store(format!("sess-extra-{i}"), vec![row(i as u32 + 10, "worker")]);
        }
        assert_eq!(cache.len(), MAX_PROCESS_CACHE_SESSIONS);
        assert!(cache.get("sess-b").is_none());

        cache.invalidate("sess-extra-0");
        assert!(cache.get("sess-extra-0").is_none());
        cache.retain_sessions(&Default::default());
        assert!(cache.is_empty());
    }
}
