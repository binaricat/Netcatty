//! Exercise actual installed views through the plugin API. Only the initial
//! vault page is selected directly. All open requests originate in the guest.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views::{self as views, overlay};
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const HOME: &str = "com.example.placements.launcher";
const TAB: &str = "plugin-view:com.example.placements:com.example.placements.tab";
const TAB_SELECT: &str = "plugin-tab-com.example.placements.tab";
const TAB_CLOSE: &str = "plugin-tab-close-com.example.placements.tab";
const CLOSE: &str = "plugin-overlay-close";

fn probe(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"com.example.placements","name":"placements","publisher":"example",
        "version":"1.0.0","displayName":"Placements","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","views.vault-pages"]},
        "activationEvents":["onView:com.example.placements.launcher"],"permissions":{"required":["views"]},
        "contributes":{"views":[
            {"id":HOME,"title":"Launcher","location":"vault-page"},
            {"id":"com.example.placements.aside","title":"Side","location":"aside"},
            {"id":"com.example.placements.panel","title":"Bottom","location":"panel"},
            {"id":"com.example.placements.modal","title":"Dialog","location":"modal"},
            {"id":"com.example.placements.tab","title":"Tab","location":"tab"},
            {"id":"com.example.placements.hidden","title":"Hidden","location":"aside","when":"netcatty.surface == 'impossible'"}
        ]}
    });
    let mut pkg = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    pkg.start_file("netcatty.plugin.json", opts).unwrap();
    pkg.write_all(manifest.to_string().as_bytes()).unwrap();
    pkg.start_file("index.js", opts).unwrap();
    pkg.write_all(br#"
export default {activate(api) {
  const prefix="com.example.placements.";
  const slots=new Map();
  const button=id=>({kind:"Button",id,props:{title:id},events:["click"],
    children:[{id:id+"Label",kind:"text",text:id}]});
  for(const name of ["launcher","aside","panel","modal","tab","hidden"]) {
    const view=prefix+name;
    api.subscriptions.add(api.views.onDidReceiveMessage(view,async m=>{
      const instanceId=m.instanceId;
      const send=op=>api.views.postMessage(view,{kind:"host-ui.v2.update",
        instanceId,sequence:++slots.get(instanceId).seq,ops:[op]});
      const set=(nodeId,text)=>send({op:"setText",nodeId,text});
      if(m.kind==="host-ui.open"){
        if(name!=="launcher" && "params" in m)throw Error("activation data leaked into open");
        slots.set(instanceId,{seq:0,activations:0});
        const commands=name==="launcher"?["aside","panel","modal","tab","again","hidden","foreign","occupancy","launcher"]:
          name==="tab"?["stack"]:["inside"];
        send({op:"insert",parentId:"~",index:0,node:{kind:"Stack",id:"root",
          props:{direction:"col",layout:{width:"100%",height:"100%"}},
          children:[...commands.map(button),{kind:"text",id:"state",text:name},
            {kind:"text",id:"result",text:"idle"}]}});
      } else if(m.kind==="host-ui.close")slots.delete(instanceId);
      else if(m.kind==="host-ui.activate"){
        const value="params" in m?(m.params===null?"null":m.params.command):"absent";
        set("state",name+" "+value+" "+(++slots.get(instanceId).activations));
      } else if(m.kind==="host-ui.event" && m.event.type==="click"){
        const cmd=m.event.nodeId;
        if(cmd==="occupancy"){set("result","slots "+slots.size);return;}
        if(cmd==="inside"){set("result","clicked "+name);return;}
        const location=cmd==="again"?"tab":cmd==="stack"?"modal":cmd;
        const viewId=cmd==="foreign"?"com.example.other.modal":prefix+location;
        const request={viewId};
        if(cmd!=="aside")request.params=cmd==="panel"?null:{command:cmd};
        try{
          const r=await api.views.open(request);
          const expected=location==="launcher"?"vault-page":location;
          if(slots.has(instanceId))set("result",r.opened&&r.focused&&r.location===expected?"opened "+cmd:"wrong result");
        }catch(e){if(slots.has(instanceId))set("result","denied "+cmd+" "+String(e));}
      }
    }));
  }
}};
"#).unwrap();
    pkg.finish().unwrap();
}

fn text(ui: &VisualTestContext, key: &str, id: &str) -> String {
    ui.read(|cx| {
        if let HostDrawnPageStatus::Error(e) = views::render_state(key, cx) {
            panic!("{key}: {e}")
        }
        views::semantic_state(key, cx)
            .and_then(|tree| tree.node(id).map(|n| n.text.clone()))
            .unwrap_or_default()
    })
}

fn open(
    ui: &mut VisualTestContext,
    button: &'static str,
    container: &'static str,
    state: &str,
) -> String {
    wait(ui, button, |u| u.debug_bounds(button).is_some());
    click(ui, button);
    let mut key = String::new();
    wait(ui, state, |u| {
        key = u.read(|cx| overlay::active_key(cx).unwrap_or_default().to_owned());
        let result = text(u, HOME, "result");
        if result.starts_with("denied ")
            && !result.starts_with("denied hidden")
            && !result.starts_with("denied foreign")
        {
            panic!("{result}");
        }
        !key.is_empty() && text(u, &key, "state") == state && u.debug_bounds(container).is_some()
    });
    let viewport = ui.update(|w, _| w.viewport_size());
    let rect = ui.debug_bounds(container).unwrap();
    assert!(
        rect.size.width > px(120.) && rect.size.height > px(80.),
        "{rect:?}"
    );
    match container {
        "plugin-overlay-aside" => {
            assert!((rect.right() - viewport.width).abs() <= px(3.));
            assert!((rect.size.width - px(420.)).abs() <= px(3.));
        }
        "plugin-overlay-panel" => {
            assert!((rect.bottom() - viewport.height).abs() <= px(3.));
            assert!(rect.size.height < viewport.height * 0.5);
        }
        "plugin-overlay-modal" => {
            assert!((rect.center().x - viewport.width * 0.5).abs() <= px(3.));
            assert!(rect.size.width <= px(803.));
        }
        "plugin-overlay-tab" => {
            assert!(rect.size.width > viewport.width * 0.8);
            assert!(ui.debug_bounds(CLOSE).is_none());
        }
        _ => unreachable!(),
    }
    key
}

fn close(ui: &mut VisualTestContext, key: &str, button: &'static str) {
    let (mount, tree) = ui.read(|cx| {
        (
            views::mount(key, cx),
            Arc::downgrade(&views::semantic_state(key, cx).unwrap()),
        )
    });
    assert!(mount.upgrade().is_some());
    click(ui, button);
    wait(ui, "closed view releases its mount and last tree", |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none()
    });
}

pub(super) fn open_vault_peer(
    app: &TestAppContext,
    shell: &Entity<NetcattyShell>,
    root: &std::path::Path,
) -> VisualTestContext {
    use gpui_kit::test::TestWindowExt;
    let (handle, peer) = app.update(|cx| {
        let appearance = shell.read(cx).appearance.clone();
        let vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
        let settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| {
                NetcattyShell::with_window_role(
                    appearance,
                    Some(vault),
                    Some(settings),
                    ShellWindowRole::SessionPeer,
                    None,
                    w,
                    cx,
                )
            })
        })
        .unwrap()
    });
    let mut peer_ui = VisualTestContext::from_window(handle, app);
    peer_ui.update(|w, cx| {
        w.activate_window();
        peer.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx))
    });
    peer_ui.run_until_parked();
    peer_ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        peer_ui.read(|cx| peer.read(cx).active_tab_id.clone()),
        VAULT_TAB_ID
    );
    peer_ui
}

#[::core::prelude::v1::test]
fn installed_plugin_opens_all_contribution_placements() {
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
    let vault = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)))
    };
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx);
    });
    vault(&mut ui);
    wait(&mut ui, "vault launcher", |u| {
        u.read(|cx| {
            cx.global::<VaultNavSidebarPrefs>()
                .plugin_pages
                .iter()
                .any(|p| p.plugin_view_id == HOME)
        })
    });
    ui.update(|_, cx| {
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        assert_eq!(prefs.plugin_pages.len(), 1);
        prefs.selected_plugin_nav_id = Some(prefs.plugin_pages[0].nav_id.clone());
        cx.refresh_windows();
    });
    wait(&mut ui, "launcher visible", |u| {
        text(u, HOME, "state") == "launcher"
    });
    let launcher = ui.read(|cx| views::mount(HOME, cx));
    for (button, error) in [
        ("plugin-button-hidden", "denied hidden"),
        ("plugin-button-foreign", "denied foreign"),
    ] {
        click(&mut ui, button);
        wait(&mut ui, error, |u| {
            text(u, HOME, "result").starts_with(error)
        });
        assert!(ui.read(|cx| overlay::active_key(cx).is_none()));
    }
    // Opening the current vault page again must deliver each activation to
    // the mounted view, not just acknowledge or recreate it.
    for seq in 1..=2 {
        click(&mut ui, "plugin-button-launcher");
        wait(&mut ui, "reopen launcher with parameters", |u| {
            let result = text(u, HOME, "result");
            assert!(
                !result.starts_with("denied launcher") && result != "wrong result",
                "{result}"
            );
            result == "opened launcher"
                && text(u, HOME, "state") == format!("launcher launcher {seq}")
        });
        assert!(launcher.upgrade().is_some());
        assert!(ui.read(|cx| overlay::active_key(cx).is_none()));
    }
    // A session peer shares the profile, but does not own plugin views.
    use gpui_kit::test::TestWindowExt;
    let mut peer_ui = open_vault_peer(&app, &shell, root.path());
    assert!(peer_ui.debug_bounds("plugin-button-launcher").is_none());
    let nav = "vault-nav-plugin-vault:com.example.placements.launcher";
    assert!(ui.debug_bounds(nav).is_some());
    assert!(peer_ui.debug_bounds(nav).is_none());
    click(&mut peer_ui, "vault-nav-hosts");
    peer_ui.run_until_parked();
    assert!(ui.read(|cx| cx
        .global::<VaultNavSidebarPrefs>()
        .selected_plugin_page()
        .is_some()));
    assert!(ui.read(|cx| launcher.ptr_eq(&views::mount(HOME, cx))));
    ui.update(|w, _| w.activate_window());
    // Electron autofocuses the dialog's close control. Verify that the
    // keyboard works before any pointer interaction inside the dialog.
    let modal = open(
        &mut ui,
        "plugin-button-modal",
        "plugin-overlay-modal",
        "modal modal 1",
    );
    let old = ui.read(|cx| views::mount(&modal, cx));
    peer_ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    assert!(peer_ui.debug_bounds("plugin-overlay-modal").is_none());
    assert!(peer_ui.debug_bounds(CLOSE).is_none());
    peer_ui.simulate_keystrokes("enter");
    peer_ui.run_until_parked();
    assert!(old.upgrade().is_some());
    peer_ui.update(|w, _| w.remove_window());
    ui.update(|w, _| w.activate_window());
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "activate focused close button", |u| {
        old.upgrade().is_none() && u.debug_bounds(CLOSE).is_none()
    });
    let cycles = std::env::var("NETCATTY_PLACEMENT_CYCLES")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(2)
        .max(2);
    let mut cycle = |n: usize| {
        for (button, selector, location, params) in [
            (
                "plugin-button-aside",
                "plugin-overlay-aside",
                "aside",
                "absent",
            ),
            (
                "plugin-button-panel",
                "plugin-overlay-panel",
                "panel",
                "null",
            ),
            (
                "plugin-button-modal",
                "plugin-overlay-modal",
                "modal",
                "modal",
            ),
        ] {
            let key = open(&mut ui, button, selector, &format!("{location} {params} 1"));
            click(&mut ui, "plugin-button-inside");
            wait(&mut ui, "guest received interaction", |u| {
                text(u, &key, "result") == format!("clicked {location}")
            });
            close(&mut ui, &key, CLOSE);
            wait(&mut ui, "launcher received success", |u| {
                text(u, HOME, "result") == format!("opened {location}")
            });
        }
        let key = open(
            &mut ui,
            "plugin-button-tab",
            "plugin-overlay-tab",
            "tab tab 1",
        );
        let tab = ui.read(|cx| {
            assert_eq!(shell.read(cx).active_tab_id, TAB);
            views::mount(&key, cx)
        });
        vault(&mut ui);
        wait(&mut ui, "inactive plugin tab hidden", |u| {
            u.debug_bounds("plugin-overlay-tab").is_none() && u.debug_bounds(TAB_SELECT).is_some()
        });
        assert!(tab.upgrade().is_some());
        click(&mut ui, TAB_SELECT);
        wait(&mut ui, "restore existing tab", |u| {
            u.debug_bounds("plugin-overlay-tab").is_some()
        });
        assert_eq!(text(&ui, &key, "state"), "tab tab 1");
        vault(&mut ui);
        assert_eq!(
            key,
            open(
                &mut ui,
                "plugin-button-again",
                "plugin-overlay-tab",
                "tab again 2"
            )
        );
        let above = open(
            &mut ui,
            "plugin-button-stack",
            "plugin-overlay-modal",
            "modal stack 1",
        );
        close(&mut ui, &above, CLOSE);
        wait(&mut ui, "tab survived overlay", |u| {
            u.debug_bounds("plugin-overlay-tab").is_some()
                && text(u, &key, "result") == "opened stack"
        });
        assert!(tab.upgrade().is_some());
        close(&mut ui, &key, TAB_CLOSE);
        vault(&mut ui);
        wait(&mut ui, "back to launcher", |u| {
            u.debug_bounds(TAB_SELECT).is_none() && u.debug_bounds("plugin-button-tab").is_some()
        });
        assert!(launcher.upgrade().is_some());
        // A host-side weak reference alone cannot prove that the plugin got
        // host-ui.close. Ask the still-running guest to count its live views.
        click(&mut ui, "plugin-button-occupancy");
        wait(&mut ui, "guest retained only launcher", |u| {
            let occupancy = text(u, HOME, "result");
            if occupancy.starts_with("slots ") {
                assert_eq!(occupancy, "slots 1")
            }
            occupancy == "slots 1"
        });
        ui.update(|w, cx| w.simulate_next_frame(cx));
        ui.run_until_parked();
        // Pass the idle timeout with the launcher still visible. Pending
        // timers from the previous tab must not discard its current state.
        if n % 10 == 0 {
            ui.cx
                .background_executor
                .advance_clock(std::time::Duration::from_secs(301));
            ui.run_until_parked();
            assert!(launcher.upgrade().is_some());
        }
        if n == 1 {
            eprintln!("all four placements, refocus, nested dialog and guest cleanup verified");
        }
    };
    for n in 1..=cycles {
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| cycle(n));
        #[cfg(not(target_os = "macos"))]
        cycle(n);
        if n % 10 == 0 {
            eprintln!("closed {n} cycles");
            #[cfg(target_os = "macos")]
            crate::runtime::plugin_test_memory::report();
        }
    }
    let key = open(
        &mut ui,
        "plugin-button-modal",
        "plugin-overlay-modal",
        "modal modal 1",
    );
    let mount = ui.read(|cx| views::mount(&key, cx));
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "disable closes plugin contributions", |u| {
        launcher.upgrade().is_none()
            && mount.upgrade().is_none()
            && u.debug_bounds(CLOSE).is_none()
            && u.read(|cx| overlay::active_key(cx).is_none())
    });
    app.quit();
}
