//! Capture the real SFTP workspace in an isolated profile with Metal, without
//! opening the user's profile or requiring macOS screen recording permission.
use super::*;
use crate::chrome::sftp::state::{SftpEntryKind, SftpFileEntry};
use gpui_kit::InputEvent;
use gpui_kit::{HeadlessAppContext, test::TestWindowExt};

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_FILES_CAPTURE to an output directory on macOS"]
fn files_parity_capture() {
    capture(false, false);
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_FILES_CAPTURE to an output directory on macOS"]
fn editor_parity_capture() {
    capture(true, false);
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_FILES_CAPTURE to an output directory on macOS"]
fn stacked_files_capture() {
    capture(false, true);
}

fn capture(editor: bool, stacked: bool) {
    let out = std::path::PathBuf::from(std::env::var_os("NETCATTY_FILES_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, shell) = app.update(|cx| {
        cx.set_global(ui_test_support::OfflineHome(root.to_owned()));
        cx.set_global(
            crate::chrome::side_panel::ai_chat::codex_model::FixtureHome(root.join("codex")),
        );
        cx.set_global(
            crate::chrome::side_panel::ai_chat::agent_discovery::FixtureDirectory(
                root.join("agents"),
            ),
        );
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        netcatty_ui::init_markdown_editor(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        cx.set_reduce_motion(true);
        let appearance = crate::theme::init_appearance(cx);
        let settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        let vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        let (main, shell) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(if stacked { 900. } else { 1250. }), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx)
                })
            },
        )
        .unwrap();

        shell.update(cx, |s, cx| {
            s.sftp_state.connect_initial_local_if_empty();
            s.sftp_local_loaded = true;
            s.set_active_tab_id(SFTP_TAB_ID.into());
            let side = SftpPaneSide::Left;
            let path = "/tmp/Netcatty";
            let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
            tab.navigate_to(path);
            tab.history = vec![path.into()];
            tab.history_index = 0;
            let entries: Vec<_> = ["Documents", "Images", "config.json", "readme.txt", "run.sh"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| SftpFileEntry {
                    name: name.to_owned(),
                    kind: if i < 2 {
                        SftpEntryKind::Directory
                    } else {
                        SftpEntryKind::File
                    },
                    size: if i < 2 { 0 } else { 12 },
                    modified_ts: 1717165200000,
                    modified_label: "2024-05-31 22:20".into(),
                    mode: 0,
                    owner: String::new(),
                    group: String::new(),
                    symlink_target: None,
                    hidden: false,
                    symlink_is_dir: false,
                })
                .collect();
            s.sftp_state
                .set_directory_entries(LOCAL_FS_KEY, path, entries);
            cx.notify();
        });
        (main.into(), shell)
    });
    if editor {
        return capture_editor(&mut app, handle, &shell, root, &out);
    }
    for name in [
        "files-zoom",
        "files",
        "files-menu",
        "files-queue",
        "files-transfers",
        "files-completed",
        "files-empty",
        "files-tree",
        "files-compact",
        "files-bookmarks",
        "files-columns",
        "files-tab-menu",
    ] {
        if matches!(name, "files-zoom" | "files") {
            app.update(|cx| shell.update(cx, |s, cx| {
                let action = if name == "files-zoom" {
                    SftpAction::ToggleMagnify(SftpPaneSide::Left)
                } else {
                    SftpAction::RestoreMagnify
                };
                s.handle_sftp_action(action, cx);
            }));
        }
        if matches!(name, "files-bookmarks" | "files-columns") {
            use crate::chrome::sftp::state::{BookmarkMenu, SftpPopover};
            app.update(|cx| {
                shell.update(cx, |s, cx| {
                    let side = SftpPaneSide::Left;
                    if name == "files-bookmarks" {
                        s.handle_sftp_action(SftpAction::ToggleDensity(side),cx);
                        s.handle_sftp_action(SftpAction::ToggleCurrentBookmark(side),cx);
                        s.handle_sftp_action(SftpAction::TogglePopover(SftpPopover::Bookmarks(side)),cx);
                        s.handle_sftp_action(SftpAction::BookmarkMenu(BookmarkMenu::Manage),cx);
                    } else {
                        s.handle_sftp_action(SftpAction::OpenColumnMenu(side,point(px(27.),px(142.))),cx);
                    }
                });
            });
        }
        if matches!(name, "files-tree" | "files-compact") {
            app.update(|cx| {
                shell.update(cx, |shell, cx| {
                    let side = SftpPaneSide::Left;
                    shell.handle_sftp_action(SftpAction::ClosePopover, cx);
                    shell.handle_sftp_action(SftpAction::ToggleViewMode(side), cx);
                    if name == "files-compact" {
                        shell.handle_sftp_action(SftpAction::ToggleDensity(side), cx);
                    }
                });
            });
        }
        if matches!(name, "files-transfers" | "files-empty") {
            app.update(|cx| {
                shell.update(cx, |shell, cx| {
                    shell.sftp_state.transfers = if name == "files-empty" {
                        Vec::new()
                    } else {
                        sample_transfers()
                    };
                    cx.notify();
                })
            });
        }
        if !matches!(name, "files-zoom" | "files" | "files-transfers" | "files-tree" | "files-compact" | "files-bookmarks" | "files-columns") {
            app.update_window(handle, |_, w, cx| {
                let (position, button) = if name == "files-tab-menu" {
                    (point(px(35.), px(53.)), MouseButton::Right)
                } else if name == "files-menu" {
                    (point(px(94.), px(314.)), MouseButton::Right)
                } else if name == "files-completed" {
                    (point(px(1066.), px(115.)), MouseButton::Left)
                } else if name == "files-empty" {
                    (point(px(150.), px(608.)), MouseButton::Right)
                } else {
                    (point(px(1096.), px(22.)), MouseButton::Left)
                };
                w.dispatch_event(
                    MouseMoveEvent {
                        position,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                w.dispatch_event(
                    MouseDownEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                w.dispatch_event(
                    MouseUpEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .unwrap();
        }
        for frame in 0..4 {
            if frame == 1 && matches!(name, "files-zoom" | "files") {
                app.advance_clock(std::time::Duration::from_millis(150));
            }
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        app.update(|cx| {
            let state = shell.read(cx);
            if name == "files-completed" {
                assert_eq!(state.transfer_bucket, TransferBucket::Completed);
            }
            if name == "files-tab-menu" {
                assert!(matches!(state.sftp_state.active_popover,
                    Some(crate::chrome::sftp::state::SftpPopover::TabMenu { extended: false, .. })));
            }
            if name == "files-menu" {
                assert!(
                    state
                        .sftp_state
                        .left
                        .active_tab()
                        .unwrap()
                        .selected_names
                        .is_empty()
                );
            }
            assert_eq!(
                state.top_bar_popover == Some(TopBarPopover::TransferCenter),
                matches!(name, "files-queue" | "files-transfers" | "files-completed")
            );
            assert_eq!(
                state.sftp_state.active_popover.is_some(),
                matches!(name, "files-menu" | "files-empty" | "files-bookmarks" | "files-columns" | "files-tab-menu")
            );
        });
        let image = app.capture_screenshot(handle).unwrap();
        assert!(image.pixels().any(|p| p != image.get_pixel(0, 0)));
        let prefix = if stacked { "stacked-" } else { "" };
        image.save(out.join(format!("g-{prefix}{name}.png"))).unwrap();
        if stacked && name == "files" {
            break;
        }
    }
}

fn capture_editor(
    app: &mut HeadlessAppContext,
    handle: AnyWindowHandle,
    shell: &Entity<NetcattyShell>,
    root: &std::path::Path,
    out: &std::path::Path,
) {
    use crate::chrome::sftp::state::OpenEditorRequest;
    // GPUI paints selections only in active windows, including under Metal headless.
    app.update_window(handle, |_, w, _| w.activate_window()).unwrap();
    app.run_until_parked();
    let content =
        "{\n  \"name\": \"alpha\",\n  \"enabled\": true,\n  \"items\": [\"alpha\", \"beta\"]\n}\n";
    for (title, content, language, query, replacement, prefix, ext) in [
        ("config.json", content, "json", "alpha", "gamma", "", "json"),
        (
            "config.rs",
            "猫🐾\r\n河\r\n猫🐾\r\n河\r\n",
            "rust",
            "猫🐾\n河",
            "🌅\n草",
            "multiline-",
            "txt",
        ),
    ] {
        let multiline = language == "rust";
        // Permit independent captures without the previous document's save toast.
        if std::env::var("NETCATTY_CAPTURE_EDITOR").is_ok_and(|only| only != language) {
            continue;
        }
        let expected = if multiline {
            "🌅\r\n草\r\n🌅\r\n草\r\n".to_owned()
        } else {
            content.replace(query, replacement)
        };
        let path = root.join(title);
        std::fs::write(&path, content).unwrap();
        app.update(|cx| {
            shell.update(cx, |s, cx| {
                let owner = s.sftp_state.left.active_tab().unwrap();
                s.open_sftp_editor(
                    OpenEditorRequest {
                        title: title.into(),
                        path: path.to_string_lossy().into_owned(),
                        host_label: "Local".into(),
                        fs_key: LOCAL_FS_KEY.into(),
                        owner_tab_id: owner.id.clone(),
                        host_id: LOCAL_FS_KEY.into(),
                        size: content.len() as u64,
                        encoding: "UTF-8".into(),
                    },
                    false,
                    cx,
                );
                cx.notify();
            })
        });
        for (name, actions) in [
            ("open", vec![]),
            ("language", vec![EditorAction::ToggleLanguagePicker]),
            (
                "language-selected",
                vec![EditorAction::SetModalLanguageId("rust".into())],
            ),
            (
                "find",
                vec![
                    EditorAction::SetModalLanguageId(language.into()),
                    EditorAction::ToggleFind,
                ],
            ),
            ("replace", vec![EditorAction::ToggleReplace]),
            ("dirty", vec![EditorAction::ReplaceAll]),
            (
                "saved",
                vec![EditorAction::ToggleFind, EditorAction::SaveModal],
            ),
        ] {
            if multiline && name.starts_with("language") {
                continue;
            }
            app.update(|cx| {
                shell.update(cx, |s, cx| {
                    for action in actions {
                        s.handle_editor_action(action, cx);
                    }
                    cx.notify();
                })
            });
            for frame in 0..100 {
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    // Enter text after the field has mounted. Pre-seeding
                    // the query before opening selects it all and never puts
                    // the caret in the replacement field.
                    if frame == 1 && matches!(name, "find" | "replace") {
                        let replacing = name == "replace";
                        let field = shell.read(cx).editor_state.modal_query_input(replacing, cx);
                        field.update(cx, |input, cx| {
                            input.focus(w, cx);
                            input.replace(if replacing { replacement } else { query }, w, cx);
                        });
                    }
                    w.simulate_next_frame(cx);
                    w.render_frame(cx);
                })
                .unwrap();
                if frame >= 3
                    && app.update(|cx| {
                        shell
                            .read(cx)
                            .editor_state
                            .modal
                            .as_ref()
                            .is_some_and(|m| !m.loading && !m.is_saving())
                    })
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            let image = app.capture_screenshot(handle).unwrap();
            image
                .save(out.join(format!("g-editor-{prefix}{name}.png")))
                .unwrap();
            app.update(|cx| {
                let editor = shell.read(cx).editor_state.modal.as_ref().unwrap();
                assert_eq!(
                    editor.content,
                    if matches!(name, "dirty" | "saved") {
                        expected.clone()
                    } else {
                        content.to_owned()
                    }
                );
                assert_eq!(editor.is_dirty(), name == "dirty");
            });
        }
        let saved = std::fs::read_to_string(path).unwrap();
        assert_eq!(saved, expected.clone());
        std::fs::write(out.join(format!("g-editor-{prefix}saved.{ext}")), saved).unwrap();
        app.update(|cx| {
            shell.update(cx, |s, cx| {
                s.handle_editor_action(EditorAction::RequestCloseModal, cx)
            })
        });
        app.run_until_parked();
    }
}

fn sample_transfers() -> Vec<crate::chrome::sftp::state::SftpTransferItem> {
    use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferItem, SftpTransferStatus};
    ["config.json", "readme.txt", "notes.txt"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| SftpTransferItem {
            id: format!("example-{i}"),
            file_name: name.into(),
            source_path: format!("/from/{name}"),
            target_path: format!("/to/{name}"),
            source_label: String::new(),
            target_label: String::new(),
            direction: SftpTransferDirection::Upload,
            status: [
                SftpTransferStatus::Failed,
                SftpTransferStatus::Completed,
                SftpTransferStatus::Queued,
            ][i],
            total_bytes: 100,
            transferred_bytes: [40, 100, 0][i],
            speed_bytes_per_sec: 0,
            error: (i == 0).then(|| "Connection lost".into()),
            details: crate::chrome::sftp::state::TransferDetails {
                owner_id: Some("capture".into()),
                ..Default::default()
            },
        })
        .collect()
}
