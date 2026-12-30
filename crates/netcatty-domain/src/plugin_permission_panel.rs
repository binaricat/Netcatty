//! Host-only plugin permission snapshot (`components/settings/tabs/PluginPermissionPanel.tsx`).
//!
//! Plugin views cannot read or change this record. A mode edit must name the
//! revision the host last showed. Revocation clears grants and writes an audit
//! line. The snapshot only returns the fields the settings panel displays.
//! Audit history is strictly bounded to the latest 100 entries per plugin and
//! serializes cleanly for disk persistence.

mod runtime;
#[cfg(test)]
mod tests;
pub use runtime::{Access, declared_permissions};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const AUDIT_LIMIT: usize = 100;
const AUDIT_ACTIONS: &[&str] = &[
    "completed",
    "cancelled",
    "preview-confirmed",
    "share-confirmed",
    "copy-confirmed",
    "draft-reviewed",
    "action-confirmed",
    "action-claimed",
    "allowed",
    "denied",
    "asked",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionPolicy {
    pub permission: String,
    pub mode: String,
    pub resources: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionGrantView {
    pub permission: String,
    pub resource: String,
    pub resource_kind: String,
    pub scope: String,
    pub session_id: Option<String>,
    pub granted_at: i64,
    pub matches_current_activation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionAuditView {
    pub event: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionSnapshot {
    pub policies: Vec<PermissionPolicy>,
    pub grants: Vec<PermissionGrantView>,
    pub audit: Vec<PermissionAuditView>,
    pub policy_revision: String,
}

#[derive(Clone, Debug)]
struct StoredGrant {
    permission: String,
    resource: String,
    resource_kind: String,
    scope: String,
    session_id: Option<String>,
    granted_at: i64,
    activation_version: Option<String>,
}

#[derive(Clone, Debug)]
struct StoredAudit {
    event: String,
    created_at: i64,
    details: Value,
}

#[derive(Clone, Debug)]
struct PluginRecord {
    revision: u64,
    policies: Vec<PermissionPolicy>,
    grants: Vec<StoredGrant>,
    audit: Vec<StoredAudit>,
    active_version: String,
    enabled: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PluginPermissionPanel {
    plugins: BTreeMap<String, PluginRecord>,
    now: i64,
}

impl PluginPermissionPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_clock(&mut self, now: i64) {
        self.now = now;
    }

    fn record_or_create(&mut self, plugin_id: &str) -> &mut PluginRecord {
        self.plugins
            .entry(plugin_id.to_owned())
            .or_insert_with(|| PluginRecord {
                revision: 1,
                policies: Vec::new(),
                grants: Vec::new(),
                audit: Vec::new(),
                active_version: String::new(),
                enabled: false,
            })
    }

    /// Declare the permissions a package asked for. Existing modes and audit log are kept.
    pub fn sync_package(
        &mut self,
        plugin_id: &str,
        version: &str,
        enabled: bool,
        permissions: &[String],
    ) {
        let record = self
            .plugins
            .entry(plugin_id.to_owned())
            .or_insert_with(|| PluginRecord {
                revision: 1,
                policies: Vec::new(),
                grants: Vec::new(),
                audit: Vec::new(),
                active_version: version.to_owned(),
                enabled,
            });
        record.active_version = version.to_owned();
        record.enabled = enabled;
        let previous: BTreeMap<_, _> = record
            .policies
            .iter()
            .map(|policy| (policy.permission.clone(), policy.mode.clone()))
            .collect();
        record.policies = permissions
            .iter()
            .map(|permission| PermissionPolicy {
                permission: permission.clone(),
                mode: previous
                    .get(permission)
                    .cloned()
                    .unwrap_or_else(|| "ask".into()),
                resources: vec![permission.clone()],
            })
            .collect();
    }

    pub fn grant(
        &mut self,
        plugin_id: &str,
        permission: &str,
        resource: &str,
        scope: &str,
        session_id: Option<String>,
        version: Option<String>,
    ) {
        let Some(record) = self.plugins.get_mut(plugin_id) else {
            return;
        };
        // Network sessions used to have a separate 256-entry broker cache.
        // Keep a single bounded record even if several requests were queued
        // before the user remembered the same destination.
        if scope == "session" && matches!(permission, "network" | "network.stream") {
            record.grants.retain(|g| {
                g.scope != scope || g.permission != permission || g.resource != resource
            });
            let mut network = record.grants.iter().enumerate().filter(|(_, g)| {
                g.scope == "session" && matches!(g.permission.as_str(), "network" | "network.stream")
            });
            if let Some((oldest, _)) = network.next() {
                if network.count() >= 255 {
                    record.grants.remove(oldest);
                }
            }
        }
        record.grants.push(StoredGrant {
            permission: permission.to_owned(),
            resource: resource.to_owned(),
            resource_kind: "resource".into(),
            scope: scope.to_owned(),
            session_id,
            granted_at: self.now,
            activation_version: version,
        });
        self.push_audit(
            plugin_id,
            "grant",
            json!({ "permission": permission, "scope": scope }),
        );
    }

    /// Record a host-observed security audit event, trimming history to latest 100 entries.
    pub fn record_audit(&mut self, plugin_id: &str, event: &str, details: Value) {
        let now = self.now;
        let record = self.record_or_create(plugin_id);
        push_bounded_audit(&mut record.audit, StoredAudit {
            event: event.to_owned(),
            created_at: now,
            details,
        });
    }

    pub fn snapshot(
        &self,
        plugin_id: &str,
        runtime_version: Option<&str>,
    ) -> Result<PermissionSnapshot, String> {
        let record = self
            .plugins
            .get(plugin_id)
            .ok_or_else(|| "Plugin permissions are unavailable".to_owned())?;
        let active = record.enabled && runtime_version == Some(record.active_version.as_str());
        let mut grants = Vec::new();
        for scope in ["always", "application", "session"] {
            for grant in record.grants.iter().filter(|grant| grant.scope == scope) {
                grants.push(PermissionGrantView {
                    permission: grant.permission.clone(),
                    resource: grant.resource.clone(),
                    resource_kind: grant.resource_kind.clone(),
                    scope: grant.scope.clone(),
                    session_id: grant.session_id.clone(),
                    granted_at: grant.granted_at,
                    matches_current_activation: active
                        && grant.activation_version.as_deref()
                            == Some(record.active_version.as_str()),
                });
            }
        }
        let audit = record
            .audit
            .iter()
            .rev()
            .take(AUDIT_LIMIT)
            .map(project_audit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        Ok(PermissionSnapshot {
            policies: record.policies.clone(),
            grants,
            audit,
            policy_revision: record.revision.to_string(),
        })
    }

    pub fn set_mode(
        &mut self,
        plugin_id: &str,
        permission: &str,
        mode: &str,
        revision: &str,
    ) -> Result<(), String> {
        if !matches!(mode, "allow" | "ask" | "deny") {
            return Err("Plugin permissions are unavailable".into());
        }
        let record = self
            .plugins
            .get_mut(plugin_id)
            .ok_or_else(|| "Plugin permissions are unavailable".to_owned())?;
        if revision != record.revision.to_string() {
            return Err("Plugin permissions changed; refresh before editing".into());
        }
        let policy = record
            .policies
            .iter_mut()
            .find(|policy| policy.permission == permission)
            .ok_or_else(|| "Plugin permissions are unavailable".to_owned())?;
        policy.mode = mode.to_owned();
        record.revision += 1;
        let created_at = self.now;
        push_bounded_audit(
            &mut record.audit,
            StoredAudit {
                event: "mode".into(),
                created_at,
                details: json!({ "permission": permission, "mode": mode }),
            },
        );
        Ok(())
    }

    pub fn revoke(&mut self, plugin_id: &str) -> Result<(), String> {
        let record = self
            .plugins
            .get_mut(plugin_id)
            .ok_or_else(|| "Plugin permissions are unavailable".to_owned())?;
        record.grants.clear();
        record.revision += 1;
        push_bounded_audit(
            &mut record.audit,
            StoredAudit {
                event: "revoke".into(),
                created_at: self.now,
                details: json!({}),
            },
        );
        Ok(())
    }

    /// Export projected (sanitized, <= 100 entries) audit records for persistence.
    pub fn export_audit(&self, plugin_id: &str) -> Vec<PermissionAuditView> {
        let Some(record) = self.plugins.get(plugin_id) else {
            return Vec::new();
        };
        record
            .audit
            .iter()
            .rev()
            .take(AUDIT_LIMIT)
            .map(project_audit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    /// Restore persisted audit entries (clamped to latest 100 entries).
    pub fn restore_audit(&mut self, plugin_id: &str, entries: Vec<PermissionAuditView>) {
        let record = self.record_or_create(plugin_id);
        let skip = entries.len().saturating_sub(AUDIT_LIMIT);
        let restored: Vec<StoredAudit> = entries
            .into_iter()
            .skip(skip)
            .map(|entry| {
                let mut details = serde_json::Map::new();
                if let Some(p) = entry.permission {
                    details.insert("permission".into(), Value::String(p));
                }
                if let Some(s) = entry.scope {
                    details.insert("scope".into(), Value::String(s));
                }
                if let Some(m) = entry.mode {
                    details.insert("mode".into(), Value::String(m));
                }
                if let Some(a) = entry.action {
                    details.insert("action".into(), Value::String(a));
                }
                StoredAudit {
                    event: entry.event,
                    created_at: entry.created_at,
                    details: Value::Object(details),
                }
            })
            .collect();
        record.audit = restored;
    }

    /// Serialize the latest 100 sanitized audit entries for `plugin_id` to JSON.
    pub fn audit_file_json(&self, plugin_id: &str) -> Result<String, String> {
        let entries = self.export_audit(plugin_id);
        serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())
    }

    /// Deserialize persisted JSON audit entries and load them into `plugin_id`.
    pub fn load_audit_file_json(&mut self, plugin_id: &str, raw: &str) -> Result<usize, String> {
        let entries: Vec<PermissionAuditView> =
            serde_json::from_str(raw).map_err(|e| e.to_string())?;
        let kept = entries.len().min(AUDIT_LIMIT);
        self.restore_audit(plugin_id, entries);
        Ok(kept)
    }

    pub(crate) fn push_audit(&mut self, plugin_id: &str, event: &str, details: Value) {
        if let Some(record) = self.plugins.get_mut(plugin_id) {
            push_bounded_audit(
                &mut record.audit,
                StoredAudit {
                    event: event.into(),
                    created_at: self.now,
                    details,
                },
            );
        }
    }
}

fn push_bounded_audit(audit: &mut Vec<StoredAudit>, entry: StoredAudit) {
    audit.push(entry);
    if audit.len() > AUDIT_LIMIT {
        let overflow = audit.len() - AUDIT_LIMIT;
        audit.drain(0..overflow);
    }
}

fn project_audit(entry: &StoredAudit) -> PermissionAuditView {
    let details = entry.details.as_object();
    let text = |key: &str| {
        details
            .and_then(|d| d.get(key))
            .and_then(|v| v.as_str())
            .map(str::to_owned)
    };
    let mode = text("mode").filter(|mode| matches!(mode.as_str(), "allow" | "ask" | "deny"));
    let action = text("action").filter(|action| AUDIT_ACTIONS.contains(&action.as_str()));
    PermissionAuditView {
        event: entry.event.clone(),
        created_at: entry.created_at,
        permission: text("permission"),
        scope: text("scope"),
        mode,
        action,
    }
}
