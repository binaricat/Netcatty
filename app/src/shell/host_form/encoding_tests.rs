use super::*;
use crate::shell::ui_test_support::{click, scroll_click, window};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn telnet_encoding_inherits_overrides_and_resets_on_reopen() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    let id = "telnet-encoding-test";
    ui.update(|w,cx| shell.update(cx,|s,cx|{
        let v=s.vault_runtime.as_mut().unwrap();
        let mut p=v.payload().clone();
        let h:Host=serde_json::from_value(serde_json::json!({"id":id,"label":"Terminal","hostname":"host.invalid","username":"","os":"linux","group":"Lab/Child","protocol":"telnet"})).unwrap();
        p.group_configs.push(serde_json::from_value(serde_json::json!({"path":"Lab","charset":"Shift_JIS"})).unwrap());
        p.hosts.push(h);v.replace_payload(p).unwrap();
        s.refresh_named_rows();
        s.open_edit_host_aside(id,w,cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "host-telnet-encoding");
    // Imported encodings remain available after the fallback, followed by UTF-8 and GB18030.
    assert!(ui
        .debug_bounds("host-telnet-encoding-list-option-3")
        .is_some());
    click(&mut ui, "host-telnet-encoding-list-option-3");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(
                HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).charset.as_deref(),
                Some("GB18030")
            );
            s.save_host_form(cx).unwrap();
            assert_eq!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host(id)
                    .unwrap()
                    .charset
                    .as_deref(),
                Some("GB18030")
            );
            s.open_edit_host_aside(id, w, cx);
        })
    });
    scroll_click(&mut ui, "host-telnet-encoding");
    assert!(ui
        .debug_bounds("host-telnet-encoding-list-option-3")
        .is_none());
    click(&mut ui, "host-telnet-encoding-list-option-0");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            assert_eq!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host(id)
                    .unwrap()
                    .charset,
                None
            );
            s.open_edit_host_aside(id, w, cx);
        })
    });
    scroll_click(&mut ui, "host-telnet-encoding");
    assert!(ui
        .debug_bounds("host-telnet-encoding-list-option-3")
        .is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn group_ssh_and_telnet_share_encoding_and_preserve_imported_weight() {
    use crate::shell::ui_test_support::offline_window;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec!["Lab".into(), "Lab/Child".into()];
            for group in [
                serde_json::json!({"path":"Lab","charset":"Shift_JIS","fontWeight":600,"fontSize":19}),
                serde_json::json!({"path":"Lab/Child","port":22,"telnetPort":23,"fontWeight":450}),
            ] {
                payload.group_configs.push(serde_json::from_value(group).unwrap());
            }
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Lab/Child", w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    let save = |ui: &mut VisualTestContext| {
        click(ui, "group-aside-save-check");
        let g = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let g = vault
                    .payload()
                    .group_configs
                    .iter()
                    .find(|g| g.path == "Lab/Child")
                    .unwrap()
                    .clone();
                s.vault_runtime = Some(vault);
                s.refresh_named_rows();
                s.open_group_form("Lab/Child", w, cx);
                g
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        g
    };
    scroll_click(&mut ui, KEY_GROUP_ENCODING);
    ui.simulate_keystrokes("g b enter");
    let saved = save(&mut ui);
    assert_eq!(saved.charset.as_deref(), Some("GB18030"));
    assert_eq!(saved.font_weight, Some(450));
    assert_eq!(saved.font_weight_override, None);
    scroll_click(&mut ui, "group-protocol-telnet");
    scroll_click(&mut ui, KEY_GROUP_ENCODING);
    assert!(ui
        .debug_bounds("group-aside.charset-list-option-3")
        .is_none());
    click(&mut ui, "group-aside.charset-list-option-0");
    scroll_click(&mut ui, KEY_GROUP_WEIGHT);
    // First rows are fallback, imported 450 and then 100 through 900.
    ui.simulate_keystrokes("2 0 0 enter");
    scroll_click(&mut ui, "group-font-inc");
    ui.update(|w, cx| {
        assert_eq!(
            HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).group_font_size,
            Some(20)
        )
    });
    scroll_click(&mut ui, "group-font-size-reset");
    let saved = save(&mut ui);
    assert_eq!(saved.charset, None);
    assert_eq!(saved.font_weight, Some(200));
    assert_eq!(saved.font_weight_override, Some(true));
    assert_eq!(saved.font_size_override, Some(false));
    assert_eq!(saved.font_size, None);
    scroll_click(&mut ui, KEY_GROUP_WEIGHT);
    click(&mut ui, "group-aside.font-weight-list-option-0");
    let saved = save(&mut ui);
    assert_eq!(saved.font_weight, None);
    assert_eq!(saved.font_weight_override, Some(false));
    scroll_click(&mut ui, KEY_GROUP_ENCODING);
    assert!(ui
        .debug_bounds("group-aside.charset-list-option-3")
        .is_some());
    app.quit();
}
