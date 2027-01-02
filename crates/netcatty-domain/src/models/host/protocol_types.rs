use super::*;

/// Built-in connection protocols supported by Netcatty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuiltInHostProtocol {
    Ssh,
    Telnet,
    Mosh,
    Et,
    Local,
    Serial,
    Vnc,
    Rdp,
}

impl BuiltInHostProtocol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Telnet => "telnet",
            Self::Mosh => "mosh",
            Self::Et => "et",
            Self::Local => "local",
            Self::Serial => "serial",
            Self::Vnc => "vnc",
            Self::Rdp => "rdp",
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Ssh | Self::Mosh => 22,
            Self::Et => 2022,
            Self::Telnet => 23,
            Self::Rdp => 3389,
            Self::Vnc => 5900,
            Self::Serial | Self::Local => 0,
        }
    }

    pub const fn is_remote_desktop(self) -> bool {
        matches!(self, Self::Rdp | Self::Vnc)
    }
}

/// Host protocol supporting built-in protocols and namespaced `plugin:<id>` protocols.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HostProtocol {
    BuiltIn(BuiltInHostProtocol),
    Plugin(String),
}

impl Default for HostProtocol {
    fn default() -> Self {
        Self::BuiltIn(BuiltInHostProtocol::Ssh)
    }
}

impl HostProtocol {
    pub fn as_str(&self) -> &str {
        match self {
            Self::BuiltIn(p) => p.as_str(),
            Self::Plugin(s) => s.as_str(),
        }
    }

    pub fn is_plugin(&self) -> bool {
        matches!(self, Self::Plugin(s) if s.starts_with("plugin:"))
    }

    pub fn built_in(&self) -> Option<BuiltInHostProtocol> {
        match self {
            Self::BuiltIn(p) => Some(*p),
            Self::Plugin(_) => None,
        }
    }
}

/// 3-state field inheritance model preventing Host Details edits from clobbering
/// group inheritance or conflating explicit direct connections with inherited defaults (#15 #10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldOverride<T> {
    /// Inherit from parent group chain / global default.
    Inherit,
    /// Explicitly bypass inherited group/global setting (e.g. direct connection without proxy).
    Direct,
    /// Explicit host-level value overriding group and global defaults.
    Override(T),
}

impl<T> FieldOverride<T> {
    pub fn is_inherit(&self) -> bool {
        matches!(self, Self::Inherit)
    }

    pub fn is_direct(&self) -> bool {
        matches!(self, Self::Direct)
    }

    pub fn as_override(&self) -> Option<&T> {
        match self {
            Self::Override(v) => Some(v),
            _ => None,
        }
    }
}

/// Curated 20 host icon glyphs matching official `HostIconId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostIconId {
    Server,
    Terminal,
    Database,
    Cloud,
    Router,
    Shield,
    Code,
    Box,
    Globe,
    Cpu,
    HardDrive,
    Network,
    Wifi,
    Lock,
    Key,
    Monitor,
    Container,
    Activity,
    Zap,
    ServerCog,
}

impl HostIconId {
    pub const ALL: &'static [Self] = &[
        Self::Server,
        Self::Terminal,
        Self::Database,
        Self::Cloud,
        Self::Router,
        Self::Shield,
        Self::Code,
        Self::Box,
        Self::Globe,
        Self::Cpu,
        Self::HardDrive,
        Self::Network,
        Self::Wifi,
        Self::Lock,
        Self::Key,
        Self::Monitor,
        Self::Container,
        Self::Activity,
        Self::Zap,
        Self::ServerCog,
    ];
}

/// Curated 16 host icon palette color IDs matching official `HostIconColorId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostIconColorId {
    Blue,
    Green,
    Red,
    Amber,
    Purple,
    Cyan,
    Orange,
    Slate,
    Violet,
    Pink,
    Rose,
    Lime,
    Teal,
    Sky,
    Indigo,
    Zinc,
}

impl HostIconColorId {
    pub const ALL: &'static [Self] = &[
        Self::Blue,
        Self::Green,
        Self::Red,
        Self::Amber,
        Self::Purple,
        Self::Cyan,
        Self::Orange,
        Self::Slate,
        Self::Violet,
        Self::Pink,
        Self::Rose,
        Self::Lime,
        Self::Teal,
        Self::Sky,
        Self::Indigo,
        Self::Zinc,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostIconMode {
    Auto,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostIconColorMode {
    Auto,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyType {
    Http,
    Socks5,
    OpenVpn,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    #[serde(rename = "type")]
    pub kind: ProxyType,
    pub host: String,
    pub port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProfile {
    pub id: EntityId,
    pub label: String,
    pub config: ProxyConfig,
    pub created_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostChainConfig {
    #[serde(default)]
    pub host_ids: Vec<EntityId>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MultiLineRunMode {
    LineDelay,
    Paste,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostAlgorithmOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kex: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cipher: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hmac: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_host_key: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compress: Option<Vec<String>>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostAuthMethod {
    Auto,
    Password,
    Key,
    Certificate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostTotpConfig {
    pub uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_submit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_pattern: Option<String>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialParity {
    None,
    Even,
    Odd,
    Mark,
    Space,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SerialFlowControl {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "xon/xoff")]
    XonXoff,
    #[serde(rename = "rts/cts")]
    RtsCts,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialConfig {
    pub path: String,
    pub baud_rate: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_bits: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_bits: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parity: Option<SerialParity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_control: Option<SerialFlowControl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_echo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backspace_behavior: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_oriented_backspace: Option<bool>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RdpResolutionMode {
    Dynamic,
    Fit,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RdpMultiMonitorMode {
    Single,
    Dual,
    AllLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RdpSecurityMode {
    Auto,
    Nla,
    Tls,
    Rdp,
}

/// Non-sensitive RDP session configuration.
/// Redline: NEVER store plaintext passwords or device-local shared folder paths here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RdpConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_connect: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_host_credentials: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_via_host_ssh: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_target_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution_mode: Option<RdpResolutionMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi_monitor_mode: Option<RdpMultiMonitorMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_depth: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard_sync: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard_files_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security_mode: Option<RdpSecurityMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_cert_errors: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub windows_tls: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_balance_info: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alternate_shell: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_working_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_cmdline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_expand_cmdline: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_application_expand_working_dir: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_remote_app_caps_check: Option<bool>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

impl RdpConfig {
    pub fn windows_tls_enabled(&self) -> bool {
        cfg!(windows) && self.windows_tls == Some(true)
            && matches!(self.security_mode.unwrap_or(RdpSecurityMode::Auto), RdpSecurityMode::Auto | RdpSecurityMode::Nla)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VncScalingMode {
    Fit,
    Actual,
    Stretch,
    Dynamic,
}

/// Non-sensitive VNC session configuration.
/// Redline: NEVER store plaintext passwords here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VncConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_connect: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_host_credentials: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_via_host_ssh: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_target_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scaling_mode: Option<VncScalingMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compression_level: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_session: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard_sync: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_remote_cursor: Option<bool>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginConnectionConfig {
    pub provider_id: String,
    pub configuration: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_provider_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpBookmark {
    pub id: EntityId,
    pub path: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SftpFilenameEncoding {
    #[default]
    Auto,
    Utf8,
    Gb18030,
    Named(&'static encoding_rs::Encoding),
}

impl SftpFilenameEncoding {
    /// Normalize an encoding label (WHATWG / `encoding_rs` label or common Windows codepage alias)
    /// into a safe, ASCII-compatible SFTP filename encoding.
    pub fn from_label(label: &str) -> Option<Self> {
        let trimmed = label.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            return None;
        }
        if trimmed.eq_ignore_ascii_case("auto") {
            return Some(Self::Auto);
        }
        let lower = trimmed.to_ascii_lowercase();
        let aliased = match lower.as_str() {
            "cp932" => Some(encoding_rs::SHIFT_JIS),
            "cp936" => Some(encoding_rs::GBK),
            "cp949" => Some(encoding_rs::EUC_KR),
            "cp950" => Some(encoding_rs::BIG5),
            "cp54936" => Some(encoding_rs::GB18030),
            _ => None,
        };
        let resolved = aliased
            .or_else(|| encoding_rs::Encoding::for_label_no_replacement(lower.as_bytes()))
            .or_else(|| {
                let hyphenated = lower.replace('_', "-");
                encoding_rs::Encoding::for_label_no_replacement(hyphenated.as_bytes())
            })?;
        Self::from_encoding(resolved)
    }

    /// Normalize a static `encoding_rs::Encoding` into a canonical `SftpFilenameEncoding`,
    /// rejecting non-ASCII-compatible, stateful, or non-encodable charsets (e.g. UTF-16, ISO-2022-JP,
    /// replacement, x-user-defined) that cannot safely round-trip POSIX SFTP paths.
    pub fn from_encoding(encoding: &'static encoding_rs::Encoding) -> Option<Self> {
        if encoding == encoding_rs::UTF_8 {
            return Some(Self::Utf8);
        }
        if encoding == encoding_rs::GB18030 {
            return Some(Self::Gb18030);
        }
        if encoding == encoding_rs::ISO_8859_8_I {
            return Some(Self::Named(encoding_rs::ISO_8859_8));
        }
        if !encoding.is_ascii_compatible()
            || encoding == encoding_rs::REPLACEMENT
            || encoding == encoding_rs::X_USER_DEFINED
            || encoding.output_encoding() != encoding
        {
            return None;
        }
        Some(Self::Named(encoding))
    }

    /// Returns the underlying `encoding_rs::Encoding` for explicit charsets (`None` for `Auto`).
    pub const fn encoding(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Self::Auto => None,
            Self::Utf8 => Some(encoding_rs::UTF_8),
            Self::Gb18030 => Some(encoding_rs::GB18030),
            Self::Named(enc) => Some(enc),
        }
    }

    /// Canonical lowercase wire label compatible with Electron vault JSON and `iconv-lite`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Utf8 => "utf-8",
            Self::Gb18030 => "gb18030",
            Self::Named(enc) => canonical_wire_encoding_name(enc),
        }
    }

    /// Human-readable display label for SFTP UI menus and badges.
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Utf8 => "UTF-8",
            Self::Gb18030 => "GB18030",
            Self::Named(enc) => enc.name(),
        }
    }
}

fn canonical_wire_encoding_name(enc: &'static encoding_rs::Encoding) -> &'static str {
    if enc == encoding_rs::UTF_8 {
        "utf-8"
    } else if enc == encoding_rs::GB18030 {
        "gb18030"
    } else if enc == encoding_rs::GBK {
        "gbk"
    } else if enc == encoding_rs::BIG5 {
        "big5"
    } else if enc == encoding_rs::SHIFT_JIS {
        "shift_jis"
    } else if enc == encoding_rs::EUC_JP {
        "euc-jp"
    } else if enc == encoding_rs::EUC_KR {
        "euc-kr"
    } else if enc == encoding_rs::WINDOWS_1250 {
        "windows-1250"
    } else if enc == encoding_rs::WINDOWS_1251 {
        "windows-1251"
    } else if enc == encoding_rs::WINDOWS_1252 {
        "windows-1252"
    } else if enc == encoding_rs::WINDOWS_1253 {
        "windows-1253"
    } else if enc == encoding_rs::WINDOWS_1254 {
        "windows-1254"
    } else if enc == encoding_rs::WINDOWS_1255 {
        "windows-1255"
    } else if enc == encoding_rs::WINDOWS_1256 {
        "windows-1256"
    } else if enc == encoding_rs::WINDOWS_1257 {
        "windows-1257"
    } else if enc == encoding_rs::WINDOWS_1258 {
        "windows-1258"
    } else if enc == encoding_rs::WINDOWS_874 {
        "windows-874"
    } else if enc == encoding_rs::ISO_8859_2 {
        "iso-8859-2"
    } else if enc == encoding_rs::ISO_8859_3 {
        "iso-8859-3"
    } else if enc == encoding_rs::ISO_8859_4 {
        "iso-8859-4"
    } else if enc == encoding_rs::ISO_8859_5 {
        "iso-8859-5"
    } else if enc == encoding_rs::ISO_8859_6 {
        "iso-8859-6"
    } else if enc == encoding_rs::ISO_8859_7 {
        "iso-8859-7"
    } else if enc == encoding_rs::ISO_8859_8 || enc == encoding_rs::ISO_8859_8_I {
        "iso-8859-8"
    } else if enc == encoding_rs::ISO_8859_10 {
        "iso-8859-10"
    } else if enc == encoding_rs::ISO_8859_13 {
        "iso-8859-13"
    } else if enc == encoding_rs::ISO_8859_14 {
        "iso-8859-14"
    } else if enc == encoding_rs::ISO_8859_15 {
        "iso-8859-15"
    } else if enc == encoding_rs::ISO_8859_16 {
        "iso-8859-16"
    } else if enc == encoding_rs::IBM866 {
        "ibm866"
    } else if enc == encoding_rs::KOI8_R {
        "koi8-r"
    } else if enc == encoding_rs::KOI8_U {
        "koi8-u"
    } else if enc == encoding_rs::MACINTOSH {
        "macintosh"
    } else if enc == encoding_rs::X_MAC_CYRILLIC {
        "x-mac-cyrillic"
    } else {
        enc.name()
    }
}

impl Serialize for SftpFilenameEncoding {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SftpFilenameEncoding {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::from_label(&raw).ok_or_else(|| {
            serde::de::Error::custom(format!("unsupported SFTP filename encoding: {raw}"))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SftpFileProtocol {
    Auto,
    Sftp,
    Scp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostOutputTrigger {
    pub id: EntityId,
    pub pattern: String,
    pub script_id: EntityId,
}

pub(super) fn default_host_os() -> String {
    "linux".to_string()
}

#[cfg(test)]
#[path = "protocol_types_tests.rs"]
mod protocol_types_tests;

