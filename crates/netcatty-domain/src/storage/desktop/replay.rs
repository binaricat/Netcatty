//! Electron can retain inline output alongside its IndexedDB replay store.
use super::*;
use crate::models::ConnectionLog;
use std::collections::{BTreeMap, BTreeSet};

const LOGS: &str = "netcatty_connection_logs_v1";
const REV: &str = "netcatty_connection_log_terminal_data_rev_v1";
const MARKER: &str = "gpuiTerminalDataBlob";

struct Logs {
    visible: Vec<ConnectionLog>,
    hidden: Vec<Value>,
    revision: Value,
    malformed_list: bool,
}

impl FileVaultStore {
    pub fn edit_connection_logs(
        &self,
        edit: impl FnOnce(&mut Vec<ConnectionLog>) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        let Some(data) = &self.desktop else {
            return self.edit_snapshot(|snapshot| edit(&mut snapshot.connection_logs));
        };
        let _lock = self.write_lock()?;
        let previous = data.replay_metadata()?;
        let mut logs = previous.visible.clone();
        edit(&mut logs)?;
        if logs == previous.visible {
            return Ok(());
        }
        let mut updates = Vec::new();
        let undo = data.stage_logs(previous, &mut logs, &mut updates)?;
        if let Err(error) = data.db.commit(&updates) {
            data.save_replays(&undo)?;
            return Err(error);
        }
        Ok(())
    }
}

impl Desktop {
    fn replay_metadata(&self) -> Result<Logs, DomainError> {
        let reader = self as &dyn seed::Reader;
        let rev = reader.read(REV)?;
        let revision = rev
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .unwrap_or_default();
        let ids: BTreeSet<_> = revision["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut hidden = Vec::new();
        let raw = self.db.read_optional(LOGS, || Some(String::new()))?;
        let text = raw.as_deref().unwrap_or("[]");
        let mut malformed_list = false;
        // Ordinary SSH logs need no JSON tree or repair. Recording clips still
        // need normalization even when their fields deserialize successfully.
        let mut visible = match serde_json::from_str::<Vec<ConnectionLog>>(text) {
            Ok(rows)
                if rows
                    .iter()
                    .all(|r| !r.id.trim().is_empty() && r.recordings.is_none()) =>
            {
                rows
            }
            _ => {
                let mut logs = Vec::new();
                let rows = serde_json::from_str::<Vec<Value>>(text).unwrap_or_else(|_| {
                    reader.malformed();
                    malformed_list = true;
                    Vec::new()
                });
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
                    logs.push(serde_json::from_value(row).map_err(|_| invalid())?);
                }
                logs
            }
        };
        for log in &mut visible {
            log.extras.remove(MARKER);
            if log.terminal_data.is_none() && ids.contains(log.id.as_str()) {
                log.extras.insert(MARKER.into(), Value::Bool(true));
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
        serde_json::to_value(self.replay_metadata()?.visible).map_err(|_| invalid())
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
        let mut next: Vec<ConnectionLog> = serde_json::from_value(value).map_err(|_| invalid())?;
        let previous = self.replay_metadata()?;
        if next == previous.visible {
            return Ok(BTreeMap::new());
        }
        self.stage_logs(previous, &mut next, updates)
    }

    fn stage_logs(
        &self,
        previous: Logs,
        logs: &mut [ConnectionLog],
        updates: &mut Vec<(&'static str, Option<String>)>,
    ) -> Result<BTreeMap<String, Option<String>>, DomainError> {
        let Logs {
            visible,
            hidden,
            revision,
            malformed_list,
        } = previous;
        if malformed_list {
            return Err(invalid());
        }
        let mut changes = replay_changes(&visible, logs);
        let encoded = if hidden.is_empty() {
            serde_json::to_string(logs).map_err(|_| invalid())?
        } else {
            let mut rows = serde_json::to_value(logs).map_err(|_| invalid())?;
            rows.as_array_mut().ok_or_else(invalid)?.extend(hidden);
            rows.to_string()
        };
        updates.push((LOGS, Some(encoded)));
        if changes.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut current = self.replays()?;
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
        self.save_replays(&changes)?;
        Ok(undo)
    }
}

fn replay_changes(
    previous: &[ConnectionLog],
    next: &mut [ConnectionLog],
) -> BTreeMap<String, Option<String>> {
    let mut old: BTreeMap<_, _> = previous.iter().map(|row| (row.id.as_str(), row)).collect();
    let mut changes = BTreeMap::new();
    for row in next {
        let marker = row.extras.remove(MARKER) == Some(Value::Bool(true));
        let before = old.remove(row.id.as_str());
        if before.is_some_and(|r| r.terminal_data.is_some()) && row.terminal_data.is_some() {
            continue;
        }
        if let Some(data) = row.terminal_data.take() {
            changes.insert(row.id.clone(), Some(data.to_string()));
        } else if !marker
            && before.is_some_and(|r| {
                r.extras.get(MARKER) == Some(&Value::Bool(true)) || r.terminal_data.is_some()
            })
        {
            changes.insert(row.id.clone(), None);
        }
    }
    changes.extend(old.into_keys().map(|id| (id.to_owned(), None)));
    changes
}

#[test]
fn replay_edits_keep_unloaded_entries_and_strip_native_fields() {
    let before = json!([{"id":"saved",MARKER:true},{"id":"expired",MARKER:true},{"id":"gone"},{"id":"inline","terminalData":"original"}]);
    let rows = |mut values: Value| -> Vec<ConnectionLog> {
        for row in values.as_array_mut().unwrap() {
            let mut base = json!({"hostId":"h","hostLabel":"host","hostname":"example.invalid","username":"test","protocol":"ssh","startTime":1,"localUsername":"user","localHostname":"local","saved":false});
            base.as_object_mut()
                .unwrap()
                .append(row.as_object_mut().unwrap());
            *row = base;
        }
        serde_json::from_value(values).unwrap()
    };
    let mut next = rows(
        json!([{"id":"saved",MARKER:true,"saved":true},{"id":"expired"},{"id":"added","terminalData":"abc"},{"id":"inline","terminalData":"original"}]),
    );
    let changes = replay_changes(&rows(before), &mut next);
    assert_eq!(
        json!(changes),
        json!({"added":"abc","expired":null,"gone":null})
    );
    assert_eq!(
        next,
        rows(
            json!([{"id":"saved","saved":true},{"id":"expired"},{"id":"added"},{"id":"inline","terminalData":"original"}])
        )
    );
}
