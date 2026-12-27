//! Drive a cold plugin command through real shell key events.
use super::*;
use crate::runtime::plugin_host_views as views;
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt;
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

fn package(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"com.example.chords","name":"chords","publisher":"example",
        "version":"1.0.0","displayName":"Keys","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn"]},
        "activationEvents":["onView:com.example.chords.panel","onCommand:com.example.chords.open","onCommand:com.example.chords.wrong","onCommand:com.example.chords.disabled"],
        "permissions":{"required":["views","commands"]},
        "contributes":{
            "views":[{"id":"com.example.chords.panel","location":"panel","title":"Keys"}],
            "commands":[
                {"id":"com.example.chords.wrong","title":"Later binding"},
                {"id":"com.example.chords.open","title":"Bound command"},
                {"id":"com.example.chords.disabled","title":"Disabled","enablement":"netcatty.surface == 'commandPalette'"}
            ],
            "keybindings":[
                {"command":"com.example.chords.wrong","key":"Ctrl+Shift+F8"},
                {"command":"com.example.chords.disabled","key":"Ctrl+Shift+F8"},
                {"command":"com.example.chords.open","key":"Ctrl+Shift+F7","args":{"title":"ok"},
                 "mac":"Shift+Control+F8","windows":"Shift+Control+F8","linux":"Shift+Control+F8",
                 "when":"netcatty.surface == 'keybinding'"},
                {"command":"com.example.chords.open","key":"Control+F9","args":{"title":"edit"}},
                {"command":"com.example.chords.wrong","key":"Control+F10"}
            ]
        }
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", opts).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", opts).unwrap();
    writer.write_all(br#"
export default {activate(api) {
 const viewId="com.example.chords.panel";
 let label="", n=0, seq=0;
 for(const suffix of ["wrong","open","disabled"]) {
   api.subscriptions.add(api.commands.registerCommand("com.example.chords."+suffix,async (args,invocation)=>{
     label=[suffix,args?.title,invocation.context["netcatty.surface"],++n].join(" ");
     return await api.views.open({viewId});
   }));
 }
 api.subscriptions.add(api.views.onDidReceiveMessage(viewId,m=>{
    let op;
    if(m.kind==="host-ui.open") {
      seq=0;
      op={op:"insert",parentId:"~",index:0,node:{id:"root",kind:"Stack",props:{direction:"col"},
         children:[{id:"marker",kind:"text",text:label},{id:"entry",kind:"Textarea",props:{value:"",layout:{height:60}},events:["change"]}]}};
    } else if(m.kind==="host-ui.activate") {
      op={op:"setText",nodeId:"marker",text:label};
    } else return;
    api.views.postMessage(viewId,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:++seq,ops:[op]});
 }));
}};
"#).unwrap();
    writer.finish().unwrap();
}

fn label(cx: &App) -> Option<String> {
    let key = views::overlay::active_key(cx)?;
    Some(
        views::semantic_state(key, cx)?
            .node("marker")?
            .text
            .to_string(),
    )
}

#[::core::prelude::v1::test]
fn installed_plugin_keyboard_uses_current_context_and_protects_text_entry() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("keys.ncpkg");
    package(&path);
    let app = test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut ui) = window_with_app(root.path(), app);
    let (host, runtime) = ui.read(|cx| {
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
    let focus = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let handle = shell.read(cx).focus_handle.clone();
            w.focus(&handle, cx);
            w.render_frame(cx);
        });
    };
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx);
    });
    wait(&mut ui, "keyboard declarations", |u| {
        u.read(|cx| !views::keybindings(cx).is_empty())
    });
    focus(&mut ui);
    // Use the real event pipeline. A successful leaked shortcut would increment
    // the guest's counter before the first allowed call.
    ui.update(|w, cx| {
        shell.update(cx, |s, _| s.app_locked = true);
        w.dispatch_keystroke(Keystroke::parse("ctrl-shift-f8").unwrap(), cx);
        shell.update(cx, |s, _| {
            s.app_locked = false;
            s.quick_switcher_open = true;
        });
        w.dispatch_keystroke(Keystroke::parse("ctrl-shift-f8").unwrap(), cx);
        shell.update(cx, |s, _| s.quick_switcher_open = false);
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-f8", DismissOverlayAction, Some("Input")),
            KeyBinding::new("ctrl-f10", DismissOverlayAction, None),
        ]);
    });
    ui.simulate_keystrokes("ctrl-f10");
    focus(&mut ui);
    ui.simulate_keystrokes("ctrl-shift-f7");
    ui.update(|w, cx| {
        assert!(w.is_window_active(), "active test window");
        assert!(!w.has_focused_input(cx) && !w.has_active_dialog(cx));
        let s = shell.read(cx);
        assert!(s.allows_plugin_shortcuts(w), "shell not ready");
        let bindings = views::keybindings(cx);
        assert_eq!(bindings.len(), 5, "{bindings:?}");
        let binding = bindings
            .iter()
            .find(|binding| {
                binding.canonical_key == "ctrl+shift+f8" && s.plugin_binding_enabled(binding, cx)
            })
            .expect("active F8 declaration");
        assert_eq!(binding.command.command_id, "com.example.chords.open");
        assert!(
            w.dispatch_keystroke(Keystroke::parse("ctrl-shift-f8").unwrap(), cx),
            "F8 dispatched"
        );
    });
    wait(&mut ui, "first enabled binding", |u| {
        if let Some(label) = u.read(label) {
            assert_eq!(label, "open ok keybinding 1");
            u.debug_bounds("plugin-textarea").is_some()
        } else {
            false
        }
    });
    click(&mut ui, "plugin-textarea");
    wait(&mut ui, "editable plugin field", |u| {
        u.update(|w, cx| w.has_focused_input(cx))
    });
    ui.simulate_keystrokes("ctrl-f9");
    ui.simulate_input("typing");
    focus(&mut ui);
    ui.simulate_keystrokes("ctrl-f9");
    wait(&mut ui, "command runs only outside the field", |u| {
        let marker = u.read(label).unwrap_or_default();
        if marker.starts_with("open edit") {
            assert_eq!(marker, "open edit keybinding 2");
            true
        } else {
            false
        }
    });
    let owner = ui.read(|cx| views::mount(views::overlay::active_key(cx).unwrap(), cx));
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "disable removes bindings and guest", |u| {
        owner.upgrade().is_none() && u.read(|cx| views::keybindings(cx).is_empty())
    });
    focus(&mut ui);
    ui.simulate_keystrokes("ctrl-shift-f8");
    ui.run_until_parked();
    assert!(ui.read(|cx| views::overlay::active_key(cx).is_none()));
    app.quit();
}

#[::core::prelude::v1::test]
fn plugin_shortcuts_leave_text_and_remote_sessions_alone() {
    let mut event = KeystrokeEvent {
        keystroke: Keystroke::parse("ctrl-f9").unwrap(),
        input_preference: InputPreference::KeyBindings,
        action: None,
        context_stack: Vec::new(),
    };
    assert!(!plugin_keys::reserved_input(&event));
    event.input_preference = InputPreference::CharacterInput;
    assert!(plugin_keys::reserved_input(&event));
    event.input_preference = InputPreference::KeyBindings;
    for name in [
        "Input",
        "NetcattyTerminalCanvas",
        "RemoteDesktopCanvas",
        "RemoteDesktopPane remote_desktop_capture",
    ] {
        event.context_stack = vec![KeyContext::parse(name).unwrap()];
        assert!(plugin_keys::reserved_input(&event), "{name}");
    }
}
