//! Manual JSON backups (Electron aiSessionsBackup.ts / aiStateSnapshots.ts).
use super::chat_sessions::ChatSessionStore;
use netcatty_catty_core::{retain_messages, valid_chat};
use netcatty_domain::DomainError;
use serde_json::Value;
use std::{collections::HashSet, path::Path};

pub(crate) struct ImportContext {
    pub(crate) live_targets: HashSet<String>,
    pub(crate) active_chats: HashSet<String>,
    pub(crate) message_cap: Option<usize>,
}
#[derive(Default)]
pub(crate) struct ChatImport {
    previous: Vec<Value>,
    merged: Vec<Value>,
    revoke: HashSet<String>,
    cap: Option<usize>,
    pub(crate) changed: HashSet<String>,
    replacing: bool,
    pub(crate) counts: ImportCounts,
    pub(crate) messages: usize,
    pub(crate) attachments: usize,
    pub(crate) evicted: usize,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ImportCounts {
    pub(crate) added: usize,
    pub(crate) merged: usize,
    pub(crate) replaced: usize,
    pub(crate) skipped: usize,
}
impl ImportCounts {
    pub(crate) fn changed(self) -> usize {
        self.added + self.merged + self.replaced
    }
}

fn timestamp(row: &Value) -> f64 {
    row["updatedAt"].as_f64().unwrap_or(0.)
}
impl ChatSessionStore {
    pub(super) fn retain_sessions(
        &self,
        rows: &mut Vec<Value>,
        cap: usize,
    ) -> Result<(), DomainError> {
        if rows.len() > 1000 {
            super::chat_mirror::before_eviction(self.0.root_dir(), rows);
        }

        rows.sort_by(|left, right| timestamp(right).total_cmp(&timestamp(left)));
        for id in rows.iter().skip(1000).filter_map(|row| row["id"].as_str()) {
            self.forget_chat_authority(id)?;
        }
        rows.truncate(1000);
        for row in rows {
            if row["messages"].as_array().is_some_and(|m| m.len() > cap) {
                if let Some(id) = row["id"].as_str() {
                    self.forget_summary(id)?;
                }
            }
            retain_messages(row, cap);
        }
        Ok(())
    }

    pub(crate) fn export_backup(&self, path: &Path, only: Option<&str>) -> Result<(), DomainError> {
        let mut rows = self.read()?;
        if let Some(id) = only {
            rows.retain(|row| row["id"] == id);
        }
        let io = |e: std::io::Error| DomainError::Storage(e.to_string());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mut file = netcatty_transport::atomic_file::AtomicFile::new(path).map_err(io)?;
        file.append(b"[").map_err(io)?;
        for (index, mut row) in rows.into_iter().enumerate() {
            if index != 0 {
                file.append(b",").map_err(io)?;
            }
            self.0.expand_chat_files(&mut row, &mut (128 << 20))?;
            let raw = serde_json::to_vec(&row).map_err(|e| DomainError::Storage(e.to_string()))?;
            file.append(&raw).map_err(io)?;
        }
        file.append(b"]").map_err(io)?;
        file.publish(|| true).map_err(io)
    }
    #[cfg(test)]
    pub(crate) fn import_backup(
        &self,
        path: &Path,
        context: ImportContext,
    ) -> Result<usize, DomainError> {
        let plan = self.prepare_import(path, context)?;
        self.commit_import(plan)
    }

    #[cfg(test)]
    pub(crate) fn prepare_import(
        &self,
        path: &Path,
        context: ImportContext,
    ) -> Result<ChatImport, DomainError> {
        let imported = self.read_import(path, false)?;
        self.plan_import(imported, context, false, &HashSet::new())
    }

    pub(crate) fn read_import(
        &self,
        path: &Path,
        replace: bool,
    ) -> Result<Vec<Value>, DomainError> {
        let file = std::fs::File::open(path).map_err(|e| DomainError::Storage(e.to_string()))?;
        let Ok(Value::Array(rows)) =
            serde_json::from_reader::<_, Value>(std::io::BufReader::new(file))
        else {
            return Ok(Vec::new());
        };
        let imported = rows
            .into_iter()
            .filter(valid_chat)
            .map(|row| {
                let mut portable = netcatty_domain::sync::strip_ai_session_device_state(&row);
                if let Some(label) = row["workspaceNameSnapshot"].as_str() {
                    portable["workspaceNameSnapshot"] = label.into();
                }
                portable
            })
            .collect::<Vec<_>>();
        if replace && !imported.is_empty() {
            let old = self.read()?;
            let ids: HashSet<_> = imported.iter().filter_map(|r| r["id"].as_str()).collect();
            if old
                .iter()
                .any(|row| row["id"].as_str().is_some_and(|id| ids.contains(id)))
            {
                super::chat_mirror::before_replacement(self.0.root_dir(), &old)?;
            }
        }
        Ok(imported)
    }

    pub(crate) fn plan_import(
        &self,
        imported: Vec<Value>,
        context: ImportContext,
        replace: bool,
        streaming: &HashSet<String>,
    ) -> Result<ChatImport, DomainError> {
        if imported.is_empty() {
            return Ok(ChatImport::default());
        }
        let previous = self.read()?;
        let result =
            netcatty_domain::sync::plan_chat_import(&previous, &imported, replace, streaming);
        // Import cannot grant authority to replay a summary, even on an exact
        // export/import round trip. Transcript resets only track changed turns.
        let mut plan = ChatImport {
            previous,
            merged: result.sessions,
            changed: result.changed,
            revoke: result.accepted,
            replacing: replace && result.replaced > 0,
            counts: ImportCounts {
                added: result.added,
                merged: result.merged,
                replaced: result.replaced,
                skipped: result.skipped,
            },
            cap: context.message_cap.map(|n| n.clamp(50, 2000)),
            ..Default::default()
        };
        if plan.changed.is_empty() {
            return Ok(plan);
        }
        {
            let existing: HashSet<_> = plan
                .previous
                .iter()
                .filter_map(|r| r["id"].as_str())
                .collect();
            let saved = &mut plan.merged;
            saved.sort_by(|l, r| timestamp(r).total_cmp(&timestamp(l)));
            if let Some(cap) = plan.cap {
                plan.evicted = saved.len().saturating_sub(1000);
                for (index, row) in saved.iter().enumerate() {
                    let Some(items) = row["messages"].as_array() else {
                        continue;
                    };
                    let cut = if index >= 1000 {
                        items.len()
                    } else if items.len() > cap {
                        let mut preview = row.clone();
                        retain_messages(&mut preview, cap);
                        items.len() - preview["messages"].as_array().unwrap().len()
                    } else {
                        continue;
                    };
                    plan.messages += cut;
                    plan.attachments += items[..cut]
                        .iter()
                        .filter_map(|m| m["attachments"].as_array())
                        .map(Vec::len)
                        .sum::<usize>();
                }
            }
            let kept = saved.len() - plan.evicted;
            for row in &saved[kept..] {
                let Some(id) = row["id"].as_str() else {
                    continue;
                };
                // Rows outside retention never enter the imported snapshot.
                plan.revoke.remove(id);
                if plan.changed.remove(id) {
                    if !existing.contains(id) {
                        plan.counts.added -= 1;
                    } else if replace {
                        plan.counts.replaced -= 1;
                    } else {
                        plan.counts.merged -= 1;
                    }
                    plan.counts.skipped += 1;
                }
            }
            for row in &mut saved[..kept] {
                let Some(id) = row["id"].as_str() else {
                    continue;
                };
                if !plan.changed.contains(id) {
                    continue;
                }
                let active = context.active_chats.contains(id);
                let target = row["scope"]["targetId"].as_str().unwrap_or("");
                let live = target.is_empty() || context.live_targets.contains(target);
                if matches!(
                    row["scope"]["type"].as_str(),
                    Some("terminal" | "workspace")
                ) && !live
                    && !active
                {
                    row["scopeDangling"] = true.into();
                } else if live && row["scopeDangling"] == true {
                    row.as_object_mut().unwrap().remove("scopeDangling");
                }
            }
        }
        Ok(plan)
    }

    pub(crate) fn commit_import(&self, mut plan: ChatImport) -> Result<usize, DomainError> {
        if plan.changed.is_empty() && plan.revoke.is_empty() {
            return Ok(0);
        }
        if plan.replacing {
            // A running reply may have flushed between the first backup and planning.
            super::chat_mirror::before_replacement(self.0.root_dir(), &plan.previous)?;
        }
        self.0.edit_snapshot_if_changed(|vault| {
            if vault.payload.ai_sessions.as_deref().unwrap_or_default() != plan.previous {
                return Err(DomainError::Import(
                    "Chat history changed. Retry the import.".into(),
                ));
            }
            for id in &plan.changed {
                self.cancel_opening_title(id);
            }
            for id in plan.revoke {
                self.forget_chat_authority(&id)?;
            }
            if plan.changed.is_empty() {
                // Revocation only: preserve the original ordering and retention.
                return Ok(false);
            }
            if let Some(cap) = plan.cap {
                self.retain_sessions(&mut plan.merged, cap)?;
            }
            vault.payload.ai_sessions = Some(plan.merged);
            Ok(true)
        })?;
        if !plan.changed.is_empty() {
            super::chat_mirror::schedule(self.0.root_dir());
        }
        Ok(plan.counts.changed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chat_storage_backs_up_full_lists_before_eviction_and_preserves_tool_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let mut rows = (0..1000)
            .map(|i| json!({"id":format!("chat-{i}"),"updatedAt":i,"messages":[]}))
            .collect::<Vec<_>>();
        let mut messages = (0..54)
            .map(|i| json!({"id":format!("m{i}"),"role":"user","content":"ok"}))
            .collect::<Vec<_>>();
        messages[2] = json!({"id":"m2","role":"assistant","toolCalls":[{"id":"call"}]});
        messages[3]["role"] = "tool".into();
        messages[4]["role"] = "tool".into();
        rows[10]["messages"] = messages.clone().into();
        rows[10]["contextCompaction"] = json!({"compactedMessageCount":12});
        store
            .0
            .edit_snapshot(|snapshot| {
                snapshot.payload.ai_sessions = Some(rows);
                Ok(())
            })
            .unwrap();
        for i in 1000..1006 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            store
                .save_with_retention(
                    json!({"id":format!("chat-{i}"),"updatedAt":i,"messages":[]}),
                    None,
                    Some(50),
                )
                .unwrap();
            if i == 1000 {
                let path = std::fs::read_dir(dir.path().join("ai-sessions-backup"))
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                let backup: Vec<Value> =
                    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                assert_eq!(backup.len(), 1001);
                assert!(backup.iter().any(|r| r["id"] == "chat-0"));
                assert_eq!(
                    backup.iter().find(|r| r["id"] == "chat-10").unwrap()["messages"],
                    json!(messages)
                );
            }
        }
        let saved = store.read().unwrap();
        assert_eq!(saved.len(), 1000);
        assert_eq!(saved[0]["id"], "chat-1005");
        let with_tool = saved.iter().find(|r| r["id"] == "chat-10").unwrap();
        assert_eq!(with_tool["messages"][0]["id"], "m2");
        assert_eq!(with_tool["contextCompaction"]["compactedMessageCount"], 10);
        assert_eq!(
            std::fs::read_dir(dir.path().join("ai-sessions-backup"))
                .unwrap()
                .count(),
            5
        );
    }

    #[test]
    fn import_skips_revocation_for_rows_outside_retention() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let imported = (0..=1000)
            .map(|i| json!({"id":format!("chat-{i}"),"updatedAt":i,"messages":[]}))
            .collect();
        let context = ImportContext {
            active_chats: HashSet::new(),
            live_targets: HashSet::new(),
            message_cap: Some(50),
        };
        let plan = store.plan_import(imported, context, false, &HashSet::new()).unwrap();
        assert_eq!(plan.counts.skipped, 1);
        assert_eq!(plan.revoke, plan.changed);
        assert!(!plan.revoke.contains("chat-0"));
    }

    #[test]
    fn replacement_requires_recoverable_backup_and_merge_ignores_streaming_chats() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("profile");
        let store = ChatSessionStore::new(root.clone());
        let before = json!({
            "id":"c","title":"local","agentId":"catty","scope":{"type":"global"},
            "updatedAt":2,"messages":[{"id":"a","timestamp":1,"role":"user","content":"local turn"}]
        });
        store.save(before.clone(), None).unwrap();
        let incoming = json!({
            "id":"c","title":"remote","agentId":"catty","scope":{"type":"global"},
            "updatedAt":3,"externalSessionId":"foreign",
            "messages":[{"id":"b","timestamp":2,"role":"user","content":"restored turn"}]
        });
        let file = dir.path().join("archive.json");
        std::fs::write(&file, serde_json::to_vec(&[incoming]).unwrap()).unwrap();
        let backup = root.join("ai-sessions-backup");
        std::fs::write(&backup, b"not a directory").unwrap();
        assert!(store.read_import(&file, true).is_err());
        let rows = store.read_import(&file, false).unwrap();
        assert!(rows[0].get("externalSessionId").is_none());
        let context = ImportContext {
            active_chats: HashSet::new(),
            live_targets: HashSet::new(),
            message_cap: None,
        };
        let plan = store
            .plan_import(rows, context, false, &HashSet::from(["c".into()]))
            .unwrap();
        assert_eq!(plan.counts.skipped, 1);
        assert_eq!(store.commit_import(plan).unwrap(), 0);
        assert_eq!(store.read().unwrap(), [before]);
    }

    #[test]
    fn backup_retention_keeps_tool_results_with_calls_and_honors_cloud_setting() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        let store = ChatSessionStore::new(root.clone());
        let mut messages: Vec<_> = (0..54)
            .map(|i| json!({"id":format!("m{i}"),"role":"user","content":"saved","timestamp":i}))
            .collect();
        messages[2]["role"] = json!("assistant");
        messages[2]["toolCalls"] = json!([{"id":"tool","name":"read"}]);
        messages[3]["role"] = json!("tool");
        messages[4]["role"] = json!("tool");
        let imported = json!([{"id":"c","title":"test","agentId":"catty","scope":{"type":"terminal","targetId":"a"},"scopeDangling":true,
            "messages":messages,"contextCompaction":{"compactedMessageCount":11},"updatedAt":42}]);
        let file = dir.path().join("native.json");
        std::fs::write(&file, serde_json::to_vec(&imported).unwrap()).unwrap();
        let context = |cap| ImportContext {
            active_chats: HashSet::new(),
            live_targets: ["a".to_owned()].into_iter().collect(),
            message_cap: cap,
        };
        let plan = store.prepare_import(&file, context(Some(50))).unwrap();
        assert_eq!(plan.messages, 2);
        assert!(store.read().unwrap().is_empty());
        let stale = store.prepare_import(&file, context(Some(50))).unwrap();
        assert_eq!(store.commit_import(plan).unwrap(), 1);
        assert!(store.commit_import(stale).is_err());
        let saved = store.read().unwrap().remove(0);
        assert_eq!(saved["messages"].as_array().unwrap().len(), 52);
        assert_eq!(saved["messages"][0]["id"], "m2");
        assert_eq!(saved["contextCompaction"]["compactedMessageCount"], 9);
        assert!(saved.get("scopeDangling").is_none());
        let synced = store.prepare_import(&file, context(None)).unwrap();
        assert_eq!(synced.messages, 0);
        assert_eq!(store.commit_import(synced).unwrap(), 1);
        assert_eq!(
            store.read().unwrap()[0]["messages"].as_array(),
            Some(&messages)
        );
        std::fs::write(&file, b"malformed").unwrap();
        assert_eq!(store.import_backup(&file, context(None)).unwrap(), 0);
        assert_eq!(
            store.read().unwrap()[0]["messages"].as_array(),
            Some(&messages)
        );
    }
}
