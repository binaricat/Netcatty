//! CSS tab stops are relative to the current soft line, not to the
//! paragraph. Keep the original shaped offsets until a row is chosen.
use super::*;

struct Tab {
    index: usize,
    x: Pixels,
    advance: Pixels,
}

#[derive(Default)]
pub(super) struct Tabs(Vec<Tab>);

impl Tabs {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn new(line: &ShapedLine, text: &str) -> Self {
        let mut glyphs = line.runs.iter().flat_map(|r| &r.glyphs).peekable();
        let mut tabs = Vec::new();
        for (index, _) in text.match_indices('\t') {
            while glyphs.next_if(|g| g.index < index).is_some() {}
            if let Some(g) = glyphs.next_if(|g| g.index == index) {
                let x = g.position.x;
                let advance = glyphs.peek().map_or(line.width, |next| next.position.x) - x;
                if advance > px(0.) {
                    tabs.push(Tab { index, x, advance });
                }
            }
        }
        Self(tabs)
    }

    fn between(&self, start: usize, end: usize) -> impl Iterator<Item = &Tab> {
        let i = self.0.partition_point(|tab| tab.index < start);
        self.0[i..].iter().take_while(move |tab| tab.index < end)
    }

    pub(super) fn shift(&self, row: Word, until: usize, mut shift: Pixels) -> Pixels {
        if row.end < until && !self.0.is_empty() {
            for tab in self.between(row.end, until) {
                shift = tab.shift(row.left, shift);
            }
        }
        shift
    }

    pub(super) fn place(&self, row: Word, piece: &mut ShapedLine) {
        if self.0.is_empty() {
            return;
        }
        let mut tabs = self.between(row.start, row.end).peekable();
        if tabs.peek().is_none() {
            return;
        }
        // The cursor creates an unshared slice. Never mutate the native
        // text cache or another row.
        let Some(layout) = Arc::get_mut(&mut **piece) else {
            return;
        };
        let mut shift = px(0.);
        for g in layout.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
            while let Some(tab) = tabs.next_if(|tab| tab.index < g.index + row.start) {
                shift = tab.shift(row.left, shift);
            }
            g.position.x += shift;
        }
        layout.width += shift;
    }
}

impl Tab {
    fn shift(&self, left: Pixels, prior: Pixels) -> Pixels {
        let x = self.x - left;
        let interval = self.advance * 8.;
        let next = ((x + prior) / interval).floor() + 1.;
        interval * next - x - self.advance
    }
}
