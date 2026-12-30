use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserBookmarkScope {
    Host,
    AllHosts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserBookmarkIconMode {
    Auto,
    Custom,
}

/// Wire-compatible `BrowserBookmark` (`../netcatty/domain/browserBookmark.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserBookmark {
    pub id: EntityId,
    pub title: String,
    pub url: String,
    pub scope: BrowserBookmarkScope,
    pub host_id: Option<EntityId>,
    pub icon: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_mode: Option<BrowserBookmarkIconMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_data_url: Option<String>,
    pub color: String,
    pub order: i64,
    pub created_at: TimestampMs,
    pub updated_at: TimestampMs,
}

// ============================================================================
// Cloud Provider Identity Helpers (`domain/cloudProviderIds.ts`)
// ============================================================================

pub const BUILTIN_CLOUD_PROVIDERS: [&str; 5] = ["github", "google", "onedrive", "webdav", "s3"];
pub const PLUGIN_CLOUD_PROVIDER_REGISTRY_KEY: &str = "netcatty_plugin_cloud_providers_v1";

pub fn is_builtin_cloud_provider(provider: &str) -> bool {
    BUILTIN_CLOUD_PROVIDERS.contains(&provider)
}

/// True when `provider` is a valid namespaced plugin contribution ID (length 3..=256,
/// contains `.`, no `\0`/`/`/`\\`, not a built-in short ID).
pub fn is_plugin_cloud_provider_id(provider: &str) -> bool {
    if is_builtin_cloud_provider(provider) {
        return false;
    }
    if provider.len() < 3 || provider.len() > 256 {
        return false;
    }
    if provider.contains('\0') || provider.contains('/') || provider.contains('\\') {
        return false;
    }
    provider.contains('.')
}

pub fn assert_cloud_provider_id(provider: &str) -> Result<&str, DomainError> {
    if provider.is_empty() || provider.len() > 256 || provider.contains('\0') {
        return Err(DomainError::Validation(
            "Cloud provider ID is invalid".into(),
        ));
    }
    Ok(provider)
}

/// Local storage key for a built-in or plugin cloud provider connection record.
pub fn provider_connection_storage_key(provider: &str) -> String {
    if is_builtin_cloud_provider(provider) {
        format!("netcatty_provider_{provider}_v1")
    } else {
        format!("netcatty_provider_plugin_v1:{provider}")
    }
}

// ============================================================================
// Security & Sync State Machines (`domain/sync.ts`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SecurityState {
    #[default]
    NoKey,
    Locked,
    Unlocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SyncState {
    #[default]
    Idle,
    Syncing,
    Conflict,
    Blocked,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConflictResolution {
    UseRemote,
    UseLocal,
    AutoMerged,
}

// ============================================================================
// Provider Configuration & Connection Types (`domain/sync.ts`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebDavAuthType {
    #[default]
    Basic,
    Digest,
    Token,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavConfig {
    pub endpoint: String,
    #[serde(default)]
    pub auth_type: WebDavAuthType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_insecure: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force_path_style: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_insecure: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderConnectionStatus {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Syncing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthTokens {
    pub access_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<TimestampMs>,
    pub token_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

pub const ONEDRIVE_REAUTH_REQUIRED_MARKER: &str = "ONEDRIVE_REAUTH_REQUIRED";

pub fn is_onedrive_reauth_required_message(message: &str) -> bool {
    message.contains(ONEDRIVE_REAUTH_REQUIRED_MARKER)
}

pub fn clean_onedrive_error_message(message: &str) -> String {
    let token = format!("{ONEDRIVE_REAUTH_REQUIRED_MARKER}:");
    let Some(idx) = message.rfind(&token) else {
        return message.to_string();
    };
    message[idx + token.len()..].trim().to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderAccount {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSyncCredentialRefKind {
    Secret,
    Credential,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSyncCredentialRef {
    pub kind: PluginSyncCredentialRefKind,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

pub(super) const MAX_PLUGIN_SYNC_CREDENTIAL_ID_CHARS: usize = 512;
pub(super) const MAX_PLUGIN_SYNC_CREDENTIAL_KEY_CHARS: usize = 256;

/// Normalize a JSON value into a durable `PluginSyncCredentialRef` (rejects leases, arrays, oversized values).
pub fn normalize_durable_plugin_sync_credential_ref(
    value: &Value,
) -> Option<PluginSyncCredentialRef> {
    let obj = value.as_object()?;
    let kind = match obj.get("kind").and_then(Value::as_str)? {
        "secret" => PluginSyncCredentialRefKind::Secret,
        "credential" => PluginSyncCredentialRefKind::Credential,
        _ => return None,
    };
    let id = obj.get("id").and_then(Value::as_str)?;
    if id.is_empty() || id.chars().count() > MAX_PLUGIN_SYNC_CREDENTIAL_ID_CHARS {
        return None;
    }
    let key = match obj.get("key") {
        None => None,
        Some(Value::Null) => return None,
        Some(v) => {
            let s = v.as_str()?;
            if s.is_empty() || s.chars().count() > MAX_PLUGIN_SYNC_CREDENTIAL_KEY_CHARS {
                return None;
            }
            Some(s.to_string())
        }
    };
    Some(PluginSyncCredentialRef {
        kind,
        id: id.to_string(),
        key,
    })
}

fn deserialize_present_json_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConnection {
    pub provider: String,
    pub status: ProviderConnectionStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<ProviderAccount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<OAuthTokens>,
    /// Present (`Some(Value::Null)` included!) when the connection has a stored config property.
    #[serde(
        default,
        deserialize_with = "deserialize_present_json_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub config: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<PluginSyncCredentialRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync_version: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// True when a connection has usable credentials/config to retry (including falsy/null plugin configs).
pub fn has_provider_connection_data(connection: &ProviderConnection) -> bool {
    connection.tokens.is_some()
        || connection.config.is_some()
        || connection.credential.is_some()
}

pub fn is_provider_ready_for_sync(connection: &ProviderConnection) -> bool {
    matches!(
        connection.status,
        ProviderConnectionStatus::Connected | ProviderConnectionStatus::Syncing
    ) || (connection.status == ProviderConnectionStatus::Error
        && has_provider_connection_data(connection))
}

// ============================================================================
// Sync Constants & Storage Keys (`domain/sync.ts`)
// ============================================================================

/// Official Netcatty sync & crypto constants (`../netcatty/domain/sync.ts`).
pub struct SyncConstants;

impl SyncConstants {
    pub const AES_KEY_BYTES: usize = 32;
    pub const AES_KEY_LENGTH: usize = 256;
    pub const GCM_IV_LENGTH: usize = 12;
    pub const GCM_TAG_BITS: usize = 128;
    pub const SALT_LENGTH: usize = 32;
    pub const PBKDF2_ITERATIONS: u32 = 600_000;
    pub const PBKDF2_HASH: &'static str = "SHA-256";
    pub const ALGORITHM: &'static str = "AES-256-GCM";
    pub const KDF_PBKDF2: &'static str = "PBKDF2";
    pub const KDF_ARGON2ID: &'static str = "Argon2id";
    pub const SYNC_FILE_NAME: &'static str = "netcatty-vault.json";
    pub const GIST_DESCRIPTION: &'static str = "Netcatty Encrypted Vault (DO NOT EDIT MANUALLY)";
    pub const DEFAULT_AUTO_SYNC_INTERVAL_MINUTES: u32 = 5;
    pub const MIN_SYNC_INTERVAL_MINUTES: u32 = 1;
    pub const MAX_SYNC_INTERVAL_MINUTES: u32 = 60;
    pub const GITHUB_DEVICE_CODE_URL: &'static str = "https://github.com/login/device/code";
    pub const GITHUB_ACCESS_TOKEN_URL: &'static str = "https://github.com/login/oauth/access_token";
    pub const GITHUB_API_BASE: &'static str = "https://api.github.com";
    pub const GOOGLE_AUTH_URL: &'static str = "https://accounts.google.com/o/oauth2/v2/auth";
    pub const GOOGLE_TOKEN_URL: &'static str = "https://oauth2.googleapis.com/token";
    pub const GOOGLE_DRIVE_API: &'static str = "https://www.googleapis.com/drive/v3";
    pub const ONEDRIVE_AUTH_URL: &'static str =
        "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
    pub const ONEDRIVE_TOKEN_URL: &'static str =
        "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
    pub const ONEDRIVE_GRAPH_API: &'static str = "https://graph.microsoft.com/v1.0";
}

pub struct SyncStorageKeys;

impl SyncStorageKeys {
    pub const MASTER_KEY_CONFIG: &'static str = "netcatty_master_key_config_v1";
    pub const DEVICE_ID: &'static str = "netcatty_device_id_v1";
    pub const DEVICE_NAME: &'static str = "netcatty_device_name_v1";
    pub const SYNC_CONFIG: &'static str = "netcatty_sync_config_v2";
    pub const SYNC_PREFERENCES: &'static str = "netcatty_sync_preferences_v1";
    pub const PROVIDER_GITHUB: &'static str = "netcatty_provider_github_v1";
    pub const PROVIDER_GOOGLE: &'static str = "netcatty_provider_google_v1";
    pub const PROVIDER_ONEDRIVE: &'static str = "netcatty_provider_onedrive_v1";
    pub const PROVIDER_WEBDAV: &'static str = "netcatty_provider_webdav_v1";
    pub const PROVIDER_S3: &'static str = "netcatty_provider_s3_v1";
    pub const PROVIDER_SMB: &'static str = "netcatty_provider_smb_v1";
    pub const PLUGIN_CLOUD_PROVIDERS: &'static str = "netcatty_plugin_cloud_providers_v1";
    pub const AVAILABLE_PLUGIN_SYNC_PROVIDERS: &'static str =
        "netcatty_available_plugin_sync_providers_v1";
    pub const PLUGIN_SIDECARS_LAST_KNOWN: &'static str = "netcatty_plugin_sidecars_last_known_v1";
    pub const PLUGIN_SIDECARS_PENDING_REMOTE: &'static str =
        "netcatty_plugin_sidecars_pending_remote_v1";
    pub const LOCAL_SYNC_META: &'static str = "netcatty_local_sync_meta_v1";
    pub const SYNC_BASE_PAYLOAD: &'static str = "netcatty_sync_base_payload_v1";
    pub const CONVERGENT_REPLICA: &'static str = "netcatty_convergent_sync_replica_v2";
    pub const CONVERGENT_PROVIDER_BASELINE: &'static str =
        "netcatty_convergent_sync_provider_baseline_v2";
}

// ============================================================================
// Entity Keys & Reliability Metadata (`domain/sync.ts`)
// ============================================================================

/// Local-backup entity keys (14 collections, including device-local `knownHosts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncPayloadEntityKey {
    Hosts,
    Keys,
    Identities,
    ProxyProfiles,
    Snippets,
    CustomGroups,
    SnippetPackages,
    Notes,
    NoteGroups,
    PortForwardingRules,
    BrowserBookmarks,
    KnownHosts,
    GroupConfigs,
    MonitorPanels,
}

pub const SYNC_PAYLOAD_ENTITY_KEYS: [SyncPayloadEntityKey; 14] = [
    SyncPayloadEntityKey::Hosts,
    SyncPayloadEntityKey::Keys,
    SyncPayloadEntityKey::Identities,
    SyncPayloadEntityKey::ProxyProfiles,
    SyncPayloadEntityKey::Snippets,
    SyncPayloadEntityKey::CustomGroups,
    SyncPayloadEntityKey::SnippetPackages,
    SyncPayloadEntityKey::Notes,
    SyncPayloadEntityKey::NoteGroups,
    SyncPayloadEntityKey::PortForwardingRules,
    SyncPayloadEntityKey::BrowserBookmarks,
    SyncPayloadEntityKey::KnownHosts,
    SyncPayloadEntityKey::GroupConfigs,
    SyncPayloadEntityKey::MonitorPanels,
];

/// Cloud-sync entity keys (14 collections, excluding device-local `knownHosts`, including `aiSessions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudSyncPayloadEntityKey {
    Hosts,
    Keys,
    Identities,
    ProxyProfiles,
    Snippets,
    CustomGroups,
    SnippetPackages,
    Notes,
    NoteGroups,
    PortForwardingRules,
    BrowserBookmarks,
    GroupConfigs,
    MonitorPanels,
    AiSessions,
}

impl CloudSyncPayloadEntityKey {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Hosts => "hosts",
            Self::Keys => "keys",
            Self::Identities => "identities",
            Self::ProxyProfiles => "proxyProfiles",
            Self::Snippets => "snippets",
            Self::CustomGroups => "customGroups",
            Self::SnippetPackages => "snippetPackages",
            Self::Notes => "notes",
            Self::NoteGroups => "noteGroups",
            Self::PortForwardingRules => "portForwardingRules",
            Self::BrowserBookmarks => "browserBookmarks",
            Self::GroupConfigs => "groupConfigs",
            Self::MonitorPanels => "monitorPanels",
            Self::AiSessions => "aiSessions",
        }
    }
}

pub const CLOUD_SYNC_PAYLOAD_ENTITY_KEYS: [CloudSyncPayloadEntityKey; 14] = [
    CloudSyncPayloadEntityKey::Hosts,
    CloudSyncPayloadEntityKey::Keys,
    CloudSyncPayloadEntityKey::Identities,
    CloudSyncPayloadEntityKey::ProxyProfiles,
    CloudSyncPayloadEntityKey::Snippets,
    CloudSyncPayloadEntityKey::CustomGroups,
    CloudSyncPayloadEntityKey::SnippetPackages,
    CloudSyncPayloadEntityKey::Notes,
    CloudSyncPayloadEntityKey::NoteGroups,
    CloudSyncPayloadEntityKey::PortForwardingRules,
    CloudSyncPayloadEntityKey::BrowserBookmarks,
    CloudSyncPayloadEntityKey::GroupConfigs,
    CloudSyncPayloadEntityKey::MonitorPanels,
    CloudSyncPayloadEntityKey::AiSessions,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncChangeEntityKey {
    Hosts,
    Keys,
    Identities,
    ProxyProfiles,
    Snippets,
    CustomGroups,
    SnippetPackages,
    Notes,
    NoteGroups,
    PortForwardingRules,
    BrowserBookmarks,
    GroupConfigs,
    MonitorPanels,
    AiSessions,
    Settings,
}

impl From<CloudSyncPayloadEntityKey> for SyncChangeEntityKey {
    fn from(value: CloudSyncPayloadEntityKey) -> Self {
        match value {
            CloudSyncPayloadEntityKey::Hosts => Self::Hosts,
            CloudSyncPayloadEntityKey::Keys => Self::Keys,
            CloudSyncPayloadEntityKey::Identities => Self::Identities,
            CloudSyncPayloadEntityKey::ProxyProfiles => Self::ProxyProfiles,
            CloudSyncPayloadEntityKey::Snippets => Self::Snippets,
            CloudSyncPayloadEntityKey::CustomGroups => Self::CustomGroups,
            CloudSyncPayloadEntityKey::SnippetPackages => Self::SnippetPackages,
            CloudSyncPayloadEntityKey::Notes => Self::Notes,
            CloudSyncPayloadEntityKey::NoteGroups => Self::NoteGroups,
            CloudSyncPayloadEntityKey::PortForwardingRules => Self::PortForwardingRules,
            CloudSyncPayloadEntityKey::BrowserBookmarks => Self::BrowserBookmarks,
            CloudSyncPayloadEntityKey::GroupConfigs => Self::GroupConfigs,
            CloudSyncPayloadEntityKey::MonitorPanels => Self::MonitorPanels,
            CloudSyncPayloadEntityKey::AiSessions => Self::AiSessions,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SideCounts {
    pub local: usize,
    pub remote: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncEntityChangeCounts {
    pub added: SideCounts,
    pub modified: SideCounts,
    pub deleted: SideCounts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SyncConflictKind {
    BothAdded,
    BothModified,
    LocalDeletedRemoteModified,
    RemoteDeletedLocalModified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictDetail {
    pub entity_type: SyncChangeEntityKey,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: SyncConflictKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangeSummary {
    pub has_local_changes: bool,
    pub has_remote_changes: bool,
    pub has_conflicts: bool,
    #[serde(default)]
    pub by_entity: BTreeMap<SyncChangeEntityKey, SyncEntityChangeCounts>,
    #[serde(default)]
    pub conflicts: Vec<SyncConflictDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncDeletionRecord {
    pub entity_type: CloudSyncPayloadEntityKey,
    pub id: String,
    pub deleted_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReliabilityMeta {
    pub schema_version: u32,
    pub generated_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_synced_at: Option<TimestampMs>,
    pub local_changed: bool,
    #[serde(default)]
    pub deletions: Vec<SyncDeletionRecord>,
    #[serde(default)]
    pub change_summary: SyncChangeSummary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotEntry {
    pub id: String,
    pub timestamp: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub payload: SyncPayload,
}

/// Master key configuration stored on disk/keychain (`domain/sync.ts:MasterKeyConfig`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterKeyConfig {
    pub verification_hash: String,
    pub salt: String,
    pub kdf: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kdf_iterations: Option<u32>,
    pub created_at: TimestampMs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictInfo {
    pub provider: String,
    pub local_version: u64,
    pub local_updated_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_device_name: Option<String>,
    pub remote_version: u64,
    pub remote_updated_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_device_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_summary: Option<SyncChangeSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncHistoryAction {
    Upload,
    Download,
    Merge,
    ConflictResolved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncHistoryEntry {
    pub id: String,
    pub timestamp: TimestampMs,
    pub provider: String,
    pub action: SyncHistoryAction,
    pub success: bool,
    pub local_version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_version: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ============================================================================
// Encrypted Sync File Schema (`domain/sync.ts`)
// ============================================================================

