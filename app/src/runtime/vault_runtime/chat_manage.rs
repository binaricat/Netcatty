use super::chat_sessions::ChatSessionStore;
use netcatty_domain::{
    DomainError,
    models::{CloudSyncPayloadEntityKey, SyncDeletionRecord, SyncReliabilityMeta},
};
use serde_json::Value;
use std::collections::HashSet;

impl ChatSessionStore {
    /// Return the records whose workspace scope moved to the surviving terminal.
    pub(crate) fn handoff_workspace(
        &self,
        workspace: &str,
        survivor: &str,
        active: Option<&str>,
    ) -> Result<(i64, HashSet<String>), DomainError> {
        let time = chrono::Utc::now().timestamp_millis();
        let mut changed = HashSet::new();
        self.edit_chats(|vault| {
            for row in vault.payload.ai_sessions.iter_mut().flatten() {
                let Some(id) = row["id"].as_str().map(str::to_owned) else {
                    continue;
                };
                let scope = &row["scope"];
                let native = scope["type"] == "workspace" && scope["targetId"] == workspace;
                let inherited = active == Some(id.as_str())
                    && scope["type"] == "terminal"
                    && scope["targetId"]
                        .as_str()
                        .is_some_and(|id| !id.is_empty() && id != survivor);
                if native || inherited {
                    self.forget_chat_authority(&id)?;
                    row["scope"]["type"] = "terminal".into();
                    row["scope"]["targetId"] = survivor.into();
                    row["updatedAt"] = time.into();
                    changed.insert(id);
                }
            }
            Ok(())
        })?;
        Ok((time, changed))
    }
    pub(crate) fn keep_closed_member_chat(
        &self,
        id: &str,
        owner: &str,
        workspace: &str,
    ) -> Result<(), DomainError> {
        self.0.edit_chat(id, None, |vault| {
            if let Some(chat) = vault.payload.ai_sessions.iter_mut().flatten().find(|row| {
                row["id"] == id
                    && row["scope"]["type"] == "terminal"
                    && row["scope"]["targetId"] == owner
            }) {
                self.forget_chat_authority(id)?;
                chat["scope"]["type"] = "workspace".into();
                chat["scope"]["targetId"] = workspace.into();
            }
            Ok(())
        })
    }

    pub(crate) fn retarget_departed_member(
        &self,
        id: &str,
        survivors: &[String],
        target: &str,
    ) -> Result<Option<i64>, DomainError> {
        let mut time = None;
        self.0.edit_chat(id, None, |vault| {
            let Some(chat) = vault
                .payload
                .ai_sessions
                .iter_mut()
                .flatten()
                .find(|row| row["id"] == id)
            else {
                return Ok(());
            };
            if chat["scope"]["type"] == "terminal"
                && chat["scope"]["targetId"]
                    .as_str()
                    .is_some_and(|t| !t.is_empty() && !survivors.iter().any(|s| s == t))
            {
                let now = chrono::Utc::now().timestamp_millis();
                self.forget_chat_authority(id)?;
                chat["scope"]["targetId"] = target.into();
                chat["updatedAt"] = now.into();
                time = Some(now);
            }
            Ok(())
        })?;
        Ok(time)
    }

    pub(crate) fn remove_chats(&self, ids: &[String]) -> Result<(), DomainError> {
        let ids: HashSet<_> = ids.iter().map(String::as_str).collect();
        for id in &ids { self.cancel_opening_title(id); }
        let time = chrono::Utc::now().timestamp_millis();
        let remove = |vault: &mut super::VaultSnapshot| {
            let mut removed = Vec::new();
            let Some(rows) = vault.payload.ai_sessions.as_mut() else {
                return Ok(());
            };
            rows.retain(|row| {
                let Some(id) = row["id"].as_str().filter(|id| ids.contains(*id)) else {
                    return true;
                };
                removed.push(id.to_owned());
                false
            });
            for id in &removed {
                self.forget_chat_authority(id)?;
            }
            if removed.is_empty() {
                return Ok(());
            }
            let meta = vault
                .payload
                .sync_meta
                .get_or_insert_with(|| SyncReliabilityMeta {
                    schema_version: 1,
                    generated_at: time,
                    device_id: None,
                    base_synced_at: None,
                    local_changed: true,
                    deletions: Vec::new(),
                    change_summary: Default::default(),
                });
            meta.local_changed = true;
            meta.generated_at = time;
            meta.change_summary.has_local_changes = true;
            meta.deletions.retain(|r| {
                r.entity_type != CloudSyncPayloadEntityKey::AiSessions
                    || !ids.contains(r.id.as_str())
            });
            meta.deletions
                .extend(removed.into_iter().map(|id| SyncDeletionRecord {
                    entity_type: CloudSyncPayloadEntityKey::AiSessions,
                    id,
                    deleted_at: time,
                    device_id: meta.device_id.clone(),
                }));
            Ok(())
        };
        if ids.len() == 1 {
            self.0.edit_chat(ids.iter().next().unwrap(), None, remove)?;
        } else {
            self.edit_chats(remove)?;
        }
        crate::shell::ai_context::jobs::delete_chats(self.0.root_dir(), ids.iter().copied());
        netcatty_transport::ai::ToolOutputProfile::delete_chats(self.0.root_dir(), ids);
        Ok(())
    }
    pub(crate) fn rebind_chat(
        &self,
        id: &str,
        scope: Value,
        name: Option<&str>,
    ) -> Result<(), DomainError> {
        self.rebind_if(id,scope,name,|_|true).map(|_|())
    }
    pub(crate) fn rebind_if(&self,id:&str,scope:Value,name:Option<&str>,eligible: impl FnOnce(&Value)->bool)->Result<bool,DomainError>{
        let mut applied=false;
        self.0.edit_chat(id, None, |vault| {
            let chat = vault
                .payload
                .ai_sessions
                .as_mut()
                .and_then(|rows| rows.iter_mut().find(|r| r["id"] == id))
                .ok_or_else(|| DomainError::Storage("Chat was deleted".into()))?;
            if !eligible(chat){return Ok(());}
            self.forget_chat_authority(id)?;
            applied=true;
            if let Some(origin) = netcatty_domain::sync::ai_session_scope_origin(chat) {
                chat["scopeOrigin"] = origin;
            }
            let Some(row) = chat.as_object_mut() else {
                return Err(DomainError::Storage("Invalid chat".into()));
            };
            row.remove("scopeDangling");
            row.remove("workspaceNameSnapshot");
            if scope["type"] == "workspace" {
                if let Some(title) = name.filter(|s| !s.is_empty()) {
                    row.insert("workspaceNameSnapshot".into(), title.into());
                }
            }
            row.insert("scope".into(), scope);
            row.insert(
                "updatedAt".into(),
                chrono::Utc::now().timestamp_millis().into(),
            );
            Ok(())
        })?;
        Ok(applied)
    }
}

use super::chat_sessions::{TitleChange, protected_title_version, write_title};

impl ChatSessionStore {
    pub(crate) fn promote_opening_title(&self, id: &str, expected: &str, title: &str) -> Result<bool, DomainError> {
        Ok(self.apply_generated_title(id, expected, None, title)? == TitleChange::Updated)
    }

    pub(crate) fn apply_generated_title(
        &self,
        id: &str,
        expected: &str,
        approval: Option<i64>,
        title: &str,
    ) -> Result<TitleChange, DomainError> {
        let mut result = TitleChange::Missing;
        self.0.edit_chat(id, None, |vault| {
            let Some(chat) = vault.payload.ai_sessions.as_mut()
                .and_then(|rows| rows.iter_mut().find(|r| r["id"] == id))
            else { return Ok(()); };
            result = if chat["title"].as_str().unwrap_or_default() != expected
                || protected_title_version(chat) != approval
            {
                TitleChange::Changed
            } else if title == expected {
                TitleChange::Unchanged
            } else {
                write_title(chat, title, approval.is_some());
                TitleChange::Updated
            };
            Ok(())
        })?;
        Ok(result)
    }
}
