use super::*;

fn serial_config_from_form(
    options: &SerialTerminalOptions,
    device: String,
    baud_rate: u32,
) -> netcatty_domain::models::SerialConfig {
    use netcatty_domain::models::{SerialConfig, SerialFlowControl, SerialParity};
    SerialConfig {
        path: device,
        baud_rate,
        data_bits: Some(options.data_bits),
        stop_bits: options.stop_bits.parse().ok(),
        parity: Some(match options.parity {
            "Odd" => SerialParity::Odd,
            "Even" => SerialParity::Even,
            "Mark" => SerialParity::Mark,
            "Space" => SerialParity::Space,
            _ => SerialParity::None,
        }),
        flow_control: Some(match options.flow_control {
            "RTS/CTS" => SerialFlowControl::RtsCts,
            "XON/XOFF" => SerialFlowControl::XonXoff,
            _ => SerialFlowControl::None,
        }),
        local_echo: Some(options.local_echo),
        line_mode: Some(options.line_mode),
        backspace_behavior: Some(options.backspace_value().into()),
        byte_oriented_backspace: Some(options.byte_oriented_backspace),
        extras: Default::default(),
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn open_new_serial_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_host_editor_surface(cx);
        let input_owner = window.window_handle().window_id();
        self.vault_dropdown = None;
        self.aside_editing_host_id = None;
        self.host_form_initial = None;
        self.plugin_host_draft = None;
        self.aside_group = if self.work_editor_active {
            String::new()
        } else {
            self.vault_selected_group_path.clone().unwrap_or_default()
        };
        self.open_vault_aside(VaultAsideKind::Serial, cx);
        self.aside_serial_baud = 115200;
        UiInputRegistry::remove_prefix(input_owner, "serial-aside.", cx);
        HostAsideInteractiveState::reset_for_host(
            Vec::new(),
            None,
            self.all_host_labels(),
            window,
            cx,
        );
        let group_uses_ctrl_h = self.serial_group_uses_ctrl_h(&self.aside_group);
        HostAsideInteractiveState::update(input_owner, cx, |draft| {
            draft.serial_aside_options.ctrl_h = group_uses_ctrl_h;
        });
        let messages = netcatty_ui::i18n::Messages::current(cx);
        UiInputRegistry::ensure(
            KEY_SERIAL_DEVICE,
            "",
            messages.text("serial.field.selectPort"),
            window,
            cx,
        );
        UiInputRegistry::ensure(
            KEY_SERIAL_BAUD,
            "115200",
            messages.text("serial.field.baudRatePlaceholder"),
            window,
            cx,
        );
        HostAsideInteractiveState::refresh_serial_ports(false, window, cx);
        serial_credentials::register(window, cx);
        UiInputRegistry::ensure(KEY_SERIAL_CHARSET, "UTF-8", "", window, cx);
    }

    pub(in crate::shell) fn serial_group_uses_ctrl_h(&self, path: &str) -> bool {
        self.vault_runtime.as_ref().is_some_and(|vault| {
            netcatty_domain::host_tree::inherited_group_config(path, &vault.payload().group_configs)
                .backspace_behavior
                .as_deref()
                == Some("ctrl-h")
        })
    }

    pub(in crate::shell) fn open_device_form(
        &mut self,
        h: &Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        if let Some(serial) = &h.serial_config {
            self.open_new_serial_form(window, cx);
            self.aside_serial_baud = if serial.baud_rate != 0 {
                serial.baud_rate
            } else {
                h.port.filter(|p| *p > 0).map(u32::from).unwrap_or(115200)
            };
            UiInputRegistry::ensure(
                KEY_SERIAL_LABEL,
                &h.label,
                netcatty_ui::i18n::Messages::current(cx)
                    .text("serial.field.configLabelPlaceholder"),
                window,
                cx,
            );

            HostAsideInteractiveState::update(input_owner, cx, |s| {
                s.serial_aside_options.data_bits = serial.data_bits.unwrap_or(8);
                s.serial_aside_options.stop_bits = match serial.stop_bits {
                    Some(2.) => "2",
                    Some(1.5) => "1.5",
                    _ => "1",
                };
                s.serial_aside_options.local_echo = serial.local_echo.unwrap_or(false);
                s.serial_aside_options.line_mode = serial.line_mode.unwrap_or(false);
                s.serial_aside_options.byte_oriented_backspace =
                    serial.byte_oriented_backspace.unwrap_or(false);
                s.serial_aside_options.parity = match serial.parity {
                    Some(netcatty_domain::models::SerialParity::Even) => "Even",
                    Some(netcatty_domain::models::SerialParity::Odd) => "Odd",
                    Some(netcatty_domain::models::SerialParity::Mark) => "Mark",
                    Some(netcatty_domain::models::SerialParity::Space) => "Space",
                    _ => "None",
                };
                s.serial_aside_options.flow_control = match serial.flow_control {
                    Some(netcatty_domain::models::SerialFlowControl::XonXoff) => "XON/XOFF",
                    Some(netcatty_domain::models::SerialFlowControl::RtsCts) => "RTS/CTS",
                    _ => "None",
                };
            });
        } else if crate::runtime::vault_runtime::domain_host_to_ui(h).protocol
            == HostProtocol::Serial
        {
            self.open_new_serial_form(window, cx);
            if let Some(baud) = h.port.filter(|&baud| baud > 0) {
                self.aside_serial_baud = u32::from(baud);
            }
            UiInputRegistry::ensure(
                KEY_SERIAL_LABEL,
                &h.label,
                netcatty_ui::i18n::Messages::current(cx)
                    .text("serial.field.configLabelPlaceholder"),
                window,
                cx,
            );
        } else {
            self.open_new_local_shell_aside(window, cx);
            for (input, value) in [
                (&self.local_label_input, Some(&h.label)),
                (&self.local_shell_input, h.local_shell.as_ref()),
                (&self.local_start_dir_input, h.local_start_dir.as_ref()),
            ] {
                input.update(cx, |s, cx| {
                    s.set_value(value.map(String::as_str).unwrap_or(""), window, cx)
                });
            }
            self.local_startup_cmd_input.update(cx, |input, cx| {
                input.set_value(h.startup_command.as_deref().unwrap_or_default(), window, cx);
            });
        }
        if self.vault_aside == Some(VaultAsideKind::Serial) {
            let path = h
                .serial_config
                .as_ref()
                .map(|c| &c.path)
                .filter(|p| !p.is_empty())
                .unwrap_or(&h.hostname);
            UiInputRegistry::set_value(KEY_SERIAL_DEVICE, path, window, cx);
            UiInputRegistry::set_value(
                KEY_SERIAL_BAUD,
                &self.aside_serial_baud.to_string(),
                window,
                cx,
            );
            let group_uses_ctrl_h = h
                .group
                .as_deref()
                .is_some_and(|path| self.serial_group_uses_ctrl_h(path));
            let explicit = h
                .serial_config
                .as_ref()
                .and_then(|config| config.backspace_behavior.as_deref());
            let ctrl_h = explicit.map_or_else(
                || h.backspace_behavior.as_deref() == Some("ctrl-h") || group_uses_ctrl_h,
                |value| value == "ctrl-h",
            );
            let password = self.vault_runtime.as_ref().map_or_else(
                || Ok(h.password.clone()),
                |vault| vault.host_serial_password(h),
            );
            UiInputRegistry::set_value(serial_credentials::USERNAME, &h.username, window, cx);
            UiInputRegistry::set_value(
                serial_credentials::PASSWORD,
                password
                    .as_ref()
                    .ok()
                    .and_then(|value| value.as_deref())
                    .unwrap_or_default(),
                window,
                cx,
            );
            HostAsideInteractiveState::update(input_owner, cx, |form| {
                form.serial_aside_options.selected_port = path.clone();
                form.notes_preview = h.notes.as_deref().is_some_and(|text| !crate::chrome::vault::notes::trim_note_field(text).is_empty());
                form.tags = h.tags.clone();
                form.serial_aside_options.ctrl_h = ctrl_h;
                form.serial_password_present = !matches!(password, Ok(None));
            });
            let placeholder =
                netcatty_ui::i18n::Messages::current(cx).text("hostDetails.notes.placeholder");
            UiInputRegistry::ensure_textarea(
                KEY_SERIAL_NOTES,
                h.notes.as_deref().unwrap_or_default(),
                placeholder,
                window,
                cx,
            );
            UiInputRegistry::set_value(
                KEY_SERIAL_CHARSET,
                h.charset.as_deref().filter(|value| !value.is_empty()).unwrap_or("UTF-8"),
                window,
                cx,
            );
        }
        self.aside_editing_host_id = Some(h.id.clone());
        self.aside_group = h.group.clone().unwrap_or_default();
        cx.notify();
    }
    pub(in crate::shell) fn save_device_form(
        &mut self,
        serial: bool,
        connect: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Protocol};
        let mut host = self
            .work_editor_baseline()
            .cloned()
            .or_else(|| {
                self.aside_editing_host_id
                    .as_deref()
                    .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id))
                    .cloned()
            })
            .or_else(|| self.host_copy_draft.clone())
            .unwrap_or_default();
        let is_new = host.id.is_empty();
        if is_new {
            host.id = uuid::Uuid::new_v4().to_string();
            host.created_at = Some(chrono::Utc::now().timestamp_millis());
        }
        host.group = netcatty_domain::host_tree::host_group_for_save(
            &self.aside_group,
            host.group.as_deref(),
        );
        let mut password_edit = None;
        if serial {
            let d = HostAsideInteractiveState::snapshot(self.input_owner, cx);
            let device = optional(&UiInputRegistry::value(
                self.input_owner,
                KEY_SERIAL_DEVICE,
                cx,
            ))
            .or_else(|| optional(&d.serial_aside_options.selected_port))
            .ok_or("Select a serial port")?;
            if !is_serial_endpoint_path(&device) {
                return Err("Select a valid serial port".into());
            }
            let baud = d
                .serial_aside_options
                .baud_edit
                .map(serial_baud_to_u32)
                .unwrap_or(self.aside_serial_baud);
            if baud == 0 && !is_windows_named_pipe_path(&device) {
                return Err("Select a valid baud rate".into());
            }
            host.protocol = Some(Protocol::BuiltIn(BuiltInHostProtocol::Serial));
            host.hostname = device.clone();
            host.port = u16::try_from(baud).ok();
            host.label = optional(&UiInputRegistry::value(
                self.input_owner,
                KEY_SERIAL_LABEL,
                cx,
            ))
            .unwrap_or_else(|| format!("Serial: {}", device.rsplit('/').next().unwrap_or(&device)));
            host.username =
                UiInputRegistry::value(self.input_owner, serial_credentials::USERNAME, cx)
                    .trim()
                    .to_owned();
            password_edit = match d.serial_password_edit {
                serial_credentials::PasswordEdit::Unchanged => None,
                serial_credentials::PasswordEdit::Removed => Some(None),
                serial_credentials::PasswordEdit::Typed => Some(Some(UiInputRegistry::value(
                    self.input_owner,
                    serial_credentials::PASSWORD,
                    cx,
                ))),
            };
            if self.aside_editing_host_id.is_some() || self.host_copy_draft.is_some() {
                host.tags = d.tags;
                host.notes = optional_notes(&UiInputRegistry::value(
                    self.input_owner,
                    KEY_SERIAL_NOTES,
                    cx,
                ));
            } else if is_new && host.tags.is_empty() {
                host.tags = vec!["serial".into()];
            }
            let options = &d.serial_aside_options;
            let explicit_backspace = host.backspace_behavior.as_deref() == Some("ctrl-h")
                || host
                    .serial_config
                    .as_ref()
                    .is_some_and(|config| config.backspace_behavior.is_some());
            host.backspace_behavior = None;
            host.charset = optional(&UiInputRegistry::value(
                self.input_owner,
                KEY_SERIAL_CHARSET,
                cx,
            ));
            let mut config = serial_config_from_form(options, device, baud);
            if !explicit_backspace && !options.backspace_changed {
                config.backspace_behavior = None;
            }
            if let Some(previous) = host.serial_config.take() {
                config.extras = previous.extras;
            }
            host.serial_config = Some(config);
        } else {
            use netcatty_domain::collation::js_whitespace;
            let field = |value: &str| {
                let trimmed = value.trim_matches(js_whitespace);
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            };
            let shell = self.local_shell_input.read(cx).value();
            let program = field(&shell);
            // Electron matches a discovered ID before trimming the saved
            // command. A custom command alone is not a shell display name.
            if shell.is_empty() || host.local_shell.as_deref() != Some(shell.as_str()) {
                host.local_shell_args = None;
                host.local_shell_icon = None;
                host.local_shell_name = None;
            }
            if let Some(selected) = netcatty_transport::local_pty::cached_local_shells()
                .and_then(|shells| shells.into_iter().find(|s| s.id == shell.as_str()))
            {
                host.local_shell_name.get_or_insert(selected.name);
                host.local_shell_args.get_or_insert(selected.args);
            }
            host.local_shell_args = host.local_shell_args.filter(|args| !args.is_empty());
            host.local_shell_name = host.local_shell_name.as_deref().and_then(field);
            host.local_shell_icon = host.local_shell_icon.as_deref().and_then(field);
            host.local_shell = program;
            host.protocol = Some(Protocol::BuiltIn(BuiltInHostProtocol::Local));
            host.hostname = "localhost".into();
            if is_new && host.os.trim().is_empty() {
                host.os = if cfg!(target_os = "macos") {
                    "macos".into()
                } else if cfg!(target_os = "windows") {
                    "windows".into()
                } else {
                    "linux".into()
                };
            }
            if is_new && host.tags.is_empty() {
                host.tags = vec!["local".into()];
            }
            host.label = field(&self.local_label_input.read(cx).value())
                .or_else(|| host.local_shell_name.clone())
                .unwrap_or_else(|| "Local Shell".into());
            host.local_start_dir = field(&self.local_start_dir_input.read(cx).value());
            let command = self.local_startup_cmd_input.read(cx).value();
            host.startup_command = (!command.trim_matches(js_whitespace).is_empty()).then(|| command.to_string());
        }
        let Some(host) = self.merge_edited_host(host)? else {
            return Ok(());
        };
        let v = self
            .vault_runtime
            .as_mut()
            .ok_or("The vault is unavailable")?;
        if serial && password_edit.is_none() {
            password_edit = host.password.clone().map(Some);
        }
        if password_edit.is_some() {
            v.save_edited_host(host.clone(), password_edit)
                .map_err(|e| e.to_string())?;
        } else {
            v.upsert_host(host.clone()).map_err(|e| e.to_string())?;
        }
        for g in &mut self.groups {
            g.hosts.retain(|h| h.id != host.id);
        }
        self.ungrouped_hosts.retain(|h| h.id != host.id);
        self.insert_host_in_group(
            crate::runtime::vault_runtime::domain_host_to_ui(&host),
            host.group.as_deref().unwrap_or(""),
        );
        self.close_saved_host_editor(cx);
        if connect {
            self.activate_vault_host_protocol(
                host.id,
                if serial {
                    HostProtocol::Serial
                } else {
                    HostProtocol::Local
                },
                cx,
            );
        }
        Ok(())
    }

    /// Official `SerialConnectModal.tsx:80-119` (`onConnect` + optional `onSaveHost`):
    /// builds a serial `Host`/`SerialConfig` from the modal inputs, saves into Vault when
    /// `save` is checked, closes the modal, and opens a live Serial session tab.
    pub(in crate::shell) fn connect_serial_modal(
        &mut self,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let d = HostAsideInteractiveState::snapshot(self.input_owner, cx);
        let device = optional(&UiInputRegistry::value(
            self.input_owner,
            KEY_SERIAL_MODAL_DEVICE,
            cx,
        ))
        .or_else(|| optional(&d.serial_modal_options.selected_port))
        .ok_or("Select a serial port")?;
        let port_name = device.rsplit('/').next().unwrap_or(&device);
        let label = optional(&UiInputRegistry::value(
            self.input_owner,
            KEY_SERIAL_MODAL_LABEL,
            cx,
        ))
        .unwrap_or_else(|| format!("Serial: {port_name}"));
        let options = &d.serial_modal_options;
        // Electron keeps the modal's baud as a JS number; the native layer truncates it to u32 on open.
        let baud_rate = d
            .serial_modal_options
            .baud_edit
            .map(serial_baud_to_u32)
            .unwrap_or(115200);
        let serial_config = serial_config_from_form(options, device, baud_rate);
        let charset = optional(&UiInputRegistry::value(
            self.input_owner,
            KEY_SERIAL_MODAL_CHARSET,
            cx,
        ));
        self.start_serial_connection(serial_config, label, charset, save, cx)
    }

    pub(in crate::shell) fn start_serial_connection(
        &mut self,
        serial_config: netcatty_domain::models::SerialConfig,
        saved_label: String,
        charset: Option<String>,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Protocol};
        let id = format!("serial-{}", uuid::Uuid::new_v4());
        let device = serial_config.path.clone();
        let label = format!("Serial: {}", device.rsplit('/').next().unwrap_or(&device));
        let host = Host {
            id: id.clone(),
            label: label.clone(),
            hostname: device.clone(),
            port: u16::try_from(serial_config.baud_rate).ok(),
            charset,
            username: String::new(),
            os: "linux".into(),
            tags: vec!["serial".into()],
            protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Serial)),
            created_at: Some(chrono::Utc::now().timestamp_millis()),
            serial_config: Some(serial_config),
            ..Default::default()
        };
        if save {
            let mut saved_host = host.clone();
            saved_host.id = format!("serial-{}", uuid::Uuid::new_v4());
            saved_host.label = saved_label;
            if let Some(config) = saved_host.serial_config.as_mut() {
                config.backspace_behavior = config
                    .backspace_behavior
                    .take()
                    .filter(|value| value == "ctrl-h");
            }
            let v = self
                .vault_runtime
                .as_mut()
                .ok_or("The vault is unavailable")?;
            v.upsert_host(saved_host.clone())
                .map_err(|e| e.to_string())?;
            self.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&saved_host),
                "",
            );
        }
        self.vault_modal = None;
        let tab = WorkTabItem {
            id: format!("tab-{id}"),
            title: label,
            kind: WorkTabKind::from_protocol(HostProtocol::Serial),
            distro: None,
            host_id: Some(id),
            address: Some(device),
            status: SessionStatus::Connecting,
        };
        self.transient_hosts.insert(tab.id.clone(), host);
        self.tabs.push(tab.clone());
        self.set_active_tab_id(tab.id.clone());
        self.ensure_live_session_for_tab(&tab, cx);
        self.persist_session_tabs(cx);
        cx.notify();
        Ok(())
    }
}
