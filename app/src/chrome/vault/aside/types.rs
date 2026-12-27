use super::*;

/// 3-way SSH credential chooser type (`components/vault/SshCredentialPickerSection.tsx:9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshCredentialType {
    Key,
    Certificate,
    LocalKeyFile,
}

/// Source of a local SSH key file path addition (`SshCredentialPickerSection.tsx:26`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKeyFileSource {
    Input,
    Browse,
}

/// Structured SSH key/certificate item hydrated from live Vault Keychain (`SshCredentialPickerSection.tsx:14-17`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshKeyPickerItem {
    pub id: String,
    pub label: String,
    pub key_type: String,
    pub key_size: Option<u32>,
    pub is_certificate: bool,
}

/// Format key sublabel matching `SshCredentialPickerSection.tsx:133` & `test.tsx:124-125`:
/// `"{type} {keySize}"` when keySize is present, else `"{type}"`.
pub fn format_ssh_key_sublabel(key_type: &str, key_size: Option<u32>) -> String {
    match key_size {
        Some(bits) if bits > 0 => format!("{key_type} {bits}"),
        _ => key_type.to_string(),
    }
}

/// Pure state machine for `SshCredentialPickerSection` (mirrors `SshCredentialPickerSection.test.tsx`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshCredentialPickerState {
    pub selected_type: Option<SshCredentialType>,
    pub active_row: isize,
    pub popover_open: bool,
    pub selected_key_id: Option<String>,
    pub selected_key_label: Option<String>,
    pub local_key_file_paths: Vec<String>,
    pub new_key_file_path: String,
    /// Only paths explicitly accepted in this editor may create a keychain row.
    pub pending_reference: Option<String>,
    pub browse_request: Option<uuid::Uuid>,
}

impl SshCredentialPickerState {
    pub fn choose_type(&mut self, kind: SshCredentialType) {
        self.browse_request = None;
        self.selected_type = Some(kind);
        self.popover_open = false;
    }

    pub fn select_key(&mut self, item: &SshKeyPickerItem) {
        self.browse_request = None;
        self.pending_reference = None;
        self.local_key_file_paths.clear();
        self.selected_key_id = Some(item.id.clone());
        self.selected_key_label = Some(item.label.clone());
        self.selected_type = None;
        self.popover_open = false;
    }

    pub fn clear_selected_key(&mut self) {
        self.selected_key_id = None;
        self.selected_key_label = None;
    }

    pub fn add_local_key_file(
        &mut self,
        raw_path: &str,
        _source: LocalKeyFileSource,
    ) -> Option<String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let path = trimmed.to_string();
        self.clear_selected_key();
        self.local_key_file_paths = vec![path.clone()];
        self.pending_reference = Some(path.clone());
        self.browse_request = None;
        self.new_key_file_path.clear();
        self.selected_type = None;
        self.popover_open = false;
        Some(path)
    }

    pub fn remove_local_key_file(&mut self, path: &str) {
        self.local_key_file_paths.retain(|p| p != path);
        if self.pending_reference.as_deref() == Some(path) {
            self.pending_reference = None;
        }
    }

    /// Host variant clears BOTH `selected_type` and `new_key_file_path`;
    /// Group variant clears ONLY `selected_type` (`SshCredentialPickerSection.test.tsx:179-243`).
    pub fn cancel_local_key_file(&mut self, clear_path: bool) {
        self.browse_request = None;
        self.selected_type = None;
        if clear_path {
            self.new_key_file_path.clear();
        }
    }
}

pub const KEY_SUB_CREATE_GROUP_NAME: &str = "host-aside.sub.group_name";
pub const KEY_SUB_PROXY_HOST: &str = "host-aside.sub.proxy_host";
pub const KEY_SUB_PROXY_PORT: &str = "host-aside.sub.proxy_port";
pub const KEY_SUB_PROXY_USER: &str = "host-aside.sub.proxy_user";
pub const KEY_SUB_PROXY_PASS: &str = "host-aside.sub.proxy_pass";
pub const KEY_SUB_PROXY_CMD: &str = "host-aside.sub.proxy_cmd";
pub const KEY_SUB_JUMP_NEW: &str = "host-aside.sub.jump_new";
pub const KEY_SUB_ENV_KEY: &str = "host-aside.sub.env_key";
pub const KEY_SUB_ENV_VAL: &str = "host-aside.sub.env_val";
pub const KEY_SUB_THEME_SEARCH: &str = "host-aside.sub.theme_search";

pub const KEY_RDP_PASSWORD:&str="host-aside.rdp-password";
pub const KEY_VNC_PASSWORD:&str="host-aside.vnc-password";
pub const KEY_RDP_PORT:&str="host-aside.rdp-port";
pub const KEY_RDP_USER:&str="host-aside.rdp-user";
pub const KEY_RDP_IDENTITY:&str="host-aside.rdp-identity";
pub const KEY_RDP_DOMAIN:&str="host-aside.rdp-domain";
pub const KEY_RDP_TARGET:&str="host-aside.rdp-target";
pub const KEY_VNC_PORT:&str="host-aside.vnc-port";
pub const KEY_VNC_USER:&str="host-aside.vnc-user";
pub const KEY_VNC_IDENTITY:&str="host-aside.vnc-identity";
pub const KEY_VNC_TARGET:&str="host-aside.vnc-target";
pub const KEY_TELNET_PORT:&str="host-aside.telnet-port";
pub const KEY_TELNET_USER:&str="host-aside.telnet-user";
pub const KEY_TELNET_PASSWORD:&str="host-aside.telnet-password";
pub const KEY_TELNET_IDENTITY:&str="host-aside.telnet-identity";
pub const KEY_GROUP_MOSH:&str="group-aside.mosh";
pub const KEY_GROUP_ET:&str="group-aside.et";
pub const KEY_GROUP_MOSH_SERVER:&str="group-aside.mosh-server";
pub const KEY_GROUP_ET_PORT:&str="group-aside.et-port";
pub const KEY_GROUP_AGENT:&str="group-aside.agent-forwarding";
pub const KEY_GROUP_X11:&str="group-aside.x11-forwarding";
pub const KEY_GROUP_NETWORK:&str="group-aside.network-device";
pub const KEY_GROUP_LEGACY:&str="group-aside.legacy-algorithms";
pub const KEY_GROUP_SKIP_ECDSA:&str="group-aside.skip-ecdsa";
pub const KEY_GROUP_BACKSPACE:&str="group-aside.backspace";
pub const KEY_GROUP_START_MODE:&str="group-aside.start-mode";
pub const KEY_GROUP_WEIGHT:&str="group-aside.font-weight";
pub const KEY_GROUP_PARENT: &str = "group-aside.parent";
pub const KEY_GROUP_PORT: &str = "group-aside.port";
pub const KEY_GROUP_NOTES: &str = "group-aside.notes";
pub const KEY_GROUP_THEME: &str = "group-aside.theme";
pub const KEY_GROUP_FONT: &str = "group-aside.font";
pub const KEY_GROUP_START: &str = "group-aside.startup";
pub const KEY_GROUP_ENCODING: &str = "group-aside.charset";
pub const KEY_GROUP_IDENTITY: &str = "group-aside.identity";
pub const KEY_GROUP_NAME: &str = "group-aside.name";
pub const KEY_GROUP_USER: &str = "group-aside.username";

pub const KEY_SERIAL_NOTES: &str = "serial-aside.notes";
pub const KEY_SERIAL_DEVICE: &str = "serial-aside.device";
pub const KEY_SERIAL_MODAL_DEVICE: &str = "serial-modal.device";
pub const KEY_SERIAL_MODAL_BAUD: &str = "serial-modal.baud";
pub const KEY_SERIAL_BAUD: &str = "serial-aside.baud";
pub const KEY_SERIAL_LABEL: &str = "serial-aside.label";
pub const KEY_SERIAL_MODAL_LABEL: &str = "serial-modal.label";
pub const KEY_SERIAL_CHARSET: &str = "serial-aside.charset";
pub const KEY_SERIAL_MODAL_CHARSET: &str = "serial-modal.charset";


// ---------------------------------------------------------------------------
// Public Types Preserved for `vault/mod.rs` and `shell.rs`
// ---------------------------------------------------------------------------

/// Stacked sub-panels reachable from `HostDetailsPanel` (with back arrow navigation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAsideSubPanel {
    CreateGroup,
    Proxy,
    JumpChain,
    EnvVars,
    TerminalTheme,
    TelnetTheme,
}

/// Borrowed input handles & selection state for the New/Edit Host aside.
pub struct HostAsideView<'a> {
    pub script_source: Option<&'a netcatty_domain::models::Host>,
    pub scripts: &'a [netcatty_domain::models::Snippet],
    pub width: f32,
    pub layout: netcatty_ui::overlay::NcAsideLayout,
    pub content_scroll: &'a ScrollHandle,
    pub plugin: Option<&'a Entity<plugin_connection::PluginDraft>>,
    pub external_editor_global_setup: bool,
    pub login_agent_available: Option<bool>,
    pub forwarding_agent_available: Option<bool>,
    pub group_configs: &'a [netcatty_domain::models::GroupConfig],
    pub editing_host_id: Option<&'a str>,
    pub protocol: HostProtocol,
    pub distro: &'a str,
    pub manual_brand: &'a str,
    pub selected_group: &'a str,
    pub available_groups: &'a [String],
    pub label_input: &'a Entity<InputState>,
    pub hostname_input: &'a Entity<InputState>,
    pub port_input: &'a Entity<InputState>,
    pub username_input: &'a Entity<InputState>,
    pub password_input: &'a Entity<InputState>,
    pub domain_input: &'a Entity<InputState>,
    pub can_save: bool,
    pub icon_picker: &'a HostIconPickerState,
    #[allow(dead_code)]
    pub auth_method: &'static str,
    pub sub_panel: Option<HostAsideSubPanel>,
    pub serial_baud: u32,
}

/// Borrowed input handles & selection state for the New Local Shell aside.
pub struct LocalShellAsideView<'a> {
    pub width: f32,
    pub layout: netcatty_ui::overlay::NcAsideLayout,
    pub content_scroll: &'a ScrollHandle,
    pub editing_label: Option<String>,
    pub selected_group: &'a str,
    pub available_groups: &'a [String],
    pub label_input: &'a Entity<InputState>,
    pub shell_input: &'a Entity<InputState>,
    pub start_dir_input: &'a Entity<InputState>,
    pub startup_cmd_input: &'a Entity<TextareaState>,
}

/// Official `isWindowsNamedPipePath` (`components/SerialConnectModal.tsx:121`, `02d-022`/`02d-027`).
pub use netcatty_domain::protocol::is_windows_named_pipe_path;

/// Accepted manual endpoints match the original domain/serialEndpoint.ts.
pub fn is_serial_endpoint_path(path: &str) -> bool {
    let path = path.trim();
    let lower = path.to_ascii_lowercase();
    path.starts_with("/dev/") || is_windows_named_pipe_path(path)
        || lower.strip_prefix(r"\\.\").unwrap_or(&lower).strip_prefix("com")
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

// ---------------------------------------------------------------------------
// Interactive Draft State Global (All 24 Host Sections + Sub-Panels + Modals)
// ---------------------------------------------------------------------------



#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsideOpenMenu {
    ParentGroup,
    Tags,
    Identity,
    KeyCert,
    RdpResolution,
    RdpColorDepth,
    TermType,
    LocalShellGroup,
    LocalShellProgram,
    SerialDataBits,
    SerialParity,
    SerialStopBits,
    SerialFlow,
    SerialPort,
    SerialBaud,
    GroupSshOption(&'static str),
    RdpIdentity,
    VncIdentity,
    TelnetIdentity,
}

#[derive(Debug, Clone)]
pub struct SerialTerminalOptions {
    pub open_menu: Option<AsideOpenMenu>,
    pub ports: Vec<SerialPortSummary>,
    pub(super) scan: Option<std::sync::Weak<()>>,
    pub selected_port: String,
    pub data_bits: u8,
    pub parity: &'static str,
    pub stop_bits: &'static str,
    pub flow_control: &'static str,
    /// Baud rate selected in the form. `None` retains the initial host rate. Electron keeps
    /// `baudRate` as a JS number (`SerialAdvancedOptions.tsx:53`), so values beyond `u32` survive.
    pub baud_edit: Option<f64>,
    /// Keyboard-active row of the port and baud combobox popovers (`combobox.tsx` `activeIndex`).
    pub port_active: isize,
    pub baud_active: isize,
    /// Last rendered input text of each combobox; a change resets the active row.
    pub port_query: String,
    pub baud_query: String,

    pub ctrl_h: bool,
    pub backspace_changed: bool,
    pub byte_oriented_backspace: bool,
    pub local_echo: bool,
    pub line_mode: bool,
    pub save_config: bool,
    pub(crate) advanced_open: bool,
    pub(super) backspace_open: bool,
}

#[derive(Debug, Clone)]
pub struct JumpHostChoice {
    pub(super) current: bool,
    pub(super) distro: Option<String>,
    pub(super) avatar: Option<crate::chrome::distro_avatar::HostAvatarOverride>,
    pub hostname: String,
    pub id: String,
    pub label: String,
    pub available: bool,
}

impl JumpHostChoice {
    pub fn new(host: &netcatty_domain::models::Host, current_host_id: Option<&str>) -> Self {
        Self {
            id: host.id.clone(),
            label: host.label.clone(),
            hostname: host.hostname.clone(),
            current: current_host_id == Some(host.id.as_str()),
            distro: host.distro.clone(),
            avatar: crate::shell::host_avatar_override(host),
            available: current_host_id != Some(host.id.as_str())
                && netcatty_domain::protocol::can_serve_as_ssh_jump_host(host.protocol.as_ref()),
        }
    }
}

impl Default for SerialTerminalOptions {
    fn default() -> Self {
        Self {
            open_menu: None,
            ports: Vec::new(),
            scan: None,
            selected_port: String::new(),
            data_bits: 8,
            parity: "None",
            stop_bits: "1",
            flow_control: "None",
            baud_edit: None,
            port_active: -1,
            baud_active: -1,
            port_query: String::new(),
            baud_query: String::new(),
            ctrl_h: false,
            backspace_changed: false,
            byte_oriented_backspace: false,
            local_echo: false,
            line_mode: false,
            save_config: false,
            advanced_open: false,
            backspace_open: false,
        }
    }
}

impl SerialTerminalOptions {
    pub fn backspace_value(&self) -> &'static str {
        if self.ctrl_h { "ctrl-h" } else { "default" }
    }
}

#[derive(Clone, Copy)]
pub(super) enum SerialOptionSurface {
    Aside,
    Modal,
}

impl SerialOptionSurface {
    pub(super) fn device(self) -> &'static str {
        match self { Self::Aside => KEY_SERIAL_DEVICE, Self::Modal => KEY_SERIAL_MODAL_DEVICE }
    }

    pub(super) fn baud(self) -> &'static str {
        match self { Self::Aside => KEY_SERIAL_BAUD, Self::Modal => KEY_SERIAL_MODAL_BAUD }
    }

    pub(super) fn options(self, draft: &HostAsideInteractiveState) -> &SerialTerminalOptions {
        match self {
            Self::Aside => &draft.serial_aside_options,
            Self::Modal => &draft.serial_modal_options,
        }
    }

    pub(super) fn update(self, owner: gpui_kit::WindowId, cx: &mut App, update: impl FnOnce(&mut SerialTerminalOptions)) {
        HostAsideInteractiveState::update(owner, cx, |draft| {
            update(match self {
                Self::Aside => &mut draft.serial_aside_options,
                Self::Modal => &mut draft.serial_modal_options,
            });
        });
    }
}

/// The last agent control used matters: toggling Automatic back on lets
/// OpenSSH fall back, but editing a socket explicitly requests an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentLoginEdit {
    #[default]
    Unchanged,
    Toggle,
    Directive,
}

#[derive(Debug, Clone)]
pub struct HostAsideInteractiveState {
    pub notes_visible: bool,
    pub notes_preview: bool,
    pub edited_queue: Option<Vec<String>>,
    pub open_menu: Option<AsideOpenMenu>,
    // General
    pub tags: Vec<String>,
    // Port & Credentials
    pub login_method: &'static str,
    pub prefer_interactive_auth: bool,
    pub save_password: bool,
    pub selected_key_label: Option<String>,
    pub ssh_login_identities: Vec<login_identity::SavedLoginIdentity>,
    pub unlinked_login_method: &'static str,
    pub identity_active_row: isize,
    pub selected_identity_label: Option<String>,
    pub effective_login_username: String,
    pub selected_identity_id:Option<String>,
    pub host_choices: Vec<JumpHostChoice>,
    pub totp_editor: Option<authenticator::Editor>,
    pub totp_prompt_pattern: String,
    pub totp_auto_submit: bool,

    // Connect Behavior & SFTP
    pub default_connect_action: &'static str,
    pub active_protocol_tab: Option<HostProtocol>,
    pub legacy_primary_desktop: Option<HostProtocol>,
    pub protocol_configuration_edited: bool,
    pub connect_behavior_explicit: bool,
    pub default_protocol_before_ask: Option<HostProtocol>,
    pub removed_desktop_protocols: Vec<HostProtocol>,
    // Inherited identity displayed after toggling "Use host credentials" off.
    pub reset_login_previews: std::collections::BTreeMap<&'static str, String>,
    pub companion_rdp: bool,
    pub companion_vnc: bool,
    pub companion_telnet: bool,
    pub has_ssh_protocol:bool,
    pub rdp_share_login:bool,
    pub rdp_tunnel:bool,
    pub vnc_share_login:bool,
    pub vnc_tunnel:bool,
    pub sftp_file_protocol: Option<netcatty_domain::models::SftpFileProtocol>,
    pub sftp_sudo: Option<bool>,
    pub sftp_encoding: Option<netcatty_domain::models::SftpFilenameEncoding>,
    pub sftp_follow_symlinks: bool,
    pub sftp_show_hidden: bool,
    // Remote Desktop Options
    pub desktop: desktop_settings::DesktopSettings,
    // Appearance
    pub charset: Option<String>,
    pub terminal_theme: Option<String>,
    pub companion_telnet_theme: Option<String>,
    pub theme_edited: bool,
    pub font_size_overridden: bool,
    pub font_size_edited: bool,
    pub font_size: u8,
    // Mosh & EternalTerminal
    pub mosh_enabled: Option<bool>,
    pub et_enabled: Option<bool>,
    pub et_silent: bool,
    // System SSH Agent & Forwarding & X11
    pub use_system_ssh_agent: bool,
    pub agent_login_edit: AgentLoginEdit,
    pub only_use_configured_keys: bool,
    pub forward_ssh_agent: bool,
    pub x11_forwarding: Option<bool>,
    pub x11_trusted: bool,
    pub keepalive_override: Option<bool>,
    pub keepalive_activated: bool,
    // Device Type & Algorithms & Terminal Behavior
    pub network_device: Option<bool>,
    pub os_selection: &'static str,
    pub detected_distro: Option<String>,
    pub os_open: bool,
    pub ssh_algorithms: ssh_algorithms::Editor,
    pub show_line_timestamps: Option<bool>,
    pub(super) show_line_timestamps_focus: Option<FocusHandle>,
    pub external_editor_shell_integration: Option<bool>,
    pub ssh_input_compatibility: bool,
    pub(super) ssh_input_compatibility_focus: Option<FocusHandle>,
    pub term_type: &'static str,
    pub backspace_mode: Option<String>,
    // Jump Chain / Proxy / Env Vars / Startup
    /// Editable effective chain. An explicit empty chain forces direct connections.
    pub jump_hops: Vec<String>,
    pub jump_overridden: bool,
    pub group_jump_hops: Vec<String>,
    pub proxy_profiles:Vec<(String,String)>,
    pub proxy_profile_id:Option<String>,
    pub proxy_choices: proxy::ProxyChoices,
    pub inherited_proxy_address:String,
    pub inherited_proxy_command:String,
    pub inherited_proxy_kind: Option<&'static str>,
    pub inherited_proxy_profile: Option<String>,
    pub inherited_proxy_identity: Option<String>,
    pub proxy_identity_id: Option<String>,
    pub proxy_kind: &'static str,
    pub env_vars: Option<Vec<EnvVar>>,
    pub multiline_run_mode: Option<netcatty_domain::models::MultiLineRunMode>,
    // Live Connection Test
    // Group Aside inherited defaults
    pub group_protocols: group_protocols::GroupProtocols,
    pub group_font_size: Option<u8>,
    pub group_global_size: bool,
    pub group_initial_env: Option<Vec<EnvVar>>,
    pub group_parent_choices:Vec<String>,
    // Serial Aside & SerialConnectModal
    pub serial_aside_options: SerialTerminalOptions,
    pub(crate) serial_password_edit: serial_credentials::PasswordEdit,
    pub(crate) serial_password_present: bool,
    pub serial_modal_options: SerialTerminalOptions,
    // Import Modal
    // Available vault context mirrored from shell (identities/keys/hosts for pickers)
    pub known_key_labels: Vec<String>,
    pub known_identities: Vec<(String, String, String)>,
    pub known_host_labels: Vec<String>,
    // Live Vault catalog hydrated from Keychain & Vault tags (zero hardcoded fixtures)
    pub known_keys: Vec<SshKeyPickerItem>,
    pub known_certs: Vec<SshKeyPickerItem>,
    pub known_tags: Vec<String>,
    // 3-way SshCredentialPickerSection state (`02a-135..139`)
    pub credential_picker: SshCredentialPickerState,
}

impl Default for HostAsideInteractiveState {
    fn default() -> Self {
        Self {
            open_menu: None,
            notes_visible: false,
            notes_preview: false,
            edited_queue: None,
            tags: Vec::new(),
            login_method: "Automatic",
            prefer_interactive_auth: false,
            save_password: true,
            selected_key_label: None,
            ssh_login_identities: Vec::new(),
            unlinked_login_method: "Automatic",
            identity_active_row: -1,
            selected_identity_label: None,
            effective_login_username: String::new(),
            selected_identity_id:None,
            host_choices:Vec::new(),
            totp_editor: None,
            totp_prompt_pattern: String::new(),
            totp_auto_submit: true,

            default_connect_action: "SSH",
            active_protocol_tab: None,
            legacy_primary_desktop: None,
            protocol_configuration_edited: false,
            connect_behavior_explicit: false,
            default_protocol_before_ask: None,
            removed_desktop_protocols: Vec::new(),
            reset_login_previews: Default::default(),
            companion_rdp:false, companion_vnc:false, companion_telnet:false, has_ssh_protocol:true,
            rdp_share_login:false,rdp_tunnel:true,vnc_share_login:false,vnc_tunnel:true,
            sftp_file_protocol: None,
            sftp_sudo: None,
            sftp_encoding: None,
            sftp_follow_symlinks: true,
            sftp_show_hidden: false,
            desktop: Default::default(),
            charset: None,
            terminal_theme: None,
            companion_telnet_theme: None,
            theme_edited: false,
            font_size_overridden: false,
            font_size_edited: false,
            font_size: 14,
            mosh_enabled: None,
            et_enabled: None,
            et_silent: false,
            use_system_ssh_agent: true,
            agent_login_edit: AgentLoginEdit::Unchanged,
            only_use_configured_keys: false,
            forward_ssh_agent: false,
            x11_forwarding: None,
            x11_trusted: false,
            keepalive_override: None,
            keepalive_activated: false,
            network_device: None,
            os_selection: "auto",
            detected_distro: None,
            os_open: false,
            ssh_algorithms: Default::default(),
            show_line_timestamps: None,
            show_line_timestamps_focus: None,
            external_editor_shell_integration: None,
            ssh_input_compatibility: false,
            ssh_input_compatibility_focus: None,
            term_type: "xterm-256color",
            backspace_mode: None,
            jump_hops: Vec::new(),
            jump_overridden: false,
            group_jump_hops: Vec::new(),
            proxy_profiles:Vec::new(),proxy_profile_id:None,
            proxy_kind: "Inherit", proxy_choices: Default::default(), proxy_identity_id: None, inherited_proxy_address:String::new(), inherited_proxy_command:String::new(), inherited_proxy_kind:None, inherited_proxy_profile:None, inherited_proxy_identity:None,
            env_vars: None,
            multiline_run_mode: None,
            group_protocols:Default::default(),
            group_font_size: None,
            group_global_size: false,
            group_initial_env: None,
            group_parent_choices:Vec::new(),
            serial_aside_options: SerialTerminalOptions::default(),
            serial_password_edit: serial_credentials::PasswordEdit::Unchanged,
            serial_password_present: false,
            serial_modal_options: SerialTerminalOptions::default(),
            known_key_labels: Vec::new(),
            known_identities: Vec::new(),
            known_host_labels: Vec::new(),
            known_keys: Vec::new(),
            known_certs: Vec::new(),
            known_tags: Vec::new(),
            credential_picker: SshCredentialPickerState::default(),
        }
    }
}

use crate::ui_bridge::WindowState;

impl HostAsideInteractiveState {
    pub fn accept_key_path(&mut self, path: &str, source: LocalKeyFileSource) {
        if self.credential_picker.add_local_key_file(path, source).is_some() {
            self.selected_key_label = None;
            self.login_method = "SSH Key";
            self.open_menu = None;
        }
    }

    pub(crate) fn editor_protocol(protocol: HostProtocol) -> HostProtocol {
        match protocol {
            HostProtocol::Mosh | HostProtocol::Et => HostProtocol::Ssh,
            other => other,
        }
    }

    pub(crate) fn enabled_host_protocols(&self, primary: HostProtocol) -> Vec<HostProtocol> {
        let primary = Self::editor_protocol(primary);
        [
            (HostProtocol::Ssh, self.has_ssh_protocol),
            (HostProtocol::Rdp, self.companion_rdp),
            (HostProtocol::Vnc, self.companion_vnc),
            (HostProtocol::Telnet, self.companion_telnet),
        ].into_iter()
            .filter_map(|(p, enabled)| (p == primary || enabled).then_some(p))
            .collect()
    }

    pub fn snapshot(owner: gpui_kit::WindowId, cx: &App) -> Self {
        WindowState::<Self>::get(owner,cx).cloned().unwrap_or_default()
    }

    pub fn update(owner: gpui_kit::WindowId, cx: &mut App, f: impl FnOnce(&mut Self)) {
        f(WindowState::<Self>::get_mut(owner,cx));
        cx.refresh_windows();
    }

    pub fn close_open_menu(owner: gpui_kit::WindowId, cx: &mut App) -> bool {
        if WindowState::<Self>::get(owner,cx).is_some() {
            let state = WindowState::<Self>::get_mut(owner,cx);
            let mut closed = false;
            if state.open_menu.is_some() {
                state.open_menu = None;
                closed = true;
            }
            for form in [&mut state.serial_aside_options, &mut state.serial_modal_options] {
                closed |= form.open_menu.take().is_some();
                closed |= std::mem::take(&mut form.backspace_open);
            }
            if state.credential_picker.popover_open {
                state.credential_picker.popover_open = false;
                closed = true;
            }
            if closed {
                cx.refresh_windows();
                return true;
            }
        }
        false
    }

    /// Hydrate live Vault keys, certificates, identities, and tags without overwriting draft form edits.
    pub fn sync_vault_catalog(
        owner: gpui_kit::WindowId,
        keys: Vec<SshKeyPickerItem>,
        certs: Vec<SshKeyPickerItem>,
        identities: Vec<(String, String, String)>,
        tags: Vec<String>,
        cx: &mut App,
    ) {
        let state = WindowState::<Self>::get_mut(owner,cx);
        state.known_key_labels = keys.iter().map(|k| k.label.clone()).collect();
        state.known_keys = keys;
        state.known_certs = certs;
        state.known_identities = identities;
        state.known_tags = tags;
    }

    /// Reset per-host draft state when opening New Host or Edit Host aside.
    pub fn reset_for_host(
        tags: Vec<String>,
        startup_cmd: Option<&str>,
        known_hosts: Vec<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let input_owner = window.window_handle().window_id();
        UiInputRegistry::remove_prefix(input_owner, "host-aside.", cx);
        if let Some(cmd) = startup_cmd {
            if !cmd.is_empty() {
                UiInputRegistry::ensure_textarea(
                    KEY_HOST_STARTUP_CMD,
                    cmd,
                    "Command to run on connect (e.g., cd /app && ls)",
                    window,
                    cx,
                );
            }
        }
        let show_line_timestamps_focus = cx.focus_handle();
        let ssh_input_compatibility_focus = cx.focus_handle();
        Self::update(input_owner, cx, |s| {
            let keys = s.known_key_labels.clone();
            let ids = s.known_identities.clone();
            *s = Self::default();
            s.tags = tags;
            s.show_line_timestamps_focus = Some(show_line_timestamps_focus);
            s.ssh_input_compatibility_focus = Some(ssh_input_compatibility_focus);
            s.known_key_labels = keys;
            s.known_identities = ids;
            s.known_host_labels = known_hosts;
        });
    }

    pub fn clamp_font_size(size: i32) -> u8 {
        size.clamp(netcatty_domain::appearance::MIN_FONT_SIZE as i32, netcatty_domain::appearance::MAX_FONT_SIZE as i32) as u8
    }
}

/// Pure preview helper for `ImportVaultDialog`: runs the real `netcatty-domain`
/// parser and returns `(hosts_count, groups_count, keys_count)` or an error message.
pub fn preview_import_counts(
    format: ImportFormat,
    raw: &str,
) -> Result<(usize, usize, usize), String> {
    if raw.trim().is_empty() {
        return Ok((0, 0, 0));
    }
    let importer: Box<dyn VaultImporter> = match format {
        ImportFormat::OpenSshConfig => Box::new(OpenSshConfigImporter::default()),
        ImportFormat::Csv => Box::new(CsvImporter),
        ImportFormat::PuttyReg => Box::new(PuttyRegImporter),
        ImportFormat::MobaxtermIni => Box::new(MobaXtermImporter),
        ImportFormat::SecureCrt => Box::new(SecureCrtImporter),
        ImportFormat::FinalShell => Box::new(FinalShellImporter),
        ImportFormat::RdpFile => Box::new(RdpFileImporter),
        ImportFormat::NetcattyJson => Box::new(NetcattyJsonImporter),
    };
    let parsed = importer.import_str(raw).map_err(|e| e.to_string())?;
    Ok((parsed.hosts.len(), parsed.groups.len(), parsed.keys.len()))
}

// ---------------------------------------------------------------------------
// Small UI Helpers
// ---------------------------------------------------------------------------

