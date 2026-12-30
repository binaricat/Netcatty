use super::*;
use crate::runtime::vault_runtime::VaultRuntime;
use crate::shell::ui_test_support::{click, menu, offline_window};
use gpui_kit::{test::TestWindowExt, AppContext as _, VisualTestContext, WindowOptions};
use netcatty_terminal::{
    backend::{RecordingByteSink, ToolbarPreference},
    SessionStatus, TerminalView,
};
use serde_json::json;

#[::core::prelude::v1::test]
fn device_toolbar_and_host_encoding_survive_an_offline_restart() {
    let root = tempfile::tempdir().unwrap();
    let host:Host=serde_json::from_value(json!({"id":"lab 1","label":"lab","protocol":"ssh","hostname":"lab.invalid","charset":"GBK"})).unwrap();
    let key = "netcatty_terminal_encoding_by_host_v1:lab%201";
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(host.clone()).unwrap();
    drop(vault);
    let settings = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings().update_local_ui::<serde_json::Value>(TOOLBAR, |raw|*raw=json!({"order":["encoding","search","browser","recording"],"placement":{"encoding":"show","search":"collapse","browser":"hide","recording":"show"}})).unwrap();
    settings()
        .update_local_ui::<Encodings>(ENCODINGS, |map| {
            map.insert(key.into(), "utf-8".into());
        })
        .unwrap();
    for restart in [false, true] {
        let (test, shell, _main) = offline_window(root.path());
        let (handle, mirror, session, sink) = test.update(|cx| {
            let sink = RecordingByteSink::new();
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "test-device",
                    "lab",
                    "lab.invalid",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            shell.update(cx, |s, cx| {
                s.apply_host_appearance(&session, Some(&host), cx)
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            let (handle, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx))
            })
            .unwrap();
            let (mirror, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx))
            })
            .unwrap();
            (handle, mirror, session, sink)
        });
        let mut other = VisualTestContext::from_window(mirror, &test);
        other.update(|w, cx| w.render_frame(cx));
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, _| w.activate_window());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("terminal-toolbar-Browser").is_none());
        if restart {
            assert_eq!(ui.read(|cx| session.read(cx).encoding.clone()), "gb18030");
            assert!(ui.debug_bounds("terminal-toolbar-Search").is_some());
            assert_eq!(
                ui.read(|cx| cx.global::<ToolbarPreference>().layout.to_wire()["order"][0].clone()),
                "search"
            );
            menu(&mut ui, "terminal-toolbar-overflow");
            click(&mut ui, "terminal-toolbar-custom-Highlight");
            assert!(ui
                .debug_bounds("terminal-toolbar-Highlight-collapse")
                .is_none());
            click(&mut ui, "terminal-toolbar-Highlight-hide");
            assert!(ui.debug_bounds("terminal-toolbar-Highlight").is_none());
            menu(&mut ui, "terminal-toolbar-overflow");
            click(&mut ui, "terminal-toolbar-reset");
            ui.run_until_parked();
            assert_eq!(
                settings().local_ui::<serde_json::Value>(TOOLBAR).unwrap(),
                netcatty_terminal::TerminalToolbarLayout::default().to_wire()
            );
            assert!(ui.debug_bounds("terminal-toolbar-Highlight").is_some());
            for (selector, state) in [
                ("terminal-toolbar-Browser-hide", "hide"),
                ("terminal-toolbar-Browser-collapse", "collapse"),
                ("terminal-toolbar-Browser-show", "show"),
            ] {
                menu(&mut ui, "terminal-toolbar-overflow");
                click(&mut ui, "terminal-toolbar-custom-Browser");
                click(&mut ui, selector);
                ui.run_until_parked();
                assert_eq!(
                    settings().local_ui::<serde_json::Value>(TOOLBAR).unwrap()["placement"]
                        ["browser"],
                    state
                );
                assert!(ui.debug_bounds("terminal-toolbar-custom-Browser").is_none());
                assert_eq!(
                    ui.debug_bounds("terminal-toolbar-Browser").is_some(),
                    state == "show"
                );
            }
            break;
        }
        assert!(ui.debug_bounds("terminal-toolbar-Search").is_none());
        assert!(other.debug_bounds("terminal-toolbar-Search").is_none());
        assert_eq!(ui.read(|cx| session.read(cx).encoding.clone()), "utf-8");
        click(&mut ui, "terminal-toolbar-Encoding");
        click(&mut ui, "terminal-context-GB18030");
        ui.run_until_parked();
        assert_eq!(sink.text_encodings.lock().last().unwrap(), "gb18030");
        assert_eq!(
            settings().local_ui::<Encodings>(ENCODINGS).unwrap()[key],
            "gb18030"
        );
        assert_eq!(
            ui.read(|cx| shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("lab 1")
                .unwrap()
                .charset
                .clone())
                .as_deref(),
            Some("GB18030")
        );
        click(&mut ui, "terminal-toolbar-Recording");
        ui.run_until_parked();
        assert!(ui.read(|cx| {
            shell
                .read(cx)
                .script_recorder
                .active("test-device")
                .is_some()
        }));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "terminal-stop-recording");
        ui.run_until_parked();
        assert!(ui.read(|cx| shell.read(cx).recording_save.is_some()));
        assert!(ui.read(|cx| {
            shell
                .read(cx)
                .script_recorder
                .active("test-device")
                .is_none()
        }));
        menu(&mut ui, "terminal-toolbar-overflow");
        click(&mut ui, "terminal-toolbar-custom-Search");
        click(&mut ui, "terminal-toolbar-Search-hide");
        assert!(ui.debug_bounds("terminal-toolbar-Search-show").is_some());
        click(&mut ui, "terminal-toolbar-Search-show");
        assert!(ui.debug_bounds("terminal-toolbar-custom-Search").is_none());
        menu(&mut ui, "terminal-toolbar-overflow");
        click(&mut ui, "terminal-toolbar-custom-Search");
        click(&mut ui, "terminal-toolbar-Search-earlier");
        ui.run_until_parked();
        other.update(|w, cx| w.render_frame(cx));
        assert!(other.debug_bounds("terminal-toolbar-Search").is_some());
        assert_eq!(
            settings().local_ui::<serde_json::Value>(TOOLBAR).unwrap()["order"][0],
            "search"
        );
    }
}
