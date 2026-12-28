use super::*;

pub(super) fn deserialize_ssh_input_compatibility<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    // This field previously passed through as arbitrary JSON. A non-boolean
    // value was never an enabled compatibility mode in the original runtime.
    Option::<Value>::deserialize(deserializer).map(|value| value.map(|value| value == Value::Bool(true)))
}

fn deserialize_external_editor_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    // Only literal booleans override the device setting (domain/externalEditor.ts).
    Value::deserialize(deserializer).map(|value| value.as_bool())
}

/// Complete wire-compatible Host entity (`../netcatty/domain/models/connection.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    pub id: EntityId,
    pub label: String,
    pub hostname: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default)]
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_protocol_behavior: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_host_os")]
    pub os: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_override: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_file_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_file_paths: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<HostProtocol>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_connection: Option<PluginConnectionConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_password: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<HostAuthMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_policy_version: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires_mfa: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub totp: Option<HostTotpConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_ssh_agent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identities_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_forwarding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x11_forwarding: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x11_display: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_command_run_mode: Option<MultiLineRunMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_script_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_script_ids: Option<Vec<EntityId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_triggers: Option<Vec<HostOutputTrigger>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_profile_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_config: Option<ProxyConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct_proxy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_chain: Option<HostChainConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_variables: Option<Vec<EnvVar>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mosh_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mosh_server_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mosh_ports: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub et_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub et_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distro: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distro_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual_distro: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_mode: Option<HostIconMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_id: Option<HostIconId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_color_mode: Option<HostIconColorMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<HostIconColorId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_color_custom: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial_config: Option<SerialConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rdp_config: Option<RdpConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vnc_config: Option<VncConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sftp_sudo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sftp_file_protocol: Option<SftpFileProtocol>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sftp_encoding: Option<SftpFilenameEncoding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sftp_bookmarks: Option<Vec<SftpBookmark>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sftp_follow_terminal_cwd: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_source_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_algorithms: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_ecdsa_host_key: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithms: Option<HostAlgorithmOverrides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keepalive_interval: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keepalive_count_max: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keepalive_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_tcp_connect_timeout_seconds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_auth_ready_timeout_seconds: Option<u32>,
    #[serde(default, deserialize_with = "deserialize_ssh_input_compatibility", skip_serializing_if = "Option::is_none")]
    pub ssh_input_compatibility: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_external_editor_override", skip_serializing_if = "Option::is_none")]
    pub external_editor_shell_integration: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_line_timestamps: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backspace_behavior: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_dynamic_tab_title: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_connected_at: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_shell: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_shell_args: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_shell_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_shell_icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_start_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_keys_to_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_keychain: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backed_by_saved_host: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_open_sftp_panel: Option<bool>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

impl Host {
    /// Local draft fields only. Do not project arbitrary nested values, even
    /// from an otherwise harmless-looking field such as an invalid port.
    pub fn recovery_fields(row: &Value) -> Value {
        let mut fields = serde_json::json!({});
        for (parent, keys) in [
            ("", &["port", "protocol", "proxyProfileId", "identityId", "identityFileId",
                "localShell", "localShellArgs", "localStartDir"][..]),
            ("proxyConfig", &["type", "host", "port", "command", "identityId"][..]),
            ("hostChain", &["hostIds"][..]),
        ] {
            let source = if parent.is_empty() { row } else { &row[parent] };
            for &key in keys {
                let Some(value) = source.get(key) else { continue };
                let valid = match key {
                    "port" => value.is_number() || value.is_string(),
                    "localShellArgs" | "hostIds" => value.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
                    _ => value.is_string(),
                };
                let target = if parent.is_empty() { &mut fields } else { &mut fields[parent] };
                target[key] = if valid { value.clone() } else { Value::Null };
            }
        }
        fields
    }

    pub fn valid_recovery_edit(original: &Value, edited: &Value) -> bool {
        fn same_keys(a: &Value, b: &Value) -> bool {
            match (a.as_object(), b.as_object()) {
                (Some(a), Some(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|n| same_keys(v, n))),
                (None, None) => true,
                _ => false,
            }
        }
        Self::recovery_fields(edited) == *edited && same_keys(original, edited)
    }

    /// Effective `addKeysToAgent` directive (first-class field with legacy `extras` fallback).
    pub fn effective_add_keys_to_agent(&self) -> Option<&str> {
        self.add_keys_to_agent.as_deref().or_else(|| {
            self.extras
                .get("addKeysToAgent")
                .and_then(Value::as_str)
        })
    }

    /// Effective `useKeychain` flag (first-class field with legacy `extras` fallback).
    pub fn effective_use_keychain(&self) -> Option<bool> {
        self.use_keychain
            .or_else(|| self.extras.get("useKeychain").and_then(Value::as_bool))
    }

    /// Whether this host is marked ephemeral (first-class field or legacy `extras`).
    pub fn is_ephemeral(&self) -> bool {
        self.ephemeral
            .or_else(|| {
                self.extras
                    .get("ephemeral")
                    .or_else(|| self.extras.get("isEphemeral"))
                    .and_then(Value::as_bool)
            })
            == Some(true)
    }

    /// Whether this ephemeral connection is backed by a saved vault host.
    pub fn is_backed_by_saved_host(&self) -> bool {
        self.backed_by_saved_host
            .or_else(|| {
                self.extras
                    .get("backedBySavedHost")
                    .and_then(Value::as_bool)
            })
            == Some(true)
    }

    /// Effective `autoOpenSftpPanel` override (first-class field with legacy `extras` fallback).
    pub fn effective_auto_open_sftp_panel(&self) -> Option<bool> {
        self.auto_open_sftp_panel
            .or_else(|| self.extras.get("autoOpenSftpPanel").and_then(Value::as_bool))
    }
}

impl Default for Host {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            hostname: String::new(),
            port: None,
            username: String::new(),
            identity_id: None,
            group: None,
            connect_protocol_behavior: None,
            tags: Vec::new(),
            os: default_host_os(),
            os_override: None,
            device_type: None,
            identity_file_id: None,
            identity_file_paths: None,
            protocol: None,
            plugin_connection: None,
            password: None,
            save_password: None,
            auth_method: None,
            auth_policy_version: None,
            requires_mfa: None,
            totp: None,
            use_ssh_agent: None,
            identity_agent: None,
            identities_only: None,
            agent_forwarding: None,
            x11_forwarding: None,
            x11_display: None,
            created_at: None,
            startup_command: None,
            startup_command_run_mode: None,
            login_script_id: None,
            connect_script_ids: None,
            output_triggers: None,
            proxy_profile_id: None,
            proxy_config: None,
            direct_proxy: None,
            host_chain: None,
            environment_variables: None,
            charset: None,
            mosh_enabled: None,
            mosh_server_path: None,
            mosh_ports: None,
            et_enabled: None,
            et_port: None,
            theme: None,
            theme_override: None,
            font_family: None,
            font_family_override: None,
            font_size: None,
            font_size_override: None,
            font_weight: None,
            font_weight_override: None,
            distro: None,
            distro_mode: None,
            manual_distro: None,
            icon_mode: None,
            icon_id: None,
            icon_color_mode: None,
            icon_color: None,
            icon_color_custom: None,
            telnet_port: None,
            telnet_enabled: None,
            telnet_identity_id: None,
            telnet_username: None,
            telnet_password: None,
            serial_config: None,
            rdp_config: None,
            vnc_config: None,
            sftp_sudo: None,
            sftp_file_protocol: None,
            sftp_encoding: None,
            sftp_bookmarks: None,
            sftp_follow_terminal_cwd: None,
            managed_source_id: None,
            legacy_algorithms: None,
            skip_ecdsa_host_key: None,
            algorithms: None,
            keepalive_interval: None,
            keepalive_count_max: None,
            keepalive_override: None,
            ssh_tcp_connect_timeout_seconds: None,
            ssh_auth_ready_timeout_seconds: None,
            ssh_input_compatibility: None,
            external_editor_shell_integration: None,
            show_line_timestamps: None,
            backspace_behavior: None,
            disable_dynamic_tab_title: None,
            pinned: None,
            last_connected_at: None,
            local_shell: None,
            local_shell_args: None,
            local_shell_name: None,
            local_shell_icon: None,
            local_start_dir: None,
            notes: None,
            order: None,
            add_keys_to_agent: None,
            use_keychain: None,
            ephemeral: None,
            backed_by_saved_host: None,
            auto_open_sftp_panel: None,
            extras: BTreeMap::new(),
        }
    }
}

impl Host {
    /// Old SSH records used the character-by-character path before it became optional.
    pub fn fill_legacy_ssh_input_compatibility(&mut self) {
        if self.protocol.as_ref().is_none_or(|protocol| protocol.as_str() == "ssh") {
            self.ssh_input_compatibility.get_or_insert(true);
        }
    }

    /// Returns the 3-state proxy override state for this host (#15 #10).
    pub fn proxy_override_state(&self) -> FieldOverride<ProxySelection> {
        if self.direct_proxy == Some(true) {
            return FieldOverride::Direct;
        }
        if let Some(ref id) = self.proxy_profile_id {
            if !id.is_empty() {
                return FieldOverride::Override(ProxySelection::Profile(id.clone()));
            }
        }
        if let Some(ref cfg) = self.proxy_config {
            return FieldOverride::Override(ProxySelection::Inline(cfg.clone()));
        }
        FieldOverride::Inherit
    }

    /// Apply a 3-state proxy override without clobbering sibling fields.
    pub fn set_proxy_override(&mut self, state: FieldOverride<ProxySelection>) {
        match state {
            FieldOverride::Inherit => {
                self.direct_proxy = None;
                self.proxy_profile_id = None;
                self.proxy_config = None;
            }
            FieldOverride::Direct => {
                self.direct_proxy = Some(true);
                self.proxy_profile_id = None;
                self.proxy_config = None;
            }
            FieldOverride::Override(ProxySelection::Profile(id)) => {
                self.direct_proxy = None;
                self.proxy_profile_id = Some(id);
                self.proxy_config = None;
            }
            FieldOverride::Override(ProxySelection::Inline(cfg)) => {
                self.direct_proxy = None;
                self.proxy_profile_id = None;
                self.proxy_config = Some(cfg);
            }
        }
    }

    /// Set an explicit credential override (password or key) and clear stale `identity_id` (#15 #10).
    pub fn set_explicit_password(&mut self, password: Option<String>) {
        self.identity_id = None;
        self.password = password;
        if self.password.is_some() {
            self.auth_method = Some(HostAuthMethod::Password);
            self.auth_policy_version = Some(1);
        }
    }

    /// Set an explicit SSH key override and clear stale `identity_id` (#15 #10).
    pub fn set_explicit_key(&mut self, key_id: Option<EntityId>) {
        self.identity_id = None;
        self.identity_file_id = key_id;
        if self.identity_file_id.is_some() {
            self.auth_method = Some(HostAuthMethod::Key);
            self.auth_policy_version = Some(1);
        }
    }

    /// Enforce Mosh / Eternal Terminal mutual exclusion (#15 #10).
    pub fn set_mosh_enabled(&mut self, enabled: bool) {
        self.mosh_enabled = Some(enabled);
        if enabled {
            self.et_enabled = Some(false);
        }
    }

    /// Enforce Mosh / Eternal Terminal mutual exclusion (#15 #10).
    pub fn set_et_enabled(&mut self, enabled: bool) {
        self.et_enabled = Some(enabled);
        if enabled {
            self.mosh_enabled = Some(false);
        }
    }
}

/// Selected proxy target (either a saved profile ID or inline config).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxySelection {
    Profile(EntityId),
    Inline(ProxyConfig),
}

impl Host {
    pub(in crate::models) fn fill_legacy_serial_config(&mut self) {
        if self.serial_config.is_some()
            || self.protocol != Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Serial))
        {
            return;
        }
        let Some(baud_rate) = self.port.filter(|&baud| baud > 0).map(u32::from) else {
            return;
        };
        self.serial_config = Some(SerialConfig {
            path: self.hostname.clone(),
            baud_rate,
            data_bits: None,
            stop_bits: None,
            parity: None,
            flow_control: None,
            local_echo: None,
            line_mode: None,
            backspace_behavior: None,
            byte_oriented_backspace: None,
            extras: BTreeMap::new(),
        });
    }
}

/// Sanitize a Host before persistence or connection (#15 #10):
/// - Ensures Mosh and ET are mutually exclusive (ET wins if both true, matching preferred transport order).
/// - Clears stale `identity_id` if host explicitly pins a password or key with `auth_policy_version == Some(1)`.
/// - Allowlists RDP and VNC config fields, dropping plaintext passwords and unknown extras.
pub fn sanitize_host(mut host: Host) -> Host {
    if host.mosh_enabled == Some(true) && host.et_enabled == Some(true) {
        // Mutual exclusion: keep ET (higher priority in telnet -> et -> mosh -> ssh).
        host.mosh_enabled = Some(false);
    }

    // Explicit user edits detach a previous identity at the point of selection.
    // A stored identity ID (including the empty opt-out) must survive re-opening.
    if let Some(rdp) = host.rdp_config.take() {
        host.rdp_config = crate::remote_desktop::sanitize_rdp_config(&rdp);
    }
    if let Some(vnc) = host.vnc_config.take() {
        host.vnc_config = crate::remote_desktop::sanitize_vnc_config(&vnc);
    }

    host.label = host.label.trim().to_string();
    host.hostname = host.hostname.trim().to_string();
    host.username = host.username.trim().to_string();
    host.apply_local_host_defaults();
    host.fill_legacy_serial_config();
    host
}

/// Default configuration for a host group; inherited by descendant hosts when unset.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupConfig {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_password: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<HostAuthMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_file_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_file_paths: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<HostProtocol>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_forwarding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x11_forwarding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_profile_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_config: Option<ProxyConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct_proxy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_chain: Option<HostChainConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_command_run_mode: Option<MultiLineRunMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_script_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_algorithms: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_ecdsa_host_key: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithms: Option<HostAlgorithmOverrides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_variables: Option<Vec<EnvVar>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mosh_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mosh_server_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mosh_ports: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub et_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub et_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telnet_password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rdp_config: Option<RdpConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vnc_config: Option<VncConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backspace_behavior: Option<String>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

fn migrate_terminal_font(family: &mut Option<String>, enabled: &mut Option<bool>) {
    if crate::appearance::is_deprecated_primary_font_id(family.as_deref()) {
        *family = None;
        if *enabled == Some(true) {
            *enabled = Some(false);
        }
    }
}

impl Host {
    /// Local presentation defaults must not change the winning fields of a sync document.
    pub fn apply_local_host_defaults(&mut self) {
        migrate_terminal_font(&mut self.font_family, &mut self.font_family_override);
        self.sanitize_icon_appearance();
        self.fill_legacy_ssh_input_compatibility();
    }
}

impl GroupConfig {
    pub fn sanitize_for_vault(&mut self) {
        migrate_terminal_font(&mut self.font_family, &mut self.font_family_override);
        if self.auth_method.is_none()
            && self.password.as_deref().is_some_and(|p| !p.is_empty())
            && self.identity_id.as_deref().is_none_or(str::is_empty)
            && self.identity_file_id.as_deref().is_none_or(str::is_empty)
            && self.identity_file_paths.as_ref().is_none_or(Vec::is_empty)
        {
            self.auth_method = Some(HostAuthMethod::Password);
        }
        self.rdp_config = self.rdp_config.as_ref().and_then(crate::remote_desktop::sanitize_rdp_config);
        self.vnc_config = self.vnc_config.as_ref().and_then(crate::remote_desktop::sanitize_vnc_config);
        self.extras.remove("singleChannelSsh");
    }
}

#[cfg(test)]
mod vault_migration_tests {
    use super::*;
    use crate::models::SyncPayload;
    use serde_json::json;

    #[test]
    fn vault_migration_restores_font_inheritance_and_preserves_custom_fonts() {
        for font in ["pingfang-sc", "comic-sans-ms", "microsoft-yahei", "custom"] {
            let raw = json!({
                "hosts":[{"id":"a","hostname":"x","label":"x","username":"root",
                    "fontFamily":font,"fontFamilyOverride":true}],
                "groupConfigs":[{"path":"a","fontFamily":font,"fontFamilyOverride":true,
                    "rdpConfig":{"username":"  a  "},"vncConfig":{},"singleChannelSsh":true,
                    "other":42,"password":"fixture"}]
            });
            let expected = (font == "custom").then_some(font);
            let vault: SyncPayload = serde_json::from_value(raw.clone()).unwrap();
            let host = &vault.hosts[0];
            let group = &vault.group_configs[0];
            assert_eq!(host.font_family.as_deref(), expected);
            assert_eq!(group.font_family.as_deref(), expected);
            assert_eq!(host.font_family_override, Some(expected.is_some()));
            assert_eq!(group.font_family_override, host.font_family_override);
            assert_eq!(group.auth_method, Some(HostAuthMethod::Password));
            assert_eq!(group.rdp_config.as_ref().unwrap().username.as_deref(), Some("a"));
            assert!(group.vnc_config.is_none());
            assert!(!group.extras.contains_key("singleChannelSsh"));
            assert_eq!(group.extras["other"], 42);

            let mut wire = raw;
            wire["convergentSync"] = json!({});
            let sync: SyncPayload = serde_json::from_value(wire).unwrap();
            assert_eq!(sync.hosts[0].font_family.as_deref(), Some(font));
            assert_eq!(sync.group_configs[0].font_family.as_deref(), Some(font));
            assert_eq!(sync.group_configs[0].extras["singleChannelSsh"], true);
            assert!(sync.group_configs[0].auth_method.is_none());
        }
    }

    #[test]
    fn vault_migration_leaves_unset_flags_and_key_auth_alone() {
        let mut group: GroupConfig = serde_json::from_value(json!({
            "path":"team","fontFamily":"pingfang-sc","identityFileId":"user-key","password":"fixture"
        })).unwrap();
        group.sanitize_for_vault();
        assert!(group.font_family.is_none() && group.font_family_override.is_none());
        assert!(group.auth_method.is_none());
        let once = group.clone();
        group.sanitize_for_vault();
        assert_eq!(once, group);
    }
}
