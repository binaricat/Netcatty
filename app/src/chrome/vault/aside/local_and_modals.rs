use super::*;

/// Official `LocalShellHostDetailsPanel` inline aside (`380px`).
pub fn render_local_shell_aside<V: 'static>(
    input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    aside: &LocalShellAsideView<'_>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
    let on_close = on_action.clone();
    let on_save = on_action.clone();
    let on_save_connect = on_action.clone();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let live_aside_w = aside.width;
    let panel_title = if aside.editing_label.is_some() {
        messages.text("localShell.panel.title.edit").to_owned()
    } else {
        messages.text("localShell.panel.title").to_owned()
    };
    let mut panel = NcAsidePanel::new("local-shell-host-details-panel", panel_title, &ui)
        .layout(aside.layout)
        .track_scroll(aside.content_scroll);
    if let Some(sub) = aside
        .editing_label
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        panel = panel.subtitle(sub.to_owned());
    }
    let cancel = on_action.clone();
    let shells = netcatty_transport::local_pty::cached_local_shells().unwrap_or_default();
    let value = aside.shell_input.read(cx).value();
    let matched = shells.iter().find(|shell| shell.id == value.as_str());
    let help = matched
        .map(|shell| {
            messages
                .text("localShell.field.shellResolved")
                .replace("{command}", &shell.path)
        })
        .unwrap_or_else(|| {
            messages
                .text("localShell.field.shellDefaultDesc")
                .to_owned()
        });
    let mut options = vec![NcComboboxOption::new(
        "",
        messages.text("localShell.field.shellDefault"),
    )];
    options.extend(shells.iter().map(|shell| {
        NcComboboxOption::new(shell.id.clone(), shell.name.clone()).sublabel(shell.path.clone())
    }));
    let field = aside.shell_input.clone();
    let choose = move |value: SharedString, w: &mut Window, cx: &mut App| {
        field.update(cx, |input, cx| input.set_value(value, w, cx));
        HostAsideInteractiveState::update(input_owner, cx, |s| s.open_menu = None);
    };
    let clear = choose.clone();
    let combo = NcCombobox::new("local-shell-program", aside.shell_input, options, &ui)
        .height(40.)
        .icon(IconName::SquareTerminal)
        .aria_label(messages.text("localShell.field.shell"))
        .empty_text(messages.text("localShell.field.shellEmpty"))
        .selected(value.clone())
        .input_text(value.clone())
        .searching(!value.is_empty() && matched.is_none())
        .allow_create(true)
        .create_text(messages.text("common.use"))
        .open(draft.open_menu == Some(AsideOpenMenu::LocalShellProgram))
        .active_index(draft.identity_active_row)
        .on_active_change(move |index, _, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |s| s.identity_active_row = index)
        })
        .on_open_change(move |open, _, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |s| {
                s.open_menu = open.then_some(AsideOpenMenu::LocalShellProgram);
                s.identity_active_row = -1;
            })
        })
        .on_select(choose.clone())
        .on_create(choose)
        .on_clear(move |_, w, cx| clear("".into(), w, cx));
    let label = |key| {
        div()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(messages.text(key))
    };
    panel
        .width(live_aside_w)
        .on_close(cx.listener(move |view, _, window, cx| {
            on_close(view, VaultAction::CloseAside, window, cx);
        }))
        .footer(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(
                    div().flex_1().child(
                        NcButton::new("local-shell-cancel-btn", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .label(messages.text("common.cancel"))
                            .full_width()
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cancel(v, VaultAction::CloseAside, w, cx)
                            })),
                    ),
                )
                .when(aside.editing_label.is_none(), |row| {
                    row.child(
                        NcButton::new("local-shell-save-connect-btn", &ui)
                            .icon(IconName::SquareTerminal)
                            .label(messages.text("localShell.saveAndConnect"))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                on_save_connect(
                                    v,
                                    VaultAction::SaveLocalShellAside { connect: true },
                                    w,
                                    cx,
                                )
                            })),
                    )
                })
                .child(
                    div().flex_1().child(
                        NcButton::new("local-shell-save-btn", &ui)
                            .icon(IconName::Save)
                            .label(messages.text("common.save"))
                            .accessibility_label(messages.text("common.save"))
                            .full_width()
                            .on_click(cx.listener(move |v, _, w, cx| {
                                on_save(
                                    v,
                                    VaultAction::SaveLocalShellAside { connect: false },
                                    w,
                                    cx,
                                )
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
                .child(label("localShell.field.label"))
                .child(NcInput::new(aside.label_input, &ui).size(NcInputSize::HostField)),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(label("localShell.field.shell"))
                .child(combo)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui.muted_foreground)
                        .child(help),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(label("hostDetails.group"))
                .child(group_picker::GroupPicker::new(
                    group_picker::GroupField::Local,
                    aside.selected_group,
                    aside.available_groups,
                    &ui,
                    on_action,
                    cx,
                )),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child({
                    let label = messages.text("localShell.field.startDir");
                    let focus_input = aside.start_dir_input.clone();
                    let clear_input = aside.start_dir_input.clone();
                    let field = div()
                        .id("local-shell-start-dir-row")
                        .role(Role::Group)
                        .aria_label(label)
                        .relative()
                        .w_full()
                        .child(
                            NcInput::new(aside.start_dir_input, &ui)
                                .aria_label(label)
                                .size(NcInputSize::HostField)
                                .right_padding(px(32.)),
                        )
                        .when(
                            !aside.start_dir_input.read(cx).value().is_empty(),
                            |field| {
                                field.child(
                                    div()
                                        .id("local-shell-start-dir-clear")
                                        .debug_selector(|| "local-shell-start-dir-clear".into())
                                        .role(Role::Button)
                                        .aria_label(messages.text("common.reset"))
                                        .focusable()
                                        .tab_index(0)
                                        .absolute()
                                        .right(px(8.))
                                        .top(px(9.))
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_color(ui.muted_foreground)
                                        .hover(move |s| s.text_color(ui.foreground))
                                        .on_click(move |_, w, cx| {
                                            clear_input.update(cx, |s, cx| s.set_value("", w, cx));
                                        })
                                        .child(Icon::new(IconName::Close).size(px(14.))),
                                )
                            },
                        );
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .id("local-shell-start-dir-label")
                                .role(Role::Label)
                                .aria_value(label)
                                .self_start()
                                .text_size(px(14.))
                                .line_height(px(19.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label)
                                .on_click(move |_, window, cx| {
                                    focus_input.update(cx, |field, cx| field.focus(window, cx))
                                }),
                        )
                        .child(field)
                })
                .child({
                    let input = aside.startup_cmd_input.clone();
                    div()
                        .id("local-shell-startup-label")
                        .debug_selector(|| "local-shell-startup-label".into())
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("hostDetails.startupCommand"))
                        .on_click(move |_, window, cx| {
                            input.update(cx, |field, cx| field.focus(window, cx))
                        })
                })
                .child(
                    div()
                        .debug_selector(|| "local-shell-startup-command".into())
                        .child(
                            NcMultilineTextarea::new(aside.startup_cmd_input, &ui)
                                .min_h(80.0)
                                .monospace(true),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(ui.muted_foreground)
                        .child(messages.text("localShell.field.startupCommandDesc")),
                ),
        )
}

// ---------------------------------------------------------------------------
// 6. Upgraded Vault Modals (`NewGroup`, `ImportVaultDialog`, `Export`, `SerialConnectModal`)
// ---------------------------------------------------------------------------

/// Official Vault modal dialogs wrapped in `NcDialog` (`rounded-xl`, zero `rounded_none()`).
pub fn render_vault_modal<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    modal: VaultModal,
    new_group_input: &Entity<InputState>,
    new_group_parent: Option<&str>,
    total_hosts: usize,
    viewport_width: f32,
    import_step: super::super::import_dialog::ImportStep,
    plugin_import: Option<&super::super::import_dialog::PluginImportUi>,
    import_destination: &super::super::import_dialog::DestinationForm,
    import_groups: &[crate::model::HostGroup],
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tokens=&tokens.security_surface();
    let ui = to_ui_tokens(tokens);
    let draft = HostAsideInteractiveState::snapshot(input_owner, cx);

    let messages = crate::chrome::i18n::Messages::current(cx);
    let on_close = on_action.clone();
    let on_cancel = on_action.clone();
    let on_create = on_action.clone();
    let effective_baud = draft.serial_modal_options.baud_edit.unwrap_or(115200.);

    let (title, subtitle, width_px) = match modal {
        VaultModal::NewGroup => (
            messages.text(if new_group_parent.is_some() { "vault.groups.createSubfolder" } else { "vault.groups.createRoot" }),
            messages.text("vault.groups.createDialog.desc"),
            512.0,
        ),
        VaultModal::Import => (
            messages.text(import_step.title()),
            if import_step.description().is_empty() {""} else {messages.text(import_step.description())},
            672.0_f32.min((viewport_width - 32.).max(1.)),
        ),
        VaultModal::Export => (
            "Export Vault",
            "Export your saved vault hosts in a portable format.",
            440.0,
        ),
        VaultModal::Serial => (
            messages.text("serial.modal.title"),
            messages.text("serial.modal.desc"),
            448.0,
        ),
    };

    let body: AnyElement = match modal {
        VaultModal::NewGroup => div()
            .flex()
            .flex_col()
            .py(px(16.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.foreground)
                    .child(messages.text("vault.groups.field.name")),
            )
            .child(NcInput::new(new_group_input, &ui).size(NcInputSize::HostField))
            .when_some(new_group_parent, |row, parent| row.child(div().flex().mt(px(8.)).gap(px(4.)).text_xs().text_color(ui.muted_foreground)
                .child(format!("{}:", messages.text("vault.groups.parentLabel"))).child(div().font_family("monospace").child(parent.to_owned()))))
            .into_any_element(),

        VaultModal::Import => super::super::import_dialog::render(import_step, plugin_import, import_destination, import_groups, &ui, viewport_width, on_action.clone(), cx),
        VaultModal::Export => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ui.muted_foreground)
                    .child(format!("Export {total_hosts} host(s) as:")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .children(
                        [
                            ("CSV", crate::runtime::vault_runtime::ExportFormat::Csv),
                            (
                                "JSON Backup",
                                crate::runtime::vault_runtime::ExportFormat::NetcattyJson,
                            ),
                            (
                                "OpenSSH Config",
                                crate::runtime::vault_runtime::ExportFormat::OpenSshConfig,
                            ),
                        ]
                        .into_iter()
                        .map(|(fmt_label, fmt)| {
                            let on_exp = on_action.clone();
                            div().flex_1().child(
                                NcButton::new(
                                    SharedString::from(format!("vault-exp-{fmt_label}")),
                                    &ui,
                                )
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Sm)
                                .label(fmt_label)
                                .full_width()
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    on_exp(v, VaultAction::ExportVaultFormat(fmt), w, cx);
                                })),
                            )
                        }),
                    ),
            )
            .into_any_element(),

        VaultModal::Serial => {
            let save_config = draft.serial_modal_options.save_config;
            let current_device = {
                let typed = UiInputRegistry::value(input_owner, KEY_SERIAL_MODAL_DEVICE, cx);
                if !typed.trim().is_empty() {
                    typed
                } else {
                    draft.serial_modal_options.selected_port.clone()
                }
            };
            let is_named_pipe = is_windows_named_pipe_path(&current_device);
            let save_label = messages.text("serial.field.saveConfig");
            let save_desc = messages.text("serial.field.saveConfigDesc");
            let cfg_label = messages.text("serial.field.configLabel").to_owned();
            let cfg_placeholder = messages.text("serial.field.configLabelPlaceholder").to_owned();
            div()
                // Electron `SerialConnectModal.tsx:141`: `space-y-4 py-2`.
                .w_full().flex().flex_col().gap(px(16.)).py(px(8.0))
                .child(render_serial_port_field(SerialOptionSurface::Modal, input_owner, &ui, &draft, messages, cx))
                .when(!is_named_pipe, |el| {
                    el.child(render_serial_baud_field(SerialOptionSurface::Modal, input_owner, &ui, &draft, effective_baud, messages, cx))
                })
                .child(render_serial_advanced_section(SerialOptionSurface::Modal, input_owner, &ui, &draft, is_named_pipe, messages))
                .child(
                    div()
                        .w_full()
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(ui.border.alpha(0.60))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            serial_option_checkbox(input_owner, SerialOptionSurface::Modal, "serial-modal-save-config",
                                save_label, save_desc, save_config, &ui, |options, value| options.save_config = value),
                        )
                        .when(save_config, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ui.foreground)
                                            .child(cfg_label),
                                    )
                                    .child(
                                        div().debug_selector(|| "serial-modal-config-label".into()).child(NcRegisteredInput::new(
                                            KEY_SERIAL_MODAL_LABEL,
                                            "",
                                            cfg_placeholder,
                                            &ui,
                                        )
                                        .size(NcInputSize::Default)),
                                    ),
                            )
                        }),
                )
                .into_any_element()
        }
    };

    let on_serial_config = on_action;

    let standard = matches!(modal, VaultModal::NewGroup | VaultModal::Serial);
    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            NcButton::new("vault-modal-cancel", &ui)
                .variant(if standard { NcButtonVariant::Ghost } else { NcButtonVariant::Outline })
                .size(if standard { NcButtonSize::Default } else { NcButtonSize::Sm })
                .when(modal == VaultModal::Serial, |button| button.accessibility_label(messages.text("common.cancel")))
                .label(if modal == VaultModal::Export {
                    "Close"
                } else {
                    messages.text("common.cancel")
                })
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_cancel(view, VaultAction::CloseModal, window, cx);
                })),
        )
        .when(modal == VaultModal::NewGroup, |this| {
            this.child(
                NcButton::new("vault-modal-confirm-group", &ui)
                    .variant(NcButtonVariant::Default)
                    .size(NcButtonSize::Default)
                    .label(messages.text("common.create"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        on_create(view, VaultAction::CreateNewGroup, window, cx);
                    })),
            )
        })
        .when(modal == VaultModal::Serial, |this| {
            let save_config = draft.serial_modal_options.save_config;
            let current_device = {
                let typed = UiInputRegistry::value(input_owner, KEY_SERIAL_MODAL_DEVICE, cx);
                if !typed.trim().is_empty() {
                    typed
                } else {
                    draft.serial_modal_options.selected_port.clone()
                }
            };
            let is_named_pipe = is_windows_named_pipe_path(&current_device);
            let is_valid =
                is_serial_endpoint_path(&current_device)
                    && (is_named_pipe || (effective_baud.is_finite() && effective_baud > 0.0));
            let connect_label = if save_config {
                messages.text("serial.connectAndSave").to_owned()
            } else {
                messages.text("common.connect").to_owned()
            };
            this.child(
                div()
                    .debug_selector(|| "vault-modal-serial-connect".into())
                    .child(
                        NcButton::new("vault-modal-serial-connect", &ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Default)
                            .icon(if save_config { IconName::Save } else { IconName::Cpu })
                            .label(connect_label.clone())
                            .accessibility_label(connect_label)
                            .disabled(!is_valid)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                let save = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                                    .serial_modal_options
                                    .save_config;
                                on_serial_config(
                                    v,
                                    VaultAction::ConnectSerialModal { save },
                                    w,
                                    cx,
                                );
                            })),
                    ),
            )
        });

    let importing = modal == VaultModal::Import && !plugin_import.is_some_and(|p| p.selected.is_some());
    NcDialog::new("vault-modal-dialog", title, &ui)
        .when(importing, |d| d.shadcn_layout().title_in_body().backdrop_alpha(0.)
            .content_padding(24., 24., 24., 24.).bottom_padding(0.).content_gap(16.)
            .child(super::super::import_dialog::heading(import_step, title, subtitle, &ui)))
        .when(modal != VaultModal::NewGroup && !subtitle.is_empty(), |d| d.description(subtitle))
        .when(modal == VaultModal::Import, |d| d.scroll_within_viewport(32.))
        .when(modal == VaultModal::Serial, |d| d.max_height_fraction(0.85))
        // Electron `components/ui/dialog.tsx:16-27`: the overlay has no background, so the serial
        // modal does not dim the window behind it.
        .when(standard, |d| d.backdrop_alpha(0.0))
        .when(modal == VaultModal::NewGroup, |d| d
            .accessibility_label(format!("{title}. {subtitle}"))
            .header_padding(24., 32., 9., 24.))
        // Electron `components/ui/dialog.tsx`: `DialogContent` uses `p-6` and `gap-4`, and the
        // serial title carries an 18px `Usb` icon (`SerialConnectModal.tsx:133-135`).
        .when(standard, |d| d.shadcn_layout())
        .when(modal == VaultModal::Serial, |d| d.title_prefix(Icon::new(IconName::Usb).size(px(18.0))))
        .width(width_px)
        .when(modal != VaultModal::Import, |d| d.footer(footer))
        .on_close(cx.listener(move |view, _, window, cx| {
            on_close(view, VaultAction::CloseModal, window, cx);
        }))
        .child(body)
}

// ---------------------------------------------------------------------------
// 7. `SshCredentialPickerSection` (`components/vault/SshCredentialPickerSection.tsx`)
// ---------------------------------------------------------------------------

pub(super) fn render_ssh_credential_picker_section<V: 'static>(input_owner: gpui_kit::WindowId,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let picker = &draft.credential_picker;
    let hover_bg = ui.secondary.alpha(0.80);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;

    let mut root = div().w_full().flex().flex_col().gap(px(6.0));

    match picker.selected_type {
        None => {
            let messages = crate::chrome::i18n::Messages::current(cx);
            let trigger_label = messages.text("hostDetails.credential.keyCertificate").to_owned();
            let choices = [
                ("ssh-cred-type-key", SshCredentialType::Key, IconName::Key, "hostDetails.credential.key"),
                ("ssh-cred-type-cert", SshCredentialType::Certificate, IconName::Shield, "hostDetails.credential.certificate"),
                ("ssh-cred-type-local-file", SshCredentialType::LocalKeyFile, IconName::FileKey, "hostDetails.credential.localKeyFile"),
            ];
            let ui = *ui;
            root = root.child(Popover::new("ssh-credential-type")
                .trigger_with(move |_, _, _| div()
                    .id("host-aside-key-cert-btn")
                    .debug_selector(|| "host-aside-key-cert-btn".into())
                    .py(px(4.)).flex().items_center().gap(px(8.)).line_height(px(16.))
                    .cursor_pointer().text_size(px(12.)).text_color(muted)
                    .hover(move |s| s.text_color(fg))
                    .child(Icon::new(IconName::Plus).size(px(12.)))
                    .child(trigger_label.clone()).into_any_element())
                .content(move |_, _, cx| {
                    let owner = cx.weak_entity();
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    div().w(px(200.)).p(px(4.)).rounded(px(RADIUS_MD))
                        .bg(ui.popover).border_1().border_color(ui.border).shadow(ui.popover_shadow())
                        .flex().flex_col().gap(px(2.))
                        .children(choices.iter().map(|&(id, kind, icon, label)| {
                            let owner = owner.clone();
                            div().id(id).debug_selector(move || id.into())
                                .w_full().px(px(12.)).py(px(10.)).flex().items_center().gap(px(12.))
                                .rounded(px(RADIUS_SM)).cursor_pointer().hover(move |s|s.bg(hover_bg))
                                .on_click(move |_, w, cx| {
                                    let _ = owner.update(cx, |p: &mut PopoverState, cx| p.dismiss(w, cx));
                                    match kind {
                                        SshCredentialType::Key => UiInputRegistry::set_value(KEY_HOST_KEY_SEARCH, "", w, cx),
                                        SshCredentialType::Certificate => UiInputRegistry::set_value(KEY_HOST_CERT_SEARCH, "", w, cx),
                                        SshCredentialType::LocalKeyFile => {}
                                    }
                                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                                        s.open_menu = None;
                                        s.credential_picker.choose_type(kind);
                                    });
                                })
                                .child(Icon::new(icon).size(px(16.)).text_color(muted))
                                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM)
                                    .text_color(fg).child(messages.text(label).to_owned()))
                        })).into_any_element()
                }));
        }
        Some(kind @ (SshCredentialType::Key | SshCredentialType::Certificate)) => {
            let (id, key, empty, items, icon) = match kind {
                SshCredentialType::Key => ("ssh-cred-key", KEY_HOST_KEY_SEARCH, "hostDetails.keys.empty", &draft.known_keys, IconName::Key),
                _ => ("ssh-cred-cert", KEY_HOST_CERT_SEARCH, "hostDetails.certs.empty", &draft.known_certs, IconName::Shield),
            };
            if let Some(input) = UiInputRegistry::input(input_owner, key, cx) {
                let messages = crate::chrome::i18n::Messages::current(cx);
                let options = items.iter().map(|item| {
                    NcComboboxOption::new(item.id.clone(), item.label.clone())
                        .sublabel(format_ssh_key_sublabel(&item.key_type, item.key_size)).icon(icon)
                }).collect();
                let open = draft.open_menu == Some(AsideOpenMenu::KeyCert);
                let query = input.read(cx).value().to_string();
                let combo = NcCombobox::new(id, &input, options, ui).height(32.)
                    .icon(icon).open(open).clearable(false)
                    .searching(!query.is_empty()).input_text(query)
                    .empty_text(messages.text(empty).to_owned())
                    .active_index(picker.active_row)
                    .on_active_change(move |index, _, cx| HostAsideInteractiveState::update(input_owner, cx, |s| s.credential_picker.active_row=index))
                    .on_open_change(move |open, w, cx| {
                        if open { w.focus(&input.read(cx).focus_handle(cx), cx); }
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                            s.open_menu = open.then_some(AsideOpenMenu::KeyCert);
                            s.credential_picker.active_row = -1;
                        });
                    })
                    .on_select(move |id, _, cx| HostAsideInteractiveState::update(input_owner, cx, |s| {
                        let items = if kind == SshCredentialType::Key { &s.known_keys } else { &s.known_certs };
                        if let Some(item) = items.iter().find(|k| k.id == id.as_str()) {
                            s.selected_key_label = Some(item.label.clone());
                            s.login_method = if item.is_certificate { "Certificate" } else { "SSH Key" };
                            s.credential_picker.select_key(item);
                        }
                        s.open_menu = None;
                    }));
                root = root.child(div().w_full().flex().items_center().gap(px(4.))
                    .child(div().min_w_0().flex_1().child(combo))
                    .child(NcButton::new("ssh-cred-cancel-type",ui)
                        .variant(NcButtonVariant::Ghost).size(NcButtonSize::IconSm)
                        .icon(IconName::X)
                        .on_click(move |_,_,cx| HostAsideInteractiveState::update(input_owner, cx, |s| {
                            s.credential_picker.selected_type=None;
                            s.open_menu=None;
                        }))));
            }
        }
        Some(SshCredentialType::LocalKeyFile) => {
            root = root.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .on_key_down(|ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "enter" {
                            let val = UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_LOCAL_KEY_PATH, cx);
                            if !val.trim().is_empty() {
                                HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {
                                    s.accept_key_path(&val, LocalKeyFileSource::Input);
                                });
                                UiInputRegistry::set_value(
                                    KEY_HOST_LOCAL_KEY_PATH,
                                    "",
                                    window,
                                    cx,
                                );
                            }
                        }
                    })
                    .child(
                        div().flex_1().min_w_0().child(
                            NcRegisteredInput::new(
                                KEY_HOST_LOCAL_KEY_PATH,
                                "",
                                netcatty_ui::i18n::Messages::current(cx).text("hostDetails.credential.localKeyFilePlaceholder"),
                                ui,
                            )
                            .size(NcInputSize::Sm)
                            .monospace(true),
                        ),
                    )
                    .child(
                        div()
                            .id("ssh-cred-local-browse-wrap")
                            .tooltip(|window, cx| {
                                netcatty_ui::controls::text_tooltip(netcatty_ui::i18n::Messages::current(cx).text("hostDetails.credential.browseKeyFile")).build(window, cx)
                            })
                            .child(
                                NcButton::new("ssh-cred-local-browse", ui)
                                    .variant(NcButtonVariant::Secondary)
                                    .size(NcButtonSize::IconSm)
                                    .icon(IconName::FolderOpen)
                                    .on_click(move |_, _, cx| {
                                        let request = uuid::Uuid::new_v4();
                                        HostAsideInteractiveState::update(input_owner, cx, |s| {
                                            s.credential_picker.browse_request = Some(request);
                                        });
                                        let rx = cx.prompt_for_paths(PathPromptOptions {
                                            files: true,
                                            directories: false,
                                            multiple: false,
                                            prompt: Some(netcatty_ui::i18n::Messages::current(cx).text("hostDetails.credential.localKeyFile").into()),
                                        });
                                        cx.spawn(async move |cx| {
                                            if let Ok(Ok(Some(paths))) = rx.await {
                                                if let Some(first) = paths.first() {
                                                    let path_str =
                                                        first.to_string_lossy().into_owned();
                                                    let _ = cx.update(|cx| {
                                                        HostAsideInteractiveState::update(input_owner,
                                                            cx,
                                                            |s| {
                                                                if s.credential_picker.browse_request == Some(request)
                                                                    && s.credential_picker.selected_type == Some(SshCredentialType::LocalKeyFile) {
                                                                    s.accept_key_path(&path_str, LocalKeyFileSource::Browse);
                                                                }
                                                            },
                                                        );
                                                    });
                                                }
                                            }
                                        })
                                        .detach();
                                    }),
                            ),
                    )
                    .child(
                        NcButton::new("ssh-cred-local-cancel", ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .icon(IconName::X)
                            .on_click(|_, window, cx| {
                                HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {
                                    s.credential_picker.cancel_local_key_file(true);
                                });
                                UiInputRegistry::set_value(
                                    KEY_HOST_LOCAL_KEY_PATH,
                                    "",
                                    window,
                                    cx,
                                );
                            }),
                    ),
            );
        }
    }

    root
}

// ---------------------------------------------------------------------------
// 8. `VaultDeleteConfirmDialog` (`components/vault/VaultDeleteConfirmDialog.tsx`)
// ---------------------------------------------------------------------------

/// Reusable props for `VaultDeleteConfirmDialog` (`02a-128..131`, `VaultDeleteConfirmDialog.test.tsx`).
#[derive(Debug, Clone)]
pub struct VaultDeleteConfirmDialogProps {
    pub title: String,
    pub description: String,
    pub confirm_label: String,
    pub disabled: bool,
}

impl VaultDeleteConfirmDialogProps {
    #[cfg(test)]
    pub fn should_allow_dismiss(&self) -> bool {
        !self.disabled
    }
}

pub fn render_generic_vault_delete_confirm_dialog<V: 'static>(
    tokens: &NetcattyTokens,
    props: &VaultDeleteConfirmDialogProps,
    controls: Option<&[FocusHandle; 3]>,
    on_confirm: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    on_cancel: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tokens=&tokens.security_surface();
    let ui = to_ui_tokens(tokens);
    let disabled = props.disabled;
    let cancel_label = netcatty_ui::i18n::Messages::current(cx).text("common.cancel").to_owned();
    let on_close = on_cancel.clone();
    let mut dialog = NcDialog::new("vault-delete-confirm-dialog", props.title.clone(), &ui);
    if let Some(controls) = controls {
        let focus = controls.clone();
        let confirm = on_confirm.clone();
        let cancel = on_cancel.clone();
        dialog = dialog.confirm_keyboard(&controls[2], cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            let index = focus.iter().position(|h| h.is_focused(w)).unwrap_or(0);
            match ev.keystroke.key.as_str() {
                "tab" => w.focus(&focus[(index + if ev.keystroke.modifiers.shift { 2 } else { 1 }) % 3], cx),
                "enter" | "space" if index == 1 && !disabled => confirm(v, w, cx),
                "enter" | "space" | "escape" if !disabled => cancel(v, w, cx),
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
        }));
    }
    dialog
        .description(props.description.clone())
        .shadcn_layout()
        .backdrop_alpha(0.)
        .title_line_height(20.)
        .title_color(ui.destructive)
        .title_prefix(Icon::new(IconName::TriangleAlert).size(px(20.)).text_color(ui.destructive))
        .width(400.0)
        .dismiss_on_backdrop(!disabled)
        .on_close(cx.listener(move |v, _, w, cx| {
            if !disabled {
                on_close(v, w, cx);
            }
        }))
        .footer(
            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    NcButton::new("vault-delete-confirm-cancel", &ui)
                        .when_some(controls, |button, controls| button.track_focus(&controls[0]))
                        .variant(NcButtonVariant::Outline)
                        .disabled(disabled)
                        .accessibility_label(cancel_label.clone())
                        .label(cancel_label)
                        .on_click(cx.listener(move |v, _, w, cx| {
                            if !disabled {
                                on_cancel(v, w, cx);
                            }
                        })),
                )
                .child(
                    NcButton::new("vault-delete-confirm-submit", &ui)
                        .when_some(controls, |button, controls| button.track_focus(&controls[1]))
                        .variant(NcButtonVariant::Destructive)
                        .disabled(disabled)
                        .accessibility_label(props.confirm_label.clone())
                        .label(props.confirm_label.clone())
                        .on_click(cx.listener(move |v, _, w, cx| {
                            if !disabled {
                                on_confirm(v, w, cx);
                            }
                        })),
                ),
        )
}

pub fn render_vault_delete_confirm_dialog<V: 'static>(
    tokens: &NetcattyTokens,
    count: usize,
    item_summary: &str,
    on_confirm: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_cancel: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let title = if count == 1 {
        messages.text("confirm.deleteHost").replace("{name}", item_summary)
    } else {
        messages.text("vault.hosts.deleteSelected").replace("{count}", &count.to_string())
    };
    NcConfirmDialog::new("vault-delete-confirm-dialog", title, "", &ui)
        .confirm_label(messages.text("action.delete"))
        .cancel_label(messages.text("common.cancel"))
        .destructive(true)
        .on_confirm(cx.listener(move |v, _, w, cx| on_confirm(v, w, cx)))
        .on_cancel(cx.listener(move |v, _, w, cx| on_cancel(v, w, cx)))
}

