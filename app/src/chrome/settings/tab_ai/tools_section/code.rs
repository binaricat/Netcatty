//! Preserve source lines and break long code at the available width.
//! The clipboard callback always receives the unwrapped source.
use gpui_kit::*;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Preview(pub SharedString);

pub(super) struct Line {
    shaped: ShapedLine,
    // Byte offset and advance before each breakable cluster.
    stops: Vec<(usize, Pixels)>,
}

impl Line {
    fn new(text: &str, w: &Window) -> Self {
        let style = w.text_style();
        let shaped = w.text_system().shape_line(
            text.to_owned().into(),
            px(12.),
            &[style.to_run(text.len())],
            None,
        );
        let mut glyphs = shaped.runs.iter().flat_map(|r| &r.glyphs).peekable();
        let mut stops = Vec::new();
        for (i, _) in text.grapheme_indices(true).skip(1) {
            while glyphs.next_if(|g| g.index < i).is_some() {}
            if let Some(g) = glyphs.peek().filter(|g| g.index == i) {
                stops.push((i, g.position.x));
            }
        }
        stops.push((text.len(), shaped.width));
        Self { shaped, stops }
    }

    fn rows(&self, width: Pixels, mut emit: impl FnMut(usize, Pixels)) {
        let mut left = px(0.);
        let mut previous = (0, left);
        for &(index, x) in &self.stops {
            // CSS pre-wrap lets trailing spaces hang beyond the edge.
            if x - left > width
                && previous.1 > left
                && !self.shaped.text[previous.0..index].starts_with(' ')
            {
                emit(previous.0, previous.1 - left);
                left = previous.1;
            }
            previous = (index, x);
        }
        emit(previous.0, previous.1 - left);
    }
}

const HEIGHT: f32 = 20.;

impl Element for Preview {
    type RequestLayoutState = Rc<Vec<Line>>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let lines = Rc::new(
            self.0
                .split('\n')
                .map(|s| Line::new(s.trim_end_matches('\r'), w))
                .collect::<Vec<_>>(),
        );
        let measure = lines.clone();
        let id = w.request_measured_layout(Style::default(), move |known, available, _, _| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(n) => n,
                AvailableSpace::MinContent => px(0.),
                AvailableSpace::MaxContent => px(f32::MAX),
            });
            let mut widest = px(0.);
            let mut height = px(0.);
            for line in measure.iter() {
                line.rows(width, |_, advance| {
                    widest = widest.max(advance);
                    height += px(HEIGHT);
                });
            }
            size(widest, height)
        });
        (id, lines)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        lines: &mut Self::RequestLayoutState,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let mut origin = bounds.origin;
        let clip = w.content_mask().bounds;
        for line in lines.iter() {
            let mut cursor = line.shaped.cursor();
            line.rows(bounds.size.width, |end, _| {
                let row = cursor.take_until(end);
                if !row.text.is_empty()
                    && origin.y + px(HEIGHT) >= clip.top()
                    && origin.y <= clip.bottom()
                {
                    let _ = row.paint(origin, px(HEIGHT), TextAlign::Left, None, w, cx);
                }
                origin.y += px(HEIGHT);
            });
        }
    }
}
