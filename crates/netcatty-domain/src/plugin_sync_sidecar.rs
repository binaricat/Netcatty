//! Pure helpers for plugin cloud-sync sidecars.
//!
//! Direct port of `../netcatty/domain/pluginSyncSidecar.ts`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::TimestampMs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginSyncSidecarKind {
    Settings,
    AccountBaseline,
    CrdtBaseline,
}

impl PluginSyncSidecarKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::AccountBaseline => "account_baseline",
            Self::CrdtBaseline => "crdt_baseline",
        }
    }
}

pub fn is_plugin_sync_sidecar_kind(value: &str) -> bool {
    matches!(value, "settings" | "account_baseline" | "crdt_baseline")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingFieldDescriptor {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingValueRecord {
    pub plugin_id: String,
    pub setting_id: String,
    pub scope: String,
    pub scope_id: String,
    pub value: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSyncSidecarEntry {
    pub plugin_id: String,
    pub kind: PluginSyncSidecarKind,
    pub key: String,
    pub value: Value,
    pub updated_at: TimestampMs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSyncSidecarBundle {
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<PluginSyncSidecarEntry>,
}

impl Default for PluginSyncSidecarBundle {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginSidecarMergeStrategy {
    #[default]
    Smart,
    PreferCloud,
    PreferLocal,
}

/// Returns true when a setting field may enter cloud sync sidecars.
/// Secrets always fail closed even if a descriptor incorrectly sets `sync: true`.
pub fn is_cloud_syncable_plugin_setting(secret: Option<bool>, sync: Option<bool>) -> bool {
    if secret == Some(true) {
        return false;
    }
    sync == Some(true)
}

fn settings_sidecar_key(setting_id: &str, scope: &str, scope_id: &str) -> String {
    format!("{setting_id}\0{scope}\0{scope_id}")
}

fn sort_sidecar_entries(entries: &mut [PluginSyncSidecarEntry]) {
    entries.sort_by(|a, b| {
        a.plugin_id
            .cmp(&b.plugin_id)
            .then_with(|| a.kind.as_str().cmp(b.kind.as_str()))
            .then_with(|| a.key.cmp(&b.key))
    });
}

/// Build the version-1 sidecar bundle for the encrypted cloud payload.
pub fn collect_plugin_sync_sidecars(
    declared_settings_by_plugin: &BTreeMap<String, Vec<PluginSettingFieldDescriptor>>,
    stored_settings: &[PluginSettingValueRecord],
    existing_sidecars: &[PluginSyncSidecarEntry],
    now: TimestampMs,
) -> PluginSyncSidecarBundle {
    let mut entries: Vec<PluginSyncSidecarEntry> = Vec::new();
    let mut settings_index: BTreeMap<String, PluginSyncSidecarEntry> = BTreeMap::new();

    for existing in existing_sidecars {
        let updated_at = if existing.updated_at == 0 {
            now
        } else {
            existing.updated_at
        };
        if existing.kind != PluginSyncSidecarKind::Settings {
            entries.push(PluginSyncSidecarEntry {
                plugin_id: existing.plugin_id.clone(),
                kind: existing.kind,
                key: existing.key.clone(),
                value: existing.value.clone(),
                updated_at,
            });
            continue;
        }
        let copy = PluginSyncSidecarEntry {
            plugin_id: existing.plugin_id.clone(),
            kind: PluginSyncSidecarKind::Settings,
            key: existing.key.clone(),
            value: existing.value.clone(),
            updated_at,
        };
        let map_key = format!("{}\0{}", copy.plugin_id, copy.key);
        settings_index.insert(map_key, copy);
    }

    for stored in stored_settings {
        let Some(declared) = declared_settings_by_plugin.get(&stored.plugin_id) else {
            continue;
        };
        let Some(field) = declared.iter().find(|entry| entry.id == stored.setting_id) else {
            continue;
        };
        if !is_cloud_syncable_plugin_setting(field.secret, field.sync) {
            continue;
        }
        let key = settings_sidecar_key(&stored.setting_id, &stored.scope, &stored.scope_id);
        let updated_at = stored.updated_at.filter(|&ts| ts != 0).unwrap_or(now);
        let entry = PluginSyncSidecarEntry {
            plugin_id: stored.plugin_id.clone(),
            kind: PluginSyncSidecarKind::Settings,
            key,
            value: stored.value.clone(),
            updated_at,
        };
        let map_key = format!("{}\0{}", entry.plugin_id, entry.key);
        let should_replace = match settings_index.get(&map_key) {
            None => true,
            Some(prev) => entry.updated_at >= prev.updated_at,
        };
        if should_replace {
            settings_index.insert(map_key, entry);
        }
    }

    entries.extend(settings_index.into_values());
    sort_sidecar_entries(&mut entries);

    PluginSyncSidecarBundle {
        version: 1,
        entries,
    }
}

/// Three-way merge for plugin sync sidecars.
pub fn merge_plugin_sync_sidecars_three_way(
    base: &[PluginSyncSidecarEntry],
    local: &[PluginSyncSidecarEntry],
    remote: &[PluginSyncSidecarEntry],
    strategy: PluginSidecarMergeStrategy,
) -> Vec<PluginSyncSidecarEntry> {
    let key_of = |e: &PluginSyncSidecarEntry| format!("{}\0{}\0{}", e.plugin_id, e.kind.as_str(), e.key);
    let to_map = |items: &[PluginSyncSidecarEntry]| -> BTreeMap<String, PluginSyncSidecarEntry> {
        let mut map = BTreeMap::new();
        for e in items {
            map.insert(key_of(e), e.clone());
        }
        map
    };

    let base_map = to_map(base);
    let local_map = to_map(local);
    let remote_map = to_map(remote);

    let mut all_keys = BTreeSet::new();
    for k in base_map.keys().chain(local_map.keys()).chain(remote_map.keys()) {
        all_keys.insert(k.clone());
    }

    let mut out = Vec::new();
    for map_key in all_keys {
        let b = base_map.get(&map_key);
        let l = local_map.get(&map_key);
        let r = remote_map.get(&map_key);
        let Some(kind) = l.or(r).or(b).map(|e| e.kind) else {
            continue;
        };

        if kind != PluginSyncSidecarKind::Settings {
            match (l, r) {
                (Some(l), Some(r)) => match strategy {
                    PluginSidecarMergeStrategy::PreferCloud => out.push(r.clone()),
                    PluginSidecarMergeStrategy::PreferLocal => out.push(l.clone()),
                    PluginSidecarMergeStrategy::Smart => {
                        if l.updated_at >= r.updated_at {
                            out.push(l.clone());
                        } else {
                            out.push(r.clone());
                        }
                    }
                },
                (Some(l), None) => out.push(l.clone()),
                (None, Some(r)) => out.push(r.clone()),
                (None, None) => {}
            }
            continue;
        }

        // Settings three-way
        match (b, l, r) {
            // base+remote, not local -> local deleted
            (Some(b), None, Some(r)) => {
                if strategy == PluginSidecarMergeStrategy::PreferLocal {
                    continue;
                }
                if strategy == PluginSidecarMergeStrategy::PreferCloud || r.updated_at > b.updated_at
                {
                    out.push(r.clone());
                }
            }
            // base+local, not remote -> remote deleted
            (Some(b), Some(l), None) => {
                if strategy == PluginSidecarMergeStrategy::PreferCloud {
                    continue;
                }
                if strategy == PluginSidecarMergeStrategy::PreferLocal || l.updated_at > b.updated_at
                {
                    out.push(l.clone());
                }
            }
            // both deleted
            (Some(_), None, None) => {}
            // only local addition
            (None, Some(l), None) => out.push(l.clone()),
            // only remote addition
            (None, None, Some(r)) => out.push(r.clone()),
            // both present
            (_, Some(l), Some(r)) => match strategy {
                PluginSidecarMergeStrategy::PreferCloud => out.push(r.clone()),
                PluginSidecarMergeStrategy::PreferLocal => out.push(l.clone()),
                PluginSidecarMergeStrategy::Smart => {
                    if l.updated_at != r.updated_at {
                        if l.updated_at > r.updated_at {
                            out.push(l.clone());
                        } else {
                            out.push(r.clone());
                        }
                    } else {
                        let l_tie = serde_json::to_string(&l.value).unwrap_or_default();
                        let r_tie = serde_json::to_string(&r.value).unwrap_or_default();
                        if l_tie >= r_tie {
                            out.push(l.clone());
                        } else {
                            out.push(r.clone());
                        }
                    }
                }
            },
            (None, None, None) => {}
        }
    }

    sort_sidecar_entries(&mut out);
    out
}

/// Merge a remote sidecar bundle into local non-cascade rows without dropping missing-plugin baselines.
pub fn merge_plugin_sync_sidecars(
    local: &[PluginSyncSidecarEntry],
    remote: Option<&PluginSyncSidecarBundle>,
    declared_settings_by_plugin: Option<&BTreeMap<String, Vec<PluginSettingFieldDescriptor>>>,
) -> Vec<PluginSyncSidecarEntry> {
    let mut merged: BTreeMap<String, PluginSyncSidecarEntry> = BTreeMap::new();
    for entry in local {
        let map_key = format!("{}\0{}\0{}", entry.plugin_id, entry.kind.as_str(), entry.key);
        merged.insert(map_key, entry.clone());
    }

    if let Some(bundle) = remote {
        for raw in &bundle.entries {
            if raw.kind == PluginSyncSidecarKind::Settings {
                if let Some(declared_map) = declared_settings_by_plugin {
                    if let Some(declared) = declared_map.get(&raw.plugin_id) {
                        let setting_id = raw.key.split('\0').next().unwrap_or("");
                        if let Some(field) = declared.iter().find(|e| e.id == setting_id) {
                            if !is_cloud_syncable_plugin_setting(field.secret, field.sync) {
                                continue;
                            }
                        }
                    }
                }
            }
            let map_key = format!("{}\0{}\0{}", raw.plugin_id, raw.kind.as_str(), raw.key);
            let should_replace = match merged.get(&map_key) {
                None => true,
                Some(prev) => raw.updated_at >= prev.updated_at,
            };
            if should_replace {
                merged.insert(map_key, raw.clone());
            }
        }
    }

    let mut out: Vec<PluginSyncSidecarEntry> = merged.into_values().collect();
    sort_sidecar_entries(&mut out);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSettingsSidecarKey {
    pub setting_id: String,
    pub scope: String,
    pub scope_id: String,
}

/// Parse a settings sidecar key (`<settingId>\0<scope>\0<scopeId>`).
pub fn parse_settings_sidecar_key(key: &str) -> Option<ParsedSettingsSidecarKey> {
    let parts: Vec<&str> = key.split('\0').collect();
    if parts.len() != 3 {
        return None;
    }
    if parts[0].is_empty() || parts[1].is_empty() || parts[2].is_empty() {
        return None;
    }
    Some(ParsedSettingsSidecarKey {
        setting_id: parts[0].to_string(),
        scope: parts[1].to_string(),
        scope_id: parts[2].to_string(),
    })
}

/// Strip secret settings using known declarations while preserving orphaned rows for missing plugins.
pub fn exclude_secret_plugin_settings_from_sidecars(
    entries: &[PluginSyncSidecarEntry],
    declared_settings_by_plugin: &BTreeMap<String, Vec<PluginSettingFieldDescriptor>>,
) -> Vec<PluginSyncSidecarEntry> {
    entries
        .iter()
        .filter(|entry| {
            if entry.kind != PluginSyncSidecarKind::Settings {
                return true;
            }
            let Some(declared) = declared_settings_by_plugin.get(&entry.plugin_id) else {
                return true;
            };
            let Some(parsed) = parse_settings_sidecar_key(&entry.key) else {
                return false;
            };
            let Some(field) = declared.iter().find(|f| f.id == parsed.setting_id) else {
                return true;
            };
            is_cloud_syncable_plugin_setting(field.secret, field.sync)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PLUGIN_ID: &str = "com.example.sidecar";

    fn declared_map() -> BTreeMap<String, Vec<PluginSettingFieldDescriptor>> {
        BTreeMap::from([(
            PLUGIN_ID.to_string(),
            vec![
                PluginSettingFieldDescriptor {
                    id: format!("{PLUGIN_ID}.theme"),
                    sync: Some(true),
                    secret: Some(false),
                    scope: None,
                },
                PluginSettingFieldDescriptor {
                    id: format!("{PLUGIN_ID}.token"),
                    sync: Some(true),
                    secret: Some(true),
                    scope: None,
                },
                PluginSettingFieldDescriptor {
                    id: format!("{PLUGIN_ID}.localOnly"),
                    sync: Some(false),
                    secret: Some(false),
                    scope: None,
                },
            ],
        )])
    }

    #[test]
    fn rejects_secret_fields_even_when_sync_is_true() {
        assert!(!is_cloud_syncable_plugin_setting(Some(true), Some(true)));
        assert!(is_cloud_syncable_plugin_setting(Some(false), Some(true)));
        assert!(!is_cloud_syncable_plugin_setting(Some(false), Some(false)));
    }

    #[test]
    fn collects_only_non_secret_syncable_settings_and_parses_key() {
        let bundle = collect_plugin_sync_sidecars(
            &declared_map(),
            &[
                PluginSettingValueRecord {
                    plugin_id: PLUGIN_ID.into(),
                    setting_id: format!("{PLUGIN_ID}.theme"),
                    scope: "application".into(),
                    scope_id: "application".into(),
                    value: json!("dark"),
                    updated_at: Some(10),
                },
                PluginSettingValueRecord {
                    plugin_id: PLUGIN_ID.into(),
                    setting_id: format!("{PLUGIN_ID}.token"),
                    scope: "application".into(),
                    scope_id: "application".into(),
                    value: json!("should-not-sync"),
                    updated_at: Some(10),
                },
                PluginSettingValueRecord {
                    plugin_id: PLUGIN_ID.into(),
                    setting_id: format!("{PLUGIN_ID}.localOnly"),
                    scope: "application".into(),
                    scope_id: "application".into(),
                    value: json!(true),
                    updated_at: Some(10),
                },
            ],
            &[],
            20,
        );
        assert_eq!(bundle.version, 1);
        assert_eq!(bundle.entries.len(), 1);
        assert_eq!(bundle.entries[0].kind, PluginSyncSidecarKind::Settings);
        assert_eq!(bundle.entries[0].value, json!("dark"));
        assert_eq!(
            parse_settings_sidecar_key(&bundle.entries[0].key),
            Some(ParsedSettingsSidecarKey {
                setting_id: format!("{PLUGIN_ID}.theme"),
                scope: "application".into(),
                scope_id: "application".into(),
            })
        );
    }

    #[test]
    fn preserves_missing_plugin_baselines_and_prefers_newer_retained_sidecars() {
        let existing = vec![
            PluginSyncSidecarEntry {
                plugin_id: "com.missing.plugin".into(),
                kind: PluginSyncSidecarKind::AccountBaseline,
                key: "account".into(),
                value: json!({"accountId": "acct-1"}),
                updated_at: 5,
            },
            PluginSyncSidecarEntry {
                plugin_id: "com.missing.plugin".into(),
                kind: PluginSyncSidecarKind::CrdtBaseline,
                key: "replica".into(),
                value: json!({"clock": 3}),
                updated_at: 5,
            },
            PluginSyncSidecarEntry {
                plugin_id: "com.missing.plugin".into(),
                kind: PluginSyncSidecarKind::Settings,
                key: "com.missing.plugin.theme\0application\0application".into(),
                value: json!("light"),
                updated_at: 5,
            },
        ];
        let bundle = collect_plugin_sync_sidecars(&BTreeMap::new(), &[], &existing, 100);
        assert_eq!(bundle.entries.len(), 3);

        let retained_newer = collect_plugin_sync_sidecars(
            &declared_map(),
            &[PluginSettingValueRecord {
                plugin_id: PLUGIN_ID.into(),
                setting_id: format!("{PLUGIN_ID}.theme"),
                scope: "application".into(),
                scope_id: "application".into(),
                value: json!("local-old"),
                updated_at: Some(100),
            }],
            &[PluginSyncSidecarEntry {
                plugin_id: PLUGIN_ID.into(),
                kind: PluginSyncSidecarKind::Settings,
                key: format!("{PLUGIN_ID}.theme\0application\0application"),
                value: json!("remote-new"),
                updated_at: 200,
            }],
            300,
        );
        assert_eq!(retained_newer.entries[0].value, json!("remote-new"));
        assert_eq!(retained_newer.entries[0].updated_at, 200);
    }

    #[test]
    fn three_way_merge_propagates_resets_keeps_newer_edits_and_preserves_orphans() {
        let entry = PluginSyncSidecarEntry {
            plugin_id: PLUGIN_ID.into(),
            kind: PluginSyncSidecarKind::Settings,
            key: format!("{PLUGIN_ID}.theme\0application\0application"),
            value: json!("dark"),
            updated_at: 10,
        };
        let deleted = merge_plugin_sync_sidecars_three_way(
            &[entry.clone()],
            &[],
            &[entry.clone()],
            PluginSidecarMergeStrategy::Smart,
        );
        assert!(deleted.is_empty());

        let mut remote_newer = entry.clone();
        remote_newer.value = json!("light");
        remote_newer.updated_at = 20;
        let kept_newer = merge_plugin_sync_sidecars_three_way(
            &[entry.clone()],
            &[],
            &[remote_newer],
            PluginSidecarMergeStrategy::Smart,
        );
        assert_eq!(kept_newer.len(), 1);
        assert_eq!(kept_newer[0].value, json!("light"));

        let local_only = PluginSyncSidecarEntry {
            plugin_id: PLUGIN_ID.into(),
            kind: PluginSyncSidecarKind::Settings,
            key: format!("{PLUGIN_ID}.theme\0application\0application"),
            value: json!("local-new"),
            updated_at: 50,
        };
        let baseline = PluginSyncSidecarEntry {
            plugin_id: PLUGIN_ID.into(),
            kind: PluginSyncSidecarKind::AccountBaseline,
            key: "account".into(),
            value: json!({"id": "local-acct"}),
            updated_at: 40,
        };
        let remote_baseline = PluginSyncSidecarEntry {
            plugin_id: PLUGIN_ID.into(),
            kind: PluginSyncSidecarKind::CrdtBaseline,
            key: "crdt".into(),
            value: json!({"clock": 1}),
            updated_at: 30,
        };
        let prefer_cloud = merge_plugin_sync_sidecars_three_way(
            &[],
            &[local_only.clone(), baseline.clone()],
            &[remote_baseline.clone()],
            PluginSidecarMergeStrategy::PreferCloud,
        );
        assert_eq!(prefer_cloud.len(), 3);
    }

    #[test]
    fn merge_and_exclude_secret_settings_honor_declarations() {
        let local = vec![PluginSyncSidecarEntry {
            plugin_id: "com.local.only".into(),
            kind: PluginSyncSidecarKind::AccountBaseline,
            key: "account".into(),
            value: json!({"id": "local"}),
            updated_at: 1,
        }];
        let remote = PluginSyncSidecarBundle {
            version: 1,
            entries: vec![PluginSyncSidecarEntry {
                plugin_id: PLUGIN_ID.into(),
                kind: PluginSyncSidecarKind::Settings,
                key: format!("{PLUGIN_ID}.theme\0application\0application"),
                value: json!("dark"),
                updated_at: 2,
            }],
        };
        let merged = merge_plugin_sync_sidecars(&local, Some(&remote), Some(&declared_map()));
        assert_eq!(merged.len(), 2);

        let mixed = vec![
            PluginSyncSidecarEntry {
                plugin_id: PLUGIN_ID.into(),
                kind: PluginSyncSidecarKind::Settings,
                key: format!("{PLUGIN_ID}.token\0application\0application"),
                value: json!("secret"),
                updated_at: 1,
            },
            PluginSyncSidecarEntry {
                plugin_id: PLUGIN_ID.into(),
                kind: PluginSyncSidecarKind::Settings,
                key: format!("{PLUGIN_ID}.theme\0application\0application"),
                value: json!("dark"),
                updated_at: 1,
            },
        ];
        let filtered = exclude_secret_plugin_settings_from_sidecars(&mixed, &declared_map());
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].value, json!("dark"));
    }
}
