use super::*;
use crate::shell::ui_test_support::{click, drag, offline_window, scroll_click};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{ScriptTrigger, Snippet};
use serde_json::json;

fn script(id: &str, extra: serde_json::Value) -> Snippet {
    let mut v =
        json!({"id":id,"label":id,"command":"fixture only","kind":"script","trigger":"onConnect"});
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}

fn draft(ui: &mut VisualTestContext) -> Vec<String> {
    ui.update(|w, cx| {
        HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
            .edited_queue
            .unwrap_or_default()
    })
}

#[::core::prelude::v1::test]
fn host_script_queue_picker_drag_remove_cancel_and_save() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1320.), px(975.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let host = Host {
                id: "edited".into(),
                hostname: "edited.invalid".into(),
                username: "tester".into(),
                label: "Edited".into(),
                group: Some("Lab/Sub".into()),
                connect_script_ids: Some(vec!["one".into(), "two".into()]),
                ..Default::default()
            };
            let peer = Host {
                id: "peer".into(),
                hostname: "peer.invalid".into(),
                username: "peer".into(),
                label: "Peer".into(),
                connect_script_ids: Some(vec!["kept".into()]),
                ..Default::default()
            };
            s.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&host),
                "Lab/Sub",
            );
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.hosts = vec![host, peer];
            payload.snippets = vec![
                script("all", json!({"targetsAllHosts":true})),
                script("lab", json!({"targetGroups":["Lab"]})),
                script("one", json!({"targets":["edited"]})),
                script("two", json!({"targets":["edited"]})),
                script("kept", json!({"targets":["peer"]})),
                script(
                    "manual",
                    json!({"trigger":"manual","targets":["peer"],"customData":true}),
                ),
                script("command", json!({"kind":"snippet"})),
            ];
            v.replace_payload(payload).unwrap();
            s.open_edit_host_aside("edited", w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-script-global-all").is_some());
    assert!(ui.debug_bounds("host-script-queue").is_some());
    assert!(ui.debug_bounds("host-script-group-lab").is_some());
    scroll_click(&mut ui, "host-script-picker-trigger");
    assert!(ui.debug_bounds("host-script-picker-opt-1").is_some());
    assert!(ui.debug_bounds("host-script-picker-opt-2").is_none());
    ui.update(|w, cx| w.input("manual", cx));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("host-script-picker-opt-1").is_none());
    click(&mut ui, "host-script-picker-opt-0");
    assert_eq!(draft(&mut ui), ["one", "two", "manual"]);
    let before = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    assert_eq!(
        before.payload().hosts[0]
            .connect_script_ids
            .as_deref()
            .unwrap(),
        ["one", "two"]
    );
    assert_eq!(
        before.payload().snippets[5].trigger,
        Some(ScriptTrigger::Manual)
    );
    drop(before);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.close_saved_host_editor(cx);
            s.open_edit_host_aside("edited", w, cx);
        });
        w.render_frame(cx);
    });
    assert!(draft(&mut ui).is_empty());
    scroll_click(&mut ui, "host-script-picker-trigger");
    click(&mut ui, "host-script-picker-opt-1");
    scroll_click(&mut ui, "host-script-row-manual");
    drag(
        &mut ui,
        "host-script-row-manual",
        "host-script-row-one",
        Some(false),
    );
    assert_eq!(draft(&mut ui), ["manual", "one", "two"]);
    scroll_click(&mut ui, "host-script-remove-one");
    assert_eq!(draft(&mut ui), ["manual", "two"]);
    click(&mut ui, "host-aside-save-footer");
    let after = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    let data = after.payload();
    let host = data.hosts.iter().find(|h| h.id == "edited").unwrap();
    assert_eq!(
        host.connect_script_ids.as_deref().unwrap(),
        ["manual", "two"]
    );
    assert_eq!(
        data.hosts
            .iter()
            .find(|h| h.id == "peer")
            .unwrap()
            .connect_script_ids
            .as_deref()
            .unwrap(),
        ["kept", "manual"]
    );
    assert!(
        data.snippets
            .iter()
            .find(|s| s.id == "one")
            .unwrap()
            .targets
            .is_none()
    );
    let manual = data.snippets.iter().find(|s| s.id == "manual").unwrap();
    assert_eq!(manual.trigger, Some(ScriptTrigger::OnConnect));
    assert_eq!(manual.targets.as_deref().unwrap(), ["peer", "edited"]);
    assert_eq!(manual.extras["customData"], true);
    let resolved = netcatty_domain::host_connect_scripts::resolve_connect_scripts_for_host(
        host,
        &data.snippets,
    );
    assert_eq!(
        resolved.into_iter().map(|s| s.id).collect::<Vec<_>>(),
        ["all", "lab", "manual", "two"]
    );
    app.quit();
}

#[::core::prelude::v1::test]
fn host_script_queue_follows_unsaved_telnet_group_and_is_hidden_for_desktop() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1320.), px(975.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.custom_groups = vec!["Lab/Sub".into(), "Office".into()];
            payload.snippets = vec![
                script("lab", json!({"targetGroups":["Lab"]})),
                script("office", json!({"targetGroups":["Office"]})),
            ];
            v.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_new_host_aside(HostProtocol::Telnet, w, cx);
            s.handle_vault_action(VaultAction::SelectAsideGroup("Lab/Sub".into()), w, cx);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-script-group-lab").is_some());
    assert!(ui.debug_bounds("host-script-group-office").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectAsideGroup("Office".into()), w, cx)
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-script-group-office").is_some());
    assert!(ui.debug_bounds("host-script-group-lab").is_none());
    assert!(draft(&mut ui).is_empty());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Rdp, w, cx));
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-script-picker-trigger").is_none());
    assert!(ui.debug_bounds("host-script-group-office").is_none());
    assert!(ui.debug_bounds("host-script-queue").is_none());

    // Ordinary snippets alone must not leave an empty Automation section.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.snippets = vec![script("command", json!({"kind":"snippet"}))];
            v.replace_payload(payload).unwrap();
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-script-queue").is_none());
    app.quit();
}

#[cfg(target_os = "macos")]
#[path = "script_queue_capture.rs"]
mod capture;
