use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use std::time::{Duration, Instant};

#[track_caller]
fn until(ui: &mut VisualTestContext, mut test: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(10));
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            test(cx)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "directory picker did not settle");
        std::thread::sleep(Duration::from_millis(12));
    }
}
#[cfg(windows)]
#[::core::prelude::v1::test]
#[ignore = "requires Windows ConPTY, Windows PowerShell and Git for Windows"]
fn windows_conpty_compose_directory_across_reconnect() {
    use netcatty_terminal::{SessionStatus, format_directory_chip_label};
    let root = tempfile::tempdir().unwrap();
    for (folder, branch) in [("A one", "branch-a"), ("B", "branch-b")] {
        let repo = root.path().join(folder);
        std::fs::create_dir_all(repo.join(format!("only-{branch}"))).unwrap();
        assert!(std::process::Command::new("git.exe")
            .current_dir(repo).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "NUL")
            .args(["init", "--template=", "-b", branch]).status().unwrap().success());
    }
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"conpty", "label":"Compose", "protocol":"local", "hostname":"localhost",
        "localShell":"cmd.exe", "localShellArgs":["/d", "/q"], "localStartDir":root.path(),
        "environmentVariables":[{"name":"PROMPT","value":"$P$G"}]
    })).unwrap()).unwrap();
    drop(vault);
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let (id, session) = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.activate_vault_host("conpty".into(), w, cx);
        let id = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        let session = s.workspace_controller.sessions.get_session(&id).unwrap();
        session.update(cx, |s, cx| {
            s.compose.open = true;
            s.compose.context_chips_enabled = true;
            cx.notify();
        });
        (id, session)
    }));
    let mut failures = Vec::new();
    for (folder, branch) in [("A one", "branch-a"), ("", ""), ("B", "branch-b")] {
        if folder.is_empty() {
            let before = ui.read(|cx| session.read(cx).connection_attempt);
            assert!(ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.workspace_controller.sessions.reconnect_session(&id, cx)
            })));
            assert_ne!(ui.read(|cx| session.read(cx).connection_attempt), before);
        }
        until(&mut ui, |cx| session.read(cx).status == SessionStatus::Connected);
        // Split the marker so echoed input cannot satisfy the output barrier.
        let marker = format!("READY-{branch}-END");
        let command = if folder.is_empty() {
            "echo READY--E^ND\r".to_owned()
        } else {
            format!(r#"cd /d "{folder}" && %SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive -Command "[Console]::Write([char]27 + ']7;' + ([uri]([Environment]::CurrentDirectory)).AbsoluteUri + [char]7); Write-Output ('READY-' + '{branch}-END')""#) + "\r"
        };
        ui.update(|_, cx| session.update(cx, |s, cx| {
            s.send_input_local_only(bytes::Bytes::from(command), cx);
        }));
        until(&mut ui, |cx| session.read(cx).engine.screen_snapshot_text(50).contains(marker.as_str()));
        // Opening the picker clears entries and refreshes Git. Check the reconnect first.
        if folder.is_empty() {
            ui.read(|cx| {
                let s = session.read(cx);
                let c = &s.compose;
                if [&s.cwd, &c.last_confirmed_cwd, &c.directories_cwd, &c.context_worktree]
                    .iter().any(|path| path.as_deref().is_some_and(|p| p.contains("A one")))
                    || c.directory_entries.iter().any(|e| e.name == "only-branch-a")
                    || c.git_branch.as_deref() == Some("branch-a")
                {
                    failures.push("old A context survived reconnect before picker refresh".to_owned());
                }
            });
        }
        let clickable = ui.debug_bounds("compose-directory-chip").is_some()
            && ui.read(|cx| !session.read(cx).compose.context_write_pending);
        if clickable {
            click(&mut ui, "compose-directory-chip");
            until(&mut ui, |cx| !session.read(cx).compose.directory_loading);
        } else {
            failures.push(format!("{marker}: directory chip absent or busy; picker not exercised"));
        }
        let picker = ui.debug_bounds("compose-directory-picker").is_some();
        if clickable && !picker {
            failures.push(format!("{marker}: directory chip did not open picker"));
        }
        let git_chip = ui.debug_bounds("compose-git-branch").is_some();
        ui.read(|cx| {
            let s = session.read(cx);
            let c = &s.compose;
            let cwd = s.cwd.as_deref().or(c.last_confirmed_cwd.as_deref());
            let label = format_directory_chip_label(cwd, c.cwd_home.as_deref());
            let entries: Vec<_> = c.directory_entries.iter().map(|e| e.name.as_str()).collect();
            let expected = (!folder.is_empty()).then_some(branch);
            let label_ok = if folder.is_empty() {
                !label.contains("A one") && !c.last_confirmed_cwd.as_deref().is_some_and(|p| p.contains("A one"))
            } else {
                label.replace('\\', "/").ends_with(&format!("/{folder}"))
            };
            let entries_ok = ["branch-a", "branch-b"].iter().all(|&name| {
                entries.contains(&format!("only-{name}").as_str()) == (Some(name) == expected)
            });
            let git_ok = c.git_branch.as_deref() == expected && git_chip == expected.is_some();
            if !(label_ok && entries_ok && git_ok) {
                failures.push(format!("{marker}: label={label:?}, picker={picker} {entries:?} {:?}, git={git_chip} {:?}", c.directory_error, c.git_branch));
            }
        });
        if clickable && picker { click(&mut ui, "compose-directory-chip"); }
    }
    app.quit();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[::core::prelude::v1::test]
fn searchable_directory_picker_scrolls_large_listing_and_changes_real_shell() {
    let root = std::env::temp_dir().join(format!("netcatty-directory-ui-{}", uuid::Uuid::new_v4()));
    let home = root.join("folders");
    std::fs::create_dir_all(&home).unwrap();
    for i in 1..=235 {
        std::fs::create_dir(home.join(format!("folder{i}"))).unwrap();
    }
    std::fs::create_dir(home.join(".dot-folder")).unwrap();
    std::fs::create_dir(home.join("zz-control\nname")).unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"picker","label":"directory picker","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-c","export ENV=/dev/null PS1='fixture$ '; exec /bin/sh -i"],"localStartDir":home})).unwrap()).unwrap();
    let (test, shell, mut ui) = window(&root);
    let session = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("picker".into(), w, cx);
            let id = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            let session = s.workspace_controller.sessions.get_session(&id).unwrap();
            session.update(cx, |s, cx| {
                s.compose.open = true;
                cx.notify();
            });
            session
        })
    });
    until(&mut ui, |cx| {
        session.read(cx).compose.cwd_home.is_some() && session.read(cx).engine.idle_prompt_visible()
    });
    click(&mut ui, "compose-directory-chip");
    until(&mut ui, |cx| {
        session.read(cx).compose.directory_entries.len() == 237
    });
    assert_eq!(
        ui.debug_bounds("compose-directory-picker")
            .unwrap()
            .size
            .width,
        px(360.)
    );
    assert_eq!(
        ui.debug_bounds("compose-directory-row-1")
            .unwrap()
            .size
            .height,
        px(32.)
    );
    assert!(ui.debug_bounds("compose-directory-row-220").is_none());
    click(&mut ui, "compose-directory-chip");
    assert!(
        ui.debug_bounds("compose-directory-picker").is_none(),
        "second chip click should close"
    );
    click(&mut ui, "compose-directory-chip");
    until(&mut ui, |cx| {
        session.read(cx).compose.directory_entries.len() == 237
            && !session.read(cx).compose.directory_loading
    });
    let field = ui.update(|_, cx| {
        let s = shell.read(cx);
        let ws = s
            .workspace_controller
            .get_workspace(&s.active_tab_id)
            .unwrap();
        let ws = ws.read(cx);
        ws.panes[&ws.focused_session_id]
            .read(cx)
            .directory_search_field()
            .unwrap()
    });
    let bounds = ui.debug_bounds("compose-directory-search").unwrap();
    ui.update(|w, cx| {
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.compose_text(None, "folder1", Some(7..7), cx);
        assert!(ime.marked_text_range(cx).is_some());
    });
    ui.simulate_keystrokes("down enter");
    assert!(ui.debug_bounds("compose-directory-picker").is_some());
    assert!(!ui.update(|_, cx| session.read(cx).compose.context_write_pending));
    ui.update(|w, cx| {
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.commit_text("", cx);
        field.update(cx, |s, cx| s.set_value("", w, cx));
        w.render_frame(cx);
    });
    for _ in 0..12 {
        ui.simulate_keystrokes("down");
    }
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("compose-directory-row-13").is_some());
    ui.simulate_keystrokes("enter");
    until(&mut ui, |cx| {
        session
            .read(cx)
            .cwd
            .as_ref()
            .is_some_and(|p| p.ends_with("/folder13"))
    });
    assert!(ui.debug_bounds("compose-directory-picker").is_none());
    // Enter on an empty list does not select the parent until an arrow explicitly selects it.
    click(&mut ui, "compose-directory-chip");
    until(&mut ui, |cx| !session.read(cx).compose.directory_loading);
    ui.simulate_keystrokes("enter");
    assert!(ui.debug_bounds("compose-directory-picker").is_some());
    ui.simulate_keystrokes("up enter");
    until(&mut ui, |cx| {
        session
            .read(cx)
            .cwd
            .as_ref()
            .is_some_and(|p| p.ends_with("/folders"))
    });
    click(&mut ui, "compose-directory-chip");
    until(&mut ui, |cx| {
        session.read(cx).compose.directory_entries.len() == 237
    });
    ui.simulate_input("zz-control");
    assert!(ui.debug_bounds("compose-directory-row-1").is_some());
    click(&mut ui, "compose-directory-row-1");
    ui.update(|w,cx| {
        w.render_frame(cx);
        let state = session.read(cx);
        assert_eq!(state.compose.directory_error, Some("terminal.directory.unsupportedPath"));
        assert!(!state.compose.context_write_pending);
        assert!(state.cwd.as_ref().unwrap().ends_with("/folders"));
    });
    click(&mut ui, "compose-directory-chip");
    click(&mut ui, "compose-directory-chip");
    until(&mut ui, |cx| session.read(cx).compose.directory_entries.len() == 237);
    ui.simulate_input(".dot");
    assert!(ui.debug_bounds("compose-directory-row-1").is_none());
    click(&mut ui, "compose-directory-hidden");
    assert!(ui.debug_bounds("compose-directory-row-1").is_some());
    click(&mut ui, "compose-directory-row-1");
    until(&mut ui, |cx| {
        session
            .read(cx)
            .cwd
            .as_ref()
            .is_some_and(|p| p.ends_with("/.dot-folder"))
    });
    ui.simulate_input("preserved draft");
    assert_eq!(
        ui.update(|_, cx| session.read(cx).compose.draft.clone()),
        "preserved draft"
    );
    test.quit();
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn branch_picker_anchors_to_chip_searches_scrolls_and_switches_a_real_worktree() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let profile = tempfile::tempdir().unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(path)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8_lossy(&result.stdout).trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    git(&["commit", "--allow-empty", "-m", "fixture"]);
    let head = git(&["rev-parse", "HEAD"]);
    let refs = (0..85)
        .map(|i| format!("create refs/heads/topic-{i:02} {head}\n"))
        .collect::<String>();
    let mut update = Command::new("git")
        .current_dir(path)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    update
        .stdin
        .take()
        .unwrap()
        .write_all(refs.as_bytes())
        .unwrap();
    assert!(update.wait().unwrap().success());
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"branch-window","label":"branch window","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-c","export ENV=/dev/null PS1='fixture$ '; exec /bin/sh -i"],"localStartDir":path})).unwrap()).unwrap();
    let (app, shell, mut ui) = window(profile.path());
    let session = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("branch-window".into(), w, cx);
            let id = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            let session = s.workspace_controller.sessions.get_session(&id).unwrap();
            session.update(cx, |s, cx| {
                s.compose.open = true;
                cx.notify();
            });
            session
        })
    });
    until(&mut ui, |cx| {
        let s = session.read(cx);
        s.compose.git_branch.as_deref() == Some("main") && s.engine.idle_prompt_visible()
    });
    ui.read(|cx| assert!(session.read(cx).compose.git_branches.is_empty()));
    click(&mut ui, "compose-git-branch");
    until(&mut ui, |cx| {
        session.read(cx).compose.git_branches.len() == 86 && !session.read(cx).compose.git_branch_list_loading
    });
    let chip = ui.debug_bounds("compose-git-branch").unwrap();
    let popup = ui.debug_bounds("compose-branch-picker").unwrap();
    assert_eq!(popup.size.width, px(360.));
    assert!((f32::from(popup.left() - chip.left())).abs() <= 1.);
    assert!(
        (f32::from(chip.top() - popup.bottom()) - 6.).abs() <= 1.,
        "chip {chip:?} popup {popup:?}"
    );
    assert_eq!(
        ui.debug_bounds("compose-branch-row-0").unwrap().size.height,
        px(32.)
    );
    assert!(ui.debug_bounds("compose-branch-row-83").is_none());
    for _ in 0..83 {
        ui.simulate_keystrokes("down");
    }
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("compose-branch-row-83").is_some());
    click(&mut ui, "compose-git-branch");
    assert!(ui.debug_bounds("compose-branch-picker").is_none());
    click(&mut ui, "compose-manage-snippets");
    let manage = ui.debug_bounds("compose-manage-snippets").unwrap();
    let manager = ui.debug_bounds("quick-manager").unwrap();
    assert_eq!(manager.size.width, px(288.));
    assert!((f32::from(manager.right() - manage.right())).abs() <= 1.);
    assert!((f32::from(manage.top() - manager.bottom()) - 6.).abs() <= 1.);
    click(&mut ui, "compose-manage-snippets");
    assert!(ui.debug_bounds("quick-manager").is_none());
    click(&mut ui, "compose-git-branch");
    until(&mut ui, |cx| {
        !session.read(cx).compose.git_branch_list_loading
    });
    ui.simulate_input("topic-84");
    ui.simulate_keystrokes("enter");
    until(&mut ui, |_| {
        git(&["branch", "--show-current"]) == "topic-84"
    });
    ui.run_until_parked();
    assert!(ui.debug_bounds("compose-branch-picker").is_none());
    let long_name = format!("feature/{}", "wide-name-".repeat(12));
    git(&["checkout", "-b", &long_name]);
    ui.update(|_, cx| session.update(cx, |s, cx| s.refresh_compose_context(false, cx)));
    until(&mut ui, |cx| {
        session.read(cx).compose.git_branch.as_deref() == Some(long_name.as_str())
    });
    ui.update(|w, cx| {
        w.resize(size(px(486.), px(680.)));
        w.render_frame(cx);
    });
    ui.run_until_parked();
    let bar = ui.debug_bounds("compose-resize-handle").unwrap();
    let dir = ui.debug_bounds("compose-directory-chip").unwrap();
    let branch = ui.debug_bounds("compose-git-branch").unwrap();
    let changes = ui.debug_bounds("compose-git-changes").unwrap();
    let manager = ui.debug_bounds("compose-manage-snippets").unwrap();
    assert!(
        dir.right() <= branch.left()
            && branch.right() <= changes.left()
            && changes.right() <= manager.left(),
        "dir {dir:?} branch {branch:?} changes {changes:?} manager {manager:?}"
    );
    assert!(
        manager.right() <= bar.right()
            && branch.size.width <= (bar.size.width - px(16.)) * 0.35 + px(1.)
    );
    // Once the original checkout is detached, the chip must describe a commit rather than a branch.
    git(&["checkout", "--detach", &head]);
    ui.update(|_, cx| session.update(cx, |s, cx| s.refresh_compose_context(false, cx)));
    until(&mut ui, |cx| session.read(cx).compose.git_detached);
    assert_eq!(
        ui.read(|cx| session.read(cx).compose.git_branch.clone()),
        Some(git(&["rev-parse", "--short", "HEAD"]))
    );
    // A different application can edit this worktree while the shell is idle.
    // No terminal input, output or manual refresh should be needed.
    let pane = ui.read(|cx| {
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let ws = ws.read(cx);
        ws.panes[&ws.focused_session_id].clone()
    });
    until(&mut ui, |cx| pane.read(cx).changes_poll_is_current(cx));
    let changed_count = |ui: &mut VisualTestContext| ui.read(|cx| session.read(cx).compose.git_dirty_count);
    assert_eq!(changed_count(&mut ui), 0);
    std::fs::write(path.join("outside-first.txt"), "one").unwrap();
    ui.cx.background_executor.advance_clock(Duration::from_secs(10));
    until(&mut ui, |cx| session.read(cx).compose.git_dirty_count == 1);
    ui.simulate_visibility_change(gpui_kit::WindowVisibility::Hidden);
    ui.run_until_parked();
    std::fs::write(path.join("outside-second.txt"), "two").unwrap();
    ui.cx.background_executor.advance_clock(Duration::from_secs(30));
    ui.run_until_parked();
    assert_eq!(changed_count(&mut ui), 1);
    ui.simulate_visibility_change(gpui_kit::WindowVisibility::Visible);
    until(&mut ui, |cx| session.read(cx).compose.git_dirty_count == 2);
    click(&mut ui, "compose-git-branch");
    until(&mut ui, |cx| !session.read(cx).compose.git_branch_list_loading);
    ui.simulate_input("topic-33");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("compose-branch-delete-topic-33").is_some());
    assert!(ui.update(|w, cx| {
        let field = pane.read(cx).directory_search_field().unwrap();
        field.read(cx).focus_handle(cx).is_focused(w)
    }), "branch filter lost focus after typing");
    ui.simulate_keystrokes("tab");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(pane.read(cx).branch_delete_focus().unwrap().is_focused(w), "Tab must focus the selected branch's delete button");
    });
    let space = gpui_kit::Keystroke::parse("space").unwrap();
    ui.simulate_event(gpui_kit::KeyDownEvent { keystroke: space.clone(), is_held: false, prefer_character_input: false });
    ui.simulate_event(gpui_kit::KeyUpEvent { keystroke: space });

    until(&mut ui, |cx| session.read(cx).compose.staged_branch.is_some());
    assert!(ui.read(|cx| session.read(cx).compose.draft.contains("topic-33")));
    assert_eq!(git(&["branch", "--list", "topic-33"]).trim(), "topic-33");
    app.quit();
}
