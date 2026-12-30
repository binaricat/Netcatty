//! Memoized parent/child grouping cache for `GlobalSftpTransferCenter` (`globaltransfer-009`):
//! computes a structural lifecycle fingerprint over `(id, status, parent_id, priority,
//! start_time, reconnect_required, background, dismissed_child, bucket, show_background)`
//! so routine byte-progress and speed ticks reuse cached sort order and child groupings
//! without re-sorting on every animation frame.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use super::super::state::{SftpTransferItem, SftpTransferStatus as Status};
use super::{bucket_for, Bucket};

/// Pre-computed parent & child index layout for the open Transfer Center popover.
#[derive(Debug, Clone, Default)]
pub(super) struct GroupedLayout {
    pub(super) fingerprint: u64,
    /// Indices into the input `items` slice for visible parent rows (in display order).
    pub(super) parent_indices: Vec<usize>,
    /// Indices into the input `items` slice for hidden completed background rows.
    pub(super) background_count: usize,
    /// Map from parent task ID -> indices into `items` for visible child rows (sorted by start_time).
    pub(super) child_indices: HashMap<String, Vec<usize>>,
}

/// Compute a fast lifecycle-only fingerprint that intentionally ignores volatile
/// `transferred_bytes`, `speed_bytes_per_sec`, and `eta_label` fields.
pub(super) fn lifecycle_fingerprint(
    items: &[SftpTransferItem],
    selected: Bucket,
    show_background: bool,
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (selected as u8).hash(&mut h);
    show_background.hash(&mut h);
    items.len().hash(&mut h);
    for item in items {
        item.id.hash(&mut h);
        (item.status as u8).hash(&mut h);
        item.details.parent_id.hash(&mut h);
        item.details.priority.hash(&mut h);
        item.details.start_time.hash(&mut h);
        item.details.reconnect_required.hash(&mut h);
        item.details.background.hash(&mut h);
        item.details.dismissed_child.hash(&mut h);
    }
    h.finish()
}

/// Memoizing cache storing the last computed [`GroupedLayout`] plus cache hit telemetry.
#[derive(Debug, Default)]
pub(super) struct TransferCenterGroupingCache {
    layout: Option<GroupedLayout>,
    pub(super) hits: usize,
    pub(super) recomputes: usize,
}

impl TransferCenterGroupingCache {
    pub(super) fn resolve(
        &mut self,
        items: &[SftpTransferItem],
        selected: Bucket,
        show_background: bool,
    ) -> &GroupedLayout {
        let fp = lifecycle_fingerprint(items, selected, show_background);
        if self.layout.as_ref().is_some_and(|l| l.fingerprint == fp) {
            self.hits += 1;
            return self.layout.as_ref().unwrap();
        }
        self.recomputes += 1;
        let mut child_indices: HashMap<String, Vec<usize>> = HashMap::new();
        let mut visible_parents = Vec::new();
        let mut bg_parents = Vec::new();

        for (idx, task) in items.iter().enumerate() {
            if let Some(parent) = &task.details.parent_id {
                if task.status != Status::Cancelled && !task.details.dismissed_child {
                    child_indices.entry(parent.clone()).or_default().push(idx);
                }
            } else if selected == Bucket::All || bucket_for(task) == selected {
                if task.status == Status::Completed && task.details.background {
                    bg_parents.push(idx);
                } else {
                    visible_parents.push(idx);
                }
            }
        }

        for list in child_indices.values_mut() {
            list.sort_by_key(|&idx| items[idx].details.start_time);
        }
        let sort_key = |&idx: &usize| {
            std::cmp::Reverse((items[idx].details.priority, items[idx].details.start_time))
        };
        visible_parents.sort_by_key(sort_key);
        let background_count = bg_parents.len();
        if show_background {
            bg_parents.sort_by_key(sort_key);
            visible_parents.extend(bg_parents);
        }

        self.layout = Some(GroupedLayout {
            fingerprint: fp,
            parent_indices: visible_parents,
            background_count,
            child_indices,
        });
        self.layout.as_ref().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::sftp::state::SftpWorkspaceState;

    #[::core::prelude::v1::test]
    fn routine_byte_progress_reuses_cached_grouping_while_status_change_invalidates() {
        let mut items = SftpWorkspaceState::seeded_for_test().transfers;
        assert!(!items.is_empty());
        let mut cache = TransferCenterGroupingCache::default();

        let first_len = cache.resolve(&items, Bucket::All, false).parent_indices.len();
        assert_eq!(cache.recomputes, 1);
        assert_eq!(cache.hits, 0);

        // Mutate volatile byte progress & speed only -> must hit cache without recomputing!
        items[0].transferred_bytes += 32_768;
        items[0].speed_bytes_per_sec = 4_000_000;
        let second_len = cache.resolve(&items, Bucket::All, false).parent_indices.len();
        assert_eq!(first_len, second_len);
        assert_eq!(cache.recomputes, 1);
        assert_eq!(cache.hits, 1);

        // Mutate lifecycle status -> must invalidate and recompute!
        items[0].status = Status::Completed;
        let _ = cache.resolve(&items, Bucket::All, false);
        assert_eq!(cache.recomputes, 2);
        assert_eq!(cache.hits, 1);
    }
}
