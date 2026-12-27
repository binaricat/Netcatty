use super::ui_test_support::{click, window};
use super::*;
use crate::chrome::sftp::state::LOCAL_FS_KEY;
use gpui_kit::test::TestWindowExt;
use std::time::Duration;

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn cancelled_archive_sidebar_after_process_exit() {
    use super::ui_test_support::{offline_window, wait};
    use crate::chrome::sftp::{ARCHIVE_CLEANUP_WARNING, EXTRACTION_WARNING};
    use netcatty_transport::sftp::compressed_upload::build_remote_archive_path;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PHASE: &str = "NETCATTY_TEST_ARCHIVE_REOPEN_PHASE";
    const KEY: &str = "fixture-upload";
    let Ok(phase) = std::env::var(PHASE) else {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let stamp = chrono::Utc::now().timestamp_millis();
        let task = |id: &str, key: &str, warning: Option<&str>| json!({
            "id":id, "fileName":id, "sourcePath":root.join("source").join(id),
            "targetPath":root.join(id), "sourceConnectionId":LOCAL_FS_KEY,
            "targetConnectionId":key, "direction":"upload", "status":"cancelled",
            "isDirectory":true, "startTime":stamp, "endTime":stamp, "updatedAt":stamp,
            "warning":warning
        });
        let history = root.join("sftp-transfer-center.json");
        std::fs::write(&history, json!({"version":1,"tasks":[
            task("residual", KEY, Some(ARCHIVE_CLEANUP_WARNING)),
            task("clean", "fixture-clean", None),
            task("other", "fixture-other", Some(EXTRACTION_WARNING))
        ]}).to_string()).unwrap();
        let archive = build_remote_archive_path(root.to_str().unwrap(), "residual", "residual");
        for stage in ["first", "reopen"] {
            let bytes = stage.as_bytes();
            let replacement = root.join("replacement");
            std::fs::write(&replacement, bytes).unwrap();
            std::fs::rename(replacement, &archive).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "shell::transfer_center_tests::cancelled_archive_sidebar_after_process_exit", "--nocapture"])
                .env_clear().env("HOME", &root).env("CFFIXED_USER_HOME", &root)
                .env("TMPDIR", &root).env("NETCATTY_UI_TEST_PROFILE", &root)
                .env("PATH", "/usr/bin:/bin").env("SHELL", "/bin/sh").env(PHASE, stage)
                .current_dir(&root).output().unwrap();
            assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"), "{output:?}");
            assert_eq!(std::fs::read(&archive).unwrap(), bytes);
        }
        return;
    };

    let root = std::env::current_dir().unwrap();
    let (app, shell, mut ui) = offline_window(&root);
    app.background_executor.allow_parking();
    let attempts = Arc::new(AtomicUsize::new(0));
    let ctrl = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.sftp_state.transfers.len(), 3);
        for (id, warning) in [("residual", Some(ARCHIVE_CLEANUP_WARNING)), ("clean", None), ("other", Some(EXTRACTION_WARNING))] {
            let row = s.sftp_state.transfers.iter().find(|t| t.id == id).unwrap();
            assert_eq!(row.status, SftpTransferStatus::Cancelled);
            assert_eq!(row.details.warning.as_deref(), warning);
        }
        s.sftp_controller.clone()
    });
    assert!(ctrl.session(KEY).is_err());
    let counter = attempts.clone();
    ctrl.set_dedicated_opener(Arc::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(netcatty_transport::types::TransportError::Cancelled) })
    }));
    if phase == "first" {
        click(&mut ui, "top-tabs-transfers");
        assert!(ui.debug_bounds("tc-warning-residual").is_some());
        assert!(ui.debug_bounds("tc-warning-other").is_some());
        assert!(ui.debug_bounds("tc-warning-clean").is_none());
    } else {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.on_new_local_shell_action(&NewLocalShellAction, w, cx)));
        wait(&mut ui, "local terminal", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        click(&mut ui, "terminal-toolbar-Sftp");
        wait(&mut ui, "local sidebar", |ui| {
            ui.debug_bounds("sftp-file-list-sidebar").is_some()
        });
        assert!(ui.debug_bounds("sp-sftp-transfer-queue").is_none());
        // Bind the mounted terminal sidebar to the synthetic endpoint, without opening SSH.
        for key in [KEY, "fixture-clean", "fixture-other", KEY] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    let id = s.sidebar_files.active.clone().unwrap();
                    s.sidebar_files.tabs.get_mut(&id).unwrap().bind_restored_queue_fixture(key);
                    cx.notify();
                });
                w.render_frame(cx);
            });
            assert!(ui.debug_bounds("sp-sftp-transfer-queue").is_some());
            assert_eq!(ui.debug_bounds("tc-warning-residual").is_some(), key == KEY);
            assert!(ui.debug_bounds("tc-warning-clean").is_none());
            assert_eq!(ui.debug_bounds("tc-warning-other").is_some(), key == "fixture-other");
        }
        assert!(ui.debug_bounds("global-sftp-transfer-center").is_none());
    }
    ui.run_until_parked();
    app.quit();
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
}

#[::core::prelude::v1::test]
fn sftp_conflict_queue_refocuses_each_source_across_tabs() {
    use crate::chrome::sftp::{
        state::{SftpConflictItem, SftpConflictResolution as Choice, SftpPaneSide},
        transfer_center::SftpConflictExistingType::{Directory, File, Symlink},
    };
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let cases = [
        (true, Some(Directory), Choice::Overwrite),
        (true, Some(Directory), Choice::Merge),
        (true, Some(Symlink), Choice::Overwrite),
        (true, Some(File), Choice::Rename),
        (true, None, Choice::Rename),
        (false, Some(File), Choice::Overwrite),
    ];
    let mut replies = Vec::new();
    ui.update(|w, cx| {
        bind_global_keybindings(cx);
        shell.update(cx, |s, cx| {
            s.select_tab(SFTP_TAB_ID.into(), w, cx);
            for (i, (is_directory, existing_type, _)) in cases.iter().copied().enumerate() {
                let (send, receive) = async_channel::bounded(1);
                replies.push(receive);
                s.sftp_state.request_transfer_conflict(SftpConflictItem {
                    transfer_id: format!("batch-{i}"),
                    source_fs_key: format!("source-{i}"),
                    target_fs_key: format!("target-{i}"),
                    target_side: SftpPaneSide::Right,
                    target_dir: "/dest".into(),
                    file_name: "same".into(),
                    source_path: "/from/same".into(),
                    target_path: "/dest/same".into(),
                    is_directory,
                    existing_type,
                    apply_to_all_count: None,
                    existing_size: 20,
                    new_size: 10,
                    existing_modified: String::new(),
                    new_modified: String::new(),
                }, send);
            }
            cx.notify();
        });
    });
    let render = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    for (i, (_, _, expected)) in cases.into_iter().enumerate() {
        render(&mut ui);
        if i == 0 {
            // Leave Merge for Replace. The next directory must reset to Merge.
            ui.simulate_keystrokes("tab");
        }
        // Conflicts stay visible globally. Switching tabs must not answer them.
        if i >= 4 {
            let tab = if i == 4 { VAULT_TAB_ID } else { SFTP_TAB_ID };
            ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(tab.into(), w, cx)));
            render(&mut ui);
            assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), tab);
            assert!(replies[i..].iter().all(|reply| reply.is_empty()));
        }
        ui.read(|cx| {
            let Some(SftpModalState::Conflict { items, .. }) = shell.read(cx).sftp_state.visible_modal() else {
                panic!("missing conflict {i}");
            };
            assert_eq!(items[0].source_fs_key, format!("source-{i}"));
            assert_eq!(items[0].target_fs_key, format!("target-{i}"));
        });
        ui.simulate_keystrokes("enter");
        render(&mut ui);
        assert_eq!(replies[i].try_recv(), Ok((expected, false)), "source {i}");
        assert!(replies[i + 1..].iter().all(|reply| reply.is_empty()));
    }
    assert!(ui.read(|cx| shell.read(cx).sftp_state.visible_modal().is_none()));
    app.quit();
}

#[::core::prelude::v1::test]
fn global_transfer_center_lists_real_transfers_and_preserves_failed_rows_when_clearing() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let (ctrl, rt) = ui.update(|_, cx| {
        (
            shell.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let source = root.path().join("input");
    std::fs::write(&source, b"payload from the transfer window test").unwrap();
    for n in 0..7 {
        let dest = root.path().join(format!("output-{n}"));
        rt.block_on(ctrl.transfer_file(
            format!("task-{n}"),
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            source.to_str().unwrap(),
            dest.to_str().unwrap(),
            "First folder",
            "Second folder",
            None,
        ))
        .unwrap();
        assert_eq!(
            std::fs::read(dest).unwrap(),
            std::fs::read(&source).unwrap()
        );
    }
    let missing = root.path().join("removed-source");
    let untouched = root.path().join("existing-target");
    std::fs::write(&untouched, b"keep").unwrap();
    assert!(
        rt.block_on(ctrl.transfer_file(
            "failed-example".into(),
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            missing.to_str().unwrap(),
            untouched.to_str().unwrap(),
            "First folder",
            "Second folder",
            None
        ))
        .is_err()
    );
    assert_eq!(std::fs::read(&untouched).unwrap(), b"keep");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        ui.run_until_parked();
        if ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .filter(|t| {
                    t.status == SftpTransferStatus::Completed
                        || t.status == SftpTransferStatus::Failed
                })
                .count()
                == 8
        }) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.read(|cx| {
        assert!(
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .all(|t| t.source_label == "First folder" && t.target_label == "Second folder")
        )
    });
    app.quit();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    click(&mut ui, "top-tabs-transfers");
    let button = ui.debug_bounds("top-tabs-transfers").unwrap();
    let card = ui.debug_bounds("global-sftp-transfer-center").unwrap();
    assert!((card.right() - button.right()).abs() < px(1.));
    assert!((card.top() - (button.bottom() + px(5.))).abs() < px(1.));
    assert_eq!(card.size.width, px(460.));
    assert!(ui.debug_bounds("tc-row-task-0").is_some());
    click(&mut ui, "tc-bucket-Attention");
    assert!(ui.debug_bounds("tc-row-failed-example").is_some());
    assert!(ui.debug_bounds("tc-row-task-0").is_none());
    click(&mut ui, "tc-bucket-Completed");
    assert!(ui.debug_bounds("tc-row-task-0").is_some());
    assert!(ui.debug_bounds("tc-row-failed-example").is_none());
    click(&mut ui, "tc-clear");
    ui.read(|cx| {
        let tasks = &shell.read(cx).sftp_state.transfers;
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].status, SftpTransferStatus::Failed);
    });
    click(&mut ui, "top-tabs-transfers");
    assert!(ui.debug_bounds("global-sftp-transfer-center").is_none());
    app.quit();
    let (_app, shell, ui) = window(root.path());
    ui.read(|cx| {
        let tasks = &shell.read(cx).sftp_state.transfers;
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, "failed-example");
        assert!(tasks[0].error.as_ref().is_some_and(|s| !s.is_empty()));
    });
}

#[::core::prelude::v1::test]
fn interrupted_transfer_restores_from_disk_and_resumes_or_cancels_from_the_window() {
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.txt");
    let payload = b"prefix followed by the rest";
    std::fs::write(&source, payload).unwrap();
    let modified = std::fs::metadata(&source)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut records = Vec::new();
    for id in ["resume", "changed", "cancel"] {
        let dest = root.path().join(id);
            std::fs::write(
            &dest,
            if id == "changed" {
                &b"short"[..]
            } else {
                &b"prefix"[..]
            },
        )
        .unwrap();
        records.push(json!({"id":id,"fileName":id,"sourcePath":source,"targetPath":dest,"sourceConnectionId":LOCAL_FS_KEY,"targetConnectionId":LOCAL_FS_KEY,
            "status":"transferring","direction":"upload","sourceHostLabel":"A","targetHostLabel":"B","startTime":stamp,"totalBytes":payload.len(),"transferredBytes":6,
            "checkpointBytes":6,"sourceLastModified":modified,"targetConnectionKey":"local"}));
    }
    for (id,status) in [("unpublished-paused","paused"),("unpublished-failed","failed")] {
        let mut pending=records[0].clone();
        pending["id"]=json!(id);
        pending["status"]=json!(status);
        pending["resumable"]=json!(false);
        pending["retryable"]=json!(false);
        records.push(pending);
    }
    std::fs::write(
        root.path().join("sftp-transfer-center.json"),
        json!({"version":1,"tasks":records}).to_string(),
    )
    .unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    ui.read(|cx| {
        assert!(
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .all(|t|t.status==if t.id=="unpublished-failed"{SftpTransferStatus::Failed}else{SftpTransferStatus::Interrupted})
        )
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-bucket-Attention");
    assert!(ui.debug_bounds("tc-row-unpublished-paused").is_some());
    assert!(ui.debug_bounds("tc-row-unpublished-failed").is_some());
    assert!(ui.debug_bounds("tc-Resume-unpublished-paused").is_none());
    assert!(ui.debug_bounds("tc-Resume-unpublished-failed").is_none());
    for (button, id, expected) in [
        ("tc-Resume-resume", "resume", SftpTransferStatus::Completed),
        ("tc-Cancel-cancel", "cancel", SftpTransferStatus::Cancelled),
    ] {
        click(&mut ui, button);
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.read(|cx| {
                shell
                    .read(cx)
                    .sftp_state
                    .transfers
                    .iter()
                    .any(|t| t.id == id && t.status == expected)
            }) {
                break;
            }
            assert!(Instant::now() < until, "waiting for {id} to settle");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    click(&mut ui, "tc-Resume-changed");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        ui.run_until_parked();
        if ui.read(|cx| {
            let tasks = &shell.read(cx).sftp_state.transfers;
            tasks
                .iter()
                .any(|t| t.id == "resume" && t.status == SftpTransferStatus::Completed)
                && tasks.iter().any(|t| {
                    t.id == "changed"
                        && t.status == SftpTransferStatus::Failed
                        && t.error.as_ref().is_some_and(|e| e.contains("partial file"))
                })
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "unexpected restored statuses: {:?}",
            ui.read(|cx| shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .map(|t| (&t.id, t.status, &t.error))
                .map(|(id, s, e)| (id.clone(), s, e.clone()))
                .collect::<Vec<_>>())
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read(root.path().join("resume")).unwrap(), payload);
    assert_eq!(
        std::fs::read(root.path().join("changed")).unwrap(),
        b"short"
    );
    assert_eq!(
        std::fs::read(root.path().join("cancel")).unwrap(),
        b"prefix"
    );
    app.quit();
    let (_app, shell, ui) = window(root.path());
    ui.read(|cx| {
        assert!(
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .any(|t| t.id == "cancel" && t.status == SftpTransferStatus::Cancelled)
        )
    });
}

#[::core::prelude::v1::test]
fn folder_pause_all_confirms_each_upload_independently() {
    use crate::runtime::sftp_runtime::pause_tests::{payload, Target};
    use SftpTransferStatus::{Completed, Paused, Pausing};
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let (ctrl, rt) = ui.update(|_, cx| (shell.read(cx).sftp_controller.clone(), TokioRuntime::handle(cx)));
    let a = Target::default();
    let b = Target::default();
    let first = rt.block_on(a.start(ctrl.clone(), profile.path(), "alpha"));
    let second = rt.block_on(b.start(ctrl.clone(), profile.path(), "beta"));
    let wait = |ui: &mut VisualTestContext, expected: [SftpTransferStatus; 2]| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let states = ui.read(|cx| {
                let rows = &shell.read(cx).sftp_state.transfers;
                ["/out-alpha", "/out-beta"].map(|path| {
                    rows.iter().find(|row| row.target_path == path).map(|row| row.status)
                })
            });
            if states == expected.map(Some) { break; }
            assert!(Instant::now() < deadline, "{states:?} expected {expected:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait(&mut ui, [SftpTransferStatus::Active; 2]);
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-batch-Pause");
    wait(&mut ui, [Pausing, Pausing]);
    a.release.notify_one();
    wait(&mut ui, [Paused, Pausing]);
    assert_eq!(*b.acknowledged.lock(), 0);
    b.release.notify_one();
    wait(&mut ui, [Paused, Paused]);
    let frozen = b.bytes.lock().clone();
    let rows = ctrl.restored_items().unwrap();
    let alpha = rows.iter().find(|row| row.target_path == "/out-alpha").unwrap();
    let beta = rows.iter().find(|row| row.target_path == "/out-beta/data").unwrap();
    assert_eq!(beta.details.checkpoint_bytes, Some(frozen.len() as u64));
    assert_eq!(frozen, payload("beta")[..frozen.len()]);
    click(&mut ui, Box::leak(format!("tc-Resume-{}", alpha.id).into_boxed_str()));
    wait(&mut ui, [Completed, Paused]);
    assert_eq!(*a.bytes.lock(), payload("alpha"));
    assert_eq!(*b.bytes.lock(), frozen);
    assert_eq!(*b.acknowledged.lock(), frozen.len());
    let saved = ctrl.restored_items().unwrap();
    assert_eq!(saved.iter().find(|row| row.id == beta.id).unwrap().details.checkpoint_bytes, beta.details.checkpoint_bytes);
    click(&mut ui, "tc-batch-Resume");
    wait(&mut ui, [Completed, Completed]);
    rt.block_on(first).unwrap().unwrap();
    rt.block_on(second).unwrap().unwrap();
    assert_eq!(*b.bytes.lock(), payload("beta"));
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn global_batch_controls_pause_resume_and_cancel_two_live_file_streams() {
    use std::io::Write;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let (controller, runtime) = ui.update(|_, cx| {
        (
            shell.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let mut writers = Vec::new();
    let mut jobs = Vec::new();
    let mut destinations = Vec::new();
    for id in ["one", "two"] {
        let source = profile.path().join(format!("{id}.pipe"));
        let target = profile.path().join(format!("{id}.out"));
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&source)
                .status()
                .unwrap()
                .success()
        );
        let ctrl = controller.clone();
        let reader = source.clone();
        let dest = target.clone();
        jobs.push(runtime.spawn(async move {
            ctrl.transfer_file(
                id.into(),
                LOCAL_FS_KEY,
                LOCAL_FS_KEY,
                reader.to_str().unwrap(),
                dest.to_str().unwrap(),
                "A",
                "B",
                None,
            )
            .await
        }));
        // Opening the write end pairs with a real OS reader in the transfer process.
        writers.push(
            std::fs::OpenOptions::new()
                .write(true)
                .open(source)
                .unwrap(),
        );
        destinations.push(target);
    }
    let wait = |ui: &mut VisualTestContext, test: &dyn Fn(&App) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !ui.read(test) {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(
                Instant::now() < deadline,
                "timed out waiting for file transfer"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&mut ui, &|cx| {
        shell.read(cx).sftp_state.transfers.len() == 2
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-batch-Pause");
    ui.read(|cx| {
        assert!(
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .all(|t| t.status == SftpTransferStatus::Paused)
        )
    });
    for writer in &mut writers {
        writer.write_all(b"first block").unwrap();
    }
    wait(&mut ui, &|_| destinations.iter().all(|p| p.exists()));
    assert!(
        destinations
            .iter()
            .all(|p| std::fs::metadata(p).unwrap().len() == 0)
    );
    click(&mut ui, "tc-batch-Resume");
    wait(&mut ui, &|cx| {
        shell
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .all(|t| t.transferred_bytes == 11)
    });
    click(&mut ui, "tc-batch-Cancel");
    drop(writers);
    for job in jobs {
        assert!(runtime.block_on(job).unwrap().is_err());
    }
    wait(&mut ui, &|cx| {
        shell
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .all(|t| t.status == SftpTransferStatus::Cancelled)
    });
    app.quit();
    let (_app, shell, ui) = window(profile.path());
    ui.read(|cx| {
        let tasks = &shell.read(cx).sftp_state.transfers;
        assert_eq!(tasks.len(), 2);
        assert!(
            tasks
                .iter()
                .all(|t| t.status == SftpTransferStatus::Cancelled)
        );
    });
}

#[::core::prelude::v1::test]
fn large_transfer_center_scrolls_to_the_last_file_without_building_every_row() {
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let items=(0..140).map(|n|{
        let id=format!("large-{n}");
        json!({"id":id,"fileName":id,"sourcePath":format!("/from/{id}"),"targetPath":format!("/to/{id}"),
            "status":"completed","totalBytes":40,"transferredBytes":40,"startTime":stamp+n,"endTime":stamp+n})
    }).collect::<Vec<_>>();
    std::fs::write(
        profile.path().join("sftp-transfer-center.json"),
        json!({"version":1,"tasks":items}).to_string(),
    )
    .unwrap();
    let (app, _, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    click(&mut ui, "top-tabs-transfers");
    assert!(ui.debug_bounds("tc-row-large-139").is_some());
    assert!(ui.debug_bounds("tc-row-large-0").is_none());
    let list = ui.debug_bounds("global-sftp-transfer-list").unwrap();
    for _ in 0..30 {
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-980.))),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds("tc-row-large-0").is_some() {
            break;
        }
    }
    assert!(ui.debug_bounds("tc-row-large-0").is_some());
    assert!(ui.debug_bounds("tc-row-large-139").is_none());
    click(&mut ui, "tc-bucket-Attention");
    assert!(ui.debug_bounds("tc-row-large-0").is_none());
    click(&mut ui, "tc-bucket-All");
    assert!(ui.debug_bounds("tc-row-large-139").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn restored_folder_keeps_children_cleanup_paths_and_hidden_background_work() {
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let task = |id: &str| {
        json!({"id":id,"fileName":id,"sourcePath":format!("/from/{id}"),
        "targetPath":format!("/目标/{id}"),"status":"completed","startTime":stamp,
        "endTime":stamp,"totalBytes":10,"transferredBytes":10,"direction":"upload"})
    };
    let mut folder = task("folder");
    folder["isDirectory"] = json!(true);
    let mut single = task("single");
    single["warning"] = json!("Inspect /remote/single-backup");
    let mut background = task("background");
    background["background"] = json!(true);
    let mut cancelled = task("cancelled-child");
    cancelled["parentTaskId"] = json!("folder");
    cancelled["status"] = json!("cancelled");
    let mut records = vec![folder, single, background, cancelled];
    for index in 0..60 {
        let mut child = task(&format!("child-{index}"));
        child["parentTaskId"] = json!("folder");
        child["startTime"] = json!(stamp + index);
        if index == 0 {
            child["warning"] = json!("Inspect /远程/子文件备份");
        }
        records.push(child);
    }
    let file = profile.path().join("sftp-transfer-center.json");
    std::fs::write(&file, json!({"version":1,"tasks":records}).to_string()).unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    click(&mut ui, "top-tabs-transfers");
    assert_eq!(
        ui.debug_bounds("tc-progress-single").unwrap().size.height,
        px(6.)
    );
    assert!(ui.debug_bounds("tc-warning-single").is_some());
    assert!(ui.debug_bounds("tc-folder-warnings-folder").is_some());
    assert!(ui.debug_bounds("tc-row-child-0").is_none());
    assert!(ui.debug_bounds("tc-child-child-0").is_none());
    assert!(ui.debug_bounds("tc-row-background").is_none());
    click(&mut ui, "tc-copy-single");
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .as_deref(),
        Some("/目标/single")
    );
    assert!(ui.debug_bounds("tc-clear").is_none());
    let footer = ui.debug_bounds("tc-footer").unwrap();
    assert_eq!(footer.size.height, px(40.));
    assert!(ui.debug_bounds("tc-background").unwrap().size.width < footer.size.width);
    click(&mut ui, "tc-background");
    assert!(ui.debug_bounds("tc-row-background").is_some());
    click(&mut ui, "tc-background");
    click(&mut ui, "tc-expand-folder");
    click(&mut ui, "tc-bucket-All");
    assert!(ui.debug_bounds("tc-folder-list-folder").is_some());
    click(&mut ui, "tc-bucket-Completed");
    let footer = ui.debug_bounds("tc-footer").unwrap();
    let background = ui.debug_bounds("tc-background").unwrap();
    let clear = ui.debug_bounds("tc-clear").unwrap();
    assert_eq!(footer.size.height, px(40.));
    assert_eq!(background.size.height, px(24.));
    assert_eq!(background.origin.y, clear.origin.y);
    assert!(background.right() < clear.left());
    assert_eq!(footer.right() - clear.right(), px(12.));
    assert!(ui.debug_bounds("tc-folder-list-folder").is_none());
    click(&mut ui, "tc-expand-folder");
    click(&mut ui, "tc-background");
    assert!(ui.debug_bounds("tc-folder-list-folder").is_none());
    // Hide the extra row before exercising the nested child scroller so
    // wheel events at its lower boundary do not scroll the parent as well.
    click(&mut ui, "tc-background");
    assert!(ui.debug_bounds("tc-row-background").is_none());
    click(&mut ui, "tc-expand-folder");
    assert!(ui.debug_bounds("tc-warning-child-0").is_some());
    assert_eq!(
        ui.debug_bounds("tc-child-child-0").unwrap().size.height,
        px(24.)
    );
    assert!(ui.debug_bounds("tc-child-cancelled-child").is_none());
    assert!(ui.debug_bounds("tc-child-child-59").is_none());
    let list = ui.debug_bounds("tc-folder-list-folder").unwrap();
    assert_eq!(list.size.height, px(192.));
    for _ in 0..24 {
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-400.))),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds("tc-child-child-59").is_some() {
            break;
        }
    }
    assert!(ui.debug_bounds("tc-child-child-59").is_some());
    assert!(ui.debug_bounds("tc-child-child-0").is_none());
    click(&mut ui, "tc-expand-folder");
    assert!(ui.debug_bounds("tc-folder-list-folder").is_none());
    click(&mut ui, "tc-bucket-Attention");
    assert!(ui.debug_bounds("tc-footer").is_none());
    assert!(ui.debug_bounds("tc-row-folder").is_none());
    ui.read(|cx| {
        let tasks = &shell.read(cx).sftp_state.transfers;
        let t = tasks.iter().find(|t| t.id == "child-0").unwrap();
        assert_eq!(
            t.details.warning.as_deref(),
            Some("Inspect /远程/子文件备份")
        );
        assert_eq!(t.status, SftpTransferStatus::Completed);
        assert_eq!(global_center::badge(tasks).count, 0);
        assert!(!global_center::badge(tasks).attention);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn copying_a_real_directory_keeps_files_under_their_folder_after_reopening() {
    let profile = tempfile::tempdir().unwrap();
    let src = profile.path().join("资料");
    let dest = profile.path().join("收件");
    std::fs::create_dir_all(src.join("nested")).unwrap();
    std::fs::create_dir_all(&dest).unwrap();
    for (name, bytes) in [
        ("a", "first"),
        ("nested/子文件", "second"),
        ("nested/b", "third"),
    ] {
        std::fs::write(src.join(name), bytes).unwrap();
    }
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.transfer_sftp_paths(
                LOCAL_FS_KEY.into(),
                LOCAL_FS_KEY.into(),
                dest.to_string_lossy().into_owned(),
                vec![src.to_string_lossy().into_owned()],
                super::sftp_actions::FileTransferOrigin::Selection,
                cx,
            )
        })
    });
    let until = Instant::now() + Duration::from_secs(10);
    let parent = loop {
        ui.run_until_parked();
        if let Some(t) = ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .find(|t| t.details.is_directory && t.status == SftpTransferStatus::Completed)
                .cloned()
        }) {
            break t;
        }
        assert!(Instant::now() < until, "folder copy did not settle");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((parent.transferred_bytes, parent.total_bytes), (3, 3));
    for (name, bytes) in [
        ("a", "first"),
        ("nested/子文件", "second"),
        ("nested/b", "third"),
    ] {
        assert_eq!(
            std::fs::read_to_string(dest.join("资料").join(name)).unwrap(),
            bytes
        );
    }
    app.quit();
    let (app, shell, mut ui) = window(profile.path());
    click(&mut ui, "top-tabs-transfers");
    let children = ui.read(|cx| {
        shell
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .filter(|c| c.details.parent_id.as_ref() == Some(&parent.id))
            .cloned()
            .collect::<Vec<_>>()
    });
    assert_eq!(children.len(), 3);
    let selector = |prefix: &str, id: &str| -> &'static str {
        Box::leak(format!("tc-{prefix}-{id}").into_boxed_str())
    };
    click(&mut ui, selector("expand", &parent.id));
    for child in children {
        assert_eq!(child.status, SftpTransferStatus::Completed);
        assert!(ui.debug_bounds(selector("child", &child.id)).is_some());
        assert!(ui.debug_bounds(selector("row", &child.id)).is_none());
    }
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn folder_controls_pause_resume_and_cancel_the_current_file_stream() {
    use std::io::Write;
    let profile = tempfile::tempdir().unwrap();
    let directory = profile.path().join("streaming folder");
    let destination = profile.path().join("received");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::create_dir_all(&destination).unwrap();
    let pipe = directory.join("live");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.transfer_sftp_paths(
                LOCAL_FS_KEY.into(),
                LOCAL_FS_KEY.into(),
                destination.to_string_lossy().into_owned(),
                vec![directory.to_string_lossy().into_owned()],
                super::sftp_actions::FileTransferOrigin::Selection,
                cx,
            )
        })
    });
    let (send, receive) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let file = std::fs::OpenOptions::new().write(true).open(pipe).unwrap();
        let _ = send.send(file);
    });
    let until = Instant::now() + Duration::from_secs(8);
    let mut stream = loop {
        ui.run_until_parked();
        if let Ok(file) = receive.try_recv() {
            break file;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(3));
    };
    writer.join().unwrap();
    let wait = |ui: &mut VisualTestContext, cond: &dyn Fn(&App) -> bool| {
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.read(cond) {
                break;
            }
            assert!(Instant::now() < end, "folder stream did not settle");
            std::thread::sleep(Duration::from_millis(4));
        }
    };
    wait(&mut ui, &|cx| {
        shell.read(cx).sftp_state.transfers.len() == 2
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-batch-Pause");
    wait(&mut ui, &|cx| {
        shell
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .any(|t| t.details.is_directory && t.status == SftpTransferStatus::Paused)
    });
    stream.write_all(b"copied only after resume").unwrap();
    let received = destination.join("streaming folder/live");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        std::fs::metadata(&received).map(|m| m.len()).unwrap_or(0),
        0
    );
    click(&mut ui, "tc-batch-Resume");
    wait(&mut ui, &|_| {
        std::fs::read(&received).is_ok_and(|bytes| bytes == b"copied only after resume")
    });
    click(&mut ui, "tc-batch-Cancel");
    drop(stream);
    wait(&mut ui, &|cx| {
        shell
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .all(|t| t.status == SftpTransferStatus::Cancelled)
    });
    app.quit();
    let (app, shell, ui) = window(profile.path());
    ui.read(|cx| {
        assert!(
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .all(|t| t.status == SftpTransferStatus::Cancelled)
        )
    });
    assert_eq!(
        std::fs::read(received).unwrap(),
        b"copied only after resume"
    );
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn folder_parallelism_uses_the_saved_limit_across_nested_directories() {
    let profile = tempfile::tempdir().unwrap();
    let source = profile.path().join("batch");
    let dest = profile.path().join("out");
    std::fs::create_dir(&dest).unwrap();
    for name in ["first", "second", "third"] {
        let subdir = source.join(name);
        std::fs::create_dir_all(&subdir).unwrap();
        std::fs::write(subdir.join("data"),name.as_bytes()).unwrap();
    }
    let (opened,ready) = std::sync::mpsc::channel();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.read(|cx| *shell.read(cx).sftp_controller.before_test_folder_copy.write()=Some(opened));
    // The settings window may save after the main window has already opened.
    SettingsRuntime::open_in_dir(profile.path().into())
        .unwrap()
        .update_settings(|settings| {
            settings.extras.insert(
                "sftpExtras".into(),
                serde_json::json!({"transferConcurrency":2}),
            );
        })
        .unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.transfer_sftp_paths(
                LOCAL_FS_KEY.into(),
                LOCAL_FS_KEY.into(),
                dest.to_string_lossy().into_owned(),
                vec![source.to_string_lossy().into_owned()],
                super::sftp_actions::FileTransferOrigin::Selection,
                cx,
            )
        })
    });
    let next_file = |ui: &mut VisualTestContext| {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            ui.run_until_parked();
            if let Ok(result) = ready.try_recv() {
                break result;
            }
            assert!(Instant::now() < until, "expected another file to start");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (first,a) = next_file(&mut ui);
    let (second,b) = next_file(&mut ui);
    assert_ne!(first,second);
    assert!(matches!(
        ready.recv_timeout(Duration::from_millis(150)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    a.send(()).unwrap();
    let (third,c) = next_file(&mut ui);
    assert!(third!=first && third!=second);
    b.send(()).unwrap();
    c.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        ui.run_until_parked();
        if ui.read(|cx| {
            shell.read(cx).sftp_state.transfers.iter().any(|t| {
                t.details.is_directory
                    && t.status == SftpTransferStatus::Completed
                    && t.transferred_bytes == 3
            })
        }) {
            break;
        }
        assert!(Instant::now() < until, "folder never completed");
        std::thread::sleep(Duration::from_millis(5));
    }
    for name in ["first", "second", "third"] {
        assert_eq!(
            std::fs::read(dest.join("batch").join(name).join("data")).unwrap(),
            name.as_bytes()
        );
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn folder_parallelism_is_active_at_boot_and_after_settings_refresh() {
    let profile = tempfile::tempdir().unwrap();
    let save_limit = |limit: usize| {
        SettingsRuntime::open_in_dir(profile.path().into())
            .unwrap()
            .update_settings(|settings| {
                settings.extras.insert(
                    "sftpExtras".into(),
                    serde_json::json!({"transferConcurrency": limit}),
                );
            })
            .unwrap();
    };
    save_limit(2);
    let (app, shell, mut ui) = window(profile.path());
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_controller.transfer_concurrency(), 2));
    for (limit, expected) in [(16, 16), (17, 6), (1, 1)] {
        save_limit(limit);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.last_settings_mtime = None;
                s.sync_settings_from_disk(cx);
                assert_eq!(s.sftp_controller.transfer_concurrency(), expected);
            })
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn folder_parallelism_has_the_same_bounds_as_the_original_settings() {
    use netcatty_domain::models::AppSettings;
    let mut settings = AppSettings::default();
    assert_eq!(settings.folder_transfer_concurrency(), 6);
    for (value, expected) in [
        (serde_json::json!(0), 6),
        (serde_json::json!(1), 1),
        (serde_json::json!(3.0), 3),
        (serde_json::json!(16), 16),
        (serde_json::json!(17), 6),
        (serde_json::json!(2.7), 6),
        (serde_json::json!("3"), 6),
        (serde_json::Value::Null, 6),
    ] {
        settings.extras.insert(
            "sftpExtras".into(),
            serde_json::json!({"transferConcurrency": value}),
        );
        assert_eq!(settings.folder_transfer_concurrency(), expected);
    }
}

#[::core::prelude::v1::test]
fn clearing_completed_work_keeps_children_needed_by_unfinished_folders() {
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let task = |id: &str, status: &str, parent: Option<&str>, dir: bool| {
        json!({
            "id":id,"fileName":id,"sourcePath":format!("/a/{id}"),"targetPath":format!("/b/{id}"),
            "sourceConnectionId":"local","targetConnectionId":"local","direction":"upload",
            "status":status,"isDirectory":dir,"parentTaskId":parent,"startTime":stamp,"updatedAt":stamp
        })
    };
    let records = vec![
        task("keep", "paused", None, true),
        task("keep-checkpoint", "completed", Some("keep"), false),
        task("failed", "failed", None, true),
        task("dependent", "completed", Some("failed"), false),
        task("done", "completed", None, false),
    ];
    std::fs::write(
        profile.path().join("sftp-transfer-center.json"),
        json!({"version":1,"tasks":records}).to_string(),
    )
    .unwrap();
    let (app, shell, mut ui) = window(profile.path());
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-dismiss-failed");
    ui.read(|cx| {
        let rows = &shell.read(cx).sftp_state.transfers;
        assert!(!rows.iter().any(|t| t.id == "failed" || t.id == "dependent"));
        assert!(rows.iter().any(|t| t.id == "done"));
    });
    click(&mut ui, "tc-bucket-Completed");
    click(&mut ui, "tc-clear");
    app.quit();
    let (app, shell, ui) = window(profile.path());
    ui.read(|cx| {
        let mut ids = shell
            .read(cx)
            .sftp_state
            .transfers
            .iter()
            .map(|t| {
                assert_eq!(
                    t.direction,
                    crate::chrome::sftp::state::SftpTransferDirection::LocalCopy
                );
                t.id.as_str()
            })
            .collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids, ["keep", "keep-checkpoint"]);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn transfer_titles_and_folder_buttons_open_the_exact_local_destination() {
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let dest = profile.path().join("目录 #1");
    let folder = dest.join("子 目录");
    std::fs::create_dir_all(&folder).unwrap();
    let file = dest.join("file with spaces");
    std::fs::write(&file, b"downloaded").unwrap();
    let missing = profile.path().join("removed");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let record = |id: &str, path: &std::path::Path, dir: bool, direction: &str| {
        json!({
            "id":id,"fileName":id,"sourcePath":"/remote/file","targetPath":path.to_str().unwrap(),
            "sourceConnectionId":"source","targetConnectionId":"target","direction":direction,
            "isDirectory":dir,"status":"completed","startTime":now,"endTime":now
        })
    };
    let data = json!({"version":1,"tasks":[record("file",&file,false,"download"),
       record("folder",&folder,true,"local-copy"),record("missing",&missing,true,"local-copy")]});
    std::fs::write(
        profile.path().join("sftp-transfer-center.json"),
        data.to_string(),
    )
    .unwrap();
    let (app, _, mut ui) = window(profile.path());
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-title-file");
    assert_eq!(
        app.opened_url(),
        Some(url::Url::from_directory_path(&dest).unwrap().to_string())
    );
    click(&mut ui, "tc-open-folder");
    assert_eq!(
        app.opened_url(),
        Some(url::Url::from_directory_path(&folder).unwrap().to_string())
    );
    click(&mut ui, "tc-open-missing");
    assert!(!missing.exists());
    app.quit();
}

#[::core::prelude::v1::test]
fn interrupted_folder_resumes_verified_files_without_rewriting_finished_children() {
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let source = profile.path().join("source");
    let dest = profile.path().join("destination");
    std::fs::create_dir_all(source.join("nested")).unwrap();
    std::fs::create_dir_all(dest.join("nested")).unwrap();
    let payload = b"prefix and the remaining bytes";
    let partial = source.join("nested/unfinished");
    std::fs::write(&partial, payload).unwrap();
    std::fs::write(dest.join("nested/unfinished"), b"prefix").unwrap();
    std::fs::write(source.join("finished"), b"newer source").unwrap();
    std::fs::write(dest.join("finished"), b"already copied").unwrap();
    std::fs::write(source.join("new"), b"new child").unwrap();
    let modified = std::fs::metadata(&partial)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let record = |id: &str, sub: &str, status: &str| {
        json!({"id":id,"fileName":id,
        "sourcePath":if sub.is_empty(){source.clone()}else{source.join(sub)},
        "targetPath":if sub.is_empty(){dest.clone()}else{dest.join(sub)},
        "direction":"local-copy","sourceConnectionId":"local","targetConnectionId":"local","targetConnectionKey":"local",
        "status":status,"startTime":now,"updatedAt":now})
    };
    let mut folder = record("resume-folder", "", "transferring");
    folder["isDirectory"] = json!(true);
    folder["progressMode"] = json!("files");
    let mut finished = record("saved-finished", "finished", "completed");
    finished["transferredBytes"] = json!(14);
    finished["totalBytes"] = json!(14);
    finished["parentTaskId"] = json!("resume-folder");
    let mut checkpoint = record("saved-partial", "nested/unfinished", "transferring");
    checkpoint["checkpointBytes"] = json!(6);
    checkpoint["transferredBytes"] = json!(6);
    checkpoint["totalBytes"] = json!(payload.len());
    checkpoint["sourceLastModified"] = json!(modified);
    checkpoint["parentTaskId"] = json!("resume-folder");
    std::fs::write(
        profile.path().join("sftp-transfer-center.json"),
        json!({"version":1,"tasks":[folder,finished,checkpoint]}).to_string(),
    )
    .unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-Resume-resume-folder");
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        ui.run_until_parked();
        if let Some(parent) = ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .transfers
                .iter()
                .find(|t| t.id == "resume-folder")
                .cloned()
        }) {
            assert_ne!(
                parent.status,
                SftpTransferStatus::Failed,
                "{:?}",
                parent.error
            );
            if parent.status == SftpTransferStatus::Completed {
                assert_eq!((parent.transferred_bytes, parent.total_bytes), (3, 3));
                break;
            }
        }
        assert!(Instant::now() < until, "folder did not finish");
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(
        std::fs::read(dest.join("finished")).unwrap(),
        b"already copied"
    );
    assert_eq!(std::fs::read(dest.join("new")).unwrap(), b"new child");
    assert_eq!(
        std::fs::read(dest.join("nested/unfinished")).unwrap(),
        payload
    );
    app.quit();
    let (app, shell, ui) = window(profile.path());
    ui.read(|cx| {
        let rows = &shell.read(cx).sftp_state.transfers;
        assert_eq!(rows.len(), 4);
        assert!(
            rows.iter()
                .all(|t| t.status == SftpTransferStatus::Completed)
        );
        assert!(
            rows.iter().any(|t| t.id == "saved-partial"
                && t.details.parent_id.as_deref() == Some("resume-folder"))
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn folder_merge_applies_skip_unchanged_to_real_files_with_second_precision() {
    use std::fs::{File, FileTimes};
    use std::time::{Duration, UNIX_EPOCH};
    let profile = tempfile::tempdir().unwrap();
    let source = profile.path().join("source/batch");
    let target = profile.path().join("dest");
    let folder = target.join("batch");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let local = source.join("same-size");
    let existing = folder.join("same-size");
    std::fs::write(&local, b"from").unwrap();
    std::fs::write(&existing, b"keep").unwrap();
    let stamp = |fraction| {
        FileTimes::new().set_modified(
            UNIX_EPOCH + Duration::from_secs(1_300_000_000) + Duration::from_millis(fraction),
        )
    };
    for (path, ms) in [(&local, 100), (&existing, 900)] {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(stamp(ms))
            .unwrap();
    }
    std::fs::write(source.join("changed"), b"new").unwrap();
    std::fs::write(folder.join("changed"), b"older content").unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let copy = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.select_tab(SFTP_TAB_ID.into(), w, cx);
                s.transfer_sftp_paths(
                    LOCAL_FS_KEY.into(),
                    LOCAL_FS_KEY.into(),
                    target.to_string_lossy().into_owned(),
                    vec![source.to_string_lossy().into_owned()],
                    super::sftp_actions::FileTransferOrigin::Selection,
                    cx,
                );
            })
        });
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.read(|cx| {
                shell
                    .read(cx)
                    .sftp_state
                    .visible_modal()
                    .as_ref()
                    .is_some_and(|m| matches!(m, SftpModalState::Conflict { .. }))
            }) {
                break;
            }
            assert!(Instant::now() < end, "waiting for folder conflict");
            std::thread::sleep(Duration::from_millis(5));
        }
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::ResolveConflict(
                        crate::chrome::sftp::state::SftpConflictResolution::Merge,
                    ),
                    cx,
                )
            })
        });
    };
    for (expected_count, expected) in [(1, b"keep".as_slice()), (2, b"from".as_slice())] {
        if expected_count == 2 {
            SettingsRuntime::open_in_dir(profile.path().into())
                .unwrap()
                .update_settings(|s| s.sftp_skip_unchanged = false)
                .unwrap();
        }
        copy(&mut ui);
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            ui.run_until_parked();
            if ui.read(|cx| {
                shell
                    .read(cx)
                    .sftp_state
                    .transfers
                    .iter()
                    .filter(|t| t.details.is_directory && t.status == SftpTransferStatus::Completed)
                    .count()
            }) == expected_count
            {
                break;
            }
            assert!(Instant::now() < until, "merge did not complete");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read(&existing).unwrap(), expected);
        assert_eq!(std::fs::read(folder.join("changed")).unwrap(), b"new");
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn transfer_center_styles_cover_badge_underline_child_rows_and_wrapping_warnings() {
    use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferItem, TransferDetails};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let warning = format!("Inspect {}", "/remote/backup-segment".repeat(8));
    let item = |id: &str, status, parent: Option<&str>, directory, notice: Option<String>| SftpTransferItem {
        id: id.into(),
        file_name: id.into(),
        source_path: format!("/from/{id}"),
        target_path: format!("/to/{id}"),
        source_label: "Local".into(),
        target_label: "Remote".into(),
        direction: SftpTransferDirection::Upload,
        status,
        total_bytes: 100,
        transferred_bytes: 40,
        speed_bytes_per_sec: 0,
        error: (id == "failed").then(|| "Permission denied at destination ".repeat(5)),
        details: TransferDetails {
            background: id == "failed",
            parent_id: parent.map(str::to_string),
            is_directory: directory,
            warning: notice,
            ..Default::default()
        },
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, _| {
            s.sftp_state.transfers = vec![
                item("queued", SftpTransferStatus::Queued, None, false, None),
                item("failed", SftpTransferStatus::Failed, None, false, None),
                item(
                    "noted",
                    SftpTransferStatus::Completed,
                    None,
                    false,
                    Some(warning.clone()),
                ),
                item("folder", SftpTransferStatus::Completed, None, true, None),
                item(
                    "child-live",
                    SftpTransferStatus::Active,
                    Some("folder"),
                    false,
                    None,
                ),
            ];
        });
        w.render_frame(cx);
    });
    let badge = ui.debug_bounds("top-tabs-transfer-badge").unwrap();
    let attention = ui.debug_bounds("top-tabs-transfer-attention").unwrap();
    assert_eq!(badge.size.height, px(12.));
    assert_eq!(attention.size, size(px(8.), px(8.)));
    click(&mut ui, "top-tabs-transfers");
    let card = ui.debug_bounds("global-sftp-transfer-center").unwrap();
    assert_eq!(card.size.width, px(460.));
    assert_eq!(ui.debug_bounds("tc-bucket-underline-All").unwrap().size.height, px(2.));
    assert!(ui.debug_bounds("tc-Prioritize-queued").is_some());
    assert!(ui.debug_bounds("tc-Prioritize-failed").is_none());
    assert!(ui.debug_bounds("tc-detail-failed").is_some());
    assert!(ui.debug_bounds("tc-background-badge").is_some());
    assert!(ui.debug_bounds("tc-name-failed").is_some());
    assert!(ui.debug_bounds("tc-path-failed").is_some());
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    ui.simulate_mouse_move(point(px(2.), px(2.)), None, Default::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let status = ui.debug_bounds("tc-status-failed").unwrap();
    ui.simulate_mouse_move(status.center(), None, Default::default());
    for _ in 0..12 {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_millis(80));
        ui.run_until_parked();
        if ui.debug_bounds("tc-row-text-tooltip").is_some() { break; }
    }
    ui.update(|w, cx| w.render_frame(cx));
    let tip = ui.debug_bounds("tc-row-text-tooltip").unwrap_or_else(|| {
        let state = ui.update(|w, _| (w.mouse_position(), w.is_window_active()));
        panic!("Missing failed transfer tooltip at {status:?} in {card:?}, pointer {state:?}");
    });
    assert!(tip.size.height > status.size.height, "long failure reason wraps: {tip:?}");
    ui.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
    ui.run_until_parked();
    let note = ui.debug_bounds("tc-warning-noted").unwrap();
    assert!(note.size.height > px(18.), "parent warning wraps {note:?}");
    click(&mut ui, "tc-expand-folder");
    assert_eq!(ui.debug_bounds("tc-child-child-live").unwrap().size.height, px(24.));
    assert!(ui.debug_bounds("tc-child-spinner-child-live").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, _| {
            let mut resuming = item("resuming", SftpTransferStatus::Queued, None, false, None);
            resuming.details.reconnect_required = true;
            let mut refused = item("refused", SftpTransferStatus::Pausing, None, false, None);
            refused.details.pause_failure = Some("Pause failed".into());
            s.sftp_state.transfers = vec![
                resuming,
                item("draining", SftpTransferStatus::Pausing, None, false, None),
                refused,
            ];
        });
        w.render_frame(cx);
    });
    for (pending, resume, pause, cancel) in [
        ("tc-pending-draining", "tc-Resume-draining", "tc-Pause-draining", "tc-Cancel-draining"),
        ("tc-pending-resuming", "tc-Resume-resuming", "tc-Pause-resuming", "tc-Cancel-resuming"),
    ] {
        assert_eq!(ui.debug_bounds(pending).unwrap().size, size(px(32.), px(32.)));
        assert!(ui.debug_bounds(resume).is_none());
        assert!(ui.debug_bounds(pause).is_none());
        assert!(ui.debug_bounds(cancel).is_some());
    }
    assert!(ui.debug_bounds("tc-pending-refused").is_none());
    assert!(ui.debug_bounds("tc-Pause-refused").is_some());
    assert!(ui.debug_bounds("tc-Resume-refused").is_some());
    click(&mut ui, "tc-bucket-Paused");
    assert!(ui.debug_bounds("tc-empty").is_some());
    ui.simulate_resize(size(px(320.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.debug_bounds("global-sftp-transfer-center").unwrap().size.width,
        px(296.)
    );
    ui.simulate_resize(size(px(1200.), px(900.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, _| {
            s.sftp_state.transfers = vec![
                item("residual", SftpTransferStatus::Cancelled, None, true,
                    Some(crate::chrome::sftp::ARCHIVE_CLEANUP_WARNING.into())),
                item("clean", SftpTransferStatus::Cancelled, None, true, None),
            ];
        });
        w.render_frame(cx);
    });
    click(&mut ui, "tc-bucket-All");
    assert!(ui.debug_bounds("tc-warning-residual").is_some());
    assert!(ui.debug_bounds("tc-warning-clean").is_none());
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "root-tab-sftp");
    if ui.read(|cx| shell.read(cx).sftp_state.transfer_queue_collapsed) {
        click(&mut ui, "sftp-transfer-collapse-btn");
    }
    assert!(ui.debug_bounds("global-sftp-transfer-center").is_none());
    assert!(ui.debug_bounds("tc-warning-residual").is_some());
    assert!(ui.debug_bounds("tc-warning-clean").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn collapsed_folder_progress_freezes_on_pause_and_expands_to_live_children() {
    use SftpTransferStatus::{Active, Paused, Pausing, Queued};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let mut parent = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    parent.id = "folder".into();
    parent.status = Active;
    parent.details = Default::default();
    parent.details.is_directory = true;
    parent.error = None;
    let child = |id: &str, status, total| {
        let mut task = parent.clone();
        task.id = id.into();
        task.file_name = format!("{id}.txt");
        task.details.parent_id = Some("folder".into());
        task.details.is_directory = false;
        task.status = status;
        task.total_bytes = total;
        task.transferred_bytes = total / 4;
        task
    };
    let mut tasks = vec![
        parent.clone(),
        child("known", Active, 100),
        child("stream", Active, 0),
        child("waiting", Queued, 200),
    ];
    let update = |ui: &mut VisualTestContext, tasks: &Vec<_>| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.transfers.clone_from(tasks);
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
    };
    let check = |ui: &mut VisualTestContext, fraction: f32| {
        let track = ui.debug_bounds("tc-compact-known-track").unwrap();
        let fill = ui.debug_bounds("tc-compact-known-fill").unwrap();
        assert_eq!(track.size.height, px(4.));
        assert!(track.size.width > px(100.));
        assert!((fill.size.width - track.size.width * fraction).abs() <= px(1.));
        assert!(ui.debug_bounds("tc-child-spinner-known").is_none());
        assert!(ui.debug_bounds("tc-compact-stream").is_some());
        assert!(ui.debug_bounds("tc-compact-stream-track").is_none());
        assert!(ui.debug_bounds("tc-compact-waiting").is_none());
    };
    update(&mut ui, &tasks);
    click(&mut ui, "top-tabs-transfers");
    check(&mut ui, 0.25);
    tasks[0].status = Pausing;
    update(&mut ui, &tasks);
    tasks[1].transferred_bytes = 75;
    update(&mut ui, &tasks);
    check(&mut ui, 0.25);
    click(&mut ui, "tc-expand-folder");
    assert!(ui.debug_bounds("tc-compact-known").is_none());
    assert!(ui.debug_bounds("tc-child-spinner-known").is_some());
    assert!(ui.debug_bounds("tc-child-waiting").is_some());
    click(&mut ui, "tc-expand-folder");
    tasks[0].status = Paused;
    update(&mut ui, &tasks);
    assert!(ui.debug_bounds("tc-compact-known").is_none());
    tasks[0].status = Active;
    update(&mut ui, &tasks);
    check(&mut ui, 0.75);
}

#[::core::prelude::v1::test]
fn pane_queue_scrolls_through_virtual_children_into_the_next_parent() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(dir.path());
    app.background_executor.allow_parking();
    click(&mut ui, "root-tab-sftp");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut folder = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            folder.id = "first".into();
            folder.status = SftpTransferStatus::Active;
            folder.details = Default::default();
            folder.details.is_directory = true;
            let mut last = folder.clone();
            last.id = "last".into();
            last.details.is_directory = false;
            let state = &mut s.sftp_state;
            state.transfer_queue_collapsed = false;
            state.transfers = vec![folder, last.clone()];
            for n in 0..1000 {
                let mut file = last.clone();
                file.id = format!("file-{n}");
                file.details.parent_id = Some("first".into());
                file.details.start_time = n;
                state.transfers.push(file);
            }
            cx.notify();
        });
        w.render_frame(cx);
    });
    let scroll = |ui: &mut VisualTestContext, delta| {
        let list = ui.debug_bounds("sftp-transfer-list").unwrap();
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        ui.run_until_parked();
        for _ in 0..2 {
            ui.update(|w, cx| w.render_frame(cx));
        }
    };
    let list = ui.debug_bounds("sftp-transfer-list").unwrap();
    assert!(ui.debug_bounds("sftp-tx-child-name-file-999").is_some());
    assert!(ui.debug_bounds("sftp-tx-child-name-file-500").is_none());
    scroll(&mut ui, -14000.);
    assert!(ui.debug_bounds("sftp-tx-child-name-file-500").is_some());
    assert!(ui.debug_bounds("sftp-tx-child-name-file-999").is_none());
    scroll(&mut ui, -20000.);
    let last = ui.debug_bounds("sftp-tx-row-last").unwrap();
    let end = ui.debug_bounds("sftp-tx-child-name-file-0").unwrap();
    assert!(list.contains(&last.center()) && list.contains(&end.center()));
    scroll(&mut ui, 30000.);
    click(&mut ui, "sftp-tx-children-toggle-first");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sftp-tx-child-name-file-999").is_none());
    assert!(list.contains(&ui.debug_bounds("sftp-tx-row-last").unwrap().center()));
    click(&mut ui, "sftp-tx-children-toggle-first");
    assert!(ui.debug_bounds("sftp-tx-child-name-file-999").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.transfers.retain(|t| t.details.parent_id.is_some());
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sftp-transfer-queue").is_none());
    app.quit();
}
