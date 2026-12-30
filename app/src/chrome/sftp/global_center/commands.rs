use super::*;

impl Command {
    pub(crate) fn actions(
        self,
        state: &SftpWorkspaceState,
        task_id: Option<&str>,
    ) -> Vec<SftpAction> {
        let conflicts = state.conflict_index();
        let actions: Vec<_> = state
            .transfers
            .iter()
            .filter(|t| task_id.map_or(t.details.parent_id.is_none(), |id| id == t.id))
            .filter_map(|t| {
                self.action_for(t, conflicts.contains_key(t.id.as_str()), task_id.is_none())
            })
            .collect();
        if matches!(self, Self::CancelAll) && task_id.is_none() && actions.len() > 1 {
            vec![SftpAction::CancelTransferGroup(actions)]
        } else {
            actions
        }
    }

    pub fn action(self, item: &SftpTransferItem, conflict: bool) -> Option<SftpAction> {
        self.action_for(item, conflict, false)
    }

    // Electron counts a pending pause only after it failed. Once another
    // row enables Pause All, the command also targets pending pauses.
    pub(super) fn batch_eligible(self, item: &SftpTransferItem, conflict: bool) -> bool {
        item.details.parent_id.is_none()
            && !(self == Self::Pause
                && item.status == Status::Pausing
                && item.details.pause_failure.as_deref().is_none_or(str::is_empty))
            && self.action_for(item, conflict, true).is_some()
    }

    fn action_for(
        self,
        item: &SftpTransferItem,
        conflict: bool,
        batch: bool,
    ) -> Option<SftpAction> {
        if item.is_imported_history() {
            return None;
        }
        // A dedicated reconnect has no running writer or scheduler slot yet.
        if batch && self == Self::Pause {
            if item.details.owner_id.as_deref() == Some("dedicated-resume")
                && item.details.reconnect_required
            {
                return None;
            }
        } else if item.reconnecting() && matches!(self, Self::Pause | Self::Prioritize) {
            return None;
        }
        if matches!(self, Self::Resume | Self::Retry) && item.publication_unknown() {
            return None;
        }
        if item.details.packed_download() && !matches!(self, Self::Cancel | Self::CancelAll) {
            return None;
        }
        // Non-resumable staged replacements and temporary downloads can
        // still be cancelled. A previously parked live stream can be
        // continued explicitly, but must not participate in Resume All.
        if item.details.persisted_resumable() == Some(false)
            && (matches!(self, Self::Pause)
                || (matches!(self, Self::Resume) && (batch || item.pause_failed())))
        {
            return None;
        }
        let id = &item.id;
        if batch && self == Self::Pause
            && matches!(item.status, Status::Active | Status::Queued | Status::Pausing)
        {
            return Some(SftpAction::PauseTransfer(id.clone()));
        }
        if conflict {
            let resolution = match self {
                Self::Cancel => Resolution::Skip,
                Self::CancelAll if item.status.is_in_flight() => Resolution::Stop,
                _ => return None,
            };
            return Some(SftpAction::ResolveTransferConflict {
                id: id.clone(),
                resolution,
                apply_to_all: false,
            });
        }
        match (self, item.status) {
            (Self::Prioritize, Status::Queued) if !item.details.is_directory => {
                Some(SftpAction::PrioritizeTransfer(id.clone()))
            }
            (Self::Pause, s)
                if matches!(s, Status::Active | Status::Queued) || item.pause_failed() =>
            {
                Some(SftpAction::PauseTransfer(id.clone()))
            }
            (Self::Resume, Status::Paused) if item.details.reconnect_required => {
                Some(SftpAction::RetryTransfer(id.clone()))
            }
            // Resume All can withdraw a pending pause before the first write receipt.
            // Keep the individual resume button hidden until its pause is confirmed.
            (Self::Resume, Status::Pausing) if batch || item.pause_failed() => {
                Some(SftpAction::ResumeTransfer(id.clone()))
            }
            (Self::Resume, Status::Paused) => Some(SftpAction::ResumeTransfer(id.clone())),
            (Self::Resume, Status::Interrupted | Status::Attention)
                if !item.details.unpublished =>
            {
                Some(SftpAction::RetryTransfer(id.clone()))
            }
            (Self::Resume, Status::Failed)
                if item.details.checkpoint_bytes.unwrap_or_default() > 0
                    && !item.details.unpublished =>
            {
                Some(SftpAction::RetryTransfer(id.clone()))
            }
            (Self::Retry, Status::Failed) if item.details.persisted_retryable() != Some(false) => {
                // Reported progress is not a durable checkpoint. Only an
                // interrupted live panel upload can keep a verified prefix.
                let keep_prefix = item.details.checkpoint_bytes.is_some_and(|bytes| bytes > 0)
                    && item.details.parent_id.is_none()
                    && !item.details.restored
                    && item.details.owner_id.as_deref() != Some("background-agent")
                    && upload_lost_session(item);
                Some(if item.details.is_directory || keep_prefix {
                    SftpAction::RetryTransfer(id.clone())
                } else {
                    SftpAction::RestartFailedFile(id.clone())
                })
            }
            (Self::Cancel, s) if s.is_in_flight() => Some(SftpAction::CancelTransfer(id.clone())),
            (Self::CancelAll, s) if s.is_in_flight() => {
                Some(SftpAction::CancelTransferBatch(id.clone()))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn global_pause_all_distinguishes_button_eligibility_from_dispatch() {
    use Command::{Pause, Resume};
    let mut state = SftpWorkspaceState::seeded_for_test();
    let mut folder = state.transfers.remove(0);
    folder.details.parent_id = None;
    folder.details.is_directory = true;
    folder.status = Status::Pausing;
    folder.id = "pending".into();
    assert!(!Pause.batch_eligible(&folder, false));
    assert!(Resume.batch_eligible(&folder, false));
    assert!(Pause.action(&folder, false).is_none());

    let mut refused = folder.clone();
    refused.id = "refused".into();
    refused.details.pause_failure = Some(String::new());
    assert!(!Pause.batch_eligible(&refused, false));
    refused.details.pause_failure = Some("checkpoint failed".into());
    assert!(Pause.batch_eligible(&refused, false));
    assert!(Resume.batch_eligible(&refused, false));
    assert!(!Resume.batch_eligible(&refused, true));

    let mut child = refused.clone();
    child.id = "child".into();
    child.details.parent_id = Some("refused".into());
    assert!(!Pause.batch_eligible(&child, false));
    let mut reconnecting = refused.clone();
    reconnecting.id = "dedicated".into();
    reconnecting.details.owner_id = Some("dedicated-resume".into());
    reconnecting.details.reconnect_required = true;
    assert!(!Pause.batch_eligible(&reconnecting, false));
    let mut live = reconnecting.clone();
    live.details.owner_id = Some("main-sftp-view".into());
    live.id = "live".into();
    live.status = Status::Queued;
    live.details.pause_failure = None;
    assert!(Pause.batch_eligible(&live, true));

    state.transfers = vec![folder, refused, child, reconnecting, live];
    assert!(matches!(Pause.actions(&state, None).as_slice(), [
        SftpAction::PauseTransfer(first),
        SftpAction::PauseTransfer(second),
        SftpAction::PauseTransfer(third),
    ] if first == "pending" && second == "refused" && third == "live"));
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn global_transfer_batch_filters_terminal_rows_checkpoints_and_conflicts() {
    use Command::{CancelAll, Pause, Resume};
    let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    row.details.parent_id = None;
    for status in [Status::Queued, Status::Active, Status::Pausing, Status::Paused,
        Status::Interrupted, Status::Attention, Status::Failed, Status::Cancelled, Status::Completed]
    {
        row.status = status;
        row.details.checkpoint_bytes = Some(0);
        let cancellable = !matches!(status, Status::Failed | Status::Completed | Status::Cancelled);
        assert_eq!(CancelAll.batch_eligible(&row, false), cancellable);
        assert_eq!(CancelAll.batch_eligible(&row, true), cancellable);
        assert_eq!(Pause.batch_eligible(&row, false), matches!(status, Status::Active | Status::Queued));
        assert_eq!(Resume.batch_eligible(&row, false),
            matches!(status, Status::Pausing | Status::Paused | Status::Interrupted | Status::Attention));
        assert!(!Resume.batch_eligible(&row, true));
    }
    row.status = Status::Failed;
    row.details.checkpoint_bytes = Some(1);
    assert!(Resume.batch_eligible(&row, false));
    assert!(!Resume.batch_eligible(&row, true));
    row.details.unpublished = true;
    assert!(!Resume.batch_eligible(&row, false));
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn global_retry_resets_uncheckpointed_progress_even_after_live_upload_disconnect() {
    use SftpTransferDirection::{Download, LocalCopy, RemoteToRemote, Upload};
    let mut state = SftpWorkspaceState::seeded_for_test();
    let mut row = state.transfers.remove(0);
    row.status = Status::Failed;
    row.details = Default::default();
    row.details.owner_id = Some("main-sftp-view".into());
    row.error = Some("SFTP channel closed".into());
    row.transferred_bytes = 40;
    row.total_bytes = 100;
    let id = row.id.clone();
    for direction in [Upload, Download, RemoteToRemote, LocalCopy] {
        row.direction = direction;
        for checkpoint in [None, Some(0), Some(32)] {
            row.details.checkpoint_bytes = checkpoint;
            state.transfers = vec![row.clone()];
            let mut actions = Command::Retry.actions(&state, Some(&id));
            assert_eq!(actions.len(), 1);
            let action = actions.pop().unwrap();
            let resume = direction == Upload && checkpoint == Some(32);
            assert_eq!(matches!(action, SftpAction::RetryTransfer(_)), resume);
            state.apply(action);
            let queued = &state.transfers[0];
            assert_eq!(queued.status, Status::Queued);
            assert_eq!(queued.transferred_bytes, if resume { 40 } else { 0 });
            assert_eq!(queued.details.checkpoint_bytes, if resume { checkpoint } else { None });
            assert!(queued.error.is_none());
        }
    }
}
