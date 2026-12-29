//! Electron can retain inline output alongside its IndexedDB replay store.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const LOGS: &str = "netcatty_connection_logs_v1";
const REV: &str = "netcatty_connection_log_terminal_data_rev_v1";
const MARKER: &str = "gpuiTerminalDataBlob";

struct Logs {
    visible: Vec<Value>,
    hidden: Vec<Value>,
    revision: Value,
    malformed_list: bool,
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
                if log.terminal_data.is_none() && ids.contains(log.id.as_str()) {
                    log.extras.insert(MARKER.into(), Value::Bool(true));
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
        let id = fields
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?.to_owned();
        let before = old.remove(id.as_str());
        if before.is_some_and(|r| r["terminalData"].is_string())
            && fields.get("terminalData").is_some_and(Value::is_string)
        {
            continue;
        }
        if let Some(Value::String(data)) = fields.remove("terminalData") {
            changes.insert(id, Some(data));
        } else if !marker
            && before.is_some_and(|r| r[MARKER] == true || r["terminalData"].is_string())
        {
            changes.insert(id, None);
        }
    }
    changes.extend(old.into_keys().map(|id| (id.to_owned(), None)));
    Ok(changes)
}

#[test]
fn replay_edits_keep_unloaded_entries_and_strip_native_fields() {
    let before = json!([{"id":"saved",MARKER:true},{"id":"expired",MARKER:true},{"id":"gone"},{"id":"inline","terminalData":"original"}]);
    let mut next = json!([{"id":"saved",MARKER:true,"saved":true},{"id":"expired"},{"id":"added","terminalData":"abc"},{"id":"inline","terminalData":"original"}]);
    let changes = replay_changes(before.as_array().unwrap(), next.as_array_mut().unwrap()).unwrap();
    assert_eq!(
        json!(changes),
        json!({"added":"abc","expired":null,"gone":null})
    );
    assert_eq!(
        next,
        json!([{"id":"saved","saved":true},{"id":"expired"},{"id":"added"},{"id":"inline","terminalData":"original"}])
    );
}
