use super::*;
use crate::chrome::i18n::Messages;
use netcatty_ui::prelude::{NcButton, NcButtonVariant, NcDialog};
use port_forward_quick::{
    format_host_port, resolve_forward_remote_host, DEFAULT_QUICK_FORWARD_BIND_ADDRESS,
};

fn preview(port: &str, bind: &str) -> String {
    let bind = if bind.trim().is_empty() {
        DEFAULT_QUICK_FORWARD_BIND_ADDRESS
    } else {
        bind.trim()
    };
    let port = port.trim();
    match port.parse::<u16>() {
        Ok(value) if value > 0 => format_host_port(bind, value),
        _ => format!("{bind}:{}", if port.is_empty() { "?" } else { port }),
    }
}

fn step_port(delta: i32, window: &mut Window, cx: &mut App) {
    let key = "sp.sys.forward.port";
    let value = UiInputRegistry::value(window.window_handle().window_id(), key, cx);
    let value = if value.is_empty() {
        0
    } else {
        value.parse::<i32>().unwrap_or(i32::MAX)
    };
    let next = value.saturating_add(delta).clamp(1, 65535);
    UiInputRegistry::set_value(key, &next.to_string(), window, cx);
    UiInputRegistry::focus(key, window, cx);
}

pub(super) fn dialog(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let editor = state.forward_editor.as_ref()?;
    let id = editor.id;
    let busy = editor.busy;
    let m = Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let row = &editor.row;
    let remote = resolve_forward_remote_host(&row.proto, &row.bind_addr);
    let mut details = Vec::new();
    if !row.process.is_empty() {
        details.push(row.process.clone());
    } else {
        details.push(row.proto.to_ascii_uppercase());
    }
    if row.pid != 0 {
        details.push(format!("PID {}", row.pid));
    }
    if !row.process.is_empty() {
        details.push(row.proto.to_ascii_uppercase());
    }

    let initial = editor.local.to_string();
    let port = UiInputRegistry::ensure("sp.sys.forward.port", &initial, &initial, window, cx);
    let bind = UiInputRegistry::ensure(
        "sp.sys.forward.bind",
        &editor.bind,
        DEFAULT_QUICK_FORWARD_BIND_ADDRESS,
        window,
        cx,
    );
    let port_text = port.read(cx).value().to_string();
    let bind_text = bind.read(cx).value().to_string();
    let disabled = busy || port_text.trim().is_empty();
    let error = editor.validation.as_ref().or(editor.error.as_ref());
    if editor.validation.is_some() {
        window.use_keyed_state(
            SharedString::from(format!("sp-forward-validation-{id}")),
            cx,
            |w, cx| {
                [&port, &bind].map(|input| {
                    let edit = dispatch.clone();
                    w.subscribe(
                        input,
                        cx,
                        move |_, event: &gpui_kit::component::input::InputEvent, w, cx| {
                            if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                                edit(SidePanelAction::SystemForwardEdited(id), w, cx);
                            }
                        },
                    )
                })
            },
        );
    }
    let focus_port = port.clone();
    let buttons = window.use_keyed_state(
        SharedString::from(format!("sp-forward-buttons-{id}")),
        cx,
        move |w, cx| {
            focus_port.update(cx, |field, cx| {
                field.set_pattern(regex::Regex::new("^[0-9]*$").unwrap(), w, cx);
            });
            w.on_next_frame(move |w, cx| {
                let current = UiInputRegistry::input(
                    w.window_handle().window_id(),
                    "sp.sys.forward.port",
                    cx,
                );
                if current.as_ref() == Some(&focus_port) {
                    focus_port.focus_handle(cx).focus(w, cx);
                    focus_port.update(cx, |field, cx| field.select_all(w, cx));
                }
            });
            std::array::from_fn::<_, 5, _>(|_| cx.focus_handle())
        },
    );
    let [loopback, wildcard, cancel, submit, close] = buttons.read(cx).clone();
    let handles = [
        port.focus_handle(cx),
        loopback,
        wildcard,
        bind.focus_handle(cx),
        cancel,
        submit,
        close.clone(),
    ];
    let preview_box = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(tokens.border.alpha(0.6))
        .bg(tokens.muted.alpha(0.3))
        .px(px(12.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .line_height(px(16.))
                .font_family(MONO_FONT_FAMILY)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(preview(&port_text, &bind_text)),
                )
                .child(
                    Icon::new(IconName::ArrowRight)
                        .size(px(12.))
                        .text_color(tokens.muted_foreground),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(tokens.primary)
                        .child(format_host_port(&remote, row.port)),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(16.5))
                .text_color(tokens.muted_foreground)
                .truncate()
                .child(details.join(" · ")),
        );
    let mut presets = div().flex().gap(px(4.));
    for (index, address) in [DEFAULT_QUICK_FORWARD_BIND_ADDRESS, "0.0.0.0"]
        .into_iter()
        .enumerate()
    {
        let hover = tokens.muted.alpha(0.6);
        let edit = dispatch.clone();
        presets = presets.child(
            div()
                .id(("sp-forward-preset", index))
                .track_focus(&handles[index + 1])
                .role(Role::Button)
                .aria_label(address)
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(10.))
                .line_height(px(15.))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(4.))
                .text_color(tokens.muted_foreground)
                .when(bind_text.trim() == address, |el| {
                    el.bg(tokens.muted)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                })
                .when(!busy, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, w, cx| {
                            UiInputRegistry::set_value("sp.sys.forward.bind", address, w, cx);
                            edit(SidePanelAction::SystemForwardEdited(id), w, cx);
                        })
                })
                .child(address),
        );
    }
    let label = |key| {
        div()
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(m.text(key))
    };
    let field = |input, key| {
        NcInput::new(input, &ui)
            .aria_label(m.text(key))
            .monospace(true)
            .height(px(36.))
            .font_size(px(14.))
            .padding_x(px(2.))
            .disabled(busy)
    };
    let mut number = field(&port, "systemManager.ports.forwardLocalPort");
    if !busy && handles[0].is_focused(window) {
        let mut steps = div()
            .w(px(15.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(tokens.foreground.alpha(0.04))
            .text_color(tokens.muted_foreground);
        for (direction, glyph, delta) in [("up", "▲", 1), ("down", "▼", -1)] {
            let edit = dispatch.clone();
            steps = steps.child(
                div()
                    .id(direction)
                    .role(Role::Button)
                    .aria_label(format!(
                        "{} {delta:+}",
                        m.text("systemManager.ports.forwardLocalPort")
                    ))
                    .text_center()
                    .text_size(px(9.))
                    .line_height(px(9.))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, w, cx| {
                        step_port(delta, w, cx);
                        edit(SidePanelAction::SystemForwardEdited(id), w, cx);
                    })
                    .child(glyph),
            );
        }
        number = number.right_padding(px(12.)).trailing(steps);
    }
    let content = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(preview_box)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .h(px(22.))
                        .flex()
                        .items_end()
                        .child(label("systemManager.ports.forwardLocalPort")),
                )
                .child(number),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label("systemManager.ports.forwardBindAddress"))
                        .child(presets),
                )
                .child(field(&bind, "systemManager.ports.forwardBindAddress")),
        )
        .when_some(error, |el, message| {
            el.child(
                div()
                    .debug_selector(|| "sp-forward-error".into())
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(tokens.destructive)
                    .whitespace_normal()
                    .child(message.clone()),
            )
        });
    let on_cancel = dispatch.clone();
    let on_submit = dispatch.clone();
    let on_close = dispatch.clone();
    let footer = div()
        .flex()
        .justify_end()
        .items_center()
        .gap(px(8.))
        .child(
            NcButton::new("sp-forward-cancel", &ui)
                .track_focus(&handles[4])
                .height(px(40.))
                .font_size(px(14.))
                .label(m.text("common.cancel"))
                .variant(NcButtonVariant::Outline)
                .disabled(busy)
                .on_click(move |_, w, cx| {
                    on_cancel(SidePanelAction::SystemForwardCancel(id), w, cx)
                }),
        )
        .child(
            NcButton::new("sp-forward-submit", &ui)
                .track_focus(&handles[5])
                .height(px(40.))
                .font_size(px(14.))
                .label(m.text(if busy {
                    "systemManager.ports.forwarding"
                } else {
                    "systemManager.ports.forwardAction"
                }))
                .disabled(disabled)
                .loading(busy)
                .on_click(move |_, w, cx| {
                    on_submit(SidePanelAction::SystemForwardSubmit(id), w, cx)
                }),
        );
    Some(
        NcDialog::new(
            "sp-forward-dialog",
            m.text("systemManager.ports.forwardTitle"),
            &ui,
        )
        .shadcn_layout()
        .title_line_height(24.75)
        .backdrop_alpha(0.)
        .width(380.)
        .description(m.format(
            "systemManager.ports.forwardDescWithHost",
            &[("host", &editor.host_label)],
        ))
        .on_dismiss(move |w, cx| on_close(SidePanelAction::SystemForwardCancel(id), w, cx))
        .confirm_keyboard(&close, move |event, w, cx| {
            let index = handles.iter().position(|h| h.is_focused(w)).unwrap_or(6);
            match event.keystroke.key.as_str() {
                "escape" | "tab" | "enter" | "space" if busy => {}
                "up" | "down" if index == 0 && !busy => {
                    step_port(if event.keystroke.key == "up" { 1 } else { -1 }, w, cx);
                    dispatch(SidePanelAction::SystemForwardEdited(id), w, cx);
                }
                "escape" => dispatch(SidePanelAction::SystemForwardCancel(id), w, cx),
                "tab" => {
                    let step = if event.keystroke.modifiers.shift {
                        6
                    } else {
                        1
                    };
                    let mut next = (index + step) % 7;
                    if disabled && next == 5 {
                        next = (next + step) % 7;
                    }
                    handles[next].focus(w, cx);
                }
                "enter" | "space" if index == 1 || index == 2 => {
                    UiInputRegistry::set_value(
                        "sp.sys.forward.bind",
                        if index == 1 {
                            DEFAULT_QUICK_FORWARD_BIND_ADDRESS
                        } else {
                            "0.0.0.0"
                        },
                        w,
                        cx,
                    );
                    dispatch(SidePanelAction::SystemForwardEdited(id), w, cx);
                }
                "enter" | "space" if index == 4 || index == 6 => {
                    dispatch(SidePanelAction::SystemForwardCancel(id), w, cx)
                }
                "enter" | "space"
                    if !disabled && (index == 5 || event.keystroke.key == "enter") =>
                {
                    dispatch(SidePanelAction::SystemForwardSubmit(id), w, cx)
                }
                _ => return,
            }
            cx.stop_propagation();
            w.prevent_default();
        })
        .child(content)
        .footer(footer)
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::preview;
    #[test]
    fn preview_uses_defaults_and_preserves_invalid_input() {
        assert_eq!(preview("", ""), "127.0.0.1:?");
        assert_eq!(preview("65536", " localhost "), "localhost:65536");
        assert_eq!(preview("08443", "::1"), "[::1]:8443");
    }
}
