//! Local import with the original, a same-version comparison and a prerelease.
//! Only run against profiles inside the disposable upgrade harness.
use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::{plugin_host::DefaultPluginHostService, traits::PluginHostService};
use std::{fs, path::PathBuf};

pub(super) async fn replace(
    host: &DefaultPluginHostService,
    name: &str,
    old: &str,
    next: &str,
    enabled: bool,
    rollback: bool,
) {
    let base = PathBuf::from(std::env::var_os("NETCATTY_UPGRADE_PACKAGES").unwrap());
    let owner = format!("com.binaricat.netcatty-{name}");
    let package = format!("{name}.ncpkg");
    let installed = host.list_installed().await.unwrap();
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].id, owner);
    assert_eq!(installed[0].version, old);
    assert_eq!(installed[0].enabled, enabled);
    let path = host.plugins_root().join("data").join(&owner);
    let state = || {
        [
            "storage.json",
            "host-bindings.json",
            "file_bindings.json",
            "secrets.json",
        ]
        .map(|file| {
            let file = path.join(file);
            file.exists().then(|| fs::read(file).unwrap())
        })
    };
    let before = state();
    assert!(before[0].is_some());
    let policy = host.permission_snapshot(&owner, old).unwrap();
    if !rollback {
        let err = host
            .install_ncpkg(&base.join("collision").join(&package))
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("already exists with different contents"),
            "{err}"
        );
        let active = host.list_installed().await.unwrap();
        assert_eq!(active[0].version, old);
        assert_eq!(active[0].enabled, enabled);
        assert!(before == state());
        assert_eq!(
            host.permission_snapshot(&owner, old)
                .unwrap()
                .policy_revision,
            policy.policy_revision
        );
        eprintln!("{name}: rejected same-version replacement without changing data or policy");
    }
    let dir = if rollback { "original" } else { "next" };
    let updated = host
        .install_ncpkg(&base.join(dir).join(&package))
        .await
        .unwrap();
    assert_eq!(updated.version, next);
    assert_eq!(updated.id, owner);
    assert_eq!(updated.enabled, enabled);
    let after = host.permission_snapshot(&owner, next).unwrap();
    assert!(after.grants.is_empty());
    assert_ne!(after.policy_revision, policy.policy_revision);
    assert_eq!(after.policies, policy.policies);
    assert!(
        host.set_permission_mode(&owner, "storage", "deny", &policy.policy_revision)
            .is_err()
    );
    assert!(before == state(), "plugin state changed during replacement");
    eprintln!(
        "{name}: {old} -> {next}, enabled={enabled}, unchanged private data, stale policy edit rejected"
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable Database upgrade profile"]
fn database_package_transition() {
    let packages = PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap());
    let root = match std::env::var("NETCATTY_UPGRADE_PROFILE").unwrap().as_str() {
        "drafts" => packages.join("cold-drafts"),
        "file" => packages.join("sqlite-file/profile"),
        _ => panic!("unexpected profile"),
    };
    replace_database(&root, &std::env::var("NETCATTY_UPGRADE_PHASE").unwrap());
}

pub(super) fn replace_database(root: &std::path::Path, phase: &str) {
    assert!(
        root.join("plugins/data/com.binaricat.netcatty-database/storage.json")
            .is_file()
    );
    let (app, shell, ui) = window(root);
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    assert!(host.plugins_root().starts_with(root));
    let (old, next, rollback) = match phase {
        "forward" => ("0.3.6", "0.3.7-gpui.1", false),
        "rollback" => ("0.3.7-gpui.1", "0.3.6", true),
        _ => panic!("unexpected transition"),
    };
    runtime.block_on(replace(&host, "database", old, next, true, rollback));
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires the original and upgrade Monitor and Database packages"]
fn settings_local_pair_transition() {
    settings_transition(false);
}

#[::core::prelude::v1::test]
#[ignore = "requires both original and upgrade packages"]
fn settings_pending_transition() {
    settings_transition(true);
}

fn settings_transition(pending: bool) {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
    let base = PathBuf::from(std::env::var_os("NETCATTY_UPGRADE_PACKAGES").unwrap());
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    if pending {
        main.simulate_resize(gpui_kit::size(px(1440.), px(1100.)));
        main.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.groups.clear();
                s.ungrouped_hosts = vec![HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: 0,
                    notes: None,
                    avatar: None,
                    id: "pending".into(),
                    label: "Pending".into(),
                    hostname: "pending.invalid".into(),
                    username: "fixture".into(),
                    port: 22,
                    distro: "linux".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: Vec::new(),
                    created_at: 0,
                }];
            })
        });
    }
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-plugins");
    click(&mut settings, "plugins-browse-btn");
    let plugins = [
        (
            "monitor",
            "0.2.6",
            "0.2.7-gpui.1",
            "plugin-toggle-com.binaricat.netcatty-monitor",
            "vault-nav-plugin-vault:com.binaricat.netcatty-monitor.workbench",
            "plugin-button-New Panel",
            "plugin-button-Cancel",
        ),
        (
            "database",
            "0.3.6",
            "0.3.7-gpui.1",
            "plugin-toggle-com.binaricat.netcatty-database",
            "vault-nav-plugin-vault:com.binaricat.netcatty-database.workbench",
            "plugin-button-New Connection",
            "plugin-button-Close",
        ),
    ];
    let mut mounts = [std::rc::Weak::new(), std::rc::Weak::new()];
    for (round, folder) in ["original", "next", "original"].into_iter().enumerate() {
        for (index, (name, original, next, toggle, nav, new, cancel)) in
            plugins.into_iter().enumerate()
        {
            let id = format!("com.binaricat.netcatty-{name}");
            let version = if round == 1 { next } else { original };
            let path = root
                .path()
                .join("plugins/packages-v1")
                .join(&id)
                .join("state.json");
            let installed = |enabled: bool| {
                fs::read(&path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                    .is_some_and(|v| v["active"] == version && v["enabled"] == enabled)
            };
            let stale = pending && round > 0;
            let share = |ui: &mut VisualTestContext| {
                let ids = [
                    "plugin-button-+ ",
                    "plugin-button-+ Add Hosts",
                    "plugin-button-+ Select Vault Hosts",
                ];
                wait_for(ui, |ui| ids.iter().any(|id| ui.debug_bounds(id).is_some()));
                let add = ids
                    .into_iter()
                    .find(|id| ui.debug_bounds(id).is_some())
                    .unwrap();
                click(ui, add);
                wait_for(ui, |ui| {
                    ui.debug_bounds("snippet-target-host-pending").is_some()
                });
                let input = ui.update(|w, cx| {
                    let key = shell
                        .read(cx)
                        .plugin_prompts
                        .front()
                        .unwrap()
                        .picker_input_key(cx);
                    let input = crate::ui_bridge::UiInputRegistry::input(
                        w.window_handle().window_id(),
                        &key,
                        cx,
                    )
                    .unwrap();
                    assert!(input.read(cx).value().is_empty());
                    crate::ui_bridge::UiInputRegistry::focus(&key, w, cx);
                    w.input("pending.invalid", cx);
                    input.downgrade()
                });
                click(ui, "snippet-target-host-pending");
                input
            };
            let output = root.path().join(format!("late-{round}.sqlite"));
            let early_save = stale && index == 1 && round == 1;
            if early_save {
                fs::write(&output, b"keep existing file").unwrap();
            }
            let bindings = root.path().join("plugins/data").join(&id);
            let mut old_search = None;
            if stale {
                eprintln!("opening pending {name} request");
                click(&mut main, nav);
                wait_for(&mut main, |ui| ui.debug_bounds(new).is_some());
                if index == 0 {
                    old_search = Some(share(&mut main));
                    assert!(main.debug_bounds("plugin-approve").is_some());
                } else {
                    let launch = if round == 1 {
                        "plugin-button-Launch Sample SQLite"
                    } else {
                        "plugin-button-Sample SQLite"
                    };
                    wait_for(&mut main, |ui| ui.debug_bounds(launch).is_some());
                    click(&mut main, launch);
                    wait_for(&mut main, |ui| {
                        ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_some()
                    });
                    click(&mut main, "plugin-button-Workbench Tools");
                    click_sqlite_save_as(&mut main);
                    wait_for(&mut main, |_| app.did_prompt_for_new_path());
                }
            }
            eprintln!("settings import {name} {version}");
            wait_for(&mut settings, |ui| {
                ui.debug_bounds("plugins-import-pkg").is_some()
            });
            click(&mut settings, "plugins-import-pkg");
            wait_for(&mut settings, |_| app.did_prompt_for_paths());
            app.simulate_path_prompt_response(|opts| {
                assert!(opts.files && !opts.multiple && !opts.directories);
                Some(vec![base.join(folder).join(format!("{name}.ncpkg"))])
            });
            wait_for(&mut settings, |ui| {
                installed(round != 0) && ui.debug_bounds(toggle).is_some()
            });
            if round == 0 {
                scroll_click(&mut settings, toggle);
                wait_for(&mut settings, |_| installed(true));
            }
            if early_save {
                // Respond before explicitly pumping the main window or waiting for unmount.
                eprintln!(
                    "returning existing path after package activation, mounted={}",
                    mounts[index].upgrade().is_some()
                );
                app.simulate_new_path_selection(|_| Some(output.clone()));
            }
            wait_for(&mut main, |ui| {
                mounts[index].upgrade().is_none() && ui.debug_bounds(nav).is_some()
            });
            if let Some(input) = old_search {
                wait_for(&mut main, |ui| {
                    ui.debug_bounds("snippet-target-scroll").is_none()
                        && input.upgrade().is_none()
                        && ui.read(|cx| shell.read(cx).plugin_prompts.is_empty())
                });
                assert!(!bindings.join("host-bindings.json").exists());
                eprintln!("old host picker and search field released");
            } else if stale && !early_save {
                app.simulate_new_path_selection(|_| Some(output.clone()));
                eprintln!("returned late SQLite destination after replacement");
            }
            if index == 1 || round > 0 {
                assert!(
                    mounts[1 - index].upgrade().is_some(),
                    "unrelated workbench was discarded"
                );
            }
            click(&mut main, nav);
            wait_for(&mut main, |ui| ui.debug_bounds(new).is_some());
            mounts[index] = main.read(|cx| {
                let prefs = cx.global::<VaultNavSidebarPrefs>();
                let page = prefs
                    .plugin_pages
                    .iter()
                    .find(|p| p.plugin_id == id)
                    .unwrap();
                views::mount(&page.plugin_view_id, cx)
            });
            assert!(mounts[index].upgrade().is_some());
            click(&mut main, new);
            wait_for(&mut main, |ui| ui.debug_bounds(cancel).is_some());
            click(&mut main, cancel);
            wait_for(&mut main, |ui| ui.debug_bounds(cancel).is_none());
            if stale && index == 0 {
                let fresh = share(&mut main);
                click(&mut main, "plugin-cancel");
                wait_for(&mut main, |_| fresh.upgrade().is_none());
                assert!(!bindings.join("host-bindings.json").exists());
            } else if stale {
                if early_save {
                    assert_eq!(fs::read(&output).unwrap(), b"keep existing file");
                } else {
                    assert!(!output.exists());
                }
                assert!(!bindings.join("file_bindings.json").exists());
            }
            eprintln!("settings verified {name} {version} enabled and interactive");
        }
    }
    settings.update(|w, _| w.remove_window());
    drop(settings);
    close_plugin_window(app, shell, main);
    assert!(mounts.iter().all(|m| m.upgrade().is_none()));
    if pending {
        let data = root.path().join("plugins/data");
        assert!(
            !data
                .join("com.binaricat.netcatty-monitor/host-bindings.json")
                .exists()
        );
        assert!(
            !data
                .join("com.binaricat.netcatty-database/file_bindings.json")
                .exists()
        );
        assert_eq!(
            fs::read(root.path().join("late-1.sqlite")).unwrap(),
            b"keep existing file"
        );
        assert!(!root.path().join("late-2.sqlite").exists());
    }
}
