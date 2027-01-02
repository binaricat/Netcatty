use super::*;

pub(crate) const PROXIES_SEARCH_PREFIX: &str = "vault.proxies.search.";
pub(crate) const PROXIES_FORM_PREFIX: &str = "vault.proxies.form.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyKind {
    Http,
    Socks5,
    OpenVpn,
    ProxyCommand,
}

impl ProxyKind {
    #[allow(dead_code)]
    pub const ALL: &[Self] = &[Self::Http, Self::Socks5, Self::OpenVpn, Self::ProxyCommand];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP",
            Self::Socks5 => "SOCKS5",
            Self::OpenVpn => "OpenVPN",
            Self::ProxyCommand => "ProxyCommand",
        }
    }

    pub(super) const fn seg_id(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
            Self::OpenVpn => "openvpn",
            Self::ProxyCommand => "command",
        }
    }

    pub(super) fn from_seg_id(id: &str) -> Self {
        match id {
            "socks5" => Self::Socks5,
            "openvpn" => Self::OpenVpn,
            "command" => Self::ProxyCommand,
            _ => Self::Http,
        }
    }

    pub(super) fn default_port(self) -> &'static str {
        match self {
            Self::Http => "8080",
            Self::Socks5 => "1080",
            Self::OpenVpn => "",
            Self::ProxyCommand => "",
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::Http => IconName::Globe,
            Self::Socks5 => IconName::Route,
            Self::OpenVpn => IconName::Route,
            Self::ProxyCommand => IconName::SquareTerminal,
        }
    }

    pub(super) fn well_colors(self, tokens: &NetcattyTokens) -> (Hsla, Hsla) {
        let dark = tokens.resolved_mode == ResolvedThemeMode::Dark;
        let (light_bg, dark_bg) = match self {
            Self::Http => (0x0d9488, 0x2dd4bf),
            Self::Socks5 => (0x0284c7, 0x38bdf8),
            Self::OpenVpn => (0xc2410c, 0xfb923c),
            Self::ProxyCommand => (0x7c3aed, 0xa78bfa),
        };
        if dark {
            (rgb(dark_bg).into(), rgb(0x020617).into())
        } else {
            (rgb(light_bg).into(), white())
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProxyProfileItem {
    pub id: String,
    pub name: String,
    pub kind: ProxyKind,
    pub endpoint: String,
    pub has_auth: bool,
    pub is_global_default: bool,
}

impl ProxyProfileItem {
    pub(super) fn matches_query(&self, query: &str) -> bool {
        // The UI stores host and port together, but only the host is searchable.
        let address = match self.kind {
            ProxyKind::ProxyCommand | ProxyKind::OpenVpn => &*self.endpoint,
            _ => self.endpoint.rsplit_once(':').map_or(&*self.endpoint, |(host, _)| host),
        };
        query.is_empty()
            || self.name.to_lowercase().contains(query)
            || address.to_lowercase().contains(query)
            || self.kind.seg_id().contains(query)
    }
}

/// Official `isValidProxyPort` (`domain/proxyProfiles.ts`, `ProxyProfilesManager.test.tsx:92-98`).
#[allow(dead_code)]
pub fn is_valid_proxy_port(port: i64) -> bool {
    (1..=65535).contains(&port)
}

/// Official `isEncryptedCredentialPlaceholder` (`domain/credentials.ts`).
pub fn is_encrypted_credential_placeholder(value: Option<&str>) -> bool {
    netcatty_domain::credentials::is_encrypted_credential_placeholder(value)
}

/// Keychain identity snapshot available to Proxy Profiles (`ProxyProfilesManager.tsx:611-683`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyIdentityOption {
    pub id: String,
    pub label: String,
    pub username: String,
    pub password: Option<String>,
}

/// Official proxy profile save validation error (`ProxyProfilesManager.tsx:370-394`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyValidationError {
    Required,
    InvalidPort,
    InvalidVpnFile,
    MissingIdentity,
    IncompleteIdentity,
    UnreadableIdentity,
}

impl ProxyValidationError {
    pub(crate) fn localized(self, messages: crate::chrome::i18n::Messages) -> &'static str {
        messages.text(match self {
            Self::Required => "proxyProfiles.error.required",
            Self::InvalidVpnFile => "proxyProfiles.openvpn.file",
            Self::InvalidPort => "proxyProfiles.error.port",
            Self::MissingIdentity => "hostDetails.proxyPanel.missingIdentity",
            Self::IncompleteIdentity => "hostDetails.proxyPanel.incompleteIdentity",
            Self::UnreadableIdentity => "hostDetails.proxyPanel.unreadableIdentity",
        })
    }


}

/// Official `hasMissingProxyIdentity` (`domain/proxyProfiles.ts:114-119`).
pub fn has_missing_proxy_identity(
    identity_id: Option<&str>,
    identities: &[ProxyIdentityOption],
) -> bool {
    let Some(id) = identity_id.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    !identities.iter().any(|i| i.id == id)
}

/// Official `hasIncompleteProxyIdentity` (`domain/proxyProfiles.ts:121-126`).
pub fn has_incomplete_proxy_identity(
    identity_id: Option<&str>,
    identities: &[ProxyIdentityOption],
) -> bool {
    let Some(id) = identity_id.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    let Some(ident) = identities.iter().find(|i| i.id == id) else {
        return false;
    };
    if ident.username.trim().is_empty() {
        return true;
    }
    if is_encrypted_credential_placeholder(ident.password.as_deref()) {
        return false;
    }
    ident
        .password
        .as_deref()
        .is_none_or(|p| p.trim().is_empty())
}

/// Official `hasUnreadableProxyCredential` (`domain/proxyProfiles.ts:165-178`).
pub fn has_unreadable_proxy_credential(
    identity_id: Option<&str>,
    manual_username: Option<&str>,
    manual_password: Option<&str>,
    identities: &[ProxyIdentityOption],
) -> bool {
    if let Some(id) = identity_id.filter(|s| !s.trim().is_empty()) {
        let Some(ident) = identities.iter().find(|i| i.id == id) else {
            return false;
        };
        return !ident.username.trim().is_empty()
            && is_encrypted_credential_placeholder(ident.password.as_deref());
    }
    manual_username.is_some_and(|u| !u.trim().is_empty())
        && is_encrypted_credential_placeholder(manual_password)
}

/// Official `prepareProxyProfileForSave` validation (`ProxyProfilesManager.tsx:99-135`).
#[allow(clippy::too_many_arguments)]
pub fn validate_proxy_draft(
    name: &str,
    kind: ProxyKind,
    host: &str,
    port: &str,
    command: &str,
    identity_id: Option<&str>,
    manual_username: &str,
    manual_password: &str,
    identities: &[ProxyIdentityOption],
) -> Result<String, ProxyValidationError> {
    if name.trim().is_empty() {
        return Err(ProxyValidationError::Required);
    }
    if kind != ProxyKind::ProxyCommand {
        if has_missing_proxy_identity(identity_id, identities) {
            return Err(ProxyValidationError::MissingIdentity);
        }
        if has_incomplete_proxy_identity(identity_id, identities) {
            return Err(ProxyValidationError::IncompleteIdentity);
        }
        if has_unreadable_proxy_credential(identity_id, Some(manual_username), Some(manual_password), identities) {
            return Err(ProxyValidationError::UnreadableIdentity);
        }
    }
    match kind {
        ProxyKind::OpenVpn => {
            let path = std::path::Path::new(host.trim());
            if !path.is_absolute() || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ovpn")) {
                return Err(ProxyValidationError::InvalidVpnFile);
            }
            Ok(host.trim().to_owned())
        }
        ProxyKind::ProxyCommand => {
            let cmd = command.trim();
            if cmd.is_empty() {
                return Err(ProxyValidationError::Required);
            }
            Ok(cmd.to_string())
        }
        ProxyKind::Http | ProxyKind::Socks5 => {
            let h = host.trim();
            if h.is_empty() {
                return Err(ProxyValidationError::Required);
            }
            let p = port.trim();
            let number = if p.is_empty() {
                0.0
            } else {
                p.parse::<f64>().map_err(|_| ProxyValidationError::InvalidPort)?
            };
            if number == 0.0 {
                return Err(ProxyValidationError::Required);
            }
            let parsed = number as i64;
            if number != parsed as f64 || !is_valid_proxy_port(parsed) {
                return Err(ProxyValidationError::InvalidPort);
            }
            Ok(format!("{h}:{parsed}"))
        }
    }
}

/// Official `getProfileUsageCount` (`ProxyProfilesManager.tsx:152-158`).
pub fn get_proxy_profile_usage_count(
    profile_id: &str,
    usage_counts: &BTreeMap<String, usize>,
) -> usize {
    usage_counts.get(profile_id).copied().unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingProxyDelete {
    pub id: String,
    pub name: String,
    pub usage_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProxyContextMenu {
    pub profile_id: String,
    pub position: (f32, f32),
}

/// Official `ProxyProfileCard` subtitle (`ProxyProfilesManager.tsx:244`, `ProxyProfilesManager.test.tsx:100-120`):
/// MUST hide raw ProxyCommand contents/secrets in profile summaries!
pub fn format_proxy_card_summary(item: &ProxyProfileItem) -> String {
    match item.kind {
        ProxyKind::OpenVpn => "OpenVPN".to_string(),
        ProxyKind::ProxyCommand => "ProxyCommand".to_string(),
        ProxyKind::Http | ProxyKind::Socks5 => {
            format!("{} - {}", item.endpoint, item.kind.label())
        }
    }
}

pub(super) fn split_host_port(endpoint: &str, default_port: &str) -> (String, String) {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return ("127.0.0.1".into(), default_port.into());
    }
    if let Some((host, port)) = trimmed.rsplit_once(':') {
        if !host.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
            return (host.to_string(), port.to_string());
        }
    }
    (trimmed.to_string(), default_port.into())
}

#[derive(Debug, Clone)]
pub struct ProxiesState {
    pub profiles: Vec<ProxyProfileItem>,
    pub manual_order: bool,
    pub aside_open: bool,
    pub editing_id: Option<String>,
    pub draft_kind: ProxyKind,
    pub draft_global_default: bool,
    pub draft_identity_id: Option<String>,
    pub list_mode: bool,
    pub search_query: String,
    pub search_rev: u64,
    pub form_rev: u64,
    pub profile_usernames: BTreeMap<String, String>,
    pub profile_passwords: BTreeMap<String, String>,
    pub profile_identity_ids: BTreeMap<String, String>,
    pub available_identities: Vec<ProxyIdentityOption>,
    pub profile_usage_counts: BTreeMap<String, usize>,
    pub validation_error: Option<ProxyValidationError>,
    pub pending_delete: Option<PendingProxyDelete>,
    pub context_menu: Option<ProxyContextMenu>,
    pub list_scroll: UniformListScrollHandle,
}

impl Default for ProxiesState {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            manual_order: false,
            aside_open: false,
            editing_id: None,
            draft_kind: ProxyKind::Socks5,
            draft_global_default: false,
            draft_identity_id: None,
            list_mode: false,
            search_query: String::new(),
            search_rev: 0,
            form_rev: 0,
            profile_usernames: BTreeMap::new(),
            profile_passwords: BTreeMap::new(),
            profile_identity_ids: BTreeMap::new(),
            available_identities: Vec::new(),
            profile_usage_counts: BTreeMap::new(),
            validation_error: None,
            pending_delete: None,
            context_menu: None,
            list_scroll: UniformListScrollHandle::new(),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ProxiesAction {
    OpenCreate,
    OpenEdit(String),
    CloseAside,
    SelectDraftKind(ProxyKind),
    SetDraftGlobalDefault(bool),
    SelectDraftIdentity(Option<String>),
    SaveDraftWith {
        name: String,
        host: String,
        port: String,
        username: String,
        password: String,
        command: String,
        is_global_default: bool,
    },
    SetGlobalDefault(String),
    Duplicate { id: String, copy_name: String },
    Move { source: String, target: String, after: bool },
    OpenContextMenu(ProxyContextMenu),
    ClosePopovers,
    RequestDelete(String),
    CancelDelete,
    ConfirmPendingDelete,
    Delete(String),
    ToggleListMode,
    SetSearchQuery(String),
    ClearSearch,
}

impl ProxiesState {
    pub fn apply(&mut self, action: ProxiesAction) {
        match action {
            ProxiesAction::OpenCreate => {
                self.context_menu = None;
                self.aside_open = true;
                self.editing_id = None;
                self.draft_kind = ProxyKind::Http;
                self.draft_global_default = false;
                self.draft_identity_id = None;
                self.validation_error = None;
                self.form_rev = self.form_rev.wrapping_add(1);
            }
            ProxiesAction::OpenEdit(id) => {
                self.context_menu = None;
                if let Some(item) = self.profiles.iter().find(|p| p.id == id) {
                    self.draft_kind = item.kind;
                    self.draft_global_default = item.is_global_default;
                    self.draft_identity_id = self.profile_identity_ids.get(&id).cloned();
                    self.editing_id = Some(id);
                    self.aside_open = true;
                    self.validation_error = None;
                    self.form_rev = self.form_rev.wrapping_add(1);
                }
            }
            ProxiesAction::CloseAside => {
                self.aside_open = false;
                self.editing_id = None;
                self.validation_error = None;
            }
            ProxiesAction::SelectDraftKind(kind) => {
                self.draft_kind = kind;
                if kind == ProxyKind::ProxyCommand {
                    self.draft_identity_id = None;
                }
                self.validation_error = None;
            }
            ProxiesAction::SetDraftGlobalDefault(val) => self.draft_global_default = val,
            ProxiesAction::SelectDraftIdentity(id) => {
                self.draft_identity_id = id.filter(|s| !s.trim().is_empty());
                self.validation_error = None;
            }
            ProxiesAction::SaveDraftWith {
                name,
                host,
                port,
                username,
                password,
                command,
                is_global_default,
            } => {
                let kind = self.draft_kind;
                let effective_identity_id = if kind == ProxyKind::ProxyCommand {
                    None
                } else {
                    self.draft_identity_id.as_deref()
                };
                let endpoint = match validate_proxy_draft(
                    &name,
                    kind,
                    &host,
                    &port,
                    &command,
                    effective_identity_id,
                    &username,
                    &password,
                    &self.available_identities,
                ) {
                    Ok(ep) => ep,
                    Err(err) => {
                        self.validation_error = Some(err);
                        return;
                    }
                };
                self.validation_error = None;

                let user_trimmed = if effective_identity_id.is_some() || kind == ProxyKind::ProxyCommand {
                    String::new()
                } else {
                    username.trim().to_string()
                };
                let pass_value = if effective_identity_id.is_some() || kind == ProxyKind::ProxyCommand {
                    String::new()
                } else {
                    password
                };
                let has_auth = kind != ProxyKind::ProxyCommand
                    && (effective_identity_id.is_some()
                        || !user_trimmed.is_empty()
                        || !pass_value.is_empty());

                let clean_name = name.trim().to_string();
                let target_id = if let Some(edit_id) = self.editing_id.take() {
                    if let Some(item) = self.profiles.iter_mut().find(|p| p.id == edit_id) {
                        item.name = clean_name;
                        item.kind = kind;
                        item.endpoint = endpoint;
                        item.has_auth = has_auth;
                        item.is_global_default = is_global_default;
                    }
                    edit_id
                } else {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    self.profiles.push(ProxyProfileItem {
                        id: new_id.clone(),
                        name: clean_name,
                        kind,
                        endpoint,
                        has_auth,
                        is_global_default,
                    });
                    new_id
                };

                if let Some(ident_id) = effective_identity_id {
                    self.profile_identity_ids
                        .insert(target_id.clone(), ident_id.to_string());
                    self.profile_usernames.remove(&target_id);
                    self.profile_passwords.remove(&target_id);
                } else {
                    self.profile_identity_ids.remove(&target_id);
                    if user_trimmed.is_empty() {
                        self.profile_usernames.remove(&target_id);
                    } else {
                        self.profile_usernames.insert(target_id.clone(), user_trimmed);
                    }
                    if pass_value.is_empty() {
                        self.profile_passwords.remove(&target_id);
                    } else {
                        self.profile_passwords.insert(target_id.clone(), pass_value);
                    }
                }

                if is_global_default {
                    for p in &mut self.profiles {
                        p.is_global_default = p.id == target_id;
                    }
                }

                self.aside_open = false;
            }
            ProxiesAction::SetGlobalDefault(id) => {
                for p in &mut self.profiles {
                    p.is_global_default = p.id == id;
                }
            }
            ProxiesAction::Move { source, target, after } => {
                if !self.search_query.trim().is_empty() || source == target {
                    return;
                }
                let Some(from) = self.profiles.iter().position(|p|p.id == source) else { return };
                let Some(to) = self.profiles.iter().position(|p|p.id == target) else { return };
                let dest = to + usize::from(after) - usize::from(from < to);
                if dest != from {
                    let item = self.profiles.remove(from);
                    self.profiles.insert(dest, item);
                    self.manual_order = true;
                }
            }
            ProxiesAction::Duplicate { id, copy_name } => {
                self.context_menu = None;
                if let Some(orig) = self.profiles.iter().find(|p| p.id == id).cloned() {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    if let Some(u) = self.profile_usernames.get(&id).cloned() {
                        self.profile_usernames.insert(new_id.clone(), u);
                    }
                    if let Some(pw) = self.profile_passwords.get(&id).cloned() {
                        self.profile_passwords.insert(new_id.clone(), pw);
                    }
                    if let Some(iid) = self.profile_identity_ids.get(&id).cloned() {
                        self.profile_identity_ids.insert(new_id.clone(), iid);
                    }
                    self.profiles.push(ProxyProfileItem {
                        id: new_id,
                        name: copy_name,
                        kind: orig.kind,
                        endpoint: orig.endpoint,
                        has_auth: orig.has_auth,
                        is_global_default: false,
                    });
                }
            }
            ProxiesAction::OpenContextMenu(menu) => {
                self.context_menu = Some(menu);
            }
            ProxiesAction::ClosePopovers => {
                self.context_menu = None;
            }
            ProxiesAction::RequestDelete(id) => {
                self.context_menu = None;
                if let Some(item) = self.profiles.iter().find(|p| p.id == id) {
                    let usage_count =
                        get_proxy_profile_usage_count(&item.id, &self.profile_usage_counts);
                    self.pending_delete = Some(PendingProxyDelete {
                        id: item.id.clone(),
                        name: item.name.clone(),
                        usage_count,
                    });
                }
            }
            ProxiesAction::CancelDelete => {
                self.pending_delete = None;
            }
            ProxiesAction::ConfirmPendingDelete => {
                if let Some(target) = self.pending_delete.take() {
                    self.apply(ProxiesAction::Delete(target.id));
                }
            }
            ProxiesAction::Delete(id) => {
                self.profiles.retain(|p| p.id != id);
                self.profile_usernames.remove(&id);
                self.profile_passwords.remove(&id);
                self.profile_identity_ids.remove(&id);
                self.profile_usage_counts.remove(&id);
                if self.editing_id.as_deref() == Some(id.as_str()) {
                    self.editing_id = None;
                    self.aside_open = false;
                    self.validation_error = None;
                }
            }
            ProxiesAction::ToggleListMode => {
                self.list_mode = !self.list_mode;
            }
            ProxiesAction::SetSearchQuery(q) => {
                self.search_query = q;
            }
            ProxiesAction::ClearSearch => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
            }
        }
    }
}

