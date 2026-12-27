use super::*;

pub(super) const MAX_TRANSCRIPT_BYTES: usize = 1_000_000;

/// Only the provider's validated configuration crosses the extension boundary.
/// Debug output intentionally excludes opaque settings and credential references.
#[derive(Clone)]
pub struct PluginTerminalLaunch {
    pub(super) host_id: String,
    protocol: String,
    pub(super) hostname: String,
    pub(super) config: Arc<netcatty_domain::models::PluginConnectionConfig>,
}

impl std::fmt::Debug for PluginTerminalLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginTerminalLaunch")
            .field("protocol", &self.protocol)
            .finish_non_exhaustive()
    }
}

/// Protocol-specific launch specification for terminal transports.
#[derive(Debug, Clone)]
pub enum TerminalLaunchSpec {
    Plugin(PluginTerminalLaunch),
    Local(LocalPtyConfig),
    Ssh(SshConnectConfig),
    Telnet(TelnetConfig),
    Serial(SerialConfig),
    Mosh(MoshConfig),
    EternalTerminal(EtConfig),
}

impl TerminalLaunchSpec {
    pub(crate) fn plugin(host: &netcatty_domain::models::Host) -> Option<Self> {
        let protocol = host.protocol.as_ref()?.as_str();
        let raw = host.plugin_connection.as_ref()?;
        let config = netcatty_domain::plugin_connection::sanitize(protocol, raw.clone())?;
        // A malformed credential reference cannot silently become anonymous access.
        if config.authentication_provider_id != raw.authentication_provider_id
            || config.credential_id != raw.credential_id
        {
            return None;
        }
        Some(Self::Plugin(PluginTerminalLaunch {
            host_id: host.id.clone(),
            hostname: host.hostname.clone(),
            protocol: protocol.to_owned(),
            config: Arc::new(config),
        }))
    }

    pub(super) fn input_write_policy(&self) -> InputWritePolicy {
        match self {
            Self::Ssh(config) if config.input_compatibility => InputWritePolicy::SshCompatible,
            Self::Plugin(_) | Self::Ssh(_) => InputWritePolicy::Whole,
            Self::Local(config) if config.ssh_input_compatibility == Some(true) => InputWritePolicy::SshCompatible,
            Self::Local(config) if config.ssh_input_compatibility == Some(false) => InputWritePolicy::Whole,
            Self::Serial(config) if config.line_mode == Some(true) => InputWritePolicy::Whole,
            _ => InputWritePolicy::Legacy,
        }
    }

    pub(super) fn configured_charset(&self) -> Option<&str> {
        match self {
            Self::Ssh(config) => config.terminal_charset.as_deref(),
            Self::Telnet(config) => config.terminal_charset.as_deref(),
            Self::Serial(config) => config.terminal_charset.as_deref(),
            _ => None,
        }
    }

    pub(crate) fn mosh_target(session_id: String, hostname: String, username: String, port: u16) -> Self {
        Self::Mosh(MoshConfig {
            ssh: Some(Box::new(SshConnectConfig {
                session_id: session_id.clone(),
                hostname: hostname.clone(),
                username: username.clone(),
                port,
                ..SshConnectConfig::default()
            })),
            session_id,
            hostname,
            port,
            username,
            mosh_binary: None,
            mosh_server_path: None,
            ssh_identity_file: None,
            extra_args: Vec::new(),
            cols: 80,
            rows: 24,
        })
    }

    pub(crate) fn et_target(hostname: String, username: String, ssh_port: u16) -> Self {
        Self::EternalTerminal(EtConfig {
            ssh: Some(Box::new(SshConnectConfig {
                hostname: hostname.clone(),
                username: username.clone(),
                port: ssh_port,
                ..SshConnectConfig::default()
            })),
            session_id: String::new(),
            hostname,
            username,
            ssh_port: Some(ssh_port),
            et_port: 2022,
            jump_et_port: None,
            et_binary: None,
            extra_args: Vec::new(),
            cols: 80,
            rows: 24,
        })
    }

    pub(crate) fn network_target(
        &self,
    ) -> Option<netcatty_domain::models::settings::SessionNetworkTarget> {
        let (hostname, username, port) = match self {
            Self::Ssh(c) => (&c.hostname, c.username.as_str(), c.port),
            Self::Mosh(c) => (&c.hostname, c.username.as_str(), c.port),
            Self::EternalTerminal(c) => (
                &c.hostname, c.username.as_str(),
                c.ssh.as_ref().map(|ssh| ssh.port).or(c.ssh_port).unwrap_or(22),
            ),
            Self::Telnet(c) => (
                &c.hostname,
                c.username.as_deref().unwrap_or_default(),
                c.port,
            ),
            _ => return None,
        };
        Some(netcatty_domain::models::settings::SessionNetworkTarget {
            hostname: hostname.clone(),
            username: username.to_owned(),
            port: Some(port),
        })
    }

    pub fn ssh_config(&self) -> Option<&SshConnectConfig> {
        match self {
            Self::Ssh(config) => Some(config),
            Self::Mosh(config) => config.ssh.as_deref(),
            Self::EternalTerminal(config) => config.ssh.as_deref(),
            _ => None,
        }
    }

    /// Only the SSH launch payload forwards a Vault label to the official log manager.
    pub(super) fn automatic_log_label<'a>(&'a self, label: &'a str) -> &'a str {
        match self {
            Self::Plugin(_) => label,
            Self::Local(_) => "Local",
            Self::Ssh(config) => config.vault_label.as_deref().filter(|value| !value.is_empty())
                .unwrap_or(if label.is_empty() { &config.hostname } else { label }),
            Self::Telnet(config) => &config.hostname,
            Self::Serial(config) => &config.port_name,
            Self::Mosh(config) => &config.hostname,
            Self::EternalTerminal(config) => &config.hostname,
        }
    }

    /// Host and user of a launch target, when the protocol has them. Local
    /// sessions have neither, exactly like the Electron session record.
    pub fn host_and_user(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Plugin(launch) => (Some(launch.hostname.as_str()), None),
            Self::Local(_) => (None, None),
            Self::Ssh(config) => (Some(config.hostname.as_str()), Some(config.username.as_str())),
            Self::Telnet(config) => (Some(config.hostname.as_str()), config.username.as_deref()),
            Self::Serial(config) => (Some(config.port_name.as_str()), None),
            Self::Mosh(config) => (Some(config.hostname.as_str()), Some(config.username.as_str())),
            Self::EternalTerminal(config) => (
                Some(config.hostname.as_str()),
                Some(config.username.as_str()),
            ),
        }
    }

    pub fn protocol_badge(&self) -> &str {
        match self {
            Self::Plugin(launch) => &launch.protocol,
            Self::Local(_) => "local",
            Self::Ssh(_) => "ssh",
            Self::Telnet(_) => "telnet",
            Self::Serial(_) => "serial",
            Self::Mosh(_) => "mosh",
            Self::EternalTerminal(_) => "et",
        }
    }

    pub(super) fn connection_address(&self, fallback: &str) -> String {
        use netcatty_domain::host_tree::format_host_port;
        let (hostname, port) = match self {
            Self::Ssh(config) => (&config.hostname, config.port),
            Self::Mosh(config) => (&config.hostname, config.port),
            Self::EternalTerminal(config) => (&config.hostname, config.et_port),
            Self::Telnet(config) => (&config.hostname, config.port),
            Self::Serial(config) => return config.port_name.clone(),
            Self::Plugin(_) | Self::Local(_) => return fallback.to_owned(),
        };
        format_host_port(hostname, Some(port))
    }

    pub fn with_session_id(&self, session_id: String) -> Self {
        match self.clone() {
            Self::Plugin(launch) => Self::Plugin(launch),
            Self::Local(mut cfg) => {
                cfg.session_id = session_id;
                Self::Local(cfg)
            }
            Self::Ssh(mut cfg) => {
                cfg.session_id = session_id;
                Self::Ssh(cfg)
            }
            Self::Telnet(mut cfg) => {
                cfg.session_id = session_id;
                Self::Telnet(cfg)
            }
            Self::Serial(mut cfg) => {
                cfg.session_id = session_id;
                Self::Serial(cfg)
            }
            Self::Mosh(mut cfg) => {
                if let Some(ssh)=cfg.ssh.as_mut(){ssh.session_id=session_id.clone();}
                cfg.session_id = session_id;
                Self::Mosh(cfg)
            }
            Self::EternalTerminal(mut cfg) => {
                if let Some(ssh)=cfg.ssh.as_mut(){ssh.session_id=session_id.clone();}
                cfg.session_id = session_id;
                Self::EternalTerminal(cfg)
            }
        }
    }
}

/// Convert a UI `HostEntry` into a `TerminalLaunchSpec` for any terminal protocol.
/// Returns `None` for graphical Remote Desktop hosts (`Rdp`/`Vnc`).
pub fn launch_spec_from_host(
    host: &HostEntry,
    password: Option<String>,
) -> Option<TerminalLaunchSpec> {
    let session_id = uuid::Uuid::new_v4().to_string();
    match host.protocol {
        HostProtocol::Local => Some(TerminalLaunchSpec::Local(LocalPtyConfig {
            session_id,
            program: host.local_shell_name.clone(),
            ..LocalPtyConfig::default()
        })),
        HostProtocol::Ssh => Some(TerminalLaunchSpec::Ssh(SshConnectConfig {
            session_id,
            hostname: host.hostname.clone(),
            port: if host.port == 0 { 22 } else { host.port },
            username: if host.username.is_empty() {
                "root".to_string()
            } else {
                host.username.clone()
            },
            password,
            ..SshConnectConfig::default()
        })),
        HostProtocol::Telnet => Some(TerminalLaunchSpec::Telnet(TelnetConfig {
            session_id,
            hostname: host.hostname.clone(),
            port: if host.port == 0 { 23 } else { host.port },
            username: (!host.username.is_empty()).then(|| host.username.clone()),
            password,
            ..TelnetConfig::default()
        })),
        HostProtocol::Serial => Some(TerminalLaunchSpec::Serial(SerialConfig {
            session_id,
            port_name: host.hostname.clone(),
            auto_login_username: (!host.username.is_empty()).then(|| host.username.clone()),
            auto_login_password: password,
            ..SerialConfig::default()
        })),
        HostProtocol::Mosh => Some(TerminalLaunchSpec::mosh_target(
            session_id, host.hostname.clone(), host.username.clone(),
            if host.port == 0 { 22 } else { host.port },
        )),
        HostProtocol::Et => Some(TerminalLaunchSpec::EternalTerminal(EtConfig {
            jump_et_port:None,
            ssh:None,
            session_id,
            hostname: host.hostname.clone(),
            et_port: if host.port == 0 { 2022 } else { host.port },
            ssh_port: Some(22),
            username: host.username.clone(),
            et_binary: None,
            extra_args: Vec::new(),
            cols: 80,
            rows: 24,
        })),
        HostProtocol::Plugin | HostProtocol::Rdp | HostProtocol::Vnc => None,
    }
}

/// Completed or active session transcript exported to Connection Logs.
#[derive(Debug, Clone)]
pub struct ConnectionLogRecord {
    pub session_id: String,
    pub label: String,
    pub id: String,
    pub hostname: String,
    pub username: String,
    pub protocol: netcatty_domain::models::HostProtocol,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub exit_code: Option<i32>,
    pub transcript: Arc<str>,
}

pub(super) struct SessionLogAttempt {
    pub(super) record: ConnectionLogRecord,
    pub(super) recording: Arc<AttemptSessionLog>,
    pub(super) publish: Arc<dyn Fn(ConnectionLogRecord) + Send + Sync>,
}

impl Drop for SessionLogAttempt {
    fn drop(&mut self) {
        self.record.ended_at_ms = Some(now_millis());
        self.record.transcript = self.recording.finish_history().into();
        (self.publish)(self.record.clone());
    }
}

pub type InputWritten = Box<dyn FnOnce() + Send>;
/// Observes bytes about to be written. `recorded` is true only for this terminal's own typing,
/// so script recordings capture the session they belong to and nothing fanned out from peers.
pub type TerminalInputObserver = Arc<dyn Fn(&str, &Bytes, bool, bool) -> Option<InputWritten> + Send + Sync>;

#[derive(Clone,Copy,PartialEq,Eq)]
pub enum SshAttemptOutcome { Ready, NetworkLoss, Failed }
pub struct SshAttemptEvent { pub id:String,pub adapter:std::sync::Weak<LiveTerminalAdapter>,pub outcome:SshAttemptOutcome }
/// Optional callbacks invoked on lifecycle / OSC 7 CWD / distro / connection-log / script events.
#[derive(Default, Clone)]
pub struct TerminalRuntimeCallbacks {
    pub on_ssh_attempt: Option<Arc<dyn Fn(SshAttemptEvent)+Send+Sync>>,
    pub on_clean_exit: Option<Arc<dyn Fn(String, std::sync::Weak<LiveTerminalAdapter>) + Send + Sync>>,
    pub(crate) on_file_download: Option<Arc<dyn Fn(String, std::sync::Weak<LiveTerminalAdapter>, Result<upload::download::Download, String>) + Send + Sync>>,
    pub(crate) on_file_upload: Option<Arc<dyn Fn(String, std::sync::Weak<LiveTerminalAdapter>, Result<upload::RemoteUpload, String>) + Send + Sync>>,
    pub on_history_command: Option<Arc<dyn Fn(&str,&str,Option<&str>,&str)+Send+Sync>>,
    pub on_bell: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub on_osc7337: Option<netcatty_terminal::engine::Osc7337Handler>,
    pub on_osc_notification: Option<
        Arc<dyn Fn(&str, OscNotification, OscNotificationMode, bool, &mut App) + Send + Sync>,
    >,
    pub on_cwd_changed: Option<Arc<dyn Fn(String, String) + Send + Sync>>,
    pub on_distro_detected: Option<Arc<dyn Fn(String, u64, String) + Send + Sync>>,
    pub on_status_changed: Option<Arc<dyn Fn(String, TermSessionStatus) + Send + Sync>>,
    pub on_connection_progress: Option<Arc<dyn Fn(String, ConnectionProgressEvent) + Send + Sync>>,
    pub on_connection_log: Option<Arc<dyn Fn(ConnectionLogRecord) + Send + Sync>>,
    pub on_activity: Option<Arc<dyn Fn(&str, u64, &mut App) + Send + Sync>>,
    pub on_output_bytes: Option<Arc<dyn Fn(String, &[u8]) + Send + Sync>>,
    pub on_input_bytes: Option<TerminalInputObserver>,
    pub on_passphrase_outcome:
        Option<Arc<dyn Fn(netcatty_transport::types::PassphraseOutcome) + Send + Sync>>,
    pub on_save_keyboard_interactive_password:
        Option<Arc<dyn Fn(String, String) + Send + Sync>>,
}

pub(super) enum AdapterCommand {
    BinaryMouse(Bytes),
    Visible(Box<visible_command::Write>),
    Write {
        paced_version: Option<u64>,
        bytes: Bytes,
        per_character: bool,
        rewrite: Option<(String, String)>,
        local_echo: Option<(String, bool)>,
        startup: bool,
        on_written: Option<InputWritten>,
        completed: Option<async_channel::Sender<bool>>,
    },
    Context { cwd: String, bytes: Bytes, revision: u64, result: async_channel::Sender<bool> },
    PowerShellDirectory {
        target: String,
        current: netcatty_terminal::compose_context::CurrentPrompt,
        result: async_channel::Sender<bool>,
    },
    Resize { cols: u16, rows: u16 },
}

#[derive(Clone, Copy)]
pub(super) enum TerminalWrite {
    Untracked,
    User { sensitive: bool, per_character: bool, recorded: bool },
    Automated { sensitive: bool },
    Editable { sensitive: bool },
    Startup,
}

#[derive(Clone, Copy)]
pub(super) enum InputWritePolicy {
    Whole,
    Legacy,
    SshCompatible,
}

pub(super) async fn write_terminal_input(
    transport: &dyn TerminalTransport,
    log: &AttemptSessionLog,
    bytes: Bytes,
    per_character: bool,
) -> bool {
    if per_character {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            for (start, character) in text.char_indices() {
                let chunk = bytes.slice(start..start + character.len_utf8());
                if transport.write_classified(log.encode_input(chunk)).await.is_err() {
                    return false;
                }
            }
            return true;
        }
    }
    transport.write_classified(log.encode_input(bytes)).await.is_ok()
}

pub(super) enum SerialEditor {
    Line(SerialLineEditor),
    Character(SerialCharacterEditor),
}

pub(super) struct SerialInput {
    pub(super) editor: Mutex<SerialEditor>,
    pub(super) local_echo: bool,
    pub(super) byte_oriented_backspace: bool,
    pub(super) ctrl_h_backspace: bool,
    pub(super) ui: async_channel::Sender<TerminalByteEvent>,
}

impl SerialInput {
    pub(super) fn from_spec(spec: &TerminalLaunchSpec, ui: &async_channel::Sender<TerminalByteEvent>) -> Option<Self> {
        let TerminalLaunchSpec::Serial(config) = spec else { return None };
        let editor = if config.line_mode == Some(true) {
            SerialEditor::Line(SerialLineEditor::default())
        } else {
            SerialEditor::Character(SerialCharacterEditor::default())
        };
        Some(Self {
            editor: Mutex::new(editor),
            local_echo: config.local_echo,
            byte_oriented_backspace: config.byte_oriented_backspace,
            ctrl_h_backspace: config.effective_backspace_ctrl_h
                || config.backspace_behavior.as_deref() == Some("ctrl-h"),
            ui: ui.clone(),
        })
    }

    pub(super) fn clear(&self) {
        match &mut *self.editor.lock() {
            SerialEditor::Line(editor) => editor.clear(),
            SerialEditor::Character(editor) => editor.clear(),
        }
    }
}

