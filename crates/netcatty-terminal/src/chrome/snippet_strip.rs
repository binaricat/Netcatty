use super::*;
use crate::ComposeSnippet;
use gpui_kit::{AppContext as _, Bounds, Context, Render};
use std::{cell::RefCell, rc::Rc};
#[derive(Clone)]
struct Drag {
    id: String,
    label: String,
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(4.))
            .px(px(8.))
            .text_xs()
            .font_family("JetBrains Mono")
            .child(self.label.clone())
    }
}
pub(super) fn render<F>(
    pinned: Vec<ComposeSnippet>,
    drag_state: Option<&(String, Option<(String, bool)>)>,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let ComposePalette { chip: bg, chip_hover: hover, muted, .. } =
        ComposePalette::new(colors.surface_fg, colors.surface_bg);
    let fg = colors.surface_fg;
    let ids = pinned.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
    let bounds = Rc::new(RefCell::new(Vec::<Bounds<Pixels>>::new()));
    let record = bounds.clone();
    let drop_bounds = bounds.clone();
    let drop_action = on_action.clone();
    let reorder = ids.len() > 1;
    let drop_target = move |x: Pixels, rects: &[Bounds<Pixels>]| {
        for (id, r) in ids.iter().zip(rects) {
            if x < r.center().x {
                return Some((id.clone(), false));
            }
            if x <= r.right() {
                return Some((id.clone(), true));
            }
        }
        ids.last().cloned().map(|id| (id, true))
    };
    let hint = drop_target.clone();
    let move_rects = bounds.clone();
    let track = on_action.clone();
    let mut strip = div()
        .on_children_prepainted(move |rects, _, _| *record.borrow_mut() = rects)
        .id("compose-pinned-snippets")
        .debug_selector(|| "compose-pinned-snippets".into())
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .flex()
        .items_center()
        .gap(px(4.))
        .on_drag_move::<Drag>(move |ev, w, cx| {
            let id = ev.drag(cx).id.clone();
            let target = if ev.bounds.contains(&ev.event.position) {
                hint(ev.event.position.x, &move_rects.borrow()).filter(|(t, _)| t != &id)
            } else {
                None
            };
            track(TerminalChromeAction::QuickSnippetDrag(id, target), w, cx);
        })
        .on_drop(move |drag: &Drag, window, cx| {
            if let Some((id, after)) = drop_target(window.mouse_position().x, &drop_bounds.borrow())
            {
                drop_action(
                    TerminalChromeAction::ReorderQuickSnippet(drag.id.clone(), id, after),
                    window,
                    cx,
                );
            }
            cx.stop_propagation();
        });
    for snippet in pinned {
        let id = snippet.id.clone();
        let unpin = snippet.id.clone();
        let drag = Drag {
            id: id.clone(),
            label: snippet.label.clone(),
        };
        let activate = on_action.clone();
        let remove = on_action.clone();

        let hover_group=SharedString::from(format!("compose-snippet-hover-{id}"));
        let mut chip = div()
            .group(hover_group.clone())
            .id(SharedString::from(format!("quick-chip-{id}")))
            .h(px(24.))
            .max_w(px(168.))
            .flex_shrink_0()
            .rounded(px(4.))
            .bg(bg)
            .text_color(fg)
            .flex()
            .items_center()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| {
                cx.stop_propagation()
            });
        if let Some((active, target)) = drag_state {
            if active == &id {
                chip = chip.opacity(0.45);
            }
            if let Some((target, after)) = target {
                if target == &id {
                    let mark = div()
                        .debug_selector(|| {
                            format!("quick-drop-{}", if *after { "after" } else { "before" })
                        })
                        .absolute()
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(px(2.))
                        .rounded_full()
                        .bg(fg);
                    chip = chip.relative().child(if *after {
                        mark.right_0()
                    } else {
                        mark.left_0()
                    });
                }
            }
        }
        let tooltip_title = snippet.label.clone();
        let unpin_label = snippet.label.clone();
        let preview = snippet.command.lines().next().unwrap_or("").to_owned();
        let debug = id.clone();
        let label = div()
            .id(SharedString::from(format!("quick-label-{id}")))
            .debug_selector(|| format!("quick-snippet-{debug}"))
            .role(gpui_kit::Role::Button)
            .aria_label(snippet.label.clone())
            .px(px(8.))
            .min_w_0()
            .truncate()
            .font_family("JetBrains Mono")
            .text_size(px(10.))
            .cursor_pointer()
            .when(drag_state.is_none(), |label| {
                label.hoverable_tooltip(move |w, cx| {
                    let hint = messages.text("terminal.composeBar.snippetClickHint");
                    let title = tooltip_title.clone();
                    let first = preview.clone();
                    gpui_kit::component::tooltip::Tooltip::element(move |window, _| {
                        div()
                            .max_w((window.viewport_size().width - px(64.)).clamp(px(1.), px(320.)))
                            .whitespace_normal()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("pinned-preview")
                                    .debug_selector(|| "pinned-preview".into())
                                    .max_h((window.viewport_size().height * 0.5).min(px(180.)))
                                    .overflow_y_scroll()
                                    .child(div().font_weight(FontWeight::MEDIUM).child(title.clone()))
                                    .child(div().mt(px(2.)).text_size(px(10.))
                                        .font_family("JetBrains Mono").opacity(0.8)
                                        .debug_selector(|| "pinned-command".into())
                                        .child(first.clone())),
                            )
                            .child(div().mt(px(4.)).text_size(px(10.)).opacity(0.6)
                                .debug_selector(|| "pinned-click-hint".into()).child(hint))
                    })
                    .build(w, cx)
                })
            })
            .when(reorder, |d| {
                d.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
            })
            .child(snippet.label)
            .on_click(move |ev, w, cx| {
                cx.stop_propagation();
                activate(
                    TerminalChromeAction::InsertComposeSnippet {
                        id: id.clone(),
                        send_now: ev.modifiers().shift,
                    },
                    w,
                    cx,
                )
            });
        let debug = unpin.clone();
        strip = strip.child(
            chip.child(label).child(
                div()
                    .id(SharedString::from(format!("quick-unpin-{unpin}")))
                    .debug_selector(|| format!("quick-unpin-{debug}"))
                    .role(gpui_kit::Role::Button)
                    .aria_label(messages.format(
                        "terminal.composeBar.unpinSnippet",
                        &[("label", &unpin_label)],
                    ))
                    .h_full()
                    .w(px(20.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(muted)
                    .opacity(0.4)
                    .group_hover(hover_group,|s|s.opacity(0.7))
                    .hover(|s|s.opacity(1.))
                    .cursor_pointer()
                    .child(Icon::new(IconName::X).size(px(9.)))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        remove(
                            TerminalChromeAction::UnpinComposeSnippet(unpin.clone()),
                            w,
                            cx,
                        )
                    }),
            ),
        );
    }
    strip.into_any_element()
}
