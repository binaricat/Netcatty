use super::*;

#[::core::prelude::v1::test]
fn port_forward_approvals_are_distinct_and_host_owned() {
    for locale in ["en", "zh-CN", "zh-TW", "es", "ru"] {
        let mut titles = std::collections::HashSet::new();
        for method in [
            "portForward.list",
            "portForward.create",
            "portForward.start",
            "portForward.stop",
            "portForward.delete",
        ] {
            let (title, body) = approval(locale, method).unwrap();
            assert!(titles.insert(title), "duplicate portForward title for {method}");
            assert!(!body.is_empty());
        }
        assert!(approval(locale, "portForward.unknown").is_none());
    }
}

#[cfg(all(feature = "ui-tests", unix))]
mod window {
    use super::*;
    use crate::shell::ui_test_support::{click, test_app, wait, window_with_vault};
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostAuthMethod, HostProtocol as DomainHostProtocol};
    use netcatty_transport::{plugin_host::CommandSelection, traits::PluginHostService};
    use std::io::Write;

    const OWNER: &str = "example.port-forward";

    fn package(path: &std::path::Path) {
        let mut archive = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let manifest: Json = serde_json::from_str(include_str!(
            "../../../../crates/netcatty-transport/src/plugin_host/qjs/port_forward/fixture/netcatty.plugin.json"
        ))
        .unwrap();
        for (name, contents) in [
            ("netcatty.plugin.json", manifest.to_string()),
            (
                "main.js",
                include_str!(
                    "../../../../crates/netcatty-transport/src/plugin_host/qjs/port_forward/fixture/main.js"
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
            id: "host-pf-1".into(),
            label: "DB Bastion".into(),
            hostname: "10.0.0.30".into(),
            port: Some(22),
            username: "dbadmin".into(),
            auth_method: Some(HostAuthMethod::Password),
            protocol: Some(DomainHostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
            ..Host::default()
        };
        vault
            .save_edited_host(ssh_host, Some(Some("pf-secret-password".into())))
            .unwrap();
        vault
    }

    #[::core::prelude::v1::test]
    fn port_forward_crud_permissions_revoke_lock_and_readback() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("port-forward.ncpkg");
        package(&pkg);
        let vault = seed_vault(dir.path());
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
            "vault.metadata",
            "portForward.read",
            "portForward.manage",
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
            wait(ui, "completed portForward request", |_| op.is_finished());
            io.block_on(op).unwrap()
        };

        // 1. Empty initial list
        let initial = run_key(&mut ui, "Ctrl+Shift+L").unwrap();
        assert_eq!(initial["rules"].as_array().unwrap().len(), 0);

        // 2. Bind host-pf-1 durably
        let bind_op = start_key("Ctrl+Shift+A");
        wait(&mut ui, "host picker prompt", |ui| {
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
                s.toggle_plugin_hosts(pid, vec!["host-pf-1".into()]);
                cx.notify();
            })
        });
        let _ = ui.refresh();
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "bind complete", |_| bind_op.is_finished());
        assert!(io.block_on(bind_op).unwrap().is_ok());

        // 3. Separate read vs manage: manage=ask cancel leaves empty, approve creates & persists
        set_mode("portForward.manage", "ask");
        let cancel_create = start_key("Ctrl+Shift+C");
        wait(&mut ui, "create ask prompt", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.ask && p.request.method == "portForward.create")
            })
        });
        click(&mut ui, "plugin-cancel");
        wait(&mut ui, "cancel create done", |_| cancel_create.is_finished());
        assert!(io.block_on(cancel_create).unwrap().is_err());
        assert!(ui.read(|cx| shell.read(cx).vault_subpages.port_forwarding.rules.is_empty()));

        // Mid-flight revoke while ask prompt is open cancels it
        let revoke_create = start_key("Ctrl+Shift+C");
        wait(&mut ui, "create ask prompt for revoke", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.request.ask && p.request.method == "portForward.create")
            })
        });
        set_mode("portForward.manage", "deny");
        wait(&mut ui, "revoked create done", |_| revoke_create.is_finished());
        assert!(io.block_on(revoke_create).unwrap().is_err());

        // Read still works while manage is denied
        assert_eq!(run_key(&mut ui, "Ctrl+Shift+L").unwrap()["rules"].as_array().unwrap().len(), 0);

        // Allow manage and create rule
        set_mode("portForward.manage", "allow");
        let created = run_key(&mut ui, "Ctrl+Shift+C").unwrap();
        assert_eq!(created["ok"], true);
        assert_eq!(created["rule"]["label"], "PG Tunnel");
        assert_eq!(created["rule"]["bindAddress"], "127.0.0.1");
        assert_eq!(created["rule"]["localPort"], 15432);
        assert_eq!(created["rule"]["remoteHost"], "127.0.0.1");
        assert_eq!(created["rule"]["remotePort"], 5432);
        assert_eq!(created["rule"]["hostLabel"], "DB Bastion");
        assert_eq!(created["rule"]["hostname"], "10.0.0.30");
        assert_eq!(created["rule"]["status"], "inactive");
        assert!(!created.to_string().contains("pf-secret-password"));

        // Reopen vault from disk to verify persistence
        let reopened = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
        assert_eq!(reopened.payload().port_forwarding_rules.len(), 1);
        assert_eq!(reopened.payload().port_forwarding_rules[0].label, "PG Tunnel");

        // List returns created rule without secrets
        let listed = run_key(&mut ui, "Ctrl+Shift+L").unwrap();
        assert!(!listed.to_string().contains("pf-secret-password"));
        assert_eq!(listed["rules"].as_array().unwrap().len(), 1);
        assert_eq!(listed["rules"][0]["id"], created["rule"]["id"]);

        // Stop on inactive rule succeeds cleanly
        let stopped = run_key(&mut ui, "Ctrl+Shift+P").unwrap();
        assert_eq!(stopped["ok"], true);
        assert_eq!(stopped["rule"]["status"], "inactive");

        // Delete removes rule and persists deletion
        let deleted = run_key(&mut ui, "Ctrl+Shift+D").unwrap();
        assert_eq!(deleted["ok"], true);
        let reopened_after = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
        assert!(reopened_after.payload().port_forwarding_rules.is_empty());

        // Second delete on now-missing rule returns { ok: false, error }
        let missing = run_key(&mut ui, "Ctrl+Shift+D").unwrap();
        assert_eq!(missing["ok"], false);
        assert!(missing["error"].as_str().is_some());

        // 100-cycle create/list/delete soak verifies zero leaked rules or prompts
        for _ in 0..100 {
            let c = run_key(&mut ui, "Ctrl+Shift+C").unwrap();
            assert_eq!(c["ok"], true);
            let d = run_key(&mut ui, "Ctrl+Shift+D").unwrap();
            assert_eq!(d["ok"], true);
        }
        assert!(ui.read(|cx| {
            let s = shell.read(cx);
            s.vault_subpages.port_forwarding.rules.is_empty() && s.plugin_prompts.is_empty()
        }));

        // Locked vault & disabled plugin block operations
        let locked_binding = host
            .host_contributions("en")
            .unwrap()
            .bindings
            .into_iter()
            .find(|b| b.key == "Ctrl+Shift+L")
            .unwrap();
        host.set_plugins_locked(true);
        assert!(host
            .prepare_plugin_command(CommandSelection::Shortcut(
                locked_binding,
                json!({"netcatty.surface": "keybinding"}),
            ))
            .is_err());
        host.set_plugins_locked(false);

        ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = true));
        assert!(run_key(&mut ui, "Ctrl+Shift+L").is_err());
        ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = false));

        io.block_on(host.set_enabled(OWNER, false)).unwrap();
        assert!(host.host_contributions("en").unwrap().bindings.is_empty());
    }
}
