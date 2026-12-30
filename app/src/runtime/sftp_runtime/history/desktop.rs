//! Only tasks created in this process can own a transfer or a file receipt.
use super::*;
use crate::chrome::sftp::state::IMPORTED_TRANSFER_PREFIX;
use std::collections::HashSet;

pub(super) fn display_only(tasks: &mut Vec<PersistedTransferTask>, cold: &HashSet<String>) {
    use crate::chrome::sftp::transfer_center::sanitize_sftp_transfer_task;
    let mut seen = HashSet::new();
    tasks.retain_mut(|task| {
        if !cold.contains(&task.id) {
            return true;
        }
        if !seen.insert(task.id.clone()) {
            return false;
        }
        let Some(restored) = sanitize_sftp_transfer_task(task.clone(), true, None) else {
            return false;
        };
        *task = restored;
        task.parent_task_id = task
            .parent_task_id
            .as_ref()
            .filter(|p| cold.contains(*p) && **p != task.id)
            .map(|p| format!("{IMPORTED_TRANSFER_PREFIX}{p}"));
        task.id.insert_str(0, IMPORTED_TRANSFER_PREFIX);
        task.save_as_receipt = None;
        task.owner_id = None;
        task.directory_entry_identity = None;
        task.directory_entry_index = None;
        task.retryable = Some(false);
        task.resumable = Some(false);
        task.source_connection_id.clear();
        task.target_connection_id.clear();
        task.target_host_id = None;
        task.target_connection_key = None;
        task.source_host_id = None;
        task.source_last_modified = None;
        task.control_kind = None;
        task.checkpoint_bytes = None;
        task.directory_checkpoint = None;
        task.conflict = None;
        task.preflight_stat_skipped = None;
        task.lifecycle_epoch = None;
        task.packed_target_paths = None;
        task.phase = None;
        // Electron can store instructions to resume in an interrupted row's
        // error text. Only the localized, non-actionable status applies here.
        if task.status == Status::Interrupted {
            task.error = None;
        }
        task.reconnect_required = Some(false);
        task.speed = 0;
        true
    });
}

// Keep untouched Electron records verbatim, including fields unknown to GPUI.
pub(super) fn encode(mut original: serde_json::Value, tasks: &[PersistedTransferTask]) -> String {
    let mut keep = HashSet::new();
    let mut live = Vec::new();
    for task in tasks {
        if let Some(id) = task.id.strip_prefix(IMPORTED_TRANSFER_PREFIX) {
            keep.insert(id);
        } else {
            live.push(task.clone());
        }
    }
    let mut next: serde_json::Value =
        serde_json::from_str(&serialize_sftp_transfer_center(&live)).unwrap();
    let rows = original["tasks"].as_array_mut().unwrap();
    rows.retain(|row| row["id"].as_str().is_some_and(|id| keep.remove(id)));
    rows.append(next["tasks"].as_array_mut().unwrap());
    original.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::sftp::global_center::Command;
    use serde_json::json;

    #[test]
    fn shared_history_is_display_only_and_preserves_untouched_rows() {
        let root = tempfile::tempdir().unwrap();
        let journal = TransferHistory::new(root.path());
        let row = |id: &str, status: &str| {
            json!({
                "id":id,"fileName":id,"sourcePath":"/source","targetPath":"/destination","status":status,
                "direction":"download","startTime":now(),"speed":17,"totalBytes":100,"transferredBytes":32,
                "retryable":true,"resumable":true,"checkpointBytes":32,
                "sourceConnectionId":"host:forbidden","targetConnectionKey":"key-forbidden",
                "password":"secret-forbidden","stagedTargetPath":"stage-forbidden"
            })
        };
        let mut packed = row("packed", "queued");
        packed["controlKind"] = "packed-download".into();
        let mut folder = row("folder", "paused");
        folder["isDirectory"] = true.into();
        folder["error"] = "Transfer is no longer active. Resume will reconnect.".into();
        let mut child = row("child", "completed");
        child["parentTaskId"] = "folder".into();
        let mut expired = row("expired", "completed");
        expired["startTime"] = 1.into();
        let raw=json!({"version":1,"tasks":[folder,child,packed,row("live","transferring"),row("failed","failed"),row("done","completed"),row("done","completed"),expired,{}]}).to_string();
        let mut tasks = deserialize_sftp_transfer_center(Some(&raw), false, None).tasks;
        let cold = tasks.iter().map(|t| t.id.clone()).collect();
        display_only(&mut tasks, &cold);
        let stored = serialize_sftp_transfer_center(&tasks);
        std::fs::write(&journal.0, &stored).unwrap();
        assert!(!stored.contains("forbidden"));
        assert!(!stored.contains("checkpointBytes"));
        let rows = journal.items().unwrap();
        assert_eq!(rows.len(), 6);
        let find = |name: &str| rows.iter().find(|row| row.file_name == name).unwrap();
        assert_eq!(find("folder").status, SftpTransferStatus::Interrupted);
        assert!(find("folder").error.is_none());
        assert_eq!(
            find("child").details.parent_id.as_deref(),
            Some(find("folder").id.as_str())
        );
        assert_eq!(find("live").status, SftpTransferStatus::Interrupted);
        assert_eq!(find("packed").status, SftpTransferStatus::Cancelled);
        assert_eq!(find("failed").status, SftpTransferStatus::Failed);
        assert_eq!(find("done").status, SftpTransferStatus::Completed);
        // A current transfer can enable Resume All without authorizing any cold row.
        let mut state = crate::chrome::sftp::state::SftpWorkspaceState::seeded_for_test();
        let mut current = state.transfers.remove(0);
        current.status = SftpTransferStatus::Interrupted;
        current.details.parent_id = None;
        let id = current.id.clone();
        state.transfers = rows.clone();
        state.transfers.push(current);
        assert!(matches!(Command::Resume.actions(&state, None).as_slice(),
            [crate::chrome::sftp::SftpAction::RetryTransfer(target)] if target == &id));
        for item in &rows {
            assert!(item.can_dismiss() && !item.can_retry());
            assert_eq!(item.speed_bytes_per_sec, 0);
            assert!(!item.details.reconnect_required);
            assert!(item.details.target_connection_id.is_none());
            assert!(journal.recoverable(&item.id).unwrap().is_none());
            for cmd in [
                Command::Pause,
                Command::Resume,
                Command::Retry,
                Command::Cancel,
                Command::CancelAll,
                Command::Prioritize,
            ] {
                assert!(cmd.action(item, false).is_none());
            }
        }
        journal
            .clear(
                &rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>(),
                &Default::default(),
            )
            .unwrap();
        assert!(journal.items().unwrap().is_empty());
        let original: serde_json::Value = serde_json::from_str(&raw).unwrap();
        tasks.retain(|t| t.file_name == "folder");
        let encoded = encode(original.clone(), &tasks);
        let saved: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(saved["tasks"], json!([original["tasks"][0]]));
        assert_eq!(encode(saved, &[]), serialize_sftp_transfer_center(&[]));
    }
}
