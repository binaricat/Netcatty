use super::*;
use crate::runtime::plugin_host_views as views;
use crate::shell::ui_test_support::{click, test_app, wait, window_with_app};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

fn package(path: &std::path::Path) {
    let mut manifest = serde_json::json!({
        "manifestVersion":1,"id":"org.example.palette","name":"palette","publisher":"example",
        "version":"1.0.0","displayName":"Aurora Toolbox","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","views.terminal-sidebar","views.vault-pages"]},
        "activationEvents":[],"permissions":{"required":["views"]},
        "contributes":{"views":[]}
    });
    for (kind, title, order, when) in [
        (
            "panel",
            "Lower Workbench",
            3,
            "netcatty.surface == 'commandPalette'",
        ),
        (
            "modal",
            "Floating Dialog",
            2,
            "netcatty.surface == 'commandPalette'",
        ),
        (
            "aside",
            "Side Toolbox",
            2,
            "netcatty.surface == 'commandPalette'",
        ),
        (
            "tab",
            "Full Worksheet",
            4,
            "netcatty.surface == 'commandPalette'",
        ),
        ("vault-page", "Vault Window", 5, ""),
        ("terminal-sidebar", "Console Detail", 6, ""),
        ("hidden", "Private Page", 0, "netcatty.surface == 'view'"),
    ] {
        let id = format!("org.example.palette.{kind}");
        let location = if kind == "hidden" { "aside" } else { kind };
        let mut entry =
            serde_json::json!({"id":id,"location":location,"title":title,"order":order});
        if !when.is_empty() {
            entry["when"] = serde_json::json!(when);
        }
        manifest["activationEvents"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!(format!("onView:{id}")));
        manifest["contributes"]["views"]
            .as_array_mut()
            .unwrap()
            .push(entry);
    }
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    writer.write_all(br#"
export default {activate(api) {
 let activations=0;
 for (const suffix of ["panel","modal","aside","tab","vault-page","terminal-sidebar","hidden"]) {
  const id="org.example.palette."+suffix;
  api.subscriptions.add(api.views.onDidReceiveMessage(id,m=>{
   if(m.kind==="host-ui.activate")activations++;
   if(m.kind==="host-ui.open")api.views.postMessage(id,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:1,
    ops:[{op:"insert",parentId:"~",index:0,node:{id:"marker",kind:"text",text:activations?"unexpected views.open activation":suffix}}]});
  }));
 }
}};
"#).unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn plugin_palette_search_and_open() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("palette.ncpkg");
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
    wait(&mut ui, "palette declarations", |ui| {
        ui.read(|cx| !views::overlay::palette(cx).is_empty())
    });
    let search = |ui: &mut VisualTestContext, query: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx)
            })
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_input(query);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    search(&mut ui, "Aurora Toolbox");
    let first = ui.read(|cx| {
        let items = shell.read(cx).quick_switcher_items(&[], &[], cx);
        let targets: Vec<_> = items
            .into_iter()
            .filter_map(|item| match item {
                QuickSwitcherItem::Plugin(crate::chrome::overlays::PluginPaletteItem::View { target, .. }) => Some(target),
                _ => None,
            })
            .collect();
        assert_eq!(
            targets
                .iter()
                .map(|v| v.location.as_str())
                .collect::<Vec<_>>(),
            [
                "aside",
                "modal",
                "panel",
                "tab",
                "vault-page",
                "terminal-sidebar"
            ]
        );
        targets[0].clone()
    });
    assert!(ui
        .debug_bounds("qs-plugin-org.example.palette.hidden")
        .is_none());
    // The complete catalog overflows: the selected plugin row must fill the
    // scrolling content width and leave only the 10px scrollbar gutter.
    let list = ui.debug_bounds("quick-switcher-list").unwrap();
    let row = ui.debug_bounds("qs-plugin-org.example.palette.aside").unwrap();
    assert!((row.left() - list.left()).abs() < px(1.)
        && (row.right() + px(10.) - list.right()).abs() < px(1.),
        "overflowing plugin row {row:?}, viewport {list:?}");
    ui.simulate_keystrokes("escape");
    let cycles = std::env::var("NETCATTY_PALETTE_CYCLES")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let mut cycle = |n| {
        for (query, button, kind, overlay) in [
            (
                "Side Toolbox",
                "qs-plugin-org.example.palette.aside",
                "aside",
                "plugin-overlay-aside",
            ),
            (
                "org.example.palette.modal",
                "qs-plugin-org.example.palette.modal",
                "modal",
                "plugin-overlay-modal",
            ),
            (
                "Lower Workbench",
                "qs-plugin-org.example.palette.panel",
                "panel",
                "plugin-overlay-panel",
            ),
            (
                "Full Worksheet",
                "qs-plugin-org.example.palette.tab",
                "tab",
                "plugin-overlay-tab",
            ),
        ] {
            if kind == "tab" && n != cycles {
                continue;
            }
            search(&mut ui, query);
            assert_eq!(
                ui.debug_bounds(button)
                    .expect("visible plugin row")
                    .size
                    .height,
                px(56.)
            );
            let list = ui.debug_bounds("quick-switcher-list").unwrap();
            let row = ui.debug_bounds(button).unwrap();
            assert!((row.left() - list.left()).abs() < px(1.)
                && (row.right() - list.right()).abs() < px(1.),
                "single plugin row {row:?}, viewport {list:?}");
            if kind == "aside" {
                ui.simulate_keystrokes("enter")
            } else {
                click(&mut ui, button)
            }
            wait(&mut ui, kind, |ui| {
                ui.debug_bounds(overlay).is_some()
                    && ui.read(|cx| {
                        views::overlay::active_key(cx)
                            .and_then(|key| views::semantic_state(key, cx))
                            .is_some_and(|tree| {
                                tree.node("marker").is_some_and(|n| {
                                    assert_eq!(n.text, kind);
                                    true
                                })
                            })
                    })
            });
            if kind != "tab" {
                let mount = ui.read(|cx| views::mount(views::overlay::active_key(cx).unwrap(), cx));
                assert!(mount.upgrade().is_some());
                click(&mut ui, "plugin-overlay-close");
                wait(&mut ui, "dismiss placement", |ui| {
                    ui.debug_bounds(overlay).is_none() && mount.upgrade().is_none()
                });
            }
        }
        // render_frame alone does not drain GPUI's on_next_frame queue.
        ui.update(|w, cx| w.simulate_next_frame(cx));
        ui.run_until_parked();
        if n % 10 == 0 && n != cycles {
            ui.cx
                .background_executor
                .advance_clock(std::time::Duration::from_secs(301));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
    };
    for n in 1..=cycles {
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| cycle(n));
        #[cfg(not(target_os = "macos"))]
        cycle(n);
        if n % 10 == 0 {
            eprintln!("palette cycle {n}");
            #[cfg(target_os = "macos")]
            crate::runtime::plugin_test_memory::report();
        }
    }
    search(&mut ui, "Vault Window");
    click(&mut ui, "qs-plugin-org.example.palette.vault-page");
    wait(&mut ui, "vault", |ui| {
        ui.read(|cx| {
            shell.read(cx).active_tab_id == VAULT_TAB_ID
                && views::semantic_state("org.example.palette.vault-page", cx).is_some_and(|tree| {
                    tree.node("marker").is_some_and(|n| {
                        assert_eq!(n.text, "vault-page");
                        true
                    })
                })
        })
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
        })
    });
    wait(&mut ui, "terminal", |u| {
        u.debug_bounds("plugin-term-sb-org.example.palette.terminal-sidebar")
            .is_some()
    });
    search(&mut ui, "Console Detail");
    click(&mut ui, "qs-plugin-org.example.palette.terminal-sidebar");
    wait(&mut ui, "terminal page", |u| {
        u.debug_bounds("plugin-terminal-sidebar-org.example.palette.terminal-sidebar")
            .is_some()
    });
    search(&mut ui, "Side Toolbox");
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait(&mut ui, "removed", |u| {
        u.read(|cx| views::overlay::palette(cx).is_empty())
    });
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_palette_target(first, w, cx)));
    assert!(ui.read(|cx| views::overlay::active_key(cx).is_none()));
    app.quit();
}
