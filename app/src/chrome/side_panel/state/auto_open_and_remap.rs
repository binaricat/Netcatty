use super::*;

pub const DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_ENABLED: bool = false;
pub const DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB: SidePanelTool = SidePanelTool::Scripts;

/// 1:1 port of `detectVendorFromSshVersion` (`domain/sshServerVendor.mjs`).
pub fn detect_vendor_from_ssh_version(software_version: Option<&str>) -> &'static str {
    let raw = software_version.unwrap_or("").trim();
    let s = if let Some(rest) = raw
        .strip_prefix("SSH-2.0-")
        .or_else(|| raw.strip_prefix("SSH-1.99-"))
        .or_else(|| raw.strip_prefix("ssh-2.0-"))
        .or_else(|| raw.strip_prefix("ssh-1.99-"))
    {
        rest
    } else {
        raw
    };
    if s.is_empty() {
        return "";
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("cisco-")
        || lower.starts_with("cisco_")
        || lower.starts_with("ciscoios_")
        || s.starts_with("CISCO_WLC")
    {
        return "cisco";
    }
    if lower.starts_with("netscreen") {
        return "juniper";
    }
    if s == "-" || lower.starts_with("huawei-") || lower.starts_with("huawei_") || lower.starts_with("vrp-") {
        return "huawei";
    }
    if lower.starts_with("h3c-")
        || lower.starts_with("h3c_")
        || lower.starts_with("h3c ")
        || lower.starts_with("comware-")
        || lower.starts_with("3com os")
        || lower.starts_with("3comos")
    {
        return "h3c";
    }
    if lower.starts_with("mpssh_") {
        return "hpe";
    }
    if lower.starts_with("rosssh") {
        return "mikrotik";
    }
    if lower.starts_with("fortissh_") {
        return "fortinet";
    }
    if lower.starts_with("paloaltonetworks_") || lower.starts_with("paloaltonetworks-") {
        return "paloalto";
    }
    if lower.starts_with("zyxel ssh") || lower.starts_with("zyxelssh") {
        return "zyxel";
    }
    if lower.starts_with("rgos_ssh") {
        return "ruijie";
    }
    ""
}

#[derive(Debug, Clone, Default)]
pub struct AutoOpenSftpHost {
    pub device_type: Option<String>,
    pub distro: Option<String>,
    pub os: Option<String>,
    pub auto_open_sftp_panel: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct AutoOpenSftpHostOptions<'a> {
    pub explicit_auto_open: bool,
    pub remote_ssh_version: Option<&'a str>,
    pub device_class: Option<DeviceClass>,
}

pub fn is_network_device_auto_open_target(
    host: Option<&AutoOpenSftpHost>,
    options: Option<&AutoOpenSftpHostOptions<'_>>,
) -> bool {
    if let Some(h) = host {
        if h.device_type.as_deref() == Some("network") {
            return true;
        }
        if h.os
            .as_deref()
            .is_some_and(|os| os.trim().eq_ignore_ascii_case("network"))
        {
            return true;
        }
        if classify_distro_id(h.distro.as_deref()) == DeviceClass::NetworkDevice {
            return true;
        }
    }
    if let Some(opts) = options {
        if opts.device_class == Some(DeviceClass::NetworkDevice) {
            return true;
        }
        if let Some(banner) = opts.remote_ssh_version {
            let vendor = detect_vendor_from_ssh_version(Some(banner));
            if !vendor.is_empty() && classify_distro_id(Some(vendor)) == DeviceClass::NetworkDevice
            {
                return true;
            }
        }
    }
    false
}

pub fn should_auto_open_sftp_for_host(
    host: Option<&AutoOpenSftpHost>,
    options: Option<&AutoOpenSftpHostOptions<'_>>,
) -> bool {
    if options.is_some_and(|o| o.explicit_auto_open)
        || host.is_some_and(|h| h.auto_open_sftp_panel == Some(true))
    {
        return true;
    }
    !is_network_device_auto_open_target(host, options)
}

pub fn resolve_terminal_side_panel_auto_open(
    enabled: bool,
    selected_tab: SidePanelTool,
    sftp_available: bool,
    browser_available: bool,
) -> Option<SidePanelTool> {
    if !enabled {
        return None;
    }
    if selected_tab == SidePanelTool::Sftp && !sftp_available {
        return None;
    }
    if selected_tab == SidePanelTool::HostBrowser && !browser_available {
        return None;
    }
    Some(selected_tab)
}

#[derive(Debug, Clone)]
pub struct ResolveSessionAutoOpenInput<'a> {
    pub protocol: Option<&'a str>,
    pub session_auto_open_side_panel: Option<&'a str>,
    pub host: Option<&'a AutoOpenSftpHost>,
    pub remote_ssh_version: Option<&'a str>,
    pub device_class: Option<DeviceClass>,
    pub terminal_enabled: bool,
    pub terminal_tab: SidePanelTool,
    pub local_enabled: bool,
    pub local_tab: SidePanelTool,
    pub legacy_sftp_enabled: bool,
}

pub fn resolve_session_side_panel_auto_open(
    input: &ResolveSessionAutoOpenInput<'_>,
) -> Option<SidePanelTool> {
    let protocol = input.protocol.unwrap_or("ssh");
    let is_local = protocol == "local";
    let sftp_transport_available = is_local || protocol == "ssh" || protocol == "mosh";
    let explicit_sftp = input.session_auto_open_side_panel == Some("sftp")
        || input.host.is_some_and(|h| h.auto_open_sftp_panel == Some(true));
    if explicit_sftp && sftp_transport_available {
        return Some(SidePanelTool::Sftp);
    }
    let opts = AutoOpenSftpHostOptions {
        explicit_auto_open: false,
        remote_ssh_version: input.remote_ssh_version,
        device_class: input.device_class,
    };
    let sftp_auto_open_available = sftp_transport_available
        && (is_local || should_auto_open_sftp_for_host(input.host, Some(&opts)));
    resolve_terminal_side_panel_auto_open(
        if is_local {
            input.local_enabled
        } else {
            input.terminal_enabled
        },
        if is_local {
            input.local_tab
        } else {
            input.terminal_tab
        },
        sftp_auto_open_available,
        sftp_transport_available,
    )
    .or_else(|| {
        if input.legacy_sftp_enabled && !is_local && sftp_auto_open_available {
            Some(SidePanelTool::Sftp)
        } else {
            None
        }
    })
}

// ---------------------------------------------------------------------------
// Workspace Tab Remap (`domain/workspaceSidePanelTabRemap.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidePanelTabRemap {
    Promote {
        from_tab_ids: Vec<String>,
        to_tab_id: String,
        preferred_from_tab_id: Option<String>,
    },
    Demote {
        from_tab_id: String,
        to_tab_ids: Vec<String>,
        preferred_to_tab_id: Option<String>,
    },
}

pub(super) fn pick_preferred_source_id<'a>(
    candidates: &'a [String],
    preferred_id: Option<&'a str>,
    has_value: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    if let Some(pref) = preferred_id {
        if !pref.is_empty() && candidates.iter().any(|c| c == pref) && has_value(pref) {
            return Some(pref);
        }
    }
    for id in candidates {
        if !id.is_empty() && has_value(id) {
            return Some(id.as_str());
        }
    }
    None
}

/// 1:1 port of `remapSidePanelTabMap` (copies without deleting source on promote; overwrites survivor on demote).
pub fn remap_side_panel_tab_map<T: Clone>(
    source: &HashMap<String, T>,
    remap: &SidePanelTabRemap,
) -> HashMap<String, T> {
    match remap {
        SidePanelTabRemap::Promote {
            from_tab_ids,
            to_tab_id,
            preferred_from_tab_id,
        } => {
            if to_tab_id.is_empty() || source.contains_key(to_tab_id) {
                return source.clone();
            }
            let Some(from_id) = pick_preferred_source_id(
                from_tab_ids,
                preferred_from_tab_id.as_deref(),
                |id| source.contains_key(id),
            ) else {
                return source.clone();
            };
            let mut next = source.clone();
            if let Some(val) = source.get(from_id).cloned() {
                next.insert(to_tab_id.clone(), val);
            }
            next
        }
        SidePanelTabRemap::Demote {
            from_tab_id,
            to_tab_ids,
            preferred_to_tab_id,
        } => {
            if from_tab_id.is_empty() || !source.contains_key(from_tab_id) {
                return source.clone();
            }
            let preferred_to = preferred_to_tab_id
                .as_deref()
                .filter(|p| !p.is_empty() && to_tab_ids.iter().any(|t| t == p))
                .or_else(|| to_tab_ids.iter().find(|t| !t.is_empty()).map(|s| s.as_str()));
            let Some(preferred_to) = preferred_to else {
                return source.clone();
            };
            let mut next = source.clone();
            if let Some(val) = source.get(from_tab_id).cloned() {
                next.insert(preferred_to.to_string(), val);
            }
            next
        }
    }
}

/// 1:1 port of `moveSidePanelTabMap` (relocates ownership-sensitive maps by deleting source key).
pub fn move_side_panel_tab_map<T: Clone>(
    source: &HashMap<String, T>,
    remap: &SidePanelTabRemap,
) -> HashMap<String, T> {
    match remap {
        SidePanelTabRemap::Promote {
            from_tab_ids,
            to_tab_id,
            preferred_from_tab_id,
        } => {
            if to_tab_id.is_empty() {
                return source.clone();
            }
            if source.contains_key(to_tab_id) {
                let mut next = source.clone();
                for from_id in from_tab_ids {
                    if !from_id.is_empty() && from_id != to_tab_id {
                        next.remove(from_id);
                    }
                }
                return next;
            }
            let Some(from_id) = pick_preferred_source_id(
                from_tab_ids,
                preferred_from_tab_id.as_deref(),
                |id| source.contains_key(id),
            ) else {
                return source.clone();
            };
            let mut next = source.clone();
            if let Some(val) = next.remove(from_id) {
                next.insert(to_tab_id.clone(), val);
            }
            next
        }
        SidePanelTabRemap::Demote {
            from_tab_id,
            to_tab_ids,
            preferred_to_tab_id,
        } => {
            if from_tab_id.is_empty() || !source.contains_key(from_tab_id) {
                return source.clone();
            }
            let preferred_to = preferred_to_tab_id
                .as_deref()
                .filter(|p| !p.is_empty() && to_tab_ids.iter().any(|t| t == p))
                .or_else(|| to_tab_ids.iter().find(|t| !t.is_empty()).map(|s| s.as_str()));
            let Some(preferred_to) = preferred_to else {
                return source.clone();
            };
            let mut next = source.clone();
            if let Some(val) = next.remove(from_tab_id) {
                next.insert(preferred_to.to_string(), val);
            }
            next
        }
    }
}

/// 1:1 port of `moveSidePanelTabSet` (`domain/workspaceSidePanelTabRemap.ts:142-173`).
pub fn move_side_panel_tab_set(
    source: &HashSet<String>,
    remap: &SidePanelTabRemap,
    owner_tab_ids: Option<&HashSet<String>>,
) -> HashSet<String> {
    let mut next = source.clone();
    let owners = owner_tab_ids.unwrap_or(source);

    match remap {
        SidePanelTabRemap::Promote {
            from_tab_ids,
            to_tab_id,
            preferred_from_tab_id,
        } => {
            if owners.contains(to_tab_id) {
                for tab_id in from_tab_ids {
                    next.remove(tab_id);
                }
                return next;
            }
            let from_id = pick_preferred_source_id(
                from_tab_ids,
                preferred_from_tab_id.as_deref(),
                |id| owners.contains(id),
            );
            if let Some(from_id) = from_id {
                if source.contains(from_id) {
                    next.insert(to_tab_id.clone());
                }
                next.remove(from_id);
            }
            next
        }
        SidePanelTabRemap::Demote {
            from_tab_id,
            to_tab_ids,
            preferred_to_tab_id,
        } => {
            if !owners.contains(from_tab_id) {
                return next;
            }
            let preferred_to = preferred_to_tab_id
                .as_deref()
                .filter(|p| !p.is_empty() && to_tab_ids.iter().any(|t| t == p))
                .or_else(|| to_tab_ids.iter().find(|t| !t.is_empty()).map(|s| s.as_str()));
            if source.contains(from_tab_id) {
                if let Some(dest) = preferred_to {
                    next.insert(dest.to_string());
                }
            }
            next.remove(from_tab_id);
            next
        }
    }
}

/// 1:1 port of `remapMountedSidePanelTabIds` (`domain/workspaceSidePanelTabRemap.ts:175-204`).
pub fn remap_mounted_side_panel_tab_ids(
    mounted_tab_ids: &[String],
    remap: &SidePanelTabRemap,
) -> Vec<String> {
    let mut out = mounted_tab_ids.to_vec();
    match remap {
        SidePanelTabRemap::Promote {
            from_tab_ids,
            to_tab_id,
            preferred_from_tab_id,
        } => {
            if to_tab_id.is_empty() || mounted_tab_ids.iter().any(|id| id == to_tab_id) {
                return out;
            }
            let from_id = pick_preferred_source_id(
                from_tab_ids,
                preferred_from_tab_id.as_deref(),
                |id| mounted_tab_ids.iter().any(|m| m == id),
            );
            if from_id.is_some() {
                out.push(to_tab_id.clone());
            }
            out
        }
        SidePanelTabRemap::Demote {
            from_tab_id,
            to_tab_ids,
            preferred_to_tab_id,
        } => {
            if from_tab_id.is_empty() || !mounted_tab_ids.iter().any(|id| id == from_tab_id) {
                return out;
            }
            let preferred_to = preferred_to_tab_id
                .as_deref()
                .filter(|p| !p.is_empty() && to_tab_ids.iter().any(|t| t == p))
                .or_else(|| {
                    to_tab_ids
                        .iter()
                        .find(|t| !t.is_empty() && !mounted_tab_ids.iter().any(|m| m == *t))
                        .map(|s| s.as_str())
                })
                .or_else(|| to_tab_ids.first().map(|s| s.as_str()));
            if let Some(dest) = preferred_to {
                if !dest.is_empty() && !mounted_tab_ids.iter().any(|m| m == dest) {
                    out.push(dest.to_string());
                }
            }
            out
        }
    }
}

// ---------------------------------------------------------------------------
// Toggle Intents & AI Note Artifact Intent
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidePanelToggleIntent {
    Close,
    Open(DomainSidePanelTool),
}

/// 1:1 port of `resolveSidePanelToggleIntent` (`application/state/resolveSidePanelToggleIntent.ts`).
pub fn resolve_side_panel_toggle_intent(
    is_open: bool,
    last_tab: Option<&DomainSidePanelTool>,
    fallback_tab: DomainSidePanelTool,
) -> SidePanelToggleIntent {
    if is_open {
        SidePanelToggleIntent::Close
    } else {
        SidePanelToggleIntent::Open(last_tab.cloned().unwrap_or(fallback_tab))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiSidePanelToggleIntent {
    CloseTerminalSidePanel,
    OpenAi,
}

/// 1:1 port of `resolveAiSidePanelToggleIntent` (`application/state/resolveAiSidePanelToggleIntent.ts`).
pub fn resolve_ai_side_panel_toggle_intent(
    active_panel: Option<&DomainSidePanelTool>,
) -> AiSidePanelToggleIntent {
    if matches!(
        active_panel,
        Some(DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Ai))
    ) {
        AiSidePanelToggleIntent::CloseTerminalSidePanel
    } else {
        AiSidePanelToggleIntent::OpenAi
    }
}

/// 1:1 port of `resolveScriptsSidePanelShortcutIntent` (`components/TerminalLayer.tsx`).
pub fn resolve_scripts_side_panel_shortcut_intent(
    active_panel: Option<&DomainSidePanelTool>,
) -> SidePanelToggleIntent {
    if matches!(
        active_panel,
        Some(DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Scripts))
    ) {
        SidePanelToggleIntent::Close
    } else {
        SidePanelToggleIntent::Open(DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Scripts))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiNoteArtifactPanelIntent {
    OpenNotesSidePanel {
        tab_id: String,
        note_id: String,
        return_panel: Option<DomainSidePanelTool>,
    },
    OpenVaultNote {
        note_id: String,
    },
}

/// 1:1 port of `resolveAiNoteArtifactPanelIntent` (`components/terminalLayer/aiNoteArtifactPanelIntent.ts`).
pub fn resolve_ai_note_artifact_panel_intent(
    active_tab_id: Option<&str>,
    current_panel: Option<&DomainSidePanelTool>,
    note_id: &str,
) -> AiNoteArtifactPanelIntent {
    let Some(tab_id) = active_tab_id.filter(|id| !id.is_empty()) else {
        return AiNoteArtifactPanelIntent::OpenVaultNote {
            note_id: note_id.to_string(),
        };
    };
    let return_panel = match current_panel {
        Some(DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Notes)) => None,
        other => other.cloned(),
    };
    AiNoteArtifactPanelIntent::OpenNotesSidePanel {
        tab_id: tab_id.to_string(),
        note_id: note_id.to_string(),
        return_panel,
    }
}

// ---------------------------------------------------------------------------
// Live Snapshot Store (`application/state/sidePanelLiveStore.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SidePanelLiveSnapshot {
    pub tab_id: String,
    pub sftp_active_host_id: Option<String>,
    pub sftp_active_host_label: Option<String>,
    pub active_terminal_session_id_for_sftp: Option<String>,
    pub active_terminal_cwd: Option<String>,
    pub active_terminal_cwd_trusted: bool,
    pub active_workspace_id: Option<String>,
    pub active_terminal_session_for_system: Option<String>,
    pub active_system_session_host_id: Option<String>,
    pub focused_host_id: Option<String>,
    pub focused_host_label: Option<String>,
    pub focused_session_id: Option<String>,
    pub history_session_id: Option<String>,
    pub focused_protocol: Option<String>,
    pub remote_desktop_companion_sftp: bool,
    pub previewed_or_visible_theme_id: Option<String>,
    pub focused_font_family_id: Option<String>,
    pub focused_font_family_overridden: bool,
    pub focused_font_size: Option<f32>,
    pub focused_font_size_overridden: bool,
    pub focused_font_weight: Option<u16>,
    pub focused_font_weight_overridden: bool,
    pub focused_theme_overridden: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SidePanelLiveStore {
    pub(super) current: SidePanelLiveSnapshot,
    pub(super) retained_by_tab: HashMap<String, SidePanelLiveSnapshot>,
}

impl SidePanelLiveStore {
    pub fn update(&mut self, next: SidePanelLiveSnapshot) -> bool {
        if self.current == next {
            return false;
        }
        if !next.tab_id.is_empty() {
            self.retained_by_tab
                .insert(next.tab_id.clone(), next.clone());
        }
        self.current = next;
        true
    }

    pub fn snapshot(&self, enabled: bool) -> SidePanelLiveSnapshot {
        if enabled {
            self.current.clone()
        } else {
            SidePanelLiveSnapshot::default()
        }
    }

    /// Retains tab's last snapshot across reveal gaps (`sidePanelLiveTabIsolation.test.ts`).
    pub fn snapshot_for_tab(&self, tab_id: &str, enabled: bool) -> Option<&SidePanelLiveSnapshot> {
        if enabled && self.current.tab_id == tab_id {
            return Some(&self.current);
        }
        self.retained_by_tab.get(tab_id)
    }

    pub fn prune(&mut self, valid_tab_ids: &HashSet<String>) {
        self.retained_by_tab
            .retain(|id, _| valid_tab_ids.contains(id));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnifiedSidePanelPane {
    pub pane_id: String,
    pub tool: DomainSidePanelTool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSidePanelSplitDrag {
    pub split_id: String,
    pub divider_index: usize,
    pub start_client: f32,
    pub start_sizes: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidePanelPane {
    pub id: String,
    pub tool: SidePanelTool,
}

