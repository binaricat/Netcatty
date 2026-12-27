use super::*;
use crate::runtime::sftp_runtime::pause_tests::{payload, Target};
use crate::shell::ui_test_support::{click, offline_window, wait};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn session_peer_mirrors_a_live_upload_and_controls_the_owner_without_another_writer() {
    use SftpTransferStatus::{Active, Cancelled, Completed, Paused, Pausing};
    let profile = tempfile::tempdir().unwrap();
    let unrelated = tempfile::tempdir().unwrap();
    let (app, owner, mut main) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let new_peer = |root: &std::path::Path| open_peer(&app, &owner, root);
    let (peer, mut ui) = new_peer(profile.path());
    let (other, _other_ui) = new_peer(unrelated.path());
    let (ctrl, rt) = main.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let target = Target::default();
    let job = rt.block_on(target.start(ctrl.clone(), profile.path(), "mirror"));
    let matches = |cx: &App, shell: &Entity<NetcattyShell>, status| {
        let rows = &shell.read(cx).sftp_state.transfers;
        rows.len() == 2
            && rows
                .iter()
                .any(|t| t.target_path == "/out-mirror" && t.status == status)
    };
    wait(&mut ui, "observer receives live rows", |ui| {
        ui.read(|cx| matches(cx, &peer, Active))
    });
    ui.read(|cx| {
        let view = &peer.read(cx).sftp_state;
        assert_eq!(view.queue_active_count(), 0);
        assert_eq!(view.active_transfers_count(), 0);
        assert_eq!(global_center::badge(&view.transfers).count, 1);
        assert!(other.read(cx).sftp_state.transfers.is_empty());
        assert!(view
            .transfers
            .iter()
            .all(|row| row.details.peer_window == Some(owner.entity_id().as_u64())));
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-batch-Pause");
    wait(&mut ui, "pause routed to owner", |ui| {
        ui.read(|cx| matches(cx, &peer, Pausing) && matches(cx, &owner, Pausing))
    });
    assert_eq!(*target.acknowledged.lock(), 0);
    target.release.notify_one();
    wait(&mut ui, "pause receipt propagated", |ui| {
        ui.read(|cx| matches(cx, &peer, Paused) && matches(cx, &owner, Paused))
    });
    let (late, mut late_ui) = new_peer(profile.path());
    late_ui.read(|cx| {
        assert!(matches(cx, &late, Paused));
        let check = |shell: &Entity<NetcattyShell>| {
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .find(|row| row.details.parent_id.is_some())
                .unwrap()
                .transferred_bytes
        };
        assert_eq!(check(&late), check(&owner));
        assert_eq!(check(&peer), check(&owner));
        assert!(other.read(cx).sftp_state.transfers.is_empty());
    });
    click(&mut late_ui, "top-tabs-transfers");
    click(&mut late_ui, "tc-batch-Resume");
    wait(&mut ui, "completion reaches the other two windows", |ui| {
        ui.read(|cx| {
            [&owner, &peer, &late]
                .iter()
                .all(|s| matches(cx, s, Completed))
        })
    });
    rt.block_on(job).unwrap().unwrap();
    assert_eq!(*target.bytes.lock(), payload("mirror"));
    click(&mut ui, "tc-bucket-Completed");
    click(&mut ui, "tc-clear");
    wait(&mut ui, "history removed from all windows", |ui| {
        ui.read(|cx| {
            [&owner, &peer, &late, &other]
                .iter()
                .all(|s| s.read(cx).sftp_state.transfers.is_empty())
        })
    });
    assert!(ctrl.restored_items().unwrap().is_empty());
    let second = Target::default();
    let job = rt.block_on(second.start(ctrl.clone(), profile.path(), "cancel"));
    wait(&mut late_ui, "second transfer visible", |ui| {
        ui.read(|cx| late.read(cx).sftp_state.transfers.len() == 2)
    });
    click(&mut late_ui, "tc-batch-Cancel");
    second.release.notify_one();
    wait(&mut late_ui, "cancellation propagates to all peers", |ui| {
        ui.read(|cx| {
            [&owner, &peer, &late].iter().all(|s| {
                s.read(cx)
                    .sftp_state
                    .transfers
                    .iter()
                    .any(|row| row.target_path == "/out-cancel" && row.status == Cancelled)
            })
        })
    });
    assert!(rt.block_on(job).unwrap().is_err());
    assert!(ui.read(|cx| other.read(cx).sftp_state.transfers.is_empty()));
    app.quit();
}

#[::core::prelude::v1::test]
fn resume_all_with_pending_pause_reaches_owner_before_first_write_receipt() {
    use SftpTransferStatus::{Active, Completed, Pausing, Queued};
    let profile = tempfile::tempdir().unwrap();
    let (app, owner, mut main) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let new_peer = |root: &std::path::Path| open_peer(&app, &owner, root);
    let (peer, mut ui) = new_peer(profile.path());
    let (ctrl, rt) = main.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let target = Target::default();
    let job = rt.block_on(target.start(ctrl, profile.path(), "early"));
    let matches = |cx: &App, shell: &Entity<NetcattyShell>, status| {
        let rows = &shell.read(cx).sftp_state.transfers;
        rows.len() == 2
            && rows
                .iter()
                .any(|t| t.target_path == "/out-early" && t.status == status)
    };
    wait(&mut ui, "observer receives live rows", |ui| {
        ui.read(|cx| matches(cx, &peer, Active))
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-batch-Pause");
    wait(&mut ui, "pending pause mirrored", |ui| {
        ui.read(|cx| matches(cx, &peer, Pausing) && matches(cx, &owner, Pausing))
    });
    click(&mut ui, "tc-batch-Resume");
    wait(&mut ui, "pending pause withdrawn", |ui| {
        ui.read(|cx| {
            [&owner, &peer]
                .iter()
                .all(|s| matches(cx, s, Queued) || matches(cx, s, Active))
        })
    });
    assert_eq!(*target.acknowledged.lock(), 0);
    target.release.notify_one();
    wait(&mut ui, "write completed on both windows", |ui| {
        ui.read(|cx| matches(cx, &peer, Completed) && matches(cx, &owner, Completed))
    });
    rt.block_on(job).unwrap().unwrap();
    assert_eq!(*target.bytes.lock(), payload("early"));
    app.quit();
}

fn open_peer(
    app: &TestAppContext,
    owner: &Entity<NetcattyShell>,
    root: &std::path::Path,
) -> (Entity<NetcattyShell>, VisualTestContext) {
    let (handle, shell) = app.update(|cx| {
        let appearance = owner.read(cx).appearance.clone();
        let vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
        let settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| {
                NetcattyShell::with_window_role(
                    appearance,
                    Some(vault),
                    Some(settings),
                    ShellWindowRole::SessionPeer,
                    None,
                    w,
                    cx,
                )
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, app);
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    (shell, ui)
}

#[::core::prelude::v1::test]
fn closing_the_source_pauses_roots_recovers_only_automatic_pauses_and_preserves_the_checkpoint() {
    use SftpTransferStatus::{Active, Completed, Paused, Pausing};
    let profile = tempfile::tempdir().unwrap();
    let (app, main, _ui) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let (owner, mut ui) = open_peer(&app, &main, profile.path());
    let (ctrl, rt) = ui.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let manual = Target::default();
    let automatic = Target::default();
    let one = rt.block_on(manual.start(ctrl.clone(), profile.path(), "manual"));
    let two = rt.block_on(automatic.start(ctrl.clone(), profile.path(), "automatic"));
    let status = |cx: &App, path: &str| {
        owner
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .find(|t| t.target_path == path)
            .map(|t| t.status)
    };
    wait(&mut ui, "both writers active", |ui| {
        ui.read(|cx| {
            status(cx, "/out-manual") == Some(Active)
                && status(cx, "/out-automatic") == Some(Active)
        })
    });
    ui.update(|_, cx| {
        owner.update(cx, |s, cx| {
            let id = s
                .sftp_state
                .transfers
                .iter()
                .find(|t| t.target_path == "/out-manual")
                .unwrap()
                .id
                .clone();
            s.handle_sftp_action(SftpAction::PauseTransfer(id), cx);
        })
    });
    manual.release.notify_one();
    wait(&mut ui, "first paused by user", |ui| {
        ui.read(|cx| status(cx, "/out-manual") == Some(Paused))
    });
    assert!(!ui.update(crate::shell::tray::should_close_shell));
    ui.read(|cx| {
        assert_eq!(status(cx, "/out-automatic"), Some(Pausing));
        assert!(owner.read(cx).pending_quit_transfers_count.is_none());
    });
    automatic.release.notify_one();
    wait(&mut ui, "only two roots need confirmation", |ui| {
        ui.read(|cx| owner.read(cx).pending_quit_transfers_count == Some(2))
    });
    let before = manual.bytes.lock().clone();
    click(&mut ui, "quit-transfers-cancel-btn");
    wait(&mut ui, "only automatic pause resumed", |ui| {
        ui.read(|cx| status(cx, "/out-automatic") == Some(Completed))
    });
    rt.block_on(two).unwrap().unwrap();
    assert_eq!(*automatic.bytes.lock(), payload("automatic"));
    assert_eq!(*manual.bytes.lock(), before);
    assert_eq!(ui.read(|cx| status(cx, "/out-manual")), Some(Paused));
    assert!(!ui.update(crate::shell::tray::should_close_shell));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.read(|cx| owner.read(cx).pending_quit_transfers_count),
        Some(1)
    );
    ui.update(|w, cx| {
        owner.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::QuitTransfersConfirm, w, cx)
        })
    });
    assert!(rt
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(8), one).await })
        .unwrap()
        .unwrap()
        .is_err());
    let rows = ctrl.restored_items().unwrap();
    let part = rows
        .iter()
        .find(|t| t.target_path == "/out-manual/data")
        .unwrap();
    assert_eq!(part.details.checkpoint_bytes, Some(before.len() as u64));
    assert_ne!(part.status, SftpTransferStatus::Cancelled);
    assert_eq!(*manual.bytes.lock(), before);
    app.quit();
}

#[::core::prelude::v1::test]
fn source_close_refusal_preserves_conflict_then_confirmation_releases_without_overwrite() {
    use crate::chrome::sftp::state::LOCAL_FS_KEY;
    let root = tempfile::tempdir().unwrap();
    let (app, main, mut observer) = offline_window(root.path());
    app.background_executor.allow_parking();
    let (owner, mut ui) = open_peer(&app, &main, root.path());
    let (ctrl, rt) = ui.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let path = root.path().join("file.txt");
    let dest = root.path().join("sub");
    std::fs::create_dir(&dest).unwrap();
    std::fs::write(&path, b"new").unwrap();
    std::fs::write(dest.join("file.txt"), b"old").unwrap();
    let dir = dest.clone();
    let job = rt.spawn(async move {
        ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            path.to_str().unwrap(),
            dir.to_str().unwrap(),
            false,
            SftpPaneSide::Right,
            &mut Default::default(),
        )
        .await
    });
    wait(&mut ui, "conflict", |ui| {
        ui.read(|cx| owner.read(cx).sftp_state.active_transfers_count() == 1)
    });
    wait(&mut observer, "observer sees pending choice", |ui| {
        ui.read(|cx| {
            main.read(cx)
                .sftp_state
                .transfers
                .iter()
                .any(|r| r.details.prompt.is_some())
        })
    });
    let prompt = observer.read(|cx| {
        main.read(cx).sftp_state.transfers[0]
            .details
            .prompt
            .clone()
            .unwrap()
    });
    assert!(!ui.update(crate::shell::tray::should_close_shell));
    ui.update(|w, cx| {
        owner.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::QuitTransfersCancel, w, cx)
        })
    });
    assert!(!job.is_finished());
    assert!(!ui.update(crate::shell::tray::should_close_shell));
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_secs(6));
    ui.run_until_parked();
    assert_eq!(
        ui.read(|cx| owner.read(cx).pending_quit_transfers_count),
        None
    );
    ui.update(|w, cx| {
        owner.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::QuitTransfersConfirm, w, cx)
        })
    });
    assert!(!ui.read(|cx| owner.read(cx).is_quitting));
    assert!(!job.is_finished());
    assert!(!ui.update(crate::shell::tray::should_close_shell));
    ui.update(|w, cx| {
        owner.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::QuitTransfersConfirm, w, cx)
        })
    });
    assert!(rt
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(5), job).await })
        .unwrap()
        .unwrap()
        .is_err());
    drop(owner);
    drop(ui);
    wait(
        &mut observer,
        "no orphan resume after source closed",
        |ui| {
            ui.read(|cx| {
                main.read(cx)
                    .sftp_state
                    .transfers
                    .iter()
                    .all(|r| r.id != prompt.transfer_id)
            })
        },
    );
    observer.update(|_, cx| {
        main.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::ForConflict(
                    prompt.clone(),
                    Box::new(SftpAction::ResolveTransferConflict {
                        id: prompt.transfer_id.clone(),
                        resolution: crate::chrome::sftp::state::SftpConflictResolution::Overwrite,
                        apply_to_all: false,
                    }),
                ),
                cx,
            );
        })
    });
    assert_eq!(std::fs::read(dest.join("file.txt")).unwrap(), b"old");
    app.quit();
}

#[::core::prelude::v1::test]
fn application_quit_needs_all_owners_and_never_reuses_a_window_close_vote() {
    use crate::shell::tray::transfer_quit::ready;
    struct QuitConfirmed;
    impl Global for QuitConfirmed {}
    let profile = tempfile::tempdir().unwrap();
    let (app, main, mut main_ui) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let (owner, mut ui) = open_peer(&app, &main, profile.path());
    let (ctrl, rt) = main_ui.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let target = Target::default();
    let first = rt.block_on(target.start(ctrl.clone(), profile.path(), "application"));
    wait(&mut ui, "source running", |ui| {
        ui.read(|cx| owner.read(cx).sftp_state.active_transfers_count() == 1)
    });
    let (reply, answer) = async_channel::bounded(1);
    main_ui.update(|_, cx| {
        main.update(cx, |s, _| {
            use crate::chrome::sftp::state::SftpConflictItem;
            s.sftp_state.request_transfer_conflict(
                SftpConflictItem {
                    transfer_id: "choice".into(),
                    source_fs_key: "local".into(),
                    target_fs_key: "local".into(),
                    target_side: SftpPaneSide::Right,
                    target_dir: "/test".into(),
                    file_name: "example".into(),
                    source_path: "/fixture/example".into(),
                    target_path: "/test/example".into(),
                    is_directory: false,
                    existing_type: None,
                    apply_to_all_count: None,
                    existing_size: 3,
                    new_size: 3,
                    existing_modified: String::new(),
                    new_modified: String::new(),
                },
                reply,
            );
        })
    });
    let request = || app.update(|cx| ready(cx, |cx| cx.set_global(QuitConfirmed)));
    assert!(!request());
    assert!(!request());
    target.release.notify_one();
    wait(&mut ui, "two independent owners prompt once", |ui| {
        ui.read(|cx| {
            owner.read(cx).pending_quit_transfers_count == Some(1)
                && main.read(cx).pending_quit_transfers_count == Some(1)
        })
    });
    let vote = |ui: &mut VisualTestContext, owner: &Entity<NetcattyShell>, action| {
        ui.update(|w, cx| owner.update(cx, |s, cx| s.handle_overlay_action(action, w, cx)));
        ui.run_until_parked();
    };
    vote(&mut ui, &owner, OverlayAction::QuitTransfersConfirm);
    assert!(!ui.read(|cx| cx.has_global::<QuitConfirmed>()));
    vote(&mut main_ui, &main, OverlayAction::QuitTransfersCancel);
    wait(&mut ui, "refusal resumes application-paused work", |ui| {
        ui.read(|cx| owner.read(cx).sftp_state.active_transfers_count() == 0)
    });
    rt.block_on(first).unwrap().unwrap();
    assert_eq!(*target.bytes.lock(), payload("application"));
    assert!(!answer.is_closed());
    assert!(!ui.read(|cx| cx.has_global::<QuitConfirmed>()));
    assert!(!main_ui.read(|cx| main.read(cx).transfers_confirmed_force_close));
    assert!(!ui.read(|cx| owner.read(cx).transfers_confirmed_force_close));
    let second = Target::default();
    let job = rt.block_on(second.start(ctrl.clone(), profile.path(), "quit-all"));
    wait(&mut ui, "second job", |ui| {
        ui.read(|cx| owner.read(cx).sftp_state.active_transfers_count() == 1)
    });
    assert!(!ui.update(crate::shell::tray::should_close_shell));
    assert!(!request());
    second.release.notify_one();
    wait(&mut ui, "window prompt", |ui| {
        ui.read(|cx| owner.read(cx).pending_quit_transfers_count == Some(1))
    });
    vote(&mut ui, &owner, OverlayAction::QuitTransfersCancel);
    rt.block_on(job).unwrap().unwrap();
    assert_eq!(*second.bytes.lock(), payload("quit-all"));
    wait(&mut ui, "single-window refusal completed", |ui| {
        ui.read(|cx| owner.read(cx).sftp_state.active_transfers_count() == 0)
    });
    assert!(!request());
    vote(&mut main_ui, &main, OverlayAction::QuitTransfersConfirm);
    assert!(main_ui.read(|cx| cx.has_global::<QuitConfirmed>()));
    app.quit();
}

#[::core::prelude::v1::test]
fn peer_can_retry_a_failed_pause_without_advancing_the_writer() {
    use SftpTransferStatus::{Active, Completed, Paused, Pausing};
    for directory in [false, true] {
        let profile = tempfile::tempdir().unwrap();
        let (app, owner, mut main) = offline_window(profile.path());
        app.background_executor.allow_parking();
        let (peer, mut ui) = open_peer(&app, &owner, profile.path());
        let (ctrl, rt) = main.update(|_, cx| {
            (
                owner.read(cx).sftp_controller.clone(),
                TokioRuntime::handle(cx),
            )
        });
        let target = Target::default();
        let expected = payload("retry");
        let job = if directory {
            rt.block_on(target.start(ctrl.clone(), profile.path(), "retry"))
        } else {
            rt.block_on(target.start_single(ctrl.clone(), profile.path(), &expected))
        };
        let both = |cx: &App, status, failed| {
            [&owner, &peer].iter().all(|shell| {
                shell.read(cx).sftp_state.transfers.iter().any(|row| {
                    row.details.parent_id.is_none()
                        && row.status == status
                        && row.pause_failed() == failed
                        && row.details.is_directory == directory
                })
            })
        };
        // A single file can still be Queued until the first WRITE receipt.
        wait(&mut ui, "pending upload", |ui| {
            ui.read(|cx| both(cx, Active, false) || both(cx, SftpTransferStatus::Queued, false))
        });
        let id = ui.read(|cx| {
            peer.read(cx)
                .sftp_state
                .transfers
                .iter()
                .find(|row| row.details.parent_id.is_none())
                .unwrap()
                .id
                .clone()
        });
        let pause: &'static str = Box::leak(format!("tc-Pause-{id}").into_boxed_str());
        let resume: &'static str = Box::leak(format!("tc-Resume-{id}").into_boxed_str());
        click(&mut ui, "top-tabs-transfers");
        click(&mut ui, "tc-batch-Pause");
        wait(&mut ui, "draining", |ui| {
            ui.read(|cx| both(cx, Pausing, false))
        });
        assert!(ui.debug_bounds(resume).is_none());
        let lock = profile.path().join("sftp-transfer-center.lock");
        std::fs::remove_file(&lock).unwrap();
        std::fs::create_dir(&lock).unwrap();
        target.release.notify_one();
        wait(&mut ui, "pause failure reaches peer", |ui| {
            ui.read(|cx| both(cx, Pausing, true))
        });
        let offset = *target.acknowledged.lock();
        assert!(ui.debug_bounds(resume).is_some());
        std::fs::remove_dir(&lock).unwrap();
        click(&mut ui, pause);
        wait(&mut ui, "retried pause confirmed", |ui| {
            ui.read(|cx| both(cx, Paused, false))
        });
        assert_eq!(*target.acknowledged.lock(), offset);
        assert!(ctrl.restored_items().unwrap().iter().any(|r| {
            !r.details.is_directory && r.details.checkpoint_bytes == Some(offset as u64)
        }));
        click(&mut ui, resume);
        wait(&mut ui, "continued from same receipt", |ui| {
            ui.read(|cx| both(cx, Completed, false))
        });
        rt.block_on(job).unwrap().unwrap();
        assert_eq!(*target.bytes.lock(), expected);
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn global_conflict_choice_reaches_only_the_live_unlocked_source_once() {
    use crate::chrome::sftp::state::{SftpConflictResolution, LOCAL_FS_KEY};
    let profile = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (app, owner, mut main) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let (peer, mut ui) = open_peer(&app, &owner, profile.path());
    let (unrelated, _other_ui) = open_peer(&app, &owner, other.path());
    let (ctrl, rt) = main.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let path = profile.path().join("file.txt");
    let dest = profile.path().join("sub");
    std::fs::create_dir(&dest).unwrap();
    std::fs::write(&path, b"new").unwrap();
    std::fs::write(dest.join("file.txt"), b"old").unwrap();
    let dir = dest.clone();
    let job = rt.spawn(async move {
        ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            path.to_str().unwrap(),
            dir.to_str().unwrap(),
            false,
            SftpPaneSide::Right,
            &mut Default::default(),
        )
        .await
    });
    wait(&mut ui, "conflict mirrored", |ui| {
        ui.read(|cx| {
            peer.read(cx)
                .sftp_state
                .transfers
                .iter()
                .any(|t| t.details.prompt.is_some())
        })
    });
    let prompt = ui.read(|cx| {
        let view = &peer.read(cx).sftp_state;
        assert!(view.visible_modal().is_none());
        assert_eq!(view.active_transfers_count(), 0);
        assert!(unrelated.read(cx).sftp_state.transfers.is_empty());
        assert!(global_center::Command::Resume
            .actions(view, None)
            .is_empty());
        view.transfers[0].details.prompt.clone().unwrap()
    });
    let id = &prompt.transfer_id;
    let (late, mut late_ui) = open_peer(&app, &owner, profile.path());
    assert!(late_ui.read(|cx| late.read(cx).sftp_state.inline_conflict(id).is_some()));
    let replace: &'static str =
        Box::leak(format!("tc-conflict-{id}-Overwrite-false").into_boxed_str());
    click(&mut ui, "top-tabs-transfers");
    main.update(|_, cx| owner.update(cx, |s, _| s.app_locked = true));
    click(&mut ui, replace);
    main.update(|_, cx| owner.update(cx, |s, _| s.app_locked = false));
    assert!(!job.is_finished());
    assert_eq!(std::fs::read(dest.join("file.txt")).unwrap(), b"old");
    click(&mut late_ui, "top-tabs-transfers");
    click(&mut late_ui, replace);
    wait(&mut ui, "choice and publication mirrored", |ui| {
        ui.read(|cx| {
            [&owner, &peer, &late].iter().all(|s| {
                let state = &s.read(cx).sftp_state;
                state.inline_conflict(id).is_none()
                    && state
                        .transfers
                        .iter()
                        .any(|row| row.id == *id && row.status == SftpTransferStatus::Completed)
            })
        })
    });
    rt.block_on(job).unwrap().unwrap();
    assert_eq!(std::fs::read(dest.join("file.txt")).unwrap(), b"new");
    let (reply, rx) = async_channel::bounded(1);
    main.update(|_, cx| {
        owner.update(cx, |s, cx| {
            s.sftp_state
                .request_transfer_conflict((*prompt).clone(), reply);
            s.share_transfer(id, false, cx);
        })
    });
    ui.update(|_, cx| {
        peer.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::ForConflict(
                    prompt.clone(),
                    Box::new(SftpAction::ResolveTransferConflict {
                        id: id.clone(),
                        resolution: SftpConflictResolution::Overwrite,
                        apply_to_all: true,
                    }),
                ),
                cx,
            );
        })
    });
    assert!(rx.is_empty());
    main.update(|_, cx| {
        owner.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::ResolveConflict(SftpConflictResolution::Skip),
                cx,
            );
        })
    });
    assert_eq!(
        rx.try_recv().unwrap(),
        (SftpConflictResolution::Skip, false)
    );
    wait(&mut ui, "owner decision cleared both peers", |ui| {
        ui.read(|cx| {
            [&peer, &late]
                .iter()
                .all(|s| s.read(cx).sftp_state.inline_conflict(id).is_none())
        })
    });
    app.quit();
}

#[path = "peer_target_tests.rs"]
mod peer_target;

#[::core::prelude::v1::test]
fn session_peer_quick_controls_omit_the_external_mcp_switch() {
    let profile = tempfile::tempdir().unwrap();
    let (app, owner, _main) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let (_peer, mut ui) = open_peer(&app, &owner, profile.path());
    click(&mut ui, "top-tabs-quick-controls");
    assert!(ui.debug_bounds("qc-opacity-toggle").is_some());
    assert!(ui.debug_bounds("qc-external-mcp").is_none());
    assert!(ui.debug_bounds("qc-external-mcp-switch").is_none());
    app.quit();
}
