//! Monaco's selection-only whitespace layer. It uses the document palette's base mode
//! and the same laid-out coordinates as the caret, including wrapped and folded rows.
use super::*;

pub(super) fn overlay(editor: Entity<EditorState>, dark: bool, width: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, w, cx| {
            let state = editor.read(cx);
            let selection = state.selected_range();
            if selection.is_empty() {
                return;
            }
            let (Some(clip), Some(line)) = (state.text_bounds(), state.line_height()) else {
                return;
            };
            let logical_line = line.as_f32().max(1.);
            let first = (-state.scroll_y_f64() / f64::from(logical_line))
                .floor()
                .max(0.) as usize;
            let count = (clip.size.height.as_f32() / logical_line).ceil() as usize + 2;
            let end = (first + count).min(state.display_map().display_row_count());
            let color: Hsla = if dark {
                rgba(0xe3e4e229)
            } else {
                rgba(0x33333333)
            }
            .into();
            w.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
                for row in first..end {
                    let Some(range) = minimap::row_bytes(state, row) else {
                        continue;
                    };
                    let start = range.start.max(selection.start);
                    let stop = range.end.min(selection.end);
                    if start >= stop {
                        continue;
                    }
                    let mut offset = start;
                    // The original stops decorating after 10,000 UTF-16 columns per display line.
                    if start.saturating_sub(range.start) > 40_000 {
                        continue;
                    }
                    let mut utf16 = state
                        .text()
                        .slice(range.start..start)
                        .chars()
                        .map(char::len_utf16)
                        .sum::<usize>();
                    for ch in state.text().slice(start..stop).chars() {
                        if utf16 >= 10_000 {
                            break;
                        }
                        let pos = offset;
                        utf16 += ch.len_utf16();
                        offset += ch.len_utf8();
                        if !matches!(ch, ' ' | '\t') {
                            continue;
                        }
                        let Some(bounds) = state.range_to_bounds(&(pos..pos)) else {
                            continue;
                        };
                        let x = bounds.left();
                        let y = bounds.center().y;
                        if x > clip.right() {
                            break;
                        }
                        if x + px(width) < clip.left() {
                            continue;
                        }
                        if ch == ' ' {
                            let radius = px(width / 7.);
                            let center = point(x + px(width / 2.), y);
                            w.paint_quad(
                                fill(
                                    Bounds::centered_at(center, size(radius * 2., radius * 2.)),
                                    color,
                                )
                                .corner_radii(radius),
                            );
                        } else {
                            let stroke = width / 7.;
                            let stem = width * 0.8;
                            let bottom = stroke / 2.;
                            let arrow = [
                                (0., bottom),
                                (stem, bottom),
                                (0.8 * stem, bottom + 0.2 * stem),
                                (0.9 * stem, bottom + 0.3 * stem),
                                (1.25 * stem, bottom - 0.05 * stem),
                                (1.25 * stem, -bottom + 0.05 * stem),
                                (0.9 * stem, -bottom - 0.3 * stem),
                                (0.8 * stem, -bottom - 0.2 * stem),
                                (stem, -bottom),
                                (0., -bottom),
                            ];
                            let mut path = PathBuilder::fill();
                            path.move_to(point(x + px(arrow[0].0), y + px(arrow[0].1)));
                            for (dx, dy) in arrow.iter().skip(1) {
                                path.line_to(point(x + px(*dx), y + px(*dy)));
                            }
                            path.close();
                            if let Ok(path) = path.build() {
                                w.paint_path(path, color);
                            }
                        }
                    }
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
