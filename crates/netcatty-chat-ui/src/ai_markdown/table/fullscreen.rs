//! The portal leaves MessageResponse’s scoped cell rules. The packaged fullscreen table has 16×8px cell padding and one scroll viewport.
use super::*;
use gpui_kit::base::text::markdown_ast::AlignKind;
use gpui_kit::base::{SelectableText, TextSelectionLayer};

pub(super) struct Widths {
    table: std::sync::Weak<Table>,
    viewport: Pixels,
    font: Font,
    widths: Rc<Vec<Pixels>>,
}

fn column_widths(table: &Table, window: &Window) -> Vec<Pixels> {
    let count = table.align.len();
    let mut ideals = vec![px(32.); count];
    let mut minimums = ideals.clone();
    for (row, cells) in table.rows.iter().enumerate() {
        for (column, text) in cells.iter().enumerate() {
            let mut style = window.text_style().clone();
            if row == 0 {
                style.font_weight = FontWeight::SEMIBOLD;
            }
            let measure = |value: &str| {
                window
                    .text_system()
                    .shape_line(
                        value.to_owned().into(),
                        px(14.),
                        &[style.to_run(value.len())],
                        None,
                    )
                    .width
            };
            let width = measure(text) + px(32.);
            ideals[column] = ideals[column].max(width);
            let floor = if row == 0 {
                width
            } else {
                // Browser table layout reserves the width of the longest unbroken word.
                text.split_whitespace()
                    .filter(|word| word.is_ascii())
                    .map(measure)
                    .fold(px(14.), Pixels::max)
                    + px(32.)
            };
            minimums[column] = minimums[column].max(floor);
        }
    }
    let ideal = ideals.iter().copied().sum::<Pixels>();
    let minimum = minimums.iter().copied().sum::<Pixels>();
    let available = (window.viewport_size().width - px(34.)).max(minimum);
    let factor = if available >= ideal {
        1.
    } else if ideal > minimum {
        (available - minimum).as_f32() / (ideal - minimum).as_f32()
    } else {
        0.
    };
    let extra = (available - ideal).max(px(0.));
    ideals
        .into_iter()
        .zip(minimums)
        .map(|(ideal_width, min_width)| {
            min_width
                + (ideal_width - min_width) * factor
                + extra * (ideal_width.as_f32() / ideal.as_f32().max(1.))
        })
        .collect()
}
pub(super) fn grid(
    table: &Arc<Table>,
    options: &Options,
    state: &Entity<Controls>,
    w: &Window,
    cx: &mut App,
) -> AnyElement {
    let t = options.tokens;
    let viewport = w.viewport_size().width;
    let font = w.text_style().font();
    let widths = state.update(cx, |s, _| {
        let table_key = Arc::downgrade(table);
        if let Some(cache) = &s.grid_widths {
            if cache.table.ptr_eq(&table_key) && cache.viewport == viewport && cache.font == font {
                return cache.widths.clone();
            }
        }
        let widths = Rc::new(column_widths(table, w));
        s.grid_widths = Some(Widths {
            table: table_key,
            viewport,
            font,
            widths: widths.clone(),
        });
        widths
    });
    let width = widths.iter().copied().sum::<Pixels>() + px(2.);
    let row = |index: usize| {
        let header = index == 0;
        div()
            .id(("ai-full-table-row", index))
            .debug_selector(move || format!("ai-full-table-row-{index}"))
            .role(Role::Row)
            .flex()
            .items_stretch()
            .flex_shrink_0()
            .border_b_1()
            .border_color(t.border)
            .when(header, |el| el.bg(t.muted.alpha(0.8)))
            .children(table.rows[index].iter().enumerate().map(|(column, text)| {
                let source = &table.rich[index][column];
                let align = table.align[column];
                let cell = div()
                    .id(("ai-full-table-cell", column))
                    .role(if header {
                        Role::ColumnHeader
                    } else {
                        Role::Cell
                    })
                    .w(widths[column])
                    .flex_shrink_0()
                    .min_h(px(36.))
                    .px(px(16.))
                    .py(px(8.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(t.foreground.alpha(0.9))
                    .when(header, |el| el.font_weight(FontWeight::SEMIBOLD))
                    .when(align == AlignKind::Right, |el| el.text_right())
                    .when(align == AlignKind::Center, |el| el.text_center());
                if source.is_empty() || source == text {
                    cell.child(SelectableText::new(("table-text", column), text.to_owned()))
                        .into_any_element()
                } else {
                    let link = options.link.clone();
                    cell.child(
                        TextView::markdown(("table-cell-markup", column), source.clone())
                            .selectable(true)
                            .style(super::super::style(t, w))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .on_link_click(move |url, event, w, cx| {
                                if event.standard_click() {
                                    link(url, w, cx);
                                }
                            }),
                    )
                    .into_any_element()
                }
            }))
    };
    let content = div()
        .id("ai-full-table-grid")
        .role(Role::Table)
        .w(width)
        .flex()
        .flex_col()
        .border_1()
        .border_color(t.border)
        .child(TextSelectionLayer)
        .children((0..table.rows.len()).map(row));
    div()
        .id("ai-table-fullscreen-scroll")
        .debug_selector(|| "ai-table-fullscreen-scroll".into())
        .w_full()
        .min_h_0()
        .flex_1()
        .overflow_scroll()
        .child(content)
        .into_any_element()
}
