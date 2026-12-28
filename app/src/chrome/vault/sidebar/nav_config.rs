use super::*;

/// Prefix for plugin-contributed Vault navigation items (`domain/vaultNavConfig.ts:50`).
pub const PLUGIN_VAULT_NAV_PREFIX: &str = "plugin-vault:";

/// Canonical default built-in Vault nav order (`domain/vaultNavConfig.ts:52-61`).
/// Note: retired built-in `"monitor"` is intentionally excluded (`VaultNavSidebar.test.tsx:358-364`).
pub const DEFAULT_BUILTIN_VAULT_NAV_ORDER: &[&str] = &[
    "hosts",
    "keys",
    "proxies",
    "port",
    "snippets",
    "notes",
    "knownhosts",
    "logs",
];

/// Sections that cannot be hidden so the user can never lock themselves out (`domain/vaultNavConfig.ts:64`).
pub const LOCKED_VAULT_NAV_IDS: &[&str] = &["hosts"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultNavDropPosition {
    Before,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultNavMoveDirection {
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultNavConfig {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
}

impl Default for VaultNavConfig {
    fn default() -> Self {
        create_default_vault_nav_config(&[])
    }
}

#[derive(Debug, Clone, Default)]
pub struct ReconcileVaultNavOptions<'a> {
    pub prune_missing_plugins: Option<bool>,
    pub installed_plugin_ids: &'a [String],
    pub plugin_owner_by_nav_id: Option<&'a HashMap<String, String>>,
}

pub fn is_builtin_vault_nav_id(value: &str) -> bool {
    DEFAULT_BUILTIN_VAULT_NAV_ORDER.contains(&value)
}

pub fn is_plugin_vault_nav_id(value: &str) -> bool {
    value.starts_with(PLUGIN_VAULT_NAV_PREFIX) && value.len() > PLUGIN_VAULT_NAV_PREFIX.len()
}

pub fn is_valid_vault_nav_item_id(value: &str) -> bool {
    is_builtin_vault_nav_id(value) || is_plugin_vault_nav_id(value)
}

pub fn is_locked_vault_nav_id(id: &str) -> bool {
    LOCKED_VAULT_NAV_IDS.contains(&id)
}

pub fn builtin_section_from_id(id: &str) -> Option<VaultNavSection> {
    VaultNavSection::ALL
        .iter()
        .copied()
        .find(|s| s.id() == id)
}

pub(super) fn dedupe_plugin_ids(active_plugin_ids: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for id in active_plugin_ids {
        if !is_plugin_vault_nav_id(id) || !seen.insert(id.clone()) {
            continue;
        }
        result.push(id.clone());
    }
    result
}

pub(super) fn is_owned_by_installed_plugin(
    nav_id: &str,
    installed_set: &HashSet<&str>,
    owner_map: Option<&HashMap<String, String>>,
) -> bool {
    if installed_set.is_empty() {
        return false;
    }
    if let Some(known_owner) = owner_map.and_then(|m| m.get(nav_id)) {
        if !known_owner.is_empty() {
            return installed_set.contains(known_owner.as_str());
        }
    }
    let view_id = &nav_id[PLUGIN_VAULT_NAV_PREFIX.len()..];
    for plugin_id in installed_set {
        if view_id.starts_with(&format!("{plugin_id}.")) {
            return true;
        }
    }
    false
}

pub fn create_default_vault_nav_config(active_plugin_ids: &[String]) -> VaultNavConfig {
    let mut order: Vec<String> = DEFAULT_BUILTIN_VAULT_NAV_ORDER
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    order.extend(dedupe_plugin_ids(active_plugin_ids));
    VaultNavConfig {
        order,
        hidden: Vec::new(),
    }
}

pub(super) fn is_active_nav_item(id: &str, active_plugin_set: Option<&HashSet<String>>) -> bool {
    if is_builtin_vault_nav_id(id) {
        return true;
    }
    match active_plugin_set {
        None => true,
        Some(set) => set.contains(id),
    }
}

pub(super) fn ensure_at_least_one_visible(
    order: &[String],
    hidden: &[String],
    active_plugin_set: Option<&HashSet<String>>,
) -> Vec<String> {
    let mut hidden_set: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    for locked in LOCKED_VAULT_NAV_IDS {
        hidden_set.remove(locked);
    }

    let has_visible_active = order
        .iter()
        .any(|id| is_active_nav_item(id, active_plugin_set) && !hidden_set.contains(id.as_str()));
    if !has_visible_active {
        let restore = order
            .iter()
            .find(|id| is_active_nav_item(id, active_plugin_set) && is_locked_vault_nav_id(id))
            .or_else(|| order.iter().find(|id| is_active_nav_item(id, active_plugin_set)))
            .map(String::as_str)
            .unwrap_or(DEFAULT_BUILTIN_VAULT_NAV_ORDER[0]);
        hidden_set.remove(restore);
    }

    order
        .iter()
        .filter(|id| hidden_set.contains(id.as_str()))
        .cloned()
        .collect()
}

pub fn normalize_vault_nav_config(
    raw_order: &[String],
    raw_hidden: &[String],
    active_plugin_ids: &[String],
    options: &ReconcileVaultNavOptions<'_>,
) -> VaultNavConfig {
    let prune_missing_plugins = options.prune_missing_plugins.unwrap_or(true);
    let plugins = dedupe_plugin_ids(active_plugin_ids);
    let active_plugin_set: HashSet<String> = plugins.iter().cloned().collect();
    let installed_set: HashSet<&str> = options
        .installed_plugin_ids
        .iter()
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .collect();

    let mut seen_order = HashSet::new();
    let mut order = Vec::new();
    for candidate in raw_order {
        if !is_valid_vault_nav_item_id(candidate) || seen_order.contains(candidate) {
            continue;
        }
        if is_plugin_vault_nav_id(candidate)
            && prune_missing_plugins
            && !active_plugin_set.contains(candidate)
            && !is_owned_by_installed_plugin(
                candidate,
                &installed_set,
                options.plugin_owner_by_nav_id,
            )
        {
            continue;
        }
        seen_order.insert(candidate.clone());
        order.push(candidate.clone());
    }

    for &builtin_id in DEFAULT_BUILTIN_VAULT_NAV_ORDER {
        if !seen_order.contains(builtin_id) {
            seen_order.insert(builtin_id.to_string());
            order.push(builtin_id.to_string());
        }
    }

    let mut newly_installed = HashSet::new();
    for plugin_id in &plugins {
        if !seen_order.contains(plugin_id) {
            seen_order.insert(plugin_id.clone());
            order.push(plugin_id.clone());
            newly_installed.insert(plugin_id.clone());
        }
    }

    let order_set: HashSet<&str> = order.iter().map(String::as_str).collect();
    let mut hidden_candidates = Vec::new();
    let mut seen_hidden = HashSet::new();
    for candidate in raw_hidden {
        if !is_valid_vault_nav_item_id(candidate)
            || !order_set.contains(candidate.as_str())
            || !seen_hidden.insert(candidate.clone())
            || is_locked_vault_nav_id(candidate)
            || newly_installed.contains(candidate)
        {
            continue;
        }
        hidden_candidates.push(candidate.clone());
    }

    let hidden = ensure_at_least_one_visible(&order, &hidden_candidates, Some(&active_plugin_set));
    VaultNavConfig { order, hidden }
}

pub fn reconcile_vault_nav_config(
    config: &VaultNavConfig,
    active_plugin_ids: &[String],
    options: &ReconcileVaultNavOptions<'_>,
) -> VaultNavConfig {
    normalize_vault_nav_config(&config.order, &config.hidden, active_plugin_ids, options)
}

pub fn get_visible_vault_nav_ids(
    config: &VaultNavConfig,
    active_plugin_ids: &[String],
) -> Vec<String> {
    let active_set: HashSet<String> = dedupe_plugin_ids(active_plugin_ids).into_iter().collect();
    let hidden_set: HashSet<&str> = config.hidden.iter().map(String::as_str).collect();
    config
        .order
        .iter()
        .filter(|id| is_active_nav_item(id, Some(&active_set)) && !hidden_set.contains(id.as_str()))
        .cloned()
        .collect()
}

pub fn get_manageable_vault_nav_ids(
    config: &VaultNavConfig,
    active_plugin_ids: &[String],
) -> Vec<String> {
    let active_set: HashSet<String> = dedupe_plugin_ids(active_plugin_ids).into_iter().collect();
    config
        .order
        .iter()
        .filter(|id| is_active_nav_item(id, Some(&active_set)))
        .cloned()
        .collect()
}

pub fn can_hide_vault_nav_item(
    config: &VaultNavConfig,
    id: &str,
    active_plugin_ids: &[String],
) -> bool {
    if is_locked_vault_nav_id(id) {
        return false;
    }
    let visible = get_visible_vault_nav_ids(config, active_plugin_ids);
    if !visible.iter().any(|v| v == id) {
        return true;
    }
    visible.len() > 1
}

pub fn set_vault_nav_item_visibility(
    config: &VaultNavConfig,
    id: &str,
    visible: bool,
    active_plugin_ids: &[String],
) -> VaultNavConfig {
    if !config.order.iter().any(|item| item == id) {
        return config.clone();
    }
    let mut hidden_set: HashSet<String> = config.hidden.iter().cloned().collect();

    if visible {
        if !hidden_set.remove(id) {
            return config.clone();
        }
        return VaultNavConfig {
            order: config.order.clone(),
            hidden: config
                .order
                .iter()
                .filter(|item_id| hidden_set.contains(*item_id))
                .cloned()
                .collect(),
        };
    }

    if !can_hide_vault_nav_item(config, id, active_plugin_ids) {
        return config.clone();
    }
    if !hidden_set.insert(id.to_string()) {
        return config.clone();
    }

    let active_set: HashSet<String> = dedupe_plugin_ids(active_plugin_ids).into_iter().collect();
    let hidden_vec: Vec<String> = hidden_set.into_iter().collect();
    VaultNavConfig {
        order: config.order.clone(),
        hidden: ensure_at_least_one_visible(&config.order, &hidden_vec, Some(&active_set)),
    }
}

#[cfg(test)]
pub fn toggle_vault_nav_item_visibility(
    config: &VaultNavConfig,
    id: &str,
    active_plugin_ids: &[String],
) -> VaultNavConfig {
    let currently_hidden = config.hidden.iter().any(|item| item == id);
    set_vault_nav_item_visibility(config, id, currently_hidden, active_plugin_ids)
}

pub fn reorder_vault_nav_items(
    config: &VaultNavConfig,
    dragged_id: &str,
    target_id: &str,
    position: VaultNavDropPosition,
) -> VaultNavConfig {
    if dragged_id == target_id {
        return config.clone();
    }
    if !config.order.iter().any(|id| id == dragged_id)
        || !config.order.iter().any(|id| id == target_id)
    {
        return config.clone();
    }

    let mut without_dragged: Vec<String> = config
        .order
        .iter()
        .filter(|id| id.as_str() != dragged_id)
        .cloned()
        .collect();
    let Some(target_idx) = without_dragged.iter().position(|id| id == target_id) else {
        return config.clone();
    };
    let insert_idx = match position {
        VaultNavDropPosition::Before => target_idx,
        VaultNavDropPosition::After => target_idx + 1,
    };
    without_dragged.insert(insert_idx, dragged_id.to_string());

    if without_dragged == config.order {
        return config.clone();
    }

    let hidden_set: HashSet<&str> = config.hidden.iter().map(String::as_str).collect();
    let hidden = without_dragged
        .iter()
        .filter(|id| hidden_set.contains(id.as_str()))
        .cloned()
        .collect();
    VaultNavConfig {
        order: without_dragged,
        hidden,
    }
}

pub fn move_vault_nav_item(
    config: &VaultNavConfig,
    id: &str,
    direction: VaultNavMoveDirection,
    scope_ids: Option<&[String]>,
) -> VaultNavConfig {
    let sequence: Vec<String> = match scope_ids {
        Some(scope) => {
            let scope_set: HashSet<&str> = scope.iter().map(String::as_str).collect();
            config
                .order
                .iter()
                .filter(|c| scope_set.contains(c.as_str()))
                .cloned()
                .collect()
        }
        None => config.order.clone(),
    };
    let Some(index) = sequence.iter().position(|c| c == id) else {
        return config.clone();
    };
    let swap_index = match direction {
        VaultNavMoveDirection::Up => match index.checked_sub(1) {
            Some(i) => i,
            None => return config.clone(),
        },
        VaultNavMoveDirection::Down => {
            if index + 1 >= sequence.len() {
                return config.clone();
            }
            index + 1
        }
    };

    let a = &sequence[index];
    let b = &sequence[swap_index];
    let next_order: Vec<String> = config
        .order
        .iter()
        .map(|candidate| {
            if candidate == a {
                b.clone()
            } else if candidate == b {
                a.clone()
            } else {
                candidate.clone()
            }
        })
        .collect();
    let hidden_set: HashSet<&str> = config.hidden.iter().map(String::as_str).collect();
    let hidden = next_order
        .iter()
        .filter(|item_id| hidden_set.contains(item_id.as_str()))
        .cloned()
        .collect();
    VaultNavConfig {
        order: next_order,
        hidden,
    }
}

pub fn reset_vault_nav_config(active_plugin_ids: &[String]) -> VaultNavConfig {
    create_default_vault_nav_config(active_plugin_ids)
}

pub fn is_custom_vault_nav_config(
    config: &VaultNavConfig,
    active_plugin_ids: &[String],
) -> bool {
    let defaults = create_default_vault_nav_config(active_plugin_ids);
    let current_manageable = get_manageable_vault_nav_ids(config, active_plugin_ids);
    if current_manageable != defaults.order {
        return true;
    }
    let active_set: HashSet<&str> = current_manageable.iter().map(String::as_str).collect();
    config.hidden.iter().any(|id| active_set.contains(id.as_str()))
}

pub fn resolve_fallback_vault_section(current_section: &str, visible_ids: &[String]) -> String {
    if visible_ids.iter().any(|id| id == current_section) {
        return current_section.to_string();
    }
    visible_ids
        .first()
        .cloned()
        .unwrap_or_else(|| "hosts".to_string())
}

// ---------------------------------------------------------------------------
// Plugin View Badges (`domain/pluginViewBadge.ts` + `PluginViewBadge.tsx`)
// ---------------------------------------------------------------------------

pub use crate::chrome::plugins::{PluginViewBadgeDisplay, PluginViewBadgeTone};

pub fn format_plugin_view_badge_label(badge: Option<&PluginViewBadgeDisplay>) -> Option<String> {
    badge.and_then(crate::chrome::plugins::format_plugin_view_badge_label)
}

pub fn is_plugin_view_badge_visible(badge: Option<&PluginViewBadgeDisplay>) -> bool {
    badge.is_some_and(crate::chrome::plugins::is_plugin_view_badge_visible)
}

#[cfg(test)]
pub fn format_plugin_view_badge_aria_text(badge: Option<&PluginViewBadgeDisplay>) -> Option<String> {
    badge.and_then(crate::chrome::plugins::format_plugin_view_badge_aria_text)
}
