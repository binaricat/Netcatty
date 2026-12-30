use super::*;

#[::core::prelude::v1::test]
fn colliding_downloads_offer_independent_destinations_and_pin_the_original_source() {
    let temp = tempfile::tempdir().unwrap();
    let (test, shell, mut ui) = fixture(temp.path(), true);
    let make_source = |dir: &str, name: &str| {
        let parent = temp.path().join(dir);
        fs::create_dir_all(&parent).unwrap();
        let file = parent.join(name);
        fs::write(&file, dir).unwrap();
        file.to_string_lossy().into_owned()
    };
    let a = make_source("a", "same");
    let b = make_source("b", "same");
    let c = make_source("c", "README");
    let d = make_source("d", "readme");
    let dest = temp.path().join("downloads");
    fs::create_dir(&dest).unwrap();
    let key = "test-file-server";
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.sftp_controller.register_session(
                key,
                key,
                std::sync::Arc::new(netcatty_transport::sftp::LocalFsSession::new(None)),
            );
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
        })
    });
    let start = |ui: &mut VisualTestContext, paths| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::RequestDownloadToLocal { side: Left, paths }, cx);
            })
        });
    };
    let choose = |ui: &mut VisualTestContext, name: Option<&str>| {
        wait(ui, "independent save dialog", |_| {
            assert!(
                !test.did_prompt_for_paths(),
                "a single destination would merge the two names"
            );
            test.did_prompt_for_new_path()
        });
        test.simulate_new_path_selection(|_| name.map(|n| dest.join(n)));
    };
    start(&mut ui, vec![a.clone(), c.clone()]);
    wait(&mut ui, "distinct names share one folder picker", |_| {
        test.did_prompt_for_paths()
    });
    assert!(!test.did_prompt_for_new_path());
    test.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();

    start(&mut ui, vec![a.clone(), b.clone()]);
    choose(&mut ui, Some("first"));
    wait(&mut ui, "next file after first download", |_| {
        test.did_prompt_for_new_path()
    });
    assert_eq!(fs::read(dest.join("first")).unwrap(), b"a");
    test.simulate_new_path_selection(|initial| {
        assert_eq!(initial, dest);
        Some(dest.join("second"))
    });
    wait(&mut ui, "second file", |_| {
        fs::read(dest.join("second")).is_ok_and(|v| v == b"b")
    });

    start(&mut ui, vec![c, d]);
    wait(&mut ui, "case collision picker", |_| {
        test.did_prompt_for_new_path()
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.sftp_state
                .left
                .active_tab_mut()
                .unwrap()
                .navigate_to(&dest.to_string_lossy());
        })
    });
    choose(&mut ui, None);
    choose(&mut ui, Some("case"));
    wait(&mut ui, "second case collision", |_| {
        fs::read(dest.join("case")).is_ok_and(|v| v == b"d")
    });

    start(&mut ui, vec![a, b]);
    wait(&mut ui, "switch during save dialog", |_| {
        test.did_prompt_for_new_path()
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.sftp_state.left.active_tab_mut().unwrap().fs_key = LOCAL_FS_KEY.into();
        })
    });
    choose(&mut ui, Some("captured"));
    wait(&mut ui, "first source remains pinned", |_| {
        fs::read(dest.join("captured")).is_ok_and(|v| v == b"a")
    });
    wait(&mut ui, "first download settled", |ui| {
        ui.read(|cx| {
            shell.read(cx).sftp_state.transfers.iter().any(|row| {
                row.target_path.ends_with("/captured")
                    && row.status == crate::chrome::sftp::state::SftpTransferStatus::Completed
            })
        })
    });
    ui.run_until_parked();
    assert!(!test.did_prompt_for_new_path());
    assert!(!test.did_prompt_for_paths());
}

#[::core::prelude::v1::test]
fn download_location_reloads_other_window_and_remembers_choice_before_restat() {
    let temp = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(temp.path(), false);
    let profile = temp.path().join("profile");
    let source = temp.path().join("source/report.txt");
    let fallback = temp.path().join("configured");
    let recent = temp.path().join("other-window");
    let selected = temp.path().join("chosen");
    for dir in [&fallback, &recent, &selected] {
        fs::create_dir(dir).unwrap();
    }
    let key = "host:download-location";
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.sftp_controller.register_session(
                key,
                key,
                std::sync::Arc::new(netcatty_transport::sftp::LocalFsSession::new(None)),
            );
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
        })
    });
    // An independently opened settings writer commits after this window starts.
    let mut other = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    other
        .update_settings(|s| {
            s.extras
                .insert("lastDownloadDir".into(), serde_json::json!(recent));
            s.extras.insert(
                "sftpExtras".into(),
                serde_json::json!({"downloadDir":fallback}),
            );
        })
        .unwrap();
    let start = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::RequestDownloadToLocal {
                        side: Left,
                        paths: vec![source.display().to_string()],
                    },
                    cx,
                )
            })
        });
        wait(ui, "single download uses Save As", |_| {
            app.did_prompt_for_new_path()
        });
    };
    start(&mut ui);
    app.simulate_new_path_selection(|initial| {
        assert_eq!(initial, recent);
        None
    });
    ui.run_until_parked();
    let saved = || {
        SettingsRuntime::open_in_dir(profile.clone())
            .unwrap()
            .settings()
            .extras
            .clone()
    };
    assert_eq!(saved()["lastDownloadDir"], serde_json::json!(recent));
    fs::remove_dir(&recent).unwrap();
    start(&mut ui);
    let target = selected.join("keep.txt");
    fs::write(&target, b"existing").unwrap();
    fs::remove_file(&source).unwrap();
    fs::create_dir(&source).unwrap();
    app.simulate_new_path_selection(|initial| {
        assert_eq!(initial, fallback);
        Some(target.clone())
    });
    wait(
        &mut ui,
        "confirmed folder remembered despite change to directory",
        |_| saved()["lastDownloadDir"] == serde_json::json!(selected),
    );
    // The next request sees the new type before presenting the chooser.
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::RequestDownloadToLocal {
                    side: Left,
                    paths: vec![source.display().to_string()],
                },
                cx,
            )
        })
    });
    wait(&mut ui, "directory uses folder picker", |_| {
        app.did_prompt_for_paths()
    });
    assert!(!app.did_prompt_for_new_path());
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(saved()["lastDownloadDir"], serde_json::json!(selected));
    assert_eq!(
        saved()["sftpExtras"]["downloadDir"],
        serde_json::json!(fallback)
    );
    assert_eq!(fs::read(&target).unwrap(), b"existing");
    assert!(ui.read(|cx| shell.read(cx).sftp_state.transfers.is_empty()));
}

#[::core::prelude::v1::test]
fn local_download_menu_limits_the_selection_without_changing_remote_preferences() {
    use super::shortcut_tests::mouse;
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("source");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("second.txt"), b"other").unwrap();
        let (app, shell, mut ui) = fixture(root.path(), tree);
        let remote = root.path().join("remote-only");
        let local = root.path().join("output");
        fs::create_dir(&remote).unwrap();
        fs::create_dir(&local).unwrap();
        fs::write(src.join("folder/hidden-in-folder"), b"not selected").unwrap();
        let mut writer = SettingsRuntime::open_in_dir(root.path().join("profile")).unwrap();
        writer
            .update_settings(|s| {
                s.extras
                    .insert("lastDownloadDir".into(), serde_json::json!(remote));
            })
            .unwrap();
        click(&mut ui, "sftp-row-left-0");
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
        mouse(&mut ui, "sftp-row-left-2", MouseButton::Left, true);
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
        assert_eq!(
            ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left).len()),
            3
        );
        let baseline = crate::chrome::overlays::ToastHub::global().snapshot().len();
        click(&mut ui, "sftp-download-left");
        wait(&mut ui, "clicked file save panel", |_| {
            app.did_prompt_for_new_path()
        });
        assert!(!app.did_prompt_for_paths());
        let failed = ui
            .read(|cx| netcatty_ui::i18n::Messages::current(cx).text("sftp.error.downloadFailed"));
        let skipped = crate::chrome::overlays::ToastHub::global()
            .snapshot()
            .iter()
            .skip(baseline)
            .filter(|t| t.message == failed)
            .count();
        assert_eq!(skipped, usize::from(!tree));
        app.simulate_new_path_selection(|initial| {
            assert_ne!(initial, remote);
            Some(local.join("report.txt"))
        });
        if !tree {
            wait(&mut ui, "second independent save panel", |_| {
                app.did_prompt_for_new_path()
            });
            app.simulate_new_path_selection(|initial| {
                assert_eq!(initial, local);
                Some(local.join("second.txt"))
            });
            wait(&mut ui, "second selected file", |_| {
                fs::read(local.join("second.txt")).is_ok_and(|v| v == b"other")
            });
        }
        wait(&mut ui, "clicked file received", |_| {
            fs::read(local.join("report.txt")).is_ok_and(|v| v == b"source")
        });
        assert_eq!(local.join("second.txt").exists(), !tree);
        assert!(!local.join("folder").exists());
        let saved = SettingsRuntime::open_in_dir(root.path().join("profile")).unwrap();
        assert_eq!(
            saved.settings().extras["lastDownloadDir"],
            serde_json::json!(remote)
        );
    }
}

#[::core::prelude::v1::test]
fn local_download_skips_bad_roots_and_cancel_does_not_abort_following_files() {
    let temp = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(temp.path(), false);
    let source = temp.path().join("source");
    fs::write(source.join("folder/child.txt"), b"nested").unwrap();
    let output = temp.path().join("renamed.txt");
    let mut paths = vec![source.join("report.txt"), source.join("folder")];
    #[cfg(unix)]
    {
        let link = source.join("directory-link");
        std::os::unix::fs::symlink(source.join("folder"), &link).unwrap();
        paths.push(link);
    }
    paths.extend([source.join("missing.txt"), source.join("folder/child.txt")]);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::RequestDownloadToLocal {
                    side: Left,
                    paths: paths.iter().map(|p| p.display().to_string()).collect(),
                },
                cx,
            )
        })
    });
    wait(&mut ui, "first local file", |_| {
        app.did_prompt_for_new_path()
    });
    app.simulate_new_path_selection(|_| None);
    wait(
        &mut ui,
        "child still offered after cancel and failed items",
        |_| {
            assert!(!app.did_prompt_for_paths());
            app.did_prompt_for_new_path()
        },
    );
    let messages = ui.read(|cx| netcatty_ui::i18n::Messages::current(cx));
    let hub = crate::chrome::overlays::ToastHub::global();
    let errors: Vec<_> = hub
        .snapshot()
        .into_iter()
        .filter(|t| t.kind == crate::chrome::overlays::ToastKind::Error)
        .collect();
    assert_eq!(errors.len(), 2 + usize::from(cfg!(unix)));
    assert_eq!(
        errors
            .iter()
            .filter(|t| t.message == messages.text("sftp.error.downloadFailed"))
            .count(),
        1 + usize::from(cfg!(unix))
    );
    assert!(ui.read(|cx| shell.read(cx).sftp_state.transfers.is_empty()));
    app.simulate_new_path_selection(|_| Some(output.clone()));
    let success = format!("{}: child.txt", messages.text("sftp.context.download"));
    wait(&mut ui, "renamed child written and reported", |_| {
        fs::read(&output).is_ok_and(|bytes| bytes == b"nested")
            && hub.snapshot().iter().any(|t| t.message == success)
    });
    assert!(!app.did_prompt_for_new_path());
}
