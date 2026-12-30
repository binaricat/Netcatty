//! Mirror the owning shell's accepted transfer state, not raw progress. A
//! stale pause receipt must be rejected once, before any window sees it.
use super::*;
use crate::chrome::sftp::state::SftpTransferItem;

#[derive(Default)]
struct TransferWindows(HashMap<PathBuf, HashMap<u64, WeakEntity<NetcattyShell>>>);
impl Global for TransferWindows {}

fn peers(root: &std::path::Path, me: u64, cx: &App) -> Vec<WeakEntity<NetcattyShell>> {
    cx.try_global::<TransferWindows>()
        .and_then(|all| all.0.get(root))
        .into_iter()
        .flatten()
        .filter(|(id, _)| **id != me)
        .map(|(_, shell)| shell.clone())
        .collect()
}

fn accept(
    shell: &mut NetcattyShell,
    rows: &[SftpTransferItem],
    from: u64,
    cx: &mut Context<NetcattyShell>,
) {
    let visible = shell.active_tab_id == SFTP_TAB_ID
        || shell.top_bar_popover == Some(TopBarPopover::TransferCenter);
    let state = &mut shell.sftp_state;
    let badge = (!visible).then(|| global_center::badge(&state.transfers));
    for row in rows.iter().rev() {
        let mut copy = row.clone();
        copy.details.peer_window = Some(from);
        state.user_paused.remove(&row.id);
        if let Some(existing) = state.transfers.iter_mut().find(|t| t.id == row.id) {
            *existing = copy;
        } else {
            state.transfers.insert(0, copy);
        }
    }
    if visible || badge != Some(global_center::badge(&state.transfers)) {
        cx.notify();
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn register_transfer_window(
        root: PathBuf,
        cx: &mut Context<Self>,
    ) -> Subscription {
        if !cx.has_global::<TransferWindows>() {
            cx.set_global(TransferWindows::default());
        }
        let me = cx.entity_id().as_u64();
        let this = cx.weak_entity();
        let existing = peers(&root, me, cx);
        cx.global_mut::<TransferWindows>()
            .0
            .entry(root.clone())
            .or_default()
            .insert(me, this.clone());
        // A peer can be constructed inside its parent's update. Wait until
        // both shells are mounted before replacing cold "interrupted" rows.
        cx.defer(move |cx| {
            for peer in existing {
                let Some(owner) = peer.upgrade() else {
                    continue;
                };
                let rows: Vec<_> = owner
                    .read(cx)
                    .sftp_state
                    .transfers
                    .iter()
                    .filter(|t| {
                        t.details.peer_window.is_none()
                            && (t.details.prompt.is_some()
                                || (matches!(
                                    t.status,
                                    SftpTransferStatus::Queued
                                        | SftpTransferStatus::Active
                                        | SftpTransferStatus::Pausing
                                        | SftpTransferStatus::Paused
                                ) && !t.details.reconnect_required))
                    })
                    .cloned()
                    .collect();
                if !rows.is_empty() {
                    let _ = this.update(cx, |shell, cx| {
                        accept(shell, &rows, owner.entity_id().as_u64(), cx)
                    });
                }
            }
        });
        cx.on_release(move |_, cx| {
            let Some(windows) = cx.global_mut::<TransferWindows>().0.get_mut(&root) else {
                return;
            };
            windows.remove(&me);
            if windows.is_empty() {
                cx.global_mut::<TransferWindows>().0.remove(&root);
                return;
            }
            let others = peers(&root, me, cx);
            cx.defer(move |cx| {
                for other in others {
                    let _ = other.update(cx, |shell, cx| {
                        // A pending choice has no runnable handle once its owner
                        // closes. Never offer to resume it without a decision.
                        shell.sftp_state.transfers.retain(|row| {
                            row.details.peer_window != Some(me) || row.details.prompt.is_none()
                        });
                        for row in shell
                            .sftp_state
                            .transfers
                            .iter_mut()
                            .filter(|t| t.details.peer_window == Some(me))
                        {
                            row.details.peer_window = None;
                            if !row.status.is_clearable() {
                                row.status = SftpTransferStatus::Interrupted;
                                row.speed_bytes_per_sec = 0;
                                row.details.reconnect_required = true;
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
    }

    pub(in crate::shell) fn share_transfer(
        &self,
        id: &str,
        children: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.settings_profile() else {
            return;
        };
        let me = cx.entity_id().as_u64();
        let others = peers(root, me, cx);
        if others.is_empty() {
            return;
        }
        let rows: Vec<_> = self
            .sftp_state
            .transfers
            .iter()
            .filter(|row| {
                row.details.peer_window.is_none()
                    && (row.id == id || (children && row.details.parent_id.as_deref() == Some(id)))
            })
            .cloned()
            .collect();
        if rows.is_empty() {
            return;
        }
        cx.defer(move |cx| {
            for other in others {
                let _ = other.update(cx, |shell, cx| accept(shell, &rows, me, cx));
            }
        });
    }

    pub(in crate::shell) fn share_transfer_removal(&self, ids: &[String], cx: &mut Context<Self>) {
        let Some(root) = self.settings_profile() else {
            return;
        };
        let others = peers(root, cx.entity_id().as_u64(), cx);
        if others.is_empty() {
            return;
        }
        let ids = ids.to_vec();
        cx.defer(move |cx| {
            for other in others {
                let _ = other.update(cx, |shell, cx| {
                    shell.sftp_controller.release_retired_transfers(&ids);
                    let removed = ids.iter().cloned().collect();
                    shell.sftp_state.forget_transfers(&removed);
                    shell.transfer_expanded.retain(|id| !removed.contains(id));
                    cx.notify();
                });
            }
        });
    }

    pub(super) fn hold_transfer_admissions(&self, cx: &Context<Self>) -> Vec<impl Drop + 'static> {
        let mut holds = vec![self.sftp_controller.hold_transfer_admission()];
        if let Some(root) = self.settings_profile() {
            for peer in peers(root, cx.entity_id().as_u64(), cx) {
                if let Some(owner) = peer.upgrade() {
                    holds.push(owner.read(cx).sftp_controller.hold_transfer_admission());
                }
            }
        }
        holds
    }

    pub(super) fn route_transfer_control(
        &self,
        id: &str,
        action: &SftpAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(owner) = self
            .sftp_state
            .transfers
            .iter()
            .find(|row| row.id == id)
            .and_then(|row| row.details.peer_window)
        else {
            return false;
        };
        let Some(root) = self.settings_profile() else {
            return true;
        };
        let peer = cx
            .try_global::<TransferWindows>()
            .and_then(|all| all.0.get(root))
            .and_then(|windows| windows.get(&owner))
            .cloned();
        if let Some(peer) = peer.filter(|_| !self.app_locked) {
            let prompt = self.sftp_state.conflict_prompt(id).cloned();
            let _ = peer.update(cx, |shell, cx| {
                if matches!(action, SftpAction::ResolveTransferConflict { .. }) {
                    let Some(observed) = prompt else { return };
                    if !shell
                        .sftp_state
                        .conflict_prompt(id)
                        .is_some_and(|active| Arc::ptr_eq(active, &observed))
                        || shell.sftp_state.inline_conflict(id).is_none()
                    {
                        return;
                    }
                } else if shell.sftp_state.conflict_prompt(id).is_some() {
                    return;
                }
                if !shell.app_locked
                    && !shell.is_quitting
                    && shell.sftp_state.transfers.iter().any(|t| {
                        t.id == id && t.details.peer_window.is_none() && !t.status.is_clearable()
                    })
                {
                    shell.handle_sftp_action(action.clone(), cx);
                }
            });
        }
        true
    }
}
