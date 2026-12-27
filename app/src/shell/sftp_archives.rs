use super::*;
use crate::chrome::sftp::interactions::validate_sftp_archive_name;
use crate::chrome::sftp::state::{join_posix_path, parent_posix_path, SftpArchiveFormat};
use netcatty_transport::scp_protocol::{
    ArchiveCreateFormat, ArchiveCreateOptions, ArchiveCreateResult,
};

/// A filesystem key can be rebound while an archive operation is in flight.
struct ArchiveTarget {
    side: SftpPaneSide,
    tab: String,
    key: String,
    session: Arc<dyn netcatty_transport::SftpSession>,
}

impl ArchiveTarget {
    fn is_current(&self, shell: &mut NetcattyShell) -> bool {
        shell.sftp_controller.session(&self.key)
            .is_ok_and(|current| Arc::ptr_eq(&current, &self.session))
            && shell.sftp_state.request_tab_mut(self.side, &self.tab)
                .is_some_and(|tab| tab.fs_key == self.key)
    }
}

impl NetcattyShell {
    pub(super) fn dismiss_stale_archive_dialog(&mut self) {
        if let Some(SftpModalState::ArchiveCreate {
            side,
            tab_id,
            mutation,
            ..
        }) = &self.sftp_state.active_modal
        {
            if !self
                .sftp_state
                .pane(*side)
                .active_tab()
                .is_some_and(|t| {
                    !t.is_local && !t.fs_key.is_empty() && t.id == *tab_id && t.fs_key == mutation.fs_key
                })
            {
                self.sftp_state.active_modal = None;
            }
        }
    }

    pub(super) fn handle_sftp_archive_action(
        &mut self,
        action: &SftpAction,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            SftpAction::ExtractArchive { side, archive_name } => {
                self.extract_sftp_archive(*side, archive_name, cx)
            }
            SftpAction::SubmitArchive | SftpAction::ConfirmArchiveOverwrite => {
                self.create_sftp_archive(matches!(action, SftpAction::ConfirmArchiveOverwrite), cx)
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn create_sftp_archive(&mut self, overwrite: bool, cx: &mut Context<Self>) {
        self.dismiss_stale_archive_dialog();
        let m = crate::chrome::i18n::Messages::current(cx);
        let Some(SftpModalState::ArchiveCreate {
            mutation,
            side,
            tab_id,
            directory,
            source_names,
            archive_name,
            format,
            format_open,
            error,
            ..
        }) = &mut self.sftp_state.active_modal
        else {
            return;
        };
        if mutation.busy || mutation.confirm_overwrite != overwrite || source_names.is_empty() {
            return;
        }
        if let Some(key) = validate_sftp_archive_name(archive_name, *format) {
            *error = Some(m.text(key).into());
            return;
        }
        let session = match self.sftp_controller.session(&mutation.fs_key) {
            Ok(s) => s,
            Err(e) => {
                *error = Some(e.to_string());
                return;
            }
        };
        mutation.busy = true;
        *format_open = false;
        *error = None;
        let (id, side, tab, key) = (mutation.id, *side, tab_id.clone(), mutation.fs_key.clone());
        let name = archive_name.clone();
        let dir = directory.clone();
        let opts = ArchiveCreateOptions {
            directory: dir.clone(),
            archive_name: name.clone(),
            paths: source_names.clone(),
            overwrite,
            format: match format {
                SftpArchiveFormat::TarGz => ArchiveCreateFormat::TarGz,
                SftpArchiveFormat::Zip => ArchiveCreateFormat::Zip,
            },
        };
        let target = ArchiveTarget { side, tab, key, session: session.clone() };
        let work = TokioRuntime::handle(cx)
            .spawn(async move { session.create_archive_checked(&opts).await });
        cx.spawn(async move |this, cx| {
            let result = work
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |shell, cx| {
                shell.dismiss_stale_archive_dialog();
                if !target.is_current(shell) {
                    if matches!(&shell.sftp_state.active_modal,
                        Some(SftpModalState::ArchiveCreate { mutation, .. }) if mutation.id == id)
                    {
                        shell.sftp_state.active_modal = None;
                        cx.notify();
                    }
                    return;
                }
                // Tab switching closes the dialog, but a successful write still
                // needs to refresh its original listing. Leave newer dialogs alone.
                if matches!(&result, Ok(ArchiveCreateResult::Created)) {
                    shell.refresh_archive_directory(target, dir, cx);
                }
                let Some(SftpModalState::ArchiveCreate {
                    mutation, error, ..
                }) = &mut shell.sftp_state.active_modal
                else {
                    return;
                };
                if mutation.id != id {
                    return;
                }
                mutation.busy = false;
                match result {
                    Ok(ArchiveCreateResult::Created) => {
                        shell.sftp_state.active_modal = None;
                        toast_success(
                            m.format("sftp.archive.success", &[("fileName", &name)]),
                            Some("SFTP".into()),
                        );
                    }
                    Ok(ArchiveCreateResult::AlreadyExists) => {
                        mutation.confirm_overwrite = true;
                        *error = None;
                    }
                    Err(e) => {
                        mutation.confirm_overwrite = false;
                        *error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn extract_sftp_archive(&mut self, side: SftpPaneSide, name: &str, cx: &mut Context<Self>) {
        let m = crate::chrome::i18n::Messages::current(cx);
        self.sftp_state.active_popover = None;
        let Some(tab) = self.sftp_state.pane(side).active_tab() else {
            return;
        };
        let path = if netcatty_sftp_core::path::absolute_entry(&tab.current_path, name) {
            name.to_string()
        } else {
            join_posix_path(&tab.current_path, name)
        };
        let (tab, key) = (tab.id.clone(), tab.fs_key.clone());
        let session = match self.sftp_controller.session(&key) {
            Ok(s) => s,
            Err(e) => {
                toast_error(e.to_string(), Some("SFTP".into()));
                return;
            }
        };
        let dir = parent_posix_path(&path);
        let name = netcatty_sftp_core::path::path_leaf(&path).unwrap_or_default().to_string();
        crate::chrome::overlays::toast_info(
            m.format("sftp.extract.extracting", &[("fileName", &name)]),
            Some("SFTP".into()),
        );
        let dest = dir.clone();
        let target = ArchiveTarget { side, tab, key, session: session.clone() };
        let work = TokioRuntime::handle(cx)
            .spawn(async move { session.extract_archive(&path, &dest).await });
        cx.spawn(async move |this, cx| {
            let result = work
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |s, cx| {
                if !target.is_current(s) {
                    return;
                }
                match result {
                    Ok(()) => {
                        toast_success(
                            m.format("sftp.extract.success", &[("fileName", &name)]),
                            Some("SFTP".into()),
                        );
                        s.refresh_archive_directory(target, dir, cx);
                    }
                    Err(e) => {
                        toast_error(
                            m.format("sftp.extract.error", &[("fileName", &name), ("error", &e)]),
                            Some("SFTP".into()),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_archive_directory(
        &mut self,
        target: ArchiveTarget,
        dir: String,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.sftp_state.request_tab_mut(target.side, &target.tab) else {
            return;
        };
        let mut dirs = vec![dir];
        if !dirs.contains(&current.current_path) {
            dirs.push(current.current_path.clone());
        }
        let session = target.session.clone();
        let task = TokioRuntime::handle(cx).spawn(async move {
            let mut listings = Vec::new();
            for dir in dirs {
                let listing = LiveSftpController::read_listing(&dir, session.clone()).await;
                listings.push((dir, listing));
            }
            listings
        });
        cx.spawn(async move |this, cx| {
            if let Ok(listings) = task.await {
                let _ = this.update(cx, |s, cx| {
                    if !target.is_current(s) {
                        return;
                    }
                    for (dir, listing) in listings {
                        match listing {
                            Ok(entries) => {
                                if s.sftp_controller.publish_listing(
                                    &target.key, &dir, &target.session, &entries,
                                ).is_ok() {
                                    s.sftp_state.set_directory_entries(&target.key, &dir, entries);
                                }
                            }
                            Err(err) => {
                                if s.sftp_state.pane(target.side).active_tab()
                                    .is_some_and(|tab| tab.id == target.tab)
                                {
                                    s.sftp_state.status_banner = Some(err.to_string());
                                }
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    fn archive_dialog_requires_a_remote_target_and_prepares_mixed_tree_selections() {
        let root = tempfile::tempdir().unwrap();
        let (test, shell, mut ui) = window(root.path());
        let side = SftpPaneSide::Left;
        let open = |names: &[&str]| SftpAction::OpenArchiveCreateModal {
            side,
            names: names.iter().map(|name| name.to_string()).collect(),
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                tab.is_local = false;
                tab.fs_key.clear();
                s.handle_sftp_action(open(&["/srv/file"]), cx);
                assert!(s.sftp_state.active_modal.is_none());

                let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                tab.fs_key = "host:archive-target".into();
                tab.current_path = "/srv".into();
                s.handle_sftp_action(
                    open(&["site/log/", "/opt/log", "/srv/site", "/opt/logs", "/opt//log/"]),
                    cx,
                );
                assert!(matches!(&s.sftp_state.active_modal,
                    Some(SftpModalState::ArchiveCreate {
                        source_names, directory, archive_name, error: None, ..
                    }) if source_names == &["opt/log", "srv/site", "opt/logs"]
                        && directory == "/" && archive_name == "archive.tar.gz"
                ));
                s.handle_sftp_action(open(&["/srv/site", "/srv/site/../child"]), cx);
                assert!(matches!(&s.sftp_state.active_modal,
                    Some(SftpModalState::ArchiveCreate {
                        source_names, directory, archive_name, error: Some(key), ..
                    }) if source_names.is_empty() && directory.is_empty() && archive_name.is_empty()
                        && key == "sftp.archive.invalidSelection"
                ));
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        assert!(ui.debug_bounds("sftp-archive-error").is_some());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetArchiveName("ok.tar.gz".into()), cx);
                s.handle_sftp_action(SftpAction::SubmitArchive, cx);
                assert!(matches!(&s.sftp_state.active_modal,
                    Some(SftpModalState::ArchiveCreate { mutation, error: None, .. }) if !mutation.busy));
                s.sftp_state.pane_mut(side).active_tab_mut().unwrap().is_local = true;
                s.dismiss_stale_archive_dialog();
                assert!(s.sftp_state.active_modal.is_none());
                s.handle_sftp_action(open(&["/srv/file"]), cx);
                assert!(s.sftp_state.active_modal.is_none());
            });
        });
        test.quit();
    }

    #[::core::prelude::v1::test]
    fn archive_dialog_wraps_destination_and_preserves_draft_across_resize() {
        let root = tempfile::tempdir().unwrap();
        let (test, shell, mut ui) = window(root.path());
        let side = SftpPaneSide::Left;
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                tab.fs_key = "host:archive-layout".into();
                tab.is_local = false;
                tab.current_path = format!("/srv/{}", "directory".repeat(15));
                s.handle_sftp_action(
                    SftpAction::OpenArchiveCreateModal { side, names: vec!["note.txt".into()] },
                    cx,
                );
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.simulate_input("draft.tar.gz");
        for (width, expected) in [(640., 448.), (639., 512.), (390., 390.), (900., 448.)] {
            ui.simulate_resize(size(px(width), px(800.)));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let card = ui.debug_bounds("sftp-archive-create-dialog").unwrap();
            let cancel = ui.debug_bounds("sftp-arch-cancel").unwrap();
            let submit = ui.debug_bounds("sftp-arch-submit").unwrap();
            let format = ui.debug_bounds("sftp-archive-format").unwrap();
            let path = ui.debug_bounds("sftp-archive-destination").unwrap();
            assert_eq!(card.size.width, px(expected));
            assert_eq!(format.size.height, px(40.));
            assert_eq!(submit.size.height, px(36.));
            assert!(path.size.height >= px(32.), "{path:?}");
            assert!(path.right() <= card.right() && path.bottom() <= submit.top());
            if width < 640. {
                assert!(submit.bottom() <= cancel.top());
                assert_eq!(submit.size.width, cancel.size.width);
            } else {
                assert_eq!(submit.top(), cancel.top());
            }
            ui.read(|cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::ArchiveCreate {archive_name, ..}) if archive_name == "draft.tar.gz")));
        }
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetArchiveName("bad/path.tar.gz".into()), cx);
                s.handle_sftp_action(SftpAction::SubmitArchive, cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-archive-error").is_some());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SetArchiveName("\u{feff} ".into()), cx);
            });
            w.render_frame(cx);
        });
        click(&mut ui, "sftp-arch-submit");
        assert!(ui.debug_bounds("sftp-archive-error").is_none());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let Some(SftpModalState::ArchiveCreate { mutation, .. }) = &mut s.sftp_state.active_modal
                else { panic!("dialog closed"); };
                mutation.busy = true;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("escape");
        click(&mut ui, "sftp-arch-cancel");
        assert!(ui.debug_bounds("sftp-archive-create-dialog").is_some());
        test.quit();
    }

    #[::core::prelude::v1::test]
    fn archive_dialog_needs_explicit_confirmation_and_reads_current_files() {
        let root =
            std::env::temp_dir().join(format!("netcatty-archive-ui-{}", uuid::Uuid::new_v4()));
        let dir = root.join("work");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("note.txt"), "archive me").unwrap();
        let dest = dir.join("chosen.tar.gz");
        std::fs::write(&dest, "previous archive").unwrap();
        let (test, shell, mut ui) = window(&root);
        let side = SftpPaneSide::Left;
        let fs_key = "host:archive-fixture";
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(SFTP_TAB_ID.into());
                s.sftp_controller.register_session(
                    fs_key,
                    "fixture",
                    Arc::new(netcatty_transport::sftp::LocalFsSession::new(None)),
                );
                let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                tab.fs_key = fs_key.into();
                tab.is_local = false;
                tab.current_path = dir.to_str().unwrap().into();
                s.handle_sftp_action(
                    SftpAction::OpenArchiveCreateModal {
                        side,
                        names: vec!["note.txt".into()],
                    },
                    cx,
                );
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.simulate_input("chosen.tar.gz");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate { archive_name, .. }) if archive_name == "chosen.tar.gz"),
            "typing replaces the selected suggestion"));
        for expected in [true, false] {
            click(&mut ui, "sftp-archive-format");
            ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::ArchiveCreate { format_open, .. }) if *format_open == expected),
                "the format trigger must toggle its dropdown"));
        }
        click(&mut ui, "sftp-archive-format");
        click(&mut ui, "sftp-archive-formats-option-1");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate {archive_name,format_open:false,..}) if archive_name == "chosen.zip")));
        click(&mut ui, "sftp-archive-format");
        ui.simulate_keystrokes("home enter");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate {archive_name,format_open:false,..}) if archive_name == "chosen.tar.gz"),
            "keyboard selection updates the archive extension"));
        ui.simulate_keystrokes("ctrl-z");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate {archive_name,..}) if archive_name == "chosen.tar.gz")));
        ui.simulate_keystrokes("z t");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate {archive_name,format_open:false,..}) if archive_name == "chosen.zip"),
            "closed trigger typeahead selects ZIP and ignores the unmatched prefix zt"));
        click(&mut ui, "sftp-archive-format");
        ui.simulate_keystrokes("t enter");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate {archive_name,format_open:false,..}) if archive_name == "chosen.tar.gz")));
        click(&mut ui, "sftp-arch-submit");
        let wait = |ui: &mut VisualTestContext, check: fn(&NetcattyShell) -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                ui.run_until_parked();
                if ui.update(|w, cx| {
                    w.render_frame(cx);
                    check(shell.read(cx))
                }) {
                    return;
                }
                assert!(Instant::now() < end);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(
            &mut ui,
            |s| matches!(&s.sftp_state.active_modal,Some(SftpModalState::ArchiveCreate{mutation,..}) if mutation.confirm_overwrite && !mutation.busy),
        );
        assert!(ui.debug_bounds("sftp-archive-overwrite").is_some());
        click(&mut ui, "sftp-archive-format");
        click(&mut ui, "sftp-archive-formats-option-0");
        ui.update(|_, cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::ArchiveCreate {mutation, format_open:false,..}) if mutation.confirm_overwrite),
            "reselecting the same format keeps explicit confirmation pending"));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::SubmitArchive, cx)
            })
        });
        assert_eq!(
            std::fs::read_to_string(&dest).unwrap(),
            "previous archive",
            "Enter must not confirm replacement"
        );
        click(&mut ui, "sftp-arch-submit");
        wait(&mut ui, |s| {
            let tab = s.sftp_state.left.active_tab().unwrap();
            s.sftp_state.active_modal.is_none()
                && s.sftp_state
                    .raw_entries(&tab.fs_key, &tab.current_path)
                    .iter()
                    .any(|e| e.name == "chosen.tar.gz")
        });
        assert!(std::fs::read(&dest).unwrap().starts_with(&[0x1f, 0x8b]));
        std::fs::remove_file(dir.join("note.txt")).unwrap();
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::ExtractArchive {
                        side,
                        archive_name: "chosen.tar.gz".into(),
                    },
                    cx,
                )
            })
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while std::fs::read_to_string(dir.join("note.txt"))
            .ok()
            .as_deref()
            != Some("archive me")
        {
            ui.run_until_parked();
            assert!(Instant::now() < deadline);
        }
        assert_eq!(
            std::fs::read_to_string(dir.join("note.txt")).unwrap(),
            "archive me"
        );
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
}


#[cfg(all(test, feature = "ui-tests"))]
mod refresh_tests;
