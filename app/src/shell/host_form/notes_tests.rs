use super::*;
use crate::shell::ui_test_support::{click, offline_window, scroll_click};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn host_notes_toggle_preview_and_save_preserve_draft() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1320.), px(975.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let host = Host {
                id: "notes".into(),
                label: "Lab".into(),
                hostname: "lab.invalid".into(),
                username: "tester".into(),
                notes: Some(" \u{feff}  ".into()),
                ..Default::default()
            };
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.hosts = vec![host];
            v.replace_payload(payload).unwrap();
            s.open_edit_host_aside("notes", w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-notes-editor").is_none());
    scroll_click(&mut ui, "host-notes-toggle");
    let editor = ui.debug_bounds("host-notes-editor").unwrap();
    assert_eq!(editor.size.height, px(120.));
    let edit = ui.debug_bounds("host-notes-tabs-edit").unwrap();
    let preview = ui.debug_bounds("host-notes-tabs-preview").unwrap();
    assert_eq!(edit.size.height, px(24.));
    assert_eq!(edit.size.width, preview.size.width);
    scroll_click(&mut ui, "host-notes-tabs-preview");
    assert_eq!(
        ui.debug_bounds("host-notes-preview").unwrap().size.height,
        px(120.)
    );
    assert!(ui.debug_bounds("host-notes-preview-empty").is_some());
    for (stroke, target) in [
        ("pageup", "host-notes-editor"),
        ("left", "host-notes-preview"),
        ("right", "host-notes-editor"),
        ("shift-right", "host-notes-editor"),
        ("pagedown", "host-notes-preview"),
    ] {
        ui.update(|w, cx| {
            w.press(stroke, cx);
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds(target).is_some(), "{stroke}");
    }
    scroll_click(&mut ui, "host-notes-tabs-edit");
    let notes = "\u{85}# Lab\n**Service** details\u{85}";
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_HOST_NOTES, &format!("\u{feff}{notes}\u{feff}"), w, cx)
    });
    scroll_click(&mut ui, "host-notes-tabs-preview");
    assert!(ui.debug_bounds("host-notes-preview").is_some());
    scroll_click(&mut ui, "host-notes-toggle");
    assert!(ui.debug_bounds("host-notes-preview").is_none());
    assert!(ui.debug_bounds("host-notes-tabs-edit").is_none());
    scroll_click(&mut ui, "host-notes-toggle");
    assert!(ui.debug_bounds("host-notes-editor").is_some());
    ui.update(|w, cx| {
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), KEY_HOST_NOTES, cx),
            format!("\u{feff}{notes}\u{feff}")
        )
    });
    scroll_click(&mut ui, "host-notes-toggle");
    click(&mut ui, "host-aside-save-footer");
    let after = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    assert_eq!(after.payload().hosts[0].notes.as_deref(), Some(notes));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_edit_host_aside("notes", w, cx));
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-notes-editor").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn host_notes_serial_and_group_start_in_preview_and_roundtrip_edits() {
    use netcatty_domain::models::{BuiltInHostProtocol, GroupConfig, HostProtocol as Protocol};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1320.), px(975.)));
    let host = Host {
        id: "serial".into(),
        hostname: "/dev/ttySynthetic0".into(),
        label: "Demo".into(),
        notes: Some("# Serial".into()),
        protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Serial)),
        ..Default::default()
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.custom_groups = vec!["Lab".into()];
            payload.group_configs = vec![GroupConfig {
                path: "Lab".into(),
                notes: Some("# Group".into()),
                ..Default::default()
            }];
            payload.hosts = vec![host.clone()];
            v.replace_payload(payload).unwrap();
            s.groups = v.to_ui_host_groups();
            s.open_device_form(&host, w, cx);
        });
        w.render_frame(cx);
    });
    for (key, save, before, after) in [
        (
            KEY_SERIAL_NOTES,
            "serial-aside-save-btn",
            "# Serial",
            "Serial\n**Update**",
        ),
        (
            KEY_GROUP_NOTES,
            "group-details-save-btn",
            "# Group",
            "Group\n**Update**",
        ),
    ] {
        assert!(ui.debug_bounds("host-notes-toggle").is_none());
        assert!(ui.debug_bounds("host-notes-preview").is_some(), "{key}");
        scroll_click(&mut ui, "host-notes-tabs-edit");
        ui.update(|w, cx| {
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), key, cx),
                before
            );
            UiInputRegistry::set_value(key, &format!(" \u{feff} {after}  \u{feff}"), w, cx);
        });
        scroll_click(&mut ui, "host-notes-tabs-preview");
        click(&mut ui, save);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                if key == KEY_SERIAL_NOTES {
                    assert_eq!(
                        reopened
                            .find_domain_host(&host.id)
                            .unwrap()
                            .notes
                            .as_deref(),
                        Some(after)
                    );
                    s.open_group_form("Lab", w, cx);
                } else {
                    assert_eq!(
                        reopened.payload().group_configs[0].notes.as_deref(),
                        Some(after)
                    );
                    s.open_new_serial_form(w, cx);
                }
            });
            w.render_frame(cx);
        });
    }
    assert!(ui.debug_bounds("host-notes-tabs-edit").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn host_form_theme_follows_configured_default_before_group_and_explicit_override() {
    use netcatty_domain::models::GroupConfig;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let v = s.vault_runtime.as_mut().unwrap();
            let mut p = v.payload().clone();
            p.custom_groups = vec!["Lab/Child".into()];
            p.group_configs = vec![GroupConfig {
                path: "Lab".into(),
                theme: Some("netcatty-light".into()),
                ..Default::default()
            }];
            v.replace_payload(p).unwrap();
            s.groups = v.to_ui_host_groups();
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
        });
        let mut appearance = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
        appearance.terminal_theme_id = "netcatty-dark".into();
        appearance.global.theme.id = "ui-snow".into();
        cx.set_global(appearance);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-theme-netcatty-dark").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectAsideGroup("Lab/Child".into()), w, cx)
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-theme-netcatty-light").is_some());
    ui.update(|w, cx| {
        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
            s.terminal_theme = Some("ui-ivory".into())
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-theme-ui-ivory").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn host_notes_long_preview_scrolls_inside_the_card_and_resets_for_another_host() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    // Keep the wheel position clear of the fixed Save/Cancel footer.
    ui.simulate_resize(size(px(1320.), px(1400.)));
    let long = (0..32)
        .map(|n| format!("## Heading {n}\n\nParagraph **{n}**\n\n"))
        .collect::<String>();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let mut payload = s.vault_runtime.as_ref().unwrap().payload().clone();
            payload.hosts.clear();
            for (id, notes) in [("long", long.as_str()), ("short", "**Other**")] {
                let host = Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: format!("{id}.invalid"),
                    username: "tester".into(),
                    notes: Some(notes.into()),
                    ..Default::default()
                };
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                payload.hosts.push(host);
            }
            s.vault_runtime
                .as_mut()
                .unwrap()
                .replace_payload(payload)
                .unwrap();
            s.open_edit_host_aside("long", w, cx);
        });
        w.render_frame(cx);
    });
    // HostDetailsPanel passes defaultTab="edit", including for existing notes.
    assert!(ui.debug_bounds("host-notes-editor").is_some());
    scroll_click(&mut ui, "host-notes-tabs-preview");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let area = ui.debug_bounds("host-notes-preview").unwrap();
    let content = ui.debug_bounds("host-notes-preview-content").unwrap();
    assert!(
        content.size.height > area.size.height,
        "{content:?}, {area:?}"
    );
    let footer = ui.debug_bounds("host-aside-save-footer").unwrap();
    assert!(area.bottom() < footer.top(), "{area:?} vs {footer:?}");
    ui.simulate_event(MouseMoveEvent {
        position: area.center(),
        ..Default::default()
    });
    ui.simulate_event(ScrollEvent {
        position: area.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-54.))),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let after = ui.debug_bounds("host-notes-preview").unwrap();
    let moved = ui.debug_bounds("host-notes-preview-content").unwrap();
    assert!(
        moved.top() - after.top() < content.top() - area.top(),
        "{moved:?}, {after:?}"
    );
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_edit_host_aside("short", w, cx));
        w.render_frame(cx);
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), KEY_HOST_NOTES, cx),
            "**Other**"
        );
    });
    assert!(ui.debug_bounds("host-notes-editor").is_some());
    assert!(ui.debug_bounds("host-notes-preview").is_none());
    app.quit();
}
