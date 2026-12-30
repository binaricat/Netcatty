//! Distro normalization, host group tree builder, group rename/move,
//! 3-state group inheritance resolution, and search/tag/sort helpers.

pub mod forward_autostart;
mod group_defaults;
pub mod order;
mod work_editor;
pub use work_editor::{WorkEditorChoices, work_editor_choices};

use std::collections::{BTreeMap, BTreeSet};

pub use netcatty_vault_core::{
    ancestor_group_paths, host_group_for_save, minimize_vault_group_paths, normalize_group_path,
    normalize_group_target_path, renamed_group_path, GroupRenameError,
};
use netcatty_vault_core::{is_path_at_or_below, normalize_group_target_paths};

use crate::models::{
    BuiltInHostProtocol, FieldOverride, GroupConfig, Host, HostProtocol, ProxySelection,
};
use crate::protocol::preferred_transport;

pub const LINUX_DISTRO_OPTIONS: &[&str] = &[
    "linux",
    "ubuntu",
    "debian",
    "centos",
    "rocky",
    "fedora",
    "arch",
    "alpine",
    "amazon",
    "opensuse",
    "redhat",
    "almalinux",
    "oracle",
    "kali",
    "alinux",
    "openeuler",
];

pub const NETWORK_DEVICE_OPTIONS: &[&str] = &[
    "cisco",
    "juniper",
    "huawei",
    "h3c",
    "hpe",
    "mikrotik",
    "fortinet",
    "paloalto",
    "zyxel",
    "ruijie",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClass {
    LinuxLike,
    NetworkDevice,
    Other,
}

/// Normalize OS/distro/vendor strings matching `../netcatty/domain/host.ts:normalizeDistroId`.
pub fn normalize_distro_id(value: Option<&str>) -> &'static str {
    let raw = match value {
        Some(v) => v.trim(),
        None => return "",
    };
    if raw.is_empty() {
        return "";
    }
    let v = raw.to_ascii_lowercase();
    if matches!(v.as_str(), "darwin" | "macos" | "mac os" | "mac os x")
        || v.contains("darwin kernel")
        || v.contains("macos")
        || v.contains("mac os")
    {
        return "macos";
    }
    if v == "windows"
        || v == "win32"
        || v == "openssh_for_windows"
        || v.starts_with("openssh_for_windows_")
    {
        return "windows";
    }
    if v.contains("freebsd") {
        return "freebsd";
    }
    if v.contains("ubuntu") {
        return "ubuntu";
    }
    if v.contains("debian") {
        return "debian";
    }
    if v.contains("centos") {
        return "centos";
    }
    if v.contains("rocky") {
        return "rocky";
    }
    if v.contains("fedora") {
        return "fedora";
    }
    if v.contains("arch") || v.contains("manjaro") {
        return "arch";
    }
    if v.contains("alpine") {
        return "alpine";
    }
    if v.contains("amzn") || v.contains("amazon") || v.contains("aws") {
        return "amazon";
    }
    if v.contains("opensuse") || v.contains("suse") || v.contains("sles") {
        return "opensuse";
    }
    if v.contains("red hat") || v.contains("redhat") || v.contains("rhel") {
        return "redhat";
    }
    if v.contains("almalinux") {
        return "almalinux";
    }
    if v.contains("oracle") {
        return "oracle";
    }
    if v.contains("kali") {
        return "kali";
    }
    if v.contains("openeuler") || v.contains("open euler") {
        return "openeuler";
    }
    // Must come before generic `linux` fallback because "alinux".contains("linux")!
    if v.contains("alinux") || v.contains("aliyun") || v.contains("alibaba cloud") {
        return "alinux";
    }
    for &vendor in NETWORK_DEVICE_OPTIONS {
        if v == vendor {
            return vendor;
        }
    }
    if v == "linux" || v.contains("linux") {
        return "linux";
    }
    ""
}

pub fn classify_distro_id(distro_id: Option<&str>) -> DeviceClass {
    let norm = normalize_distro_id(distro_id);
    if norm.is_empty() {
        return DeviceClass::Other;
    }
    if NETWORK_DEVICE_OPTIONS.contains(&norm) {
        return DeviceClass::NetworkDevice;
    }
    if LINUX_DISTRO_OPTIONS.contains(&norm) || norm == "macos" {
        return DeviceClass::LinuxLike;
    }
    DeviceClass::Other
}

/// Resolve the effective distro ID honoring `distroMode = "manual" | "auto"`.
pub fn get_effective_host_distro(host: &Host) -> &'static str {
    let detected = normalize_distro_id(host.distro.as_deref());
    let manual = normalize_distro_id(host.manual_distro.as_deref());
    if host.distro_mode.as_deref() == Some("manual") && !manual.is_empty() {
        return manual;
    }
    detected
}

/// Resolve terminal system facts from the OS setting and the detected distro.
pub fn resolve_host_os(host: &Host) -> &str {
    if host.protocol == Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)) {
        return &host.os;
    }

    match host.os_override.as_deref() {
        Some(os @ ("linux" | "windows" | "macos" | "freebsd" | "unknown")) => return os,
        Some("auto") => {}
        _ if matches!(host.os.as_str(), "windows" | "macos") => return &host.os,
        _ => {}
    }
    if crate::protocol::is_terminal_network_device(host) {
        return "unknown";
    }
    match normalize_distro_id(host.distro.as_deref()) {
        platform @ ("windows" | "macos" | "freebsd") => platform,
        distro if LINUX_DISTRO_OPTIONS.contains(&distro) => "linux",
        _ => "unknown",
    }
}

/// Format `hostname:port`, wrapping bare IPv6 addresses in `[...]`.
pub fn format_host_port(hostname: &str, port: Option<u16>) -> String {
    match port {
        Some(p) if p > 0 => {
            let is_ipv6 = hostname.contains(':') && !hostname.starts_with('[');
            if is_ipv6 {
                format!("[{hostname}]:{p}")
            } else {
                format!("{hostname}:{p}")
            }
        }
        _ => hostname.to_string(),
    }
}

/// Hierarchical group tree node with precomputed descendant host counts.
#[derive(Debug, Clone, PartialEq)]
pub struct HostGroupNode {
    pub name: String,
    pub path: String,
    pub children: BTreeMap<String, HostGroupNode>,
    pub host_ids: Vec<String>,
    pub total_host_count: usize,
}

/// Root container for the vault host group tree.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostGroupTree {
    pub root_children: BTreeMap<String, HostGroupNode>,
    pub ungrouped_host_ids: Vec<String>,
}

impl HostGroupTree {
    /// Build a deterministic group tree from hosts, explicit empty custom groups, and group configs.
    pub fn build(hosts: &[Host], custom_groups: &[String], group_configs: &[GroupConfig]) -> Self {
        Self::from_grouped_ids(
            hosts.iter().map(|h| (h.id.as_str(), h.group.as_deref())),
            custom_groups.iter().map(String::as_str).chain(group_configs.iter().map(|g| g.path.as_str())),
        )
    }

    pub fn from_grouped_ids<'a>(
        hosts: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
        group_paths: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let mut tree = Self::default();
        for path in group_paths {
            let normalized = normalize_group_path(path);
            if !normalized.is_empty() {
                tree.ensure_path(&normalized);
            }
        }
        for (id, group) in hosts {
            let group = group.map(normalize_group_path).unwrap_or_default();
            if group.is_empty() {
                tree.ungrouped_host_ids.push(id.to_owned());
            } else {
                tree.ensure_path(&group).host_ids.push(id.to_owned());
            }
        }
        for node in tree.root_children.values_mut() {
            recompute_counts(node);
        }
        tree
    }

    fn ensure_path(&mut self, path: &str) -> &mut HostGroupNode {
        let mut segments = path.split('/');
        let first = segments.next().expect("non-empty group path");
        let mut acc = first.to_string();
        let mut current = self
            .root_children
            .entry(first.to_string())
            .or_insert_with(|| HostGroupNode {
                name: first.to_string(),
                path: acc.clone(),
                children: BTreeMap::new(),
                host_ids: Vec::new(),
                total_host_count: 0,
            });
        for seg in segments {
            acc.push('/');
            acc.push_str(seg);
            current = current
                .children
                .entry(seg.to_string())
                .or_insert_with(|| HostGroupNode {
                    name: seg.to_string(),
                    path: acc.clone(),
                    children: BTreeMap::new(),
                    host_ids: Vec::new(),
                    total_host_count: 0,
                });
        }
        current
    }
}

fn recompute_counts(node: &mut HostGroupNode) -> usize {
    let mut total = node.host_ids.len();
    for child in node.children.values_mut() {
        total += recompute_counts(child);
    }
    node.total_host_count = total;
    total
}

/// Keep an explicit empty chain when removing the last jump, so group inheritance
/// cannot silently redirect a former direct connection through another host.
/// Returns `true` when any host or group config was modified (`domain/vaultJumpGraph.ts`).
pub fn prune_vault_jump_host_references(
    payload: &mut crate::models::SyncPayload,
    removed: &BTreeSet<String>,
) -> bool {
    if removed.is_empty() {
        return false;
    }
    let mut changed = false;
    let hosts = payload.hosts.iter_mut().map(|h| &mut h.host_chain);
    let groups = payload.group_configs.iter_mut().map(|g| &mut g.host_chain);
    for chain in hosts.chain(groups).flatten() {
        let before = chain.host_ids.len();
        chain.host_ids.retain(|id| !removed.contains(id));
        if chain.host_ids.len() != before {
            changed = true;
        }
    }
    changed
}

/// Convenience wrapper preserving the void signature.
pub fn prune_jump_references(payload: &mut crate::models::SyncPayload, removed: &BTreeSet<String>) {
    let _ = prune_vault_jump_host_references(payload, removed);
}

/// Find a `GroupConfig` whose `host_chain.host_ids` references `host_id` (`domain/vaultJumpGraph.ts`).
pub fn find_vault_group_config_jump_reference<'a>(
    configs: &'a [GroupConfig],
    host_id: &str,
) -> Option<&'a GroupConfig> {
    configs.iter().find(|cfg| {
        cfg.host_chain
            .as_ref()
            .is_some_and(|c| c.host_ids.iter().any(|id| id == host_id))
    })
}

/// Check if deleting `host_id` would break any `GroupConfig.hostChain` or another host's
/// direct/inherited `hostChain` (`domain/vaultHostCreate.ts:900-926`).
pub fn find_host_delete_jump_reference_error(
    hosts: &[Host],
    group_configs: &[GroupConfig],
    host_id: &str,
) -> Option<String> {
    if let Some(gc) = find_vault_group_config_jump_reference(group_configs, host_id) {
        return Some(format!(
            "Cannot delete host because it is used as a jump host by group \"{}\".",
            gc.path
        ));
    }
    for other in hosts {
        if other.id == host_id {
            continue;
        }
        let eff = resolve_effective_host(other, group_configs, None).host;
        if eff
            .host_chain
            .as_ref()
            .is_some_and(|c| c.host_ids.iter().any(|id| id == host_id))
        {
            return Some(format!(
                "Cannot delete host because it is used as a jump host by \"{}\".",
                other.label
            ));
        }
    }
    None
}

/// Cascade group & descendant renames into `snippet.target_groups`, normalizing legacy paths
/// and deduplicating rename collisions (`domain/hostGroupPathMutations.ts:34-59`).
pub fn remap_snippet_target_group_paths(
    snippets: &mut [crate::models::Snippet],
    source_value: &str,
    next_value: &str,
) -> bool {
    let source_path = normalize_group_target_path(source_value);
    let next_path = normalize_group_target_path(next_value);
    if source_path.is_empty() || next_path.is_empty() || source_path == next_path {
        return false;
    }
    let mut changed = false;
    for snippet in snippets.iter_mut() {
        let Some(existing) = snippet.target_groups.as_ref().filter(|g| !g.is_empty()) else {
            continue;
        };
        let remapped: Vec<String> = existing
            .iter()
            .map(|p| {
                let norm = normalize_group_target_path(p);
                if norm == source_path {
                    next_path.clone()
                } else if let Some(rest) = norm.strip_prefix(&format!("{source_path}/")) {
                    format!("{next_path}/{rest}")
                } else {
                    norm
                }
            })
            .collect();
        let deduped = normalize_group_target_paths(remapped.iter().map(String::as_str));
        if deduped != *existing {
            snippet.target_groups = Some(deduped);
            changed = true;
        }
    }
    changed
}

/// Remove deleted group subtrees from `snippet.target_groups`, preserving an explicit empty
/// `Some(vec![])` scope (instead of `None`) so scripts never widen to all hosts
/// (`domain/hostGroupPathMutations.ts:61-90`).
pub fn remove_snippet_target_group_paths(
    snippets: &mut [crate::models::Snippet],
    removed_values: &[String],
) -> bool {
    let removed_paths: Vec<String> = removed_values
        .iter()
        .map(|v| normalize_group_target_path(v))
        .filter(|v| !v.is_empty())
        .collect();
    if removed_paths.is_empty() {
        return false;
    }
    let is_removed = |path: &str| {
        removed_paths
            .iter()
            .any(|rem| path == rem || path.starts_with(&format!("{rem}/")))
    };
    let mut changed = false;
    for snippet in snippets.iter_mut() {
        let Some(existing) = snippet.target_groups.as_ref() else {
            continue;
        };
        let filtered: Vec<String> = normalize_group_target_paths(existing.iter().map(String::as_str))
            .into_iter()
            .filter(|p| !is_removed(p))
            .collect();
        if filtered != *existing {
            snippet.target_groups = Some(filtered);
            changed = true;
        }
    }
    changed
}

#[derive(Debug, Clone, PartialEq)]
pub struct VaultGroupDeletionResult {
    pub selected_roots: Vec<String>,
    pub custom_groups: Vec<String>,
    pub hosts: Vec<Host>,
    pub group_configs: Vec<GroupConfig>,
    pub removed_managed_source_ids: Vec<String>,
    pub removed_host_ids: BTreeSet<String>,
}

/// Atomically remove selected root groups and descendant `custom_groups`, `group_configs`,
/// and managed sources; deletes hosts when `delete_hosts` or under a removed managed source
/// and otherwise ungroups (`group: None`, retaining `managed_source_id` only if under an
/// unremoved parent managed source) (`domain/vaultGroupDeletion.ts:17-76`).
pub fn build_vault_group_deletion(
    selected_paths: &[String],
    delete_hosts: bool,
    custom_groups: &[String],
    hosts: &[Host],
    group_configs: &[GroupConfig],
    managed_sources: &[(String, String)], // (source_id, group_name)
) -> VaultGroupDeletionResult {
    let selected_roots = minimize_vault_group_paths(selected_paths.iter().map(String::as_str));
    let matches_selection = |path: &str| {
        selected_roots
            .iter()
            .any(|root| is_path_at_or_below(path, root))
    };
    let sources_to_remove: Vec<&(String, String)> = managed_sources
        .iter()
        .filter(|(_, group_name)| matches_selection(group_name))
        .collect();
    let removed_source_ids: BTreeSet<&str> = sources_to_remove
        .iter()
        .map(|(id, _)| id.as_str())
        .collect();

    let mut next_hosts = Vec::with_capacity(hosts.len());
    let mut removed_host_ids = BTreeSet::new();
    for host in hosts {
        let group = host.group.as_deref().unwrap_or("");
        let Some(selected_root) = selected_roots
            .iter()
            .find(|root| is_path_at_or_below(group, root))
        else {
            next_hosts.push(host.clone());
            continue;
        };
        let belongs_to_removed_source = sources_to_remove
            .iter()
            .any(|(_, source_group)| is_path_at_or_below(group, source_group));
        if delete_hosts || belongs_to_removed_source {
            removed_host_ids.insert(host.id.clone());
            continue;
        }
        let retained_managed = host.managed_source_id.as_deref().is_some_and(|mid| {
            managed_sources.iter().any(|(sid, sgroup)| {
                !removed_source_ids.contains(sid.as_str())
                    && selected_root.starts_with(&format!("{sgroup}/"))
                    && sid == mid
            })
        });
        let mut ungrouped = host.clone();
        ungrouped.group = None;
        if !retained_managed {
            ungrouped.managed_source_id = None;
        }
        next_hosts.push(ungrouped);
    }

    VaultGroupDeletionResult {
        selected_roots: selected_roots.clone(),
        custom_groups: custom_groups
            .iter()
            .filter(|g| !matches_selection(g))
            .cloned()
            .collect(),
        hosts: next_hosts,
        group_configs: group_configs
            .iter()
            .filter(|c| !matches_selection(&c.path))
            .cloned()
            .collect(),
        removed_managed_source_ids: sources_to_remove
            .into_iter()
            .map(|(id, _)| id.clone())
            .collect(),
        removed_host_ids,
    }
}

/// Rename or move a group prefix across all hosts, custom groups, and group configs.
pub fn rename_group_path(
    hosts: &mut [Host],
    custom_groups: &mut Vec<String>,
    group_configs: &mut [GroupConfig],
    old_path: &str,
    new_path: &str,
) {
    if old_path.is_empty() || new_path.is_empty() || old_path == new_path {
        return;
    }

    // VaultView.commitGroupPathChange uses the exact persisted prefix, as do
    // collision checks and managed sources. Normalizing here could move an
    // unrelated legacy group and change its connection defaults.
    let rewrite = |path: &mut String| {
        if let Some(rest) = path.strip_prefix(old_path) {
            if rest.is_empty() || rest.starts_with('/') {
                path.replace_range(..old_path.len(), new_path);
            }
        }
    };
    for group in hosts.iter_mut().filter_map(|host| host.group.as_mut()) {
        rewrite(group);
    }
    for group in custom_groups.iter_mut() {
        rewrite(group);
    }
    // Array.from(new Set(...)) preserves the first occurrence and sibling order.
    let mut seen = BTreeSet::new();
    custom_groups.retain(|path| seen.insert(path.clone()));
    for cfg in group_configs {
        rewrite(&mut cfg.path);
    }
}

/// Resolved effective connection fields after walking ancestor `GroupConfig`s + global defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveHost {
    pub host: Host,
    pub effective_proxy: Option<ProxySelection>,
    pub inherited_from_groups: Vec<String>,
}

/// Combined protocol defaults from a group's ancestors, for editing a child group.
pub fn inherited_group_config(path: &str, configs: &[GroupConfig]) -> GroupConfig {
    let ancestors = ancestor_group_paths(path);
    let layers = ancestors
        .iter()
        .filter_map(|path| configs.iter().rev().find(|g| g.path == *path))
        .collect::<Vec<_>>();
    let mut merged = group_defaults::merge_layers(&layers);
    merged.insert("path".into(), path.into());
    serde_json::from_value(serde_json::Value::Object(merged))
        .expect("group fields originate from valid GroupConfig records")
}

/// Only a missing ambient default can be ignored at connection time. Preserve a
/// missing host/group profile ID so the dialer can reject it instead of dialing
/// directly or using credentials for a different route.
pub fn resolve_connection_host(
    host: &Host,
    groups: &[GroupConfig],
    global_default: Option<&str>,
    profiles: &[crate::models::ProxyProfile],
) -> Host {
    let global = global_default
        .map(str::trim)
        .filter(|id| profiles.iter().any(|profile| profile.id == *id));
    let mut resolved = resolve_effective_host(host, groups, global);
    resolved.host.set_proxy_override(
        resolved.effective_proxy
            .map(FieldOverride::Override)
            .unwrap_or(FieldOverride::Direct),
    );
    resolved.host
}

/// Resolve the host against its ancestors and default proxy, preserving Inherit, Direct, and Override.
pub fn resolve_effective_host(
    host: &Host,
    group_configs: &[GroupConfig],
    global_default_proxy_profile_id: Option<&str>,
) -> EffectiveHost {
    resolve_effective_host_with_profiles(host, group_configs, global_default_proxy_profile_id, None)
}

/// Resolve the host against its ancestors and default proxy while filtering stale
/// `proxyProfileId` references against `valid_proxy_profile_ids` (`domain/groupConfig.ts`).
pub fn resolve_effective_host_with_profiles(
    host: &Host,
    group_configs: &[GroupConfig],
    global_default_proxy_profile_id: Option<&str>,
    valid_proxy_profile_ids: Option<&std::collections::HashSet<String>>,
) -> EffectiveHost {
    let is_valid_profile = |id: &str| {
        !id.is_empty() && valid_proxy_profile_ids.is_none_or(|valid| valid.contains(id))
    };

    let cfg_by_path: BTreeMap<String, &GroupConfig> = group_configs
        .iter()
        .map(|gc| (normalize_group_path(&gc.path), gc))
        .collect();

    let ancestors: Vec<&GroupConfig> = host
        .group
        .as_deref()
        .map(ancestor_group_paths)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| cfg_by_path.get(&p).copied())
        .collect();

    let mut stored_host = host.clone();
    crate::ssh_auth::migrate_saved_method(&mut stored_host);
    let defaults = group_defaults::merge_layers(&ancestors);
    let mut resolved = group_defaults::apply(&stored_host, &defaults);
    let inherited_from_groups = ancestors.iter().rev().map(|g| g.path.clone()).collect();

    // Explicit but unavailable profiles must not fall back to another route.
    let effective_proxy = match group_defaults::proxy_override(host, &defaults) {
        FieldOverride::Direct => {
            resolved.set_proxy_override(FieldOverride::Direct);
            None
        }
        FieldOverride::Override(ProxySelection::Profile(pid)) => {
            is_valid_profile(&pid).then_some(ProxySelection::Profile(pid))
        }
        FieldOverride::Override(sel) => Some(sel),
        FieldOverride::Inherit => global_default_proxy_profile_id
            .map(str::trim)
            .filter(|id| is_valid_profile(id))
            .map(|id| ProxySelection::Profile(id.to_string())),
    };

    EffectiveHost {
        host: resolved,
        effective_proxy,
        inherited_from_groups,
    }
}

/// Vault sort modes matching official Netcatty (`VaultSortMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VaultSortMode {
    #[default]
    Custom,
    NameAsc,
    NameDesc,
    RecentlyConnected,
    Newest,
    Oldest,
    HostnameAsc,
}

/// Match a host against a search query supporting `proto:<name>` and `tag:<name>` tokens.
pub fn host_matches_search(host: &Host, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }

    let eff_proto = preferred_transport(host);
    let label_lc = host.label.to_ascii_lowercase();
    let host_lc = host.hostname.to_ascii_lowercase();
    let user_lc = host.username.to_ascii_lowercase();
    let group_lc = host
        .group
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let notes_lc = host
        .notes
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let tags_lc: Vec<String> = host.tags.iter().map(|t| t.to_ascii_lowercase()).collect();

    for raw_token in trimmed.split_whitespace() {
        let token = raw_token.to_ascii_lowercase();
        if let Some(proto_filter) = token.strip_prefix("proto:") {
            let matches_proto = eff_proto.as_str() == proto_filter
                || host
                    .protocol
                    .as_ref()
                    .is_some_and(|p| p.as_str().eq_ignore_ascii_case(proto_filter))
                || (proto_filter == "rdp" && host.rdp_config.as_ref().is_some_and(|r| r.enabled == Some(true)))
                || (proto_filter == "vnc" && host.vnc_config.as_ref().is_some_and(|v| v.enabled == Some(true)))
                || (proto_filter == "telnet" && host.telnet_enabled == Some(true))
                || (proto_filter == "mosh" && host.mosh_enabled == Some(true))
                || (proto_filter == "et" && host.et_enabled == Some(true));
            if !matches_proto {
                return false;
            }
            continue;
        }
        if let Some(tag_filter) = token.strip_prefix("tag:") {
            if !tags_lc.iter().any(|t| t.contains(tag_filter)) {
                return false;
            }
            continue;
        }
        let hit = label_lc.contains(&token)
            || host_lc.contains(&token)
            || user_lc.contains(&token)
            || group_lc.contains(&token)
            || notes_lc.contains(&token)
            || tags_lc.iter().any(|t| t.contains(&token));
        if !hit {
            return false;
        }
    }
    true
}

/// Filter and sort hosts for display in Vault Grid/List/Tree views.
pub fn filter_and_sort_hosts<'a>(
    hosts: &'a [Host],
    query: &str,
    selected_tags: &[String],
    sort_mode: VaultSortMode,
) -> Vec<&'a Host> {
    let mut out: Vec<&'a Host> = hosts
        .iter()
        .filter(|h| host_matches_search(h, query))
        .filter(|h| {
            selected_tags.is_empty()
                || h.tags.iter().any(|tag| selected_tags.contains(tag))
        })
        .collect();

    out.sort_by(|a, b| {
        // Pinned hosts always float to the top.
        let pin_cmp = b.pinned.unwrap_or(false).cmp(&a.pinned.unwrap_or(false));
        if pin_cmp != std::cmp::Ordering::Equal {
            return pin_cmp;
        }
        match sort_mode {
            VaultSortMode::Custom => a
                .order
                .unwrap_or(i64::MAX)
                .cmp(&b.order.unwrap_or(i64::MAX))
                .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase())),
            VaultSortMode::NameAsc => a
                .label
                .to_ascii_lowercase()
                .cmp(&b.label.to_ascii_lowercase()),
            VaultSortMode::NameDesc => b
                .label
                .to_ascii_lowercase()
                .cmp(&a.label.to_ascii_lowercase()),
            VaultSortMode::RecentlyConnected => b
                .last_connected_at
                .unwrap_or(0)
                .cmp(&a.last_connected_at.unwrap_or(0))
                .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase())),
            VaultSortMode::Newest => b.created_at.unwrap_or(0).cmp(&a.created_at.unwrap_or(0)),
            VaultSortMode::Oldest => a.created_at.unwrap_or(0).cmp(&b.created_at.unwrap_or(0)),
            VaultSortMode::HostnameAsc => a
                .hostname
                .to_ascii_lowercase()
                .cmp(&b.hostname.to_ascii_lowercase()),
        }
    });

    out
}

/// Returns true if the host represents a built-in SSH-capable transport.
pub fn is_ssh_protocol(protocol: Option<&HostProtocol>) -> bool {
    matches!(
        protocol,
        None | Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh))
    )
}

#[cfg(test)]
#[path = "host_tree_tests.rs"]
mod tests;
