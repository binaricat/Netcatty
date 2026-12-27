use super::*;

pub(super) fn serial_framing_field(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    messages: netcatty_ui::i18n::Messages,
    id: &'static str,
    label: &'static str,
    menu: AsideOpenMenu,
    value: &str,
    popover: Option<NcSelectPopover>,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            serial_label()
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.foreground)
                .child(messages.text(label)),
        )
        .child(
            serial_select_trigger(
                surface,
                input_owner,
                id,
                menu,
                framing_label(messages, menu, value),
                ui,
            )
            .with_popover(popover.map(|popover| {
                let popover = match surface {
                    SerialOptionSurface::Modal => popover.in_dialog(),
                    SerialOptionSurface::Aside => popover,
                };
                popover.on_close(move |_, cx| {
                    HostAsideInteractiveState::close_open_menu(input_owner, cx);
                })
            })),
        )
}

/// Electron `components/SerialAdvancedOptions.tsx:141-227`: hardware framing, hidden for named pipes.
pub(super) fn render_serial_framing_fields(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    messages: netcatty_ui::i18n::Messages,
) -> Div {
    let draft = surface.options(draft);
    let yellow: Hsla = rgb(0xeab308).into();
    let data_bits_open = draft.open_menu == Some(AsideOpenMenu::SerialDataBits);
    let stop_bits_open = draft.open_menu == Some(AsideOpenMenu::SerialStopBits);
    let parity_open = draft.open_menu == Some(AsideOpenMenu::SerialParity);
    let flow_open = draft.open_menu == Some(AsideOpenMenu::SerialFlow);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .w_full()
                .flex()
                .gap(px(16.0))
                .child(div().flex_1().min_w_0().child(serial_framing_field(
                    surface,
                    input_owner,
                    ui,
                    messages,
                    "serial-data-bits",
                    "serial.field.dataBits",
                    AsideOpenMenu::SerialDataBits,
                    &draft.data_bits.to_string(),
                    data_bits_open.then(|| {
                        serial_select_popover(
                            surface,
                            input_owner,
                            messages,
                            AsideOpenMenu::SerialDataBits,
                            "serial-data-bits-pop",
                            &["5", "6", "7", "8"],
                            draft.data_bits.to_string(),
                            ui,
                            |s, v| s.data_bits = v.parse().unwrap_or(8),
                        )
                    }),
                )))
                .child(div().flex_1().min_w_0().child(serial_framing_field(
                    surface,
                    input_owner,
                    ui,
                    messages,
                    "serial-stop-bits",
                    "serial.field.stopBits",
                    AsideOpenMenu::SerialStopBits,
                    &draft.stop_bits,
                    stop_bits_open.then(|| {
                        serial_select_popover(
                            surface,
                            input_owner,
                            messages,
                            AsideOpenMenu::SerialStopBits,
                            "serial-stop-bits-pop",
                            &["1", "1.5", "2"],
                            draft.stop_bits.to_string(),
                            ui,
                            |s, v| s.stop_bits = v,
                        )
                    }),
                ))),
        )
        .when(draft.stop_bits == "1.5", |this| {
            this.child(
                serial_hint()
                    .text_color(yellow)
                    .child(messages.text("serial.field.stopBits15Warning")),
            )
        })
        .child(serial_framing_field(
            surface,
            input_owner,
            ui,
            messages,
            "serial-parity",
            "serial.field.parity",
            AsideOpenMenu::SerialParity,
            draft.parity,
            parity_open.then(|| {
                serial_select_popover(
                    surface,
                    input_owner,
                    messages,
                    AsideOpenMenu::SerialParity,
                    "serial-parity-pop",
                    &["None", "Even", "Odd", "Mark", "Space"],
                    draft.parity.to_string(),
                    ui,
                    |s, v| s.parity = v,
                )
            }),
        ))
        .child(serial_framing_field(
            surface,
            input_owner,
            ui,
            messages,
            "serial-flow-control",
            "serial.field.flowControl",
            AsideOpenMenu::SerialFlow,
            draft.flow_control,
            flow_open.then(|| {
                serial_select_popover(
                    surface,
                    input_owner,
                    messages,
                    AsideOpenMenu::SerialFlow,
                    "serial-flow-pop",
                    &["None", "XON/XOFF", "RTS/CTS"],
                    draft.flow_control.to_string(),
                    ui,
                    |s, v| s.flow_control = v,
                )
            }),
        ))
}

/// Electron `components/SerialAdvancedOptions.tsx:124-140`: one collapsed `Advanced` section that
/// holds the framing fields and the terminal options; closed until the user opens it.
pub(super) fn render_serial_advanced_section(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    is_named_pipe: bool,
    messages: netcatty_ui::i18n::Messages,
) -> impl IntoElement {
    let open = surface.options(draft).advanced_open;
    let (id, trigger) = match surface {
        SerialOptionSurface::Modal => ("serial-modal-advanced", "serial-modal-advanced-trigger"),
        SerialOptionSurface::Aside => ("serial-aside-advanced", "serial-aside-advanced-trigger"),
    };
    let advanced = messages.text("common.advanced");
    NcCollapsible::new(id, open)
        .trigger(
            div()
                .id(trigger)
                .debug_selector(move || trigger.to_owned())
                .w_full()
                .h(px(36.0))
                .flex()
                .items_center()
                .justify_between()
                .role(Role::Button)
                .aria_label(advanced)
                .aria_expanded(open)
                .focusable()
                .tab_index(0)
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.muted_foreground)
                .child(advanced)
                .child(
                    Icon::new(if open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .size(px(14.0)),
                ),
        )
        .content(
            div()
                .w_full()
                .pt(px(8.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .when(!is_named_pipe, |this| {
                    this.child(render_serial_framing_fields(
                        surface,
                        input_owner,
                        ui,
                        draft,
                        messages,
                    ))
                })
                .child(serial_terminal_options_content(
                    input_owner,
                    surface,
                    ui,
                    draft,
                    messages,
                )),
        )
        .on_open_change(move |open, _, cx| {
            surface.update(input_owner, cx, |options| {
                options.advanced_open = open;
                options.backspace_open = false;
            });
            HostAsideInteractiveState::close_open_menu(input_owner, cx);
        })
}

pub(super) fn serial_select_trigger(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    id: &'static str,
    menu: AsideOpenMenu,
    value: &str,
    ui: &UiTokens,
) -> NcSelectTrigger {
    NcSelectTrigger::new(id, value.to_string(), ui)
        .h(40.0)
        .on_click(move |_, _, cx| {
            surface.update(input_owner, cx, |s| {
                s.open_menu = if s.open_menu == Some(menu) {
                    None
                } else {
                    Some(menu)
                };
            });
        })
}

// The draft stores stable protocol values. Translate only the visible labels.
fn framing_label(messages: netcatty_ui::i18n::Messages, menu: AsideOpenMenu, value: &str) -> &str {
    let key = match (menu, value) {
        (AsideOpenMenu::SerialParity, "None") => "serial.parity.none",
        (AsideOpenMenu::SerialParity, "Even") => "serial.parity.even",
        (AsideOpenMenu::SerialParity, "Odd") => "serial.parity.odd",
        (AsideOpenMenu::SerialParity, "Mark") => "serial.parity.mark",
        (AsideOpenMenu::SerialParity, "Space") => "serial.parity.space",
        (AsideOpenMenu::SerialFlow, "None") => "serial.flowControl.none",
        (AsideOpenMenu::SerialFlow, "XON/XOFF") => "serial.flowControl.xon/xoff",
        (AsideOpenMenu::SerialFlow, "RTS/CTS") => "serial.flowControl.rts/cts",
        _ => return value,
    };
    messages.text(key)
}

pub(super) fn serial_select_popover(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    messages: netcatty_ui::i18n::Messages,
    menu: AsideOpenMenu,
    id: impl Into<gpui_kit::ElementId>,
    options: &'static [&'static str],
    selected: String,
    ui: &UiTokens,
    apply: fn(&mut SerialTerminalOptions, &'static str),
) -> NcSelectPopover {
    let opts = options
        .iter()
        .map(|o| NcSelectOption::new(*o, framing_label(messages, menu, o)))
        .collect();
    NcSelectPopover::new(id, opts, ui)
        .selected(selected)
        .on_select(move |val, _, cx| {
            let chosen = options
                .iter()
                .copied()
                .find(|o| *o == val.as_ref())
                .unwrap_or(options[0]);
            surface.update(input_owner, cx, |s| {
                apply(s, chosen);
                s.open_menu = None;
            });
        })
}

pub(super) fn serial_option_checkbox(
    owner: gpui_kit::WindowId,
    surface: SerialOptionSurface,
    id: &'static str,
    label: &'static str,
    description: &'static str,
    value: bool,
    ui: &UiTokens,
    set: fn(&mut SerialTerminalOptions, bool),
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(value.into())
        .focusable()
        .tab_index(0)
        .cursor_pointer()
        .on_click(move |_, _, cx| surface.update(owner, cx, |options| set(options, !value)))
        .on_key_down(move |event, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                surface.update(owner, cx, |options| set(options, !value));
            }
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    serial_label()
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(
                    serial_hint()
                        .text_color(ui.muted_foreground)
                        .child(description),
                ),
        )
        .child(
            div().flex_shrink_0().child(
                NcCheckbox::new((gpui_kit::ElementId::from(id), "mark"), value, ui)
                    .native_checkbox(16., ui.primary),
            ),
        )
}

pub(super) fn serial_terminal_options_content(
    owner: gpui_kit::WindowId,
    surface: SerialOptionSurface,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    messages: netcatty_ui::i18n::Messages,
) -> Div {
    let options = surface.options(draft);
    let selected = options.backspace_value();
    let del = messages.text("serial.backspace.default");
    let ctrl_h = messages.text("serial.backspace.ctrlH");
    let menu_open = options.backspace_open;
    let form_id = match surface {
        SerialOptionSurface::Aside => KEY_SERIAL_CHARSET,
        SerialOptionSurface::Modal => KEY_SERIAL_MODAL_CHARSET,
    };
    let element_id = gpui_kit::ElementId::from(form_id);
    let content = div()
        .w_full()
        .border_t_1()
        .border_color(ui.border.alpha(0.6))
        .pt(px(8.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    serial_label()
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("serial.field.backspaceBehavior")),
                )
                .child(
                    NcSelectTrigger::new(
                        (element_id.clone(), "backspace"),
                        if options.ctrl_h { ctrl_h } else { del },
                        ui,
                    )
                    .h(40.)
                    .open(menu_open)
                    .on_click(move |_, _, cx| {
                        surface.update(owner, cx, |options| options.backspace_open = !menu_open)
                    }),
                )
                .when(menu_open, |this| {
                    this.child(
                        NcSelectPopover::new(
                            (element_id.clone(), "backspace-options"),
                            vec![
                                NcSelectOption::new("default", del),
                                NcSelectOption::new("ctrl-h", ctrl_h),
                            ],
                            ui,
                        )
                        .selected(selected)
                        .portal_layer(match surface {
                            SerialOptionSurface::Aside => {
                                netcatty_ui::overlay::NcPortalLayer::Default
                            }
                            SerialOptionSurface::Modal => {
                                netcatty_ui::overlay::NcPortalLayer::Dialog
                            }
                        })
                        .on_close(move |_, cx| {
                            surface.update(owner, cx, |options| options.backspace_open = false)
                        })
                        .on_select(move |value, _, cx| {
                            surface.update(owner, cx, |options| {
                                let use_ctrl_h = value.as_ref() == "ctrl-h";
                                options.backspace_changed |= use_ctrl_h != options.ctrl_h;
                                options.ctrl_h = use_ctrl_h;
                                options.backspace_open = false;
                            })
                        }),
                    )
                })
                .child(
                    serial_hint()
                        .text_color(ui.muted_foreground)
                        .child(messages.text("serial.field.backspaceBehaviorDesc")),
                ),
        )
        .child(serial_option_checkbox(
            owner,
            surface,
            "serial-byte-backspace",
            messages.text("serial.field.byteOrientedBackspace"),
            messages.text("serial.field.byteOrientedBackspaceDesc"),
            options.byte_oriented_backspace,
            ui,
            |options, value| options.byte_oriented_backspace = value,
        ))
        .child(serial_option_checkbox(
            owner,
            surface,
            "serial-local-echo",
            messages.text("serial.field.localEcho"),
            messages.text("serial.field.localEchoDesc"),
            options.local_echo,
            ui,
            |options, value| options.local_echo = value,
        ))
        .child(serial_option_checkbox(
            owner,
            surface,
            "serial-line-mode",
            messages.text("serial.field.lineMode"),
            messages.text("serial.field.lineModeDesc"),
            options.line_mode,
            ui,
            |options, value| options.line_mode = value,
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    serial_label()
                        .line_height(px(24.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("serial.field.charset")),
                )
                .child(
                    NcRegisteredInput::new(
                        form_id,
                        "UTF-8",
                        messages.text("hostDetails.charset.placeholder"),
                        ui,
                    )
                    .size(NcInputSize::Sm),
                ),
        );
    content
}
