use super::*;
use crate::runtime::sftp_runtime::{DeleteError, DeleteMode};
#[cfg(test)]
use netcatty_transport::TransportError;

use super::mutation::session_lost;

// Electron presents a single rejection. Keep distinct failures from the
// completed batch, but avoid repeating one server denial for every row.
fn delete_details(errors: &[DeleteError], messages: crate::chrome::i18n::Messages) -> String {
    errors
        .iter()
        .map(|err| err.message(messages))
        .collect::<indexmap::IndexSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join("\n")
}

impl NetcattyShell {
    pub(super) fn confirm_sftp_delete(&mut self, cx: &mut Context<Self>) {
        let Some(SftpModalState::DeleteConfirm {
            request,
            session,
            side,
            tab_id,
            fs_key,
            directory,
            targets,
            is_deleting: false,
            ..
        }) = self.sftp_state.active_modal.clone()
        else {
            return;
        };
        let ctrl = self.sftp_controller.clone();
        let Some(session) = self.mutation_session(side, &tab_id, &fs_key, session) else {
            self.dismiss_disconnected_mutation(cx);
            return;
        };
        self.sftp_state.apply(SftpAction::ConfirmDelete);
        cx.notify();
        let tokio = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let key = fs_key.clone();
            let paths = targets.clone();
            let bound = session.clone();
            let mode = if side == SftpPaneSide::Sidebar {
                DeleteMode::Sidebar
            } else {
                DeleteMode::Pane
            };
            let outcome = tokio
                .spawn(async move { ctrl.delete_paths_for_session(&key, &paths, bound, mode).await })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let current = matches!(&shell.sftp_state.active_modal,
                Some(SftpModalState::DeleteConfirm { request:id, is_deleting:true,.. }) if *id==request);
                if !shell
                    .sftp_controller
                    .session(&fs_key)
                    .is_ok_and(|live| Arc::ptr_eq(&live, &session))
                {
                    if current {
                        shell.dismiss_disconnected_mutation(cx);
                    }
                    return;
                }
                let messages = crate::chrome::i18n::Messages::current(cx);
                let (remaining, error, lost) = match outcome {
                    Ok(Ok(batch)) => {
                        for (dir, entries) in batch.listings {
                            if shell
                                .sftp_controller
                                .listing_is_current(&fs_key, &dir, &entries)
                            {
                                shell
                                    .sftp_state
                                    .set_directory_entries(&fs_key, &dir, entries);
                            }
                        }
                        if let Some(tab) = shell
                            .sftp_state
                            .request_tab_mut(side, &tab_id)
                            .filter(|t| t.fs_key == fs_key)
                        {
                            tab.reconcile_deleted(&targets, &batch.remaining);
                            if side == SftpPaneSide::Sidebar {
                                shell.sync_sidebar_selection(&tab_id);
                            }
                        }
                        let lost = batch.errors.iter().any(|e| match e {
                            DeleteError::Delete(err) | DeleteError::Refresh(err) => {
                                session_lost(err)
                            }
                        });
                        let message = (!batch.errors.is_empty()).then(|| {
                            delete_details(&batch.errors, messages)
                        });
                        (batch.remaining, message, lost)
                    }
                    Ok(Err(err)) => (targets, Some(err.to_string()), session_lost(&err)),
                    Err(err) => (targets, Some(err.to_string()), false),
                };
                if current && lost {
                    shell.dismiss_disconnected_mutation(cx);
                    return;
                }
                if current && remaining.is_empty() {
                    // useSftpPaneDialogs clears the originating list on success,
                    // even when the menu targeted a row outside its selection.
                    // Never clear a tree, a sidebar or a newly navigated list.
                    if error.is_none() && side != SftpPaneSide::Sidebar
                        && shell.sftp_state.pane(side).active_tab().is_some_and(|tab| {
                            tab.id == tab_id && tab.fs_key == fs_key && tab.current_path == directory
                                && tab.view_mode == crate::chrome::sftp::state::SftpViewMode::List
                        })
                    {
                        shell.sftp_state.apply(SftpAction::ClearSelection(side));
                    }
                    shell.sftp_state.active_modal = None;
                    if let Some(message) = error {
                        toast_error(message, None);
                    }
                } else if current {
                    if let Some(SftpModalState::DeleteConfirm {
                        targets,
                        error: detail,
                        is_deleting,
                        ..
                    }) = &mut shell.sftp_state.active_modal
                    {
                        *targets = remaining;
                        *detail = error;
                        *is_deleting = false;
                    }
                } else if let Some(message) = error {
                    shell.sftp_state.status_banner = Some(message);
                }
                cx.notify();
            });
        }).detach();
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn delete_session_errors_do_not_treat_permission_failures_as_disconnects() {
    for reason in [
        "channel closed",
        "Connection reset by peer",
        "SFTP session lost",
        "Client disconnected",
        "request timed out",
    ] {
        assert!(session_lost(&TransportError::Io(reason.into())));
        assert!(!session_lost(&TransportError::PermissionDenied(
            reason.into()
        )));
    }
    assert!(session_lost(&TransportError::Timeout("REMOVE".into())));
    assert!(!session_lost(&TransportError::Io(
        "Directory not empty".into()
    )));
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn delete_denials_are_unwrapped_once_and_distinct_details_stay_in_order() {
    let messages = crate::chrome::i18n::Messages::for_locale("en");
    let denied = |s: &str| DeleteError::Delete(TransportError::PermissionDenied(s.into()));
    let errors = [
        denied("Error invoking remote method 'netcatty:sftp:delete': Error:  denied "),
        denied("Error: denied"),
        denied("directory: Error: in use"),
        denied("denied"),
        denied("Error invoking remote method 'other:delete': Error: denied"),
    ];
    assert_eq!(
        delete_details(&errors, messages),
        "Delete failed: denied\nDelete failed: directory: Error: in use\nDelete failed: Error invoking remote method 'other:delete': Error: denied"
    );
    assert_eq!(denied("Error:").message(messages), "Delete failed: Error:");
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn delete_cancel_after_denial_reopens_without_error_or_automatic_retry() {
    use crate::runtime::sftp_runtime::pause_tests::{DeleteDirectory, Target};
    use crate::shell::ui_test_support::{click, offline_window, wait};
    use gpui_kit::test::TestWindowExt;

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    app.background_executor.allow_parking();
    let (ctrl, runtime) = ui.read(|cx| {
        (shell.read(cx).sftp_controller.clone(), TokioRuntime::handle(cx))
    });
    let directory = Arc::new(parking_lot::Mutex::new(DeleteDirectory::default()));
    directory.lock().files.insert("/lab/b".into(), b"keep".to_vec());
    let key = "host:delete-cancel";
    runtime.block_on(Target::for_delete(directory.clone()).connect(&ctrl, key));
    let listing = runtime.block_on(ctrl.list_dir(key, "/lab")).unwrap();
    let side = SftpPaneSide::Left;
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.connect_initial_local_if_empty();
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.navigate_to("/lab");
            tab.confirm_directory();
            tab.selected_names.insert("b".into());
            s.sftp_state.set_directory_entries(key, "/lab", listing);
            cx.notify();
        });
    });
    for first in [true, false] {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::OpenDeleteConfirm { side, targets: vec!["b".into()] },
                    cx,
                );
            });
        });
        wait(&mut ui, "delete prompt", |ui| {
            ui.debug_bounds("sftp-delete-confirm").is_some()
        });
        assert!(ui.debug_bounds("sftp-modal-error").is_none());
        if first {
            click(&mut ui, "sftp-delete-confirm");
            wait(&mut ui, "denial", |ui| ui.debug_bounds("sftp-modal-error").is_some());
        }
        click(&mut ui, "sftp-delete-cancel");
        wait(&mut ui, "dismissed", |ui| ui.debug_bounds("sftp-delete-confirm").is_none());
        ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.selected_paths(side), ["/lab/b"]));
    }
    let dir = directory.lock();
    assert_eq!(dir.removes, ["/lab/b"]);
    assert_eq!(dir.files["/lab/b"], b"keep");
}
