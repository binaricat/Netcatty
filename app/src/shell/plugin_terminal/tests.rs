use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::runtime::plugin_host_views as views;
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const VIEW: &str = "com.example.panes.tool";
const BUTTON: &str = "plugin-term-sb-com.example.panes.tool";
const PANEL: &str = "plugin-terminal-sidebar-com.example.panes.tool";

fn probe(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"com.example.panes","name":"panes","publisher":"example",
        "version":"1.0.0","displayName":{"en":"Panes","zh-CN":"工具箱"},"main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","views.terminal-sidebar","views.badges"]},
        "activationEvents":["onView:com.example.panes.tool"],"permissions":{"required":["views"]},
        "contributes":{"views":[
           {"id":VIEW,"title":{"en":"Tool","zh-CN":"工具"},"location":"terminal-sidebar","when":"netcatty.surface == 'terminal-sidebar'"},
           {"id":"com.example.panes.hidden","title":"Hidden","location":"terminal-sidebar","when":"netcatty.surface == 'vault-page'"}
        ]}
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    writer
        .write_all(
            br#"
export default {activate(api) {
  const view="com.example.panes.tool";
  const activations=new Map();
  api.subscriptions.add(api.views.onDidReceiveMessage(view,m=>{
    if(m.kind==="host-ui.activate")activations.set(m.instanceId,m.params?.target);
    if(m.kind==="host-ui.close")activations.delete(m.instanceId);
    if(m.kind==="host-ui.open" && m.params?.fail)throw Error("test failure");
  }));
  api.subscriptions.add(api.views.onDidReceiveMessage(view,async m=>{
    if (m.kind!=="host-ui.open") return;
    let text=m.instanceId;
    try {
      await api.views.setBadge(view,{count:7});
      const opened=await api.views.open({viewId:view,params:{target:m.instanceId}});
      if (!opened.focused || activations.get(m.instanceId)!==m.instanceId) throw Error("incorrect activation");
      // Hidden sessions retain mounts but must not receive another session's params.
      for (const [id,target] of activations) {
        if (target!==id) throw Error("activation crossed terminal sessions");
      }
      if (!opened.opened || opened.location!=="terminal-sidebar") throw Error("wrong location");
    } catch(e) {text=String(e);}
    api.views.postMessage(view,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:1,
       ops:[{op:"insert",parentId:"~",index:0,node:{id:"t",kind:"text",text}}]});
  }));
}};
"#,
        )
        .unwrap();
    writer.finish().unwrap();
}

fn open(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) -> (String, String, String) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
        })
    });
    wait(ui, "terminal plugin launcher", |ui| {
        ui.debug_bounds(BUTTON).is_some()
    });
    assert!(ui
        .debug_bounds("plugin-term-sb-com.example.panes.hidden")
        .is_none());
    let (tab, sid) = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.side_panel_state.plugin_pages.len(), 1);
        (
            s.active_tab_id.clone(),
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap(),
        )
    });
    let key = terminal::key(&tab, &sid, VIEW);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for (id, source) in [
                (VIEW, Some("wrong-session")),
                ("com.example.panes.hidden", None),
            ] {
                assert!(s
                    .open_terminal_plugin(id, source, serde_json::json!({}), w, cx)
                    .is_err());
            }
            assert!(views::mount(&key, cx).upgrade().is_none());
        })
    });
    click(ui, BUTTON);
    wait(ui, "terminal plugin view", |ui| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(error) = views::render_state(&key, cx) {
                panic!("{error}");
            }
            views::semantic_state(&key, cx).is_some()
        }) && ui.debug_bounds(PANEL).is_some()
    });
    assert!(ui.debug_bounds("plugin-sidebar-title").is_some());
    let instance = ui.read(|cx| {
        let text = views::semantic_state(&key, cx)
            .unwrap()
            .node("t")
            .unwrap()
            .text
            .clone();
        assert!(uuid::Uuid::parse_str(&text).is_ok(), "{text}");
        assert_ne!(text, sid);
        assert_ne!(text, tab);
        assert_eq!(terminal::catalog(cx).unwrap().badges[VIEW].count, Some(7));
        text
    });
    (tab, key, instance)
}

#[::core::prelude::v1::test]
fn installed_terminal_plugin_follows_sessions_and_releases_mounts() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("probe.ncpkg");
    probe(&package);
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
    let plugin = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "terminal declarations", |ui| {
        ui.read(|cx| terminal::catalog(cx).is_some())
    });
    let (tab, key, instance) = open(&mut ui, &shell);
    let first = ui.read(|cx| views::mount(&key, cx));
    for (locale, title, name) in [("zh-CN", "工具", "工具箱"), ("en", "Tool", "Panes")] {
        ui.update(|_, cx| {
            cx.set_global(netcatty_ui::i18n::Messages::for_locale(locale));
            cx.refresh_windows();
        });
        wait(&mut ui, "localized plugin title", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .side_panel_state
                    .plugin_pages
                    .iter()
                    .any(|p| p.title == title && p.plugin_name == name)
            })
        });
        assert!(ui.read(|cx| first.ptr_eq(&views::mount(&key, cx))));
    }
    let (other, second_key, other_instance) = open(&mut ui, &shell);
    let second = ui.read(|cx| views::mount(&second_key, cx));
    assert_ne!(tab, other);
    assert_ne!(instance, other_instance);
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(tab, w, cx)));
    wait(&mut ui, "restore first pane", |ui| {
        ui.debug_bounds(PANEL).is_some()
    });
    ui.read(|cx| {
        assert_eq!(
            views::semantic_state(&key, cx)
                .unwrap()
                .node("t")
                .unwrap()
                .text,
            instance
        );
        assert!(first.ptr_eq(&views::mount(&key, cx)));
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_side_panel_action(SidePanelAction::ClosePanel, w, cx)
        })
    });
    wait(&mut ui, "closed pane releases mount", |ui| {
        first.upgrade().is_none() && ui.debug_bounds(PANEL).is_none()
    });
    for _ in 0..12 {
        click(&mut ui, BUTTON);
        wait(&mut ui, "reopen sidebar", |ui| {
            ui.read(|cx| views::semantic_state(&key, cx).is_some())
        });
        let (mount, tree) = ui.read(|cx| {
            let tree = views::semantic_state(&key, cx).unwrap();
            assert_ne!(tree.node("t").unwrap().text, instance);
            (views::mount(&key, cx), std::sync::Arc::downgrade(&tree))
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::ClosePanel, w, cx)
            })
        });
        wait(&mut ui, "no retained mounts or trees", |ui| {
            mount.upgrade().is_none()
                && tree.upgrade().is_none()
                && ui.debug_bounds(PANEL).is_none()
        });
    }
    assert!(second.upgrade().is_some());
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(other, w, cx)));
    wait(&mut ui, "restore second pane", |ui| {
        ui.debug_bounds(PANEL).is_some()
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_side_panel_action(SidePanelAction::ClosePanel, w, cx);
        })
    });
    wait(&mut ui, "release second mount", |_| {
        second.upgrade().is_none()
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_terminal_plugin(VIEW, None, serde_json::json!({"fail":true}), w, cx)
                .unwrap();
        })
    });
    wait(&mut ui, "worker failure", |ui| {
        ui.debug_bounds("plugin-view-retry").is_some()
    });
    click(&mut ui, "plugin-view-retry");
    wait(&mut ui, "retry mounts a new instance", |ui| {
        ui.read(|cx| views::semantic_state(&second_key, cx).is_some())
    });
    let second = ui.read(|cx| views::mount(&second_key, cx));
    // A split terminal changes the session without changing the active tab.
    let source = ui.read(|cx| {
        let shell = shell.read(cx);
        let id = shell
            .workspace_controller
            .focused_session_id(&shell.active_tab_id, cx)
            .unwrap();
        shell
            .workspace_controller
            .sessions
            .get_session(&id)
            .unwrap()
    });
    let split = crate::shell::ui_test_support::split_right(&mut ui, &shell, &source);
    let split_key = ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let sid = split.read(cx).session_id.clone();
            s.workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap()
                .update(cx, |workspace, cx| {
                    workspace.set_focused(sid.clone(), cx);
                    workspace.focus_active_pane(window, cx);
                });
            cx.notify();
            terminal::key(&s.active_tab_id, &sid, VIEW)
        })
    });
    wait(&mut ui, "focused split gets its own plugin", |ui| {
        ui.read(|cx| views::semantic_state(&split_key, cx).is_some())
    });
    let split_mount = ui.read(|cx| views::mount(&split_key, cx));
    assert!(second.upgrade().is_some() && !second.ptr_eq(&split_mount));
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(
        &mut ui,
        "unload removes launcher, pane, badge and worker",
        |ui| {
            second.upgrade().is_none()
                && split_mount.upgrade().is_none()
                && ui.debug_bounds(BUTTON).is_none()
                && ui.debug_bounds(PANEL).is_none()
                && ui.read(|cx| {
                    terminal::catalog(cx).is_none()
                        && shell.read(cx).side_panel_state.plugin_pages.is_empty()
                })
        },
    );
    app.quit();
}
