//! Rebase sorted find selections across a batch of input edits in byte coordinates.
use std::ops::Range;

#[derive(Debug, Clone, Copy)]
pub struct Edit {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

/// GPUI applies disjoint edits from right to left. Walk each kind of edge
/// from left to right so thousands of selections still take linear time.
/// Insertions at either edge are included in the selection.
pub fn rebase(ranges: &mut [Range<usize>], edits: &[Edit], old_len: usize, new_len: usize) -> bool {
    let mut limit = old_len;
    let mut len = old_len;
    for e in edits {
        if e.old_end > limit || e.start > e.old_end || e.start > e.new_end {
            return false;
        }
        limit = e.start;
        let Some(next) = (len - e.old_end).checked_add(e.new_end) else {
            return false;
        };
        len = next;
    }
    if edits.is_empty() || len != new_len {
        return false;
    }
    for right in [false, true] {
        let mut pending = edits.iter().rev().peekable();
        let (mut before, mut after) = (0, 0);
        for r in ranges.iter_mut() {
            let edge = if right { &mut r.end } else { &mut r.start };
            while let Some(e) = pending.peek() {
                if e.old_end > *edge || (!right && e.start == *edge) {
                    break;
                }
                after += e.new_end - before;
                before = e.old_end;
                pending.next();
            }
            *edge = after
                + match pending.peek() {
                    Some(e) if e.start < *edge => {
                        if right {
                            e.new_end
                        } else {
                            e.start
                        }
                    }
                    _ => *edge,
                }
                - before;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint_replacements_deletion_and_new_typing_keep_the_gap() {
        let mut r = [0..3, 8..11];
        let edit = |start, old_end, new_end| Edit {
            start,
            old_end,
            new_end,
        };
        assert!(rebase(&mut r, &[edit(8, 11, 8), edit(0, 3, 0)], 11, 5));
        assert_eq!(r, [0..0, 5..5]);
        assert!(rebase(&mut r, &[edit(5, 5, 9), edit(0, 0, 4)], 5, 13));
        assert_eq!(r, [0..4, 9..13]);
        assert!(rebase(&mut r, &[edit(9, 13, 10), edit(0, 4, 1)], 13, 7));
        assert_eq!(r, [0..1, 6..7]);
    }
    #[test]
    fn touching_edits_stay_separate_and_invalid_batches_leave_scopes_alone() {
        let mut r = [0..2, 2..5];
        let a = Edit {
            start: 0,
            old_end: 2,
            new_end: 1,
        };
        let b = Edit {
            start: 2,
            old_end: 5,
            new_end: 7,
        };
        assert!(!rebase(&mut r, &[a, b], 5, 6));
        assert_eq!(r, [0..2, 2..5]);
        assert!(rebase(&mut r, &[b, a], 5, 6));
        assert_eq!(r, [0..1, 1..6]);
    }
}
