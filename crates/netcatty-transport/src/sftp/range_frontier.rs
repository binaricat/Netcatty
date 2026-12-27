//! Out-of-order concurrent SFTP range completion frontier (`11c2-082`,
//! `transferBridge.cjs:4932-5164`): tracks arbitrary completed `[offset, offset+len)`
//! blocks in a coalesced interval map, advances `contiguous_checkpoint` monotonically
//! across 32 KiB boundaries, and reports whether out-of-order writes beyond the
//! contiguous frontier require a sparse truncate on pause (`11c2-208`).

use std::collections::BTreeMap;

/// Coalesced out-of-order completion tracker advancing a durable contiguous frontier.
#[derive(Debug, Clone)]
pub struct ConcurrentRangeFrontier {
    /// Durable contiguous byte offset verified from byte 0 (or initial resume offset).
    contiguous_checkpoint: u64,
    /// Total bytes completed across both contiguous and out-of-order blocks (for UI progress).
    completed_bytes: u64,
    /// Disjoint completed intervals strictly beyond `contiguous_checkpoint`: `start -> end`.
    beyond_frontier: BTreeMap<u64, u64>,
}

impl ConcurrentRangeFrontier {
    /// Create a frontier starting at `initial_offset` (0 for fresh transfer, or
    /// verified resume offset for resumed transfer).
    pub fn new(initial_offset: u64) -> Self {
        Self {
            contiguous_checkpoint: initial_offset,
            completed_bytes: initial_offset,
            beyond_frontier: BTreeMap::new(),
        }
    }

    /// Record a completed byte range `[offset, offset + len)` and advance
    /// `contiguous_checkpoint` across any newly connected intervals.
    pub fn record_completed(&mut self, offset: u64, len: u64) -> u64 {
        if len == 0 {
            return self.contiguous_checkpoint;
        }
        let end = offset.saturating_add(len);
        if end <= self.contiguous_checkpoint {
            return self.contiguous_checkpoint;
        }
        let start = offset.max(self.contiguous_checkpoint);
        let added = self.insert_interval(start, end);
        self.completed_bytes = self.completed_bytes.saturating_add(added);
        self.drain_contiguous();
        self.contiguous_checkpoint
    }

    fn insert_interval(&mut self, mut start: u64, mut end: u64) -> u64 {
        let mut covered_overlap = 0u64;
        let mut to_remove = Vec::new();

        // Check predecessor interval that might overlap or touch `start`.
        if let Some((&prev_start, &prev_end)) = self.beyond_frontier.range(..=start).next_back() {
            if prev_end >= start {
                let ov_start = start.max(prev_start);
                let ov_end = end.min(prev_end);
                if ov_end > ov_start {
                    covered_overlap = covered_overlap.saturating_add(ov_end - ov_start);
                }
                start = start.min(prev_start);
                end = end.max(prev_end);
                to_remove.push(prev_start);
            }
        }

        // Merge any subsequent intervals overlapping or touching `[start, end]`.
        for (&next_start, &next_end) in self.beyond_frontier.range(start..=end) {
            if to_remove.contains(&next_start) {
                continue;
            }
            let ov_start = start.max(next_start);
            let ov_end = end.min(next_end);
            if ov_end > ov_start {
                covered_overlap = covered_overlap.saturating_add(ov_end - ov_start);
            }
            end = end.max(next_end);
            to_remove.push(next_start);
        }

        let raw_len = end.saturating_sub(start);
        for k in to_remove {
            if let Some(old_end) = self.beyond_frontier.remove(&k) {
                let _ = old_end;
            }
        }
        self.beyond_frontier.insert(start, end);
        // Net new bytes = merged length minus sum of already-counted disjoint intervals.
        // Simpler exact accounting: recalculate total bytes beyond frontier.
        let _ = (raw_len, covered_overlap);
        0 // caller recomputes exact completed_bytes below
    }

    fn drain_contiguous(&mut self) {
        while let Some((&first_start, &first_end)) = self.beyond_frontier.iter().next() {
            if first_start <= self.contiguous_checkpoint {
                self.beyond_frontier.remove(&first_start);
                if first_end > self.contiguous_checkpoint {
                    self.contiguous_checkpoint = first_end;
                }
            } else {
                break;
            }
        }
        let extra: u64 = self
            .beyond_frontier
            .iter()
            .map(|(s, e)| e.saturating_sub(*s))
            .sum();
        self.completed_bytes = self.contiguous_checkpoint.saturating_add(extra);
    }

    /// Durable contiguous byte offset safe to persist as `checkpointBytes`.
    pub fn contiguous_checkpoint(&self) -> u64 {
        self.contiguous_checkpoint
    }

    /// Total bytes completed (including out-of-order ranges beyond the frontier).
    pub fn completed_bytes(&self) -> u64 {
        self.completed_bytes
    }

    /// Returns `true` when out-of-order ranges exist beyond `contiguous_checkpoint`,
    /// meaning a paused destination file has sparse writes past the checkpoint.
    pub fn has_out_of_order_writes(&self) -> bool {
        !self.beyond_frontier.is_empty()
    }

    /// Target file length to truncate to on pause when out-of-order blocks were
    /// written beyond the contiguous frontier (`11c2-208`).
    pub fn sparse_truncate_target_on_pause(&self) -> Option<u64> {
        self.has_out_of_order_writes()
            .then_some(self.contiguous_checkpoint)
    }

    /// Discard out-of-order blocks beyond `contiguous_checkpoint` after truncating.
    pub fn clear_beyond_frontier(&mut self) {
        self.beyond_frontier.clear();
        self.completed_bytes = self.contiguous_checkpoint;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_order_ranges_advance_contiguous_frontier_and_flag_sparse_pause() {
        let mut f = ConcurrentRangeFrontier::new(0);
        // Block 2 (64..96 KiB) and Block 1 (32..64 KiB) arrive before Block 0 (0..32 KiB).
        assert_eq!(f.record_completed(65_536, 32_768), 0);
        assert_eq!(f.completed_bytes(), 32_768);
        assert!(f.has_out_of_order_writes());
        assert_eq!(f.sparse_truncate_target_on_pause(), Some(0));

        assert_eq!(f.record_completed(32_768, 32_768), 0);
        assert_eq!(f.completed_bytes(), 65_536);

        // Block 0 arrives -> contiguous checkpoint jumps straight to 96 KiB!
        assert_eq!(f.record_completed(0, 32_768), 98_304);
        assert_eq!(f.contiguous_checkpoint(), 98_304);
        assert_eq!(f.completed_bytes(), 98_304);
        assert!(!f.has_out_of_order_writes());
        assert_eq!(f.sparse_truncate_target_on_pause(), None);
    }

    #[test]
    fn duplicate_and_overlapping_ranges_do_not_double_count() {
        let mut f = ConcurrentRangeFrontier::new(1024);
        f.record_completed(4096, 1024);
        f.record_completed(4096, 1024); // duplicate
        f.record_completed(4608, 1024); // overlaps 4608..5120, extends to 5632
        assert_eq!(f.contiguous_checkpoint(), 1024);
        assert_eq!(f.completed_bytes(), 1024 + (5632 - 4096));
        assert_eq!(f.sparse_truncate_target_on_pause(), Some(1024));

        f.clear_beyond_frontier();
        assert!(!f.has_out_of_order_writes());
        assert_eq!(f.completed_bytes(), 1024);
    }
}
