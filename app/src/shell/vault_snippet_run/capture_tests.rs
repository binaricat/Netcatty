//! Isolated mock vault. Never confirm the Run dialog or open a connection.
use super::*;
use crate::chrome::vault::snippets::SnippetsContextTarget;
use gpui_kit::{HeadlessAppContext, InputEvent, test::TestWindowExt};

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SNIPPETS_CAPTURE and the macOS Metal renderer"]
fn snippets_parity_capture() {
    let output = "NETCATTY_SNIPPETS_CAPTURE";
    let out = std::path::PathBuf::from(std::env::var_os(output).unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, shell) = app.update(|cx| {
        cx.set_global(ui_test_support::OfflineHome(root.to_owned()));
        cx.set_global(
            crate::chrome::side_panel::ai_chat::codex_model::FixtureHome(root.join("codex")),
        );
        cx.set_global(
            crate::chrome::side_panel::ai_chat::agent_discovery::FixtureDirectory(
                root.join("agents"),
            ),
        );
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        netcatty_ui::init_markdown_editor(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        cx.set_reduce_motion(true);
        let appearance = crate::theme::init_appearance(cx);
        let mut settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        settings
            .update_settings(|s| s.ui_language = "en".into())
            .unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();

        let mut payload = vault.payload().clone();
        payload.snippet_packages = vec!["Ops".into(),"Ops/Logs".into(),"Cloud".into()];
        payload.snippets = serde_json::from_value(serde_json::json!([
 {"id":"disk","label":"Disk usage","command":"df -h","kind":"snippet","trigger":"manual","shortkey":"Ctrl+D"},
 {"id":"logs","label":"Service logs","command":"journalctl -u {{service}}","kind":"snippet","trigger":"manual","targets":["lab"]},
 {"id":"auto","label":"Read status","command":"return 1","kind":"script","language":"javascript","trigger":"manual"},
 {"id":"ops","label":"Kernel","command":"uname -a","kind":"snippet","package":"Ops","trigger":"manual"},
 {"id":"auth","label":"Login history","command":"last -n 10","kind":"snippet","package":"Ops/Logs","trigger":"manual"},
 {"id":"cloud","label":"Workers","command":"kubectl get pods","kind":"snippet","package":"Cloud","trigger":"manual"}
])).unwrap();
        let long = std::env::var_os("NETCATTY_SNIPPETS_LONG").is_some();
        if long {
            payload.snippets[2].command = (0..80).map(|i| "// Read the current session\nasync function statusINDEX() {\n  const text = await nct.screen.getText();\n  if (text.includes('ready')) {\n    return { ready: true, index: INDEX };\n  }\n  return null;\n}\n".replace("INDEX", &i.to_string())).collect();
        }
        payload.hosts = serde_json::from_value(serde_json::json!([
             {"id":"lab","label":"Atlas","hostname":"atlas.invalid","protocol":"ssh","os":"linux","username":"demo","tags":[]}
        ])).unwrap();
        vault.replace_payload(payload).unwrap();
        let (main, shell) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1250.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx)
                })
            },
        )
        .unwrap();

        shell.update(cx, |s, cx| {
            s.appearance
                .update(cx, |store, cx| store.set_ui_language("en", cx));

            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_nav_section=VaultNavSection::Scripts;
            assert_eq!(s.vault_subpages.snippets.items.len(),6);
            cx.notify();
        });
        (main.into(),shell)
    });
    for name in [
        "library",
        "quick",
        "package",
        "search",
        "missing",
        "menu",
        "run",
        "editor",
        "expanded",
        "resized",
        "new",
        "history",
        "script",
        "script-dialog",
        "script-output",
        "script-pattern",
    ] {
        app.update_window(handle, |_, w, cx| {
            shell.update(cx, |s, cx| {
                use SnippetsAction as A;
                if name == "history" {
                    s.vault_subpages.snippets.shell_history = [
                        ("r1", "demo status", chrono::Utc::now().timestamp_millis()),
                        ("r2", "sample report", 1738929600000),
                    ]
                    .into_iter()
                    .map(|(id, command, timestamp)| {
                        crate::chrome::vault::snippets::ShellHistoryPreviewItem {
                            id: id.into(),
                            command: command.into(),
                            host_label: "Atlas".into(),
                            timestamp,
                        }
                    })
                    .collect();
                }
                if name == "quick" {
                    s.new_library_command("echo {{message}}".into(), w, cx);
                } else if name == "package" {
                    s.handle_library_dialog_key(&gpui_kit::Keystroke::parse("escape").unwrap(),cx);
                }
                if matches!(name, "script-output" | "script-pattern") {
                    s.close_quick_script_editor(w, cx);
                }
                let mut dispatch = |a| {
                    s.handle_vault_action(
                        VaultAction::Subpage(VaultSubpageAction::Snippets(a)),
                        w,
                        cx,
                    )
                };
                match name {
                    "package" => dispatch(A::SelectPackage(Some("Ops".into()))),
                    "search" | "missing" => {
                        dispatch(A::ClearSearch);
                        dispatch(A::SetSearchQuery(if name == "search" {
                            "get pods".into()
                        } else {
                            "get pods unavailable".into()
                        }));
                    }
                    "menu" => {
                        dispatch(A::ClearSearch);
                        dispatch(A::SelectPackage(None));
                        dispatch(A::OpenContextMenu(
                            SnippetsContextTarget::Snippet("logs".into()),
                            point(px(1006.), px(303.)),
                        ));
                    }
                    "run" => dispatch(A::RunItem("logs".into())),
                    "history" => dispatch(A::ToggleHistoryPanel),
                    "script-pattern" => {},
                    "script" => dispatch(A::OpenEditor("auto".into())),
                    "script-output" => {
                        dispatch(A::SetItemTrigger("auto".into(),
                            crate::chrome::vault::snippets::ScriptTrigger::OnOutput));
                        dispatch(A::ExpandScriptEditor("auto".into()));
                    }
                    "script-dialog" => dispatch(A::ExpandScriptEditor("auto".into())),
                    "expanded" => dispatch(A::SetCommandExpanded(true)),
                    "resized" => {
                        dispatch(A::SetCommandExpanded(false));
                        dispatch(A::ResizeCommand(200.));
                        dispatch(A::FinishResize);
                    }
                    "new" => dispatch(A::CreateNew(
                        crate::chrome::vault::snippets::SnippetKind::Snippet,
                    )),
                    "editor" => {
                        dispatch(A::CloseRunModal);
                        dispatch(A::OpenEditor("logs".into()));
                    }
                    _ => {}
                }
                let state = &s.vault_subpages.snippets;
                let mut visible: Vec<_> = state
                    .visible_items()
                    .into_iter()
                    .map(|i| i.id.as_str())
                    .collect();
                visible.sort_unstable();
                match name {
                    "library" | "quick" => assert_eq!(visible, ["auto", "disk", "logs"]),
                    "package" => assert_eq!(visible, ["ops"]),
                    "search" => assert_eq!(visible, ["cloud"]),
                    "missing" => assert!(visible.is_empty()),
                    "menu" => assert!(state.context_menu.is_some()),
                    "run" => assert_eq!(state.run_modal_item_id.as_deref(), Some("logs")),
                    "editor" => {
                        assert!(state.run_modal_item_id.is_none());
                        assert_eq!(state.editing_id.as_deref(), Some("logs"));
                    }
                    "history" => {
                        assert!(state.show_history_panel && state.shell_history.len() == 2)
                    }
                    "script-pattern" => {
                        assert!(s.quick_script_editor.is_none());
                        assert_eq!(state.draft_for("auto").unwrap().item.trigger,
                            crate::chrome::vault::snippets::ScriptTrigger::OnOutput);
                    }
                    "script" => assert!(state.script_draft() && state.command_height == 200.),
                    "script-dialog" | "script-output" => assert!(s.quick_script_editor.is_some()),
                    "expanded" => assert!(state.command_expanded),
                    "resized" => assert_eq!(state.command_height, 200.),
                    "new" => {
                        assert_eq!(state.items.len(), 6);
                        assert_eq!(state.command_height, 200.);
                        let draft = state.draft.as_ref().unwrap();
                        assert!(
                            draft.is_new
                                && draft.item.name.is_empty()
                                && draft.item.code.is_empty()
                        );
                    }
                    _ => unreachable!(),
                }
                cx.notify();
            });
        })
        .unwrap();
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        if name == "history" {
            app.update_window(handle, |_, w, cx| {
                w.dispatch_event(
                    MouseMoveEvent {
                        position: point(px(960.), px(130.)),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                w.render_frame(cx);
            })
            .unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        let image = app.capture_screenshot(handle).unwrap();
        if name == "script-dialog" && std::env::var_os("NETCATTY_SNIPPETS_LONG").is_some() {
            image.save(out.join("g-script-long.png")).unwrap();
            break;
        }
        image.save(out.join(format!("g-{name}.png"))).unwrap();
    }
}
