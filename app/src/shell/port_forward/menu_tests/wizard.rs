use super::*;

#[::core::prelude::v1::test]
fn wizard_steps_ports_and_saves_optional_host_step_labels() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    for (menu, label) in [("pf-menu-Local", "Tunnel"), ("pf-menu-Dynamic", "Proxy")] {
        click(&mut ui, "pf-new-rule");
        click(&mut ui, menu);
        let key = |name: &str, cx: &App| {
            format!(
                "vault.pf.form.{}.{name}",
                shell.read(cx).vault_subpages.port_forwarding.form_rev
            )
        };
        click(&mut ui, "pf-wizard-next");
        ui.update(|w, cx| {
            UiInputRegistry::focus(&key("local_port", cx), w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("up up down");
        ui.update(|w, cx| {
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), &key("local_port", cx), cx),
                "1"
            );
            UiInputRegistry::set_value(&key("local_port", cx), "8080", w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "pf-wizard-next");
        if label == "Tunnel" {
            ui.update(|w, cx| {
                UiInputRegistry::set_value(&key("remote_host", cx), "localhost", w, cx);
                UiInputRegistry::set_value(&key("remote_port", cx), "3305", w, cx);
                UiInputRegistry::focus(&key("remote_port", cx), w, cx);
                w.render_frame(cx);
            });
            ui.simulate_keystrokes("up");
            click(&mut ui, "pf-wizard-next");
        }
        ui.update(|w, cx| {
            UiInputRegistry::set_value(&key("label", cx), &format!("  {label} "), w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "pf-select-host");
        click(&mut ui, "vault-choose-host-a");
        click(&mut ui, "pf-wizard-next");
        ui.update(|_, cx| {
            let reopened = shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap();
            let rule = reopened.payload().port_forwarding_rules.last().unwrap();
            assert_eq!(rule.label, label);
            assert_eq!(rule.local_port, 8080);
            if label == "Tunnel" {
                assert_eq!(rule.remote_port, Some(3306));
            }
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn wizard_type_buttons_support_focus_traversal_space_and_enter() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-new-rule");
    click(&mut ui, "pf-menu-Local");
    click(&mut ui, "pf-wizard-type-Local");
    for (key, kind) in [("space", "Remote"), ("enter", "Local")] {
        ui.update(|w, cx| {
            if key == "space" {
                w.focus_next(cx);
            } else {
                w.focus_prev(cx);
            }
            w.render_frame(cx);
        });
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        ui.update(|_, cx| {
            assert_eq!(
                shell
                    .read(cx)
                    .vault_subpages
                    .port_forwarding
                    .draft_type
                    .short_label(),
                kind
            );
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn port_forward_form_steps_both_ports_and_persists_numeric_label() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-new-rule");
    click(&mut ui, "pf-menu-Local");
    click(&mut ui, "pf-wizard-skip");
    let rev = ui.update(|_, cx| shell.read(cx).vault_subpages.port_forwarding.form_rev);
    let key = |name: &str| format!("vault.pf.form.{rev}.{name}");
    for (name, initial, stroke, expected) in [
        ("local_port", "8079", "up", "8080"),
        ("remote_port", "3307", "down", "3306"),
    ] {
        ui.update(|w, cx| {
            UiInputRegistry::set_value(&key(name), initial, w, cx);
            UiInputRegistry::focus(&key(name), w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(stroke);
        ui.update(|w, cx| {
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), &key(name), cx),
                expected
            );
        });
    }
    ui.update(|w, cx| {
        UiInputRegistry::set_value(&key("remote_host"), "localhost", w, cx);
        UiInputRegistry::set_value(&key("remote_port"), "03306", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-select-host");
    click(&mut ui, "vault-choose-host-a");
    click(&mut ui, "pf-aside-save");
    ui.update(|_, cx| {
        let reopened = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let rule = reopened.payload().port_forwarding_rules.last().unwrap();
        assert_eq!(rule.label, "Local:8080 → localhost:3306");
        assert_eq!(rule.remote_port, Some(3306));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn port_forward_form_keeps_destination_after_switching_to_socks() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-new-rule");
    click(&mut ui, "pf-menu-Local");
    click(&mut ui, "pf-wizard-skip");
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.port_forwarding.form_rev;
        for (field, value) in [
            ("local_port", "1081"),
            ("remote_host", "2001:db8::42"),
            ("remote_port", "05432"),
            ("label", "\u{feff} "),
        ] {
            UiInputRegistry::set_value(&format!("vault.pf.form.{rev}.{field}"), value, w, cx);
        }
        w.render_frame(cx);
    });
    click(&mut ui, "pf-form-type-Dynamic");
    click(&mut ui, "pf-select-host");
    click(&mut ui, "vault-choose-host-a");
    click(&mut ui, "pf-aside-save");
    ui.update(|_, cx| {
        let reopened = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let rule = reopened.payload().port_forwarding_rules.last().unwrap();
        assert_eq!(rule.label, "SOCKS:1081");
        assert_eq!(rule.remote_host.as_deref(), Some("2001:db8::42"));
        assert_eq!(rule.remote_port, Some(5432));
    });
    app.quit();
}
