use super::*;

#[::core::prelude::v1::test]
fn host_sftp_and_vault_annotation_approvals_are_distinct_and_host_owned() {
    for locale in ["en", "zh-CN", "zh-TW", "es", "ru"] {
        let mut titles = std::collections::HashSet::new();
        for method in [
            "vault.sftp.listDir",
            "vault.sftp.stat",
            "vault.sftp.readFile",
            "vault.sftp.writeFile",
            "vault.sftp.mkdir",
            "vault.sftp.delete",
        ] {
            let (title, body) = approval(locale, method).unwrap();
            assert!(titles.insert(title), "duplicate SFTP title for {method}");
            assert!(!body.is_empty());
        }
        assert!(approval(locale, "vault.sftp.unknown").is_none());

        let mut vault_titles = std::collections::HashSet::new();
        for method in [
            "vault.listGroups",
            "vault.updateHostNotes",
            "vault.updateHostTags",
        ] {
            let (title, body) = super::vault::approval(locale, method).unwrap();
            assert!(vault_titles.insert(title), "duplicate vault title for {method}");
            assert!(!body.is_empty());
        }
        assert!(super::vault::approval(locale, "vault.unknown").is_none());
    }
}

#[cfg(all(feature = "ui-tests", unix))]
mod window {
    use super::*;
    use crate::shell::ui_test_support::{click, test_app, wait, window_with_vault};
    use netcatty_domain::models::{Host, HostAuthMethod, HostProtocol as DomainHostProtocol};
    use netcatty_transport::{plugin_host::CommandSelection, traits::PluginHostService};
    use std::io::Write;

    const OWNER: &str = "example.host-sftp";

    fn package(path: &std::path::Path) {
        let mut archive = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let manifest: Json = serde_json::from_str(include_str!(
            "../../../../crates/netcatty-transport/src/plugin_host/qjs/host_sftp/fixture/netcatty.plugin.json"
        ))
        .unwrap();
        for (name, contents) in [
            ("netcatty.plugin.json", manifest.to_string()),
            (
                "main.js",
                include_str!(
                    "../../../../crates/netcatty-transport/src/plugin_host/qjs/host_sftp/fixture/main.js"
                )
                .to_owned(),
            ),
        ] {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(contents.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
    }

    fn seed_vault(dir: &std::path::Path) -> VaultRuntime {
        let mut vault = VaultRuntime::open_in_dir(dir.to_owned(), true).unwrap();
        let ssh_host = Host {
            id: "host-ssh-1".into(),
            label: "Web 01".into(),
            hostname: "127.0.0.1".into(),
            port: Some(1),
            username: "ubuntu".into(),
            auth_method: Some(HostAuthMethod::Password),
            group: Some("Prod/Web".into()),
            tags: vec!["initial".into()],
            notes: Some("old note".into()),
            protocol: Some(DomainHostProtocol::BuiltIn(
                netcatty_domain::models::BuiltInHostProtocol::Ssh,
            )),
            ..Host::default()
        };
        vault
            .save_edited_host(ssh_host, Some(Some("super-secret-pass".into())))
            .unwrap();

        // Editing a host derives managed membership from a registered SSH group.
        let path = dir.join("config");
        let config = "Host managed\n  HostName 10.0.0.11\n  User ops\n";
        std::fs::write(&path, config).unwrap();
        vault.import_managed_ssh(&path, config, Some("Managed")).unwrap();

        let rdp_host = Host {
            id: "host-rdp-1".into(),
            label: "Win Box".into(),
            hostname: "10.0.0.20".into(),
            port: Some(3389),
            username: "admin".into(),
            group: Some("Windows".into()),
            protocol: Some(DomainHostProtocol::BuiltIn(
                netcatty_domain::models::BuiltInHostProtocol::Rdp,
            )),
            ..Host::default()
        };
        vault.save_edited_host(rdp_host, None).unwrap();
        vault.create_unnamed_group("", "EmptyGroup").unwrap();
        vault
    }

    #[::core::prelude::v1::test]
    fn vault_groups_notes_tags_sftp_approval_revoke_lock_and_readback() {
        exercise_vault(false);
    }

    #[::core::prelude::v1::test]
    fn external_revoke_dismisses_temporary_connection_review() {
        if let Some(path) = std::env::var_os("NETCATTY_TEMP_REVIEW_FIXTURE") {
            use crate::runtime::plugin_host_views as views;
            let root = std::path::PathBuf::from(path);
            assert!(root.join("temporary-review.fixture").is_file());
            let (app, shell, mut ui) = crate::shell::ui_test_support::window(&root);
            let host = ui.read(|cx| {
                let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
                views::controller(Some(profile), cx).unwrap().plugin_host_service()
            });
            assert!(host.plugins_root().starts_with(&root));
            ui.update(|_, cx| views::sync_vault_pages(cx));
            wait(&mut ui, "fixture loaded", |_| host.permission_snapshot(OWNER, "1.0.0").is_ok());
            host.revoke_grants(OWNER).unwrap();
            app.quit();
            return;
        }
        exercise_vault(true);
    }

    fn exercise_vault(external_revoke: bool) {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("host-sftp.ncpkg");
        package(&pkg);
        let vault = seed_vault(dir.path());
        let managed = vault.payload().hosts.iter().find(|h| h.hostname == "10.0.0.11").unwrap();
        assert!(managed.managed_source_id.is_some());
        let managed_id = managed.id.clone();
        let (app, shell, mut ui) = window_with_vault(dir.path(), test_app(), vault);
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&pkg)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();

        let set_mode = |permission: &str, choice: &str| {
            let revision = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, choice, &revision)
                .unwrap();
        };
        for perm in [
            "commands",
            "storage",
            "ui.interact",
            "vault.metadata",
            "vault.write",
            "sftp.read",
            "sftp.write",
        ] {
            set_mode(perm, "allow");
        }

        let start_key = |key: &str| {
            let binding = host
                .host_contributions("en")
                .unwrap()
                .bindings
                .into_iter()
                .find(|b| b.key == key)
                .expect("installed shortcut");
            let execute = host
                .prepare_plugin_command(CommandSelection::Shortcut(
                    binding,
                    json!({"netcatty.surface": "keybinding"}),
                ))
                .unwrap();
            io.spawn_blocking(execute)
        };
        let run_key = |ui: &mut VisualTestContext, key: &str| {
            let op = start_key(key);
            wait(ui, "completed vault/sftp request", |_| op.is_finished());
            io.block_on(op).unwrap()
        };

        // 1. vault.listGroups returns empty custom groups + populated groups without secrets
        let groups_res = run_key(&mut ui, "Ctrl+Shift+1").unwrap();
        let groups_json = groups_res.to_string();
        assert!(!groups_json.contains("super-secret-pass"));
        let groups = groups_res["groups"].as_array().unwrap();
        assert!(groups.iter().any(|g| g["path"] == "EmptyGroup" && g["hostCount"] == 0));
        assert!(groups.iter().any(|g| g["path"] == "Prod/Web" && g["hostCount"] == 1));
        assert!(groups.iter().any(|g| g["path"] == "Managed" && g["hostCount"] == 1));
        assert!(groups.iter().any(|g| g["path"] == "Windows" && g["hostCount"] == 1));

        // Ask must go straight to the picker or connection review. A
        // generic permission sheet cannot replace either decision.
        set_mode("vault.metadata", "ask");
        set_mode("ui.interact", "ask");
        // 2. Bind host-ssh-1 durably via vault.selectHosts
        let bind_op = start_key("Ctrl+Shift+2");
        wait(&mut ui, "host picker prompt", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.method == "vault.selectHosts")
            })
        });
        let prompt_id = ui.read(|cx| shell.read(cx).plugin_prompts.front().unwrap().id);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.toggle_plugin_hosts(prompt_id, vec!["host-ssh-1".into()]);
                cx.notify();
            })
        });
        let _ = ui.refresh();
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "host bind complete", |_| bind_op.is_finished());
        let bound = io.block_on(bind_op).unwrap().unwrap();
        assert_eq!(bound["cancelled"], false);
        assert!(!bound.to_string().contains("super-secret-pass"));

        // Reusing a durable selection must not approve a changed disclosure.
        for scripts in [false, true] {
            let connect = start_key("Ctrl+Shift+9");
            wait(&mut ui, "connection review", |ui| {
                assert!(!connect.is_finished(), "connection request ended before review");
                ui.read(|cx| {
                    shell.read(cx).plugin_prompts.front()
                        .is_some_and(|p| p.request.method == "vault.requestConnect")
                })
            });
            ui.update(|_, cx| {
                shell.update(cx, |s, _| {
                    let review = s.plugin_prompts.front().unwrap().connection.as_ref().unwrap();
                    assert_eq!(review.destination, "ubuntu@127.0.0.1:1 (ssh)");
                    assert_eq!(review.mode_key, "common.terminal");
                    assert_eq!(review.scripts, scripts);
                    if !scripts {
                        let vault = s.vault_runtime.as_mut().unwrap();
                        let mut host = vault.find_domain_host("host-ssh-1").unwrap().clone();
                        host.startup_command = Some("echo fixture".into());
                        vault.save_edited_host(host, None).unwrap();
                    }
                });
            });
            let _ = ui.refresh();
            click(&mut ui, if scripts { "plugin-cancel" } else { "plugin-approve" });
            wait(&mut ui, "connection response", |_| connect.is_finished());
            let result = io.block_on(connect).unwrap();
            if scripts {
                assert_eq!(result.unwrap()["cancelled"], true);
            } else {
                assert!(result.is_err(), "stale confirmation accepted");
            }
        }

        // Database uses a temporary target and expectedRevision instead of
        // Monitor's durable token. Invalid targets must never open a prompt.
        let short = start_key("Ctrl+Shift+0");
        for _ in 0..2 {
            wait(&mut ui, "temporary selection", |ui| {
                assert!(!short.is_finished());
                ui.read(|cx| shell.read(cx).plugin_prompts.front()
                    .is_some_and(|p| p.request.method == "vault.selectHosts"))
            });
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                let id = s.plugin_prompts.front().unwrap().id;
                s.toggle_plugin_hosts(id, vec!["host-ssh-1".into()]);
                cx.notify();
            }));
            let _ = ui.refresh();
            click(&mut ui, "plugin-approve");
        }
        wait(&mut ui, "valid temporary reference", |ui| {
            assert!(!short.is_finished());
            ui.read(|cx| shell.read(cx).plugin_prompts.front()
                .is_some_and(|p| p.connection.is_some()))
        });
        let _ = ui.refresh();
        if external_revoke {
            std::fs::write(dir.path().join("temporary-review.fixture"), b"test").unwrap();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "shell::plugin_requests::host_sftp::tests::window::external_revoke_dismisses_temporary_connection_review", "--test-threads=1"])
                .env("NETCATTY_TEMP_REVIEW_FIXTURE", dir.path())
                .output().unwrap();
            assert!(child.status.success(), "{child:?}");
            assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"), "{child:?}");
            wait(&mut ui, "withdrawn temporary connection", |ui| {
                short.is_finished() && ui.read(|cx| shell.read(cx).plugin_prompts.is_empty())
            });
            assert!(io.block_on(short).unwrap().is_err());
            return;
        }
        click(&mut ui, "plugin-cancel");
        wait(&mut ui, "temporary reference cancelled", |_| short.is_finished());
        assert_eq!(io.block_on(short).unwrap().unwrap()["cancelled"], true);

        set_mode("vault.metadata", "allow");
        // 3. vault.updateHostNotes in ask mode: cancel leaves unchanged, approve persists to disk
        set_mode("vault.write", "ask");
        let notes_cancel = start_key("Ctrl+Shift+3");
        wait(&mut ui, "notes ask prompt", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.ask && p.request.method == "vault.updateHostNotes")
            })
        });
        click(&mut ui, "plugin-cancel");
        wait(&mut ui, "notes cancel finished", |_| notes_cancel.is_finished());
        assert!(io.block_on(notes_cancel).unwrap().is_err());
        assert_eq!(
            ui.read(|cx| shell.read(cx).host_by_id("host-ssh-1").unwrap().notes.clone()),
            Some("old note".into())
        );

        let notes_allow = start_key("Ctrl+Shift+3");
        wait(&mut ui, "notes ask prompt 2", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.ask && p.request.method == "vault.updateHostNotes")
            })
        });
        let _ = ui.refresh();
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "notes allow finished", |_| notes_allow.is_finished());
        assert_eq!(io.block_on(notes_allow).unwrap().unwrap()["updated"], true);

        // 4. vault.updateHostTags in allow mode persists to disk and keeps saved password intact
        set_mode("vault.write", "allow");
        let tags_res = run_key(&mut ui, "Ctrl+Shift+4").unwrap();
        assert_eq!(tags_res["updated"], true);
        let reopened = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
        let saved_host = reopened.find_domain_host("host-ssh-1").unwrap();
        assert_eq!(saved_host.notes.as_deref(), Some("primary-db-node"));
        assert_eq!(saved_host.tags, vec!["prod".to_string(), "db".to_string()]);
        assert_eq!(saved_host.extras.get("gpuiHostPassword"), Some(&json!(true)));
        assert_eq!(
            ui.read(|cx| shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .load_secret("host:password:host-ssh-1")
                .unwrap()),
            Some("super-secret-pass".into())
        );

        // 5. Separate sftp.read vs sftp.write approvals & mid-flight revoke
        set_mode("sftp.read", "allow");
        set_mode("sftp.write", "ask");
        let write_op = start_key("Ctrl+Shift+6");
        wait(&mut ui, "sftp write ask prompt", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.ask && p.request.method == "vault.sftp.writeFile")
            })
        });
        set_mode("sftp.write", "deny");
        wait(&mut ui, "revoked sftp write finishes", |_| write_op.is_finished());
        assert!(io.block_on(write_op).unwrap().is_err());

        // 6. Managed SSH host rejects notes/tags mutation; RDP host rejects SFTP
        let bind_managed = start_key("Ctrl+Shift+2");
        wait(&mut ui, "host picker for managed", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.method == "vault.selectHosts")
            })
        });
        let pid = ui.read(|cx| shell.read(cx).plugin_prompts.front().unwrap().id);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.toggle_plugin_hosts(pid, vec![managed_id]);
                cx.notify();
            })
        });
        let _ = ui.refresh();
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "managed bind complete", |_| bind_managed.is_finished());
        assert!(io.block_on(bind_managed).unwrap().is_ok());
        assert!(run_key(&mut ui, "Ctrl+Shift+3").is_err());
        assert!(run_key(&mut ui, "Ctrl+Shift+4").is_err());

        let bind_rdp = start_key("Ctrl+Shift+2");
        wait(&mut ui, "host picker for rdp", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.method == "vault.selectHosts")
            })
        });
        let pid = ui.read(|cx| shell.read(cx).plugin_prompts.front().unwrap().id);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.toggle_plugin_hosts(pid, vec!["host-rdp-1".into()]);
                cx.notify();
            })
        });
        let _ = ui.refresh();
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "rdp bind complete", |_| bind_rdp.is_finished());
        assert!(io.block_on(bind_rdp).unwrap().is_ok());
        assert!(run_key(&mut ui, "Ctrl+Shift+5").is_err());

        // 7. Revoke host binding, locked vault, and disabled plugin all block calls
        assert_eq!(run_key(&mut ui, "Ctrl+Shift+8").unwrap()["revoked"], true);
        assert!(run_key(&mut ui, "Ctrl+Shift+3").is_err());

        let locked_binding = host
            .host_contributions("en")
            .unwrap()
            .bindings
            .into_iter()
            .find(|b| b.key == "Ctrl+Shift+1")
            .unwrap();
        host.set_plugins_locked(true);
        assert!(host
            .prepare_plugin_command(CommandSelection::Shortcut(
                locked_binding.clone(),
                json!({"netcatty.surface": "keybinding"}),
            ))
            .is_err());
        host.set_plugins_locked(false);

        ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = true));
        assert!(run_key(&mut ui, "Ctrl+Shift+1").is_err());
        ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = false));

        io.block_on(host.set_enabled(OWNER, false)).unwrap();
        assert!(host.host_contributions("en").unwrap().bindings.is_empty());
    }
}
