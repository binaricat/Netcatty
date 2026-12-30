use super::*;

pub(super) fn serial_apply_port(
    surface: SerialOptionSurface,
    window: &mut Window,
    cx: &mut App,
    port: String,
) {
    if matches!(surface, SerialOptionSurface::Modal) {
        super::serial_discovery::prefill_serial_label(&port, window, cx);
    }
    UiInputRegistry::set_value(surface.device(), &port, window, cx);
    surface.update(window.window_handle().window_id(), cx, |s| {
        s.selected_port = port;
        s.port_active = -1;
        s.open_menu = None;
    });
}

/// Electron `parseInt(value, 10)` (`SerialAdvancedOptions.tsx:53`): the leading sign and digits.
pub(super) fn parse_electron_int(text: &str) -> Option<f64> {
    let text = text.trim_start();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let value: f64 = digits[..end].parse().ok()?;
    Some(if negative { -value } else { value })
}

/// `String(number)` for the integers `parseInt` produces.
pub(super) fn format_js_integer(value: f64) -> String {
    if !value.is_finite() {
        return if value > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    if value < 1e21 {
        format!("{value:.0}")
    } else {
        format!("{value:e}").replace('e', "e+")
    }
}

/// The `u32` the native layer opens the port with: Electron's number truncated to 32 bits.
pub fn serial_baud_to_u32(value: f64) -> u32 {
    (value % 4_294_967_296.0) as u32
}

pub(super) fn serial_apply_baud(
    surface: SerialOptionSurface,
    window: &mut Window,
    cx: &mut App,
    text: String,
    current_label: &str,
) {
    let owner = window.window_handle().window_id();
    // Electron `SerialAdvancedOptions.tsx:53-59`: `parseInt(val, 10)`, kept when it is above zero;
    // an empty or non-positive value leaves `baudRate` unchanged.
    // `combobox.tsx`: clearing leaves the input empty; any other value shows `String(baudRate)`.
    let parsed = parse_electron_int(&text).filter(|rate| *rate > 0.0);
    let shown = if text.trim().is_empty() {
        String::new()
    } else {
        match parsed {
            Some(rate) => format_js_integer(rate),
            None => current_label.to_owned(),
        }
    };
    UiInputRegistry::set_value(surface.baud(), &shown, window, cx);
    surface.update(owner, cx, |s| {
        if let Some(rate) = parsed {
            s.baud_edit = Some(rate);
        }
        s.baud_active = -1;
        s.open_menu = None;
    });
}

/// Electron `Label` (`text-sm font-medium leading-none`): 14px text on a 14px line. `text_sm()`
/// is rem-based and the kit root ties rem to `theme.font_size` (13px), so it renders 11.4px.
pub(super) fn serial_label() -> Div {
    div().text_size(px(14.0)).line_height(px(14.0))
}

/// Electron `text-xs` paragraphs: 12px text on a 16px line (`text_xs()` would render 9.75px).
pub(super) fn serial_hint() -> Div {
    div().text_size(px(12.0)).line_height(px(16.0))
}

/// Electron `components/serial/SerialPortField.tsx`: label row with a ghost Refresh button, a
/// closed `Combobox` (`components/ui/combobox.tsx`) whose popover lists the detected ports, the
/// named-pipe hint, and the invalid-value error.
pub(super) fn render_serial_port_field(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    messages: netcatty_ui::i18n::Messages,
    cx: &mut App,
) -> Div {
    let draft = surface.options(draft);
    let modal = matches!(surface, SerialOptionSurface::Modal);
    let typed = UiInputRegistry::value(input_owner, surface.device(), cx);
    let value = if typed.trim().is_empty() {
        draft.selected_port.clone()
    } else {
        typed
    };
    let open = draft.open_menu == Some(AsideOpenMenu::SerialPort);
    let control = match UiInputRegistry::input(input_owner, surface.device(), cx) {
        Some(input) => {
            let query = input.read(cx).value().to_string();
            let mut active = draft.port_active;
            if query != draft.port_query {
                // Electron `combobox.tsx`: typing resets the active row.
                active = -1;
                surface.update(input_owner, cx, |s| {
                    s.port_query = query.clone();
                    s.port_active = -1;
                });
            }
            let options = draft
                .ports
                .iter()
                .map(|port| {
                    let option =
                        NcComboboxOption::new(port.port_name.clone(), port.port_name.clone());
                    match port.manufacturer.as_deref().filter(|name| !name.is_empty()) {
                        Some(name) => option.sublabel(name.to_owned()),
                        None => option,
                    }
                })
                .collect();
            let focus_input = input.clone();
            NcCombobox::new("serial-port-combobox", &input, options, ui)
                .icon(IconName::Usb)
                .open(open)
                .clearable(true)
                .searching(query != draft.selected_port)
                .input_text(query.clone())
                .selected(draft.selected_port.clone())
                .active_index(active)
                .empty_text(messages.text("serial.noPorts").to_owned())
                .allow_create(true)
                .create_text(messages.text("common.use").to_owned())
                .when(matches!(surface, SerialOptionSurface::Modal), |combo| {
                    combo.in_dialog()
                })
                .on_open_change(move |open, window, cx| {
                    let owner = window.window_handle().window_id();
                    if open {
                        window.focus(&focus_input.read(cx).focus_handle(cx), cx);
                    } else {
                        // Electron `combobox.tsx`: closing without a choice restores the selected label.
                        let selected = surface
                            .options(&HostAsideInteractiveState::snapshot(owner, cx))
                            .selected_port
                            .clone();
                        if focus_input.read(cx).value().to_string() != selected {
                            UiInputRegistry::set_value(surface.device(), &selected, window, cx);
                        }
                    }
                    surface.update(owner, cx, |s| {
                        s.port_active = -1;
                        s.open_menu = open.then_some(AsideOpenMenu::SerialPort);
                    });
                })
                .on_active_change(move |index, _, cx| {
                    surface.update(input_owner, cx, |s| s.port_active = index);
                })
                .on_select(move |chosen, window, cx| {
                    serial_apply_port(surface, window, cx, chosen.to_string())
                })
                .on_create(move |typed, window, cx| {
                    serial_apply_port(surface, window, cx, typed.to_string())
                })
                .on_clear(move |_, window, cx| {
                    serial_apply_port(surface, window, cx, String::new())
                })
                .into_any_element()
        }
        None => NcRegisteredInput::new(
            surface.device(),
            &value,
            messages.text("serial.field.selectPort"),
            ui,
        )
        .size(NcInputSize::Default)
        .into_any_element(),
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    serial_label()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.foreground)
                        .child(messages.text("serial.field.port")),
                )
                .child(
                    NcButton::new("serial-refresh-ports", ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Xs)
                        // Electron `SerialPortField.tsx:41-44`: `h-6 px-2 text-xs` with a 12px icon.
                        .height(px(24.0))
                        .icon_size(px(12.0))
                        .font_size(px(12.0))
                        .when(modal, |button| button.icon(IconName::RefreshCw))
                        .disabled(
                            draft
                                .scan
                                .as_ref()
                                .is_some_and(|pending| pending.strong_count() != 0),
                        )
                        .label(messages.text("common.refresh"))
                        .on_click(move |_, window, cx| {
                            HostAsideInteractiveState::refresh_serial_ports(modal, window, cx);
                        }),
                ),
        )
        .child(control)
        .child(
            serial_hint()
                .text_color(ui.muted_foreground)
                .child(messages.text("serial.field.namedPipeHint")),
        )
        .when(
            !value.is_empty() && !is_serial_endpoint_path(&value),
            |this| {
                this.child(
                    serial_hint()
                        .text_color(ui.destructive)
                        .child(messages.text("serial.field.customPortPlaceholder")),
                )
            },
        )
}

/// Electron `components/SerialAdvancedOptions.tsx:40-72` (`SerialBaudRateField`).
pub(super) fn render_serial_baud_field(
    surface: SerialOptionSurface,
    input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    baud: f64,
    messages: netcatty_ui::i18n::Messages,
    cx: &mut App,
) -> Div {
    let draft = surface.options(draft);
    const RATES: [u32; 12] = [
        300, 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600,
    ];
    let selected = format_js_integer(baud);
    let restore_label = selected.clone();
    let open = draft.open_menu == Some(AsideOpenMenu::SerialBaud);
    let control = match UiInputRegistry::input(input_owner, surface.baud(), cx) {
        Some(input) => {
            let query = input.read(cx).value().to_string();
            let mut active = draft.baud_active;
            if query != draft.baud_query {
                active = -1;
                surface.update(input_owner, cx, |s| {
                    s.baud_query = query.clone();
                    s.baud_active = -1;
                });
            }
            let options = RATES
                .iter()
                .map(|rate| NcComboboxOption::new(rate.to_string(), rate.to_string()))
                .collect();
            let focus_input = input.clone();
            NcCombobox::new("serial-baud-combobox", &input, options, ui)
                .open(open)
                .clearable(true)
                .searching(query != selected)
                .input_text(query)
                .selected(selected.clone())
                .active_index(active)
                .empty_text(messages.text("serial.field.baudRateEmpty").to_owned())
                .allow_create(true)
                .create_text(messages.text("common.use").to_owned())
                .when(matches!(surface, SerialOptionSurface::Modal), |combo| {
                    combo.in_dialog()
                })
                .on_open_change(move |open, window, cx| {
                    let owner = window.window_handle().window_id();
                    if open {
                        window.focus(&focus_input.read(cx).focus_handle(cx), cx);
                    } else {
                        // Electron `combobox.tsx`: closing without a choice restores the selected label.
                        let chosen = surface
                            .options(&HostAsideInteractiveState::snapshot(owner, cx))
                            .baud_edit
                            .map(format_js_integer)
                            .unwrap_or_else(|| restore_label.clone());
                        if focus_input.read(cx).value().to_string() != chosen {
                            UiInputRegistry::set_value(surface.baud(), &chosen, window, cx);
                        }
                    }
                    surface.update(owner, cx, |s| {
                        s.baud_active = -1;
                        s.open_menu = open.then_some(AsideOpenMenu::SerialBaud);
                    });
                })
                .on_active_change(move |index, _, cx| {
                    surface.update(input_owner, cx, |s| s.baud_active = index);
                })
                .on_select({
                    let label = selected.clone();
                    move |chosen, window, cx| {
                        serial_apply_baud(surface, window, cx, chosen.to_string(), &label)
                    }
                })
                .on_create({
                    let label = selected.clone();
                    move |typed, window, cx| {
                        serial_apply_baud(surface, window, cx, typed.to_string(), &label)
                    }
                })
                .on_clear({
                    let label = selected;
                    move |_, window, cx| {
                        serial_apply_baud(surface, window, cx, String::new(), &label)
                    }
                })
                .into_any_element()
        }
        None => NcRegisteredInput::new(
            surface.baud(),
            &selected,
            messages.text("serial.field.baudRatePlaceholder"),
            ui,
        )
        .size(NcInputSize::Default)
        .into_any_element(),
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            serial_label()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.foreground)
                .child(messages.text("serial.field.baudRate")),
        )
        .child(control)
        .when(
            baud > 0.0 && !RATES.iter().any(|rate| f64::from(*rate) == baud),
            |this| {
                this.child(
                    serial_hint()
                        .text_color(ui.muted_foreground)
                        .child(messages.text("serial.field.customBaudRate")),
                )
            },
        )
}

pub fn render_serial_host_aside<V: 'static>(
    input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    aside: &HostAsideView<'_>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
    let baud = draft
        .serial_aside_options
        .baud_edit
        .unwrap_or(f64::from(aside.serial_baud));

    let on_close = on_action.clone();
    let on_cancel = on_action.clone();
    let on_save = on_action.clone();
    let messages = crate::chrome::i18n::Messages::current(cx);

    let current_device = {
        let typed = UiInputRegistry::value(input_owner, KEY_SERIAL_DEVICE, cx);
        if !typed.trim().is_empty() {
            typed
        } else {
            draft.serial_aside_options.selected_port.clone()
        }
    };
    let is_named_pipe = is_windows_named_pipe_path(&current_device);
    let is_valid = is_serial_endpoint_path(&current_device)
        && (is_named_pipe || (baud.is_finite() && baud > 0.));
    let current_label = aside
        .script_source
        .map(|host| host.label.as_str())
        .unwrap_or_default();
    let panel_title = messages.text("serial.edit.title");
    let live_aside_w = aside.width;
    let mut panel = NcAsidePanel::new("serial-host-aside", panel_title, &ui)
        .layout(aside.layout)
        .track_scroll(aside.content_scroll)
        .width(live_aside_w)
        .on_close(cx.listener(move |v, _, w, cx| {
            on_close(v, VaultAction::CloseAside, w, cx);
        }))
        .footer(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(
                    div().flex_1().child(
                        NcButton::new("serial-aside-cancel-btn", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Default)
                            .label(messages.text("common.cancel"))
                            .accessibility_label(messages.text("common.cancel"))
                            .full_width()
                            .on_click(cx.listener(move |v, _, w, cx| {
                                on_cancel(v, VaultAction::CloseAside, w, cx);
                            })),
                    ),
                )
                .child(
                    div().flex_1().child(
                        NcButton::new("serial-aside-save-btn", &ui)
                            .icon(IconName::Save)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Default)
                            .label(messages.text("common.save"))
                            .accessibility_label(messages.text("common.save"))
                            .disabled(!is_valid)
                            .full_width()
                            .on_click(cx.listener(move |v, _, w, cx| {
                                on_save(v, VaultAction::SaveSerialAside, w, cx);
                            })),
                    ),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    serial_label()
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("serial.field.configLabel")),
                )
                .child(
                    NcRegisteredInput::new(
                        KEY_SERIAL_LABEL,
                        "",
                        messages.text("serial.field.configLabelPlaceholder"),
                        &ui,
                    )
                    .size(NcInputSize::HostField),
                ),
        )
        .child(render_serial_port_field(
            SerialOptionSurface::Aside,
            input_owner,
            &ui,
            &draft,
            messages,
            cx,
        ));
    if !is_named_pipe {
        panel = panel.child(render_serial_baud_field(
            SerialOptionSurface::Aside,
            input_owner,
            &ui,
            &draft,
            baud,
            messages,
            cx,
        ));
    }
    panel = panel.child(serial_credentials::section(input_owner, &draft, &ui, cx));
    // A duplicate has a source host but does not yet have a persisted editing ID.
    if aside.script_source.is_some() || aside.editing_host_id.is_some() {
        panel = panel
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(14.))
                            .line_height(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(Icon::new(IconName::Tag).size(px(14.)))
                            .child(messages.text("hostDetails.tags").to_owned()),
                    )
                    .child(tag_picker::TagPicker {
                        id: "serial-aside-tags",
                        placeholder: messages.text("hostDetails.addTag"),
                        create_text: messages.text("hostDetails.createTag"),
                        tags: draft.tags.clone(),
                        known_tags: draft.known_tags.clone(),
                        ui,
                    }),
            )
            .child(host_notes::HostNotes {
                owner: input_owner,
                ui,
                surface: host_notes::Surface::Serial,
                visible: true,
                preview: draft.notes_preview,
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        serial_label()
                            .font_weight(FontWeight::MEDIUM)
                            .child(messages.text("hostDetails.group").to_owned()),
                    )
                    .child(group_picker::GroupPicker::new(
                        group_picker::GroupField::Serial,
                        aside.selected_group,
                        aside.available_groups,
                        &ui,
                        on_action.clone(),
                        cx,
                    )),
            );
    }
    if !current_label.trim().is_empty() {
        panel = panel.subtitle(current_label.to_owned());
    }
    panel.child(render_serial_advanced_section(
        SerialOptionSurface::Aside,
        input_owner,
        &ui,
        &draft,
        is_named_pipe,
        messages,
    ))
}
