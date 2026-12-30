use super::*;
use crate::runtime::plugin_host_views as views;
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const RUN: &str = "host-ctx-plugin-org.example.archive:menu:0";
const DISABLED: &str = "host-ctx-plugin-org.example.archive:menu:1";
const INVISIBLE: &str = "host-ctx-plugin-org.example.archive:menu:2";
const PANEL: &str = "plugin-overlay-panel";

fn package(path: &std::path::Path) {
    let mut manifest = serde_json::json!({
        "manifestVersion":1,"id":"org.example.archive","name":"archive","publisher":"example",
        "version":"1.0.0","displayName":"Boreal Tools","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn"]},
        "activationEvents":["onView:org.example.archive.output","onCommand:org.example.archive.primary","onCommand:org.example.archive.alternate"],
        "permissions":{"required":["views","commands","menus"],"optional":[]},
        "contributes":{
            "views":[{"id":"org.example.archive.output","location":"panel","title":"Archive output"}],
            "commands":[
                {"id":"org.example.archive.primary","title":"Hidden original label","category":"Archive tasks"},
                {"id":"org.example.archive.alternate","title":"Alternate only"},
                {"id":"org.example.archive.disabled","title":"Denied export","enablement":"netcatty.surface == 'terminal-sidebar'"}
            ],
            "keybindings":[{"command":"org.example.archive.primary","key":"Ctrl+Shift+L","when":"netcatty.surface == 'host/context'"}],
            "menus":[
                {"location":"host/context","title":"Inspect package","command":"org.example.archive.primary","alt":"org.example.archive.alternate","group":"b","order":3,"when":"host.protocol == 'ssh'","checked":"host.id == 'ssh'"},
                {"location":"host/context","title":"Not permitted","command":"org.example.archive.primary","group":"b","order":2,"showKeybinding":false,"enablement":"netcatty.surface == 'terminal-sidebar'"},
                {"location":"host/context","title":"Private tool","command":"org.example.archive.primary","when":"netcatty.surface == 'terminal-sidebar'"},
                {"location":"host/context","command":"org.example.archive.disabled","group":"a","order":4}
            ]
        }
    });
    // Put the last enabled VNC command well below the fold, mixed with disabled rows.
    let menus = manifest["contributes"]["menus"].as_array_mut().unwrap();
    for n in 0..36 {
        menus.push(serde_json::json!({
            "location":"host/context", "command":"org.example.archive.primary",
            "title":format!("Remote action {n}"), "when":"host.protocol == 'vnc'",
            "order":n, "group":"remote"
        }));
    }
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
   marker=[suffix,args.hostId,invocation.context["host.id"],invocation.context["host.protocol"],
           Object.keys(invocation.context).length,Object.keys(args).length].join(" ");
   return await api.views.open({viewId});
  }));
 }
 api.subscriptions.add(api.views.onDidReceiveMessage(viewId,m=>{
   if(m.kind==="host-ui.open")api.views.postMessage(viewId,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:1,
     ops:[{op:"insert",parentId:"~",index:0,node:{id:"marker",kind:"text",text:marker}}]});
 }));
}};
"#).unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn installed_host_menu_uses_clicked_host_and_rejects_stale_actions() {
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
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx)
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = vec![
                Host {
                    id: "ssh".into(),
                    label: "SSH".into(),
                    hostname: "2001:db8::1".into(),
                    port: Some(222),
                    username: " alice ".into(),
                    password: Some("fixture-ssh".into()),
                    ..Default::default()
                },
                Host {
                    id: "vnc".into(),
                    label: "VNC".into(),
                    hostname: "vnc.example".into(),
                    protocol: Some(stored(HostProtocol::Vnc)),
                    ..Default::default()
                },
            ];
            vault.replace_payload(data).unwrap();
            s.ungrouped_hosts = vault
                .to_ui_host_groups()
                .into_iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts;
            s.groups.clear();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
        })
    });
    let open = |ui: &mut VisualTestContext, selector| {
        ui.update(|w, cx| w.render_frame(cx));
        let position = ui.debug_bounds(selector).expect("host card").center();
        ui.simulate_event(MouseMoveEvent {
            position,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    let context = serde_json::json!({"netcatty.surface":"host/context","host.id":"ssh","host.protocol":"ssh"});
    wait(&mut ui, "registered host commands", |u| {
        u.read(|cx| !views::menus(cx, &context).is_empty())
    });
    open(&mut ui, "vault-host-card-vnc");
    assert!(ui.debug_bounds(RUN).is_none());
    click(&mut ui, "host-ctx-copy-address");
    let cycles = std::env::var("NETCATTY_COMMAND_CYCLES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    for _ in 0..cycles {
        for expected in [
            "primary ssh ssh ssh 3 1",
            "alternate ssh ssh ssh 3 1",
            "primary vnc vnc vnc 3 1",
        ] {
            if expected.contains("vnc") {
                open(&mut ui, "vault-host-card-vnc");
                ui.simulate_keystrokes("end");
                ui.update(|w, cx| w.render_frame(cx));
                let last = ui
                    .debug_bounds("host-ctx-plugin-org.example.archive:menu:39")
                    .unwrap();
                assert!(ui
                    .debug_bounds("host-context-menu")
                    .unwrap()
                    .contains(&last.center()));
                ui.simulate_keystrokes("enter");
            } else {
                open(&mut ui, "vault-host-card-ssh");
                assert!(ui.debug_bounds(INVISIBLE).is_none());
                assert!(ui
                    .debug_bounds("host-ctx-plugin-org.example.archive:menu:0-checked")
                    .is_some());
                assert!(ui
                    .debug_bounds("host-ctx-plugin-org.example.archive:menu:0-shortcut")
                    .is_some());
                assert!(ui
                    .debug_bounds("host-ctx-plugin-org.example.archive:menu:1-shortcut")
                    .is_none());
                assert!(
                    ui.debug_bounds(DISABLED).unwrap().top() < ui.debug_bounds(RUN).unwrap().top()
                );
                click(&mut ui, DISABLED);
                assert!(ui.debug_bounds(PANEL).is_none());
                assert!(ui.debug_bounds(RUN).is_some());
                if expected.starts_with("alternate") {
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
            }
            wait(&mut ui, "command opened a panel", |ui| {
                ui.debug_bounds(PANEL).is_some()
                    && ui.read(|cx| {
                        assert!(shell.read(cx).host_context_menu.is_none());
                        views::overlay::active_key(cx)
                            .and_then(|key| views::semantic_state(key, cx))
                            .and_then(|tree| tree.node("marker").map(|n| n.text.clone()))
                            .is_some_and(|marker| {
                                assert_eq!(marker, expected);
                                true
                            })
                    })
            });
            let mount = ui.read(|cx| views::mount(views::overlay::active_key(cx).unwrap(), cx));
            click(&mut ui, "plugin-overlay-close");
            wait(&mut ui, "command panel released", |u| {
                u.debug_bounds(PANEL).is_none() && mount.upgrade().is_none()
            });
            crate::shell::ui_test_support::advance_between_actions(&mut ui);
        }
    }
    open(&mut ui, "vault-host-card-ssh");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let command = views::menus(cx, &context)
                .into_iter()
                .find(|c| c.enabled)
                .unwrap();
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts[0].protocol = Some(stored(HostProtocol::Vnc));
            vault.replace_payload(data).unwrap();
            s.handle_overlay_action(
                OverlayAction::HostPluginCommand {
                    id: "ssh".into(),
                    protocol: "ssh".into(),
                    command: Box::new(command),
                    alternate: false,
                },
                w,
                cx,
            );
            assert!(s.host_context_menu.is_none());
        })
    });
    ui.run_until_parked();
    assert!(ui.debug_bounds(PANEL).is_none());
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "removed host commands", |u| {
        u.read(|cx| views::menus(cx, &context).is_empty())
    });
    app.quit();
}
