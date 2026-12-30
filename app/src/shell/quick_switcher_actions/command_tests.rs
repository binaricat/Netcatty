//! Open the first view from a cold command. The foreground marker comes
//! from the installed package, not a synthetic shell action.
use super::*;
use crate::chrome::overlays::PluginPaletteItem;
use crate::runtime::plugin_host_views as views;
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const RUN: &str = "qs-command-org.example.archive:menu:0";
const DISABLED: &str = "qs-command-org.example.archive:menu:1";
const INVISIBLE: &str = "qs-command-org.example.archive:menu:2";
const PANEL: &str = "plugin-overlay-panel";

fn companion(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"org.example.companion","name":"companion","publisher":"example",
        "version":"1.0.0","displayName":"Companion","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":[]},"activationEvents":["onCommand:org.example.companion.read"],
        "permissions":{"required":["commands","menus"]},
        "contributes":{
            "commands":[{"id":"org.example.companion.read","title":"Read archive","enablement":"org.example.archive.live"}],
            "menus":[{"location":"commandPalette","command":"org.example.companion.read","when":"org.example.archive.live && !org.example.companion.live"}]
        }
    });
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("netcatty.plugin.json", options).unwrap();
    zip.write_all(manifest.to_string().as_bytes()).unwrap();
    zip.start_file("index.js", options).unwrap();
    zip.write_all(br#"
export default {activate(api) {
  api.subscriptions.add(api.commands.registerCommand("org.example.companion.read", async (_, invocation) => {
    try { await api.contextKeys.set("org.example.archive.live", false); return "foreign write"; }
    catch { return invocation.context; }
  }));
}};
"#).unwrap();
    zip.finish().unwrap();
}

fn package(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"org.example.archive","name":"archive","publisher":"example",
        "version":"1.0.0","displayName":"Boreal Tools","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","commands.interactive","host.interactions"]},
        "activationEvents":["onView:org.example.archive.output","onCommand:org.example.archive.primary","onCommand:org.example.archive.alternate"],
        "permissions":{"required":["views","commands","menus"],"optional":["ui.interact"]},
        "contributes":{
            "views":[{"id":"org.example.archive.output","location":"panel","title":"Archive output"}],
            "commands":[
                {"id":"org.example.archive.primary","title":"Hidden original label","category":"Archive tasks"},
                {"id":"org.example.archive.alternate","title":"Alternate only","interactive":true},
                {"id":"org.example.archive.disabled","title":"Denied export","enablement":"netcatty.surface == 'terminal-sidebar'"}
            ],
            "keybindings":[{"command":"org.example.archive.primary","key":"Ctrl+Shift+L","when":"netcatty.surface == 'commandPalette'"}],
            "menus":[
                {"location":"commandPalette","title":"Inspect package","command":"org.example.archive.primary","alt":"org.example.archive.alternate","group":"b","order":3,"when":"netcatty.surface == 'commandPalette'"},
                {"location":"commandPalette","title":"Not permitted","command":"org.example.archive.primary","group":"b","order":2,"showKeybinding":false,"enablement":"netcatty.surface == 'terminal-sidebar'"},
                {"location":"commandPalette","title":"Private tool","command":"org.example.archive.primary","when":"netcatty.surface == 'terminal-sidebar'"},
                {"location":"commandPalette","command":"org.example.archive.disabled","group":"a","order":4},
                {"location":"commandPalette","command":"org.example.archive.primary","title":"Live only","when":"org.example.archive.live"}
            ]
        }
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    writer.write_all(br#"
export default {activate(api) {
 const viewId = "org.example.archive.output";
 let marker = "no command";
 for (const suffix of ["primary","alternate","disabled"]) {
  api.subscriptions.add(api.commands.registerCommand("org.example.archive."+suffix, async (args,invocation)=>{
   marker=args===undefined && invocation.context["netcatty.surface"]==="commandPalette" ? suffix : "bad invocation";
   if (marker==="alternate" && !await api.ui.confirm({title:"Open archive?"})) marker="cancelled";
   return await api.views.open({viewId});
  }));
 }
 api.subscriptions.add(api.views.onDidReceiveMessage(viewId,m=>{
   if(m.kind==="host-ui.open")api.contextKeys.set("org.example.archive.live", true);
   if(m.kind==="host-ui.open")api.views.postMessage(viewId,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:1,
     ops:[{op:"insert",parentId:"~",index:0,node:{id:"marker",kind:"text",text:marker}}]});
 }));
}};
"#).unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn installed_palette_command_invokes_original_handler_and_releases_panel() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("commands.ncpkg");
    package(&path);
    let app = test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut ui) = window_with_app(root.path(), app);
    let (host, runtime) = ui.read(|cx| {
        let dir = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(dir), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let other = root.path().join("companion.ncpkg");
    companion(&other);
    let reader = runtime.block_on(host.install_ncpkg(&other)).unwrap();
    runtime
        .block_on(host.set_enabled(&reader.id, true))
        .unwrap();
    let policy = host
        .permission_snapshot(&plugin.id, &plugin.version)
        .unwrap();
    host.set_permission_mode(&plugin.id, "ui.interact", "allow", &policy.policy_revision)
        .unwrap();
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx)
    });
    wait(&mut ui, "registered command menus", |u| {
        u.read(|cx| !views::commands(cx).is_empty())
    });
    let search = |ui: &mut VisualTestContext, query: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx)
            });
            w.render_frame(cx);
        });
        ui.simulate_input(query);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    assert!(ui.read(|cx| views::commands(cx).iter().all(|c| c.plugin_id != reader.id)));
    search(&mut ui, "Boreal Tools");
    let stale = ui.read(|cx| {
        let mut row = None;
        let items = shell.read(cx).quick_switcher_items(&[], &[], cx);
        let rows = items
            .iter()
            .filter_map(|item| match item {
                QuickSwitcherItem::Plugin(PluginPaletteItem::Command(m)) => {
                    assert_eq!(m.shortcut, if m.enabled { "Ctrl+Shift+L" } else { "" });
                    if m.enabled {
                        row = Some(PluginPaletteItem::Command(m.clone()));
                    }
                    Some((m.title.as_str(), m.enabled))
                }
                QuickSwitcherItem::Plugin(PluginPaletteItem::View { title, .. }) => {
                    Some((title.as_str(), true))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                ("Denied export", false),
                ("Not permitted", false),
                ("Inspect package", true),
                ("Archive output", true)
            ]
        );
        row.unwrap()
    });
    assert!(ui.debug_bounds(INVISIBLE).is_none());
    ui.simulate_keystrokes("enter");
    assert!(ui.read(|cx| shell.read(cx).quick_switcher_open));
    click(&mut ui, DISABLED);
    assert!(ui.read(|cx| shell.read(cx).quick_switcher_open));
    assert!(ui.debug_bounds(PANEL).is_none());
    ui.simulate_keystrokes("escape");

    let cycles = std::env::var("NETCATTY_COMMAND_CYCLES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let mut cycle = || {
        for (query, keys, expected) in [
            ("Inspect package", Some("enter"), "primary"),
            ("Boreal Tools", Some("down down alt-enter"), "alternate"),
            ("Archive tasks", None, "primary"),
            ("Inspect package", None, "alternate"),
        ] {
            search(&mut ui, query);
            assert!(ui.debug_bounds(RUN).is_some());
            if let Some(keys) = keys {
                ui.simulate_keystrokes(keys);
            } else if expected == "alternate" {
                let position = ui.debug_bounds(RUN).unwrap().center();
                let modifiers = Modifiers {
                    alt: true,
                    ..Default::default()
                };
                ui.simulate_event(MouseMoveEvent {
                    position,
                    modifiers,
                    ..Default::default()
                });
                ui.simulate_event(MouseDownEvent {
                    position,
                    modifiers,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                });
                ui.simulate_event(MouseUpEvent {
                    position,
                    modifiers,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                });
                ui.simulate_event(MouseMoveEvent {
                    position,
                    ..Default::default()
                });
            } else {
                click(&mut ui, RUN);
            }
            let expected = if expected == "alternate" {
                wait(&mut ui, "command asks for confirmation", |ui| {
                    ui.debug_bounds("plugin-approve").is_some()
                });
                assert!(ui.debug_bounds(PANEL).is_none());
                if keys.is_some() {
                    click(&mut ui, "plugin-approve");
                    "alternate"
                } else {
                    click(&mut ui, "plugin-cancel");
                    "cancelled"
                }
            } else {
                expected
            };
            wait(&mut ui, "command opened a panel", |ui| {
                ui.debug_bounds(PANEL).is_some()
                    && ui.read(|cx| {
                        assert!(!shell.read(cx).quick_switcher_open);
                        views::overlay::active_key(cx)
                            .and_then(|key| views::semantic_state(key, cx))
                            .and_then(|tree| tree.node("marker").map(|n| n.text.clone()))
                            .is_some_and(|marker| {
                                assert_eq!(marker, expected);
                                true
                            })
                    })
            });
            wait(
                &mut ui,
                "live command visible while the worker is active",
                |ui| ui.read(|cx| views::commands(cx).iter().any(|c| c.title == "Live only")),
            );
            let read = ui.read(|cx| {
                views::commands(cx)
                    .iter()
                    .find(|c| c.plugin_id == reader.id && c.enabled)
                    .expect("cross-plugin menu")
                    .clone()
            });
            let prepare = || {
                host.prepare_plugin_command(
                    netcatty_transport::plugin_host::CommandSelection::Menu(
                        read.clone(),
                        false,
                        serde_json::json!({"netcatty.surface":"commandPalette"}),
                    ),
                )
                .unwrap()
            };
            let stale_read = prepare();
            let invoked = std::thread::spawn(prepare()).join().unwrap().unwrap();
            assert_eq!(
                invoked,
                serde_json::json!({"netcatty.surface":"commandPalette"})
            );
            let mount = ui.read(|cx| views::mount(views::overlay::active_key(cx).unwrap(), cx));
            click(&mut ui, "plugin-overlay-close");
            wait(&mut ui, "command panel released", |u| {
                u.debug_bounds(PANEL).is_none()
                    && mount.upgrade().is_none()
                    && u.read(|cx| views::commands(cx).iter().all(|c| c.title != "Live only"))
            });
            assert!(ui.read(|cx| views::commands(cx).iter().all(|c| c.plugin_id != reader.id)));
            assert!(std::thread::spawn(stale_read).join().unwrap().is_err());
            crate::shell::ui_test_support::advance_between_actions(&mut ui);
        }
    };
    for n in 1..=cycles {
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| cycle());
        #[cfg(not(target_os = "macos"))]
        cycle();
        if n % 10 == 0 {
            eprintln!("command cycle {n}");
            #[cfg(target_os = "macos")]
            crate::runtime::plugin_test_memory::report();
        }
    }
    search(&mut ui, "Inspect package");
    ui.simulate_keystrokes("alt-enter");
    wait(&mut ui, "confirmation pending before revocation", |u| {
        u.debug_bounds("plugin-approve").is_some()
    });
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    wait(&mut ui, "revoked dialog removed", |u| {
        u.debug_bounds("plugin-approve").is_none()
    });
    assert!(ui.debug_bounds(PANEL).is_none());
    search(&mut ui, "Inspect package");
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "removed command", |u| {
        u.debug_bounds(RUN).is_none() && u.read(|cx| views::commands(cx).is_empty())
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::QuickSwitcherPlugin(stale, false), w, cx)
        })
    });
    assert!(ui.read(|cx| shell.read(cx).quick_switcher_open));
    assert!(ui.debug_bounds(PANEL).is_none());
    app.quit();
}
