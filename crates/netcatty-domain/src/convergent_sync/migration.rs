//! Preview the upgrade against every connected copy before permitting any writes.
use super::{
    envelope::{self, ENTITIES, STRINGS},
    legacy,
    materialize::materialize_convergent_sync_state,
    mutations::apply_mutations,
    state::merge_convergent_sync_states,
    types::*,
};
use crate::{
    models::{SyncChangeEntityKey, SyncPayload},
    plugin_sync_sidecar::{merge_plugin_sync_sidecars, merge_plugin_sync_sidecars_three_way},
    sync::{
        MergeSyncPayloadsOptions, ShrinkFinding, detect_suspicious_shrink, merge_sync_payloads,
        summarize_sync_changes,
    },
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, ConvergentSyncInvariantError>;
const FIELD_CONFLICTS: &str = "The convergent state contains unresolved field conflicts";

pub struct ProviderCopy {
    pub provider: String,
    pub content: ProviderContent,
}

pub enum ProviderContent {
    Empty,
    Unavailable(String),
    Ready {
        schema: Option<u32>,
        device_id: String,
        updated_at: i64,
        payload: Value,
        baseline: Option<Value>,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub provider: String,
    pub schema_version: Value,
    pub status: String,
    pub entity_count: usize,
    pub has_trusted_baseline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub schema_version: u32,
    pub can_initialize: bool,
    pub entity_counts: BTreeMap<String, usize>,
    pub settings_leaf_count: usize,
    pub conflict_count: usize,
    pub conflicts: Vec<ConvergentFieldConflict>,
    pub shrink_findings: Vec<ProviderShrink>,
    pub providers: Vec<ProviderStatus>,
    pub old_client_compatibility: &'static str,
    pub blocked_reasons: Vec<String>,
}

#[derive(Clone, Serialize)]
pub struct ProviderShrink {
    pub provider: String,
    pub finding: ShrinkFinding,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub preview: Preview,
    pub state: Option<ConvergentSyncStateV2>,
    pub payload: Option<Value>,
    pub materialized_payload: Option<Value>,
}

fn parse(data: &Value) -> Result<SyncPayload> {
    serde_json::from_value(data.clone()).map_err(|e| ConvergentSyncInvariantError(e.to_string()))
}

fn counts(data: &Value) -> BTreeMap<String, usize> {
    ENTITIES
        .into_iter()
        .chain(STRINGS)
        .map(|k| {
            (
                k.into(),
                data.get(k).and_then(Value::as_array).map_or(0, Vec::len),
            )
        })
        .collect()
}

fn leaves(value: Option<&Value>, root: bool) -> usize {
    match value {
        None => 0,
        Some(Value::Object(m)) if !m.is_empty() => m.values().map(|v| leaves(Some(v), false)).sum(),
        Some(Value::Object(_)) if root => 0,
        Some(_) => 1,
    }
}

fn without_chats(raw: &Value) -> Value {
    let mut data = raw.clone();
    if let Some(m) = data.as_object_mut() {
        m.remove("aiSessions");
    }
    data
}

fn copy_chats(target: &mut Value, merged: &SyncPayload) {
    if let Some(chats) = &merged.ai_sessions {
        target["aiSessions"] = json!(chats);
    } else if let Some(m) = target.as_object_mut() {
        m.remove("aiSessions");
    }
}

struct Source<'a> {
    id: &'a str,
    device: &'a str,
    updated_at: i64,
    payload: &'a Value,
    baseline: Option<&'a Value>,
}

fn joined(
    base: Option<&Value>,
    left: &Value,
    right: &Value,
    preserve: bool,
) -> Result<crate::sync::MergeResult> {
    Ok(merge_sync_payloads(
        base.map(parse).transpose()?.as_ref(),
        &parse(left)?,
        &parse(right)?,
        MergeSyncPayloadsOptions {
            preserve_deletions: preserve,
        },
    ))
}

// Retain the winning original record shape where typed legacy records add local defaults.
fn joined_document(merged: &SyncPayload, inputs: &[&Value]) -> Result<Value> {
    let mut document =
        serde_json::to_value(merged).map_err(|e| ConvergentSyncInvariantError(e.to_string()))?;
    for collection in ENTITIES {
        let normalized: Vec<_> = inputs
            .iter()
            .filter_map(|raw| {
                let typed = serde_json::to_value(parse(raw).ok()?).ok()?;
                Some((
                    raw.get(collection)?.as_array()?,
                    typed.get(collection)?.as_array()?.clone(),
                ))
            })
            .collect();
        if let Some(rows) = document.get_mut(collection).and_then(Value::as_array_mut) {
            for row in rows {
                if let Some(original) = normalized.iter().find_map(|(originals, typed)| {
                    typed
                        .iter()
                        .position(|p| p == row)
                        .and_then(|i| originals.get(i))
                }) {
                    *row = original.clone();
                    if collection == "hosts" {
                        if let Some(host) = row.as_object_mut() {
                            host.remove("lastConnectedAt");
                        }
                    }
                }
            }
        }
    }
    Ok(document)
}

fn record_shrink(
    preview: &mut Preview,
    id: &str,
    provider: Option<&str>,
    outgoing: &Value,
    base: Option<&Value>,
    remote: Option<&Value>,
) -> Result<()> {
    let finding = detect_suspicious_shrink(
        &parse(outgoing)?,
        base.map(parse).transpose()?.as_ref(),
        remote.map(parse).transpose()?.as_ref(),
    );
    if finding.suspicious {
        if let Some(provider) = provider {
            preview.shrink_findings.push(ProviderShrink {
                provider: provider.into(),
                finding,
            });
        }
        preview.blocked_reasons.push(format!(
            "{id}: sync setup would remove too many entities"
        ));
    }
    Ok(())
}

fn legacy_seed(
    local: &Value,
    include_local: bool,
    sources: &[Source],
    device: &str,
    now: i64,
    preserve: bool,
    preview: &mut Preview,
) -> Result<Option<(ConvergentSyncStateV2, Value)>> {
    let mut rest = sources;
    let mut merged = local.clone();
    if !include_local {
        if let Some((first, remaining)) = sources.split_first() {
            merged = first.payload.clone();
            copy_chats(
                &mut merged,
                &joined(None, local, first.payload, false)?.payload,
            );
            record_shrink(
                preview,
                first.id,
                Some(first.id),
                first.payload,
                first.baseline,
                Some(first.payload),
            )?;
            rest = remaining;
        }
    }
    for item in rest {
        let Some(base) = item.baseline else {
            if !legacy::same_cloud_content(&without_chats(&merged), &without_chats(item.payload)) {
                preview.blocked_reasons.push(format!(
                    "{}: no trusted previous sync baseline is available",
                    item.id
                ));
            }
            let chats = joined(None, &merged, item.payload, false)?.payload;
            copy_chats(&mut merged, &chats);
            continue;
        };
        let vault = joined(
            Some(&without_chats(base)),
            &without_chats(&merged),
            &without_chats(item.payload),
            preserve,
        )?;
        let changes = summarize_sync_changes(
            Some(&parse(base)?),
            &parse(&merged)?,
            Some(&parse(item.payload)?),
        );
        if vault.had_conflicts
            || changes
                .conflicts
                .iter()
                .any(|c| c.entity_type != SyncChangeEntityKey::AiSessions)
        {
            preview.blocked_reasons.push(format!(
                "{}: previous smart merge has unresolved conflicts",
                item.id
            ));
        }
        let next = joined(Some(base), &merged, item.payload, preserve)?;
        merged = joined_document(&next.payload, &[&merged, item.payload, base])?;
        record_shrink(
            preview,
            item.id,
            Some(item.id),
            &merged,
            Some(base),
            Some(item.payload),
        )?;
    }
    if !preview.blocked_reasons.is_empty() {
        return Ok(None);
    }
    if merged.get("pluginSidecars").is_none() {
        let mut entries = Vec::new();
        let mut present = false;
        for input in std::iter::once(local).chain(sources.iter().map(|s| s.payload)) {
            if let Some(bundle) = parse(input)?.plugin_sidecars {
                present = true;
                entries = merge_plugin_sync_sidecars(&entries, Some(&bundle), None);
            }
        }
        if present {
            merged["pluginSidecars"] = json!({"version":1,"entries":entries});
        }
    }
    let state = legacy::create_from_payload(&merged, device, now)?;
    Ok(Some((state, merged)))
}

fn v2_seed(
    local: &Value,
    baseline: Option<&Value>,
    include_local: bool,
    legacy_sources: &[Source],
    v2: &[(Source, ConvergentSyncStateV2)],
    device: &str,
    now: i64,
    preserve: bool,
    preview: &mut Preview,
) -> Result<Option<(ConvergentSyncStateV2, Value)>> {
    let mut state = v2[0].1.clone();
    for (_, other) in v2.iter().skip(1) {
        state = merge_convergent_sync_states(&state, other)?;
    }
    let local_sidecars = parse(local)?.plugin_sidecars;
    let mut have_sidecars = local_sidecars.is_some();
    let mut entries = local_sidecars.map(|b| b.entries).unwrap_or_default();
    let local_base = baseline
        .map(parse)
        .transpose()?
        .and_then(|p| p.plugin_sidecars);
    let mut extra = json!({});
    let mut chats = local.clone();
    for s in v2.iter().map(|(s, _)| s).chain(legacy_sources) {
        if let Some(remote) = parse(s.payload)?.plugin_sidecars {
            let remote_base = s
                .baseline
                .map(parse)
                .transpose()?
                .and_then(|p| p.plugin_sidecars);
            let side_base = remote_base
                .as_ref()
                .or(local_base.as_ref())
                .map(|b| b.entries.as_slice())
                .unwrap_or_default();
            entries = merge_plugin_sync_sidecars_three_way(
                side_base,
                &entries,
                &remote.entries,
                Default::default(),
            );
            have_sidecars = true;
        }
        let merged = joined(s.baseline.or(baseline), &chats, s.payload, preserve)?.payload;
        copy_chats(&mut chats, &merged);
    }
    if have_sidecars {
        extra["pluginSidecars"] = json!({"version":1,"entries":entries});
    }
    if let Some(c) = chats.get("aiSessions") {
        extra["aiSessions"] = c.clone();
    }
    let visible = envelope::materialized_payload(&state, &extra, now)?;
    let mut branches = vec![];
    let sources = include_local
        .then(|| (format!("legacy-local:{device}"), local, baseline, now, None))
        .into_iter()
        .chain(legacy_sources.iter().map(|s| {
            (
                format!("legacy-provider:{}:{}", s.id, s.device),
                s.payload,
                s.baseline,
                s.updated_at,
                Some(s.id),
            )
        }));
    for (id, payload, base, stamp, provider) in sources {
        if legacy::same_cloud_content(&without_chats(payload), &without_chats(&visible)) {
            continue;
        }
        let Some(base) = base else {
            preview
                .blocked_reasons
                .push(format!("{id}: no trusted previous sync baseline is available"));
            continue;
        };
        let outgoing = if preserve {
            joined_document(
                &joined(None, payload, &visible, true)?.payload,
                &[payload, &visible],
            )?
        } else {
            legacy::inherit_omitted(base, payload)
        };
        let before = preview.blocked_reasons.len();
        record_shrink(preview, &id, provider, &outgoing, Some(base), None)?;
        if before == preview.blocked_reasons.len() {
            branches.push(apply_mutations(
                &state,
                &id,
                &legacy::diff_legacy(base, payload)?,
                stamp,
            )?);
        }
    }
    if !preview.blocked_reasons.is_empty() {
        return Ok(None);
    }
    for branch in branches {
        state = merge_convergent_sync_states(&state, &branch)?;
    }
    Ok(Some((state, extra)))
}

pub fn plan(
    local: &Value,
    baseline: Option<&Value>,
    providers: &[ProviderCopy],
    device: &str,
    now: i64,
    preserve: bool,
) -> Result<Plan> {
    let mut preview = Preview {
        schema_version: 2,
        can_initialize: false,
        entity_counts: counts(local),
        settings_leaf_count: leaves(local.get("settings"), true),
        conflict_count: 0,
        conflicts: vec![],
        shrink_findings: vec![],
        providers: vec![],
        old_client_compatibility: "materialized-v1-snapshot",
        blocked_reasons: vec![],
    };
    let mut ordered: Vec<_> = providers.iter().collect();
    ordered.sort_by_key(|s| &s.provider);
    let mut old = vec![];
    let mut modern = vec![];
    for copy in ordered {
        let mut status = ProviderStatus {
            provider: copy.provider.clone(),
            schema_version: json!(1),
            status: "ready".into(),
            entity_count: 0,
            has_trusted_baseline: false,
            message: None,
        };
        match &copy.content {
            ProviderContent::Empty => {
                status.status = "empty".into();
            }
            ProviderContent::Unavailable(reason) => {
                status.status = "unavailable".into();
                status.schema_version = json!("invalid");
                status.message = Some(reason.clone());
            }
            ProviderContent::Ready {
                schema,
                device_id,
                updated_at,
                payload,
                baseline,
            } => {
                status.entity_count = counts(payload).values().sum();
                status.has_trusted_baseline = baseline.is_some();
                let source = Source {
                    id: &copy.provider,
                    device: device_id,
                    updated_at: *updated_at,
                    payload,
                    baseline: baseline.as_ref(),
                };
                match schema {
                    None if payload.get("convergentSync").is_none_or(Value::is_null) => {
                        old.push(source)
                    }
                    Some(2) => match envelope::hydrate(payload) {
                        Ok(state) => {
                            status.schema_version = json!(2);
                            modern.push((source, state));
                        }
                        Err(e) => {
                            status.schema_version = json!("invalid");
                            status.message = Some(format!("Damaged convergent envelope: {e}"));
                        }
                    },
                    other => {
                        let (label, message) = match other {
                            None => (
                                "invalid",
                                "Provider envelope does not match its plaintext schema metadata",
                            ),
                            Some(n) if *n > 2 => {
                                ("future", "Provider contains a newer sync schema")
                            }
                            _ => ("invalid", "Provider contains invalid sync schema metadata"),
                        };
                        status.schema_version = json!(label);
                        status.message = Some(message.into());
                    }
                }
                if status.message.is_some() {
                    status.status = "blocked".into();
                }
            }
        }
        if let Some(reason) = &status.message {
            preview
                .blocked_reasons
                .push(format!("{}: {reason}", copy.provider));
        }
        preview.providers.push(status);
    }
    let include = baseline.is_some() || counts(local).values().any(|n| *n > 0);
    let seed = if !preview.blocked_reasons.is_empty() {
        None
    } else if modern.is_empty() {
        legacy_seed(local, include, &old, device, now, preserve, &mut preview)?
    } else {
        v2_seed(
            local,
            baseline,
            include,
            &old,
            &modern,
            device,
            now,
            preserve,
            &mut preview,
        )?
    };
    let mut result = Plan {
        preview,
        state: None,
        payload: None,
        materialized_payload: None,
    };
    if let Some((mut state, extra)) = seed {
        let mut visible = envelope::materialized_payload(&state, &extra, now)?;
        if preserve {
            let mut retained = visible.clone();
            for raw in std::iter::once(local)
                .chain(old.iter().map(|s| s.payload))
                .chain(modern.iter().map(|(s, _)| s.payload))
            {
                retained = joined_document(
                    &joined(None, &retained, raw, true)?.payload,
                    &[&retained, raw],
                )?;
            }
            if let Some(v) = visible.get("settings") {
                retained["settings"] = v.clone();
            } else {
                retained.as_object_mut().unwrap().remove("settings");
            }
            state = apply_mutations(
                &state,
                device,
                &legacy::diff_legacy(&visible, &retained)?,
                now,
            )?;
            if let Some(c) = retained.get("aiSessions") {
                visible["aiSessions"] = c.clone();
            }
        }
        result.materialized_payload = Some(visible);
        result.refresh(state, now)?;
    }
    Ok(result)
}

impl Plan {
    pub fn refresh(&mut self, state: ConvergentSyncStateV2, now: i64) -> Result<()> {
        let previous = self.materialized_payload.as_ref().ok_or_else(|| {
            ConvergentSyncInvariantError(
                "No resolvable sync setup state is available".into(),
            )
        })?;
        let visible = envelope::materialized_payload(&state, previous, now)?;
        let conflicts = materialize_convergent_sync_state(&state)?.conflicts;
        self.preview
            .blocked_reasons
            .retain(|r| r != FIELD_CONFLICTS);
        if !conflicts.is_empty() {
            self.preview.blocked_reasons.push(FIELD_CONFLICTS.into());
        }
        self.preview.conflict_count = conflicts.len();
        self.preview.conflicts = conflicts;
        self.preview.entity_counts = counts(&visible);
        self.preview.settings_leaf_count = leaves(visible.get("settings"), true);
        self.preview.can_initialize = self.preview.blocked_reasons.is_empty();
        self.payload = if self.preview.can_initialize {
            let mut wire = visible.clone();
            wire["convergentSync"] = envelope::encode(&state, &visible)?;
            Some(wire)
        } else {
            None
        };
        self.materialized_payload = Some(visible);
        self.state = Some(state);
        Ok(())
    }
}

pub fn preserve_survivors<'a>(
    state: &ConvergentSyncStateV2,
    sources: impl Iterator<Item = &'a Value>,
    device: &str,
    now: i64,
) -> Result<ConvergentSyncStateV2> {
    let visible = envelope::materialized_payload(state, &Value::Null, now)?;
    let mut retained = visible.clone();
    for source in sources {
        retained = joined_document(
            &joined(None, &retained, source, true)?.payload,
            &[&retained, source],
        )?;
    }
    if let Some(settings) = visible.get("settings") {
        retained["settings"] = settings.clone();
    } else {
        retained.as_object_mut().unwrap().remove("settings");
    }
    apply_mutations(
        state,
        device,
        &legacy::diff_legacy(&visible, &retained)?,
        now,
    )
}
