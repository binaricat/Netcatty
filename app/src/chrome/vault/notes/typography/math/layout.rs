//! Display-only, bounded TeX subset. No macro expansion or external resources.
//! Unrecognised syntax falls back to the entire source rather than silently
//! discarding parts of an expression.
use super::*;

mod parser;
use parser::parse;

#[derive(Debug, PartialEq, Copy, Clone)]
enum Columns {
    Centered,
    Equations,
    Cases,
}

#[derive(Debug, PartialEq)]
enum Atom {
    Text(String),
    Variable(char),
    Row(Vec<Atom>),
    Fraction(Box<Atom>, Box<Atom>),
    Root(Option<String>, Box<Atom>),
    Operator(&'static str),
    Scripts {
        base: Box<Atom>,
        upper: Option<Box<Atom>>,
        lower: Option<Box<Atom>>,
    },
    Matrix {
        fences: (&'static str, &'static str),
        rows: Vec<Vec<Atom>>,
        alignment: Columns,
    },
}

impl Atom {
    fn render(self, size: f32, ui: UiTokens) -> AnyElement {
        let base = div()
            .flex_none()
            .text_size(px(size))
            .line_height(px(size * 1.1));
        let smaller = (size * 0.76).max(8.);
        match self {
            Self::Text(s) => base.whitespace_nowrap().child(s),
            Self::Variable(c) => base.italic().child(c.to_string()),
            Self::Row(items) => base
                .flex()
                .items_center()
                .children(items.into_iter().map(|item| item.render(size, ui))),
            Self::Fraction(top, bottom) => base
                .flex()
                .flex_col()
                .items_center()
                .debug_selector(|| "note-formula-fraction".into())
                .mx(px(2.))
                .child(top.render(size, ui))
                .child(div().w_full().h(px(1.)).bg(ui.foreground))
                .child(bottom.render(size, ui)),
            Self::Root(index, inner) => base
                .flex()
                .items_center()
                .debug_selector(|| "note-formula-root".into())
                .when_some(index, |d, n| {
                    d.child(
                        div()
                            .text_size(px(smaller * 0.8))
                            .pb(px(size * 0.5))
                            .child(n),
                    )
                })
                .child("√")
                .child(
                    div()
                        .border_t_1()
                        .border_color(ui.foreground)
                        .child(inner.render(size, ui)),
                ),
            Self::Operator(name) => base
                .text_size(px(if name.chars().count() == 1 {
                    size * 1.32
                } else {
                    size
                }))
                .child(name),
            Self::Scripts {
                base: value,
                upper,
                lower,
            } => {
                let limits = matches!(*value, Self::Operator(_));
                let top = upper.map(|a| {
                    div()
                        .debug_selector(|| "note-formula-upper".into())
                        .child(a.render(smaller, ui))
                });
                let bottom = lower.map(|a| {
                    div()
                        .debug_selector(|| "note-formula-lower".into())
                        .child(a.render(smaller, ui))
                });
                let content = value.render(size, ui);
                if limits {
                    base.flex()
                        .flex_col()
                        .items_center()
                        .debug_selector(|| "note-formula-limits".into())
                        .children(top)
                        .child(content)
                        .children(bottom)
                } else {
                    let both = top.is_some() && bottom.is_some();
                    let upper_only = !both && top.is_some();
                    base.flex()
                        .child(div().flex().items_center().child(content))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_start()
                                .when(both, |d| d.justify_between())
                                .when(upper_only, |d| d.pb(px(size * 0.5)))
                                .when(!both && !upper_only, |d| d.pt(px(size * 0.5)).justify_end())
                                .children(top)
                                .children(bottom),
                        )
                }
            }
            Self::Matrix {
                fences,
                rows,
                alignment,
            } => {
                let count = rows.len();
                let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
                let mut grid = div()
                    .flex_none()
                    .grid()
                    .grid_cols_max_content(columns as u16)
                    .gap_x(px(if alignment == Columns::Equations {
                        0.
                    } else {
                        size
                    }))
                    .gap_y(px(size * 0.16))
                    .debug_selector(|| "note-formula-matrix".into());
                for (r, row) in rows.into_iter().enumerate() {
                    let mut cells = row.into_iter();
                    for c in 0..columns {
                        let cell = div()
                            .flex()
                            .items_center()
                            .debug_selector(move || format!("note-formula-cell-{r}-{c}"));
                        let cell = match alignment {
                            Columns::Equations if c % 2 == 0 => {
                                cell.justify_end().when(c > 0, |d| d.pl(px(size)))
                            }
                            Columns::Equations => cell.justify_start().pl(px(size * 0.28)),
                            Columns::Cases if c < 2 => cell.justify_start(),
                            _ => cell.justify_center(),
                        };
                        grid = grid.child(cell.children(cells.next().map(|item| {
                            div()
                                .flex()
                                .flex_none()
                                .debug_selector(move || format!("note-formula-content-{r}-{c}"))
                                .child(item.render(size, ui))
                        })));
                    }
                }
                let fence = |s: &'static str| {
                    let height = size * (count as f32 * 1.26).max(1.3);
                    div()
                        .flex_none()
                        .text_size(px(height * 0.85))
                        .line_height(px(height))
                        .child(s)
                };
                base.flex()
                    .items_center()
                    .when(!fences.0.is_empty(), |d| {
                        d.child(fence(fences.0).debug_selector(|| "note-formula-left-fence".into()))
                    })
                    .child(grid)
                    .when(!fences.1.is_empty(), |d| {
                        d.child(
                            fence(fences.1).debug_selector(|| "note-formula-right-fence".into()),
                        )
                    })
            }
        }
        .into_any_element()
    }
}

pub(super) fn formula(source: &str, size: f32, ui: UiTokens) -> AnyElement {
    match parse(source) {
        Some(atom) => atom.render(size, ui),
        None => div()
            .debug_selector(|| "note-formula-literal".into())
            .flex_none()
            .whitespace_nowrap()
            .child(source.to_owned())
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests;
