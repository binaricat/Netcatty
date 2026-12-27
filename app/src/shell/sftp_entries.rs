use super::*;
use super::overlay_sftp_dispatch::mutation::session_lost;
use crate::chrome::sftp::state::{join_posix_path, trim_path_input, EntryMutation};
use netcatty_transport::types::{SftpEntryKind as FileKind, TransportError};

impl NetcattyShell {
    pub(super) fn submit_sftp_entry(&mut self, action: SftpAction, cx: &mut Context<Self>) {
        let (side, tab_id, key, binding) = match self.sftp_state.active_modal.as_ref() {
            Some(SftpModalState::NewEntry { side, tab_id, mutation, session, .. }
                | SftpModalState::Rename { side, tab_id, mutation, session, .. })
                if !mutation.busy => (*side, tab_id.clone(), mutation.fs_key.clone(), session.clone()),
            _ => return,
        };
        let Some(session) = self.mutation_session(side, &tab_id, &key, binding) else {
            self.dismiss_disconnected_mutation(cx);
            return;
        };
        self.sftp_state.apply(action);
        cx.notify();

        let Some(modal) = self.sftp_state.active_modal.clone() else {
            return;
        };
        let (mutation, dir, operation) = match modal {
            SftpModalState::NewEntry {
                mutation,
                directory,
                name,
                is_folder,
                ..
            } => (
                mutation,
                directory,
                EntryOperation::Create {
                    name: trim_path_input(&name).to_owned(),
                    folder: is_folder,
                },
            ),
            SftpModalState::Rename {
                mutation,
                directory,
                original_name,
                new_name,
                ..
            } => (
                mutation,
                directory,
                EntryOperation::Rename {
                    original_name,
                    new_name: trim_path_input(&new_name).to_owned(),
                },
            ),
            _ => return,
        };
        if !mutation.busy {
            return;
        }
        let controller = self.sftp_controller.clone();
        let runtime = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let fs_key = mutation.fs_key.clone();
            let task_dir = dir.clone();
            let handle = session.clone();
            let outcome = runtime
                .spawn(async move {
                    let check = || {
                        if controller.session(&fs_key).is_ok_and(|live| Arc::ptr_eq(&live, &session)) {
                            Ok(())
                        } else {
                            Err(TransportError::Cancelled)
                        }
                    };
                    check()?;
                    match operation {
                        EntryOperation::Create { name, folder } => {
                            let path = join_posix_path(&task_dir, &name);
                            if folder {
                                match session.lstat(&path).await {
                                    Ok(_) => {
                                        return Ok(EntryResult::Occupied(name))
                                    }
                                    Err(TransportError::NotFound(_)) => {
                                        check()?;
                                        session.mkdir(&path).await?
                                    }
                                    Err(error) => return Err(error),
                                }
                            } else if !create_file(&*session, &path, mutation.confirm_overwrite, check)
                                .await?
                            {
                                return Ok(EntryResult::ConfirmOverwrite);
                            }
                        }
                        EntryOperation::Rename {
                            original_name,
                            new_name,
                        } => {
                            let from = join_posix_path(&task_dir, &original_name);
                            let to = join_posix_path(&task_dir, &new_name);
                            if let Err(error) = session.rename_no_replace(&from, &to).await {
                                if session.lstat(&to).await.is_ok() {
                                    return Ok(EntryResult::Occupied(new_name));
                                }
                                return Err(error);
                            }
                        }
                    }
                    Ok(EntryResult::Committed(
                        controller.list_dir_for_session(&fs_key, &task_dir, session).await,
                    ))
                })
                .await
                .map_err(|e| TransportError::Io(e.to_string()))
                .and_then(|r| r);
            let _ = this.update(cx, |shell, cx| {
                let lost = !shell.sftp_controller.session(&mutation.fs_key)
                    .is_ok_and(|live| Arc::ptr_eq(&live, &handle))
                    || matches!(&outcome, Err(err) | Ok(EntryResult::Committed(Err(err))) if session_lost(err));
                if lost {
                    if entry_mutation(shell.sftp_state.active_modal.as_mut())
                        .is_some_and(|(m, _)| m.id == mutation.id)
                    {
                        shell.dismiss_disconnected_mutation(cx);
                    }
                    return;
                }
                let state = &mut shell.sftp_state;
                let current = entry_mutation(state.active_modal.as_mut())
                    .filter(|(m, _)| m.id == mutation.id);
                match outcome {
                    Ok(EntryResult::Committed(listing)) => {
                        if current.is_some() {
                            state.active_modal = None;
                        }
                        match listing {
                            Ok(entries) if shell.sftp_controller.listing_is_current(&mutation.fs_key, &dir, &entries) => {
                                state.set_directory_entries(&mutation.fs_key, &dir, entries)
                            }
                            Ok(_) => {}
                            Err(error) => state.status_banner = Some(error.to_string()),
                        }
                    }
                    Ok(EntryResult::Occupied(name)) => {
                        // A filename may itself contain transport error text.
                        if let Some((m, error)) = current {
                            m.busy = false;
                            m.confirm_overwrite = false;
                            let suffix = crate::chrome::i18n::Messages::current(cx)
                                .text("sftp.conflict.alreadyExistsSuffix");
                            *error = Some(format!("'{name}' {suffix}"));
                        }
                    }
                    Ok(EntryResult::ConfirmOverwrite) => {
                        if let Some((m, _)) = current {
                            m.busy = false;
                            m.confirm_overwrite = true;
                        }
                    }
                    Err(err) => {
                        let message = err.to_string();
                        if let Some((m, error)) = current {
                            m.busy = false;
                            m.confirm_overwrite = false;
                            *error = Some(message);
                        } else {
                            state.status_banner = Some(message);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn entry_mutation(
    modal: Option<&mut SftpModalState>,
) -> Option<(&mut EntryMutation, &mut Option<String>)> {
    match modal? {
        SftpModalState::NewEntry {
            mutation, error, ..
        }
        | SftpModalState::Rename {
            mutation, error, ..
        } => Some((mutation, error)),
        _ => None,
    }
}

enum EntryOperation {
    Create {
        name: String,
        folder: bool,
    },
    Rename {
        original_name: String,
        new_name: String,
    },
}

enum EntryResult {
    Occupied(String),
    ConfirmOverwrite,
    Committed(Result<std::sync::Arc<Vec<crate::chrome::sftp::state::SftpFileEntry>>, TransportError>),
}

/// Try exclusive creation first so a stale listing cannot truncate an existing file.
async fn create_file(
    session: &dyn netcatty_transport::traits::SftpSession,
    path: &str,
    overwrite: bool,
    check: impl FnOnce() -> Result<(), TransportError>,
) -> Result<bool, TransportError> {
    match session.create_empty_file(path, false).await {
        Ok(()) => Ok(true),
        Err(original_error) => match session.lstat(path).await {
            Ok(entry) if entry.kind == FileKind::File => {
                if !overwrite {
                    return Ok(false);
                }
                check()?;
                session.create_empty_file(path, true).await?;
                Ok(true)
            }
            _ => Err(original_error),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::sftp::LocalFsSession;

    #[tokio::test]
    async fn creating_a_file_checks_the_actual_disk_before_replacing_it() {
        let dir = std::env::temp_dir().join(format!("netcatty-entry-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let session = LocalFsSession::new(Some(dir.clone()));
        let path = dir.join("report.txt");
        let name = path.to_str().unwrap();
        assert!(create_file(&session, name, false, || Ok(())).await.unwrap());
        std::fs::write(&path, "keep").unwrap();
        assert!(!create_file(&session, name, false, || Ok(())).await.unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        assert!(create_file(&session, name, true, || Ok(())).await.unwrap());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        assert!(create_file(&session, dir.to_str().unwrap(), true, || Ok(()))
            .await
            .is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod ui_tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    fn occupied_at_commit_keeps_rename_draft_and_reports_the_collision() {
        use crate::shell::ui_test_support::{offline_window, wait};
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        let source = nested.join("source");
        let target = nested.join("connection closed");
        std::fs::write(&source, b"original").unwrap();
        let (mut test, shell, mut ui) = offline_window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.to_owned());
                s.handle_sftp_action(SftpAction::OpenRenameModal {
                    side: SftpPaneSide::Left,
                    name: source.to_str().unwrap().into(),
                }, cx);
                s.handle_sftp_action(SftpAction::SetEntryNameInput("connection closed".into()), cx);
            });
            w.render_frame(cx);
        });
        std::fs::write(&target, b"other writer").unwrap();
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let Some(SftpModalState::Rename { mutation, directory, .. }) = &state.active_modal else {
                panic!("missing rename dialog");
            };
            assert!(state.raw_entries(&mutation.fs_key, directory).iter().all(|e| e.name != "connection closed"));
        });
        click(&mut ui, "sftp-rename-submit");
        wait(&mut ui, "rename response", |ui| ui.read(|cx| {
            matches!(&shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::Rename { mutation, .. }) if !mutation.busy)
        }));
        assert_eq!(std::fs::read(&source).unwrap(), b"original");
        assert_eq!(std::fs::read(&target).unwrap(), b"other writer");
        ui.read(|cx| {
            let Some(SftpModalState::Rename { new_name, error, .. }) =
                &shell.read(cx).sftp_state.active_modal else { panic!("lost draft") };
            assert_eq!(new_name, "connection closed");
            let suffix = crate::chrome::i18n::Messages::current(cx)
                .text("sftp.conflict.alreadyExistsSuffix");
            assert_eq!(error.as_ref().unwrap(), &format!("'connection closed' {suffix}"));
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetEntryNameInput("available".into()), cx);
            });
            w.render_frame(cx);
        });
        click(&mut ui, "sftp-rename-submit");
        wait(&mut ui, "retry rename", |ui| ui.read(|cx| {
            shell.read(cx).sftp_state.active_modal.is_none()
        }));
        assert!(!source.exists());
        assert_eq!(std::fs::read(nested.join("available")).unwrap(), b"original");
        assert_eq!(std::fs::read(&target).unwrap(), b"other writer");
        test.quit();
    }

    #[::core::prelude::v1::test]
    fn overwrite_requires_a_second_click_even_when_the_listing_is_stale() {
        let root =
            std::env::temp_dir().join(format!("netcatty-create-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("untitled.txt");
        std::fs::write(&path, b"keep until confirmed").unwrap();
        let (mut test, shell, mut ui) = window(&root);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.to_owned());
                s.sftp_state
                    .pane_mut(SftpPaneSide::Left)
                    .active_tab_mut()
                    .unwrap()
                    .current_path = root.to_str().unwrap().to_owned();
                s.handle_sftp_action(
                    SftpAction::OpenNewEntryModal {
                        side: SftpPaneSide::Left,
                        is_folder: false,
                        tree_directory: None,
                    },
                    cx,
                );
            });
            w.render_frame(cx);
        });
        for cancel in [true, false] {
            click(&mut ui, "sftp-new-submit");
            let deadline = Instant::now() + Duration::from_secs(5);
            while ui.debug_bounds("sftp-overwrite-confirm").is_none() {
                assert!(
                    Instant::now() < deadline,
                    "existing file did not trigger confirmation"
                );
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(std::fs::read(&path).unwrap(), b"keep until confirmed");
            if cancel {
                click(&mut ui, "sftp-overwrite-cancel");
                assert!(ui.debug_bounds("sftp-new-submit").is_some());
            } else {
                click(&mut ui, "sftp-overwrite-confirm");
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.update(|_, cx| shell.read(cx).sftp_state.active_modal.is_some()) {
            assert!(Instant::now() < deadline);
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(std::fs::read(&path).unwrap().is_empty());
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod session_tests;
