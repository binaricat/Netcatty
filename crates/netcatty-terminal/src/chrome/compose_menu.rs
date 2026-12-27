use super::*;
use gpui_kit::{anchored, point, Pixels, Point};

#[derive(Clone, Copy, Debug)]
pub struct ComposeMenuAnchor {
    pub position: Point<Pixels>,
    pub in_input: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum ComposeEdit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

pub(super) fn render<F>(
    anchor: ComposeMenuAnchor,
    show_broadcast: bool,
    checked: bool,
    colors: &TerminalChromeColors,
    messages: netcatty_ui::i18n::Messages,
    dispatch: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let backdrop = dispatch.clone();
    let mut card = div()
        .debug_selector(|| "compose-context-menu".into())
        .w(px(240.))
        .py(px(4.))
        .rounded(px(8.4))
        .border_1()
        .border_color(super::compose_palette::ComposePalette::new(colors.surface_fg, colors.surface_bg).border)
        .bg(colors.surface_bg)
        .text_color(colors.surface_fg)
        .shadow_lg()
        .flex()
        .flex_col()
        .on_mouse_down_out(move |_, w, cx| {
            backdrop(TerminalChromeAction::CloseComposePopover, w, cx)
        })
        // Preserve the editor's selection on press, but wait for a full click
        // before editing the draft or changing password broadcast protection.
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
        })
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
        });
    let item = |id: &'static str, label: &'static str, action: TerminalChromeAction| {
        let cb = dispatch.clone();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .w_full()
            .px(px(10.))
            .py(px(6.))
            .text_size(px(11.)).line_height(px(16.5))
            .cursor_pointer()
            .hover(|s| s.bg(gpui_kit::black().opacity(0.2)))
            .on_click(move |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
                cb(action.clone(), w, cx);
            })
            .child(label)
    };
    if anchor.in_input {
        for (id, label, edit) in [
            ("compose-edit-cut", "terminal.menu.cut", ComposeEdit::Cut),
            ("compose-edit-copy", "terminal.menu.copy", ComposeEdit::Copy),
            (
                "compose-edit-paste",
                "terminal.menu.paste",
                ComposeEdit::Paste,
            ),
            (
                "compose-edit-all",
                "terminal.menu.selectAll",
                ComposeEdit::SelectAll,
            ),
        ] {
            card = card.child(item(
                id,
                messages.text(label),
                TerminalChromeAction::EditCompose(edit),
            ));
        }
    }
    if show_broadcast {
        if anchor.in_input {
            card = card.child(div().my(px(4.)).h(px(1.)).bg(colors.border));
        }
        let cb = dispatch;
        card = card.child(
            div()
                .id("compose-broadcast-passwords")
                .debug_selector(|| "compose-broadcast-passwords".into())
                .w_full()
                .px(px(10.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(11.)).line_height(px(16.5))
                .cursor_pointer()
                .hover(|s| s.bg(gpui_kit::black().opacity(0.2)))
                .on_click(move |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                    cb(
                        TerminalChromeAction::ToggleAllowBroadcastDuringPassword,
                        w,
                        cx,
                    );
                })
                .child(div().w(px(12.)).child(if checked { "✓" } else { "" }))
                .child(messages.text("terminal.composeBar.broadcastAllowPassword")),
        );
    }
    deferred(
        anchored()
            .position(point(anchor.position.x, anchor.position.y))
            .snap_to_window_with_margin(px(4.))
            .child(card),
    )
    .with_priority(120)
    .into_any_element()
}
