use super::*;
use crate::chrome::sftp::state::TransferCloseAttempt;
use SftpTransferStatus::{Active, Paused, Pausing, Queued};

impl NetcattyShell {
    pub(in crate::shell) fn owned_transfer_roots(&self) -> impl Iterator<Item = &str> {
        self.sftp_state
            .transfers
            .iter()
            .filter(|t| {
                t.details.peer_window.is_none()
                    && t.details.parent_id.is_none()
                    && t.status.is_in_flight()
            })
            .map(|t| t.id.as_str())
    }

    pub(in crate::shell) fn transfer_close_is_current(&self) -> bool {
        self.sftp_state.close_pause.as_ref().is_some_and(|attempt| {
            self.owned_transfer_roots()
                .all(|id| attempt.roots.contains(id))
        })
    }

    pub(in crate::shell) fn prompt_transfer_close(&mut self, cx: &mut Context<Self>) {
        if self.sftp_state.close_pause.is_some() || self.app_locked {
            return;
        }
        let roots = self.owned_transfer_roots().map(str::to_owned).collect();
        let ids: Vec<_> = self
            .sftp_state
            .transfers
            .iter()
            .filter(|t| {
                t.details.peer_window.is_none()
                    && t.details.parent_id.is_none()
                    && matches!(t.status, Active | Queued)
                    && !t.details.packed_download()
                    && !t.reconnecting()
            })
            .map(|t| t.id.clone())
            .collect();
        for id in &ids {
            self.handle_sftp_action(SftpAction::PauseTransfer(id.clone()), cx);
        }
        let attempt = uuid::Uuid::new_v4();
        self.sftp_state.close_pause = Some(TransferCloseAttempt {
            id: attempt,
            roots,
            resume: ids,
        });
        self.check_transfer_close(cx);
        // Match the renderer deadline for both a stalled writer and a stale prompt.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.is_quitting
                    && shell
                        .sftp_state
                        .close_pause
                        .as_ref()
                        .is_some_and(|pending| pending.id == attempt)
                {
                    shell.cancel_transfer_close(cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::shell) fn check_transfer_close(&mut self, cx: &mut Context<Self>) {
        if self.sftp_state.close_pause.is_none() || self.pending_quit_transfers_count.is_some() {
            return;
        }
        if self.sftp_state.transfers.iter().any(|t| {
            t.details.peer_window.is_none()
                && t.details.parent_id.is_none()
                && !t.details.packed_download()
                && !t.reconnecting()
                && matches!(t.status, Active | Queued | Pausing)
        }) {
            return;
        }
        let count = self.sftp_state.active_transfers_count();
        if count == 0 {
            self.cancel_transfer_close(cx);
        } else {
            self.pending_quit_transfers_count = Some(count);
        }
        cx.notify();
    }

    pub(in crate::shell) fn cancel_transfer_close(&mut self, cx: &mut Context<Self>) {
        tray::transfer_quit::cancel(cx);
        self.pending_quit_transfers_count = None;
        self.transfers_confirmed_force_close = false;
        if let Some(attempt) = self.sftp_state.close_pause.take() {
            for id in attempt.resume {
                if self.sftp_state.transfers.iter().any(|row| {
                    row.id == id
                        && row.details.peer_window.is_none()
                        && matches!(row.status, Paused | Pausing)
                }) {
                    self.handle_sftp_action(SftpAction::ResumeTransfer(id), cx);
                }
            }
        }
        cx.notify();
    }
}
