use super::*;
use crate::chrome::overlays::{ToastHub, ToastKind};
use crate::shell::ui_test_support::{offline_window, wait};
use netcatty_transport::sftp::LocalFsSession;
use netcatty_ui::i18n::Messages;
use std::{cell::RefCell, fs, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Complete,
    Decline,
    CancelPicker,
    Reconnect,
    Fallback,
}

#[::core::prelude::v1::test]
fn conflict_repick_uses_the_selected_parent_and_never_repeats_a_completed_transfer() {
    exercise(Case::Complete);
}

#[::core::prelude::v1::test]
fn conflict_cancel_or_reconnect_never_starts_another_download() {
    for case in [Case::Decline, Case::CancelPicker, Case::Reconnect] {
        exercise(case);
    }
}

#[::core::prelude::v1::test]
fn unsupported_after_repick_runs_ordinary_directory_downloads_at_the_new_destination() {
    exercise(Case::Fallback);
}

fn exercise(case: Case) {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("existing");
    let second = root.path().join("retry");
    let source = root.path().join("source");
    let nested = source.join("nested");
    let names = ["folder", "other"];
    for name in names {
        fs::create_dir_all(nested.join(name)).unwrap();
        fs::write(nested.join(name).join("file"), name).unwrap();
    }
    fs::create_dir(&first).unwrap();
    fs::write(first.join("folder"), "keep").unwrap();
    fs::create_dir(&second).unwrap();
    let (app, shell, mut ui) = offline_window(&root.path().join("profile"));
    let key = "host:packed-retry";
    let observed = Rc::new(RefCell::new(Vec::new()));
    let calls = observed.clone();
    let paths = names.map(|name| nested.join(name).display().to_string());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.connect_initial_local_if_empty();
            s.sftp_controller
                .register_session(key, key, Arc::new(LocalFsSession::new(None)));
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.current_path = source.display().to_string();
            s.download_with_picker(
                SftpPaneSide::Left,
                key.into(),
                key.into(),
                &paths,
                FileTransferOrigin::Selection,
                move |request| {
                    assert_eq!(request.names, names);
                    assert_eq!(request.parent, nested.to_str().unwrap());
                    let mut attempts = calls.borrow_mut();
                    attempts.push(request.destination);
                    let result = if attempts.len() == 1 {
                        PackedDownloadOutcome::Conflict
                    } else if case == Case::Fallback {
                        PackedDownloadOutcome::Unsupported
                    } else {
                        PackedDownloadOutcome::Completed { bytes: 4 }
                    };
                    std::future::ready(Ok(result))
                },
                cx,
            );
        });
    });
    let messages = ui.read(Messages::current);
    wait(&mut ui, "initial folder", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| Some(vec![first.clone()]));
    wait(&mut ui, "destination conflict", |_| {
        app.has_pending_prompt()
    });
    assert_eq!(*observed.borrow(), [first.clone()]);
    let title = messages.text("sftp.context.download");
    app.simulate_prompt_answer(if case == Case::Decline {
        messages.text("common.cancel")
    } else {
        title
    });
    if case != Case::Decline {
        wait(&mut ui, "select another directory", |_| {
            app.did_prompt_for_paths()
        });
        if case == Case::Reconnect {
            ui.read(|cx| {
                let ctrl = &shell.read(cx).sftp_controller;
                ctrl.take_session(key).unwrap();
                ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
            });
        }
        app.simulate_path_prompt_response(|_| {
            (case != Case::CancelPicker).then(|| vec![second.clone()])
        });
    }
    let hub = ToastHub::global();
    let retry = matches!(case, Case::Complete | Case::Fallback);
    if retry {
        wait(&mut ui, "successful download", |_| {
            hub.snapshot()
                .iter()
                .any(|row| row.kind == ToastKind::Success && row.message.starts_with(title))
        });
        assert_eq!(*observed.borrow(), [first.clone(), second.clone()]);
    } else if case == Case::Reconnect {
        wait(&mut ui, "connection changed", |_| {
            hub.snapshot().iter().any(|row| {
                row.kind == ToastKind::Error && row.message.contains("connection changed")
            })
        });
    }
    ui.run_until_parked();
    if !retry {
        assert_eq!(*observed.borrow(), [first.clone()]);
        assert!(
            !hub.snapshot()
                .iter()
                .any(|row| row.kind == ToastKind::Success)
        );
    }
    assert!(!app.has_pending_prompt() && !app.did_prompt_for_paths());
    assert_eq!(fs::read(first.join("folder")).unwrap(), b"keep");
    assert!(!first.join("other").exists());
    if case == Case::Fallback {
        for name in names {
            assert_eq!(
                fs::read_to_string(second.join(name).join("file")).unwrap(),
                name
            );
        }
        assert_eq!(
            hub.snapshot()
                .iter()
                .filter(|row| row.message == messages.text("sftp.packedDownload.fallback"))
                .count(),
            1
        );
    } else {
        assert_eq!(fs::read_dir(&second).unwrap().count(), 0);
    }
    ui.read(|cx| {
        let settings = shell.read(cx).settings_runtime.as_ref().unwrap().settings();
        let remembered = if matches!(case, Case::Decline | Case::CancelPicker) {
            &first
        } else {
            &second
        };
        assert_eq!(
            settings.extras["lastDownloadDir"].as_str(),
            remembered.to_str()
        );
    });
}
