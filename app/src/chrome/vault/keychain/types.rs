use super::*;

pub(crate) use netcatty_domain::credentials::trim_key_field;

pub(crate) const KEYCHAIN_SEARCH_PREFIX: &str = "vault.keychain.search.";
pub(super) const KEYCHAIN_FORM_PREFIX: &str = "vault.keychain.form.";

pub(crate) fn clear_keychain_form(owner: WindowId, cx: &mut App) {
    remove_vault_editor_prefix(owner, KEYCHAIN_FORM_PREFIX, cx);
}

/// Official OpenSSH FIDO2 / U2F security-key algorithm names (`domain/fidoSsh.ts:9-10`).
pub const SK_SSH_ED25519: &str = "sk-ssh-ed25519@openssh.com";
pub const SK_ECDSA_NISTP256: &str = "sk-ecdsa-sha2-nistp256@openssh.com";

/// Default authorized_keys installation script (`components/KeychainManager.tsx:174-183`).
pub const DEFAULT_EXPORT_SCRIPT: &str = r#"DIR="$HOME/$1"
FILE="$DIR/$2"
if [ ! -d "$DIR" ]; then
  mkdir -p "$DIR"
  chmod 700 "$DIR"
fi
if [ ! -f "$FILE" ]; then
  touch "$FILE"
  chmod 600 "$FILE"
fi
echo $3 >> "$FILE""#;

pub(super) fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub(super) fn decode_pem_body_bytes(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem
        .lines()
        .filter(|line| !line.contains("-----"))
        .collect();
    if body.trim().is_empty() {
        return None;
    }
    decode_base64_bytes(&body)
}

pub(super) fn read_ssh_string(bytes: &[u8], offset: usize) -> Option<(&[u8], usize)> {
    if offset + 4 > bytes.len() {
        return None;
    }
    let len = u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ]) as usize;
    let start = offset + 4;
    let end = start.checked_add(len)?;
    if end > bytes.len() {
        return None;
    }
    Some((&bytes[start..end], end))
}

pub(super) fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// Official `extractOpenSshPublicKeyType` (`domain/fidoSsh.ts:28-43`).
pub fn extract_openssh_public_key_type(public_key: &str) -> Option<&'static str> {
    let line = public_key
        .lines()
        .map(str::trim)
        .find(|entry| !entry.is_empty() && !entry.starts_with('#'))?;
    let token = line.split_whitespace().next()?;
    let rest = line.strip_prefix(token)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    match token {
        "sk-ssh-ed25519@openssh.com" | "sk-ssh-ed25519-cert-v01@openssh.com"
        | "sk-ssh-ed25519-cert-v00@openssh.com" => Some(SK_SSH_ED25519),
        "sk-ecdsa-sha2-nistp256@openssh.com" | "sk-ecdsa-sha2-nistp256-cert-v01@openssh.com"
        | "sk-ecdsa-sha2-nistp256-cert-v00@openssh.com" => Some(SK_ECDSA_NISTP256),
        "ssh-ed25519" | "ssh-ed25519-cert-v01@openssh.com" => Some("ssh-ed25519"),
        "ssh-rsa" | "ssh-rsa-cert-v01@openssh.com" => Some("ssh-rsa"),
        "ssh-dss" | "ssh-dss-cert-v01@openssh.com" => Some("ssh-dss"),
        "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp256-cert-v01@openssh.com" => {
            Some("ecdsa-sha2-nistp256")
        }
        "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp384-cert-v01@openssh.com" => {
            Some("ecdsa-sha2-nistp384")
        }
        "ecdsa-sha2-nistp521" | "ecdsa-sha2-nistp521-cert-v01@openssh.com" => {
            Some("ecdsa-sha2-nistp521")
        }
        _ => None,
    }
}

/// Official `detectFidoSshKeyType` (`domain/fidoSsh.ts:107-120`).
pub fn detect_fido_ssh_key_type(
    key_type: Option<&str>,
    private_key: Option<&str>,
    public_key: Option<&str>,
) -> Option<&'static str> {
    if let Some(kt) = key_type {
        if kt == "ED25519-SK" {
            return Some("ED25519-SK");
        }
        if kt == "ECDSA-SK" {
            return Some("ECDSA-SK");
        }
    }
    if let Some(pk) = public_key {
        match extract_openssh_public_key_type(pk) {
            Some(SK_SSH_ED25519) => return Some("ED25519-SK"),
            Some(SK_ECDSA_NISTP256) => return Some("ECDSA-SK"),
            _ => {}
        }
    }
    if let Some(priv_key) = private_key.filter(|s| !s.trim().is_empty()) {
        if let Some(decoded) = private_key
            .filter(|key| key.to_ascii_lowercase().contains("openssh private key"))
            .and_then(decode_pem_body_bytes)
        {
            if bytes_contains(&decoded, SK_ECDSA_NISTP256.as_bytes()) {
                return Some("ECDSA-SK");
            }
            if bytes_contains(&decoded, SK_SSH_ED25519.as_bytes()) {
                return Some("ED25519-SK");
            }
        }
        let lower = priv_key.to_ascii_lowercase();
        if lower.contains(SK_ECDSA_NISTP256) || lower.contains("ecdsa-sk") || lower.contains("sk-ecdsa") {
            return Some("ECDSA-SK");
        }
        if lower.contains(SK_SSH_ED25519) || lower.contains("ed25519-sk") || lower.contains("sk-ssh-ed25519") {
            return Some("ED25519-SK");
        }
    }
    None
}

pub use netcatty_domain::credentials::detect_ssh_key_type;

/// Official `resolveImportedKeyType` (`components/keychain/utils.ts:35-40`).
pub fn resolve_imported_key_type(private_key: &str, public_key: Option<&str>) -> &'static str {
    detect_fido_ssh_key_type(None, Some(private_key), public_key)
        .unwrap_or_else(|| detect_ssh_key_type(Some(private_key), public_key).key_type.as_str())
}

/// Strips `.pem`/`.key`/`.pub`/`.ppk` suffix for default imported key label (`ImportKeyPanel.tsx:42`).
pub fn strip_key_filename_extension(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    for ext in [".pem", ".key", ".pub", ".ppk"] {
        if lower.ends_with(ext) {
            return filename[..filename.len() - ext.len()].to_string();
        }
    }
    filename.to_string()
}

/// Official `getExportablePublicKey` (`domain/keychainExport.ts:1-5`).
pub fn get_exportable_public_key(public_key: Option<&str>) -> Option<&str> {
    let trimmed = public_key?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Official `hasExportablePublicKey` (`domain/keychainExport.ts:7-9`).
pub fn has_exportable_public_key(public_key: Option<&str>) -> bool {
    get_exportable_public_key(public_key).is_some()
}

/// Official `isKeychainExportDisabled` (`domain/keychainExport.ts:11-25`).
pub fn is_keychain_export_disabled(
    export_host: Option<&str>,
    export_location: &str,
    export_filename: &str,
    public_key: Option<&str>,
    is_exporting: bool,
) -> bool {
    export_host.is_none_or(|h| h.trim().is_empty())
        || export_location.trim().is_empty()
        || export_filename.trim().is_empty()
        || !has_exportable_public_key(public_key)
        || is_exporting
}

/// Official `shouldShowIdentitySection` (`components/keychain/utils.ts:87-97`).
pub fn should_show_identity_section(
    identity_count: usize,
    filtered_identity_count: usize,
    filtered_key_count: usize,
    search: &str,
) -> bool {
    if identity_count == 0 {
        return false;
    }
    if trim_key_field(search).is_empty() {
        return true;
    }
    filtered_identity_count > 0 || filtered_key_count == 0
}

/// Official `shouldShowKeySection` (`components/keychain/utils.ts:103-111`).
pub fn should_show_key_section(identity_count: usize, filtered_key_count: usize) -> bool {
    filtered_key_count > 0 || identity_count == 0
}

/// Official `shouldShowSearchNoResults` (`components/keychain/utils.ts:113-117`).
pub fn should_show_search_no_results(
    search: &str,
    filtered_item_count: usize,
    total_item_count: usize,
) -> bool {
    !trim_key_field(search).is_empty() && total_item_count > 0 && filtered_item_count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainTab {
    SshKeys,
    Certificates,
    Identities,
}

#[allow(dead_code)]
impl KeychainTab {
    pub const ALL: &[Self] = &[Self::SshKeys, Self::Certificates, Self::Identities];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SshKeys => "SSH Keys",
            Self::Certificates => "Certificates",
            Self::Identities => "Identities",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainAside {
    Generate,
    Import,
    ImportCertificate,
    ViewPublic(usize),
    Edit(usize),
    ExportToHost(usize),
    Identity(Option<usize>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityCredentialKind {
    Key,
    Certificate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingKeychainDelete {
    Key { id: String, label: String },
    Identity { id: String, label: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainContextTarget {
    Key(usize),
    Identity(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeychainContextMenu {
    pub target: KeychainContextTarget,
    pub position: (f32, f32),
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct SshKeyEntry {
    pub category: netcatty_domain::models::KeyCategory,
    pub id: String,
    pub label: String,
    pub key_type: String,
    pub fingerprint: String,
    pub public_key: String,
    pub has_passphrase: bool,
    pub is_fido2: bool,
    pub resident: bool,
    pub used_by_hosts: usize,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct IdentityEntry {
    pub id: String,
    pub label: String,
    pub username: String,
    pub auth_kind: String,
    pub linked_key: Option<String>,
    pub used_by_hosts: usize,
}

/// Shared only by the active edit and its temporary export panel. Do not
/// expose the remembered value when debugging a cloned UI state.
#[derive(Clone)]
pub(crate) struct EditPassphrase(std::sync::Arc<zeroize::Zeroizing<String>>);

impl EditPassphrase {
    pub(crate) fn new(value: String) -> Self {
        Self(std::sync::Arc::new(zeroize::Zeroizing::new(value)))
    }

    pub(crate) fn value(&self) -> &str { self.0.as_str() }
}

impl std::fmt::Debug for EditPassphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EditPassphrase([redacted])")
    }
}

#[derive(Debug, Clone)]
pub struct KeychainState {
    pub active_tab: KeychainTab,
    pub list_mode: bool,
    pub search_query: String,
    pub aside: Option<KeychainAside>,
    pub generate_algo: &'static str,
    pub generate_key_size: Option<u32>,
    pub generate_fido2_resident: bool,
    pub generate_fido2_verify_required: bool,
    pub generate_save_passphrase: bool,
    pub generate_save_passphrase_focus: Option<FocusHandle>,
    pub fido_option_focus: Option<[FocusHandle; 2]>,
    pub is_generating: bool,
    pub(crate) software_request: Option<uuid::Uuid>,
    pub keys: Vec<SshKeyEntry>,
    pub identities: Vec<IdentityEntry>,
    pub status_banner: Option<String>,
    pub aside_menu_open: bool,
    pub new_key_menu_open: bool,
    pub search_rev: u64,
    pub form_rev: u64,
    pub(crate) import_sequence: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Editors stay in the window registry while the export subpage is open.
    pub(crate) edit_passphrase: Option<EditPassphrase>,
    pub(crate) identity_origin: Option<(String, EditPassphrase)>,
    pub(crate) draft_conflict: bool,
    pub(crate) edit_origin: Option<(String, u64)>,
    pub(crate) export_history: Vec<super::navigation::ExportParent>,
    pub(crate) restored_revision: Option<u64>,
    pub draft_identity_auth_kind: String,
    pub draft_identity_linked_key: Option<String>,
    pub draft_identity_linked_key_id: Option<String>,
    pub draft_identity_cred_popover_open: bool,
    pub draft_identity_cred_picker_kind: Option<IdentityCredentialKind>,
    pub draft_import_label: String,
    pub draft_import_private_key: String,
    pub draft_import_public_key: String,
    pub draft_import_certificate: String,
    pub import_advanced: bool,
    pub draft_import_save_passphrase: bool,
    pub draft_edit_save_passphrase: bool,
    pub key_private_pems: BTreeMap<String, String>,
    pub key_certificates: BTreeMap<String, String>,
    pub key_save_passphrase: BTreeMap<String, bool>,
    pub key_file_paths: BTreeMap<String, String>,
    pub key_ranks: BTreeMap<String, usize>,
    pub identity_ranks: BTreeMap<String, usize>,
    pub copy_revision: u64,
    pub key_sizes: BTreeMap<String, u32>,
    pub identity_domains: BTreeMap<String, String>,
    pub identity_passwords: BTreeMap<String, String>,
    pub identity_linked_key_ids: BTreeMap<String, String>,
    pub export_host: Option<String>,
    pub export_location: String,
    pub export_filename: String,
    pub export_advanced_open: bool,
    pub export_script: String,
    pub(crate) export_picker: Option<TargetPicker>,
    pub(crate) export_picker_revision: u64,
    pub is_exporting: bool,
    pub copied_key_id: Option<String>,
    pub pending_delete: Option<PendingKeychainDelete>,
    pub context_menu: Option<KeychainContextMenu>,
    pub body_scroll: ListState,
    pub body_list_layout: std::cell::Cell<(usize, u16, bool, u64)>,
}

impl Default for KeychainState {
    fn default() -> Self {
        Self {
            active_tab: KeychainTab::SshKeys,
            list_mode: false,
            search_query: String::new(),
            aside: None,
            generate_algo: "ED25519",
            generate_key_size: None,
            generate_fido2_resident: false,
            generate_fido2_verify_required: false,
            generate_save_passphrase: false,
            generate_save_passphrase_focus: None,
            fido_option_focus: None,
            is_generating: false,
            software_request: None,
            keys: Vec::new(),
            identities: Vec::new(),
            status_banner: None,
            aside_menu_open: false,
            new_key_menu_open: false,
            search_rev: 0,
            form_rev: 0,
            import_sequence: Default::default(),
            edit_passphrase: None,
            identity_origin: None,
            draft_conflict: false,
            edit_origin: None,
            export_history: Vec::new(),
            restored_revision: None,
            draft_identity_auth_kind: "Password".into(),
            draft_identity_linked_key: None,
            draft_identity_linked_key_id: None,
            draft_identity_cred_popover_open: false,
            draft_identity_cred_picker_kind: None,
            draft_import_label: String::new(),
            draft_import_private_key: String::new(),
            draft_import_public_key: String::new(),
            draft_import_certificate: String::new(),
            import_advanced: false,
            draft_import_save_passphrase: false,
            draft_edit_save_passphrase: false,
            key_private_pems: BTreeMap::new(),
            key_certificates: BTreeMap::new(),
            key_save_passphrase: BTreeMap::new(),
            key_file_paths: BTreeMap::new(),
            key_ranks: BTreeMap::new(),
            identity_ranks: BTreeMap::new(),
            copy_revision: 0,
            key_sizes: BTreeMap::new(),
            identity_domains: BTreeMap::new(),
            identity_passwords: BTreeMap::new(),
            identity_linked_key_ids: BTreeMap::new(),
            export_host: None,
            export_location: ".ssh".into(),
            export_filename: "authorized_keys".into(),
            export_advanced_open: false,
            export_script: DEFAULT_EXPORT_SCRIPT.into(),
            export_picker: None,
            export_picker_revision: 0,
            is_exporting: false,
            copied_key_id: None,
            pending_delete: None,
            context_menu: None,
            body_scroll: ListState::new(0, ListAlignment::Top, px(384.0)),
            body_list_layout: std::cell::Cell::new((0, 0, false, 0)),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum KeychainAction {
    Reorder { identities: bool, source: String, target: String, after: bool },
    SelectTab(KeychainTab),
    ToggleListMode,
    CycleSearchFilter,
    SetSearchQuery(String),
    ClearSearch,
    ToggleAsideMenu,
    ToggleNewKeyMenu,
    ClosePopovers,
    OpenContextMenu(KeychainContextMenu),
    OpenAside(KeychainAside),
    BackFromExport,
    CloseAside,
    SelectGenerateAlgo(&'static str),
    SelectGenerateKeySize(u32),
    ToggleFido2Resident,
    ToggleFido2VerifyRequired,
    ToggleGenerateSavePassphrase,
    ToggleImportAdvanced,
    ToggleImportSavePassphrase,
    PopulateImportFromFile {
        rev: u64,
        label: String,
        private_key: String,
    },
    ToggleEditSavePassphrase,
    CopyPublicKey(String),
    CopyPublicKeyInline(String),
    ConfirmGenerateKey,
    ConfirmGenerateKeyWith {
        label: String,
        passphrase: String,
        comment: String,
    },
    ConfirmImportKeyWith {
        label: String,
        pem: String,
        file_path: String,
        passphrase: String,
    },
    ConfirmImportKeyFull {
        label: String,
        private_key: String,
        public_key: String,
        certificate: String,
        file_path: String,
        passphrase: String,
        save_passphrase: bool,
    },
    ConfirmImportCertificate {
        label: String,
        ca_name: String,
        principal: String,
        cert_pem: String,
    },
    ConfirmEditKey {
        idx: usize,
        label: String,
        comment: String,
        passphrase: String,
    },
    ConfirmEditKeyFull {
        idx: usize,
        label: String,
        private_key: String,
        public_key: String,
        certificate: String,
        passphrase: String,
        save_passphrase: bool,
    },
    OpenExportPicker,
    ExportPicker(HostPickerAction),
    SetExportLocation(String),
    SetExportFilename(String),
    ToggleExportAdvanced,
    SetExportScript(String),
    ConfirmExport { key_id: String, host_id: String },
    SetDraftIdentityAuthKind(String),
    SetDraftIdentityLinkedKey(Option<String>),
    ToggleIdentityCredPopover,
    SelectIdentityCredPickerKind(Option<IdentityCredentialKind>),
    SetDraftIdentityLinkedCredential {
        key_id: Option<String>,
        auth_kind: String,
    },
    ConfirmSaveIdentity,
    ConfirmSaveIdentityWith {
        edit_idx: Option<usize>,
        label: String,
        username: String,
        auth_kind: String,
        password: String,
        linked_key: Option<String>,
    },
    ConfirmSaveIdentityFull {
        edit_idx: Option<usize>,
        label: String,
        username: String,
        domain: String,
        password: String,
        auth_kind: String,
        linked_key_id: Option<String>,
    },
    RequestDeleteKey(String),
    RequestDeleteIdentity(String),
    CancelDelete,
    ConfirmPendingDelete,
    DeleteKey(String),
    DeleteIdentity(String),
}

