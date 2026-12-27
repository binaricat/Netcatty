//! VTE merges C0 LF/VT/FF with ESC D/E and CSI B with CSI e.
//! Track each pair independently in the original dispatch order, including
//! synchronized updates. Only the less common alternative allocates bits.
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct DispatchTags {
    indices: VecDeque<u64>,
    head: usize,
    pending: usize,
}

impl DispatchTags {
    pub(super) fn record(&mut self, alternate: bool) {
        if alternate {
            let bit = self.head + self.pending;
            self.indices.resize(bit / 64 + 1, 0);
            self.indices[bit / 64] |= 1 << (bit % 64);
        }
        self.pending += 1;
    }

    pub(super) fn take_default(&mut self) -> bool {
        if self.pending == 0 {
            return false;
        }
        let default_tag = self
            .indices
            .front()
            .is_none_or(|bits| bits & (1 << self.head) == 0);
        self.pending -= 1;
        self.head += 1;
        if self.head == 64 || self.pending == 0 {
            self.indices.pop_front();
            self.head = 0;
            if self.indices.is_empty() && self.indices.capacity() > 64 {
                self.indices = VecDeque::new();
            }
        }
        default_tag
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_feed_tags_preserve_order_across_chunks_and_release_large_frames() {
        let mut feeds = DispatchTags::default();
        for _ in 0..1025 {
            feeds.record(false);
        }
        assert_eq!(feeds.indices.capacity(), 0);
        for i in 0..1010 {
            assert!(feeds.take_default(), "{i}");
        }
        for i in 0..6000 {
            feeds.record(i % 5 == 0);
        }
        for _ in 0..15 {
            assert!(feeds.take_default());
        }
        for i in 0..6000 {
            assert_eq!(feeds.take_default(), i % 5 != 0, "{i}");
        }
        assert_eq!(feeds.indices.capacity(), 0);
    }
}
