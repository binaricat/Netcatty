//! Electron keeps only the log list and replay revision in Local Storage.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const LOGS: &str = "netcatty_connection_logs_v1";
const REV: &str = "netcatty_connection_log_terminal_data_rev_v1";
const LEGACY: &str = "netcatty_connection_log_terminal_data_v1";
const MARKER: &str = "gpuiTerminalDataBlob";

struct Logs {
    visible: Vec<Value>,
    hidden: Vec<Value>,
    revision: Value,
    malformed_list: bool,
}

impl Desktop {
    fn replay_metadata(&self) -> Result<Logs, DomainError> {
        // An unreadable revision still marks the old Local Storage map as stale.
        let reader = self as &dyn seed::Reader;
        let rev = reader.read(REV)?;
        let legacy = if rev.is_none() {
            reader.json::<Value>(LEGACY)?
        } else {
            None
        };
        let revision = rev
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .unwrap_or_default();
        let ids: BTreeSet<_> = revision["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut visible = Vec::new();
        let mut hidden = Vec::new();
        let raw = self.db.read_optional(LOGS, || Some(String::new()))?;
        let rows = raw
            .as_deref()
            .map(serde_json::from_str::<Vec<Value>>)
            .transpose();
        let malformed_list = rows.is_err();
        if malformed_list {
            reader.malformed();
        }
        if let Ok(Some(rows)) = rows {
            for original in rows {
                let mut row = original.clone();
                seed::normalize_recording_refs(&mut row);
                if !row["id"].as_str().is_some_and(|id| !id.trim().is_empty())
                    || !seed::repair_log(&mut row)
                {
                    reader.malformed();
                    hidden.push(original);
                    continue;
                }
                let mut log: crate::models::ConnectionLog =
                    serde_json::from_value(row).map_err(|_| invalid())?;
                log.extras.remove(MARKER);
                if ids.contains(log.id.as_str()) {
                    log.extras.insert(MARKER.into(), Value::Bool(true));
                    log.terminal_data = None;
                } else if log.terminal_data.as_deref().unwrap_or_default().is_empty() {
                    log.terminal_data = legacy
                        .as_ref()
                        .and_then(|v| v.get(&log.id))
                        .and_then(Value::as_str)
                        .map(Into::into);
                }
                visible.push(serde_json::to_value(log).map_err(|_| invalid())?);
            }
        }
        Ok(Logs {
            visible,
            hidden,
            revision,
            malformed_list,
        })
    }

    pub(super) fn read_replay_logs(&self) -> Result<Value, DomainError> {
        Ok(Value::Array(self.replay_metadata()?.visible))
    }

    // Return the inverse IndexedDB batch so a failed Local Storage commit can roll back.
    pub(super) fn stage_replay_logs(
        &self,
        doc: &mut Value,
        updates: &mut Vec<(&'static str, Option<String>)>,
    ) -> Result<BTreeMap<String, Option<String>>, DomainError> {
        let Some(value) = doc
            .as_object_mut()
            .ok_or_else(invalid)?
            .remove("connectionLogs")
        else {
            return Ok(BTreeMap::new());
        };
        let Value::Array(mut next) = value else {
            return Err(invalid());
        };
        let Logs {
            visible,
            hidden,
            revision,
            malformed_list,
        } = self.replay_metadata()?;
        if next == visible {
            return Ok(BTreeMap::new());
        }
        if malformed_list {
            return Err(invalid());
        }
        let mut changes = replay_changes(&visible, &mut next)?;
        next.extend(hidden);
        updates.push((LOGS, Some(Value::Array(next).to_string())));
        if changes.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut current = FileVaultStore::desktop_replays(&self.root).ok_or_else(invalid)??;
        let mut ids: BTreeSet<_> = current.keys().cloned().collect();
        let mut undo = BTreeMap::new();
        for (id, data) in &changes {
            if data.is_some() {
                ids.insert(id.clone());
            } else {
                ids.remove(id);
            }
            undo.insert(id.clone(), current.remove(id));
        }
        changes.retain(|id, data| undo[id] != *data);
        undo.retain(|id, _| changes.contains_key(id));
        let rev = revision["rev"]
            .as_i64()
            .unwrap_or_default()
            .saturating_add(1)
            .max(chrono::Utc::now().timestamp_millis());
        let stamp = json!({"rev":rev,"nonce":uuid::Uuid::new_v4().to_string(),"ids":ids});
        updates.push((REV, Some(stamp.to_string())));
        if !changes.is_empty() && !FileVaultStore::save_desktop_replays(&self.root, &changes)? {
            return Err(invalid());
        }
        Ok(undo)
    }
}

fn replay_changes(
    previous: &[Value],
    next: &mut [Value],
) -> Result<BTreeMap<String, Option<String>>, DomainError> {
    let mut old: BTreeMap<_, _> = previous
        .iter()
        .map(|row| (row["id"].as_str().unwrap(), row))
        .collect();
    let mut changes = BTreeMap::new();
    for row in next {
        let fields = row.as_object_mut().ok_or_else(invalid)?;
        let marker = fields.remove(MARKER) == Some(Value::Bool(true));
        let text = fields.remove("terminalData");
        let id = fields
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let before = old.remove(id);
        if let Some(Value::String(data)) = text {
            changes.insert(id.to_owned(), Some(data));
        } else if !marker
            && before.is_some_and(|r| r[MARKER] == true || r["terminalData"].is_string())
        {
            changes.insert(id.to_owned(), None);
        }
    }
    changes.extend(old.into_keys().map(|id| (id.to_owned(), None)));
    Ok(changes)
}

#[test]
fn replay_edits_keep_unloaded_entries_and_strip_native_fields() {
    let before = json!([{"id":"saved",MARKER:true},{"id":"expired",MARKER:true},{"id":"gone"}]);
    let mut next = json!([{"id":"saved",MARKER:true,"saved":true},{"id":"expired"},{"id":"added","terminalData":"abc"}]);
    let changes = replay_changes(before.as_array().unwrap(), next.as_array_mut().unwrap()).unwrap();
    assert_eq!(
        json!(changes),
        json!({"added":"abc","expired":null,"gone":null})
    );
    assert_eq!(
        next,
        json!([{"id":"saved","saved":true},{"id":"expired"},{"id":"added"}])
    );
}
