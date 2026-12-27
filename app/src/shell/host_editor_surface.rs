use super::*;
use crate::ui_bridge::UiInputRegistry;

pub(super) const WIDTH_KEY: &str = "netcatty_vault_host_panel_width_v1";

// Each surface owns its input entities (including text selections), menus and baseline.
// Only the visible form is installed in the existing shared panel controls.
pub(super) struct ParkedHostEditor {
    interactive: HostAsideInteractiveState,
    registered_fields: UiInputRegistry,
    host_editor_scroll: ScrollHandle,
    vault_aside: Option<VaultAsideKind>,
    host_editor_width: f32,
    // New/Edit Host aside state
    aside_editing_host_id: Option<String>,
    aside_editing_group_path: Option<String>,
    host_form_initial: Option<host_form::HostFormInitial>,
    host_copy_draft: Option<netcatty_domain::models::Host>,
    aside_protocol: HostProtocol,
    aside_distro: String,
    aside_group: String,
    plugin_host_draft: Option<Entity<crate::chrome::vault::aside::plugin_connection::PluginDraft>>,
    aside_icon_picker: HostIconPickerState,
    aside_auth_method: &'static str,
    aside_sub_panel: Option<HostAsideSubPanel>,
    aside_serial_baud: u32,
    pub(super) aside_label_input: Entity<InputState>,
    pub(super) aside_hostname_input: Entity<InputState>,
    pub(super) aside_port_input: Entity<InputState>,
    pub(super) aside_username_input: Entity<InputState>,
    pub(super) aside_password_input: Entity<InputState>,
    pub(super) aside_domain_input: Entity<InputState>,

    // New Local Shell aside state
    pub(super) local_label_input: Entity<InputState>,
    pub(super) local_shell_input: Entity<InputState>,
    pub(super) local_start_dir_input: Entity<InputState>,
    pub(super) local_startup_cmd_input: Entity<TextareaState>,
}

impl ParkedHostEditor {
    pub(super) fn new(window: &mut Window, cx: &mut Context<NetcattyShell>) -> Self {
        let aside_label_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Label (e.g., Production Server)"));
        let aside_hostname_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("IP or Hostname"));
        let aside_port_input = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        let aside_username_input = cx.new(|cx| InputState::new(window, cx).placeholder("Username"));
        let aside_password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Password")
                .masked(true)
        });
        let aside_domain_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("CORP (optional)"));

        let local_label_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Project A · CMD"));
        let local_shell_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("System default shell"));
        let local_start_dir_input = cx.new(|cx| InputState::new(window, cx));
        let local_startup_cmd_input = cx.new(|cx| TextareaState::new(window, cx).rows(3));
        Self {
            interactive: Default::default(),
            registered_fields: Default::default(),
            host_editor_scroll: ScrollHandle::new(),
            vault_aside: None,
            host_editor_width: crate::model::VAULT_HOST_ASIDE_WIDTH,
            aside_editing_host_id: None,
            aside_editing_group_path: None,
            host_form_initial: None,
            host_copy_draft: None,
            aside_protocol: HostProtocol::Ssh,
            aside_distro: String::new(),
            aside_group: String::new(),
            plugin_host_draft: None,
            aside_icon_picker: HostIconPickerState::default(),
            aside_auth_method: "Auto",
            aside_sub_panel: None,
            aside_serial_baud: 115200,
            aside_label_input,
            aside_hostname_input,
            aside_port_input,
            aside_username_input,
            aside_password_input,
            aside_domain_input,

            local_label_input,
            local_shell_input,
            local_start_dir_input,
            local_startup_cmd_input,
        }
    }
}

impl NetcattyShell {
    pub(super) fn host_editor_visible(&self) -> bool {
        if self.active_tab_id == VAULT_TAB_ID {
            self.vault_nav_section == VaultNavSection::Hosts
        } else {
            self.work_editor_active
                && self.is_work_surface(&self.active_tab_id)
                && !self
                    .log_replays
                    .get(&self.active_tab_id)
                    .is_some_and(|replay| replay.playback.fullscreen)
        }
    }

    pub(super) fn work_editor_baseline(&self) -> Option<&netcatty_domain::models::Host> {
        self.work_editor_opened
            .as_ref()
            .filter(|_| self.work_editor_active && self.host_copy_draft.is_none())
    }

    pub(super) fn close_saved_host_editor(&mut self, cx: &App) {
        if self.work_editor_baseline().is_some() {
            toast_success(
                netcatty_ui::i18n::Messages::current(cx)
                    .text("terminal.layer.hostTree.hostSavedNextConnection"),
                None,
            );
        }
        self.aside_editing_host_id = None;
        self.host_form_initial = None;
        self.plugin_host_draft = None;
        self.set_vault_aside(None);
    }

    pub(super) fn merge_edited_host(
        &mut self,
        draft: netcatty_domain::models::Host,
    ) -> Result<Option<netcatty_domain::models::Host>, String> {
        let Some(opened) = self.work_editor_baseline() else {
            return Ok(Some(draft));
        };
        let vault = self
            .vault_runtime
            .as_ref()
            .ok_or("The vault is unavailable")?;
        if let Some(latest) = vault.find_domain_host(&opened.id) {
            return host_form::work_surface::merge_work_surface_host_draft(opened, &draft, latest)
                .map(Some);
        }
        self.set_vault_aside(None);
        self.aside_editing_host_id = None;
        Ok(None)
    }

    pub(super) fn sync_host_editor_surface(&mut self, cx: &mut Context<Self>) {
        let work = self.is_work_surface(&self.active_tab_id);
        if self.work_editor_active != work {
            self.work_editor_active = work;
            self.host_agent_status.reset();
            let parked = &mut self.parked_host_editor;
            macro_rules! exchange_fields {
                ($($field:ident),* $(,)?) => {$(
                    std::mem::swap(&mut self.$field, &mut parked.$field);
                )*};
            }
            exchange_fields!(
                vault_aside,
                host_editor_width,
                host_editor_scroll,
                aside_editing_host_id,
                aside_editing_group_path,
                host_form_initial,
                host_copy_draft,
                aside_protocol,
                aside_distro,
                aside_group,
                plugin_host_draft,
                aside_icon_picker,
                aside_auth_method,
                aside_sub_panel,
                aside_serial_baud,
                aside_label_input,
                aside_hostname_input,
                aside_port_input,
                aside_username_input,
                aside_password_input,
                aside_domain_input,
                local_label_input,
                local_shell_input,
                local_start_dir_input,
                local_startup_cmd_input,
            );
            std::mem::swap(
                crate::ui_bridge::WindowState::<HostAsideInteractiveState>::get_mut(self.input_owner, cx),
                &mut parked.interactive,
            );
            UiInputRegistry::exchange_host_form(&mut parked.registered_fields, self.input_owner, cx);
        }
        self.close_deleted_host_editors();
    }

    pub(super) fn close_deleted_host_editors(&mut self) {
        let host_missing = |shell: &Self, host_id: &str| {
            shell.vault_runtime.as_ref().map_or_else(
                || shell.host_by_id(host_id).is_none(),
                |store| store.find_domain_host(host_id).is_none(),
            )
        };
        let group_exists = |shell: &Self, path: &str| {
            let prefix = format!("{path}/");
            shell
                .groups
                .iter()
                .any(|g| g.path == path || g.path.starts_with(&prefix))
                || shell.vault_runtime.as_ref().is_some_and(|store| {
                    let payload = store.payload();
                    payload
                        .custom_groups
                        .iter()
                        .any(|g| g == path || g.starts_with(&prefix))
                        || payload
                            .hosts
                            .iter()
                            .filter_map(|h| h.group.as_deref())
                            .any(|g| g == path || g.starts_with(&prefix))
                })
        };

        let active_edited_host_id = self.aside_editing_host_id.clone().or_else(|| {
            self.work_editor_baseline()
                .filter(|_| self.host_copy_draft.is_none())
                .map(|opened| opened.id.clone())
        });
        if self.vault_aside.is_some() {
            let deleted_host = active_edited_host_id
                .as_deref()
                .is_some_and(|host_id| host_missing(self, host_id));
            let deleted_group = !self.work_editor_active
                && self.vault_aside == Some(VaultAsideKind::Group)
                && self
                    .aside_editing_group_path
                    .as_deref()
                    .is_some_and(|path| !group_exists(self, path));
            if deleted_host || deleted_group {
                self.set_vault_aside(None);
            }
        }

        if self.parked_host_editor.vault_aside.is_some() {
            let parked_edited_host_id = self
                .parked_host_editor
                .aside_editing_host_id
                .clone()
                .or_else(|| {
                    (!self.work_editor_active && self.parked_host_editor.host_copy_draft.is_none())
                        .then(|| self.work_editor_opened.as_ref().map(|opened| opened.id.clone()))
                        .flatten()
                });
            let deleted_parked_host = parked_edited_host_id
                .as_deref()
                .is_some_and(|host_id| host_missing(self, host_id));
            let deleted_parked_group = self.work_editor_active
                && self.parked_host_editor.vault_aside == Some(VaultAsideKind::Group)
                && self
                    .parked_host_editor
                    .aside_editing_group_path
                    .as_deref()
                    .is_some_and(|path| !group_exists(self, path));
            if deleted_parked_host || deleted_parked_group {
                let parked = &mut self.parked_host_editor;
                parked.vault_aside = None;
                parked.aside_editing_host_id = None;
                parked.aside_editing_group_path = None;
                parked.host_form_initial = None;
                parked.host_copy_draft = None;
                parked.plugin_host_draft = None;
                parked.aside_sub_panel = None;
                if !self.work_editor_active {
                    self.work_editor_opened = None;
                }
            }
        }
    }
}

impl NetcattyShell {
    pub(super) fn host_editor_views<'a>(
        &'a self,
        available_groups: &'a [String],
        width: f32,
        cx: &App,
    ) -> (HostAsideView<'a>, LocalShellAsideView<'a>) {
        let plugin = self
            .plugin_host_draft
            .as_ref()
            .filter(|d| d.read(cx).active);
        let can_save = plugin.map_or_else(
            || host_aside_hostname_allows_save(self.aside_hostname_input.read(cx).value().as_ref()),
            |d| d.read(cx).checked(cx).is_ok(),
        );

        let layout = if self.work_editor_active {
            netcatty_ui::overlay::NcAsideLayout::HostedOverlay
        } else {
            netcatty_ui::overlay::NcAsideLayout::Inline
        };
        // A duplicate has initial data for the title and subtitle even though
        // its new ID does not exist in the vault until Save.
        let initial_host = self.work_editor_baseline()
            .or_else(|| self.vault_runtime.as_ref()?.find_domain_host(self.aside_editing_host_id.as_deref()?))
            .or(self.host_copy_draft.as_ref());
        let host_aside = HostAsideView {
            script_source: initial_host,
            scripts: self.vault_runtime.as_ref().map_or(&[], |v| v.payload().snippets.as_slice()),
            width,
            layout,
            content_scroll: &self.host_editor_scroll,
            plugin: self.plugin_host_draft.as_ref().filter(|d|d.read(cx).visible()),
            external_editor_global_setup: self.settings_runtime.as_ref()
                .and_then(|rt| rt.settings().extras.get("externalEditor"))
                .is_some_and(crate::external_editor::auto_setup),
            login_agent_available: self.host_agent_status.login,
            forwarding_agent_available: self.host_agent_status.forwarding,
            group_configs: self
                .vault_runtime
                .as_ref()
                .map(|vault| vault.payload().group_configs.as_slice())
                .unwrap_or_default(),
            editing_host_id: self.aside_editing_host_id.as_deref(),
            protocol: self.aside_protocol,
            distro: if self.aside_icon_picker.source_manual {
                &self.aside_distro
            } else {
                self.host_form_initial
                    .as_ref()
                    .map_or("", |form| form.detected_distro)
            },
            manual_brand: &self.aside_distro,
            selected_group: self.aside_group.as_str(),
            available_groups,
            label_input: &self.aside_label_input,
            hostname_input: &self.aside_hostname_input,
            port_input: &self.aside_port_input,
            username_input: &self.aside_username_input,
            password_input: &self.aside_password_input,
            domain_input: &self.aside_domain_input,
            can_save,
            icon_picker: &self.aside_icon_picker,
            auth_method: self.aside_auth_method,
            sub_panel: self.aside_sub_panel,
            serial_baud: self.aside_serial_baud,
        };
        let local_shell_aside = LocalShellAsideView {
            width,
            layout,
            content_scroll: &self.host_editor_scroll,
            editing_label: initial_host.map(|h| h.label.clone()).or_else(|| {
                self.aside_editing_host_id.as_deref()
                    .and_then(|id| self.find_host_with_group(id))
                    .map(|(h, _)| h.label.clone())
            }),
            selected_group: self.aside_group.as_str(),
            available_groups,
            label_input: &self.local_label_input,
            shell_input: &self.local_shell_input,
            start_dir_input: &self.local_start_dir_input,
            startup_cmd_input: &self.local_startup_cmd_input,
        };

        (host_aside, local_shell_aside)
    }
}

/// Electron `HostDetailsPanel` `canSaveHost`: a non-plugin host needs a non-blank hostname.
fn host_aside_hostname_allows_save(hostname: &str) -> bool {
    !hostname.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::host_aside_hostname_allows_save;

    #[test]
    fn save_needs_a_non_blank_hostname_like_electron() {
        assert!(!host_aside_hostname_allows_save(""));
        assert!(!host_aside_hostname_allows_save("   "));
        assert!(host_aside_hostname_allows_save("qis25.example"));
    }
}
