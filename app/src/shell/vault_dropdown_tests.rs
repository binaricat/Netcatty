use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use crate::chrome::vault::import_dialog::ImportStage;

fn import_frame(ui: &mut VisualTestContext) {
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.simulate_next_frame(cx);
    });
    ui.run_until_parked();
}

fn finish_import(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.run_until_parked();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while ui.read(|cx| shell.read(cx).vault_import_request.is_some()) {
        assert!(std::time::Instant::now() < until);
        import_frame(ui);
    }
    ui.update(|w, cx| w.render_frame(cx));
}

fn close_import_panel(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    for toast in crate::chrome::overlays::ToastHub::global().snapshot() {
        crate::chrome::overlays::ToastHub::global().dismiss(&toast.id);
    }
    ui.update(|w, cx| w.render_frame(cx));
    click(ui, "vault-import-progress-close");
    assert!(ui.read(|cx| shell.read(cx).vault_import_progress.is_none()));
}

fn retry_failed_import(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_modal, None);
        assert!(matches!(&s.vault_import_progress.as_ref().unwrap().stage,
            ImportStage::Failed(message) if !message.is_empty()));
    });
    close_import_panel(ui, shell);
    click(ui, "vault-new-host-chevron");
    click(ui, "new-host-menu-import");
}

#[::core::prelude::v1::test]
fn vault_import_cancel_save_failure_and_retry_preserve_the_baseline() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(VAULT_TAB_ID.into(), w, cx);
        s.vault_runtime.as_mut().unwrap().import_from_str(
            netcatty_domain::importers::ImportFormat::Csv,
            "Groups,Label,Hostname,Username,Port\nold,Keep,keep.invalid,root,22\n",
        ).unwrap();
        s.refresh_named_rows();
    }));
    let csv = profile.path().join("batch.csv");
    std::fs::write(&csv, "Groups,Label,Hostname,Username,Port\nnew,Test,test.invalid,root,22\n").unwrap();
    let vault = profile.path().join("vault.json");
    let before = std::fs::read(&vault).unwrap();
    let baseline = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().payload().clone());
    for attempt in ["cancel", "rollback", "complete"] {
        click(&mut ui, "vault-new-host-chevron");
        click(&mut ui, "new-host-menu-import");
        click(&mut ui, "vault-import-format-csv");
        app.simulate_path_prompt_response(|_| Some(vec![csv.clone()]));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let s = shell.read(cx);
            let p = s.vault_import_progress.as_ref().unwrap();
            assert_eq!(p.stage, ImportStage::Preparing);
            assert_eq!((p.percent, p.total, p.completed), (70, 1, 1));
            assert!(p.cancellable());
        });
        if attempt == "cancel" {
            click(&mut ui, "vault-import-progress-cancel");
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(500));
            import_frame(&mut ui);
            assert!(ui.read(|cx| shell.read(cx).vault_import_progress.is_none()));
        } else {
            if attempt == "rollback" {
                ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(101));
                ui.run_until_parked();
            } else {
                import_frame(&mut ui);
            }
            ui.read(|cx| {
                let s = shell.read(cx);
                let p = s.vault_import_progress.as_ref().unwrap();
                assert_eq!(p.stage, ImportStage::Saving);
                assert_eq!(p.percent, 85);
                assert!(!p.cancellable());
            });
            ui.update(|w, cx| w.render_frame(cx));
            click(&mut ui, "vault-import-progress-cancel");
            let lock = profile.path().join("vault.lock");
            if attempt == "rollback" {
                std::fs::remove_file(&lock).unwrap();
                std::fs::create_dir(&lock).unwrap();
            }
            finish_import(&mut ui, &shell);
            ui.read(|cx| {
                let s = shell.read(cx);
                let p = s.vault_import_progress.as_ref().unwrap();
                if attempt == "rollback" {
                    assert_eq!(p.percent, 85);
                    assert_eq!(p.stage, ImportStage::Failed(
                        crate::chrome::i18n::Messages::current(cx).text("vault.import.progress.persistFailed").into()
                    ));
                    std::fs::remove_dir(&lock).unwrap();
                } else {
                    assert_eq!(p.percent, 100);
                    assert_eq!(p.stage, ImportStage::Complete { imported: 1, skipped: 0, duplicates: 0 });
                }
            });
            close_import_panel(&mut ui, &shell);
        }
        if attempt != "complete" {
            assert_eq!(std::fs::read(&vault).unwrap(), before);
            ui.read(|cx| assert_eq!(shell.read(cx).vault_runtime.as_ref().unwrap().payload(), &baseline));
        }
    }
    let persisted = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    assert_eq!(persisted.payload().hosts.len(), 2);
    assert_eq!(persisted.payload().hosts[0].hostname, "keep.invalid");
    assert_eq!(persisted.payload().hosts[1].hostname, "test.invalid");
}

#[::core::prelude::v1::test]
fn vault_menus_follow_buttons_and_close_on_repeat_escape_and_outside_click() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        bind_global_keybindings(cx);
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.focus_handle.focus(w, cx);
        });
    });
    let buttons = [
        ("vault-view-mode-trigger", VaultDropdown::ViewMode, 128.),
        ("vault-tag-filter-trigger", VaultDropdown::TagFilter, 256.),
        ("vault-sort-trigger", VaultDropdown::Sort, 176.),
        ("vault-new-host-chevron", VaultDropdown::NewHost, 176.),
    ];
    let active = |ui: &mut VisualTestContext| ui.read(|cx| shell.read(cx).vault_dropdown);
    let layout = |ui: &mut VisualTestContext, id: &'static str, width: f32| {
        let popup = ui.debug_bounds("vault-dropdown-panel").unwrap();
        let button = ui.debug_bounds(id).unwrap();
        assert!(
            (popup.right() - button.right()).abs() <= px(1.),
            "{id}: {popup:?} {button:?}"
        );
        assert!(
            (popup.top() - button.bottom() - px(4.)).abs() <= px(1.),
            "{id}: {popup:?} {button:?}"
        );
        if id == "vault-new-host-chevron" {
            assert!(popup.size.width >= px(width));
            assert!(ui.debug_bounds("new-host-menu-export-ssh").is_some());
        } else {
            assert_eq!(popup.size.width, px(width));
        }
    };
    for (id, menu, width) in buttons {
        click(&mut ui, id);
        assert_eq!(active(&mut ui), Some(menu));
        layout(&mut ui, id, width);
        click(&mut ui, id);
        assert_eq!(active(&mut ui), None, "{id}");
    }
    click(&mut ui, buttons[0].0);
    click(&mut ui, buttons[1].0);
    assert_eq!(active(&mut ui), Some(VaultDropdown::TagFilter));
    ui.simulate_keystrokes("escape");
    assert_eq!(active(&mut ui), None);
    click(&mut ui, buttons[2].0);
    let outside = point(px(50.), px(660.));
    ui.simulate_event(MouseDownEvent {
        position: outside,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: outside,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    assert_eq!(active(&mut ui), None);
    click(&mut ui, "vault-new-host-main");
    assert!(ui.read(|cx| shell.read(cx).vault_aside.is_some()));
    ui.update(|w, cx| {
        w.resize(size(px(1320.), px(740.)));
        w.render_frame(cx);
    });
    ui.run_until_parked();
    for (id, menu, width) in &buttons[..3] {
        click(&mut ui, id);
        assert_eq!(active(&mut ui), Some(*menu));
        layout(&mut ui, id, *width);
        click(&mut ui, id);
        assert_eq!(active(&mut ui), None);
    }
}

#[::core::prelude::v1::test]
fn vault_tags_use_electron_unicode_order_and_search_whitespace() {
    use crate::chrome::vault::tag_filter::trim_tag_input;
    use netcatty_domain::models::Host;

    assert!(trim_tag_input(" \u{feff} ").is_empty());
    assert_eq!(trim_tag_input(" \u{85} "), "\u{85}");
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            for (id, tags) in [
                ("one", vec!["Ａ", "🚀", "发布", "Alpha", "Beta"]),
                ("two", vec!["🚀", "Alpha"]),
            ] {
                vault
                    .upsert_host(Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: format!("{id}.invalid"),
                        tags: tags.into_iter().map(str::to_owned).collect(),
                        ..Default::default()
                    })
                    .unwrap();
            }
            s.refresh_named_rows();
            assert_eq!(s.all_tags(), ["Alpha", "Beta", "发布", "🚀", "Ａ"]);
        });
    });
}

#[::core::prelude::v1::test]
fn vault_tags_filter_rename_merge_cancel_and_delete_across_hosts_on_disk() {
    use netcatty_domain::models::Host;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        bind_global_keybindings(cx);
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            for (id, tags) in [
                ("one", vec!["Alpha", "Beta", "Keep"]),
                ("two", vec!["Alpha"]),
            ] {
                vault
                    .upsert_host(Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: format!("{id}.invalid"),
                        tags: tags.into_iter().map(str::to_owned).collect(),
                        ..Default::default()
                    })
                    .unwrap();
            }
            s.refresh_named_rows();
            cx.notify();
        });
    });
    click(&mut ui, "vault-tag-filter-trigger");
    click(&mut ui, "vault-tags-search");
    ui.simulate_input("lPh");
    assert!(
        ui.debug_bounds("vault-tag-opt-Alpha").is_some(),
        "partial search keeps Alpha; current={:?}",
        ui.read(|cx| shell.read(cx).vault_tag_fields.as_ref().map(|f| f
            .search
            .read(cx)
            .value()
            .to_string()))
    );
    assert!(ui.debug_bounds("vault-tag-opt-Keep").is_none());
    ui.simulate_input("zz");
    assert!(ui.debug_bounds("vault-tags-no-matches").is_some());
    click(&mut ui, "vault-tag-filter-trigger");
    click(&mut ui, "vault-tag-filter-trigger");
    click(&mut ui, "vault-tag-opt-Alpha");
    assert!(ui.read(|cx| shell.read(cx).vault_selected_tags.contains("Alpha")));
    click(&mut ui, "vault-tag-edit-Alpha");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("discarded");
    ui.simulate_keystrokes("escape");
    assert!(ui.debug_bounds("vault-tag-edit-input").is_none());
    assert!(ui.read(|cx| shell.read(cx).all_tags().contains(&"Alpha".to_owned())));
    if ui.read(|cx| shell.read(cx).vault_dropdown.is_none()) {
        click(&mut ui, "vault-tag-filter-trigger");
    }
    assert!(
        ui.debug_bounds("vault-tag-opt-Alpha").is_some(),
        "original tag available after cancelling edit"
    );
    let mut other = VaultRuntime::open_in_dir(profile.path().to_owned(), true).unwrap();
    other
        .upsert_host(Host {
            id: "three".into(),
            label: "Another window".into(),
            hostname: "three.invalid".into(),
            tags: vec!["Alpha".into(), "Later".into()],
            ..Default::default()
        })
        .unwrap();
    click(&mut ui, "vault-tag-edit-Alpha");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("\u{feff}  Beta \u{feff}");
    ui.simulate_keystrokes("enter");
    let disk_tags = |id: &str| {
        VaultRuntime::open_in_dir(profile.path().to_owned(), true)
            .unwrap()
            .find_domain_host(id)
            .unwrap()
            .tags
            .clone()
    };
    assert_eq!(disk_tags("one"), ["Beta", "Keep"]);
    assert_eq!(disk_tags("two"), ["Beta"]);
    assert_eq!(disk_tags("three"), ["Beta", "Later"]);
    assert!(ui.read(|cx| shell.read(cx).vault_selected_tags.contains("Beta")));
    click(&mut ui, "vault-tag-delete-Beta");
    assert_eq!(disk_tags("one"), ["Keep"]);
    assert!(disk_tags("two").is_empty());
    assert_eq!(disk_tags("three"), ["Later"]);
    assert!(ui.read(|cx| shell.read(cx).vault_selected_tags.is_empty()));
    click(&mut ui, "vault-tag-delete-Keep");
    click(&mut ui, "vault-tag-delete-Later");
    assert!(ui.debug_bounds("vault-tags-empty").is_some());
}

#[::core::prelude::v1::test]
fn original_host_export_dialog_cancels_and_saves_csv_without_modifying_clipboard() {
    use netcatty_domain::models::Host;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(Host {
                    id: "saved".into(),
                    label: "Saved, host".into(),
                    hostname: "relay.invalid".into(),
                    username: "ops".into(),
                    ..Default::default()
                })
                .unwrap();
            s.refresh_named_rows();
            cx.write_to_clipboard(ClipboardItem::new_string("original clipboard".into()));
            cx.notify();
        })
    });
    let target = profile.path().join("chosen.csv");
    for selected in [None, Some(target.clone())] {
        click(&mut ui, "vault-new-host-chevron");
        click(&mut ui, "new-host-menu-export");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| selected.clone());
        ui.run_until_parked();
        if selected.is_none() {
            assert!(!target.exists());
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while !target.is_file() {
        ui.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let saved = std::fs::read_to_string(&target).unwrap();
    assert!(saved.starts_with("\u{feff}Groups,Label,Tags,Notes,Hostname/IP"));
    assert!(saved.contains("\"Saved, host\""));
    ui.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("original clipboard")
        )
    });
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn host_library_terminal_button_starts_two_independent_real_shells() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let mut store = SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    store
        .update_settings(|s| {
            let term = &mut s.terminal_settings;
            term.local_shell = "/bin/bash".into();
            term.local_shell_args = vec!["-c".into(), "echo $$ >> opened-shells".into()];
            term.local_start_dir = profile.path().to_string_lossy().into_owned();
        })
        .unwrap();
    let mut ids = std::collections::HashSet::new();
    for _ in 0..2 {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
        click(&mut ui, "vault-terminal-btn");
        let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
        assert!(id.starts_with("tab-local-"));
        assert!(ids.insert(id));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        ui.run_until_parked();
        let data =
            std::fs::read_to_string(profile.path().join("opened-shells")).unwrap_or_default();
        let children: std::collections::HashSet<_> =
            data.lines().filter_map(|s| s.parse::<u32>().ok()).collect();
        if children.len() == 2 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "both shells should actually start"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[::core::prelude::v1::test]
fn original_host_import_picker_obeys_cancel_and_error_then_loads_the_selected_csv() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            cx.write_to_clipboard(ClipboardItem::new_string("User clipboard".into()));
        })
    });
    let original_count = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .snapshot()
            .payload
            .hosts
            .len()
    });
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    let first = ui.debug_bounds("vault-import-format-putty").unwrap();
    let third = ui.debug_bounds("vault-import-format-csv").unwrap();
    let fourth = ui.debug_bounds("vault-import-format-rdp").unwrap();
    assert!(first.left() < third.left() && first.top() == third.top());
    assert!(fourth.top() > first.top() && first.left() == fourth.left());
    let path = profile.path().join("hosts.csv");
    for (i, chosen) in [None, Some(path.clone()), Some(path.clone())]
        .into_iter()
        .enumerate()
    {
        if i == 2 {
            std::fs::write(
                &path,
                include_bytes!(
                    "../../../crates/netcatty-domain/tests/fixtures/official-hosts-export.csv"
                ),
            )
            .unwrap();
        }
        click(&mut ui, "vault-import-format-csv");
        assert!(app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && !opts.directories && !opts.multiple);
            chosen.map(|path| vec![path])
        });
        finish_import(&mut ui, &shell);
        if i == 1 { retry_failed_import(&mut ui, &shell); }
        ui.read(|cx| {
            let s = shell.read(cx);
            let hosts = &s.vault_runtime.as_ref().unwrap().snapshot().payload.hosts;
            if i == 2 {
                assert_eq!(s.vault_modal, None);
                assert_eq!(hosts.len(), original_count + 6);
                let desktop = hosts.iter().find(|h| h.hostname == "rdp.invalid").unwrap();
                assert_eq!(desktop.os, "windows");
                assert_eq!(desktop.os_override.as_deref(), Some("windows"));
                assert_eq!(desktop.ssh_input_compatibility, Some(false));
                assert!(hosts
                    .iter()
                    .any(|h| h.label == "'=示例" && h.hostname == "commit.invalid"));
            } else {
                assert_eq!(s.vault_modal, Some(VaultModal::Import));
                assert_eq!(hosts.len(), original_count);
            }
        });
    }
    ui.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("User clipboard")
        )
    });
}

#[::core::prelude::v1::test]
fn import_folder_modes_skip_broken_profiles_but_allow_single_file_retry() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let before = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .snapshot()
            .payload
            .hosts
            .len()
    });
    let data = profile.path().join("picked");
    std::fs::create_dir_all(data.join("nested")).unwrap();
    std::fs::write(
        data.join("a.json"),
        r#"{"host":"first.invalid","name":"first","conection_type":100}"#,
    )
    .unwrap();
    std::fs::write(data.join("nested/b.JSON"), "invalid JSON").unwrap();
    std::fs::write(data.join("ignored.txt"), "invalid JSON").unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-securecrt");
    click(&mut ui, "vault-import-back");
    click(&mut ui, "vault-import-format-finalshell");
    click(&mut ui, "vault-import-option-file");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.directories && !opts.multiple);
        None
    });
    ui.run_until_parked();
    click(&mut ui, "vault-import-format-finalshell");
    click(&mut ui, "vault-import-option-file");
    app.simulate_path_prompt_response(|_| Some(vec![data.join("nested/b.JSON")]));
    finish_import(&mut ui, &shell);
    retry_failed_import(&mut ui, &shell);
    assert_eq!(ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().payload().hosts.len()), before);

    std::fs::write(
        data.join("nested/c.JSON"),
        r#"{"host":"first.invalid","name":"second","conection_type":100}"#,
    ).unwrap();
    click(&mut ui, "vault-import-format-finalshell");
    click(&mut ui, "vault-import-option-folder");
    app.simulate_path_prompt_response(|opts| {
        assert!(!opts.files && opts.directories && opts.multiple);
        Some(vec![data.clone()])
    });
    finish_import(&mut ui, &shell);
    ui.read(|cx| {
        let s = shell.read(cx);
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let hosts = &reopened.payload().hosts;
        assert_eq!(hosts.len(), before + 2);
        assert_eq!(hosts[before].group.as_deref(), Some("picked"));
        assert_eq!(hosts[before + 1].group.as_deref(), Some("picked/nested"));
        assert!(matches!(s.vault_import_progress.as_ref().unwrap().stage,
            ImportStage::Complete { imported: 2, skipped: 1, duplicates: 0 }));
    });
    assert!(crate::chrome::overlays::ToastHub::global().snapshot().last().unwrap()
        .message.contains("b.JSON:"));
}

#[::core::prelude::v1::test]
fn vault_import_securecrt_preserves_session_folders_labels_and_distinct_profiles() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let config = profile.path().join("Config");
    let sessions = config.join("Sessions");
    std::fs::create_dir_all(sessions.join("Prod/Web")).unwrap();
    let session = r#"S:"Hostname"=web.invalid
S:"Protocol Name"=SSH2
D:"[SSH2] Port"=000008ae"#;
    for name in ["Default.ini", "Prod/__FolderData__.INI", "ignored.xml", "Prod/Web/Main.prod.INI", "Copy.ini"] {
        std::fs::write(sessions.join(name), session).unwrap();
    }
    std::fs::write(sessions.join("Broken.ini"), r#"S:"Username"=operator"#).unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-securecrt");
    click(&mut ui, "vault-import-option-folder");
    app.simulate_path_prompt_response(|_| Some(vec![config]));
    finish_import(&mut ui, &shell);
    ui.read(|cx| {
        let s = shell.read(cx);
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let data = reopened.payload();
        assert_eq!(data.hosts.len(), 2);
        assert!(data.hosts.iter().all(|h| h.hostname == "web.invalid" && h.port == Some(2222)));
        assert_eq!(data.hosts[0].label, "Copy");
        assert_eq!(data.hosts[0].group, None);
        assert_eq!(data.hosts[1].label, "Main.prod");
        assert_eq!(data.hosts[1].group.as_deref(), Some("Prod/Web"));
        assert!(data.custom_groups.iter().any(|g| g == "Prod/Web"));
        assert!(matches!(s.vault_import_progress.as_ref().unwrap().stage,
            ImportStage::Complete { imported: 2, skipped: 1, duplicates: 0 }));
    });
    assert!(crate::chrome::overlays::ToastHub::global().snapshot().last().unwrap()
        .message.contains("Broken.ini: no importable SecureCRT session found."));
}

#[::core::prelude::v1::test]
fn selected_new_import_group_is_normalized_and_preserve_resets_on_next_open() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let data = dir.path().join("group.csv");
    std::fs::write(&data,"Groups,Label,Hostname/IP,Protocol,Port,Username,Tags\r\nA,One,box.invalid,ssh,22,ops,alpha\r\nB,Two,box.invalid,ssh,22,ops,beta\r\n").unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-destination");
    click(&mut ui, "vault-import-group-new");
    click(&mut ui, "vault-import-new-name");
    ui.simulate_input(" Ops / Day ");
    click(&mut ui, "vault-import-destination-done");
    click(&mut ui, "vault-import-format-csv");
    app.simulate_path_prompt_response(|_| Some(vec![data]));
    finish_import(&mut ui, &shell);
    let saved = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let found: Vec<_> = saved
        .snapshot()
        .payload
        .hosts
        .iter()
        .filter(|h| h.hostname == "box.invalid")
        .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].group.as_deref(), Some("Ops/Day"));
    assert_eq!(found[0].tags, ["alpha", "beta"]);
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    assert!(ui.read(|cx| shell.read(cx).import_destination.selected(cx).is_none()));
}

#[::core::prelude::v1::test]
fn selecting_and_unmanaging_an_ssh_config_from_the_vault_keeps_the_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("config");
    let original = "# this belongs to the user\nHost lab\n HostName example.invalid\n";
    std::fs::write(&path, original).unwrap();
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
        })
    });
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-ssh-config");
    assert!(ui.debug_bounds("vault-import-option-copy").is_some());
    click(&mut ui, "vault-import-option-managed");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple && !opts.directories);
        Some(vec![path.clone()])
    });
    finish_import(&mut ui, &shell);
    close_import_panel(&mut ui, &shell);
    let managed = std::fs::read_to_string(&path).unwrap();
    assert!(
        managed.contains("# BEGIN NETCATTY MANAGED")
            && managed.contains("# this belongs to the user")
    );
    // An Electron-only source has the same shared metadata but no native grant.
    let registration = dir.path().join("managed-ssh-files.json");
    let read_sources = || VaultRuntime::open_in_dir(dir.path().into(), true).unwrap()
        .payload().extras["managedSources"].clone();
    let source = read_sources();
    std::fs::remove_file(&registration).unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-ssh-config");
    click(&mut ui, "vault-import-option-managed");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple && !opts.directories);
        Some(vec![path.clone()])
    });
    finish_import(&mut ui, &shell);
    close_import_panel(&mut ui, &shell);
    assert!(registration.is_file());
    assert_eq!(read_sources(), source);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), managed);
    let id = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .snapshot()
            .payload
            .hosts
            .iter()
            .find(|h| h.hostname == "example.invalid")
            .unwrap()
            .id
            .clone()
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_edit_host_aside(&id, w, cx);
            s.aside_port_input
                .update(cx, |field, cx| field.set_value("2207", w, cx));
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-aside-save-footer");
    let managed = std::fs::read_to_string(&path).unwrap();
    assert!(
        managed.contains("Port 2207") && managed.contains("# this belongs to the user"),
        "{managed}"
    );
    let group_menu = |ui: &mut VisualTestContext| {
        let position = ui
            .debug_bounds("vault-tree-group-config - Managed")
            .unwrap()
            .center();
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Right,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Right,
            click_count: 1,
            ..Default::default()
        });
    };
    group_menu(&mut ui);
    assert!(ui.debug_bounds("group-menu-new-host").is_none());
    assert!(ui.debug_bounds("group-menu-edit").is_none());
    let items = ["group-menu-new", "group-menu-rename", "group-menu-delete", "group-menu-unmanage"]
        .map(|id| ui.debug_bounds(id).unwrap());
    assert!(items.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()));
    click(&mut ui, "group-menu-delete");
    assert!(ui.debug_bounds("vault-delete-managed-files-list").is_some());
    ui.update(|w, cx| {
        let d = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx)
            .delete_group
            .unwrap();
        assert_eq!(d.managed_files.len(), 1);
        assert_eq!(
            std::path::Path::new(&d.managed_files[0].path),
            path.canonicalize().unwrap()
        );
    });
    click(&mut ui, "vault-delete-group-cancel");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), managed);
    group_menu(&mut ui);
    click(&mut ui, "group-menu-unmanage");
    let saved = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let lab = saved
        .snapshot()
        .payload
        .hosts
        .iter()
        .find(|h| h.hostname == "example.invalid")
        .unwrap();
    assert!(lab.managed_source_id.is_none());
    assert_eq!(lab.group.as_deref(), Some("config - Managed"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), managed);
}

#[::core::prelude::v1::test]
fn wordmarks_match_about_and_the_keyboard_operated_vault_sidebar() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(profile.path());
    main.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    let brand = "vault-sidebar-brand-toggle";
    let assert_navigation = |ui: &mut VisualTestContext, collapsed: bool| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            let button = w.find(brand);
            let key = if collapsed {
                "vault.sidebar.expand"
            } else {
                "vault.sidebar.collapse"
            };
            assert_eq!(button.role(), Some(Role::Button));
            assert_eq!(
                button.label(),
                Some(netcatty_ui::i18n::Messages::current(cx).text(key))
            );
            assert_eq!(button.bounds().size.height, px(32.));
            let width = if collapsed {
                32.
            } else {
                32. + 10. + 20. * 4285. / 896.
            };
            assert!((f32::from(button.bounds().size.width) - width).abs() < 1.);
        });
        let text = ui.debug_bounds("vault-brand-wordmark");
        if collapsed {
            assert!(text.is_none());
        } else {
            let text = text.expect("expanded brand lettering");
            assert_eq!(text.size.height, px(20.));
            assert!((f32::from(text.size.width) - 95.65).abs() < 0.6);
            let logo = ui.debug_bounds("vault-brand-logo").unwrap();
            assert_eq!(logo.size, size(px(32.), px(32.)));
            assert_eq!(text.left() - logo.right(), px(10.));
        }
    };
    let logo_alpha = |ui: &mut VisualTestContext| {
        let logo = ui.debug_bounds("vault-brand-logo").unwrap();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let scale = w.scale_factor();
            w.painted_quads()
                .into_iter()
                .find_map(|q| {
                    let r = q.bounds;
                    ((r.origin.x.0 / scale - f32::from(logo.left())).abs() < 1.
                        && (r.origin.y.0 / scale - f32::from(logo.top())).abs() < 1.
                        && (r.size.width.0 / scale - 32.).abs() < 1.
                        && (r.size.height.0 / scale - 32.).abs() < 1.)
                        .then(|| q.background.as_solid())
                        .flatten()
                })
                .expect("painted brand background")
                .a
        })
    };
    assert_navigation(&mut main, false);
    main.simulate_mouse_move(point(px(600.), px(600.)), None, Modifiers::default());
    assert_eq!(logo_alpha(&mut main), 1.);
    let center = main.debug_bounds(brand).unwrap().center();
    main.simulate_mouse_move(center, None, Modifiers::default());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while (logo_alpha(&mut main) - 0.8).abs() > 0.001 {
        assert!(
            std::time::Instant::now() < deadline,
            "the brand did not fade to 80%"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut main, brand);
    assert_navigation(&mut main, true);
    main.update(|w, cx| {
        let button = w.focused(cx).expect("clicked brand takes keyboard focus");
        w.focus_next(cx);
        assert_ne!(w.focused(cx).as_ref(), Some(&button));
        w.focus_prev(cx);
        assert_eq!(w.focused(cx).as_ref(), Some(&button));
    });
    for (key, collapsed) in [("space", false), ("enter", true)] {
        let keystroke = Keystroke::parse(key).unwrap();
        main.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        main.simulate_event(KeyUpEvent { keystroke });
        assert_navigation(&mut main, collapsed);
    }
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-application");
    settings.update(|w, cx| {
        w.render_frame(cx);
        let mark = w.find("app-about-wordmark");
        assert_eq!(mark.role(), Some(Role::Image));
        assert_eq!(mark.label(), Some("Netcatty"));
        assert_eq!(mark.bounds().size.height, px(32.));
        assert!((f32::from(mark.bounds().size.width) - 153.04).abs() < 0.6);
    });
}

#[::core::prelude::v1::test]
fn vault_navigation_shares_one_edge_and_keeps_its_width() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, _shell, mut ui) = window(profile.path());
    let edge = |ui: &mut VisualTestContext| {
        ui.update(|window, cx| window.render_frame(cx));
        let nav = ui.debug_bounds("vault-sidebar").unwrap();
        let surface = ui.debug_bounds("vault-surface").unwrap();
        let handle = ui.debug_bounds("vault-sidebar-resize-handle").unwrap();
        assert_eq!(nav.right(), surface.left(), "the handle cannot reserve a gutter");
        assert_eq!(handle.center().x, surface.left());
        assert_eq!(handle.size.width, px(8.));
        handle
    };
    let idle = edge(&mut ui);
    ui.update(|window, _| {
        let scale = window.scale_factor();
        let seam = idle.scale(scale);
        let quads = window.painted_quads();
        assert!(!quads.iter().any(|quad| {
            seam.left() <= quad.bounds.left() && quad.bounds.right() <= seam.right()
                && quad.bounds.size.height > seam.size.height * 0.8
                && !quad.background.is_transparent()
        }), "the resting handle must paint no vertical rule");
        // The renderer splits a rounded border into strips and clips each strip to
        // its own pixels. Inspect the painted left border, not the shadow's mask.
        assert!(quads.iter().any(|quad| {
            quad.bounds.left() == seam.center().x
                && quad.bounds.size.height > seam.size.height * 0.8
                && quad.corner_radii.top_left.0 > 0.
                && quad.content_mask.bounds.left() <= quad.bounds.left()
                && !quad.border_color.is_transparent()
        }), "the rounded surface must retain its left border");
    });
    let start = idle.center();
    let end = start - point(px(100.), px(0.));
    ui.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
    ui.simulate_event(MouseDownEvent { position: start, button: MouseButton::Left, click_count: 1, ..Default::default() });
    ui.simulate_event(MouseMoveEvent { position: end, pressed_button: Some(MouseButton::Left), ..Default::default() });
    ui.simulate_event(MouseUpEvent { position: end, button: MouseButton::Left, click_count: 1, ..Default::default() });
    assert_eq!(edge(&mut ui).center().x, end.x);
    app.quit();
    let (mut app, _, mut reopened) = window(profile.path());
    assert_eq!(edge(&mut reopened).center().x, end.x);
    click(&mut reopened, "vault-sidebar-brand-toggle");
    assert_eq!(edge(&mut reopened).center().x, start.x);
    app.quit();
}

#[::core::prelude::v1::test]
fn settings_navigation_preserves_the_painted_shadow_at_each_edge() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(profile.path());
    let handle = main.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings(window, cx);
            shell.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    let check = |ui: &mut VisualTestContext, id: &'static str| {
        click(ui, id);
        let row = ui.debug_bounds(id).unwrap();
        let viewport = ui.debug_bounds("settings-nav-viewport").unwrap();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let bounds = row.scale(w.scale_factor());
            let quads = w.painted_quads();
            assert!(
                quads
                    .iter()
                    .any(|q| q.bounds == bounds && !q.background.is_transparent()),
                "{id}"
            );
            let layer = netcatty_ui::prelude::UiTokens::dark_midnight().card_shadow();
            for shadow in layer {
                let painted = (row + shadow.offset)
                    .dilate(shadow.spread_radius + shadow.blur_radius * 3.)
                    .scale(w.scale_factor());
                assert_eq!(
                    viewport.scale(w.scale_factor()).intersect(&painted),
                    painted,
                    "{id}"
                );
            }
        });
    };
    for id in [
        "settings-tab-application",
        "settings-tab-file-associations",
        "settings-tab-system",
    ] {
        check(&mut ui, id);
    }
    ui.update(|w, cx| {
        w.resize(size(px(680.), px(340.)));
        w.render_frame(cx);
    });
    for (delta, id) in [
        (-1500., "settings-tab-system"),
        (1500., "settings-tab-application"),
    ] {
        let position = ui.debug_bounds("settings-nav-viewport").unwrap().center();
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        ui.run_until_parked();
        check(&mut ui, id);
    }
}

fn import_summary(ui: &mut VisualTestContext, skipped: &str, duplicates: &str, issue: Option<&str>) -> String {
    let messages = ui.read(|cx| netcatty_ui::i18n::Messages::current(cx));
    let mut summary = messages.format(
        "vault.import.toast.summary",
        &[("count", "1"), ("skipped", skipped), ("duplicates", duplicates)],
    );
    if let Some(issue) = issue {
        summary.push(' ');
        summary.push_str(&messages.format("vault.import.toast.firstIssue", &[("issue", issue)]));
    }
    summary
}

#[::core::prelude::v1::test]
fn vault_import_toast_reports_the_official_summary_numbers() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    // Seed the host the import below has to find already in the vault.
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.vault_runtime
                .as_mut()
                .unwrap()
                .import_from_str(
                    netcatty_domain::importers::ImportFormat::Csv,
                    "Groups,Label,Hostname,Username,Port\nprod,Beta,beta.example.com,root,22\n",
                )
                .unwrap();
            s.refresh_named_rows();
        })
    });
    let path = profile.path().join("hosts.csv");
    std::fs::write(
        &path,
        "Groups,Label,Hostname,Username,Port,Tags\n\
prod,Alpha,alpha.example.com,root,22,one\n\
prod,Alpha again,alpha.example.com,root,22,two\n\
,No host,,root,22,\n\
,Broken,bad host name,root,22,\n\
prod,Beta,beta.example.com,root,22,\n",
    )
    .unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-csv");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.directories && !opts.multiple);
        Some(vec![path.clone()])
    });
    finish_import(&mut ui, &shell);
    ui.run_until_parked();

    let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
    let toast = toasts.last().expect("import toast");
    assert_eq!(toast.kind, crate::chrome::overlays::ToastKind::Warning);
    let title = ui.read(|cx| netcatty_ui::i18n::Messages::current(cx).text("vault.import.toast.completedTitle"));
    assert_eq!(toast.title.as_deref(), Some(title));
    // One new host; the in-source duplicate and the vault duplicate both count as duplicates.
    let issue = "hosts.csv: CSV row 5: invalid hostname value \"bad host name\".";
    assert_eq!(toast.message.as_str(), import_summary(&mut ui, "1", "2", Some(issue)));
    let hosts = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .snapshot()
            .payload
            .hosts
            .clone()
    });
    assert_eq!(hosts.len(), 2);
    let alpha = hosts
        .iter()
        .find(|host| host.hostname == "alpha.example.com")
        .unwrap();
    assert_eq!(alpha.tags, vec!["one".to_string(), "two".to_string()]);
}


#[::core::prelude::v1::test]
fn vault_import_folder_prefixes_every_issue_with_its_file_name() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let data = profile.path().join("picked");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("a.json"),
        r#"{"host":"first.invalid","name":"first","conection_type":100}"#,
    )
    .unwrap();
    std::fs::write(
        data.join("b.json"),
        r#"{"host":"second.invalid","name":"second","conection_type":200}"#,
    )
    .unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-finalshell");
    click(&mut ui, "vault-import-option-folder");
    app.simulate_path_prompt_response(|opts| {
        assert!(!opts.files && opts.directories && opts.multiple);
        Some(vec![data.clone()])
    });
    finish_import(&mut ui, &shell);
    ui.run_until_parked();

    let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
    let toast = toasts.last().expect("import toast");
    let issue = "b.json: FinalShell connection: unsupported connection type.";
    assert_eq!(toast.message.as_str(), import_summary(&mut ui, "1", "0", Some(issue)));
    let hosts = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .snapshot()
            .payload
            .hosts
            .clone()
    });
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].hostname, "first.invalid");
}

#[::core::prelude::v1::test]
fn vault_import_merges_the_same_host_across_two_rdp_files() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let rdp = "full address:s:dup.invalid:3389\nusername:s:root\n";
    let first = profile.path().join("first.rdp");
    let second = profile.path().join("second.rdp");
    std::fs::write(&first, rdp).unwrap();
    std::fs::write(&second, rdp).unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-rdp");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.directories && opts.multiple);
        Some(vec![first.clone(), second.clone()])
    });
    ui.run_until_parked();
    ui.read(|cx| {
        let p = shell.read(cx).vault_import_progress.as_ref().unwrap();
        assert_eq!((p.total, p.completed), (2, 2));
        assert_eq!(p.selection, "first.rdp");
        assert_eq!(p.current, "second.rdp");
    });
    finish_import(&mut ui, &shell);
    ui.run_until_parked();

    let hosts = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .snapshot()
            .payload
            .hosts
            .clone()
    });
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].hostname, "dup.invalid");
    assert_eq!(hosts[0].label, "first");
    let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
    let toast = toasts.last().expect("import toast");
    assert_eq!(toast.message.as_str(), import_summary(&mut ui, "0", "1", None));
}

#[::core::prelude::v1::test]
fn vault_import_rdp_skips_missing_addresses_and_keeps_the_profile_name() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let empty = profile.path().join("missing.rdp");
    let valid = profile.path().join("Lab.primary.RDP");
    std::fs::write(&empty, "username:s:guest").unwrap();
    std::fs::write(&valid, "full address:s:lab.invalid:3391\nusername:s:guest").unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-rdp");
    app.simulate_path_prompt_response(|_| Some(vec![empty, valid]));
    finish_import(&mut ui, &shell);
    ui.read(|cx| {
        let s = shell.read(cx);
        let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let hosts = &vault.payload().hosts;
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].label, "Lab.primary");
        assert_eq!(hosts[0].port, Some(3391));
        assert!(matches!(s.vault_import_progress.as_ref().unwrap().stage,
            ImportStage::Complete { imported: 1, skipped: 1, duplicates: 0 }));
    });
    let expected = import_summary(&mut ui, "1", "0", Some("missing.rdp: RDP file is missing a valid full address."));
    assert_eq!(crate::chrome::overlays::ToastHub::global().snapshot().last().unwrap().message.as_str(), expected);
}

#[::core::prelude::v1::test]
fn vault_import_keyboard_source_and_short_window_close() {
    use gpui_kit::{ScrollEvent, ScrollDelta};
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    // Give the control focus without firing a pointer click.
    let activate = |ui: &mut VisualTestContext, id: &'static str, key: &'static str| {
        let button = ui.debug_bounds(id).unwrap();
        let outside = point(button.left() - px(4.), button.center().y);
        ui.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::default());
        ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
        import_frame(ui);
        assert!(ui.debug_bounds(id).is_some());
        ui.update(|w, cx| w.press(key, cx));
        import_frame(ui);
    };
    activate(&mut ui, "vault-import-format-securecrt", "enter");
    assert!(ui.debug_bounds("vault-import-option-folder").is_some());
    activate(&mut ui, "vault-import-back", "space");
    assert!(ui.debug_bounds("vault-import-csv-template").is_some());
    ui.simulate_resize(size(px(590.), px(370.)));
    import_frame(&mut ui);
    let dialog = ui.debug_bounds("vault-modal-dialog").unwrap();
    assert!(dialog.size.height <= px(338.), "{dialog:?}");
    ui.simulate_event(ScrollEvent {
        position: dialog.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-1600.))),
        ..Default::default()
    });
    import_frame(&mut ui);
    let template = ui.debug_bounds("vault-import-csv-template").unwrap();
    assert!(dialog.contains(&template.center()), "{dialog:?} {template:?}");
    let close = point(dialog.right() - px(29.), dialog.top() + px(29.));
    ui.simulate_mouse_down(close, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_up(close, MouseButton::Left, Modifiers::default());
    import_frame(&mut ui);
    assert!(ui.read(|cx| shell.read(cx).vault_modal.is_none()));
}

#[::core::prelude::v1::test]
fn vault_import_existing_group_requires_exact_input_and_supports_keyboard_and_pointer() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.groups = ["Lab", "Development", "Ops/Dev"]
                .map(|path| crate::model::HostGroup {
                    name: path.into(),
                    path: path.into(),
                    hosts: vec![],
                    default_expanded: false,
                })
                .into();
        })
    });
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-destination");
    click(&mut ui, "vault-import-group-existing");
    let check = |ui: &mut VisualTestContext, expected: &str, valid: bool| {
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(
                s.import_destination.existing.read(cx).value().as_str(),
                expected
            );
            assert_eq!(s.import_destination.valid(&s.groups, cx), valid);
        });
    };
    check(&mut ui, "Lab", true);
    assert!(ui.debug_bounds("vault-import-existing-opt-0").is_none());
    click(&mut ui, "vault-import-existing-trigger");
    ui.update(|w, cx| w.press(super::ui_test_support::SELECT_ALL, cx));
    ui.simulate_input(" Lab ");
    import_frame(&mut ui);
    check(&mut ui, " Lab ", false);
    click(&mut ui, "vault-import-existing-opt-0");
    check(&mut ui, "Lab", true);
    click(&mut ui, "vault-import-existing-trigger");
    ui.update(|w, cx| w.press(super::ui_test_support::SELECT_ALL, cx));
    ui.update(|w, cx| w.press("backspace", cx));
    import_frame(&mut ui);
    check(&mut ui, "", false);
    click(&mut ui, "vault-import-group-new");
    click(&mut ui, "vault-import-group-existing");
    check(&mut ui, "Lab", true);
    click(&mut ui, "vault-import-existing-trigger");
    ui.update(|w, cx| w.press(super::ui_test_support::SELECT_ALL, cx));
    ui.simulate_input(" dEv ");
    import_frame(&mut ui);
    check(&mut ui, " dEv ", false);
    for key in ["down", "down", "enter"] {
        ui.update(|w, cx| w.press(key, cx));
        import_frame(&mut ui);
    }
    check(&mut ui, "Ops/Dev", true);
    click(&mut ui, "vault-import-destination-done");
    click(&mut ui, "vault-import-format-csv");
    let file = profile.path().join("host.csv");
    std::fs::write(
        &file,
        "Label,Hostname/IP,Protocol,Port,Username\r\nTarget,target.invalid,ssh,22,ops\r\n",
    )
    .unwrap();
    app.simulate_path_prompt_response(|_| Some(vec![file]));
    finish_import(&mut ui, &shell);
    let saved = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    assert!(saved
        .snapshot()
        .payload
        .hosts
        .iter()
        .any(|h| h.hostname == "target.invalid" && h.group.as_deref() == Some("Ops/Dev")));
}

#[::core::prelude::v1::test]
fn vault_import_disappearing_rdp_file_does_not_cancel_the_remaining_batch() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    let missing = profile.path().join("gone.rdp");
    let valid = profile.path().join("live.rdp");
    std::fs::write(&valid, "full address:s:live.invalid:3391\nusername:s:guest").unwrap();
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    click(&mut ui, "vault-import-format-rdp");
    app.simulate_path_prompt_response(|_| Some(vec![missing, valid]));
    finish_import(&mut ui, &shell);
    ui.read(|cx| {
        let s = shell.read(cx);
        let p = s.vault_import_progress.as_ref().unwrap();
        assert_eq!((p.completed, p.total), (2, 2));
        assert_eq!(p.current, "live.rdp");
        assert!(matches!(p.stage, ImportStage::Complete { imported: 1, skipped: 1, duplicates: 0 }));
        let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert_eq!(vault.payload().hosts.len(), 1);
        assert_eq!(vault.payload().hosts[0].hostname, "live.invalid");
    });
    let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
    assert!(toasts.last().unwrap().message.contains("gone.rdp"));
}

#[::core::prelude::v1::test]
fn managed_group_warning_wraps_and_deduplicates_related_files() {
    use crate::chrome::vault::VaultUiOverlayState;
    use crate::runtime::vault_runtime::ManagedSshSource;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        let mut payload = shell.read(cx).vault_runtime.as_ref().unwrap().payload().clone();
        let path = format!("/home/{}/config", "long".repeat(40));
        payload.extras.insert("managedSources".into(), serde_json::json!([
            {"id":"a", "groupName":"Lab", "filePath":path},
            {"id":"b", "groupName":"Lab/Child", "filePath":path},
            {"id":"c", "groupName":"Lab2", "filePath":"excluded"},
            {"id":"d", "groupName":"Ops", "filePath":"second"},
            {"id":"e", "groupName":"Ops/Other", "filePath":""}
        ]));
        let groups = vec!["Lab".to_owned(), "Ops".to_owned()];
        let sources = ManagedSshSource::for_groups(&payload, &groups);
        assert_eq!(sources.len(), 4);
        assert_eq!(ManagedSshSource::for_groups(&payload, &groups[..1]).len(), 2);
        VaultUiOverlayState::open_delete_group(w.window_handle().window_id(), groups, sources, true, cx);
        w.render_frame(cx);
    });
    import_frame(&mut ui);
    let first = ui.debug_bounds("vault-delete-managed-file-0").unwrap();
    let second = ui.debug_bounds("vault-delete-managed-file-1").unwrap();
    assert!(first.size.height > second.size.height, "{first:?} {second:?}");
    assert!(ui.debug_bounds("vault-delete-managed-file-2").is_none());
    assert!(ui.debug_bounds("vault-delete-managed-files-list").unwrap().size.height <= px(160.));
    click(&mut ui, "vault-delete-group-cancel");
}
