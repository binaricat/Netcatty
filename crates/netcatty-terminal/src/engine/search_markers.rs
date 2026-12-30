//! xterm markers are repositioned by buffer splice events. A full-screen
//! linefeed changes only the origin. On the first splice, keep one pair per
//! visible row (current, original), independent of scrollback and match count.
use std::ops::Range;
use std::sync::Weak;

#[derive(Default)]
pub(super) struct RowMarkers {
    lifetime: Weak<()>,
    first: Option<i64>,
    rows: Vec<(i64, i64)>,
}

impl RowMarkers {
    pub(super) fn reset(&mut self, lifetime: Weak<()>) {
        self.lifetime = lifetime;
        self.first = None;
        self.rows.clear();
    }

    pub(super) fn shift(&mut self, top: i64, height: i32, range: Range<i32>, distance: i64) {
        if range.is_empty() || distance == 0 || !self.live() {
            return;
        }
        if self.first.is_none() {
            self.first = Some(top);
            self.rows
                .extend((top..top + i64::from(height)).map(|r| (r, r)));
        }
        let span = top + i64::from(range.start)..top + i64::from(range.end);
        self.rows.retain_mut(|(current, _)| {
            if !span.contains(current) {
                return true;
            }
            *current += distance;
            span.contains(current)
        });
    }

    fn live(&self) -> bool {
        self.lifetime.strong_count() != 0
    }

    pub(super) fn visible(&self, top: i64, height: usize) -> Vec<i64> {
        let Some(first) = self.first.filter(|_| self.live()) else {
            return Vec::new();
        };
        // Lines already in scrollback at the first splice are never edited.
        // Inserted blanks have no marker, but still occupy a viewport row.
        (top..top + height as i64)
            .map(|line| {
                if line < first {
                    return line;
                }
                self.rows
                    .binary_search_by_key(&line, |&(current, _)| current)
                    .map(|ix| self.rows[ix].1)
                    .unwrap_or(i64::MAX)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::RowMarkers;
    use std::sync::Arc;

    #[::core::prelude::v1::test]
    fn search_paint_overlapping_splices_preserve_sorted_lookups() {
        let lease = Arc::new(());
        let mut markers = RowMarkers::default();
        for first in 0..5 {
            for second in 1..6 {
                for distance in [-8i64, -3, -1, 1, 2, 6] {
                    markers.reset(Arc::downgrade(&lease));
                    let mut reference = [7i64, 8, 9, 10, 11, 12];
                    for (region, shift) in [(first..6, distance), (0..second, -distance), (1..5, 1)]
                    {
                        markers.shift(7, 6, region.clone(), shift);
                        let previous = reference;
                        for to in region.clone() {
                            let from = to - shift as i32;
                            reference[to as usize] = if region.contains(&from) {
                                previous[from as usize]
                            } else {
                                i64::MAX
                            };
                        }
                        assert!(markers.rows.windows(2).all(|w| w[0].0 < w[1].0));
                        assert_eq!(markers.visible(7, 6), reference);
                    }
                }
            }
        }
    }
}
