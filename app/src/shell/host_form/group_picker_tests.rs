use super::*;
use crate::shell::ui_test_support::{click, scroll_click, window};
use gpui_kit::test::TestWindowExt;

const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn group_picker_matches_trigger_selects_creates_and_dismisses() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.create_group("Lab/Physical").unwrap();
            s.refresh_named_rows();
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
        });
    });
    frame(&mut ui);
    click(&mut ui, "host-aside-group-trigger");
    let trigger = ui.debug_bounds("host-aside-group-trigger").unwrap();
    let list = ui
        .debug_bounds("host-aside-group-list")
        .expect("opens on field click");
    assert_eq!(trigger.left(), list.left());
    assert_eq!(trigger.size.width, list.size.width);
    assert_eq!(trigger.bottom() + px(4.), list.top());
    assert!(ui.debug_bounds("host-aside-group-create").is_none());
    click(&mut ui, "host-aside-group-trigger");
    assert!(ui.debug_bounds("host-aside-group-list").is_none());
    click(&mut ui, "host-aside-group-chevron");
    click(&mut ui, "host-aside-group-chevron");
    assert!(ui.debug_bounds("host-aside-group-list").is_none());

    click(&mut ui, "host-aside-group-trigger");
    ui.simulate_input("Physical");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-group-create").is_none());
    ui.simulate_keystrokes("down enter");
    frame(&mut ui);
    ui.update(|_, cx| assert_eq!(shell.read(cx).aside_group, "Lab/Physical"));
    assert!(ui.debug_bounds("host-aside-group-list").is_none());
    click(&mut ui, "host-aside-group-clear");
    ui.update(|_, cx| assert!(shell.read(cx).aside_group.is_empty()));

    click(&mut ui, "host-aside-group-trigger");
    ui.simulate_input("Lab");
    frame(&mut ui);
    ui.simulate_keystrokes(SELECT_ALL);
    ui.simulate_input("Lab // New");
    frame(&mut ui);
    let row = ui
        .debug_bounds("host-aside-group-create")
        .expect("inline create row");
    assert!(ui
        .debug_bounds("host-aside-group-list")
        .unwrap()
        .contains(&row.center()));
    click(&mut ui, "host-aside-group-create");
    ui.update(|_, cx| {
        assert_eq!(shell.read(cx).aside_group, "Lab/New");
        assert!(shell.read(cx).aside_sub_panel.is_none());
        assert!(shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .payload()
            .custom_groups
            .iter()
            .any(|g| g == "Lab/New"));
    });
    click(&mut ui, "host-aside-group-trigger");
    ui.simulate_keystrokes(SELECT_ALL);
    ui.simulate_input("Discard");
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-group-list").is_none());
    ui.update(|_, cx| assert_eq!(shell.read(cx).aside_group, "Lab/New"));
    click(&mut ui, "host-aside-group-trigger");
    click(&mut ui, "host-group-icon");
    assert!(ui.debug_bounds("host-aside-group-list").is_none());

    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_new_local_shell_aside(w, cx)));
    frame(&mut ui);
    click(&mut ui, "local-shell-group-trigger");
    let trigger = ui.debug_bounds("local-shell-group-trigger").unwrap();
    let list = ui.debug_bounds("local-shell-group-list").unwrap();
    assert_eq!(list.left(), trigger.left());
    assert_eq!(list.size.width, trigger.size.width);
    ui.simulate_input("Local fixture");
    frame(&mut ui);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.update(|_, cx| {
        assert_eq!(shell.read(cx).aside_group, "Local fixture");
        assert!(!shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .payload()
            .custom_groups
            .iter()
            .any(|s| s == "Local fixture"));
    });
}

#[::core::prelude::v1::test]
fn tag_picker_anchors_to_wrapped_field_and_keeps_multi_selection_open() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |form| {
                form.tags = (1..8).map(|i| format!("LongFixtureTag{i}")).collect();
            });
        })
    });
    frame(&mut ui);
    let field = ui.debug_bounds("host-aside-tags-combo").unwrap();
    assert!(field.size.height > px(40.));
    click(&mut ui, "host-aside-tags-combo");
    let list = ui.debug_bounds("host-aside-tags-combo-list").unwrap();
    assert_eq!(list.left(), field.left());
    assert_eq!(list.size.width, field.size.width);
    assert_eq!(list.top(), field.bottom() + px(4.));
    click(&mut ui, "host-aside-tags-combo");
    assert!(ui.debug_bounds("host-aside-tags-combo-list").is_none());
    click(&mut ui, "host-aside-tags-combo");
    ui.simulate_input("NewFixture");
    frame(&mut ui);
    click(&mut ui, "host-aside-tags-combo-create");
    assert!(ui.debug_bounds("host-aside-tags-combo-list").is_some());
    ui.update(|window, cx| {
        assert!(HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
            .tags
            .contains(&"NewFixture".into()))
    });
    ui.simulate_keystrokes("backspace");
    frame(&mut ui);
    ui.update(|window, cx| {
        assert!(!HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
            .tags
            .contains(&"NewFixture".into()))
    });
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-tags-combo-list").is_none());
}

#[::core::prelude::v1::test]
fn long_host_values_wrap_and_keep_the_tag_removable() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_new_host_aside(HostProtocol::Ssh, w, cx);
        s.host_editor_width = 320.;
    }));
    frame(&mut ui);
    let long = "NoSpace0123456789".repeat(5);
    for (field, create) in [
        ("host-aside-group-trigger", "host-aside-group-create"),
        ("host-aside-tags-combo", "host-aside-tags-combo-create"),
    ] {
        click(&mut ui, field);
        ui.simulate_input("QA");
        frame(&mut ui);
        let short = ui.debug_bounds(create).unwrap();
        ui.simulate_input(&long);
        frame(&mut ui);
        let wrapped = ui.debug_bounds(create).unwrap();
        assert_eq!(wrapped.size.width, short.size.width);
        assert!(wrapped.size.height > short.size.height, "{create}");
        ui.simulate_keystrokes("enter");
        frame(&mut ui);
    }
    let field = ui.debug_bounds("host-aside-tags-combo").unwrap();
    let remove = ui.debug_bounds("host-aside-tags-combo-remove-0").unwrap();
    assert!(remove.left() >= field.left() && remove.right() <= field.right());
    ui.update(|w, cx| {
        let value = format!("QA{long}");
        assert_eq!(shell.read(cx).aside_group, value);
        assert_eq!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).tags, [value]);
    });
    click(&mut ui, "host-aside-tags-combo-remove-0");
    ui.update(|w, cx| {
        assert!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).tags.is_empty());
    });
}

#[::core::prelude::v1::test]
fn serial_editor_group_and_tags_stay_in_the_draft_until_save() {
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Protocol};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let host = Host {
        id: "serial-options".into(),
        label: "Device".into(),
        hostname: "/dev/ttyUSB0".into(),
        tags: vec!["existing".into()],
        group: Some("Lab/Serial".into()),
        protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Serial)),
        ..Default::default()
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
            s.refresh_named_rows();
            s.open_device_form(&host, w, cx);
        });
    });
    frame(&mut ui);
    for save in [false, true] {
        scroll_click(&mut ui, "serial-aside-tags");
        assert!(ui.debug_bounds("serial-aside-tags-list").is_some(), "serial tag selector did not open");
        ui.simulate_input("mobile");
        frame(&mut ui);
        click(&mut ui, "serial-aside-tags-create");
        ui.simulate_keystrokes("escape");
        frame(&mut ui);
        scroll_click(&mut ui, "serial-aside-group-trigger");
        ui.simulate_keystrokes(SELECT_ALL);
        ui.simulate_input("New/Group");
        frame(&mut ui);
        click(&mut ui, "serial-aside-group-create");
        assert_eq!(ui.read(|cx| shell.read(cx).aside_group.clone()), "New/Group");
        click(&mut ui, if save { "serial-aside-save-btn" } else { "serial-aside-cancel-btn" });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let saved = reopened.find_domain_host(&host.id).unwrap();
                let expected_tags: &[&str] = if save { &["existing", "mobile"] } else { &["existing"] };
                assert_eq!(saved.tags, expected_tags);
                assert_eq!(saved.group.as_deref(), Some(if save { "New/Group" } else { "Lab/Serial" }));
                s.open_device_form(saved, w, cx);
                assert_eq!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).tags, expected_tags);
            });
        });
        frame(&mut ui);
    }
}

#[::core::prelude::v1::test]
fn serial_duplicate_edits_metadata_without_touching_original() {
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Protocol};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let original = Host {
        id: "serial-source".into(),
        label: "Device".into(),
        hostname: "/dev/ttyUSB0".into(),
        tags: vec!["existing".into()],
        group: Some("Lab/Serial".into()),
        notes: Some("# Source".into()),
        charset: Some(String::new()),
        protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Serial)),
        ..Default::default()
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, _cx| {
            s.vault_runtime.as_mut().unwrap().upsert_host(original.clone()).unwrap();
            s.refresh_named_rows();
        });
        w.render_frame(cx);
    });
    for save in [false, true] {
        let copy_id = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.duplicate_host_by_id(&original.id, w, cx);
            s.host_copy_draft.as_ref().unwrap().id.clone()
        }));
        frame(&mut ui);
        assert_ne!(copy_id, original.id);
        assert!(ui.debug_bounds("host-notes-preview").is_some());
        scroll_click(&mut ui, "serial-aside-tags");
        ui.simulate_input("duplicate");
        frame(&mut ui);
        click(&mut ui, "serial-aside-tags-create");
        ui.simulate_keystrokes("escape");
        frame(&mut ui);
        scroll_click(&mut ui, "host-notes-tabs-edit");
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_NOTES, cx), "# Source");
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_CHARSET, cx), "UTF-8");
            UiInputRegistry::set_value(KEY_SERIAL_NOTES, "  # Copy  ", w, cx);
            UiInputRegistry::set_value(KEY_SERIAL_CHARSET, "GB18030", w, cx);
        });
        frame(&mut ui);
        scroll_click(&mut ui, "serial-aside-group-trigger");
        ui.simulate_keystrokes(SELECT_ALL);
        ui.simulate_input("Lab/Copy");
        frame(&mut ui);
        click(&mut ui, "serial-aside-group-create");
        click(&mut ui, if save { "serial-aside-save-btn" } else { "serial-aside-cancel-btn" });
        ui.read(|cx| {
            let vault = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
            let source = vault.find_domain_host(&original.id).unwrap();
            assert_eq!(source.tags, original.tags);
            assert_eq!(source.group, original.group);
            assert_eq!(source.notes, original.notes);
            let copy = vault.find_domain_host(&copy_id);
            assert_eq!(copy.is_some(), save);
            if let Some(copy) = copy {
                assert_eq!(copy.tags, ["existing", "duplicate"]);
                assert_eq!(copy.group.as_deref(), Some("Lab/Copy"));
                assert_eq!(copy.notes.as_deref(), Some("# Copy"));
                assert_eq!(copy.charset.as_deref(), Some("GB18030"));
            }
        });
    }
}

#[::core::prelude::v1::test]
fn group_parent_picker_filters_descendants_refreshes_inheritance_and_moves_children() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w,cx| shell.update(cx,|s,cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut payload = vault.payload().clone();
        payload.custom_groups = vec!["Ops".into(), "Ops/API".into(), "Ops/API/Child".into(), "Lab".into(), "Lab/QA".into()];
        payload.group_configs.push(serde_json::from_value(serde_json::json!({
            "path":"Lab/QA","port":9999,"vncConfig":{"port":5903}
        })).unwrap());
        vault.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        s.open_group_form("Ops/API",w,cx);
    }));
    frame(&mut ui);
    let parent = |ui: &mut VisualTestContext| ui.update(|w,cx|UiInputRegistry::value(w.window_handle().window_id(), KEY_GROUP_PARENT,cx));
    for invalid in ["Ops/API/Child","Custom folder"] {
        click(&mut ui, "group-aside.parent-trigger");
        ui.simulate_keystrokes(SELECT_ALL);
        ui.simulate_input(invalid);
        frame(&mut ui);
        assert!(ui.debug_bounds("group-aside.parent-create").is_none());
        ui.simulate_keystrokes("down enter escape");
        frame(&mut ui);
        assert_eq!(parent(&mut ui), "Ops");
    }
    click(&mut ui, "group-aside.parent-trigger");
    ui.simulate_keystrokes(SELECT_ALL);
    ui.simulate_input("qa");
    frame(&mut ui);
    ui.simulate_keystrokes("down enter");
    frame(&mut ui);
    assert_eq!(parent(&mut ui), "Lab/QA");
    ui.update(|w,cx| {
        let inherited=HostAsideInteractiveState::snapshot(w.window_handle().window_id(),cx).group_protocols.inherited;
        assert_eq!(inherited.port,Some(9999));
        assert_eq!(inherited.vnc_config.unwrap().port,Some(5903));
    });
    click(&mut ui,"group-aside-save-check");
    ui.update(|_,cx|{
        let vault=shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let groups=&vault.payload().custom_groups;
        assert!(groups.iter().any(|g|g=="Lab/QA/API/Child"));
        assert!(!groups.iter().any(|g|g.starts_with("Ops/API")));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn managed_group_host_save_immediately_shows_the_committed_ssh_alias() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("config");
    let original = "Host legacy\n  HostName previous.invalid\n";
    std::fs::write(&file, original).unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.import_managed_ssh(&file, original, Some("Team/Ops")).unwrap();
            let id = vault.payload().hosts[0].id.clone();
            s.refresh_named_rows();
            s.open_edit_host_aside(&id, w, cx);
            s.aside_label_input.update(cx, |field, cx| field.set_value("Test server", w, cx));
            s.save_host_form(cx).unwrap();
            let saved = s.vault_runtime.as_ref().unwrap().find_domain_host(&id).unwrap();
            assert_eq!(saved.label, "Testserver");
            assert!(saved.managed_source_id.is_some());
            let row = s.groups.iter().flat_map(|group| &group.hosts)
                .find(|host| host.id == id).unwrap();
            assert_eq!(row.label, saved.label);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn group_picker_trims_pasted_bom_and_keeps_typing_after_clear() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_runtime.as_mut().unwrap().create_group("Lab").unwrap();
            s.refresh_named_rows();
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
        });
    });
    frame(&mut ui);
    click(&mut ui, "host-aside-group-trigger");
    ui.simulate_input("\u{feff}Lab\u{feff}");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-group-create").is_none());
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.update(|_, cx| assert_eq!(shell.read(cx).aside_group, "Lab"));
    click(&mut ui, "host-aside-group-clear");
    assert!(ui.debug_bounds("host-aside-group-list").is_none());
    ui.simulate_input("\u{feff}Ops\u{feff}");
    frame(&mut ui);
    click(&mut ui, "host-aside-group-create");
    ui.update(|_, cx| assert_eq!(shell.read(cx).aside_group, "Ops"));
}
