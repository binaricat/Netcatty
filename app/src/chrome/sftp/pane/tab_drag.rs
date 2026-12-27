use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
struct TabDrag {
    owner: EntityId,
    source: SftpPaneSide,
    id: String,
    label: String,
    bg: Hsla,
    fg: Hsla,
}

struct Image {
    tab: TabDrag,
    _escape: Subscription,
    _source: Rc<String>,
}

impl Render for Image {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(self.tab.bg)
            .text_color(self.tab.fg)
            .opacity(0.7)
            .rounded(px(4.))
            .px(px(10.))
            .py(px(5.))
            .text_size(px(12.))
            .max_w(px(184.))
            .truncate()
            .child(self.tab.label.clone())
    }
}

pub(super) fn bar<V: 'static>(
    bar: Stateful<Div>,
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let owner = cx.entity_id();
    let primary = tokens.primary;
    bar.drag_over::<TabDrag>(move |style, drag, _, _| {
        if drag.owner == owner && drag.source != side {
            style.bg(primary.alpha(0.1)).shadow(vec![BoxShadow::new(
                px(0.),
                px(0.),
                primary.alpha(0.4),
            )
            .spread_radius(px(1.))
            .inset()])
        } else {
            style
        }
    })
    .on_drop(cx.listener(move |view, drag: &TabDrag, w, cx| {
        cx.stop_propagation();
        if drag.owner == owner && drag.source != side {
            on_action(
                view,
                SftpAction::MoveTabToOtherSide {
                    side: drag.source,
                    tab_id: drag.id.clone(),
                },
                w,
                cx,
            );
        }
    }))
}

pub(super) fn tab<V: 'static>(
    row: Stateful<Div>,
    tokens: &NetcattyTokens,
    pane: &SftpPaneState,
    index: usize,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let owner = cx.entity_id();
    let side = pane.side;
    let tab = &pane.tabs[index];
    let scroll = pane.strip.handle.clone();
    let target = tab.id.clone();
    let dragging = pane.strip.dragging.clone();
    let source = dragging.borrow().upgrade().filter(|_| cx.has_active_drag());
    let primary = tokens.primary;
    let payload = TabDrag {
        owner,
        source: side,
        id: target.clone(),
        label: tab.label.clone(),
        bg: tokens.popover,
        fg: tokens.popover_foreground,
    };
    row.when(source.as_deref() == Some(&target), |row| row.opacity(0.5))
        .on_drag(payload, move |drag, _, window, cx| {
            let id = Rc::new(drag.id.clone());
            dragging.replace(Rc::downgrade(&id));
            cx.new(|cx| Image {
                tab: drag.clone(),
                _source: id,
                _escape: file_drag::cancel_drag_on_escape(window, cx),
            })
        })
        .child(
            canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .when(source.is_some_and(|id| *id != target), |row| {
            row.child(DropLine {
                index,
                scroll: scroll.clone(),
                primary,
            })
        })
        .on_drop(cx.listener(move |view, drag: &TabDrag, w, cx| {
            cx.stop_propagation();
            if drag.owner != owner {
                return;
            }
            let action = if drag.source != side {
                SftpAction::MoveTabToOtherSide {
                    side: drag.source,
                    tab_id: drag.id.clone(),
                }
            } else if drag.id != target {
                let Some(bounds) = tab_bounds(&scroll, index) else {
                    return;
                };
                SftpAction::ReorderTab {
                    side,
                    dragged: drag.id.clone(),
                    target: target.clone(),
                    after: w.mouse_position().x >= bounds.center().x,
                }
            } else {
                return;
            };
            on_action(view, action, w, cx);
        }))
}

// Use the whole tab (including the divider) for both feedback and drop.
// The absolute keyboard-menu anchor only measures the inner box.
fn tab_bounds(scroll: &ScrollHandle, index: usize) -> Option<Bounds<Pixels>> {
    let mut bounds = scroll.bounds_for_item(index)?;
    bounds.origin += scroll.offset();
    Some(bounds)
}

#[derive(IntoElement)]
struct DropLine {
    index: usize,
    scroll: ScrollHandle,
    primary: Hsla,
}

impl RenderOnce for DropLine {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let pointer = w.mouse_position();
        let Some(bounds) = tab_bounds(&self.scroll, self.index) else {
            return div().absolute().into_any_element();
        };
        if !bounds.contains(&pointer) || !self.scroll.bounds().contains(&pointer) {
            return div().absolute().into_any_element();
        }
        let after = pointer.x >= bounds.center().x;
        div()
            .debug_selector(|| "sftp-tab-drop-line".into())
            .absolute()
            .top(px(4.))
            .bottom(px(4.))
            .w(px(2.))
            .map(|line| if after { line.right_0() } else { line.left_0() })
            .bg(self.primary)
            .shadow(vec![BoxShadow::new(
                px(0.),
                px(0.),
                self.primary.alpha(0.5),
            )
            .blur_radius(px(8.))
            .spread_radius(px(2.))])
            .with_animation(
                if after { "tab-after" } else { "tab-before" },
                Animation::new(std::time::Duration::from_secs(2)).repeat(),
                |line, phase| {
                    let half = 1. - (2. * phase - 1.).abs();
                    let pulse = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.6, 1.);
                    line.opacity(1. - 0.5 * pulse(half))
                },
            )
            .into_any_element()
    }
}
