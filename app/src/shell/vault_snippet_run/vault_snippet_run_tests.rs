use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::*;
    use crate::shell::ui_test_support::{click, menu, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{BuiltInHostProtocol, Host};

    #[::core::prelude::v1::test]
    fn vault_run_opens_only_selected_hosts_in_a_new_focus_workspace_and_resolves_parameters() {
        let root =
            std::env::temp_dir().join(format!("netcatty-scoped-snippet-{}", uuid::Uuid::new_v4()));
        let result = root.join("actual-pids");
        let (app, shell, mut ui) = window(&root);
        // Real PTY and Tokio workers wake this otherwise single-threaded test dispatcher.
        app.background_executor.allow_parking();
        let before=ui.update(|w,cx|shell.update(cx,|s,cx|{
            s.on_new_local_shell_action(&NewLocalShellAction,w,cx);
            let original=s.active_tab_id.clone();
            let vault=s.vault_runtime.as_mut().unwrap();
            let mut payload=vault.payload().clone();
            for (id,group,proto) in [("a","Other",BuiltInHostProtocol::Ssh),("b","Team/East",BuiltInHostProtocol::Local),("c","Teams",BuiltInHostProtocol::Local),("d","Team",BuiltInHostProtocol::Serial)] {
                payload.hosts.push(Host{id:id.into(),label:id.into(),hostname:"localhost".into(),group:Some(group.into()),protocol:Some(netcatty_domain::models::HostProtocol::BuiltIn(proto)),startup_command:Some(format!("echo unwanted >> '{}'",result.display())),local_shell_name:Some("/bin/sh".into()),local_shell:Some("/bin/sh".into()),..Default::default()});
            }
            let command=format!("printf '%s %s\\n' {{{{value}}}} $$ >> '{}'",result.display());
            payload.snippets.push(serde_json::from_value(serde_json::json!({"id":"scoped","label":"Scoped run","command":command,"targets":["a"],"targetGroups":["Team"]})).unwrap());
            payload.snippets.push(serde_json::from_value(serde_json::json!({"id":"untargeted","label":"No targets","command":"pwd"})).unwrap());
            vault.replace_payload(payload).unwrap();
            s.vault_subpages=vault.to_ui_subpages();
            s.groups=vault.to_ui_host_groups();
            assert!(s.run_vault_snippet("untargeted",cx).is_err());
            assert!(s.run_vault_snippet("scoped",cx).is_err());
            assert_eq!(s.active_tab_id,original);
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_nav_section=VaultNavSection::Scripts;
            s.vault_subpages.snippets.apply(SnippetsAction::OpenRunModal("scoped".into()));
            s.vault_subpages.snippets.run_var_values.insert("value".into(),"checked".into());
            cx.notify();
            original
        }));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "snippets-run-confirm");
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if std::fs::read_to_string(&result)
                .ok()
                .is_some_and(|v| v.lines().count() >= 2)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "two selected local shells did not run"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_ne!(s.active_tab_id, before);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap();
            let ws = ws.read(cx);
            assert_eq!(ws.view_mode, WorkspaceViewMode::Focus);
            let ids: std::collections::BTreeSet<_> = ws
                .panes
                .keys()
                .map(|sid| {
                    s.workspace_controller
                        .sessions
                        .get_session(sid)
                        .unwrap()
                        .read(cx)
                        .host_id
                        .clone()
                        .unwrap()
                })
                .collect();
            assert_eq!(
                ids,
                std::collections::BTreeSet::from(["a".into(), "b".into()])
            );
        });
        let contents = std::fs::read_to_string(&result).unwrap();
        let rows: std::collections::BTreeSet<_> = contents.lines().collect();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row
            .strip_prefix("checked ")
            .is_some_and(|pid| pid.parse::<u32>().is_ok())));
        // Detach B without reconnecting either shell, then edit B from its new tab.
        let (workspace, a, b) = ui.update(|_, cx| {
            let s = shell.read(cx);
            let workspace = s.active_tab_id.clone();
            let sessions = s
                .workspace_controller
                .workspace_sessions_summary(&workspace, cx);
            let sid = |label: &str| {
                sessions
                    .iter()
                    .find(|(_, name)| name == label)
                    .unwrap()
                    .0
                    .clone()
            };
            (workspace, sid("a"), sid("b"))
        });
        let transport = |ui: &mut VisualTestContext, id: &str| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_transport(id)
                    .unwrap()
            })
        };
        let (original_a, original_b) = (transport(&mut ui, &a), transport(&mut ui, &b));
        let source_tab: &'static str = Box::leak(format!("workspace-tab-{workspace}").into_boxed_str());
        let rename_workspace = |ui: &mut VisualTestContext, name: &str| {
            menu(ui, source_tab);
            click(ui, "tab-ctx-rename");
            click(ui, "tab-inline-rename");
            ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
            ui.simulate_input(name);
            ui.simulate_keystrokes("enter");
        };
        rename_workspace(&mut ui, "Deploy group");
        menu(&mut ui, source_tab);
        click(
            &mut ui,
            Box::leak(format!("tab-ctx-detach-{b}").into_boxed_str()),
        );
        let detached = ui.update(|_, cx| {
            let s = shell.read(cx);
            let tab = s.tabs.iter().find(|tab| tab.id == s.active_tab_id).unwrap();
            assert_eq!(tab.host_id.as_deref(), Some("b"));
            assert_eq!(
                s.workspace_controller
                    .focused_session_id(&tab.id, cx)
                    .as_deref(),
                Some(b.as_str())
            );
            assert_eq!(
                s.workspace_controller
                    .focused_session_id(&workspace, cx)
                    .as_deref(),
                Some(a.as_str())
            );
            tab.id.clone()
        });
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).tabs.iter().find(|t| t.id == workspace).unwrap().title.clone()),
            "Deploy group"
        );
        rename_workspace(&mut ui, "Remaining workspace");
        ui.update(|_, cx| {
            let s = shell.read(cx);
            let ws = s.workspace_controller.get_workspace(&workspace).unwrap();
            assert_eq!(ws.read(cx).custom_name.as_deref(), Some("Remaining workspace"));
            assert!(s.workspace_controller.sessions.get_session(&a).unwrap().read(cx).custom_name.is_none());
            let persisted = s.settings_runtime.as_ref().unwrap().load_session_restore().unwrap();
            assert!(persisted.workspaces[&workspace].explicit_workspace);
            assert_eq!(persisted.workspaces[&workspace].custom_name.as_deref(), Some("Remaining workspace"));
            let pane = &persisted.workspaces[&workspace].panes[&a];
            assert_eq!(pane.protocol, "ssh");
            assert_eq!(pane.network_target.as_ref().map(|target| target.hostname.as_str()), Some("localhost"));
            assert_eq!(persisted.tabs.iter().find(|tab| tab.tab_id == detached).unwrap().host_id.as_deref(), Some("b"));
        });
        assert!(Arc::ptr_eq(&original_a, &transport(&mut ui, &a)));
        assert!(Arc::ptr_eq(&original_b, &transport(&mut ui, &b)));
        let new_tab: &'static str = Box::leak(format!("work-tab-{detached}").into_boxed_str());
        menu(&mut ui, new_tab);
        click(&mut ui, "tab-ctx-edit-host");
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).aside_editing_host_id.clone())
                .as_deref(),
            Some("b")
        );
        click(&mut ui, "local-shell-host-details-panel-close");
        menu(&mut ui, new_tab);
        click(&mut ui, "tab-ctx-reconnect");
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            if ui
                .update(|_, cx| {
                    shell
                        .read(cx)
                        .workspace_controller
                        .sessions
                        .get_transport(&b)
                })
                .is_some_and(|next| !Arc::ptr_eq(&original_b, &next))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "detached shell did not reconnect"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(Arc::ptr_eq(&original_a, &transport(&mut ui, &a)));
        ui.update(|_,cx| shell.update(cx, |shell,cx| shell.workspace_controller.close_all(cx)));
        ui.run_until_parked();
        app.quit();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[::core::prelude::v1::test]
    fn vault_snippets_import_dialog_samples_zip_file_chooser_and_conflict_modes() {
        let root = std::env::temp_dir().join(format!(
            "netcatty-snip-import-{}",
            uuid::Uuid::new_v4()
        ));
        let (app, shell, mut ui) = window(&root);
        app.background_executor.allow_parking();

        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut clean_payload = vault.payload().clone();
                clean_payload.snippets.clear();
                clean_payload.snippet_packages.clear();
                vault.replace_payload(clean_payload).unwrap();

                let mut existing: Snippet = serde_json::from_value(serde_json::json!({
                    "id": "existing-uptime",
                    "label": "Local uptime",
                    "command": "uptime",
                    "package": "",
                    "targets": ["h-local"],
                    "order": 1000
                }))
                .unwrap();
                existing.targets = Some(vec!["h-local".into()]);
                vault.create_snippet(existing).unwrap();
                s.vault_subpages = s.vault_runtime.as_ref().unwrap().to_ui_subpages();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Scripts), w, cx);
                cx.notify();
            });
        });
        ui.update(|w, cx| w.render_frame(cx));

        click(&mut ui, "snippets-import-btn");
        assert!(ui.debug_bounds("snippets-import-dialog").is_some());
        assert!(ui.debug_bounds("snippets-import-example-pre").is_some());

        // Download sample ZIP
        let zip_path = root.join("samples.zip");
        click(&mut ui, "snippets-import-download-samples");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| Some(zip_path.clone()));
        let deadline = std::time::Instant::now() + Duration::from_secs(6);
        while !zip_path.is_file() {
            ui.run_until_parked();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let zip_bytes = std::fs::read(&zip_path).unwrap();
        let archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).unwrap();
        assert_eq!(archive.len(), 5);

        // Choose multi-file JSON with 1 duplicate command ("uptime") and 1 host binding to ignore
        let file1 = root.join("import-one.json");
        let file2 = root.join("import-two.json");
        std::fs::write(
            &file1,
            serde_json::json!({
                "kind": "netcatty.snippets",
                "version": 3,
                "exportedAt": "2026-06-23T00:00:00.000Z",
                "snippetPackages": ["ops", "ops/linux"],
                "snippets": [
                    { "label": "Remote uptime", "command": "uptime", "package": "ops", "targets": ["bad-host"] },
                    { "label": "Disk space", "command": "df -h", "package": "ops/linux", "targetsAllHosts": true }
                ]
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            &file2,
            serde_json::json!([
                { "label": "Who", "command": "who", "package": "security", "targets": ["should-ignore"] }
            ])
            .to_string(),
        )
        .unwrap();

        click(&mut ui, "snippets-import-choose-file");
        assert!(app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && !opts.directories && opts.multiple);
            Some(vec![file1.clone(), file2.clone()])
        });
        let parse_deadline = std::time::Instant::now() + Duration::from_secs(6);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.read(|cx| shell.read(cx).vault_subpages.snippets.pending_import.is_some()) {
                break;
            }
            assert!(std::time::Instant::now() < parse_deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ui.debug_bounds("snippets-import-skip").is_some());
        assert!(ui.debug_bounds("snippets-import-overwrite").is_some());

        // First import with Skip duplicates
        click(&mut ui, "snippets-import-skip");
        assert!(ui.debug_bounds("snippets-import-dialog").is_none());
        ui.read(|cx| {
            let s = shell.read(cx);
            let payload = s.vault_runtime.as_ref().unwrap().payload();
            assert_eq!(payload.snippets.len(), 3);
            assert_eq!(
                payload.snippets.iter().find(|x| x.id == "existing-uptime").unwrap().label,
                "Local uptime"
            );
            let who = payload.snippets.iter().find(|x| x.label == "Who").unwrap();
            assert_eq!(who.targets.as_deref().unwrap_or(&[]), &[] as &[String]);
            assert!(payload.snippet_packages.contains(&"ops".to_string()));
            assert!(payload.snippet_packages.contains(&"ops/linux".to_string()));
            assert!(payload.snippet_packages.contains(&"security".to_string()));
        });

        // Second import with Overwrite duplicates preserves id while updating label/package and clearing targets
        click(&mut ui, "snippets-import-btn");
        click(&mut ui, "snippets-import-choose-file");
        assert!(app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|_| Some(vec![file1.clone()]));
        let parse_deadline2 = std::time::Instant::now() + Duration::from_secs(6);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.read(|cx| shell.read(cx).vault_subpages.snippets.pending_import.is_some()) {
                break;
            }
            assert!(std::time::Instant::now() < parse_deadline2);
            std::thread::sleep(Duration::from_millis(5));
        }
        click(&mut ui, "snippets-import-overwrite");
        ui.read(|cx| {
            let s = shell.read(cx);
            let payload = s.vault_runtime.as_ref().unwrap().payload();
            let updated = payload.snippets.iter().find(|x| x.id == "existing-uptime").unwrap();
            assert_eq!(updated.label, "Remote uptime");
            assert_eq!(updated.package.as_deref(), Some("ops"));
            assert_eq!(updated.targets.as_deref().unwrap_or(&[]), &[] as &[String]);
        });

        app.quit();
        let _ = std::fs::remove_dir_all(root);
    }

    #[::core::prelude::v1::test]
    fn vault_snippets_context_menus_rename_package_delete_confirm_and_expand_editor() {
        let root = std::env::temp_dir().join(format!(
            "netcatty-snip-ctx-{}",
            uuid::Uuid::new_v4()
        ));
        let (app, shell, mut ui) = window(&root);
        app.background_executor.allow_parking();

        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut host: Host = serde_json::from_value(serde_json::json!({
                    "id": "h-bind",
                    "label": "Bind Host",
                    "hostname": "bind.invalid",
                    "protocol": "ssh",
                    "loginScriptId": "s-snip",
                }))
                .unwrap();
                host.login_script_id = Some("s-snip".into());
                let v = s.vault_runtime.as_mut().unwrap();
                v.upsert_host(host).unwrap();
                for row in [
                    serde_json::json!({
                        "id": "s-snip",
                        "label": "Disk Free",
                        "command": "df -h",
                        "package": "ops/web",
                        "targetsAllHosts": true,
                    }),
                    serde_json::json!({
                        "id": "s-auto",
                        "label": "Auto Script",
                        "command": "await terminal.sendLine('uname -a');",
                        "package": "ops",
                        "kind": "script",
                        "language": "javascript",
                        "targetsAllHosts": true,
                    }),
                ] {
                    v.create_snippet(serde_json::from_value(row).unwrap()).unwrap();
                }
                v.create_snippet(serde_json::from_value(serde_json::json!({
                    "id": "s-db",
                    "label": "DB Status",
                    "command": "pg_isready",
                    "package": "db",
                })).unwrap()).unwrap();

                let mut groups = v.to_ui_host_groups();
                s.ungrouped_hosts = groups.iter().find(|g| g.path.is_empty()).map(|g| g.hosts.clone()).unwrap_or_default();
                groups.retain(|g| !g.path.is_empty());
                s.groups = groups;
                s.vault_subpages = v.to_ui_subpages();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Scripts), w, cx);
                cx.notify();
            });
        });
        ui.update(|w, cx| w.render_frame(cx));

        // 1. Package ContextMenu -> Rename Package with validation + rename
        menu(&mut ui, "snip-pkg-ops");
        assert!(ui.debug_bounds("snippets-pkg-ctx-open").is_some());
        assert!(ui.debug_bounds("snippets-pkg-ctx-export").is_some());
        assert!(ui.debug_bounds("snippets-pkg-ctx-rename").is_some());
        assert!(ui.debug_bounds("snippets-pkg-ctx-delete").is_some());
        click(&mut ui, "snippets-pkg-ctx-rename");
        assert!(ui.debug_bounds("snippets-rename-pkg-dialog").is_some());

        // Duplicate validation keeps dialog open with error
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.snippets.rename_package_rev;
            let key = format!("vault.snippets.renamepkg.{rev}.name");
            UiInputRegistry::set_value(&key, "DB", w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "snippets-rename-pkg-confirm");
        assert!(ui.debug_bounds("snippets-rename-pkg-dialog").is_some());
        assert_eq!(
            ui.read(|cx| shell.read(cx).vault_subpages.snippets.rename_package_error),
            Some(crate::chrome::vault::snippets::RenamePackageError::Duplicate)
        );

        // Valid rename rewrites package and descendant paths on disk
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.snippets.rename_package_rev;
            let key = format!("vault.snippets.renamepkg.{rev}.name");
            UiInputRegistry::set_value(&key, "platform", w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "snippets-rename-pkg-confirm");
        assert!(ui.debug_bounds("snippets-rename-pkg-dialog").is_none());
        ui.read(|cx| {
            let payload = shell.read(cx).vault_runtime.as_ref().unwrap().payload();
            assert_eq!(
                payload.snippets.iter().find(|s| s.id == "s-auto").unwrap().package.as_deref(),
                Some("platform")
            );
            assert_eq!(
                payload.snippets.iter().find(|s| s.id == "s-snip").unwrap().package.as_deref(),
                Some("platform/web")
            );
        });

        // A package card represents its contents until entered.
        assert!(ui.debug_bounds("snip-item-s-snip").is_none());
        click(&mut ui, "snip-pkg-platform");
        assert!(ui.debug_bounds("snip-item-s-auto").is_some());
        assert!(ui.debug_bounds("snip-item-s-snip").is_none());
        click(&mut ui, "snip-pkg-platform/web");

        // 2. Snippet ContextMenu -> Copy + Export + ExpandScriptEditor + Delete Confirm
        menu(&mut ui, "snip-item-s-snip");
        assert!(ui.debug_bounds("snippets-item-ctx-run").is_some());
        assert!(ui.debug_bounds("snippets-item-ctx-edit").is_some());
        assert!(ui.debug_bounds("snippets-item-ctx-copy").is_some());
        assert!(ui.debug_bounds("snippets-item-ctx-export").is_some());
        assert!(ui.debug_bounds("snippets-item-ctx-delete").is_some());
        click(&mut ui, "snippets-item-ctx-copy");
        assert_eq!(
            ui.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())),
            Some("df -h".to_string())
        );

        let exp_path = root.join("exported-snip.json");
        menu(&mut ui, "snip-item-s-snip");
        click(&mut ui, "snippets-item-ctx-export");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| Some(exp_path.clone()));
        let exp_deadline = std::time::Instant::now() + Duration::from_secs(6);
        while !exp_path.is_file() {
            ui.run_until_parked();
            assert!(std::time::Instant::now() < exp_deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let exported_json = std::fs::read_to_string(&exp_path).unwrap();
        assert!(exported_json.contains("\"command\": \"df -h\""));
        assert!(!exported_json.contains("\"targets\""));

        // Delete Snippet requires confirmation and prunes host binding
        menu(&mut ui, "snip-item-s-snip");
        click(&mut ui, "snippets-item-ctx-delete");
        assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
        click(&mut ui, "vault-delete-confirm-cancel");
        assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_none());
        assert!(ui.debug_bounds("snip-item-s-snip").is_some());

        click(&mut ui, "snip-item-s-snip");
        click(&mut ui, "snippet-expand-command");
        assert!(ui.debug_bounds("snippet-inline-preview").is_some());
        for (height, expected) in [(900.,640.),(600.,510.),(900.,640.)] {
            ui.simulate_resize(gpui_kit::size(px(1250.),px(height)));
            ui.update(|w, cx| w.render_frame(cx));
            let card = ui.debug_bounds("snippet-command-dialog").unwrap();
            assert!((f32::from(card.size.height)-expected).abs()<=1., "{card:?}");
            let editor = ui.debug_bounds("snippet-command-surface").unwrap();
            assert!(editor.bottom() < ui.debug_bounds("snippet-close-command").unwrap().top());
            assert!((f32::from(editor.size.height)-(expected-140.)).abs()<=1.);
        }
        ui.update(|w, cx| { w.simulate_next_frame(cx); w.render_frame(cx); });
        ui.simulate_input("echo hi");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "snippet-close-command");
        assert!(ui.debug_bounds("snippet-command-dialog").is_none());
        ui.read(|cx| {
            let state = &shell.read(cx).vault_subpages.snippets;
            assert_eq!(state.editing_id.as_deref(), Some("s-snip"));
            assert!(state.draft_for("s-snip").unwrap().item.code.contains("echo hi"));
            assert_eq!(state.items.iter().find(|i| i.id == "s-snip").unwrap().code, "df -h");
        });
        click(&mut ui, "snippets-aside-delete");
        assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
        click(&mut ui, "vault-delete-confirm-submit");
        assert!(ui.debug_bounds("snip-item-s-snip").is_none());
        ui.read(|cx| {
            let payload = shell.read(cx).vault_runtime.as_ref().unwrap().payload();
            assert!(payload.snippets.iter().all(|s| s.id != "s-snip"));
            assert!(payload.hosts.iter().find(|h| h.id == "h-bind").unwrap().login_script_id.is_none());
        });

        // 3. Automation Script inline editor -> Open Editor (`ScriptEditorModal`) -> Save
        click(&mut ui, "snippets-crumb-0");
        click(&mut ui, "snip-item-s-auto");
        assert!(ui.debug_bounds("snippets-aside-open-editor").is_some());
        click(&mut ui, "snippets-aside-open-editor");
        assert!(ui.debug_bounds("quick-script-save").is_some());
        assert!(ui.debug_bounds("quick-script-run").is_some());
        assert!(ui.debug_bounds("quick-script-close").is_some());
        ui.update(|w, cx| {
            let prefix = shell.read(cx).quick_script_editor.as_ref().unwrap().prefix.clone();
            UiInputRegistry::set_value(&format!("{prefix}name"), "Updated Auto Script", w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "quick-script-save");
        assert!(ui.debug_bounds("quick-script-save").is_none());
        ui.read(|cx| {
            let payload = shell.read(cx).vault_runtime.as_ref().unwrap().payload();
            assert_eq!(
                payload.snippets.iter().find(|s| s.id == "s-auto").unwrap().label,
                "Updated Auto Script"
            );
        });

        // 4. Delete Package confirms & preserves script body with cleared package path
        click(&mut ui, "snippets-crumb-all");
        menu(&mut ui, "snip-pkg-platform");
        click(&mut ui, "snippets-pkg-ctx-delete");
        assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
        click(&mut ui, "vault-delete-confirm-submit");
        ui.read(|cx| {
            let payload = shell.read(cx).vault_runtime.as_ref().unwrap().payload();
            assert!(!payload.snippet_packages.iter().any(|p| p == "platform"));
            let kept = payload.snippets.iter().find(|s| s.id == "s-auto").unwrap();
            assert_eq!(kept.package.as_deref(), Some(""));
        });

        app.quit();
        let _ = std::fs::remove_dir_all(root);
    }

    #[::core::prelude::v1::test]
    fn script_library_filters_rows_and_refocuses_reopened_package() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.snippets = serde_json::from_value(serde_json::json!([
                    {"id":"alpha", "label":"Alpha", "command":"echo first"},
                    {"id":"beta", "label":"Beta", "command":"echo second"}
                ])).unwrap();
                vault.replace_payload(payload).unwrap();
                let host: Host = serde_json::from_value(serde_json::json!({
                    "id":"library", "label":"Local", "hostname":"localhost",
                    "protocol":"local", "localShell":"/bin/sh", "localStartDir":root.path()
                })).unwrap();
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                s.refresh_named_rows();
                s.activate_vault_host("library".into(), w, cx);
                s.side_panel_state.open_tool(SidePanelTool::Scripts);
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "sp-scripts-btn-search");
        for (query, expected) in [
            (" ALPHA ", [true, false]),
            ("second", [false, true]),
            ("absent", [false, false]),
            ("", [true, true]),
        ] {
            ui.update(|w, cx| {
                UiInputRegistry::set_value("sp.scripts.search", query, w, cx);
                w.render_frame(cx);
            });
            let visible = ["script-row-alpha", "script-row-beta"].map(|id| ui.debug_bounds(id).is_some());
            assert_eq!(visible, expected, "query {query:?}");
        }
        for name in ["first", "second"] {
            click(&mut ui, "sp-scripts-btn-new-pkg");
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                let field = UiInputRegistry::input(w.window_handle().window_id(), "sp.scripts.new_name", cx).unwrap();
                assert!(field.read(cx).focus_handle(cx).is_focused(w));
            });
            ui.simulate_input(name);
            ui.update(|w, cx| {
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), "sp.scripts.new_name", cx), name);
            });
            let tab = ui.debug_bounds("sp-scripts-tab-running").unwrap();
            ui.simulate_click(tab.center(), gpui_kit::Modifiers::default());
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("sp-scripts-btn-new-pkg").is_some());
        }
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn side_panel_running_tab_view_logs_and_script_run_log_dialog_and_metadata() {
        let root = std::env::temp_dir().join(format!(
            "netcatty-run-logs-{}",
            uuid::Uuid::new_v4()
        ));
        let (app, shell, mut ui) = window(&root);
        app.background_executor.allow_parking();

        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                // Verify ScriptHostMetadata handles telnet/local defaults & address fallback
                let telnet_meta = s.build_script_host_metadata(
                    "s-1",
                    None,
                    "Switch",
                    "admin@sw1.lan",
                    "telnet",
                    cx,
                );
                assert_eq!(telnet_meta.hostname, "sw1.lan");
                assert_eq!(telnet_meta.username, "admin");
                assert_eq!(telnet_meta.port, 23);
                assert_eq!(telnet_meta.protocol, "telnet");

                let local_meta = s.build_script_host_metadata(
                    "s-2",
                    None,
                    "Local",
                    "/bin/sh",
                    "local",
                    cx,
                );
                assert_eq!(local_meta.port, 0);

                // Seed a finished run with full multi-line logs and an empty-log run
                let mut host: Host = serde_json::from_value(serde_json::json!({
                    "id": "log-local",
                    "label": "Log Local",
                    "hostname": "localhost",
                    "protocol": "local",
                    "localShell": "/bin/sh",
                    "localShellArgs": ["-i"],
                    "localStartDir": root,
                }))
                .unwrap();
                host.username = "tester".into();
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                s.refresh_named_rows();
                s.activate_vault_host("log-local".into(), w, cx);
                let sid = s
                    .workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .unwrap();
                s.side_panel_state.open_tool(SidePanelTool::Scripts);
                s.side_panel_state.scripts.runs.push(
                    crate::chrome::side_panel::state::ScriptRunItem {
                        id: "run-with-logs".into(),
                        session_id: sid.clone(),
                        snippet_id: "snip-1".into(),
                        name: "Deploy Check".into(),
                        command: "log('a')".into(),
                        status: UiScriptRunStatus::Completed,
                        started_at: 1000,
                        ended_at: Some(66_000),
                        operations: 4,
                        activity_label: String::new(),
                        progress: None,
                        waiting_for: Some("prompt$".into()),
                        error: None,
                        logs: vec!["line one".into(), "line two".into(), "line three".into()],
                        elapsed: "65.0s".into(),
                        output_preview: "line three".into(),
                    },
                );
                s.side_panel_state.scripts.runs.push(
                    crate::chrome::side_panel::state::ScriptRunItem {
                        id: "run-empty-logs".into(),
                        session_id: sid,
                        snippet_id: "snip-2".into(),
                        name: "Empty Script".into(),
                        command: "".into(),
                        status: UiScriptRunStatus::Stopped,
                        started_at: 2000,
                        ended_at: Some(5000),
                        operations: 1,
                        activity_label: String::new(),
                        progress: None,
                        waiting_for: None,
                        error: Some("Process failed".into()),
                        logs: vec![],
                        elapsed: "3.0s".into(),
                        output_preview: String::new(),
                    },
                );
                cx.notify();
            });
        });
        ui.update(|w, cx| w.render_frame(cx));

        click(&mut ui, "sp-scripts-tab-running");
        // Both runs show View Logs button
        assert!(ui.debug_bounds("sp-script-logs-run-with-logs").is_some());
        assert!(ui.debug_bounds("sp-script-logs-run-empty-logs").is_some());

        click(&mut ui, "sp-script-logs-run-with-logs");
        assert!(ui.debug_bounds("script-run-log-dialog").is_some());
        let pre_bounds = ui.debug_bounds("script-run-log-pre").unwrap();
        assert!(f32::from(pre_bounds.size.height) <= 421.0);

        // Dismiss with Escape via DismissOverlayAction / Escape key
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                assert!(s.dismiss_snippets_or_script_overlays(w, cx));
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("script-run-log-dialog").is_none());

        // Open empty-log failed run and dismiss by clicking dialog backdrop
        click(&mut ui, "sp-script-logs-run-empty-logs");
        assert!(ui.debug_bounds("script-run-log-dialog").is_some());
        assert!(ui.debug_bounds("script-run-log-pre").is_some());
        let backdrop_pt = point(px(4.), px(4.));
        ui.simulate_event(MouseDownEvent {
            position: backdrop_pt,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: backdrop_pt,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("script-run-log-dialog").is_none());

        ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
        ui.run_until_parked();
        app.quit();
        let _ = std::fs::remove_dir_all(root);
    }

    #[::core::prelude::v1::test]
    fn snippet_variable_modals_keep_unclipped_focus_clearance_on_all_edges() {
        let root = std::env::temp_dir().join(format!(
            "netcatty-snip-var-focus-{}",
            uuid::Uuid::new_v4()
        ));
        let (app, shell, mut ui) = window(&root);
        app.background_executor.allow_parking();

        // 1. Seed a local host and a multi-variable snippet (one required, one with default)
        let host_id = "var-local";
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let host: Host = serde_json::from_value(serde_json::json!({
                    "id": host_id,
                    "label": "Var Local",
                    "hostname": "localhost",
                    "protocol": "local",
                    "localShell": "/bin/sh",
                    "localStartDir": root,
                }))
                .unwrap();
                let v = s.vault_runtime.as_mut().unwrap();
                v.upsert_host(host).unwrap();
                v.create_snippet(
                    serde_json::from_value(serde_json::json!({
                        "id": "var-snip",
                        "label": "Deploy Service",
                        "command": "echo {{service}} --env={{env:prod}}",
                        "targets": [host_id],
                    }))
                    .unwrap(),
                )
                .unwrap();
                s.refresh_named_rows();
                s.vault_subpages = s.vault_runtime.as_ref().unwrap().to_ui_subpages();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_nav_section = VaultNavSection::Scripts;
                s.vault_subpages
                    .snippets
                    .apply(SnippetsAction::OpenRunModal("var-snip".into()));
                cx.notify();
            });
            w.render_frame(cx);
        });

        // Verify Vault -> Scripts run modal (`snippets-run-modal`) focus clearance & validation
        let dialog_body = ui.debug_bounds("snippets-run-modal-body").unwrap();
        let vars_card = ui.debug_bounds("snippet-run-vars-card").unwrap();
        let first_var = ui.debug_bounds("snippet-run-var-service").unwrap();
        let second_var = ui.debug_bounds("snippet-run-var-env").unwrap();
        assert!(ui.debug_bounds("snippets-run-preview").is_some());
        for (name, field) in [("service", first_var), ("env", second_var)] {
            for (container_name, container) in
                [("dialog-body", dialog_body), ("vars-card", vars_card)]
            {
                assert!(
                    field.left() - container.left() >= px(4.0),
                    "{name} left clipped in {container_name}: {field:?} vs {container:?}"
                );
                assert!(
                    container.right() - field.right() >= px(4.0),
                    "{name} right clipped in {container_name}: {field:?} vs {container:?}"
                );
                assert!(
                    field.top() - container.top() >= px(4.0),
                    "{name} top clipped in {container_name}: {field:?} vs {container:?}"
                );
                assert!(
                    container.bottom() - field.bottom() >= px(4.0),
                    "{name} bottom clipped in {container_name}: {field:?} vs {container:?}"
                );
            }
        }
        // First variable input should be auto-focused on open; typing fills required value.
        ui.simulate_input("api");
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(
            ui.read(|cx| shell
                .read(cx)
                .vault_subpages
                .snippets
                .run_var_values
                .get("service")
                .cloned()),
            Some("api".into())
        );
        click(&mut ui, "snippets-run-cancel");
        assert!(ui.debug_bounds("snippets-run-modal").is_none());

        // 2. Open local terminal + Side Panel Scripts tab and run the same variable snippet
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.activate_vault_host(host_id.into(), w, cx);
                s.side_panel_state.open_tool(SidePanelTool::Scripts);
                cx.notify();
            });
            w.render_frame(cx);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let connected = ui.read(|cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|sid| s.workspace_controller.sessions.get_session(&sid))
                    .is_some_and(|sess| sess.read(cx).status == netcatty_terminal::SessionStatus::Connected)
            });
            if connected {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "local shell did not connect"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut ui, "script-row-var-snip");
        assert!(ui.debug_bounds("quick-snippet-dialog").is_some());
        assert!(ui.debug_bounds("quick-preview").is_some());
        assert!(ui.debug_bounds("quick-close").is_some());

        // Verify 4-sided focus-ring clearance (>= 4px for 3px ring + 1px border) inside scroll viewport
        let scroll_box = ui.debug_bounds("quick-snippet-fields").unwrap();
        let quick_service = ui.debug_bounds("quick-variable-service").unwrap();
        let quick_env = ui.debug_bounds("quick-variable-env").unwrap();
        for (name, field) in [("service", quick_service), ("env", quick_env)] {
            assert!(
                field.left() - scroll_box.left() >= px(4.0),
                "quick-variable-{name} left focus ring clipped: {field:?} vs {scroll_box:?}"
            );
            assert!(
                scroll_box.right() - field.right() >= px(4.0),
                "quick-variable-{name} right focus ring clipped: {field:?} vs {scroll_box:?}"
            );
            assert!(
                field.top() - scroll_box.top() >= px(4.0),
                "quick-variable-{name} top focus ring clipped: {field:?} vs {scroll_box:?}"
            );
            assert!(
                scroll_box.bottom() - field.bottom() >= px(4.0),
                "quick-variable-{name} bottom focus ring clipped: {field:?} vs {scroll_box:?}"
            );
        }
        // Close button dismisses cleanly
        click(&mut ui, "quick-close");
        assert!(ui.debug_bounds("quick-snippet-dialog").is_none());

        ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
        ui.run_until_parked();
        app.quit();
        let _ = std::fs::remove_dir_all(root);
    }
}
