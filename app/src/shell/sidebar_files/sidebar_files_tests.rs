use super::*;

#[cfg(all(test, feature = "ui-tests"))]
pub(in crate::shell) mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::time::{Duration, Instant};
    #[cfg(target_os = "macos")]
    impl Listing {
        // Restored queue entries have an endpoint, but no authenticated file
        // channel. A live local listing cannot stand in for a remote session.
        pub(in crate::shell) fn bind_restored_queue_fixture(&mut self, key: &str) {
            assert!(self.remote_channel.is_none());
            self.attached = false;
            self.key = key.into();
        }
    }

    fn until(
        ui: &mut VisualTestContext,
        label: &str,
        test: impl Fn(&mut VisualTestContext) -> bool,
    ) {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if test(ui) {
                return;
            }
            assert!(Instant::now() < end, "timed out: {label}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn double(ui: &mut VisualTestContext, selector: &'static str) {
        let position = ui.debug_bounds(selector).unwrap().center();
        double_at(ui, position);
    }
    fn double_at(ui: &mut VisualTestContext, position: gpui_kit::Point<gpui_kit::Pixels>) {
        ui.simulate_event(MouseMoveEvent {
            position,
            ..Default::default()
        });
        for count in 1..=2 {
            ui.simulate_event(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: count,
                ..Default::default()
            });
            ui.simulate_event(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: count,
                ..Default::default()
            });
        }
        ui.update(|w, cx| w.render_frame(cx));
    }
    #[path = "sidebar_file_interactions.rs"]
    mod interactions;
    mod encoding_tests;
    #[path = "locate_toolbar.rs"]
    mod locate_toolbar;
    mod bookmark_tests;
    mod retention_tests;
    pub(in crate::shell) mod ssh_follow;

    #[::core::prelude::v1::test]
    fn pending_terminal_drop_queue_waits_for_focus_and_rejects_retargeted_sessions() {
        use netcatty_terminal::{SplitDropHint, SplitDropPosition};

        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|_, cx| shell.update(cx, |s, cx| s.start_local_tab(None, cx)));
        until(&mut ui, "source terminal connected", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let owner = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&owner, cx).unwrap();
            let session = s.workspace_controller.sessions.get_session(&sid).unwrap();
            let attempt = s.workspace_controller.sessions.get_script_output_buffer(&sid).unwrap();
            let workspace = s.workspace_controller.get_workspace(&owner).unwrap();
            session.update(cx, |t, _| t.host_id = Some("original".into()));
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            let host = crate::runtime::vault_runtime::domain_host_to_ui(
                &netcatty_domain::models::Host { id: "original".into(), ..Default::default() });
            for dir in ["/first", "/second"] {
                assert!(s.queue_terminal_drop(&sid, &host, &attempt, None,
                    dir.into(), vec!["receipt.txt".into()], Default::default(), cx));
            }
            s.active_tab_id = owner.clone();
            s.side_panel_state.switch_active_tab(owner);
            s.sync_pending_terminal_drops(cx);
            workspace.update(cx, |view, _| view.focused_session_id.clear());
            s.sync_pending_terminal_drops(cx);
            let queue = &s.sidebar_files.pending_drops[&sid];
            assert_eq!(queue.len(), 2);
            assert_eq!(queue[0].directory, "/first");
            assert_eq!(queue[1].directory, "/second");
            assert_ne!(queue[0].key, queue[1].key);
            workspace.update(cx, |view, _| view.focused_session_id = sid.clone());
            // A standalone route may still be connecting. Never start an
            // upload before its original terminal has actually connected.
            for status in [netcatty_terminal::SessionStatus::Connecting, netcatty_terminal::SessionStatus::Reconnecting] {
                session.update(cx, |t, _| t.status = status);
                s.sync_pending_terminal_drops(cx);
                assert_eq!(s.sidebar_files.pending_drops[&sid].len(), 2);
                assert!(!s.start_ready_terminal_drop(&sid, cx));
            }
            session.update(cx, |t, _| t.status = netcatty_terminal::SessionStatus::Connected);
            // Without a reusable SSH source, even an apparently identical
            // replacement attempt must not inherit this terminal's files.
            s.sidebar_files.pending_drops.get_mut(&sid).unwrap()[0].attempt = std::sync::Weak::new();
            s.sync_pending_terminal_drops(cx);
            let queue = &s.sidebar_files.pending_drops[&sid];
            assert_eq!(queue.len(), 1);
            assert_eq!(queue[0].directory, "/second");
            session.update(cx, |t, _| t.host_id = Some("replacement".into()));
            s.sync_pending_terminal_drops(cx);
            assert!(!s.sidebar_files.pending_drops.contains_key(&sid));
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn pending_terminal_drop_follows_only_its_original_pane_across_merge_and_detach() {
        use netcatty_terminal::{SplitDropHint, SplitDropPosition};

        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|_, cx| shell.update(cx, |s, cx| s.start_local_tab(None, cx)));
        until(&mut ui, "source terminal connected", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let orphan = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&orphan, cx).unwrap();
            let session = s.workspace_controller.sessions.get_session(&sid).unwrap();
            session.update(cx, |t, _| t.host_id = Some("original".into()));
            let attempt = s.workspace_controller.sessions.get_script_output_buffer(&sid).unwrap();
            s.start_local_tab(None, cx);
            let base = s.active_tab_id.clone();
            s.side_panel_state.switch_active_tab(base.clone());
            s.side_panel_state.open_tool(SidePanelTool::Notes);
            let host = crate::runtime::vault_runtime::domain_host_to_ui(
                &netcatty_domain::models::Host { id: "original".into(), ..Default::default() });
            assert!(s.queue_terminal_drop(&sid, &host, &attempt, None,
                "/target".into(), vec!["receipt.txt".into()], Default::default(), cx));
            let key = s.sidebar_files.pending_drops[&sid][0].key.clone();
            let workspace = s.workspace_controller.get_workspace(&base).unwrap();
            workspace.update(cx, |view, _| {
                view.drop_hint = Some(SplitDropHint {
                    target_session_id: view.focused_session_id.clone(),
                    position: SplitDropPosition::Right,
                });
            });
            s.drop_tab_on_workspace(&orphan, cx);
            s.side_panel_state.switch_active_tab(base.clone());
            s.sync_pending_terminal_drops(cx);
            assert_eq!(s.sidebar_files.pending_drops[&sid][0].owner, base);
            assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::Notes));

            s.detach_terminal_pane(&base, &sid, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.sync_pending_terminal_drops(cx);
            let queue = &s.sidebar_files.pending_drops[&sid];
            assert_eq!(queue.len(), 1);
            assert_eq!(queue[0].owner, s.active_tab_id);
            assert_eq!(queue[0].key, key);
            assert_eq!(queue[0].directory, "/target");
            assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::Sftp));
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.sync_pending_terminal_drops(cx);
            assert!(s.sidebar_files.pending_drops.is_empty());
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn inactive_sidebar_parks_only_after_loopback_upload_finishes() {
        use crate::runtime::sftp_runtime::pause_tests::{Target, payload};
        use netcatty_transport::types::TransferState;

        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        }));
        until(&mut ui, "local terminal connected", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        click(&mut ui, "terminal-toolbar-Sftp");
        until(&mut ui, "initial listing", |ui| ui.read(|cx| {
            let files = &shell.read(cx).sidebar_files;
            files.active.as_ref().and_then(|id| files.tabs.get(id))
                .is_some_and(|tab| tab.attached && !tab.follow_loading)
        }));

        let (ctrl, rt) = ui.read(|cx| (shell.read(cx).sftp_controller.clone(), TokioRuntime::handle(cx)));
        let peer = Target::default();
        let key = "park-upload";
        let job = rt.block_on(peer.start(ctrl.clone(), root.path(), key));
        let session = ctrl.session(key).unwrap();
        let expected = payload(key);
        let prefix = peer.bytes.lock().len();
        assert!(prefix > 0 && prefix < expected.len());
        assert_eq!(*peer.acknowledged.lock(), 0);
        assert!(!job.is_finished());

        // Bind the terminal's listing to the real loopback channel. The peer
        // withholds the first WRITE reply until the inactive sweep has run.
        let id = ui.update(|_, cx| shell.update(cx, |s, cx| {
            let id = s.sidebar_files.active.clone().unwrap();
            s.sidebar_files.tabs.get_mut(&id).unwrap().key = key.into();
            // Exercise ownership while a real WRITE is pending, including
            // teardown of the old top-level tab during the merge.
            let source = s.active_tab_id.clone();
            s.start_local_tab(None, cx);
            let base = s.active_tab_id.clone();
            s.side_panel_state.switch_active_tab(base.clone());
            let workspace = s.workspace_controller.get_workspace(&base).unwrap();
            workspace.update(cx, |view, _| {
                view.drop_hint = Some(netcatty_terminal::SplitDropHint {
                    target_session_id: view.focused_session_id.clone(),
                    position: netcatty_terminal::SplitDropPosition::Right,
                });
            });
            s.drop_tab_on_workspace(&source, cx);
            assert_eq!(workspace.read(cx).root.pane_count(), 2);
            s.park_idle_sidebar_files(cx);
            assert_eq!(s.sidebar_files.tabs[&id].key, key);
            assert!(Arc::ptr_eq(&ctrl.session(key).unwrap(), &session));
            s.detach_terminal_pane(&base, &id, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            assert_eq!(s.sidebar_files.tabs[&id].key, key);
            assert!(ctrl.has_browse_dependents(key, &s.sftp_state.transfer_center));
            s.park_idle_sidebar_files(cx);
            assert!(!s.sidebar_files.tabs[&id].parked);
            assert!(Arc::ptr_eq(&ctrl.session(key).unwrap(), &session));
            assert!(session.ssh_connection().is_some());
            id
        }));
        peer.release.notify_one();
        let result = rt.block_on(async { tokio::time::timeout(Duration::from_secs(15), job).await })
            .unwrap().unwrap().unwrap();
        assert_eq!(result.state, TransferState::Completed);
        assert_eq!(*peer.acknowledged.lock(), expected.len());
        assert_eq!(*peer.bytes.lock(), expected);
        until(&mut ui, "inactive channel closed", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.sidebar_files.tabs[&id].parked && ctrl.session(key).is_err()
                && session.ssh_connection().is_none()
        }));
    }

    #[path = "terminal_downloads.rs"]
    mod terminal_downloads;

    #[::core::prelude::v1::test]
    fn sidebar_follow_discards_old_terminal_and_resets_only_the_new_filter() {
        use netcatty_transport::sftp::LocalFsSession;
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let target = home.join("next");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("visible.txt"), b"fixture").unwrap();
        let (_app, shell, mut ui) = window(&root.path().join("profile"));
        ui.update(|_, cx| shell.update(cx, |s, _| {
            s.sftp_controller.register_session(LOCAL_FS_KEY, "local", Arc::new(LocalFsSession::new(Some(home.clone()))));
            s.settings_runtime.as_mut().unwrap().update_settings(|prefs| prefs.sftp_follow_terminal_cwd = true).unwrap();
        }));
        let open = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| shell.update(cx, |s, cx| s.on_new_local_shell_action(&NewLocalShellAction, w, cx)));
            until(ui, "connected", |ui| ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
            }));
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::Sftp);
                s.sync_sidebar_files(cx);
            }));
            until(ui, "home listed", |ui| ui.update(|_, cx| {
                let s = shell.read(cx);
                s.side_panel_state.sftp.cwd == home.to_string_lossy() && s.sftp_state.sidebar.active_tab().is_some()
            }));
            ui.update(|_, cx| shell.update(cx, |s, _| {
                let browser = s.sftp_state.sidebar.active_tab_mut().unwrap();
                browser.filter_query = "no-match".into();
                (s.active_tab_id.clone(), browser.id.clone())
            }))
        };
        let (first, a) = open(&mut ui);
        let (_, b) = open(&mut ui);
        assert_ne!(a, b);
        // Local terminals support manual refresh only. Inject its result at the
        // async listing boundary, then change owners before the reply can apply.
        let follow = |s: &mut NetcattyShell, id: &str, cx: &mut Context<NetcattyShell>| {
            let listing = &s.sidebar_files.tabs[id];
            let cwd = s.workspace_controller.sessions.get_session(id).unwrap().read(cx)
                .live_cwd().unwrap_or(target.to_str().unwrap()).to_owned();
            s.list_sidebar_directory_inner(id, target.to_string_lossy().into_owned(),
                Some((listing.follow_sync_generation, listing.key.clone(), cwd, transfers::FollowSource::Manual)), cx);
        };
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            follow(s, &b, cx);
            s.select_tab(first, w, cx);
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            assert_eq!(s.sidebar_files.active.as_ref(), Some(&a));
            follow(s, &a, cx);
        }));
        until(&mut ui, "both listings returned", |ui| ui.update(|_, cx| {
            let s = shell.read(cx);
            [&a, &b].iter().all(|id| !s.sidebar_files.tabs[*id].follow_loading)
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let active = s.sftp_state.sidebar.active_tab().unwrap();
            assert_eq!(active.id, a);
            assert_eq!(active.current_path, target.to_string_lossy());
            assert!(active.filter_query.is_empty());
            assert_eq!(s.side_panel_state.sftp.entries[0].name, "visible.txt");
            let listing = &s.sidebar_files.tabs[&a];
            assert!(Arc::ptr_eq(&listing.state.entries, &s.side_panel_state.sftp.entries));
            assert_eq!(
                listing.rows.as_ptr(),
                s.sftp_state.raw_entries(&active.fs_key, &active.current_path).as_ptr()
            );
            let old = s.sftp_state.sidebar.tabs.iter().find(|tab| tab.id == b).unwrap();
            assert_eq!(old.current_path, home.to_string_lossy());
            assert_eq!(old.filter_query, "no-match");

            // Use a separate local-backed channel to exercise the remote parking policy.
            let key = "host:fixture#sftp=preflight";
            s.sftp_controller.register_session(key, "fixture", Arc::new(LocalFsSession::new(Some(home.clone()))));
            s.sidebar_files.tabs.get_mut(&a).unwrap().key = key.into();
            s.side_panel_state.open = false;
            let operation = s.sidebar_files.hold_for_operation(key).unwrap();
            s.park_idle_sidebar_files(cx);
            assert!(s.sftp_controller.session(key).is_ok());
            assert!(!s.sidebar_files.tabs[&a].parked);
            drop(operation);
            s.park_idle_sidebar_files(cx);
            assert!(s.sftp_controller.session(key).is_err());
            assert!(s.sidebar_files.tabs[&a].parked);
            assert!(s.sftp_controller.session(LOCAL_FS_KEY).is_ok());
        }));
    }

    #[::core::prelude::v1::test]
    fn native_terminal_sidebar_real_local_files_transfer_and_editor() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let from = root.path().join("source");
        let to = root.path().join("download");
        for dir in [&home.join("documents"), &from, &to] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join("documents/notes.txt"), b"sidebar source\n").unwrap();
        std::fs::write(from.join("upload.txt"), b"picked file\n").unwrap();
        let (mut app, shell, mut ui) = window(&root.path().join("profile"));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_controller.register_session(
                    LOCAL_FS_KEY,
                    "local",
                    Arc::new(netcatty_transport::sftp::LocalFsSession::new(Some(
                        home.clone(),
                    ))),
                );
                s.settings_runtime
                    .as_mut()
                    .unwrap()
                    .update_settings(|prefs| {
                        prefs.sftp_default_view_mode = "list".into();
                        prefs.sftp_double_click_behavior = "transfer".into();
                        prefs.extras.insert(
                            "fileAssociations".into(),
                            serde_json::json!([{"extension":"txt","opener":"builtin-editor"}]),
                        );
                    })
                    .unwrap();
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            })
        });
        until(&mut ui, "local terminal connected", |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
        });
        click(&mut ui, "terminal-toolbar-Sftp");
        until(&mut ui, "local home", |ui| {
            ui.debug_bounds("sp-sftp-entry-documents").is_some()
        });
        click(&mut ui, "sp-sftp-entry-documents");
        ui.update(|_, cx| {
            let panel = &shell.read(cx).side_panel_state.sftp;
            assert_eq!(panel.selected_entry.as_deref(), Some("documents"));
            assert_eq!(panel.cwd, home.to_string_lossy());
        });
        ui.simulate_keystrokes("enter");
        until(&mut ui, "directory open on list Enter", |ui| {
            ui.debug_bounds("sp-sftp-entry-notes.txt").is_some()
        });
        click(&mut ui, "sp-sftp-entry-notes.txt");
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        assert!(!app.did_prompt_for_new_path());
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                assert_eq!(s.side_panel_state.sftp.selected_entry.as_deref(), Some("notes.txt"));
                assert!(s.editor_state.modal.is_none() && s.editor_state.file_opener.is_none());
                s.settings_runtime.as_mut().unwrap()
                    .update_settings(|prefs| prefs.sftp_double_click_behavior = "open".into())
                    .unwrap();
            })
        });
        click(&mut ui, "sp-sftp-more");
        click(&mut ui, "sp-sftp-download-sel");
        until(&mut ui, "local file save dialog", |_| app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| Some(to.join("notes.txt")));
        until(&mut ui, "download bytes", |_| {
            std::fs::read(to.join("notes.txt")).is_ok_and(|b| b == b"sidebar source\n")
        });
        click(&mut ui, "sp-sftp-more");
        click(&mut ui, "sp-sftp-upload");
        assert!(app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && opts.multiple);
            Some(vec![from.join("upload.txt")])
        });
        until(&mut ui, "upload refresh", |ui| {
            ui.debug_bounds("sp-sftp-entry-upload.txt").is_some()
        });
        assert_eq!(
            std::fs::read(home.join("documents/upload.txt")).unwrap(),
            b"picked file\n"
        );
        std::fs::write(home.join("documents/added.txt"), b"outside change").unwrap();
        click(&mut ui, "sp-sftp-refresh");
        until(&mut ui, "real refresh", |ui| {
            ui.debug_bounds("sp-sftp-entry-added.txt").is_some()
        });
        // Cached entries can render before the new history index is confirmed.
        let confirmed = |ui: &mut VisualTestContext| ui.read(|cx| {
            shell.read(cx).sftp_state.sidebar.active_tab()
                .is_some_and(|tab| tab.listing_request.is_none())
        });
        let row = ui.debug_bounds("sftp-toolbar-path-row-sidebar").unwrap();
        assert_eq!(row.size.height, gpui_kit::px(28.));
        assert!(ui.debug_bounds("sp-sftp-parent").is_none());
        click(&mut ui, "sftp-back-sidebar");
        until(&mut ui, "back to parent", |ui| {
            confirmed(ui) && ui.debug_bounds("sp-sftp-entry-documents").is_some()
        });
        click(&mut ui, "sftp-fwd-sidebar");
        until(&mut ui, "forward to nested directory", |ui| {
            confirmed(ui) && ui.debug_bounds("sp-sftp-entry-added.txt").is_some()
        });
        click(&mut ui, "sftp-bc-home-sidebar");
        until(&mut ui, "home breadcrumb returns to parent", |ui| {
            confirmed(ui) && ui.debug_bounds("sp-sftp-entry-documents").is_some()
        });
        // Double-click the padding, outside the clickable ancestor chips.
        let path = ui.debug_bounds("sftp-breadcrumb-sidebar").unwrap();
        double_at(&mut ui, gpui_kit::point(path.right() - gpui_kit::px(2.), path.center().y));
        ui.run_until_parked();
        ui.simulate_keystrokes("d o c");
        until(&mut ui, "sidebar folder suggestion", |ui| {
            ui.debug_bounds("sftp-path-choice-sidebar-0").is_some()
        });
        let field = ui.debug_bounds("sftp-path-edit-sidebar").unwrap();
        let choices = ui.debug_bounds("sftp-path-suggestions-sidebar").unwrap();
        assert_eq!(field.size.height, gpui_kit::px(20.));
        assert_eq!(choices.top() - field.bottom(), gpui_kit::px(4.));
        click(&mut ui, "sftp-path-choice-sidebar-0");
        until(&mut ui, "sidebar suggestion opens directory", |ui| {
            confirmed(ui) && ui.debug_bounds("sp-sftp-entry-added.txt").is_some()
        });
        click(&mut ui, "sftp-back-sidebar");
        until(&mut ui, "back from completed path", |ui| {
            confirmed(ui) && ui.debug_bounds("sp-sftp-entry-documents").is_some()
        });
        click(&mut ui, "terminal-toolbar-Sftp");
        until(&mut ui, "sidebar close", |ui| {
            ui.debug_bounds("sp-sftp-entry-documents").is_none()
        });
        click(&mut ui, "terminal-toolbar-Sftp");
        until(&mut ui, "sidebar reopen", |ui| {
            ui.debug_bounds("sp-sftp-entry-documents").is_some()
        });
        double(&mut ui, "sp-sftp-entry-documents");
        until(&mut ui, "reopen nested folder", |ui| {
            ui.debug_bounds("sp-sftp-entry-notes.txt").is_some()
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
            })
        });
        until(&mut ui, "second local terminal", |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
        });
        if !ui.update(|_, cx| {
            shell.read(cx).side_panel_state.open
                && shell
                    .read(cx)
                    .side_panel_state
                    .has_tool(SidePanelTool::Sftp)
        }) {
            click(&mut ui, "terminal-toolbar-Sftp");
        }
        until(&mut ui, "independent home for second terminal", |ui| {
            ui.debug_bounds("sp-sftp-entry-documents").is_some()
        });
        assert!(ui.debug_bounds("sp-sftp-entry-notes.txt").is_none());
        click(&mut ui, "work-tab-tab-local-2");
        until(
            &mut ui,
            "original terminal retains its nested directory",
            |ui| ui.debug_bounds("sp-sftp-entry-notes.txt").is_some(),
        );
        double(&mut ui, "sp-sftp-entry-notes.txt");
        until(&mut ui, "read real editor content", |ui| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .editor_state
                    .modal
                    .as_ref()
                    .is_some_and(|m| m.content == "sidebar source\n")
            })
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab("tab-local-3", cx)));
        app.quit();
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires the isolated SSH fixture"]
    fn native_ssh_sidebar_reuses_interactive_password_and_releases_files() {
        use netcatty_domain::models::{Host, HostAuthMethod};
        use netcatty_transport::sftp::ActiveFileProtocol;
        let force_scp = std::env::var("NETCATTY_SSH_TEST_FILE_PROTOCOL").is_ok_and(|value| value == "scp");
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let host = Host {
                    id: "interactive-host".into(),
                    protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                        netcatty_domain::models::BuiltInHostProtocol::Ssh,
                    )),
                    hostname: "127.0.0.1".into(),
                    label: "SFTP interactive test".into(),
                    port: Some(std::env::var("NETCATTY_SSH_TEST_PORT").ok().and_then(|port|port.parse().ok()).unwrap_or(22222)),
                    username: "testuser".into(),
                    auth_method: Some(HostAuthMethod::Password),
                    auth_policy_version: Some(1),
                    sftp_encoding: Some(SftpFilenameEncoding::Utf8),
                    sftp_file_protocol: force_scp.then_some(netcatty_domain::models::SftpFileProtocol::Scp),
                    ..Default::default()
                };
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .upsert_host(host.clone())
                    .unwrap();
                s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
            })
        });
        let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        until(&mut ui, "host key", |ui| {
            ui.debug_bounds(add_key)
                .is_some()
        });
        click(&mut ui, add_key);
        until(&mut ui, "password prompt", |ui| {
            ui.debug_bounds("connection-password-input").is_some()
        });
        click(&mut ui, "connection-password-input");
        ui.simulate_input(&std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap());
        click(&mut ui, "connection-auth-continue");
        until(&mut ui, "interactive SSH login", |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
        });
        ui.update(|_, cx| {
            let shell = shell.read(cx);
            let id = shell.workspace_controller.focused_session_id(&shell.active_tab_id, cx).unwrap();
            let host = shell.resolved_session_host(&shell.active_tab_id, "interactive-host").unwrap();
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
            let mut requested = shell.sftp_ssh_config(&entry, &shell.active_tab_id).unwrap();
            requested.password = Some("changed after login".into());
            shell.workspace_controller.sessions.apply_session_logins_for_files(&id, &mut requested);
            assert_eq!(requested.password.as_deref(), Some("changed after login"));
            let conn = shell.workspace_controller.sessions.get_ssh_connection(&id).unwrap();
            let known = shell.workspace_controller.sessions.host_key_store().records_for_reuse();
            assert!(!conn.can_reuse_for(&requested, &known, netcatty_transport::ssh::pool::ReuseKind::Channel));
        });
        click(&mut ui, "terminal-toolbar-Sftp");
        until(&mut ui, "real SSH home", |ui| {
            ui.debug_bounds("sp-sftp-entry-sftp-fixtures").is_some()
        });
        ui.read(|cx| {
            let s = shell.read(cx);
            let (id, path) = s.sidebar_location(cx).expect("paired remote directory");
            assert_eq!(s.sidebar_files.active.as_deref(), Some(id));
            assert_eq!(path, s.sidebar_files.tabs[id].folder);
        });
        // Global history opens a remote destination on the terminal's file panel.
        let sample = root.path().join("transfer-target-smoke");
        std::fs::write(&sample,b"verified folder target").unwrap();
        let (ctrl, rt, key, home) = ui.update(|_, cx| {
            let s = shell.read(cx);
            let tab = &s.sidebar_files.tabs[s.sidebar_files.active.as_ref().unwrap()];
            assert_eq!(
                s.sftp_controller.active_protocol(&tab.key),
                Some(if force_scp { ActiveFileProtocol::Scp } else { ActiveFileProtocol::Sftp }),
            );
            (s.sftp_controller.clone(), TokioRuntime::handle(cx), tab.key.clone(), tab.folder.clone())
        });
        encoding_tests::verify_remote_encoding(&shell, &mut ui, &key, &home, &ctrl);
        let uploaded = format!("{}/sftp-fixtures/transfer-target-{}",home.trim_end_matches('/'),uuid::Uuid::new_v4());
        rt.block_on(ctrl.transfer_file("remote-reveal".into(), LOCAL_FS_KEY, &key,
            sample.to_str().unwrap(), &uploaded, "Local", "SFTP interactive test", None)).unwrap();
        click(&mut ui,"top-tabs-transfers");
        until(&mut ui,"real transfer in history",|ui|ui.debug_bounds("tc-open-remote-reveal").is_some());
        click(&mut ui,"tc-open-remote-reveal");
        until(&mut ui,"opened actual remote target directory",|ui|ui.debug_bounds("sp-sftp-entry-hello.txt").is_some());
        rt.block_on(ctrl.session(&key).unwrap().delete(&uploaded,false)).unwrap();
        click(&mut ui,"top-tabs-transfers");
        let (key, ctrl) = ui.update(|_, cx| {
            let s = shell.read(cx);
            let tab = &s.sidebar_files.tabs[s.sidebar_files.active.as_ref().unwrap()];
            (tab.key.clone(), s.sftp_controller.clone())
        });
        interactions::ssh_tree_drop_and_remote_editor(&root, &app, &shell, &mut ui, &key, &home, &ctrl);
        let active_key = |ui: &mut VisualTestContext| ui.update(|_, cx| {
            let s = shell.read(cx);
            s.sidebar_files.active.as_ref().and_then(|id| s.sidebar_files.tabs.get(id)).map(|tab| tab.key.clone())
        });
        let key = active_key(&mut ui).unwrap();
        click(&mut ui, "sp-sftp-entry-hello.txt");
        click(&mut ui, "sp-sftp-more");
        click(&mut ui, "sp-sftp-download-sel");
        until(&mut ui, "SSH file save dialog", |_| app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| Some(root.path().join("hello.txt")));
        until(&mut ui, "download from authenticated session", |_| {
            std::fs::read(root.path().join("hello.txt"))
                .is_ok_and(|bytes| bytes == b"Hello from netcatty-gpui-test-host\nLine 2\n")
        });
        // Leave a native destination chooser open while its source session ends.
        let late = root.path().join("after-disconnect");
        std::fs::create_dir(&late).unwrap();
        click(&mut ui, "sp-sftp-more");
        click(&mut ui, "sp-sftp-download-sel");
        until(&mut ui, "second SSH file save dialog", |_| app.did_prompt_for_new_path());
        ui.update(|_, cx| {
            let s = shell.read(cx);
            let id = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            s.workspace_controller
                .sessions
                .get_session(&id)
                .unwrap()
                .read(cx)
                .sink
                .send_bytes(bytes::Bytes::from_static(b"exit 0\r"));
        });
        until(&mut ui, "remote disconnected", |ui| {
            ui.debug_bounds("terminal-disconnected-notice").is_some() && ctrl.session(&key).is_err()
        });
        app.simulate_new_path_selection(|_| Some(late.join("hello.txt")));
        ui.run_until_parked();
        assert!(!late.join("hello.txt").exists());
        // The disconnected strip also renders while the connection is settling.
        // Wait for Enter to be enabled before testing click-to-focus and retry.
        until(&mut ui, "terminal ready for manual reconnect", |ui| {
            ui.debug_bounds("terminal-disconnected-enter-hint").is_some()
        });
        ui.cx.background_executor.advance_clock(Duration::from_secs(12));
        interactions::dismiss_notices(&mut ui);
        let bounds = ui.debug_bounds("terminal-disconnected-notice").unwrap();
        let grid = ui.debug_bounds("terminal-file-drop-target").unwrap();
        let center = ui.debug_bounds("global-sftp-transfer-center");
        click(&mut ui, "terminal-disconnected-notice");
        ui.update(|w,cx| {
            let s=shell.read(cx);
            let ws=s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
            let ws=ws.read(cx);
            let view=ws.panes[&ws.focused_session_id].read(cx);
            assert!(view.focus_handle.is_focused(w), "notice should focus terminal: {bounds:?} grid={grid:?} transfers={center:?} shell_focus={} modal={} popover={} locked={} notices={}", s.focus_handle.is_focused(w), s.sftp_state.active_modal.is_some(), s.sftp_state.active_popover.is_some(), s.app_locked, crate::chrome::overlays::ToastHub::global().snapshot().len());
        });
        ui.simulate_keystrokes("enter");
        let connected = |ui: &mut VisualTestContext| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|session| session.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        });
        until(&mut ui, "prompt or new SSH transport", |ui| {
            ui.debug_bounds("connection-password-input").is_some() || connected(ui)
        });
        if ui.debug_bounds("connection-password-input").is_some() {
            click(&mut ui, "connection-password-input");
            ui.simulate_input(&std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap());
            click(&mut ui, "connection-auth-continue");
        }
        until(&mut ui, "terminal authenticated after manual reconnect", connected);
        until(&mut ui, "reconnected sidebar restores remote directory", |ui| {
            ui.debug_bounds("sp-sftp-entry-hello.txt").is_some()
                && ui.read(|cx| {
                    let s = shell.read(cx);
                    s.sidebar_files.active.as_ref().and_then(|id| s.sidebar_files.tabs.get(id))
                        .is_some_and(|tab| tab.attached && !tab.opened_offline && ctrl.session(&tab.key).is_ok())
                })
        });
        assert_ne!(active_key(&mut ui).unwrap(), key, "reused disconnected browser identity");
        let key = active_key(&mut ui).unwrap();
        // Closing the dock must keep a live external draft. Explicitly closing
        // its terminal then removes the watcher and only its own temporary file.
        let remote = format!("{}/sftp-fixtures/hello.txt", home.trim_end_matches('/'));
        let draft = rt.block_on(ctrl.prepare_external_edit(
            &key, &remote, &root.path().join("Netcatty"),
        )).unwrap();
        let events = ctrl.watch_external_edit(&draft).unwrap().unwrap();
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.sync_sidebar_files(cx);
            assert!(s.sidebar_files.tabs.values().any(|tab| tab.key == key && tab.attached));
            assert!(ctrl.has_external_edit_for_session(&key));
            assert!(ctrl.session(&key).is_ok() && !events.is_closed());
            assert!(draft.exists());
        }));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let id = s.active_tab_id.clone();
                assert!(s.workspace_controller.get_workspace(&id).is_some());
                s.close_tab(&id, cx);
                assert!(s.workspace_controller.get_workspace(&id).is_none());
                assert!(ctrl.session(&key).is_err(), "closed sidebar endpoint survived pruning");
                cx.notify();
            })
        });
        until(&mut ui, "release closed SSH sidebar", |_| {
            ctrl.session(&key).is_err() && events.is_closed() && !draft.exists()
        });
        assert!(!ctrl.has_external_edit_for_session(&key));
        app.quit();
    }
}
