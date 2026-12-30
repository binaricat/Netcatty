//! Merge chat changes into the current vault while unrelated windows continue saving.
use super::*;
use serde_json::Value;

use netcatty_catty_core::concurrent;
#[cfg(test)]
mod matrix;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TitleChange { Updated, Unchanged, Changed, Missing }

pub(crate) fn protected_title_version(row: &Value) -> Option<i64> {
    row["userTitleUpdatedAt"].as_i64()
        .or_else(|| (row["titleSource"] == "manual").then_some(0))
}

pub(super) fn write_title(row: &mut Value, title: &str, protected: bool) {
    let now = chrono::Utc::now().timestamp_millis();
    for key in ["titleUpdatedAt", "userTitleUpdatedAt"] {
        if protected || key == "titleUpdatedAt" {
            let previous = row[key].as_i64().unwrap_or_default();
            row[key] = now.max(previous.saturating_add(1)).into();
        }
    }
    if protected {
        row["titleSource"] = "manual".into();
    }
    row["title"] = title.into();
    row["updatedAt"] = now.into();
}

pub(super) fn apply_import(
    mut chats: Option<Vec<Value>>,
    before: Option<&[Value]>,
    proposed: Option<&[Value]>,
) -> Option<Vec<Value>> {
    if before != proposed {
        let current = chats.get_or_insert_with(Vec::new);
        let initial = before.unwrap_or_default();
        let after = proposed.unwrap_or_default();
        current.retain(|item| {
            !initial
                .iter()
                .any(|old| old == item && !after.iter().any(|new| new["id"] == old["id"]))
        });
        for next in after {
            let previous = initial.iter().find(|old| old["id"] == next["id"]);
            if previous != Some(next) {
                if let Some(slot) = current.iter_mut().find(|row| row["id"] == next["id"]) {
                    if Some(&*slot) == previous {
                        slot.clone_from(next)
                    } else {
                        let merged = netcatty_domain::sync::merge_ai_session_lists(
                            std::slice::from_ref(slot),
                            std::slice::from_ref(next),
                        );
                        if let Some(value) = merged.into_iter().next() {
                            *slot = value
                        }
                    }
                } else {
                    current.push(next.clone());
                }
            }
        }
    }
    chats
}

#[derive(Clone, Debug)]
pub(crate) struct ChatSessionStore(pub(super) FileVaultStore);
impl ChatSessionStore {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self(FileVaultStore::with_dir(dir))
    }
    pub(crate) fn mentionable_notes(&self)->Result<Vec<netcatty_domain::models::Note>,DomainError>{
        Ok(self.0.load_snapshot()?.payload.notes)
    }
    pub(crate) fn profile(&self) -> &Path {
        self.0.root_dir()
    }
    pub(crate) fn read(&self) -> Result<Vec<Value>, DomainError> {
        self.0.read_chats()
    }
    pub(crate) fn history(&self, active: Option<&str>) -> Result<netcatty_domain::storage::ChatHistory, DomainError> {
        self.0.chat_history(active)
    }
    pub(crate) fn read_one(&self, id: &str) -> Result<Option<Value>, DomainError> {
        self.0.read_chat(id)
    }
    pub(crate) fn branch_from(
        &self,
        source: &Value,
        branch: Value,
        cap: Option<usize>,
    ) -> Result<(), DomainError> {
        self.edit_chats(|vault| {
            let rows = vault.payload.ai_sessions.get_or_insert_with(Vec::new);
            let index = rows
                .iter()
                .position(|r| r["id"] == source["id"])
                .ok_or_else(|| DomainError::Storage("The source chat was deleted".into()))?;
            if &rows[index] != source {
                return Err(DomainError::Storage(
                    "The source chat changed. Open it again before undoing.".into(),
                ));
            }
            let mut original = rows.remove(index);
            original["updatedAt"] = branch["updatedAt"].clone();
            rows.insert(0, original);
            if let Some(id) = branch["id"].as_str() {
                self.forget_chat_authority(id)?;
            }
            rows.insert(0, branch);
            if let Some(limit) = cap {
                self.retain_sessions(rows, limit)?;
            }
            Ok(())
        })
    }
    /// A concurrent edit to the summarized prefix invalidates the model's result.
    pub(crate) fn save_compaction(
        &self,
        expected: &Value,
        cut: usize,
        summary: &str,
        digest: Option<[u8; 32]>,
    ) -> Result<Value, DomainError> {
        fn prefix(record: &Value, cut: usize) -> Option<&[Value]> {
            record["messages"].as_array()?.get(..cut)
        }
        let mut updated = Value::Null;
        let mut pending = None;
        let id = expected["id"].as_str().ok_or_else(|| DomainError::Storage("Invalid chat".into()))?;
        self.0.edit_chat(id, None, |snapshot| {
            let row = snapshot
                .payload
                .ai_sessions
                .as_mut()
                .and_then(|sessions| sessions.iter_mut().find(|r| r["id"] == expected["id"]))
                .ok_or_else(|| DomainError::Storage("The chat was closed or deleted.".into()))?;
            let validation_length = if cut == 0 {
                expected["messages"].as_array().map_or(0, Vec::len)
            } else {
                cut
            };
            let fst = prefix(row, validation_length);
            if row["scope"] != expected["scope"] || row["agentId"] != expected["agentId"]
                || fst.is_none()
                || fst != prefix(expected, validation_length)
                || row["contextCompaction"] != expected["contextCompaction"]
            {
                return Err(DomainError::Storage(
                    "The chat changed during summarization.".into(),
                ));
            }
            row["contextCompaction"] =
                serde_json::json!({"summary":summary,"compactedMessageCount":cut});
            row["updatedAt"] = serde_json::json!(chrono::Utc::now().timestamp_millis());
            updated = row.clone();
            if let Some(id) = row["id"].as_str() {
                self.forget_summary(id)?;
                pending = digest.and_then(|d| self.stage_summary(id, d));
            }
            Ok(())
        })?;
        if let Some(proof) = pending {
            super::chat_proof::publish(proof);
        }
        Ok(updated)
    }
    #[cfg(test)]
    pub(crate) fn save(&self, record: Value, expected: Option<&Value>) -> Result<(), DomainError> {
        self.save_with_retention(record, expected, None).map(|_| ())
    }
    // Keep failed turns outside the vault and rotating mirrors. Recovery is
    // explicit: importing the JSON creates a new chat and never runs a turn.
    pub(crate) fn conflict_record(mut record: Value) -> Value {
        record["id"] = format!("ai-sess-{}", uuid::Uuid::new_v4()).into();
        record.as_object_mut().unwrap().remove("externalSessionId");
        record
    }
    pub(crate) fn preserve_conflict(&self, record: &Value) -> std::io::Result<PathBuf> {
        let mut file = tempfile::Builder::new().prefix("chat-conflict-").suffix(".json")
            .tempfile_in(self.0.root_dir())?;
        serde_json::to_writer(&mut file, &[record])?;
        file.as_file().sync_all()?;
        Ok(file.keep()?.1)
    }
    pub(crate) fn save_with_retention(
        &self,
        record: Value,
        expected: Option<&Value>,
        cap: Option<usize>,
    ) -> Result<Option<Value>, DomainError> {
        let replacement = expected.is_some_and(|old| {
            match (old["messages"].as_array(), record["messages"].as_array()) {
                (Some(before),Some(after)) => !after.starts_with(before),
                _ => true,
            }
        });
        self.save_with_task_evidence(record, expected, cap, false, replacement.then(Vec::new)).map(|(merged,_)| merged)
    }

    /// `task_update`: None leaves existing evidence untouched, empty revokes
    /// it, nonempty contains only freshly evicted authoritative user quotes.
    pub(crate) fn save_with_task_evidence(
        &self,
        mut record: Value,
        expected: Option<&Value>,
        cap: Option<usize>,
        task_capture: bool,
        mut task_update: Option<Vec<String>>,
    ) -> Result<(Option<Value>, bool), DomainError> {
        if let Some(limit) = cap {
            netcatty_catty_core::retain_messages(&mut record, limit);
        }
        let mut merged = None;
        let mut pending_task = None;
        let mut task_warning = false;
        let id = record["id"].clone();
        let conflict = || DomainError::Storage("Chat conflict. Reopen History and review before retrying.".into());
        self.0.edit_chat(id.as_str().ok_or_else(conflict)?, cap.map(|_| 1000), |latest| {
            let rows = latest.payload.ai_sessions.get_or_insert_with(Vec::new);
            let mut matches = rows.iter_mut().filter(|row| row["id"] == id);
            if let Some(row) = matches.next() {
                if matches.next().is_some() {return Err(conflict());}
                if Some(&*row) == expected {
                    *row = record
                } else {
                    let combined = concurrent::merge(expected.ok_or_else(conflict)?, row, &record, cap)
                        .ok_or_else(conflict)?;
                    if task_capture {
                        // The losing window's local projection may include
                        // requests already evicted by the winner. Compare
                        // the actual latest accepted lineage with the actual
                        // merged retention boundary, never append stale
                        // overlapping quote text as a newer restoration.
                        let kept: std::collections::HashSet<_> = combined["messages"].as_array()
                            .into_iter().flatten().filter_map(|m| m["id"].as_str()).collect();
                        let evicted = netcatty_transport::AiTurnRequest::retained_user_excerpts(
                            row["messages"].as_array().into_iter().flatten()
                                .filter(|m| m["role"] == "user" && m["cattyInputRejected"] != true
                                    && m["id"].as_str().is_some_and(|id| !kept.contains(id)))
                                .filter_map(|m| m["content"].as_str())
                        );
                        task_update = (!evicted.is_empty()).then_some(evicted);
                    }
                    *row = combined;
                    merged = Some(row.clone());
                }
            } else if expected.is_none() {
                rows.push(record);
            } else {
                return Err(DomainError::Storage(
                    "This chat was deleted in another window.".to_owned(),
                ));
            }
            if let Some(limit) = cap {
                self.retain_sessions(rows, limit)?;
                let saved = rows.iter().find(|row| row["id"] == id).ok_or_else(conflict)?;
                if merged.as_ref().is_some_and(|value| value != saved) {return Err(conflict());}
            }
            if let Some(key) = id.as_str() {
                if expected.is_none() {
                    self.forget_chat_authority(key)?;
                } else if expected.is_some_and(|old| old["contextCompaction"].is_object()
                    && netcatty_catty_core::stored_summary_digest(old) != rows.iter().find(|r|r["id"] == id).and_then(netcatty_catty_core::stored_summary_digest)) {
                    self.forget_summary(key)?;
                }
                if let Some(saved) = rows.iter().find(|r| r["id"] == id) {
                    let scope_changed = expected.is_some_and(|old| old["scope"] != saved["scope"] || old["agentId"] != saved["agentId"]);
                    if scope_changed || task_update.as_ref().is_some_and(Vec::is_empty) {
                        self.forget_task_evidence(key)?;
                    } else if let Some(excerpts) = task_update.as_deref() {
                        match self.stage_task_evidence(saved, excerpts) {
                            Ok(proof) => pending_task = proof,
                            Err(()) => task_warning = true,
                        }
                    }
                }
            }
            Ok(())
        })?;
        if let Some(proof) = pending_task {
            task_warning |= !super::chat_proof::publish_task_evidence(proof);
        }
        Ok((merged,task_warning))
    }
    pub(crate) fn merge_cloud_histories(
        &self,
        clouds: &[SyncPayload],
        preserve_deletions: bool,
    ) -> Result<(), DomainError> {
        use netcatty_domain::sync::{
            get_deleted_entity_ids, merge_sync_payloads, strip_ai_session_payload_for_sync, MergeSyncPayloadsOptions,
        };
        self.edit_chats(|current| {
            // Opting in is not an explicit restore. Ignore stale copies of local
            // deletions on every mirror, even when deletions are not propagated.
            let deleted = get_deleted_entity_ids(
                &current.payload, netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions,
            );
            let mut local = SyncPayload {
                ai_sessions: current.payload.ai_sessions.clone(),
                ..Default::default()
            };
            for cloud in clouds {
                let mut remote = SyncPayload {
                    ai_sessions: cloud
                        .ai_sessions
                        .as_deref()
                        .map(strip_ai_session_payload_for_sync),
                    sync_meta: cloud.sync_meta.clone(),
                    synced_at: cloud.synced_at,
                    ..Default::default()
                };
                if let Some(rows) = &mut remote.ai_sessions {
                    rows.retain(|row| !row["id"].as_str().is_some_and(|id| deleted.contains(id)));
                }
                local = merge_sync_payloads(
                    None,
                    &local,
                    &remote,
                    MergeSyncPayloadsOptions { preserve_deletions },
                )
                .payload;
            }
            if let Some(rows) = &mut local.ai_sessions {
                netcatty_domain::sync::restore_local_chat_bindings(
                    current.payload.ai_sessions.as_deref().unwrap_or_default(), rows,
                );
            }
            if current.payload.ai_sessions != local.ai_sessions {
                super::chat_proof::forget_all(self.0.root_dir())?;
            }
            current.payload.ai_sessions = local.ai_sessions;
            Ok(())
        })
    }
    pub(crate) fn rename(&self, id: &str, title: &str) -> Result<(), DomainError> {
        self.cancel_opening_title(id);
        self.0.edit_chat(id, None, |vault| {
            let row = vault
                .payload
                .ai_sessions
                .as_mut()
                .and_then(|rows| rows.iter_mut().find(|r| r["id"] == id))
                .ok_or_else(|| DomainError::Storage("The chat was deleted".into()))?;
            write_title(row, title, true);
            Ok(())
        })
    }
    pub(crate) fn delete(&self, id: &str) -> Result<(), DomainError> {
        self.remove_chats(&[id.to_owned()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn chat(id: &str, words: &[&str]) -> Value {
        json!({"id":id,"scope":{"type":"global"},"title":id,"agentId":"catty",
            "createdAt":1,"updatedAt":words.len(),"messages":words.iter().enumerate()
            .map(|(i,text)|json!({"id":text,"role":"user","content":text,"timestamp":i+1})).collect::<Vec<_>>()})
    }
    #[test]
    fn cloud_opt_in_preserves_rebinding_across_restart_and_honors_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().to_owned());
        let mut row = chat("a", &["one"]);
        row["scope"] = json!({"type":"terminal","targetId":"closed","hostIds":["first"]});
        row["scopeLabel"] = "Same name".into();
        row["scopeDangling"] = true.into();
        store.save(row.clone(), None).unwrap();
        for id in ["first-choice", "chosen"] {
            store.rebind_chat("a", json!({"type":"workspace","targetId":id}), Some("Same name")).unwrap();
        }
        row["scope"] = json!({"type":"workspace","targetId":"peer"});
        row["updatedAt"] = chrono::Utc::now().timestamp_millis().saturating_add(1000).into();
        row["title"] = "Remote title".into();
        let cloud = SyncPayload { ai_sessions: Some(vec![row]), ..Default::default() };
        store.merge_cloud_histories(std::slice::from_ref(&cloud), false).unwrap();
        let reopened = ChatSessionStore::new(dir.path().to_owned());
        let saved = &reopened.read().unwrap()[0];
        assert_eq!(saved["title"], "Remote title");
        assert_eq!(saved["scope"]["targetId"], "chosen");
        assert_eq!(saved["scopeOrigin"], json!({"type":"terminal","hostIds":["first"]}));
        assert_eq!(saved["workspaceNameSnapshot"], "Same name");
        assert!(saved.get("scopeDangling").is_none());
        reopened.delete("a").unwrap();
        store.merge_cloud_histories(&[SyncPayload::default(), cloud], false).unwrap();
        assert!(store.read().unwrap().is_empty());
    }
    #[test]
    fn writes_across_windows_keep_other_data_and_do_not_revive_deleted_chats() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let chats = ChatSessionStore::new(dir.clone());
        let first = chat("a", &["one"]);
        chats.save(first.clone(), None).unwrap();
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let threads = ["left", "right"].map(|word| {
            let store = ChatSessionStore::new(dir.clone());
            let expected = first.clone();
            let gate = gate.clone();
            std::thread::spawn(move || {
                gate.wait();
                store
                    .save(chat("a", &["one", word]), Some(&expected))
                    .unwrap()
            })
        });
        for thread in threads {
            thread.join().unwrap();
        }
        vault
            .upsert_host(Host {
                id: "fixture".into(),
                label: "host".into(),
                hostname: "example.invalid".into(),
                ..Default::default()
            })
            .unwrap();
        let current = chats.read().unwrap();
        let messages = current[0]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        for word in ["left", "right", "one"] {
            assert!(messages.iter().any(|m| m["id"] == word));
        }
        let mirrors = ["b", "c"].map(|id| SyncPayload {
            ai_sessions: Some(vec![chat(id, &["remote"])]),
            ..Default::default()
        });
        chats.merge_cloud_histories(&mirrors, false).unwrap();
        assert_eq!(chats.read().unwrap().len(), 3);
        chats.delete("a").unwrap();
        assert!(chats
            .save(chat("a", &["stale"]), Some(&current[0]))
            .is_err());
        let stale = SyncPayload { ai_sessions: Some(vec![first]), ..Default::default() };
        for preserve in [false, true] {
            chats.merge_cloud_histories(&[mirrors[0].clone(), stale.clone()], preserve).unwrap();
            assert!(chats.read().unwrap().iter().all(|row| row["id"] != "a"));
        }
        let reopened = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        assert!(reopened.payload().hosts.iter().any(|h| h.id == "fixture"));
        assert_eq!(reopened.payload().ai_sessions.as_ref().unwrap().len(), 2);
        assert!(reopened
            .payload()
            .ai_sessions
            .as_ref()
            .unwrap()
            .iter()
            .all(|s| s["id"] != "a"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
