use super::*;
mod protocols;
mod proxy_save;
#[cfg(all(test,feature="ui-tests"))]
mod proxy_panel_tests;
#[cfg(all(test,feature="ui-tests",target_os="macos"))]
mod proxy_capture_tests;
#[cfg(all(test,feature="ui-tests"))]
mod protocol_tests;
#[cfg(all(test,feature="ui-tests"))]
mod credential_tests;
use crate::chrome::vault::aside::*;
use netcatty_domain::models::{
    GroupConfig, HostAuthMethod, HostChainConfig, ProxyConfig, ProxyType,
};
use std::collections::BTreeMap;

fn group_values(path: &str, g: &GroupConfig) -> BTreeMap<&'static str, String> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    BTreeMap::from([
        (
            KEY_GROUP_MOSH,
            g.mosh_enabled.map(|v| v.to_string()).unwrap_or_default(),
        ),
        (
            KEY_GROUP_ET,
            g.et_enabled.map(|v| v.to_string()).unwrap_or_default(),
        ),
        (
            KEY_GROUP_MOSH_SERVER,
            g.mosh_server_path.clone().unwrap_or_default(),
        ),
        (
            KEY_GROUP_ET_PORT,
            g.et_port.map(|v| v.to_string()).unwrap_or_default(),
        ),
        (
            KEY_GROUP_AGENT,
            g.agent_forwarding
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (
            KEY_GROUP_X11,
            g.x11_forwarding.map(|v| v.to_string()).unwrap_or_default(),
        ),
        (
            KEY_GROUP_NETWORK,
            g.device_type
                .as_ref()
                .map(|v| (v == "network").to_string())
                .unwrap_or_default(),
        ),
        (
            KEY_GROUP_LEGACY,
            g.legacy_algorithms
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (
            KEY_GROUP_SKIP_ECDSA,
            g.skip_ecdsa_host_key
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (
            KEY_GROUP_BACKSPACE,
            g.backspace_behavior.clone().filter(|value| value != "default").unwrap_or_default(),
        ),
        (
            KEY_GROUP_START_MODE,
            g.startup_command_run_mode
                .map(|v| {
                    if v == netcatty_domain::models::MultiLineRunMode::Paste {
                        "paste".into()
                    } else {
                        "lineDelay".into()
                    }
                })
                .unwrap_or_default(),
        ),
        (
            KEY_GROUP_WEIGHT,
            g.font_weight.filter(|_| g.font_weight_override != Some(false)).map(|v| v.to_string()).unwrap_or_default(),
        ),
        (KEY_GROUP_NAME, name.into()),
        (KEY_GROUP_PARENT, parent.into()),
        (
            KEY_GROUP_PORT,
            g.port.map(|s| s.to_string()).unwrap_or_default(),
        ),
        (KEY_GROUP_USER, g.username.clone().unwrap_or_default()),
        (
            KEY_GROUP_IDENTITY,
            protocols::credential_choice(&g.identity_id),
        ),
        (KEY_GROUP_NOTES, g.notes.clone().unwrap_or_default()),
        (KEY_GROUP_THEME, g.theme.clone().filter(|_|g.theme_override!=Some(false)).unwrap_or_default()),
        (KEY_GROUP_FONT, g.font_family.clone().filter(|_|g.font_family_override!=Some(false)).unwrap_or_default()),
        (
            KEY_GROUP_START,
            g.startup_command.clone().unwrap_or_default(),
        ),
        (KEY_GROUP_ENCODING, g.charset.clone().unwrap_or_default()),
    ])
}
impl NetcattyShell {
    pub(super) fn open_new_group(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.plugin_import = None;
        self.vault_modal = Some(VaultModal::NewGroup);
        self.new_group_parent = parent;
        let placeholder = crate::chrome::i18n::Messages::current(cx).text("vault.groups.placeholder.example");
        self.new_group_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
    }

    pub(super) fn open_group_form(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let config=match self.vault_runtime.as_ref().and_then(|v|v.payload().group_configs.iter().find(|g|g.path==path).map(|g|v.group_for_edit(g))).transpose(){
            Ok(config)=>config.unwrap_or_default(),
            Err(error)=>{toast_error(error.to_string(),None);return;}
        };
        self.aside_sub_panel = None;
        UiInputRegistry::remove_prefix(input_owner, "host-aside.sub.env_", cx);
        UiInputRegistry::remove_prefix(input_owner, "group-aside.", cx);
        for (key, value) in group_values(path, &config) {
            if matches!(key,KEY_GROUP_NOTES|KEY_GROUP_START){
                let placeholder = if key == KEY_GROUP_NOTES { netcatty_ui::i18n::Messages::current(cx).text("hostDetails.notes.placeholder") } else { "" };
                UiInputRegistry::ensure_textarea(key,&value,placeholder,window,cx);
            } else {
                let placeholder = if key == KEY_GROUP_NAME {
                    netcatty_ui::i18n::Messages::current(cx).text("vault.groups.field.name")
                } else {
                    let m=netcatty_ui::i18n::Messages::current(cx);
                    match key {
                        KEY_GROUP_USER=>m.text("hostDetails.username.placeholder"),
                        KEY_GROUP_WEIGHT=>m.text("terminal.themeModal.fontWeight"),
                        KEY_GROUP_ENCODING=>m.text("hostDetails.charset.placeholder"),
                        KEY_GROUP_PORT=>"22",
                        _=>"",
                    }
                };
                UiInputRegistry::ensure(key, &value, placeholder, window, cx);
            }
        }
        for (key,value) in group_desktop::values(&config) {UiInputRegistry::ensure(key,&value,"",window,cx);}
        for (key,value) in protocols::values(&config) {
            use group_protocols::*;
            let m = netcatty_ui::i18n::Messages::current(cx);
            match key {
                SSH_PASS | TEL_PASS | RDP_PASS | VNC_PASS => {
                    let label = if key == TEL_PASS { "hostDetails.telnet.password" } else { "hostDetails.password.placeholder" };
                    UiInputRegistry::ensure_masked(key, &value, m.text(label), window, cx);
                }
                _ => {
                    let hint = if key == NEW_PATH { m.text("hostDetails.credential.localKeyFilePlaceholder") } else { "" };
                    UiInputRegistry::ensure(key, &value, hint, window, cx);
                }
            }
        }
        let proxy_choices = self.vault_runtime.as_ref()
            .map(|v| proxy::ProxyChoices::from_vault(&v.proxy_state())).unwrap_or_default();
        proxy::group::hydrate(&config, proxy_choices, window, cx);
        let payload = self.vault_runtime.as_ref().map(|v| v.payload());
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            s.notes_preview = config.notes.as_deref().is_some_and(|text| !crate::chrome::vault::notes::trim_note_field(text).is_empty());
            s.env_vars.clone_from(&config.environment_variables);
            s.group_initial_env.clone_from(&config.environment_variables);
            s.ssh_algorithms = Default::default();
            s.ssh_algorithms.value.clone_from(&config.algorithms);
            s.open_menu = None;
            s.group_parent_choices = self
                .groups
                .iter()
                .map(|g| g.path.clone())
                .filter(|g| g != path && !g.starts_with(&format!("{path}/")))
                .collect();
            s.known_identities = payload
                .into_iter()
                .flat_map(|p| p.identities.iter())
                .map(|i| (i.id.clone(), i.label.clone(), i.username.clone()))
                .collect();
            s.proxy_profiles = payload
                .into_iter()
                .flat_map(|p| p.proxy_profiles.iter())
                .map(|i| (i.id.clone(), i.label.clone()))
                .collect();
            s.host_choices = payload
                .into_iter()
                .flat_map(|p| p.hosts.iter())
                .map(|host| JumpHostChoice::new(host, None))
                .collect();
            s.group_protocols=group_protocols::GroupProtocols::from_config(&config);
            s.group_jump_hops.clear();
            s.jump_hops.clone_from(&s.group_protocols.initial_jump_hops);
            s.jump_overridden = config.host_chain.is_some();
            s.group_protocols.form_id=uuid::Uuid::new_v4();
            s.group_protocols.advanced=config.rdp_config.as_ref().is_some_and(|r|[&r.load_balance_info,&r.alternate_shell,&r.shell_working_dir].iter().any(|s|s.as_ref().is_some_and(|v|!v.is_empty())));
            s.group_protocols.inherited=netcatty_domain::host_tree::inherited_group_config(path.rsplit_once('/').map(|p|p.0).unwrap_or_default(),payload.map(|p|p.group_configs.as_slice()).unwrap_or_default());
            s.group_protocols.group_choices=payload.map(|p|p.group_configs.iter().cloned().map(|mut g|{g.password=None;g.telnet_password=None;g.extras.clear();g}).collect()).unwrap_or_default();
            s.ssh_login_identities=payload.map(login_identity::choices).unwrap_or_default();
            s.group_protocols.password_identities=payload.into_iter().flat_map(|p|p.identities.iter())
                .filter(|i|i.auth_method==netcatty_domain::models::IdentityAuthMethod::Password || i.password.as_ref().is_some_and(|p|!p.is_empty()) || i.extras.get("gpuiIdentityPassword").and_then(|v|v.as_bool())==Some(true))
                .map(|i|(i.id.clone(),i.label.clone())).collect();
            s.group_global_size = config.font_size_override == Some(false);
            s.group_font_size = config.font_size.filter(|_|config.font_size_override!=Some(false)).map(|v|v as u8);
        });
        crate::chrome::vault::aside::protocol_hints::refresh_group(window, cx);
        self.watch_group_vnc_port(window, cx);
        self.aside_editing_group_path = Some(path.into());
        self.open_vault_aside(VaultAsideKind::Group, cx);
    }
    pub(super) fn save_group_form(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let old = self
            .aside_editing_group_path
            .clone()
            .ok_or("Open a group to edit its settings")?;
        let raw_name = UiInputRegistry::value(self.input_owner, KEY_GROUP_NAME, cx);
        let raw_parent = UiInputRegistry::value(self.input_owner, KEY_GROUP_PARENT, cx);
        let name = raw_name.trim();
        let parent = raw_parent.trim();
        let new = if parent.is_empty() {
            name.to_owned()
        } else {
            format!("{parent}/{name}")
        };
        let issue = if name.is_empty() {
            Some("vault.groups.errors.required")
        } else if name.contains(['/', '\\']) {
            Some("vault.groups.errors.invalidChars")
        } else if new != old && self.groups.iter().any(|g| {
            g.path == new || g.path.strip_prefix(&new).is_some_and(|rest| rest.starts_with('/'))
        }) {
            Some("vault.groups.errors.duplicatePath")
        } else {
            None
        };
        HostAsideInteractiveState::update(self.input_owner, cx, |s| {
            s.group_protocols.name_error = issue.map(|key| (raw_name.clone(), raw_parent.clone(), key));
        });
        if let Some(key) = issue {
            self.host_editor_scroll = ScrollHandle::new();
            return Err(netcatty_ui::i18n::Messages::current(cx).text(key).to_owned());
        }
        let payload = self
            .vault_runtime
            .as_ref()
            .ok_or("Vault unavailable")?
            .payload();
        let mut config = payload
            .group_configs
            .iter()
            .find(|g| g.path == old)
            .cloned()
            .unwrap_or_default();
        config=self.vault_runtime.as_ref().ok_or("Vault unavailable")?.group_for_edit(&config).map_err(|e|e.to_string())?;
        let draft=HostAsideInteractiveState::snapshot(self.input_owner, cx);
        if draft.group_protocols.removed.iter().any(|flag|*flag) {
            let mut retained=draft.group_protocols.clone();
            retained.enabled=retained.removed.map(|removed|!removed);
            retained.clear_fields(&mut config);
        }
        if draft.group_protocols.reset_startup{config.startup_command=None;config.startup_command_run_mode=None;}
        if draft.jump_hops != draft.group_protocols.initial_jump_hops {
            let mut seen = std::collections::HashSet::new();
            for id in &draft.jump_hops {
                if !seen.insert(id) || !payload.hosts.iter().any(|host| host.id == *id
                    && netcatty_domain::protocol::can_serve_as_ssh_jump_host(host.protocol.as_ref())) {
                    return Err(format!("{id} cannot serve as an SSH jump host"));
                }
            }
            // GroupDetailsPanel removes the override when the last hop is deleted.
            config.host_chain = (!draft.jump_hops.is_empty()).then(|| HostChainConfig {
                host_ids: draft.jump_hops.clone(),
                ..Default::default()
            });
        }
        if draft.group_protocols.reset_proxy{config.proxy_profile_id=None;config.proxy_config=None;config.direct_proxy=None;}
        let original=config.clone();
        let before = group_values(&old, &config);
        if !parent.is_empty()
            && !self
                .groups
                .iter()
                .any(|g| g.path == parent || g.path.starts_with(&format!("{parent}/")))
        {
            return Err(format!("Parent group {parent} does not exist"));
        }
        for (key, initial) in before {
            let input = UiInputRegistry::value(self.input_owner, key, cx);
            if input == initial {
                continue;
            }
            let value = if key == KEY_GROUP_NOTES {
                crate::chrome::vault::notes::trim_note_field(&input)
            } else {
                input.trim()
            };
            let opt = (!value.is_empty()).then(|| value.to_owned());
            match key {
                KEY_GROUP_NAME | KEY_GROUP_PARENT => {}
                KEY_GROUP_NOTES => config.notes = opt,
                KEY_GROUP_MOSH => config.mosh_enabled = Some(value == "true"),
                KEY_GROUP_ET => config.et_enabled = Some(value == "true"),
                KEY_GROUP_AGENT => config.agent_forwarding = Some(value == "true"),
                KEY_GROUP_X11 => config.x11_forwarding = opt.map(|value| value == "true"),
                KEY_GROUP_NETWORK => {
                    config.device_type = Some(
                        if value == "true" {
                            "network"
                        } else {
                            "general"
                        }
                        .into(),
                    )
                }
                KEY_GROUP_LEGACY => config.legacy_algorithms = Some(value == "true"),
                KEY_GROUP_SKIP_ECDSA => config.skip_ecdsa_host_key = Some(value == "true"),
                KEY_GROUP_MOSH_SERVER => config.mosh_server_path = opt,
                KEY_GROUP_ET_PORT => {
                    config.et_port = opt
                        .map(|s| {
                            s.parse::<u16>()
                                .ok()
                                .filter(|n| *n > 0)
                                .ok_or("Enter an ET port between 1 and 65535")
                        })
                        .transpose()?
                }
                KEY_GROUP_BACKSPACE => config.backspace_behavior = opt.filter(|v| v != "default"),
                KEY_GROUP_START_MODE => {
                    config.startup_command_run_mode = opt.map(|v| {
                        if v == "paste" {
                            netcatty_domain::models::MultiLineRunMode::Paste
                        } else {
                            netcatty_domain::models::MultiLineRunMode::LineDelay
                        }
                    })
                }
                KEY_GROUP_WEIGHT => {
                    config.font_weight = opt
                        .map(|v| {
                            v.parse::<u16>()
                                .ok()
                                .filter(|n| (100..=900).contains(n))
                                .ok_or("Enter a font weight between 100 and 900")
                        })
                        .transpose()?;
                    config.font_weight_override = Some(config.font_weight.is_some());
                }
                KEY_GROUP_PORT => {
                    config.port = opt
                        .map(|v| {
                            v.parse::<u16>()
                                .ok()
                                .filter(|p| *p > 0)
                                .ok_or("Enter a port between 1 and 65535")
                        })
                        .transpose()?
                }
                KEY_GROUP_USER => {
                    config.username = opt;
                    if config.identity_id.as_deref() != Some("") {
                        config.identity_id = None;
                    }
                }
                KEY_GROUP_IDENTITY => {}
                KEY_GROUP_THEME => {
                    config.theme_override = Some(opt.is_some());
                    config.theme = opt;
                }
                KEY_GROUP_FONT => {
                    config.font_family_override = Some(opt.is_some());
                    config.font_family = opt;
                }
                KEY_GROUP_START => config.startup_command = opt,
                KEY_GROUP_ENCODING => config.charset = opt,
                _ => unreachable!(),
            }
        }
        if draft.group_global_size != (config.font_size_override == Some(false))
            || draft.group_font_size != config.font_size.filter(|_|config.font_size_override!=Some(false)).map(|v|v as u8)
        {
            config.font_size = draft.group_font_size.map(f32::from);
            config.font_size_override = Some(config.font_size.is_some());
        }
        if draft.env_vars != draft.group_initial_env {
            config.environment_variables.clone_from(&draft.env_vars);
        }
        if draft.ssh_algorithms.value != original.algorithms {
            config.algorithms = draft.ssh_algorithms.value.clone();
        }
        let parent_defaults=netcatty_domain::host_tree::inherited_group_config(parent,&payload.group_configs);
        let identities=protocols::apply(self.input_owner, &mut config,&original,&draft.group_protocols,name,&parent_defaults,&payload.identities,cx)?;
        for tab in [group_protocols::Protocol::Rdp,group_protocols::Protocol::Vnc]{group_desktop::apply(self.input_owner, &mut config,&original,tab,cx)?;}
        // Validate even unchanged references, after the last-protocol reset and
        // before committing the rename or any newly drafted desktop identities.
        if draft.group_protocols.enabled.iter().any(|enabled| *enabled) {
            let vault = self.vault_runtime.as_ref().ok_or("Vault unavailable")?;
            if let Err(key) = proxy_save::apply(self.input_owner, &draft, &mut config, vault, cx) {
                self.aside_sub_panel = Some(HostAsideSubPanel::Proxy);
                self.host_editor_scroll = ScrollHandle::new();
                cx.notify();
                return Err(netcatty_ui::i18n::Messages::current(cx).text(key).to_owned());
            }
        }
        let created_identities = !identities.is_empty();
        let vault = self.vault_runtime.as_mut().ok_or("Vault unavailable")?;
        vault.save_group_with_identities(&old, &new, Some(config), identities).map_err(|e| e.to_string())?;
        if created_identities {
            let updated = vault.to_ui_subpages();
            self.vault_subpages.proxies.available_identities = updated.proxies.available_identities;
            self.vault_subpages.keychain.replace_identity_rows(updated.keychain);
        }
        self.finish_group_form(&old, &new, cx)?;
        self.set_vault_aside(None);
        Ok(())

    }
    pub(super) fn commit_group_form(
        &mut self,
        old: &str,
        new: &str,
        cfg: Option<GroupConfig>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let vault = self.vault_runtime.as_mut().ok_or("Vault unavailable")?;
        vault
            .save_group_settings(old, new, cfg)
            .map_err(|e| e.to_string())?;
        self.finish_group_form(old, new, cx)
    }
    fn finish_group_form(&mut self, old: &str, new: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let vault=self.vault_runtime.as_mut().ok_or("Vault unavailable")?;
        let mut groups = vault.to_ui_host_groups();
        self.ungrouped_hosts.clear();
        groups.retain(|g| {
            if g.path.is_empty() {
                self.ungrouped_hosts.extend(g.hosts.clone());
                false
            } else {
                true
            }
        });
        self.groups = groups;
        if let Some(selected) = self.vault_selected_group_path.clone() {
            if selected == old {
                self.vault_selected_group_path = Some(new.into());
            } else if let Some(rest) = selected.strip_prefix(&format!("{old}/")) {
                self.vault_selected_group_path = Some(format!("{new}/{rest}"));
            }
        }

        self.vault_tree_expanded_paths.insert(new.into());
        let changed = vault
            .payload()
            .hosts
            .iter()
            .filter(|h| {
                h.group
                    .as_deref()
                    .is_some_and(|g| g == new || g.starts_with(&format!("{new}/")))
            })
            .map(|h| h.id.clone())
            .collect::<Vec<_>>();
        for id in changed {
            if let Some(host) = self.resolved_session_host("", &id) {
                self.refresh_host_terminal_appearance(&host, cx);
            }
        }
        cx.notify();
        Ok(())
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
