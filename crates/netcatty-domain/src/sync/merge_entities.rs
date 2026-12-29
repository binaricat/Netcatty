use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeSummary {
    pub added: SideCounts,
    pub deleted: SideCounts,
    pub modified_local: usize,
    pub modified_remote: usize,
    pub modified_conflicts: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MergeResult {
    pub payload: SyncPayload,
    pub had_conflicts: bool,
    pub summary: MergeSummary,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeSyncPayloadsOptions {
    pub preserve_deletions: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EntityMergeOptions {
    pub(super) preserve_deletions: bool,
    pub(super) merge_fields: bool,
    pub(super) delete_wins: bool,
}

pub(super) struct EntityMergeResult<T> {
    pub(super) merged: Vec<T>,
    pub(super) conflicts: usize,
    pub(super) added: SideCounts,
    pub(super) deleted: SideCounts,
    pub(super) modified: SideCounts,
}

pub(super) struct SideTombstones<'a> {
    pub(super) local: &'a BTreeSet<String>,
    pub(super) remote: &'a BTreeSet<String>,
}

pub(super) fn merge_entity_arrays<T, F>(
    base: &[T],
    local: &[T],
    remote: &[T],
    tombstones: Option<SideTombstones<'_>>,
    options: EntityMergeOptions,
    id_of: F,
) -> EntityMergeResult<T>
where
    T: Clone + Serialize,
    F: Fn(&T) -> &str,
{
    let mut base_map: BTreeMap<&str, &T> = BTreeMap::new();
    let mut local_map: BTreeMap<&str, &T> = BTreeMap::new();
    let mut remote_map: BTreeMap<&str, &T> = BTreeMap::new();
    let mut ordered_ids: Vec<&str> = Vec::new();
    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();

    for item in base {
        let id = id_of(item);
        base_map.insert(id, item);
        if seen_ids.insert(id) {
            ordered_ids.push(id);
        }
    }
    for item in local {
        let id = id_of(item);
        local_map.insert(id, item);
        if seen_ids.insert(id) {
            ordered_ids.push(id);
        }
    }
    for item in remote {
        let id = id_of(item);
        remote_map.insert(id, item);
        if seen_ids.insert(id) {
            ordered_ids.push(id);
        }
    }

    let mut merged = Vec::new();
    let mut conflicts = 0usize;
    let mut added = SideCounts::default();
    let mut deleted = SideCounts::default();
    let mut modified = SideCounts::default();

    for id in ordered_ids {
        let base_item = base_map.get(id).copied();
        let local_item = local_map.get(id).copied();
        let remote_item = remote_map.get(id).copied();

        let local_tombstoned = tombstones.as_ref().is_some_and(|t| t.local.contains(id));
        let remote_tombstoned = tombstones.as_ref().is_some_and(|t| t.remote.contains(id));

        if !options.preserve_deletions
            && base_item.is_none()
            && local_item.is_some()
            && remote_item.is_none()
            && remote_tombstoned
        {
            deleted.remote += 1;
        } else if !options.preserve_deletions
            && base_item.is_none()
            && local_item.is_none()
            && remote_item.is_some()
            && local_tombstoned
        {
            deleted.local += 1;
        } else if base_item.is_none() && local_item.is_some() && remote_item.is_none() {
            merged.push(local_item.unwrap().clone());
            added.local += 1;
        } else if base_item.is_none() && local_item.is_none() && remote_item.is_some() {
            merged.push(remote_item.unwrap().clone());
            added.remote += 1;
        } else if base_item.is_none() && local_item.is_some() && remote_item.is_some() {
            let l = local_item.unwrap();
            let r = remote_item.unwrap();
            merged.push(l.clone());
            if serialize_fingerprint(l) != serialize_fingerprint(r) {
                conflicts += 1;
            }
        } else if let (Some(b), Some(l), Some(r)) = (base_item, local_item, remote_item) {
            let b_fp = serialize_fingerprint(b);
            let l_fp = serialize_fingerprint(l);
            let r_fp = serialize_fingerprint(r);
            let local_changed = l_fp != b_fp;
            let remote_changed = r_fp != b_fp;

            if !local_changed && !remote_changed {
                merged.push(b.clone());
            } else if local_changed && !remote_changed {
                merged.push(l.clone());
                modified.local += 1;
            } else if !local_changed && remote_changed {
                merged.push(r.clone());
                modified.remote += 1;
            } else {
                merged.push(l.clone());
                if l_fp != r_fp {
                    conflicts += 1;
                }
                modified.local += 1;
                modified.remote += 1;
            }
        } else if let (Some(b), None, Some(r)) = (base_item, local_item, remote_item) {
            let remote_changed = serialize_fingerprint(r) != serialize_fingerprint(b);
            if remote_changed && !options.delete_wins {
                merged.push(r.clone());
                conflicts += 1;
            } else if options.preserve_deletions {
                merged.push(r.clone());
                deleted.local += 1;
            } else {
                deleted.local += 1;
            }
        } else if let (Some(b), Some(l), None) = (base_item, local_item, remote_item) {
            let local_changed = serialize_fingerprint(l) != serialize_fingerprint(b);
            if local_changed && !options.delete_wins {
                merged.push(l.clone());
                conflicts += 1;
            } else if options.preserve_deletions {
                merged.push(l.clone());
                deleted.remote += 1;
            } else {
                deleted.remote += 1;
            }
        }
    }

    EntityMergeResult {
        merged,
        conflicts,
        added,
        deleted,
        modified,
    }
}

pub(super) fn merge_value_entity_arrays(
    base: &[Value],
    local: &[Value],
    remote: &[Value],
    tombstones: Option<SideTombstones<'_>>,
    options: EntityMergeOptions,
) -> EntityMergeResult<Value> {
    let mut base_map: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut local_map: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut remote_map: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut ordered_ids: Vec<&str> = Vec::new();
    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();

    for item in base {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            base_map.insert(id, item);
            if seen_ids.insert(id) {
                ordered_ids.push(id);
            }
        }
    }
    for item in local {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            local_map.insert(id, item);
            if seen_ids.insert(id) {
                ordered_ids.push(id);
            }
        }
    }
    for item in remote {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            remote_map.insert(id, item);
            if seen_ids.insert(id) {
                ordered_ids.push(id);
            }
        }
    }

    let mut merged = Vec::new();
    let mut conflicts = 0usize;
    let mut added = SideCounts::default();
    let mut deleted = SideCounts::default();
    let mut modified = SideCounts::default();

    for id in ordered_ids {
        let base_item = base_map.get(id).copied();
        let local_item = local_map.get(id).copied();
        let remote_item = remote_map.get(id).copied();

        let local_tombstoned = tombstones.as_ref().is_some_and(|t| t.local.contains(id));
        let remote_tombstoned = tombstones.as_ref().is_some_and(|t| t.remote.contains(id));

        if !options.preserve_deletions
            && base_item.is_none()
            && local_item.is_some()
            && remote_item.is_none()
            && remote_tombstoned
        {
            deleted.remote += 1;
        } else if !options.preserve_deletions
            && base_item.is_none()
            && local_item.is_none()
            && remote_item.is_some()
            && local_tombstoned
        {
            deleted.local += 1;
        } else if base_item.is_none() && local_item.is_some() && remote_item.is_none() {
            merged.push(local_item.unwrap().clone());
            added.local += 1;
        } else if base_item.is_none() && local_item.is_none() && remote_item.is_some() {
            merged.push(remote_item.unwrap().clone());
            added.remote += 1;
        } else if base_item.is_none() && local_item.is_some() && remote_item.is_some() {
            let l = local_item.unwrap();
            let r = remote_item.unwrap();
            merged.push(l.clone());
            if json_fingerprint(l) != json_fingerprint(r) {
                conflicts += 1;
            }
        } else if let (Some(b), Some(l), Some(r)) = (base_item, local_item, remote_item) {
            let b_fp = json_fingerprint(b);
            let l_fp = json_fingerprint(l);
            let r_fp = json_fingerprint(r);
            let local_changed = l_fp != b_fp;
            let remote_changed = r_fp != b_fp;

            if !local_changed && !remote_changed {
                merged.push(b.clone());
            } else if local_changed && !remote_changed {
                merged.push(l.clone());
                modified.local += 1;
            } else if !local_changed && remote_changed {
                merged.push(r.clone());
                modified.remote += 1;
            } else {
                if options.merge_fields {
                    let mut combined = r.as_object().cloned().unwrap_or_default();
                    let mut conflicted = false;
                    if let Some(l_obj) = l.as_object() {
                        let b_obj = b.as_object();
                        let r_obj = r.as_object();
                        for (field, l_val) in l_obj {
                            let b_val = b_obj.and_then(|o| o.get(field));
                            let r_val = r_obj.and_then(|o| o.get(field));
                            let lf = json_fingerprint(l_val);
                            let bf = b_val.map(json_fingerprint);
                            let rf = r_val.map(json_fingerprint);
                            let field_local_changed = bf.as_deref() != Some(lf.as_str());
                            let field_remote_changed = rf != bf;
                            if field_local_changed {
                                combined.insert(field.clone(), l_val.clone());
                            }
                            if field_local_changed
                                && field_remote_changed
                                && rf.as_deref() != Some(lf.as_str())
                            {
                                conflicted = true;
                            }
                        }
                    }
                    merged.push(Value::Object(combined));
                    if conflicted {
                        conflicts += 1;
                    }
                } else {
                    merged.push(l.clone());
                    if l_fp != r_fp {
                        conflicts += 1;
                    }
                }
                modified.local += 1;
                modified.remote += 1;
            }
        } else if let (Some(b), None, Some(r)) = (base_item, local_item, remote_item) {
            let remote_changed = json_fingerprint(r) != json_fingerprint(b);
            if remote_changed && !options.delete_wins {
                merged.push(r.clone());
                conflicts += 1;
            } else if options.preserve_deletions {
                merged.push(r.clone());
                deleted.local += 1;
            } else {
                deleted.local += 1;
            }
        } else if let (Some(b), Some(l), None) = (base_item, local_item, remote_item) {
            let local_changed = json_fingerprint(l) != json_fingerprint(b);
            if local_changed && !options.delete_wins {
                merged.push(l.clone());
                conflicts += 1;
            } else if options.preserve_deletions {
                merged.push(l.clone());
                deleted.remote += 1;
            } else {
                deleted.remote += 1;
            }
        }
    }

    EntityMergeResult {
        merged,
        conflicts,
        added,
        deleted,
        modified,
    }
}

pub(super) fn merge_ai_session_arrays(
    base: &[Value],
    local: &[Value],
    remote: &[Value],
    tombstones: Option<SideTombstones<'_>>,
    options: EntityMergeOptions,
) -> EntityMergeResult<Value> {
    let mut base_map: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut local_map: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut remote_map: BTreeMap<&str, &Value> = BTreeMap::new();
    let mut ordered_ids: Vec<&str> = Vec::new();
    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();

    for item in base {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            base_map.insert(id, item);
            if seen_ids.insert(id) {
                ordered_ids.push(id);
            }
        }
    }
    for item in local {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            local_map.insert(id, item);
            if seen_ids.insert(id) {
                ordered_ids.push(id);
            }
        }
    }
    for item in remote {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            remote_map.insert(id, item);
            if seen_ids.insert(id) {
                ordered_ids.push(id);
            }
        }
    }

    let mut merged = Vec::new();
    let mut conflicts = 0usize;
    let mut added = SideCounts::default();
    let mut deleted = SideCounts::default();
    let mut modified = SideCounts::default();

    for id in ordered_ids {
        let base_item = base_map.get(id).copied();
        let local_item = local_map.get(id).copied();
        let remote_item = remote_map.get(id).copied();

        let local_tombstoned = tombstones.as_ref().is_some_and(|t| t.local.contains(id));
        let remote_tombstoned = tombstones.as_ref().is_some_and(|t| t.remote.contains(id));

        if !options.preserve_deletions
            && base_item.is_none()
            && local_item.is_some()
            && remote_item.is_none()
            && remote_tombstoned
        {
            deleted.remote += 1;
            continue;
        }
        if !options.preserve_deletions
            && base_item.is_none()
            && local_item.is_none()
            && remote_item.is_some()
            && local_tombstoned
        {
            deleted.local += 1;
            continue;
        }
        if base_item.is_none() && local_item.is_some() && remote_item.is_none() {
            merged.push(local_item.unwrap().clone());
            added.local += 1;
            continue;
        }
        if base_item.is_none() && local_item.is_none() && remote_item.is_some() {
            merged.push(remote_item.unwrap().clone());
            added.remote += 1;
            continue;
        }
        if base_item.is_none() && local_item.is_some() && remote_item.is_some() {
            merged.push(merge_ai_session_pair(
                local_item.unwrap(),
                remote_item.unwrap(),
                None,
            ));
            conflicts += 1;
            continue;
        }
        if let (Some(base), Some(l), Some(r)) = (base_item, local_item, remote_item) {
            merged.push(merge_ai_session_pair(l, r, Some(base)));
            if json_fingerprint(l) != json_fingerprint(r) {
                modified.local += 1;
                modified.remote += 1;
                conflicts += 1;
            }
            continue;
        }
        // A device-local binding is not an edit to the shared chat. Compare
        // the same representation that was saved as the cloud baseline.
        let portable = |row: &Value| strip_ai_session_payload_for_sync(std::slice::from_ref(row));
        if let (Some(b), Some(l), None) = (base_item, local_item, remote_item) {
            let local_changed = l != b && portable(l) != portable(b);
            if local_changed || options.preserve_deletions {
                merged.push(l.clone());
                if local_changed {
                    conflicts += 1;
                }
            }
            deleted.remote += 1;
            continue;
        }
        if let (Some(b), None, Some(r)) = (base_item, local_item, remote_item) {
            let remote_changed = r != b && portable(r) != portable(b);
            if remote_changed || options.preserve_deletions {
                merged.push(r.clone());
                if remote_changed {
                    conflicts += 1;
                }
            }
            deleted.local += 1;
            continue;
        }
    }

    EntityMergeResult {
        merged,
        conflicts,
        added,
        deleted,
        modified,
    }
}

pub(super) fn merge_string_arrays(
    base: &[String],
    local: &[String],
    remote: &[String],
    tombstones: Option<SideTombstones<'_>>,
    options: EntityMergeOptions,
) -> Vec<String> {
    let base_set: BTreeSet<&str> = base.iter().map(String::as_str).collect();
    let local_set: BTreeSet<&str> = local.iter().map(String::as_str).collect();
    let remote_set: BTreeSet<&str> = remote.iter().map(String::as_str).collect();

    let mut ordered_values: Vec<&str> = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for s in base.iter().chain(local.iter()).chain(remote.iter()) {
        if seen.insert(s.as_str()) {
            ordered_values.push(s.as_str());
        }
    }

    let mut result = Vec::new();
    for value in ordered_values {
        let in_base = base_set.contains(value);
        let in_local = local_set.contains(value);
        let in_remote = remote_set.contains(value);

        let local_tombstoned = tombstones.as_ref().is_some_and(|t| t.local.contains(value));
        let remote_tombstoned = tombstones.as_ref().is_some_and(|t| t.remote.contains(value));

        if !options.preserve_deletions && !in_base && in_local && !in_remote && remote_tombstoned {
            // Remote tombstone wins over stale local value when no base exists.
        } else if !options.preserve_deletions
            && !in_base
            && !in_local
            && in_remote
            && local_tombstoned
        {
            // Local tombstone wins over stale remote value when no base exists.
        } else if !in_base {
            if in_local || in_remote {
                result.push(value.to_string());
            }
        } else {
            let local_deleted = !in_local;
            let remote_deleted = !in_remote;
            if local_deleted && remote_deleted {
                // Both deleted -> gone
            } else if local_deleted || remote_deleted {
                if options.preserve_deletions {
                    result.push(value.to_string());
                }
            } else {
                result.push(value.to_string());
            }
        }
    }
    result
}

// ============================================================================
// Deep Three-Way Settings Merge (`domain/syncMerge.ts:mergeSettings / mergeSettingsDeep`)
// ============================================================================

pub(super) fn is_id_array(arr: &[Value]) -> bool {
    arr.first()
        .and_then(Value::as_object)
        .is_some_and(|obj| obj.contains_key("id"))
}

pub(super) fn is_empty_plain_object(val: &Value) -> bool {
    val.as_object().is_some_and(|o| o.is_empty())
}

pub(super) fn opt_value_fp(v: Option<&Value>) -> Option<String> {
    v.map(json_fingerprint)
}

/// Recursively merge two JSON plain objects against a base using three-way logic
/// (`domain/syncMerge.ts:mergeSettingsDeep`).
pub fn merge_settings_deep_json(
    base: &Map<String, Value>,
    local: &Map<String, Value>,
    remote: &Map<String, Value>,
    prefer_remote_on_conflict: bool,
) -> Map<String, Value> {
    let mut all_keys = BTreeSet::new();
    for k in base.keys().chain(local.keys()).chain(remote.keys()) {
        all_keys.insert(k.clone());
    }

    let mut merged = Map::new();
    for key in all_keys {
        let b_val = base.get(&key);
        let l_val = local.get(&key);
        let r_val = remote.get(&key);

        let b_fp = opt_value_fp(b_val);
        let l_fp = opt_value_fp(l_val);
        let r_fp = opt_value_fp(r_val);
        let l_changed = l_fp != b_fp;
        let r_changed = r_fp != b_fp;

        if !l_changed && !r_changed {
            if let Some(v) = b_val {
                merged.insert(key, v.clone());
            }
        } else if l_changed && !r_changed {
            if let Some(v) = l_val {
                merged.insert(key, v.clone());
            }
        } else if !l_changed && r_changed {
            if let Some(v) = r_val {
                merged.insert(key, v.clone());
            }
        } else {
            match (l_val, r_val) {
                (Some(Value::Object(l_obj)), Some(Value::Object(r_obj))) => {
                    if prefer_remote_on_conflict && r_obj.is_empty() {
                        merged.insert(key, Value::Object(r_obj.clone()));
                    } else {
                        let empty = Map::new();
                        let b_obj = b_val.and_then(Value::as_object).unwrap_or(&empty);
                        let sub = merge_settings_deep_json(
                            b_obj,
                            l_obj,
                            r_obj,
                            prefer_remote_on_conflict,
                        );
                        merged.insert(key, Value::Object(sub));
                    }
                }
                (Some(Value::Array(l_arr)), Some(Value::Array(r_arr)))
                    if prefer_remote_on_conflict
                        && (is_id_array(l_arr)
                            || is_id_array(r_arr)
                            || b_val
                                .and_then(Value::as_array)
                                .is_some_and(|ba| is_id_array(ba))) =>
                {
                    let b_arr = b_val
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let res = merge_value_entity_arrays(
                        b_arr,
                        r_arr,
                        l_arr,
                        None,
                        EntityMergeOptions::default(),
                    );
                    merged.insert(key, Value::Array(res.merged));
                }
                _ => {
                    if prefer_remote_on_conflict {
                        if let Some(rv) = r_val {
                            merged.insert(key, rv.clone());
                        }
                    } else if let Some(lv) = l_val {
                        merged.insert(key, lv.clone());
                    }
                }
            }
        }
    }

    merged
}

/// Top-level three-way settings merge (`domain/syncMerge.ts:mergeSettings`).
pub fn merge_settings_json(
    base: Option<&Value>,
    local: Option<&Value>,
    remote: Option<&Value>,
    prefer_remote_on_conflict: bool,
) -> Option<Value> {
    let (Some(local_val), Some(remote_val)) = (local, remote) else {
        return local.or(remote).cloned();
    };
    let (Some(local_obj), Some(remote_obj)) = (local_val.as_object(), remote_val.as_object())
    else {
        return Some(if prefer_remote_on_conflict {
            remote_val.clone()
        } else {
            local_val.clone()
        });
    };
    let empty = Map::new();
    let base_obj = base.and_then(Value::as_object).unwrap_or(&empty);

    let mut all_keys = BTreeSet::new();
    for k in base_obj
        .keys()
        .chain(local_obj.keys())
        .chain(remote_obj.keys())
    {
        all_keys.insert(k.clone());
    }

    let mut merged = Map::new();
    for key in all_keys {
        let b_val = base_obj.get(&key);
        let l_val = local_obj.get(&key);
        let r_val = remote_obj.get(&key);

        let b_fp = opt_value_fp(b_val);
        let l_fp = opt_value_fp(l_val);
        let r_fp = opt_value_fp(r_val);
        let l_changed = l_fp != b_fp;
        let r_changed = r_fp != b_fp;

        if !l_changed && !r_changed {
            if let Some(v) = b_val {
                merged.insert(key, v.clone());
            }
        } else if l_changed && !r_changed {
            if let Some(v) = l_val {
                merged.insert(key, v.clone());
            }
        } else if !l_changed && r_changed {
            if let Some(v) = r_val {
                merged.insert(key, v.clone());
            }
        } else {
            match (l_val, r_val) {
                (Some(Value::Object(l_obj)), Some(Value::Object(r_obj))) => {
                    if prefer_remote_on_conflict && is_empty_plain_object(r_val.unwrap()) {
                        merged.insert(key, Value::Object(r_obj.clone()));
                    } else {
                        let b_sub = b_val.and_then(Value::as_object).unwrap_or(&empty);
                        let sub = merge_settings_deep_json(
                            b_sub,
                            l_obj,
                            r_obj,
                            prefer_remote_on_conflict,
                        );
                        merged.insert(key, Value::Object(sub));
                    }
                }
                (Some(Value::Array(l_arr)), Some(Value::Array(r_arr)))
                    if is_id_array(l_arr)
                        || is_id_array(r_arr)
                        || b_val
                            .and_then(Value::as_array)
                            .is_some_and(|ba| is_id_array(ba)) =>
                {
                    let b_arr = b_val
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let (preferred, other) = if prefer_remote_on_conflict {
                        (r_arr.as_slice(), l_arr.as_slice())
                    } else {
                        (l_arr.as_slice(), r_arr.as_slice())
                    };
                    let res = merge_value_entity_arrays(
                        b_arr,
                        preferred,
                        other,
                        None,
                        EntityMergeOptions::default(),
                    );
                    merged.insert(key, Value::Array(res.merged));
                }
                _ => {
                    if prefer_remote_on_conflict {
                        if let Some(rv) = r_val {
                            merged.insert(key, rv.clone());
                        }
                    } else if let Some(lv) = l_val {
                        merged.insert(key, lv.clone());
                    }
                }
            }
        }
    }

    // Legacy autoCloseOnExit migration guard:
    // Never glue a local migration flag onto a legacy remote `autoCloseOnExit: true`.
    let local_opts_in = payload_opts_into_auto_close_json(Some(local_val));
    let remote_opts_in = payload_opts_into_auto_close_json(Some(remote_val));
    if let Some(Value::Object(ts)) = merged.get_mut("terminalSettings") {
        if ts.get("autoCloseOnExit").and_then(Value::as_bool) == Some(true)
            && !local_opts_in
            && !remote_opts_in
        {
            ts.insert("autoCloseOnExit".into(), Value::Bool(false));
        }
    }

    // Deduplicate global SFTP bookmarks by path (IDs are random per device)
    if let Some(Value::Array(bms)) = merged.get_mut("sftpGlobalBookmarks") {
        let mut seen_paths = BTreeSet::new();
        bms.retain(|bm| {
            let Some(path) = bm.get("path").and_then(Value::as_str) else {
                return true;
            };
            seen_paths.insert(path.to_string())
        });
    }

    if merged.is_empty() {
        None
    } else {
        Some(Value::Object(merged))
    }
}

pub(super) fn settings_to_value(payload: &SyncPayload) -> Option<Value> {
    if let Some(raw) = &payload.raw_settings_json {
        return Some(raw.clone());
    }
    payload
        .settings
        .as_ref()
        .and_then(|s| serde_json::to_value(s).ok())
}

pub(super) fn entity_slice_with_legacy<'a, T>(
    payload: &'a SyncPayload,
    key: CloudSyncPayloadEntityKey,
    slice: &'a [T],
    fallback: &'a [T],
) -> &'a [T] {
    if MERGE_OPTIONAL_KEYS.contains(&key) && payload.is_optional_omitted(key) {
        fallback
    } else {
        slice
    }
}

