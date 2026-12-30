use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::traits::PluginHostService;
use serde_json::json;
use std::io::Write;

enum Example {
    App,
    Conditional,
    Hosts,
    Terminals,
    Inputs,
    Display,
    Structured,
    Validation,
}

fn package(path: &std::path::Path, example: Example) {
    let mut manifest = json!({
        "manifestVersion":1,"id":"com.example.preferences","name":"preferences","publisher":"example",
        "version":"1.0.0","displayName":"Preferences","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn"]},
        "activationEvents":[],
        "permissions":{"required":["settings.read"]},
        "contributes":{"settings":[
            {"id":"com.example.preferences.show","label":"Show hints","control":"switch","scope":"application","default":false},
            {"id":"com.example.preferences.alias","label":"Alias","control":"text","scope":"application","default":""},
            {"id":"com.example.preferences.token","label":"Token","control":"password","scope":"application","secret":true},
            {"id":"com.example.preferences.rows","label":"Rows","control":"table","scope":"application","default":[{"name":"first"},{"name":"second"}],"valueSchema":{"type":"array","items":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}}},
            {"id":"com.example.preferences.hidden","label":"Hidden","control":"switch","scope":"application","when":"netcatty.surface == terminal-sidebar"}
        ]}
    });
    if matches!(example, Example::Hosts) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.alias","label":"Alias","control":"text","scope":"host","default":""},
            {"id":"com.example.preferences.device","label":"Device","control":"text","scope":"device","default":""},
            {"id":"com.example.preferences.limit","label":"Limit","control":"number","scope":"host","default":2},
            {"id":"com.example.preferences.mode","label":"Mode","control":"select","scope":"host","default":"light",
             "options":[{"label":"Light","value":"light"},{"label":"Dark","value":"dark"}]},
            {"id":"com.example.preferences.tint","label":"Tint","control":"color","scope":"host","default":"#abcdef"}
        ]);
    }
    if matches!(example, Example::Terminals) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.name","label":"Session","control":"text","scope":"session","default":""},
            {"id":"com.example.preferences.layout","label":"Layout","control":"radio","scope":"workspace","default":"one",
             "options":[{"label":"Single","value":"one"},{"label":"Split","value":"two"}]},
            {"id":"com.example.preferences.flags","label":"Flags","control":"multiselect","scope":"application","default":[],
             "options":[{"label":"Grid","value":"grid"},{"label":"Stats","value":"stats"}]}
        ]);
    }
    if matches!(example, Example::Validation) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.signal","label":"Signal","control":"text","scope":"application","default":""},
            {"id":"com.example.preferences.limit","label":"Limit","control":"number","scope":"application","default":2,"maximum":100},
            {"id":"com.example.preferences.alias","label":"Alias","control":"text","scope":"application","default":"a","pattern":"^[a-z]+$"},
            {"id":"com.example.preferences.notes","label":"Notes","control":"textarea","scope":"application","default":"ok","pattern":"^ok"}
        ]);
    }
    if matches!(example, Example::Inputs) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.file","label":"File","control":"file","scope":"application","default":""},
            {"id":"com.example.preferences.directory","label":"Folder","control":"directory","scope":"application","default":""},
            {"id":"com.example.preferences.hex","label":"Tint","control":"color","scope":"application","default":"#abcd12"},
            {"id":"com.example.preferences.chord","label":"Shortcut","control":"keybinding","scope":"application","default":"ctrl+y"},
            {"id":"com.example.preferences.notes","label":"Notes","control":"textarea","scope":"application","default":""}
        ]);
    }
    if matches!(example, Example::Display) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.font","label":"Typeface","control":"font","scope":"application","default":""},
            {"id":"com.example.preferences.scale","label":"Scale","control":"slider","scope":"application","default":0,"minimum":0,"maximum":0.96,"step":0.1},
            {"id":"com.example.preferences.items","label":"Names","control":"list","scope":"application","default":["red","blue"],
             "valueSchema":{"type":"array","minItems":1,"maxItems":3,"items":{"type":"string"}}}
        ]);
    }
    if matches!(example, Example::Structured) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.items","label":"Names","control":"list","scope":"application","default":["red","blue"],
             "valueSchema":{"type":"array","items":{"type":"string"}}},
            {"id":"com.example.preferences.rows","label":"Rows","control":"table","scope":"application","default":[{"name":"one"},{"name":"two"}],
             "valueSchema":{"type":"array","items":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}}},
            {"id":"com.example.preferences.signal","label":"Signal","control":"text","scope":"application","default":""}
        ]);
    }
    if matches!(example, Example::Conditional) {
        manifest["contributes"]["settings"] = json!([
            {"id":"com.example.preferences.show","label":"Hints","control":"switch","scope":"application","default":false},
            {"id":"com.example.preferences.alias","label":"Alias","control":"text","scope":"application","default":"","when":"org.example.gate.live"},
            {"id":"com.example.preferences.other","label":"Other","control":"text","scope":"application","default":"","when":"!org.example.gate.live"},
            {"id":"com.example.preferences.file","label":"File","control":"file","scope":"application","default":"","when":"org.example.gate.live"}
        ]);
    }
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    writer
        .write_all(b"throw Error('must not start during settings')")
        .unwrap();
    writer.finish().unwrap();
}

const OPEN: &str = "plugin-preferences-com.example.preferences";

fn open_form(
    app: &TestAppContext,
    shell: &Entity<NetcattyShell>,
    main: &mut VisualTestContext,
) -> VisualTestContext {
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, app);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-plugins");
    wait_for(&mut ui, |u| u.debug_bounds(OPEN).is_some());
    scroll_click(&mut ui, OPEN);
    ui
}

#[::core::prelude::v1::test]
fn installed_preferences_edit_reset_reopen_and_revoke() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("demo.ncpkg");
    package(&path, Example::App);
    let (app, shell, mut main) = window(root.path());
    let (host, runtime) = main.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let digest = plugin.extras["archiveSha256"].as_str().unwrap();
    let mut ui = open_form(&app, &shell, &mut main);
    wait_for(&mut ui, |u| u.debug_bounds("pset-0").is_some());
    let (check, _) = host.settings_editor(&plugin.id, digest).unwrap();
    assert_eq!(check.declarations().len(), 4);
    let read = |key: &str| {
        check
            .read(&format!("com.example.preferences.{key}"), None)
            .ok()
            .flatten()
    };
    click(&mut ui, "pset-0");
    wait_for(&mut ui, |_| read("show") == Some(json!(true)));
    let input = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
            let view = root
                .read(cx)
                .view()
                .clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>()
                .unwrap();
            view.read(cx).preference_field(1)
        })
    };
    let alias = input(&mut ui);
    click(&mut ui, "pset-input-1");
    ui.run_until_parked();
    ui.update(|w, cx| {
        assert!(
            alias
                .upgrade()
                .unwrap()
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        )
    });
    ui.simulate_input("中文 alias");
    ui.run_until_parked();
    click(&mut ui, "pset-input-2");
    wait_for(&mut ui, |_| read("alias") == Some(json!("中文 alias")));
    ui.simulate_input("private-test-token");
    ui.run_until_parked();
    click(&mut ui, "pset-input-1");
    wait_for(&mut ui, |_| read("token") == Some(json!(true)));
    // An already-present password can rotate in another editor while the
    // user is typing. The presence flag alone cannot detect this conflict.
    wait_for(&mut ui, |u| setting_state(u, 2) == Some((json!(true), None)));
    click(&mut ui, "pset-input-2");
    ui.simulate_input("stale-local");
    ui.run_until_parked();
    let token = "com.example.preferences.token";
    let revision = || check.read_for_edit(token, None).unwrap().1.unwrap();
    let first = revision();
    check.change(token, None, Some(&json!("other-editor"))).unwrap();
    let second = revision();
    assert!(first.is_string() && second.is_string() && first != second);
    assert_eq!(
        check.change_if_unchanged(token, None, None, &first),
        Err(netcatty_transport::plugin_host::SettingsEditor::CONFLICT)
    );
    check.change("com.example.preferences.alias", None, Some(&json!("refreshed"))).unwrap();
    wait_for(&mut ui, |u| setting_state(u, 1) == Some((json!("refreshed"), None)));
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    wait_for(&mut ui, |u| setting_state(u, 2).is_some());
    assert!(ui.debug_bounds("pset-reload-2").is_some(), "stale password was not rejected");
    assert!(revision() == second);
    assert_eq!(read("token"), Some(json!(true)));
    click(&mut ui, "pset-reload-2");
    wait_for(&mut ui, |u| setting_state(u, 2) == Some((json!(true), None)));
    check.change("com.example.preferences.alias", None, Some(&json!("中文 alias"))).unwrap();
    wait_for(&mut ui, |u| setting_state(u, 1) == Some((json!("中文 alias"), None)));
    click(&mut ui, "pset-reset-2");
    wait_for(&mut ui, |_| read("token") == Some(json!(false)));
    assert!(revision().is_null());
    assert_eq!(
        check.change_if_unchanged(token, None, Some(&json!("stale")), &second),
        Err(netcatty_transport::plugin_host::SettingsEditor::CONFLICT)
    );
    assert_eq!(read("token"), Some(json!(false)));
    click(&mut ui, "pset-3-511-down-0");
    wait_for(&mut ui, |_| {
        read("rows") == Some(json!([{"name":"second"},{"name":"first"}]))
    });
    click(&mut ui, "pset-reset-0");
    wait_for(&mut ui, |_| read("show") == Some(json!(false)));
    let cycles = std::env::var("NETCATTY_PREFERENCES_CYCLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    for n in 1..=cycles {
        let field = input(&mut ui);
        if n == 1 {
            click(&mut ui, "pset-input-1");
            ui.simulate_input("!");
            ui.run_until_parked();
        }
        ui.simulate_keystrokes("escape");
        wait_for(&mut ui, |u| u.debug_bounds("pset-0").is_none());
        finish_input_cycle(&mut ui, n);
        wait_for(&mut ui, |_| field.upgrade().is_none());
        scroll_click(&mut ui, OPEN);
        wait_for(&mut ui, |u| u.debug_bounds("pset-0").is_some());
        assert_eq!(
            read("alias").unwrap().as_str().unwrap().replace("!", ""),
            "中文 alias"
        );
        assert!(read("alias").unwrap().as_str().unwrap().contains("!"));
    }
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    wait_for(&mut ui, |u| u.debug_bounds("pset-0").is_none());
    assert!(check.closed());
    drop(check);
    drop(host);
    drop(shell);
    app.quit();
}

#[::core::prelude::v1::test]
fn scoped_preferences_keep_drafts_through_external_refresh_and_host_change() {
    use netcatty_domain::models::Host;
    const ALIAS: &str = "com.example.preferences.alias";
    const DEVICE: &str = "com.example.preferences.device";
    const LIMIT: &str = "com.example.preferences.limit";
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("scoped.ncpkg");
    package(&path, Example::Hosts);
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for id in ["alpha", "bravo"] {
        vault
            .save_edited_host(
                Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: format!("{id}.invalid"),
                    username: "tester".into(),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
    }
    let app = crate::shell::ui_test_support::test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut main) =
        crate::shell::ui_test_support::window_with_vault(root.path(), app, vault);
    let handle = main.update(|w, _| w.window_handle());
    app.update(|cx| crate::shell::tray::install(handle, shell.clone(), cx));
    let (host, runtime) = main.read(|cx| {
        (
            views::controller(Some(root.path()), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let (other, _changes) = host
        .settings_editor(&plugin.id, plugin.extras["archiveSha256"].as_str().unwrap())
        .unwrap();
    for id in ["alpha", "bravo"] {
        other.change(ALIAS, Some(id), Some(&json!(id))).unwrap();
    }
    let mut ui = open_form(&app, &shell, &mut main);
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-0").is_some());
    let field = |u: &mut VisualTestContext, i| {
        u.update(|w, cx| {
            let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
            let view = root
                .read(cx)
                .view()
                .clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>()
                .unwrap();
            view.read(cx).preference_field(i)
        })
    };
    let text = |u: &mut VisualTestContext, i| {
        let input = field(u, i).upgrade().unwrap();
        u.read(|cx| input.read(cx).value().to_string())
    };
    let first = text(&mut ui, 0);
    assert!(matches!(first.as_str(), "alpha" | "bravo"), "{first:?}");
    let second = if first == "alpha" { "bravo" } else { "alpha" };
    const TINT: &str = "com.example.preferences.tint";
    let tint = |ui: &mut VisualTestContext, id: &str, hex: &str| {
        click(ui, "pset-4-hex");
        ui.simulate_keystrokes("cmd-a");
        if id == first {
            // #112 is valid on its own; keep typing after the short form is persisted.
            ui.simulate_input("#112");
            wait_for(ui, |_| {
                other.read(TINT, Some(id)).unwrap() == Some(json!("#111122"))
            });
            ui.simulate_input("233");
        } else {
            ui.simulate_input(hex);
        }
        wait_for(ui, |_| {
            other.read(TINT, Some(id)).unwrap() == Some(json!(hex))
        });
    };
    tint(&mut ui, &first, "#112233");
    assert_eq!(
        other.read(TINT, Some(second)).unwrap(),
        Some(json!("#abcdef"))
    );
    let edit = field(&mut ui, 0);
    click(&mut ui, "pset-input-0");
    ui.simulate_input("本地");
    ui.run_until_parked();
    let draft = text(&mut ui, 0);
    assert!(draft.contains("本地"));
    other
        .change(ALIAS, Some(&first), Some(&json!("external")))
        .unwrap();
    other.change(DEVICE, None, Some(&json!("sync"))).unwrap();
    wait_for(&mut ui, |u| text(u, 1) == "sync");
    assert_eq!(text(&mut ui, 0), draft, "refresh destroyed local input");
    assert!(edit.upgrade().is_some());
    ui.simulate_keystrokes("enter");
    wait_for(&mut ui, |u| u.debug_bounds("pset-keep-0").is_some());
    assert_eq!(other.read(ALIAS, Some(&first)).unwrap(), Some(json!("external")));
    assert_eq!(text(&mut ui, 0), draft);
    click(&mut ui, "pset-keep-0");
    wait_for(&mut ui, |u| setting_state(u, 0) == Some((json!(draft), None)));
    click(&mut ui, "pset-scope-host");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-scope-host-popover-option-1").is_some()
    });
    click(&mut ui, "pset-scope-host-popover-option-1");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-input-0").is_some() && text(u, 0) == second
    });
    assert_eq!(other.read(ALIAS, Some(&first)).unwrap(), Some(json!(draft)));
    assert_eq!(
        other.read(ALIAS, Some(second)).unwrap(),
        Some(json!(second))
    );
    assert_eq!(text(&mut ui, 1), "sync");
    tint(&mut ui, second, "#445566");
    assert_eq!(
        other.read(TINT, Some(&first)).unwrap(),
        Some(json!("#112233"))
    );
    const MODE: &str = "com.example.preferences.mode";
    click(&mut ui, "pset-3");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-3-popover-option-1").is_some()
    });
    click(&mut ui, "pset-3-popover-option-1");
    wait_for(&mut ui, |_| {
        other.read(MODE, Some(second)).unwrap() == Some(json!("dark"))
    });
    assert_eq!(
        other.read(MODE, Some(&first)).unwrap(),
        Some(json!("light"))
    );
    click(&mut ui, "pset-input-2");
    ui.simulate_keystrokes("cmd-a");
    ui.simulate_input("oops");
    ui.run_until_parked();
    let choose_host = |u: &mut VisualTestContext, option| {
        click(u, "pset-scope-host");
        click(u, option);
        u.run_until_parked();
    };
    choose_host(&mut ui, "pset-scope-host-popover-option-0");
    assert_eq!(text(&mut ui, 0), second);
    assert_eq!(text(&mut ui, 2), "oops");
    assert_eq!(other.read(LIMIT, Some(second)).unwrap(), Some(json!(2)));
    // Correcting an invalid draft to the original value must unlock switching.
    click(&mut ui, "pset-input-2");
    ui.simulate_keystrokes("cmd-a");
    ui.simulate_input("2");
    ui.run_until_parked();
    choose_host(&mut ui, "pset-scope-host-popover-option-0");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-input-0").is_some() && text(u, 0) == draft
    });
    choose_host(&mut ui, "pset-scope-host-popover-option-1");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-input-0").is_some() && text(u, 0) == second
    });
    click(&mut ui, "pset-input-2");
    ui.simulate_keystrokes("cmd-a");
    ui.simulate_input("37");
    ui.run_until_parked();
    ui.simulate_keystrokes("escape");
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-2").is_none());
    assert_eq!(other.read(LIMIT, Some(second)).unwrap(), Some(json!(37)));
    assert_eq!(other.read(LIMIT, Some(&first)).unwrap(), Some(json!(2)));
    scroll_click(&mut ui, OPEN);
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-0").is_some());
    click(&mut ui, "pset-input-0");
    ui.simulate_input("deleted host draft");
    ui.run_until_parked();
    main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .delete_host(&first)
                    .unwrap()
            );
            cx.notify();
        })
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("pset-input-0").is_none());
    assert!(ui.debug_bounds("pset-input-2").is_none());
    click(&mut ui, "pset-input-1");
    ui.simulate_input("device");
    ui.run_until_parked();
    ui.simulate_keystrokes("escape");
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-1").is_none());
    assert_eq!(other.read(ALIAS, Some(&first)).unwrap(), Some(json!(draft)));
    assert_eq!(
        other.read(ALIAS, Some(second)).unwrap(),
        Some(json!(second))
    );
    assert!(
        other
            .read(DEVICE, None)
            .unwrap()
            .unwrap()
            .as_str()
            .unwrap()
            .contains("device")
    );
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    app.quit();
}

#[::core::prelude::v1::test]
fn session_and_workspace_preferences_switch_independently() {
    const SESSION: &str = "com.example.preferences.name";
    const LAYOUT: &str = "com.example.preferences.layout";
    const FLAGS: &str = "com.example.preferences.flags";
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("terminals.ncpkg");
    package(&path, Example::Terminals);
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, _| w.window_handle());
    app.update(|cx| crate::shell::tray::install(handle, shell.clone(), cx));
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for _ in 0..2 {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.on_split_action(true, cx);
            }
        })
    });
    main.run_until_parked();
    let (workspaces, sessions) =
        main.read(|cx| crate::shell::plugin_setting_targets(shell.read(cx), cx));
    assert_eq!(workspaces.len(), 2);
    assert_eq!(sessions.len(), 4);
    let (host, runtime) = main.read(|cx| {
        (
            views::controller(Some(root.path()), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let (other, _changes) = host
        .settings_editor(&plugin.id, plugin.extras["archiveSha256"].as_str().unwrap())
        .unwrap();
    let mut ui = open_form(&app, &shell, &mut main);
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-0").is_some());
    click(&mut ui, "pset-input-0");
    ui.simulate_input("会话 A");
    ui.run_until_parked();
    click(&mut ui, "pset-scope-session");
    click(&mut ui, "pset-scope-session-popover-option-1");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-input-0").is_some()
            && other.read(SESSION, Some(&sessions[0].0)).unwrap() == Some(json!("会话 A"))
    });
    click(&mut ui, "pset-input-0");
    ui.simulate_input("B");
    ui.run_until_parked();
    click(&mut ui, "pset-scope-workspace");
    click(&mut ui, "pset-scope-workspace-popover-option-1");
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-1-1").is_some()
            && other.read(SESSION, Some(&sessions[1].0)).unwrap() == Some(json!("B"))
    });
    click(&mut ui, "pset-1-1");
    wait_for(&mut ui, |_| {
        other.read(LAYOUT, Some(&workspaces[1].0)).unwrap() == Some(json!("two"))
    });
    assert_eq!(
        other.read(LAYOUT, Some(&workspaces[0].0)).unwrap(),
        Some(json!("one"))
    );
    click(&mut ui, "pset-2-0");
    wait_for(&mut ui, |_| {
        other.read(FLAGS, None).unwrap() == Some(json!(["grid"]))
    });
    click(&mut ui, "pset-2-1");
    wait_for(&mut ui, |_| {
        other.read(FLAGS, None).unwrap() == Some(json!(["grid", "stats"]))
    });
    click(&mut ui, "pset-reset-0");
    wait_for(&mut ui, |_| {
        other.read(SESSION, Some(&sessions[1].0)).unwrap() == Some(json!(""))
    });
    assert_eq!(
        other.read(SESSION, Some(&sessions[0].0)).unwrap(),
        Some(json!("会话 A"))
    );
    for (id, _) in &sessions[2..] {
        assert_eq!(other.read(SESSION, Some(id)).unwrap(), Some(json!("")));
    }
    click(&mut ui, "pset-input-0");
    ui.simulate_input("closed session draft");
    ui.run_until_parked();
    main.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&workspaces[0].0, cx)));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "pset-1-0");
    wait_for(&mut ui, |_| {
        other.read(LAYOUT, Some(&workspaces[1].0)).unwrap() == Some(json!("one"))
    });
    assert_eq!(
        other.read(SESSION, Some(&sessions[1].0)).unwrap(),
        Some(json!(""))
    );
    assert!(ui.debug_bounds("pset-input-0").is_none());
    click(&mut ui, "pset-scope-session");
    click(&mut ui, "pset-scope-session-popover-option-0");
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-0").is_some());
    click(&mut ui, "pset-input-0");
    ui.simulate_input("remaining");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    wait_for(&mut ui, |_| {
        other.read(SESSION, Some(&sessions[2].0)).unwrap() == Some(json!("remaining"))
    });
    click(&mut ui, "pset-1-1");
    wait_for(&mut ui, |_| {
        other.read(LAYOUT, Some(&workspaces[1].0)).unwrap() == Some(json!("two"))
    });
    main.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&workspaces[1].0, cx)));
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-scope-session").is_none()
            && u.debug_bounds("pset-scope-workspace").is_none()
            && u.debug_bounds("pset-input-0").is_none()
            && u.debug_bounds("pset-1-1").is_none()
            && u.debug_bounds("pset-2-0").is_some()
    });
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            s.on_split_action(true, cx);
        })
    });
    wait_for(&mut ui, |u| {
        u.debug_bounds("pset-scope-session").is_some()
            && u.debug_bounds("pset-scope-workspace").is_some()
    });
    assert!(ui.debug_bounds("pset-input-0").is_none());
    click(&mut ui, "pset-scope-session");
    click(&mut ui, "pset-scope-session-popover-option-0");
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-0").is_some());
    assert!(ui.debug_bounds("pset-1-1").is_none());
    click(&mut ui, "pset-scope-workspace");
    click(&mut ui, "pset-scope-workspace-popover-option-0");
    wait_for(&mut ui, |u| u.debug_bounds("pset-1-1").is_some());
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    wait_for(&mut ui, |u| u.debug_bounds("pset-input-0").is_none());
    app.quit();
}

fn exercise_controls(
    example: Example,
    check: impl FnOnce(
        &mut VisualTestContext,
        &std::path::Path,
        &dyn Fn(&str) -> serde_json::Value,
        &netcatty_transport::plugin_host::SettingsEditor,
    ),
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("inputs.ncpkg");
    package(&path, example);
    #[cfg(target_os = "macos")]
    let app = TestAppContext::build_with_text_system(
        gpui_kit::TestDispatcher::new(0),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    #[cfg(not(target_os = "macos"))]
    let app = crate::shell::ui_test_support::test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut main) = crate::shell::ui_test_support::window_with_app(root.path(), app);
    #[cfg(not(target_os = "macos"))]
    main.update(|_, cx| {
        crate::theme::terminal_appearance::replace_available_fonts(
            vec!["Test Sans".into(), "Test Mono".into()],
            cx,
        );
    });
    let (host, runtime) = main.read(|cx| {
        (
            views::controller(Some(root.path()), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let (other, _changes) = host
        .settings_editor(&plugin.id, plugin.extras["archiveSha256"].as_str().unwrap())
        .unwrap();
    let read = |key: &str| {
        other
            .read(&format!("com.example.preferences.{key}"), None)
            .unwrap()
            .unwrap()
    };
    let mut ui = open_form(&app, &shell, &mut main);
    wait_for(&mut ui, |u| u.debug_bounds("pset-reset-0").is_some());
    check(&mut ui, root.path(), &read, &other);
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    wait_for(&mut ui, |u| u.debug_bounds("pset-reset-0").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn preference_paths_color_shortcut_and_multiline_use_real_controls() {
    exercise_controls(Example::Inputs, |ui, root, read, _| {
        let folder = root.join("测试 folder");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("空 格.txt");
        std::fs::write(&file, "fixture").unwrap();
        for (button, key, chosen, is_file) in [
            ("pset-0", "file", &file, true),
            ("pset-1", "directory", &folder, false),
        ] {
            click(ui, button);
            ui.cx.simulate_path_prompt_response(|opts| {
                assert_eq!(
                    (opts.files, opts.directories, opts.multiple),
                    (is_file, !is_file, false)
                );
                Some(vec![chosen.clone()])
            });
            wait_for(ui, |_| read(key) == json!(chosen));
            click(ui, button);
            ui.cx.simulate_path_prompt_response(|_| None);
            ui.run_until_parked();
            assert_eq!(read(key), json!(chosen));
        }
        click(ui, "pset-2-hex");
        ui.simulate_keystrokes("cmd-a");
        ui.simulate_input("#2a7");
        wait_for(ui, |_| read("hex") == json!("#22aa77"));
        click(ui, "pset-3");
        ui.simulate_keystrokes("ctrl-shift-k");
        wait_for(ui, |_| read("chord") == json!("ctrl+shift+k"));
        click(ui, "pset-input-4");
        ui.simulate_input("第一行\nsecond");
        ui.run_until_parked();
        click(ui, "pset-3");
        wait_for(ui, |_| read("notes") == json!("第一行\nsecond"));
        click(ui, "pset-reset-3");
        wait_for(ui, |_| read("chord") == json!("ctrl+y"));
        // A delayed picker response must not affect a later dialog for the same plugin.
        click(ui, "pset-0");
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        assert_eq!(read("chord"), json!("ctrl+y"));
        wait_for(ui, |u| u.debug_bounds("pset-0").is_none());
        scroll_click(ui, OPEN);
        wait_for(ui, |u| u.debug_bounds("pset-0").is_some());
        ui.cx
            .simulate_path_prompt_response(|_| Some(vec![root.join("inputs.ncpkg")]));
        ui.run_until_parked();
        assert_eq!(read("file"), json!(file));
    });
}

#[::core::prelude::v1::test]
fn preference_font_slider_and_bounded_list_round_trip() {
    exercise_controls(Example::Display, |ui, _, read, _| {
        wait_for(ui, |u| {
            u.read(|cx| {
                crate::theme::terminal_appearance::try_system_font_snapshot(cx)
                    .is_some_and(|s| s.loaded)
            })
        });
        let fonts = ui.read(|cx| {
            crate::theme::terminal_appearance::try_system_font_snapshot(cx)
                .unwrap()
                .families
        });
        assert!(!fonts.is_empty());
        click(ui, "pset-0");
        wait_for(ui, |u| u.debug_bounds("pset-0-popover-option-0").is_some());
        click(ui, "pset-0-popover-option-0");
        wait_for(ui, |_| read("font") == json!(fonts[0]));
        click(ui, "pset-slider-1");
        for (key, expected) in [("", 0.5), ("pageup", 0.6), ("end", 0.9), ("home", 0.), ("right", 0.1)] {
            if !key.is_empty() {
                ui.simulate_keystrokes(key);
            }
            wait_for(ui, |u| setting_state(u, 1) == Some((json!(expected), None)));
            assert_eq!(read("scale"), json!(0), "slider persisted before blur");
        }
        ui.simulate_keystrokes("tab");
        wait_for(ui, |_| read("scale") == json!(0.1));
        click(ui, "pset-2-511-down-0");
        wait_for(ui, |_| read("items") == json!(["blue", "red"]));
        click(ui, "pset-2-511-add");
        wait_for(ui, |_| read("items") == json!(["blue", "red", ""]));
        click(ui, "pset-2-511-add");
        ui.run_until_parked();
        assert_eq!(read("items"), json!(["blue", "red", ""]));
        click(ui, "pset-2-511-delete-1");
        wait_for(ui, |_| read("items") == json!(["blue", ""]));
        click(ui, "pset-reset-2");
        wait_for(ui, |_| read("items") == json!(["red", "blue"]));
    });
}

#[::core::prelude::v1::test]
fn structured_drafts_never_overwrite_concurrent_replacements() {
    exercise_controls(Example::Structured, |ui, _, read, other| {
        for (key, field, blur, refresh, remote, latest, expected) in [
            (
                "items",
                "pset-0-510-input",
                "pset-0-509-input",
                "pset-reload-0",
                json!(["red", "remote"]),
                json!(["red", "latest"]),
                json!(["edited", "latest"]),
            ),
            (
                "rows",
                "pset-1-509-input",
                "pset-1-507-input",
                "pset-reload-1",
                json!([{"name":"two"},{"name":"one"}]),
                json!([{"name":"two"},{"name":"latest"}]),
                json!([{"name":"edited"},{"name":"latest"}]),
            ),
        ] {
            wait_for(ui, |u| u.debug_bounds(field).is_some());
            click(ui, field);
            ui.simulate_keystrokes("cmd-a");
            ui.simulate_input("local");
            ui.run_until_parked();
            let current = |u: &mut VisualTestContext, index: usize| {
                u.update(|w, cx| {
                    let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
                    let view = root
                        .read(cx)
                        .view()
                        .clone()
                        .downcast::<crate::chrome::settings::SettingsWindowView>()
                        .unwrap();
                    let edit = view.read(cx).preference_field(index).upgrade().unwrap();
                    (
                        edit.read(cx).value().to_string(),
                        edit.read(cx).focus_handle(cx).is_focused(w),
                    )
                })
            };
            let index = if key == "items" { 0 } else { 1 };
            assert_eq!(
                current(ui, index),
                ("local".into(), true),
                "{key} {:?}",
                ui.debug_bounds(field)
            );
            other
                .change(
                    &format!("com.example.preferences.{key}"),
                    None,
                    Some(&remote),
                )
                .unwrap();
            ui.run_until_parked();
            assert_eq!(current(ui, index), ("local".into(), true));
            ui.simulate_keystrokes("enter");
            wait_for(ui, |u| u.debug_bounds(refresh).is_some());
            assert_eq!(
                current(ui, index).0,
                "local",
                "conflict discarded {key} draft"
            );
            assert_eq!(
                read(key),
                remote,
                "local write replaced concurrent edits to {key}"
            );
            other
                .change(
                    &format!("com.example.preferences.{key}"),
                    None,
                    Some(&latest),
                )
                .unwrap();
            other
                .change("com.example.preferences.signal", None, Some(&json!(key)))
                .unwrap();
            // The marker proves the form processed a refresh while the conflict was open.
            wait_for(ui, |u| current(u, 2).0 == key);
            assert_eq!(current(ui, index).0, "local");
            assert!(ui.debug_bounds(refresh).is_some());
            click(ui, refresh);
            wait_for(ui, |u| {
                u.debug_bounds(refresh).is_none() && u.debug_bounds(field).is_some()
            });
            click(ui, field);
            ui.simulate_keystrokes("cmd-a");
            ui.simulate_input("edited");
            ui.run_until_parked();
            click(ui, blur);
            wait_for(ui, |_| read(key) == expected);
        }
    });
}

#[::core::prelude::v1::test]
fn preference_color_drag_commits_and_releases_picker() {
    use gpui_kit::component::color_picker::ColorPickerState;
    use gpui_kit::{MouseButton, point};
    use std::{cell::RefCell, rc::Rc};

    exercise_controls(Example::Inputs, |ui, _, read, _| {
        ui.simulate_keystrokes("escape");
        wait_for(ui, |u| u.debug_bounds("pset-2-swatch").is_none());
        let pickers = Rc::new(RefCell::new(Vec::new()));
        let seen = pickers.clone();
        let _observe = ui.update(|_, cx| {
            cx.observe_new::<ColorPickerState>(move |_, _, cx| {
                seen.borrow_mut().push(cx.weak_entity())
            })
        });
        scroll_click(ui, OPEN);
        wait_for(ui, |u| u.debug_bounds("pset-2-swatch").is_some());
        click(ui, "pset-2-swatch");
        let picker = ui.read(|cx| {
            pickers
                .borrow()
                .iter()
                .filter_map(|weak| weak.upgrade())
                .find(|p| p.read(cx).is_open())
                .expect("open color picker")
        });
        let tab = ui.update(|w, cx| {
            w.render_frame(cx);
            gpui_kit::base::test_support::snapshots(w)
                .into_iter()
                .find(|node| node.visible() && node.label() == Some("HSLA"))
                .expect("HSLA tab")
                .bounds()
                .center()
        });
        ui.simulate_click(tab, Modifiers::default());
        wait_for(ui, |u| u.read(|cx| picker.read(cx).active_tab() == 1));
        let track = ui.read(|cx| picker.read(cx).sliders().lightness().clone());
        wait_for(ui, |u| {
            u.read(|cx| track.read(cx).bounds().size.width > px(20.))
        });
        let b = ui.read(|cx| track.read(cx).bounds());
        let start = point(b.left() + b.size.width * 0.47, b.center().y);
        let m = Modifiers::default();
        ui.simulate_mouse_down(start, MouseButton::Left, m);
        for x in [0.3, 0.2, 0.1, 0.] {
            ui.simulate_mouse_move(
                point(b.left() + b.size.width * x, b.center().y),
                MouseButton::Left,
                m,
            );
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        ui.simulate_mouse_up(point(b.left(), b.center().y), MouseButton::Left, m);
        ui.run_until_parked();
        wait_for(ui, |_| read("hex") == json!("#000000"));
        assert_eq!(ui.read(|cx| track.read(cx).value().start()), 0.);
        let b = ui.read(|cx| track.read(cx).bounds());
        ui.simulate_mouse_down(point(b.left() + px(1.), b.center().y), MouseButton::Left, m);
        for x in [0.25, 0.5, 0.75, 1.] {
            ui.simulate_mouse_move(
                point(b.left() + b.size.width * x, b.center().y),
                MouseButton::Left,
                m,
            );
        }
        ui.simulate_mouse_up(point(b.right(), b.center().y), MouseButton::Left, m);
        wait_for(ui, |_| read("hex") == json!("#ffffff"));
        assert_eq!(ui.read(|cx| track.read(cx).value().start()), 1.);
        assert!(ui.read(|cx| picker.read(cx).is_open()));
        ui.simulate_keystrokes("escape");
        wait_for(ui, |u| !u.read(|cx| picker.read(cx).is_open()));
        assert!(ui.debug_bounds("pset-2-swatch").is_some());
        drop(track);
        drop(picker);
        ui.simulate_keystrokes("escape");
        wait_for(ui, |u| u.debug_bounds("pset-2-swatch").is_none());
        wait_for(ui, |_| {
            pickers.borrow().iter().all(|p| p.upgrade().is_none())
        });
        scroll_click(ui, OPEN);
        wait_for(ui, |u| u.debug_bounds("pset-2-swatch").is_some());
        assert_eq!(read("hex"), json!("#ffffff"));
        click(ui, "pset-reset-2");
        wait_for(ui, |_| read("hex") == json!("#abcd12"));
    });
}

#[::core::prelude::v1::test]
fn conditional_settings_follow_view_lifetime_and_keep_only_visible_writes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("demo.ncpkg");
    package(&path, Example::Conditional);
    let (app, shell, mut main) = window(root.path());
    let (host, runtime) = main.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let digest = plugin.extras["archiveSha256"].as_str().unwrap();
    let gate = root.path().join("gate.ncpkg");
    let manifest = json!({
        "manifestVersion":1,"id":"org.example.gate","name":"gate","publisher":"example",
        "version":"1.0.0","displayName":"Gate","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn"]},
        "activationEvents":["onView:org.example.gate.output"],
        "permissions":{"required":["views"]},
        "contributes":{"views":[{"id":"org.example.gate.output","location":"panel","title":"Gate"}]}
    });
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&gate).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("netcatty.plugin.json", options).unwrap();
    zip.write_all(manifest.to_string().as_bytes()).unwrap();
    zip.start_file("index.js", options).unwrap();
    zip.write_all(
        br#"
export default {activate(api) {
 api.subscriptions.add(api.views.onDidReceiveMessage("org.example.gate.output",m=>{
   if(m.kind==="host-ui.open")api.contextKeys.set("org.example.gate.live", true);
 }));
}};
"#,
    )
    .unwrap();
    zip.finish().unwrap();
    let gate = runtime.block_on(host.install_ncpkg(&gate)).unwrap();
    runtime.block_on(host.set_enabled(&gate.id, true)).unwrap();
    let open = || {
        host.open_host_view(
            &gate.id,
            "org.example.gate.output",
            "panel:gate",
            json!(null),
        )
        .unwrap()
    };
    let mut ui = open_form(&app, &shell, &mut main);
    wait_for(&mut ui, |u| u.debug_bounds("pset-0").is_some());

    let visible = |u: &mut VisualTestContext, on: bool| {
        wait_for(u, |u| {
            u.debug_bounds("pset-input-1").is_some() == on
                && u.debug_bounds("pset-input-2").is_some() != on
        });
    };
    visible(&mut ui, false);
    let view = open();
    visible(&mut ui, true);
    let (check, _) = host.settings_editor(&plugin.id, digest).unwrap();
    // Returning to the same condition must not revive an old path panel.
    click(&mut ui, "pset-3");
    drop(view);
    visible(&mut ui, false);
    let view = open();
    visible(&mut ui, true);
    ui.cx
        .simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    ui.run_until_parked();
    wait_for(&mut ui, |u| setting_state(u, 3).is_some());
    assert_eq!(
        check.read("com.example.preferences.file", None).unwrap(),
        Some(json!(""))
    );
    let key = "com.example.preferences.alias";
    click(&mut ui, "pset-input-1");
    ui.simulate_input("draft");
    ui.run_until_parked();
    drop(view);
    visible(&mut ui, false);
    assert!(check.read(key, None).is_err());
    assert!(check.change(key, None, Some(&json!("stale"))).is_err());
    let view = open();
    visible(&mut ui, true);
    assert_eq!(check.read(key, None).unwrap(), Some(json!("")));
    click(&mut ui, "pset-input-1");
    click(&mut ui, "pset-0");
    wait_for(&mut ui, |_| {
        check.read(key, None).unwrap() == Some(json!("draft"))
    });
    click(&mut ui, "pset-input-1");
    ui.simulate_input("discard");
    ui.run_until_parked();
    drop(view);
    visible(&mut ui, false);
    ui.simulate_keystrokes("escape");
    wait_for(&mut ui, |u| u.debug_bounds("pset-0").is_none());
    let _view = open();
    wait_for(&mut ui, |_| {
        check.read(key, None).ok().flatten() == Some(json!("draft"))
    });
}

fn setting_state(
    ui: &mut VisualTestContext,
    index: usize,
) -> Option<(serde_json::Value, Option<String>)> {
    ui.update(|w, cx| {
        let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
        let view = root
            .read(cx)
            .view()
            .clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>()
            .unwrap();
        view.read(cx).preference_snapshot(index, cx)
    })
}

#[::core::prelude::v1::test]
fn preference_path_picker_cannot_replace_a_concurrent_edit() {
    exercise_controls(Example::Inputs, |ui, root, read, other| {
        for (index, key, button, reload) in [
            (0, "file", "pset-0", "pset-reload-0"),
            (1, "directory", "pset-1", "pset-reload-1"),
        ] {
            let local = root.join(format!("本地 {key}"));
            if index == 0 {
                std::fs::write(&local, "example").unwrap();
            } else {
                std::fs::create_dir(&local).unwrap();
            }
            let remote = json!(root.join(format!("外部 {key}")));
            click(ui, button);
            other
                .change(
                    &format!("com.example.preferences.{key}"),
                    None,
                    Some(&remote),
                )
                .unwrap();
            // Let the form observe the external write before the panel returns.
            wait_for(ui, |u| setting_state(u, index) == Some((remote.clone(), None)));
            ui.cx
                .simulate_path_prompt_response(|_| Some(vec![local.clone()]));
            wait_for(ui, |u| {
                assert_eq!(read(key), remote, "late chooser replaced {key}");
                u.debug_bounds(reload).is_some()
            });
            assert_eq!(setting_state(ui, index).unwrap().0, json!(local));
            click(ui, reload);
            wait_for(ui, |u| setting_state(u, index) == Some((remote.clone(), None)));
            click(ui, button);
            ui.cx
                .simulate_path_prompt_response(|_| Some(vec![local.clone()]));
            wait_for(ui, |u| setting_state(u, index) == Some((json!(local), None)));
            assert_eq!(read(key), json!(local));
        }
    });
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn preference_path_picker_rejects_non_utf8_and_recovers() {
    use std::os::unix::ffi::OsStringExt;
    exercise_controls(Example::Inputs, |ui, root, read, _| {
        let invalid = root.join(std::ffi::OsString::from_vec(vec![b'x', 0xff]));
        // APFS cannot create this name. Inject the raw Unix picker reply directly.
        click(ui, "pset-0");
        ui.cx.simulate_path_prompt_response(|_| Some(vec![invalid]));
        wait_for(ui, |u| setting_state(u, 0).is_some_and(|(_, e)| e.is_some()));
        assert_eq!(read("file"), json!(""));
        let valid = root.join("正常.txt");
        std::fs::write(&valid, "fixture").unwrap();
        click(ui, "pset-0");
        ui.cx
            .simulate_path_prompt_response(|_| Some(vec![valid.clone()]));
        wait_for(ui, |u| setting_state(u, 0) == Some((json!(valid), None)));
        assert_eq!(read("file"), json!(valid));
    });
}

#[::core::prelude::v1::test]
fn preference_path_picker_expires_on_reset_and_reopen() {
    exercise_controls(Example::Inputs, |ui, root, read, other| {
        let file = root.join("stale.txt");
        std::fs::write(&file, "fixture").unwrap();
        for reopen in [false, true] {
            let saved = json!(root.join("original.txt"));
            other
                .change("com.example.preferences.file", None, Some(&saved))
                .unwrap();
            wait_for(ui, |u| setting_state(u, 0) == Some((saved.clone(), None)));
            click(ui, "pset-0");
            if reopen {
                ui.simulate_keystrokes("escape");
                wait_for(ui, |u| u.debug_bounds("pset-reset-0").is_none());
                scroll_click(ui, OPEN);
            } else {
                click(ui, "pset-reset-0");
            }
            let expected = if reopen { saved } else { json!("") };
            wait_for(ui, |u| setting_state(u, 0) == Some((expected.clone(), None)));
            ui.cx
                .simulate_path_prompt_response(|_| Some(vec![file.clone()]));
            ui.run_until_parked();
            wait_for(ui, |u| setting_state(u, 0).is_some());
            assert_eq!(read("file"), expected);
            assert_eq!(setting_state(ui, 0), Some((expected, None)));
        }
    });
}

#[::core::prelude::v1::test]
fn rejected_scalar_drafts_survive_refresh_until_corrected() {
    exercise_controls(Example::Validation, |ui, _, read, other| {
        for (index, button, key, invalid, remote, valid, expected) in [
            (
                1,
                "pset-input-1",
                "limit",
                "oops",
                json!(9),
                "31",
                json!(31),
            ),
            (1, "pset-input-1", "limit", "123", json!(8), "32", json!(32)),
            (
                2,
                "pset-input-2",
                "alias",
                "A!",
                json!("remote"),
                "name",
                json!("name"),
            ),
            (
                3,
                "pset-input-3",
                "notes",
                "bad\n草稿",
                json!("ok remote"),
                "ok\n已改",
                json!("ok\n已改"),
            ),
        ] {
            let edit = |ui: &mut VisualTestContext, value| {
                click(ui, button);
                ui.simulate_keystrokes("cmd-a");
                ui.simulate_input(value);
                ui.run_until_parked();
                click(ui, "pset-input-0");
            };
            let before = read(key);
            edit(ui, invalid);
            wait_for(ui, |u| {
                setting_state(u, index).is_some_and(|(_, e)| e.is_some())
            });
            assert_eq!(read(key), before);
            other
                .change(
                    &format!("com.example.preferences.{key}"),
                    None,
                    Some(&remote),
                )
                .unwrap();
            let marker = json!(format!("{key}-{remote}"));
            other
                .change("com.example.preferences.signal", None, Some(&marker))
                .unwrap();
            wait_for(ui, |u| setting_state(u, 0) == Some((marker.clone(), None)));
            let (draft, error) = setting_state(ui, index).unwrap();
            assert_eq!(draft, invalid, "lost rejected {key} draft");
            assert!(error.is_some());
            assert_eq!(read(key), remote);
            edit(ui, valid);
            let keep = match index {
                1 => "pset-keep-1",
                2 => "pset-keep-2",
                _ => "pset-keep-3",
            };
            wait_for(ui, |u| u.debug_bounds(keep).is_some());
            assert_eq!(read(key), remote);
            click(ui, keep);
            wait_for(ui, |u| {
                setting_state(u, index) == Some((json!(valid), None))
            });
            assert_eq!(read(key), expected);
        }
        // Reset must also discard a rejected draft, even if the saved value changed.
        click(ui, "pset-input-1");
        ui.simulate_keystrokes("cmd-a");
        ui.simulate_input("oops");
        click(ui, "pset-input-0");
        wait_for(ui, |u| {
            setting_state(u, 1).is_some_and(|(_, e)| e.is_some())
        });
        click(ui, "pset-reset-1");
        wait_for(ui, |u| setting_state(u, 1) == Some((json!("2"), None)));
        assert_eq!(read("limit"), json!(2));
    });
}

#[::core::prelude::v1::test]
fn scalar_conflicts_compare_again_on_explicit_retry_and_allow_reload() {
    exercise_controls(Example::Validation, |ui, _, read, other| {
        for (i, key, draft, remote, latest, local) in [
            (1, "limit", "47", json!(7), json!(8), json!(47)),
            (2, "alias", "mine", json!("remote"), json!("latest"), json!("mine")),
            (3, "notes", "ok\n本地", json!("ok 外部"), json!("ok 最新"), json!("ok\n本地")),
        ] {
            let (field, retry, reload) = match i {
                1 => ("pset-input-1", "pset-keep-1", "pset-reload-1"),
                2 => ("pset-input-2", "pset-keep-2", "pset-reload-2"),
                _ => ("pset-input-3", "pset-keep-3", "pset-reload-3"),
            };
            let id = format!("com.example.preferences.{key}");
            let type_draft = |ui: &mut VisualTestContext| {
                click(ui, field);
                ui.simulate_keystrokes("cmd-a");
                ui.simulate_input(draft);
                ui.run_until_parked();
            };
            let refresh = |ui: &mut VisualTestContext, value: &serde_json::Value| {
                other.change(&id, None, Some(value)).unwrap();
                let marker = json!(format!("{key}-{value}"));
                other.change("com.example.preferences.signal", None, Some(&marker)).unwrap();
                wait_for(ui, |u| setting_state(u, 0) == Some((marker.clone(), None)));
            };
            type_draft(ui);
            refresh(ui, &remote);
            click(ui, "pset-input-0");
            ui.run_until_parked();
            wait_for(ui, |u| setting_state(u, i).is_some());
            assert_eq!(read(key), remote, "blur overwrote concurrent {key}");
            wait_for(ui, |u| u.debug_bounds(retry).is_some());
            assert_eq!(setting_state(ui, i).unwrap().0, draft);
            // An older prompt must not authorize replacing a newer value.
            refresh(ui, &latest);
            click(ui, retry);
            wait_for(ui, |u| setting_state(u, i).is_some_and(|(_, err)| err.is_some()));
            assert_eq!(read(key), latest);
            // Keep the live input, including edits made after the warning appeared.
            let revised = match i {
                1 => "52",
                2 => "revised",
                _ => "ok\n再次编辑",
            };
            click(ui, field);
            ui.simulate_keystrokes("cmd-a");
            ui.simulate_input(revised);
            ui.run_until_parked();
            click(ui, retry);
            wait_for(ui, |u| setting_state(u, i) == Some((json!(revised), None)));
            let saved = if i == 1 { json!(52) } else { json!(revised) };
            assert_eq!(read(key), saved);
            assert_ne!(saved, local);

            click(ui, field);
            ui.simulate_keystrokes("cmd-a");
            ui.simulate_input(if i == 1 { "65" } else { "okay" });
            ui.run_until_parked();
            refresh(ui, &remote);
            click(ui, "pset-input-0");
            wait_for(ui, |u| u.debug_bounds(reload).is_some());
            type_draft(ui);
            click(ui, reload);
            let saved = remote.as_str().map(str::to_owned).unwrap_or_else(|| remote.to_string());
            wait_for(ui, |u| setting_state(u, i) == Some((json!(saved), None)));
            assert_eq!(read(key), remote);
        }
    });
}

#[::core::prelude::v1::test]
fn preference_slider_preserves_concurrent_edits_and_saves_on_dismiss() {
    exercise_controls(Example::Display, |ui, _, read, other| {
        click(ui, "pset-slider-1");
        wait_for(ui, |u| setting_state(u, 1) == Some((json!(0.5), None)));
        let change = |n: f64| {
            other.change("com.example.preferences.scale", None, Some(&json!(n))).unwrap();
        };
        change(0.4);
        other.change("com.example.preferences.items", None, Some(&json!(["remote"]))).unwrap();
        wait_for(ui, |u| setting_state(u, 2) == Some((json!(["remote"]), None)));
        assert_eq!(setting_state(ui, 1), Some((json!(0.5), None)));
        ui.simulate_keystrokes("home");
        wait_for(ui, |u| setting_state(u, 1) == Some((json!(0.0), None)));
        ui.simulate_keystrokes("tab");
        wait_for(ui, |u| setting_state(u, 1) == Some((json!(0.4), None)));
        assert_eq!(read("scale"), json!(0.4));
        click(ui, "pset-slider-1");
        wait_for(ui, |u| setting_state(u, 1) == Some((json!(0.5), None)));
        change(0.2);
        ui.simulate_keystrokes("tab");
        wait_for(ui, |u| u.debug_bounds("pset-keep-1").is_some());
        assert_eq!(read("scale"), json!(0.2));
        assert_eq!(setting_state(ui, 1).unwrap().0, json!(0.5));
        change(0.3);
        click(ui, "pset-keep-1");
        wait_for(ui, |u| setting_state(u, 1).is_some_and(|(_, e)| e.is_some()));
        assert_eq!(read("scale"), json!(0.3));
        click(ui, "pset-keep-1");
        wait_for(ui, |_| read("scale") == json!(0.5));
        wait_for(ui, |u| setting_state(u, 1) == Some((json!(0.5), None)));
        click(ui, "pset-slider-1");
        ui.simulate_keystrokes("end");
        wait_for(ui, |u| setting_state(u, 1) == Some((json!(0.9), None)));
        assert_eq!(read("scale"), json!(0.5));
        ui.simulate_keystrokes("escape");
        wait_for(ui, |u| u.debug_bounds("pset-slider-1").is_none());
        assert_eq!(read("scale"), json!(0.9));
    });
}
