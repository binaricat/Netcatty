use super::*;
use crate::shell::ui_test_support::scroll_click;
use gpui_kit::test::TestWindowExt;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
fn edit(ui: &mut VisualTestContext, id: &'static str, text: &str) {
    scroll_click(ui, id);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    if text.is_empty() {
        ui.simulate_keystrokes("backspace");
    } else {
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-v"
        } else {
            "ctrl-v"
        });
    }
    frame(ui);
}

#[::core::prelude::v1::test]
fn host_font_size_direct_edit_arrows_limits_and_reset_persist() {
    use crate::shell::ui_test_support::offline_window;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let key = "host-aside.font-size";
    let id = "size-test";
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(Host {
                    id: id.into(),
                    label: "size test".into(),
                    hostname: "size.invalid".into(),
                    ..Default::default()
                })
                .unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside(id, w, cx);
        })
    });
    frame(&mut ui);
    let save = |ui: &mut VisualTestContext| {
        let host = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.save_host_form(cx).unwrap();
                s.vault_runtime = Some(s.vault_runtime.as_ref().unwrap().reopen().unwrap());
                s.refresh_named_rows();
                s.open_edit_host_aside(id, w, cx);
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host(id)
                    .unwrap()
                    .clone()
            })
        });
        frame(ui);
        (host.font_size, host.font_size_override)
    };
    let value = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), key, cx))
    };
    let global = value(&mut ui);
    assert_eq!(save(&mut ui), (None, None));
    edit(&mut ui, key, "31");
    assert_eq!(value(&mut ui), "31");
    ui.simulate_keystrokes("up up");
    frame(&mut ui);
    assert_eq!(value(&mut ui), "32");
    scroll_click(&mut ui, "host-aside-font-inc");
    edit(&mut ui, key, "33");
    assert_eq!(value(&mut ui), "32");
    assert_eq!(save(&mut ui), (Some(32.), Some(true)));
    scroll_click(&mut ui, "host-aside-font-dec");
    edit(&mut ui, key, "9");
    assert_eq!(value(&mut ui), "31");
    scroll_click(&mut ui, "host-font-size-reset");
    assert_eq!(value(&mut ui), global);
    assert_eq!(save(&mut ui), (None, Some(false)));
}

#[::core::prelude::v1::test]
fn group_font_size_direct_edit_inherited_and_global_are_distinct() {
    use crate::shell::ui_test_support::offline_window;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let key = "group-aside.font-size";
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.custom_groups = vec!["Parent".into(), "Parent/Child".into()];
            for group in [
                serde_json::json!({"path":"Parent","fontSize":17}),
                serde_json::json!({"path":"Parent/Child","port":22}),
            ] {
                payload
                    .group_configs
                    .push(serde_json::from_value(group).unwrap());
            }
            v.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Parent/Child", w, cx);
        })
    });
    frame(&mut ui);
    let save = |ui: &mut VisualTestContext| {
        let saved = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.save_group_form(cx).unwrap();
                s.vault_runtime = Some(s.vault_runtime.as_ref().unwrap().reopen().unwrap());
                s.refresh_named_rows();
                s.open_group_form("Parent/Child", w, cx);
                let g = s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .payload()
                    .group_configs
                    .iter()
                    .find(|g| g.path == "Parent/Child")
                    .unwrap();
                (g.font_size, g.font_size_override)
            })
        });
        frame(ui);
        saved
    };
    let value = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), key, cx))
    };
    assert_eq!(value(&mut ui), "17");
    edit(&mut ui, key, "9");
    assert_eq!(save(&mut ui), (None, None));
    edit(&mut ui, key, "10");
    ui.simulate_keystrokes("down");
    frame(&mut ui);
    assert_eq!(save(&mut ui), (Some(10.), Some(true)));
    assert_eq!(value(&mut ui), "10");
    scroll_click(&mut ui, "group-font-size-reset");
    assert_eq!(save(&mut ui), (None, Some(false)));
    let global = ui.read(|cx| {
        netcatty_terminal::themes::GlobalTerminalAppearance::current(cx).terminal_font_size
    });
    assert_eq!(value(&mut ui), global.to_string());
}
