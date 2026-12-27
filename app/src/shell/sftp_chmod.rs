use super::*;
use crate::chrome::sftp::state::{chmod_mode_to_octal, join_posix_path, parse_chmod_octal};
use netcatty_transport::TransportError;

impl NetcattyShell {
    pub(super) fn dismiss_stale_chmod_dialog(&mut self) {
        if self.sftp_state.active_modal.is_some() {
            // A newer dialog owns the foreground, even if it closes before the reply.
            self.sftp_state.pending_chmod_save = None;
        }
        let Some(SftpModalState::Chmod {
            side,
            tab_id,
            mutation,
            ..
        }) = &self.sftp_state.active_modal
        else {
            return;
        };
        if !self
            .sftp_state
            .pane(*side)
            .active_tab()
            .is_some_and(|t| t.id == *tab_id && t.fs_key == mutation.fs_key)
        {
            self.sftp_state.active_modal = None;
        }
    }

    pub(super) fn handle_sftp_chmod_action(
        &mut self,
        action: &SftpAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let save = match action {
            SftpAction::OpenChmodModal { .. } => {
                self.sftp_state.apply(action.clone());
                false
            }
            SftpAction::ApplyChmod => true,
            SftpAction::ReadChmod => false,
            _ => return false,
        };
        self.dismiss_stale_chmod_dialog();
        let Some(SftpModalState::Chmod {
            mutation,
            file_name,
            directory,
            mode,
            loaded,
            error,
            ..
        }) = &mut self.sftp_state.active_modal
        else {
            return true;
        };
        if mutation.busy || (save && !*loaded) {
            return true;
        }
        if save && parse_chmod_octal(&self.sftp_state.chmod_octal_input) != Some(*mode & 0o777) {
            *error = Some("Enter three octal permission digits (0–7).".to_owned());
            cx.notify();
            return true;
        }
        let session = match self.sftp_controller.session(&mutation.fs_key) {
            Ok(s) => s,
            Err(e) => {
                *error = Some(e.to_string());
                cx.notify();
                return true;
            }
        };
        mutation.busy = true;
        *error = None;
        let id = mutation.id;
        let key = mutation.fs_key.clone();
        let name = file_name.clone();
        let dir = directory.clone();
        let path = join_posix_path(&dir, &name);
        let requested = u32::from(*mode & 0o777);
        let rt = TokioRuntime::handle(cx);
        let original = session.clone();
        // Electron closes immediately after onSave. Keep the draft with the
        // request so a denied write can still be corrected and retried.
        let draft = if save {
            self.sftp_state.pending_chmod_save = Some(id);
            self.sftp_state.active_modal.take()
        } else {
            None
        };
        cx.spawn(async move |this, cx| {
            let result = rt.spawn(async move {
                if save {
                    session.chmod(&path, requested).await?;
                }
                let actual = session.stat(&path).await?.mode & 0o777;
                if save && actual != requested {
                    return Err(TransportError::Io(format!(
                        "The server reports permissions {actual:03o} after applying {requested:03o}."
                    )));
                }
                Ok::<u16, TransportError>(actual as u16)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |shell, cx| {
                let same = shell.sftp_controller.session(&key)
                    .is_ok_and(|s| Arc::ptr_eq(&s, &original));
                let state = &mut shell.sftp_state;
                if let Some(draft) = draft {
                    let current = state.pending_chmod_save == Some(id);
                    if current {
                        state.pending_chmod_save = None;
                    }
                    if same {
                        match result {
                            Ok(actual) => state.set_verified_permissions(&key, &dir, &name, actual),
                            Err(message) => {
                                if current && state.active_modal.is_none() {
                                    state.active_modal = Some(draft);
                                    shell.dismiss_stale_chmod_dialog();
                                    if let Some(SftpModalState::Chmod { mutation, error, .. }) =
                                        &mut shell.sftp_state.active_modal
                                    {
                                        mutation.busy = false;
                                        *error = Some(message);
                                    }
                                } else {
                                    shell.sftp_state.status_banner = Some(format!("{name}: {message}"));
                                }
                            }
                        }
                    }
                } else if let Some(SftpModalState::Chmod { mutation, mode, loaded, error, .. }) =
                    &mut state.active_modal
                {
                    if mutation.id != id {
                        return;
                    }
                    mutation.busy = false;
                    if !same {
                        *error = Some("The file connection changed. Reopen permissions for this file.".into());
                    } else {
                        match result {
                            Ok(actual) => {
                                *loaded = true;
                                *mode = actual;
                                state.chmod_octal_input = format!("0{}", chmod_mode_to_octal(actual));
                                state.set_verified_permissions(&key, &dir, &name, actual);
                            }
                            Err(message) => *error = Some(message),
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
        true
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_transport::{
        types::{HostKeyPolicy, SshKeyMaterial},
        SshAuthMethod,
    };
    use std::time::{Duration, Instant};

    fn wait_for(
        ui: &mut VisualTestContext,
        shell: &Entity<NetcattyShell>,
        condition: impl Fn(&NetcattyShell) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            ui.run_until_parked();
            if ui.update(|w, cx| {
                w.render_frame(cx);
                condition(shell.read(cx))
            }) {
                return;
            }
            assert!(Instant::now() < deadline, "permission request timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    #[::core::prelude::v1::test]
    fn permission_dialog_reads_actual_mode_retries_denial_and_keeps_its_tab() {
        let tag = uuid::Uuid::new_v4();
        let root = std::env::temp_dir().join(format!("netcatty-chmod-ui-{tag}"));
        let (_app, shell, mut ui) = window(&root);
        let ctrl = ui.update(|_, cx| shell.read(cx).sftp_controller.clone());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = format!("/tmp/netcatty-chmod-{tag}");
        let file = format!("{dir}/fixture");
        let key = "host:permission-fixture";
        let sess = rt.block_on(async {
            let mut cfg = SshConnectConfig {
                hostname: "127.0.0.1".into(),
                port: 22222,
                username: "testuser".into(),
                host_key_policy: HostKeyPolicy::AcceptAll,
                auth_method: SshAuthMethod::Key,
                use_ssh_agent: false,
                keys: vec![SshKeyMaterial {
                    key_id: None,
                    label: "fixture".into(),
                    certificate_openssh: None,
                    passphrase: None,
                    private_key_pem: None,
                    private_key_path: Some(
                        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("../evidence/test-lab/id_ed25519"),
                    ),
                }],
                ..Default::default()
            };
            if let Ok(password) = std::env::var("NETCATTY_SSH_TEST_PASSWORD") {
                cfg.auth_method = SshAuthMethod::Password;
                cfg.keys.clear();
                cfg.password = Some(password);
            }
            ctrl.connect_ssh_host(
                SftpPaneSide::Right,
                key,
                &cfg,
                crate::chrome::sftp::SftpEncoding::Utf8,
            )
            .await
            .unwrap();
            let sess = ctrl.session(key).unwrap();
            sess.mkdir(&dir).await.unwrap();
            sess.create_empty_file(&file, false).await.unwrap();
            sess.chmod(&file, 0o4640).await.unwrap();
            sess
        });
        struct Fixture<'a> {
            rt: &'a tokio::runtime::Runtime,
            session: Arc<dyn netcatty_transport::SftpSession>,
            dir: String,
        }
        impl Drop for Fixture<'_> {
            fn drop(&mut self) {
                self.rt.block_on(async {
                    let _ = self.session.chmod(&self.dir, 0o700).await;
                    let _ = self.session.delete(&self.dir, true).await;
                });
            }
        }
        let _fixture = Fixture {
            rt: &rt,
            session: sess.clone(),
            dir: dir.clone(),
        };
        let mut entries = rt.block_on(ctrl.list_dir(key, &dir)).unwrap();
        std::sync::Arc::make_mut(&mut entries)[0].mode = 0o777;
        let side = SftpPaneSide::Right;
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id("sftp".into());
                s.sftp_state.apply(SftpAction::OpenLocalTab(side));
                let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                tab.is_local = false;
                tab.fs_key = key.into();
                tab.current_path = dir.clone();
                s.sftp_state.set_directory_entries(key, &dir, entries);
                s.handle_sftp_action(
                    SftpAction::OpenChmodModal {
                        side,
                        name: "fixture".into(),
                    },
                    cx,
                );
            });
            w.render_frame(cx);
        });
        wait_for(&mut ui, &shell, |s| {
            matches!(
                s.sftp_state.active_modal,
                Some(SftpModalState::Chmod {
                    mode: 0o640,
                    loaded: true,
                    ..
                })
            )
        });
        click(&mut ui, "sftp-chmod-bit-1");
        rt.block_on(sess.chmod(&dir, 0o000)).unwrap();
        click(&mut ui, "sftp-chmod-apply");
        wait_for(&mut ui, &shell, |s| {
            matches!(
                &s.sftp_state.active_modal,
                Some(SftpModalState::Chmod {
                    error: Some(_),
                    mode: 0o641,
                    ..
                })
            )
        });
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).sftp_state.raw_entries(key, &dir)[0].mode),
            0o640
        );
        rt.block_on(sess.chmod(&dir, 0o700)).unwrap();
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetChmodOctalInput("87".into()), cx);
                s.handle_sftp_action(SftpAction::ApplyChmod, cx);
                assert!(s.sftp_state.pending_chmod_save.is_none());
                assert!(s.sftp_state.active_modal.is_some());
                s.handle_sftp_action(SftpAction::SetChmodOctalInput("0641".into()), cx);
                s.handle_sftp_action(SftpAction::ApplyChmod, cx);
                assert!(s.sftp_state.active_modal.is_none());
                let request = s.sftp_state.pending_chmod_save.unwrap();
                s.handle_sftp_action(SftpAction::ApplyChmod, cx);
                assert_eq!(s.sftp_state.pending_chmod_save, Some(request));
            });
        });
        wait_for(&mut ui, &shell, |s| s.sftp_state.pending_chmod_save.is_none());
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).sftp_state.raw_entries(key, &dir)[0].mode),
            0o641
        );
        assert_eq!(rt.block_on(sess.stat(&file)).unwrap().mode & 0o7777, 0o641);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::OpenChmodModal {
                        side,
                        name: "fixture".into(),
                    },
                    cx,
                );
                s.handle_sftp_action(SftpAction::OpenLocalTab(side), cx);
                assert!(s.sftp_state.active_modal.is_none());
                s.handle_sftp_action(SftpAction::ApplyChmod, cx);
            })
        });
        assert_eq!(rt.block_on(sess.stat(&file)).unwrap().mode & 0o7777, 0o641);
        let _ = std::fs::remove_dir_all(root);
    }
}
