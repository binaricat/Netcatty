use super::*;
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const TOOL: &str = "plugin-terminal-org.example.session:menu:0";
const STATUS: &str = "plugin-terminal-org.example.session:menu:1";
const CANVAS: &str = "plugin-terminal-org.example.session:menu:2";
const DENIED: &str = "plugin-terminal-org.example.session:menu:3";
const SELECTION: &str = "plugin-terminal-org.example.session:menu:5";
const HIDDEN: &str = "plugin-terminal-org.example.session:menu:4";

fn package(path: &std::path::Path) {
    let manifest = json!({
        "manifestVersion":1,"id":"org.example.session","name":"session","publisher":"example",
        "version":"1.0.0","displayName":"Session helper","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn"]},
        "activationEvents":["onView:org.example.session.result","onCommand:org.example.session.inspect","onCommand:org.example.session.other"],
        "permissions":{"required":["views","commands","menus"]},
        "contributes":{
            "views":[{"id":"org.example.session.result","location":"panel","title":"Result"}],
            "commands":[
                {"id":"org.example.session.inspect","title":"Inspect"},
                {"id":"org.example.session.other","title":"Other"}
            ],
            "menus":[
                {"location":"terminal/toolbar","command":"org.example.session.inspect","group":"a","order":2,"when":"netcatty.surface == 'terminal/toolbar'"},
                {"location":"statusBar","title":"Info","command":"org.example.session.inspect","alt":"org.example.session.other","group":"a","order":1,"when":"netcatty.surface == 'statusBar'"},
                {"location":"terminal/context","command":"org.example.session.inspect","when":"netcatty.surface == 'terminal/context'"},
                {"location":"terminal/context","command":"org.example.session.inspect","title":"Restricted","enablement":"netcatty.surface == 'application'"},
                {"location":"terminal/toolbar","command":"org.example.session.inspect","when":"netcatty.surface == 'statusBar'"},
                {"location":"terminal/context","command":"org.example.session.other","title":"Zoom selection","when":"terminal.hasSelection && terminal.alternateScreen"}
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
 const viewId = "org.example.session.result";
 let marker = "none";
 for (const suffix of ["inspect","other"]) {
  api.subscriptions.add(api.commands.registerCommand("org.example.session."+suffix, async (args,invocation)=>{
   marker=JSON.stringify({cmd:suffix,context:invocation.context,args});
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

fn verify_panel(ui: &mut VisualTestContext, sid: &str, surface: &str, command: &str) {
    wait(ui, "terminal command reached installed JS", |u| {
        u.read(|cx| {
            views::overlay::active_key(cx)
                .and_then(|key| views::semantic_state(key, cx))
                .and_then(|tree| tree.node("marker").map(|n| n.text.clone()))
                .is_some_and(|text| {
                    let output: Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(output["cmd"], command);
                    assert!(output.get("args").is_none());
                    let context = &output["context"];
                    assert_eq!(context["netcatty.surface"], surface);
                    assert_eq!(context["terminal.sessionId"], sid);
                    assert_eq!(context["terminal.status"], "connected");
                    assert!(context["host.protocol"].is_string());
                    for field in [
                        "terminal.hasSelection",
                        "terminal.alternateScreen",
                        "terminal.reconnectable",
                    ] {
                        if surface == "terminal/context" {
                            assert_eq!(
                                context[field],
                                command == "other" && field != "terminal.reconnectable"
                            );
                        } else {
                            assert!(context.get(field).is_none());
                        }
                    }
                    assert!(context.as_object().unwrap().keys().all(|k| matches!(
                        k.as_str(),
                        "netcatty.surface"
                            | "terminal.sessionId"
                            | "terminal.status"
                            | "terminal.hasSelection"
                            | "terminal.alternateScreen"
                            | "terminal.reconnectable"
                            | "host.protocol"
                            | "workspace.id"
                            | "host.id"
                    )));
                    true
                })
        })
    });
    let mount = ui.read(|cx| views::mount(views::overlay::active_key(cx).unwrap(), cx));
    click(ui, "plugin-overlay-close");
    wait(ui, "terminal command panel released", |u| {
        u.debug_bounds("plugin-overlay-panel").is_none() && mount.upgrade().is_none()
    });
}

#[::core::prelude::v1::test]
fn installed_terminal_menus_use_the_clicked_session() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("session.ncpkg");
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
        views::sync_vault_pages(cx);
    });
    let open = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
            })
        });
        wait(ui, "terminal plugin menu buttons", |u| {
            u.debug_bounds(TOOL).is_some()
                && u.debug_bounds(STATUS).is_some()
                && u.read(|cx| {
                    let s = shell.read(cx);
                    let Some(sid) = s
                        .workspace_controller
                        .focused_session_id(&s.active_tab_id, cx)
                    else {
                        return false;
                    };
                    s.terminal_menu_context(&sid, "terminal/toolbar", None, cx)
                        .is_some_and(|v| v["terminal.status"] == "connected")
                })
        });
        assert!(ui.debug_bounds(HIDDEN).is_none());
        assert!(
            ui.debug_bounds(STATUS).unwrap().origin.x < ui.debug_bounds(TOOL).unwrap().origin.x
        );
        ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap()
        })
    };
    let first = open(&mut ui);
    let stale = ui.read(|cx| {
        let context = shell
            .read(cx)
            .terminal_menu_context(&first, "terminal/toolbar", None, cx)
            .unwrap();
        NetcattyShell::terminal_menu_dispatch(
            &shell.downgrade(),
            views::menus(cx, &context).remove(0),
            context,
            None,
        )
    });
    click(&mut ui, TOOL);
    verify_panel(&mut ui, &first, "terminal/toolbar", "inspect");
    let second = open(&mut ui);
    assert_ne!(first, second);
    ui.update(|w, cx| stale(false, w, cx));
    let cycles = std::env::var("NETCATTY_TERMINAL_MENU_CYCLES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1);
    let mut cycle = || {
        let position = ui.debug_bounds(STATUS).unwrap().center();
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
        verify_panel(&mut ui, &second, "statusBar", "other");
        let position = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        ui.simulate_mouse_down(position, MouseButton::Right, Modifiers::default());
        ui.simulate_mouse_up(position, MouseButton::Right, Modifiers::default());
        wait(&mut ui, "terminal canvas menu", |u| {
            u.debug_bounds(CANVAS).is_some()
        });
        assert!(ui.debug_bounds(SELECTION).is_none());
        click(&mut ui, DENIED);
        assert!(ui.debug_bounds(CANVAS).is_some());
        click(&mut ui, CANVAS);
        verify_panel(&mut ui, &second, "terminal/context", "inspect");
        assert!(ui.debug_bounds(CANVAS).is_none());
        crate::shell::ui_test_support::advance_between_actions(&mut ui);
    };
    for n in 1..=cycles.max(1) {
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| cycle());
        #[cfg(not(target_os = "macos"))]
        cycle();
        if n % 10 == 0 {
            eprintln!("terminal menu cycle {n}");
            #[cfg(target_os = "macos")]
            crate::runtime::plugin_test_memory::report();
        }
    }
    ui.update(|_, cx| {
        let entity = shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(&second)
            .unwrap()
            .clone();
        entity.update(cx, |s, cx| {
            s.engine.feed_bytes(b"\x1b[?1049hprivate selection");
            s.select_all(cx);
        });
    });
    crate::shell::ui_test_support::menu(&mut ui, "terminal-file-drop-target");
    wait(
        &mut ui,
        "only metadata enables selected alternate-screen action",
        |u| u.debug_bounds(SELECTION).is_some(),
    );
    ui.simulate_keystrokes("z enter");
    verify_panel(&mut ui, &second, "terminal/context", "other");
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "revoked commands removed", |u| {
        u.debug_bounds(TOOL).is_none() && u.debug_bounds(STATUS).is_none()
    });
    app.quit();
}
