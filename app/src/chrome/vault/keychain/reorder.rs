use super::view_cards::KeyCardPalette;
use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
struct Drag {
    id: String,
    label: String,
    identities: bool,
    after: Rc<Cell<bool>>,
    ui: UiTokens,
}

impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded_md()
            .bg(self.ui.background)
            .border_1()
            .border_color(self.ui.border)
            .text_sm()
            .text_color(self.ui.foreground)
            .child(self.label.clone())
    }
}

pub(super) fn attach<V: 'static>(
    row: Stateful<Div>,
    id: &str,
    label: &str,
    identities: bool,
    grid: bool,
    palette: &KeyCardPalette,
    weak: &WeakEntity<V>,
    action: &(impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> Stateful<Div> {
    let target = id.to_owned();
    let selector = format!("kc-{}-{id}", if identities { "identity" } else { "key" });
    let weak = weak.clone();
    let action = action.clone();
    let highlight = palette.ui.primary;
    let marked = target.clone();
    let reverse = grid && palette.rtl;
    row.debug_selector(move || selector)
        .when(palette.can_reorder, |row| {
            row.on_drag(
                Drag {
                    id: target.clone(),
                    label: label.into(),
                    identities,
                    after: Rc::new(Cell::new(false)),
                    ui: palette.ui,
                },
                |drag, _, _, cx| cx.new(|_| drag.clone()),
            )
            .on_drag_move::<Drag>(move |event, _, cx| {
                let pos = event.event.position;
                if event.bounds.contains(&pos) {
                    let center = event.bounds.center();
                    event.drag(cx).after.set(if grid {
                        (pos.x >= center.x) != reverse
                    } else {
                        pos.y >= center.y
                    });
                }
            })
            .drag_over::<Drag>(move |style, drag, _, _| {
                if drag.identities != identities || drag.id == marked {
                    return style;
                }
                match (grid, drag.after.get() != reverse) {
                    (true, true) => style.border_r_2(),
                    (true, false) => style.border_l_2(),
                    (false, true) => style.border_b_2(),
                    (false, false) => style.border_t_2(),
                }
                .border_color(highlight)
            })
            .on_drop(move |drag: &Drag, window, cx| {
                if drag.identities != identities || drag.id == target {
                    return;
                }
                cx.stop_propagation();
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |v, cx| {
                        action(
                            v,
                            KeychainAction::Reorder {
                                identities,
                                source: drag.id.clone(),
                                target: target.clone(),
                                after: drag.after.get(),
                            },
                            window,
                            cx,
                        )
                    });
                }
            })
        })
}
