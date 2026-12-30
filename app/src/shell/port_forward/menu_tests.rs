use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::{test::TestWindowExt, HeadlessAppContext};
use netcatty_domain::models::Host;

fn seed(s: &mut NetcattyShell, cx: &mut Context<NetcattyShell>) {
    let vault = s.vault_runtime.as_mut().unwrap();
    let mut data = vault.payload().clone();
    data.hosts = [("a", "Atlas"), ("b", "Boreal"), ("c", "Canary")]
        .into_iter()
        .map(|(id, label)| Host {
            id: id.into(),
            label: label.into(),
            hostname: format!("{}.invalid", label.to_lowercase()),
            username: "root".into(),
            port: Some(22),
            ..Default::default()
        })
        .collect();
    data.port_forwarding_rules=serde_json::from_value(serde_json::json!([
        {"id":"pf0","type":"local","label":"Analytics","bindAddress":"127.0.0.1","hostId":"a","localPort":5432,"remoteHost":"db.invalid","remotePort":5432,"createdAt":1700000000000i64,"lastUsedAt":1700000000001i64},
        {"id":"pf1","type":"remote","label":"Web Preview","bindAddress":"127.0.0.1","hostId":"b","localPort":8080,"remoteHost":"localhost","remotePort":3000,"createdAt":1700000000001i64},
        {"id":"pf2","type":"dynamic","label":"Lab SOCKS","bindAddress":"127.0.0.1","hostId":"c","localPort":1080,"createdAt":1700000000002i64,"autoReconnect":true}
    ])).unwrap();
    vault.replace_payload(data).unwrap();
    s.vault_subpages.port_forwarding = vault.to_ui_subpages().port_forwarding;
    s.refresh_named_rows();
    s.refresh_forward_hosts();
    s.set_active_tab_id(VAULT_TAB_ID.into());
    s.vault_nav_section = VaultNavSection::PortForwarding;
    cx.notify();
}

#[::core::prelude::v1::test]
fn port_forward_menu_duplicate_and_cancel_delete_persist_only_saved_fields() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    let position = ui.debug_bounds("pf-row-pf0").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("pf-ctx-toggle").is_some());
    click(&mut ui, "pf-ctx-duplicate");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let state = &s.vault_subpages.port_forwarding;
        let copy = state.rules.last().unwrap();
        assert_eq!(copy.label, "Analytics (Copy)");
        assert_eq!(state.selected_id.as_ref(), Some(&copy.id));
        assert_ne!(copy.id, "pf0");
        assert!(copy.created_at > state.rules[0].created_at);
        assert!(!copy.active && !state.live.contains_key(&copy.id));
        assert!(state.rule_menu.is_none());
    });
    click(&mut ui, "pf-row-pf2");
    click(&mut ui, "pf-aside-menu-trigger");
    let trigger = ui.debug_bounds("pf-aside-menu-trigger").unwrap();
    let duplicate = ui.debug_bounds("pf-aside-duplicate").unwrap();
    let delete = ui.debug_bounds("pf-aside-delete").unwrap();
    assert_eq!(trigger.size, gpui_kit::size(px(30.), px(30.)));
    assert_eq!(duplicate.size, gpui_kit::size(px(150.), px(32.)));
    assert_eq!(duplicate.right(), trigger.right() - px(5.));
    assert_eq!(duplicate.top(), trigger.bottom() + px(9.));
    assert_eq!(delete.top(), duplicate.bottom());
    assert!(ui.debug_bounds("pf-ctx-edit").is_none());
    assert!(ui.debug_bounds("pf-ctx-toggle").is_none());
    ui.update(|_, cx| {
        let state = &shell.read(cx).vault_subpages.port_forwarding;
        assert_eq!(state.selected_id.as_deref(), Some("pf2"));
    });
    click(&mut ui, "pf-aside-menu-trigger");
    assert!(ui.debug_bounds("pf-aside-delete").is_none());
    click(&mut ui, "pf-aside-menu-trigger");
    click(&mut ui, "pf-aside-delete");
    click(&mut ui, "vault-delete-confirm-cancel");
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.port_forwarding.form_rev;
        UiInputRegistry::set_value(&format!("vault.pf.form.{rev}.label"), "unsaved", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-aside-menu-trigger");
    click(&mut ui, "pf-aside-duplicate");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(!s.vault_subpages.port_forwarding.aside_open);
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let saved = &reopened.payload().port_forwarding_rules;
        assert_eq!(saved.len(), 5);
        assert_eq!(saved[3].label, "Analytics (Copy)");
        assert_eq!(saved[3].last_used_at, None);
        assert_eq!(saved[3].auto_reconnect, None);
        assert_eq!(saved[3].remote_host.as_deref(), Some("db.invalid"));
        assert_eq!(saved[4].label, "Lab SOCKS (Copy)");
        assert_eq!(saved[4].auto_reconnect, Some(true));
        assert_eq!(saved[4].host_id.as_deref(), Some("c"));
        assert_eq!(saved[4].order, Some(5000));
        assert_eq!(saved[4].remote_port, None);
    });
    app.quit();
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_FORWARD_CAPTURE and Metal"]
fn forward_parity_capture() {
    let output = "NETCATTY_FORWARD_CAPTURE";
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
        let vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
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
            seed(s, cx);
        });
        (main.into(), shell)
    });
    for name in [
        "grid", "context", "edit", "actions", "list", "new", "zh-CN", "zh-TW", "ru", "ar", "es", "wizard", "form",
    ] {
        app.update(|cx| {
            shell.update(cx, |s, cx| {
                use PortForwardAction::*;
                if matches!(name, "zh-CN" | "zh-TW" | "ru" | "ar" | "es" | "wizard") {
                    let locale = if name == "wizard" { "en" } else { name };
                    s.appearance.update(cx, |store, cx| store.set_ui_language(locale, cx));
                }
                let state = &mut s.vault_subpages.port_forwarding;
                match name {
                    "context" => {
                        state.apply(OpenRuleMenu("pf0".into(), point(px(322.), px(167.))))
                    }
                    "edit" => state.apply(OpenEdit("pf0".into())),
                    "actions" => {
                        state.apply(OpenAsideMenu)
                    }
                    "list" => {
                        state.apply(CloseAside);
                        state.apply(SelectView(true));
                    }
                    "new" => {
                        state.apply(SelectView(false));
                        state.apply(ToggleNewMenu);
                    }
                    "form" => state.apply(PreferForm(true)),
                    "wizard" => {
                        state.apply(SelectView(false));
                        state.apply(OpenCreate);
                    }
                    _ => {}
                }
                cx.notify();
            })
        });
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        app.capture_screenshot(handle)
            .unwrap()
            .save(out.join(format!("g-{name}.png")))
            .unwrap();
    }
}

#[::core::prelude::v1::test]
fn port_forward_menu_dynamic_filter_and_fixed_edit_type_in_list() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            let state = &mut s.vault_subpages.port_forwarding;
            state.apply(PortForwardAction::SelectView(true));
            state.apply(PortForwardAction::SetSearchQuery("DYNAMIC".into()));
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("pf-row-pf0").is_none());
    click(&mut ui, "pf-row-pf2");
    click(&mut ui, "pf-aside-cancel");
    ui.update(|_, cx| {
        let reopened = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let rules = &reopened.payload().port_forwarding_rules;
        assert_eq!(rules.len(), 3);
        assert!(rules.iter().all(|rule| rule.order.is_none()));
    });
    let position = ui.debug_bounds("pf-row-pf2").unwrap().center();
    ui.simulate_mouse_down(position, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(position, MouseButton::Right, Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "pf-ctx-edit");
    assert!(ui.debug_bounds("pf-form-type-Local").is_none());
    ui.update(|w, cx| {
        let s = shell.read(cx);
        let state = &s.vault_subpages.port_forwarding;
        assert_eq!(state.editing_id.as_deref(), Some("pf2"));
        assert_eq!(state.selected_id, None, "context Edit must not select a row");
        assert!(state.rule_menu.is_none());
        UiInputRegistry::set_value(
            &format!("vault.pf.form.{}.label", state.form_rev),
            "Changed",
            w,
            cx,
        );
        w.render_frame(cx);
    });
    click(&mut ui, "pf-aside-save");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let label = format!("vault.pf.form.{}.label", s.vault_subpages.port_forwarding.form_rev);
        assert!(!UiInputRegistry::contains(s.input_owner, &label, cx));
        let reopened = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let rule = &reopened.payload().port_forwarding_rules[2];
        assert_eq!(rule.label, "Changed");
        assert_eq!(rule.local_port, 1080);
        assert_eq!(rule.remote_host, None);
        assert_eq!(rule.auto_reconnect, Some(true));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn port_forward_menu_delete_context_edit_clears_previous_selection_and_draft() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            s.vault_subpages.port_forwarding.apply(PortForwardAction::SelectView(true));
        });
        w.render_frame(cx);
    });
    click(&mut ui, "pf-row-pf0");
    let position = ui.debug_bounds("pf-row-pf1").unwrap().center();
    ui.simulate_mouse_down(position, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(position, MouseButton::Right, Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "pf-ctx-edit");
    let label = ui.update(|_, cx| {
        let s = shell.read(cx);
        let state = &s.vault_subpages.port_forwarding;
        assert_eq!(state.selected_id.as_deref(), Some("pf0"));
        assert_eq!(state.editing_id.as_deref(), Some("pf1"));
        let label = format!("vault.pf.form.{}.label", state.form_rev);
        assert_eq!(UiInputRegistry::value(s.input_owner, &label, cx), "Web Preview");
        label
    });
    click(&mut ui, "pf-aside-menu-trigger");
    click(&mut ui, "pf-aside-delete");
    click(&mut ui, "vault-delete-confirm-submit");
    crate::shell::ui_test_support::wait(&mut ui, "delete context-edited rule", |ui| {
        ui.update(|_, cx| shell.read(cx).vault_subpages.port_forwarding.rules.len() == 2)
    });
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let state = &s.vault_subpages.port_forwarding;
        assert!(!state.aside_open && state.editing_id.is_none());
        assert!(state.selected_id.is_none());
        assert!(!UiInputRegistry::contains(s.input_owner, &label, cx));
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let rules = &reopened.payload().port_forwarding_rules;
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].id, "pf0");
        assert_eq!(rules[1].id, "pf2");
    });
    app.quit();
}

mod reorder_bulk;

mod wizard;

#[::core::prelude::v1::test]
fn port_forward_legacy_reconnect_tracks_start_until_an_explicit_choice() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });

    for (start, override_choice, expected) in [
        (true, None, None),
        (true, Some(false), Some(false)),
        (false, None, Some(false)),
        (true, None, Some(false)),
    ] {
        click(&mut ui, "pf-row-pf0");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let state = &mut s.vault_subpages.port_forwarding;
                assert_eq!(state.draft_auto_reconnect,
                    state.rule_auto_reconnect.get("pf0").copied().unwrap_or(state.draft_auto_start));
                state.apply(PortForwardAction::SetDraftAutoStart(start));
                if let Some(value) = override_choice {
                    state.apply(PortForwardAction::SetDraftAutoReconnect(value));
                }
                assert_eq!(state.draft_auto_reconnect, expected.unwrap_or(start));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "pf-aside-save");
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let saved = &reopened.payload().port_forwarding_rules[0];
                assert_eq!(saved.auto_start, Some(start));
                assert_eq!(saved.auto_reconnect, expected);
                s.vault_subpages.port_forwarding = reopened.to_ui_subpages().port_forwarding;
                s.refresh_forward_hosts();
            });
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn forwarding_menu_tracks_localized_labels_while_open() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-new-rule");
    let mut widths = Vec::new();
    for locale in ["zh-CN", "en", "ru", "es", "ar", "zh-TW", "en"] {
        ui.update(|w, cx| {
            shell.read(cx).appearance.clone().update(cx, |store, cx| store.set_ui_language(locale, cx));
            w.render_frame(cx);
            w.render_frame(cx);
        });
        let first = ui.debug_bounds("pf-menu-Local").unwrap();
        for selector in ["pf-menu-Remote", "pf-menu-Dynamic"] {
            let row = ui.debug_bounds(selector).unwrap();
            assert_eq!(row.size, first.size, "{locale}");
        }
        assert_eq!(first.size.height, px(40.), "{locale}");
        eprintln!("MENU {locale} {:?}", first.size);
        widths.push(first.size.width);
    }
    assert!(widths[0] < widths[1], "{widths:?}");
    assert_eq!(widths[1], widths[6]);
    app.quit();
}

#[::core::prelude::v1::test]
fn port_forward_summary_hover_tracks_the_relay_and_dismisses() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts[0].label = "RemoteHost".repeat(19) + "END";
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.refresh_forward_hosts();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    let summary = ui.debug_bounds("pf-summary-pf0").unwrap();
    ui.simulate_mouse_move(summary.center(), None, Default::default());
    for _ in 0..10 {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(60));
        ui.run_until_parked();
        if ui.debug_bounds("pf-relay-tooltip").is_some() { break; }
    }
    ui.update(|w, cx| w.render_frame(cx));
    let tip = ui.debug_bounds("pf-relay-tooltip").expect("relay details on hover");
    assert!(tip.size.width <= px(320.));
    let address = ui.debug_bounds("pf-relay-address").unwrap();
    let description = ui.debug_bounds("pf-relay-description").unwrap();
    assert!(address.top() > tip.top() + px(64.), "{address:?} {tip:?}");
    assert!(address.bottom() <= description.top() && description.bottom() <= tip.bottom(),
        "{address:?} {description:?} {tip:?}");
    ui.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("pf-relay-tooltip").is_none());
}

#[::core::prelude::v1::test]
fn port_forward_missing_host_notifies_only_the_individual_start() {
    use crate::chrome::overlays::ToastHub;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            let rule = &mut s.vault_subpages.port_forwarding.rules[0];
            rule.host_id = Some("absent".into());
            rule.label = uuid::Uuid::new_v4().to_string();
            let messages = crate::chrome::i18n::Messages::current(cx);
            let title = messages.format("pf.toast.titleWithLabel", &[("label", rule.label.as_str())]);
            let count = || ToastHub::global().snapshot().iter().filter(|t| {
                t.title.as_deref() == Some(title.as_str()) && t.message == messages.text("pf.error.hostNotFound")
            }).count();
            // Batch and agent actions consume the result themselves.
            assert!(matches!(s.begin_forward("pf0", cx), ForwardStart::Failed));
            assert_eq!(count(), 0);
            s.execute_port_action(&PortForwardAction::ToggleRule("pf0".into()), cx);
            assert_eq!(count(), 1);
            assert_eq!(s.vault_subpages.port_forwarding.live["pf0"].status, PortForwardStatus::Error);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn failed_stop_preserves_the_rule_and_only_dismisses_its_own_confirmation() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-row-pf0");
    click(&mut ui, "pf-aside-menu-trigger");
    click(&mut ui, "pf-aside-delete");
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        for (id, delete) in [("pf1", false), ("pf0", true)] {
            let state = &mut s.vault_subpages.port_forwarding;
            state.deleting = delete;
            state.pending_stop.insert(id.into(), None);
            s.stopping_forwards.insert(id.into(), (None, delete));
            s.finish_forward_stop(id.into(), None, Err("stop rejected".into()), cx);
            let state = &s.vault_subpages.port_forwarding;
            assert_eq!(state.delete_target.as_deref(), (!delete).then_some("pf0"));
            assert!(!state.deleting && state.pending_stop.is_empty());
            assert_eq!(state.editing_id.as_deref(), Some("pf0"));
            assert_eq!(state.form_error.as_deref(), delete.then_some("stop rejected"));
            assert_eq!(state.rules.len(), 3);
        }
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert_eq!(reopened.payload().port_forwarding_rules.len(), 3);
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn forward_delete_rechecks_peer_edits_before_discarding_the_open_draft() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    click(&mut ui, "pf-row-pf0");
    let label = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.port_forwarding.form_rev;
        let field = format!("vault.pf.form.{rev}.label");
        UiInputRegistry::set_value(&field, "Unpublished", w, cx);
        w.render_frame(cx);
        field
    });
    click(&mut ui, "pf-aside-menu-trigger");
    click(&mut ui, "pf-aside-delete");
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.execute_port_action(&PortForwardAction::Delete("pf0".into()), cx);
        assert!(s.stopping_forwards.contains_key("pf0"));
        let mut peer = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let mut rules = peer.payload().port_forwarding_rules.clone();
        rules[0].label = "Edited elsewhere".into();
        peer.save_agent_forwards(rules).unwrap();
    }));
    crate::shell::ui_test_support::wait(&mut ui, "stop after peer edit", |ui| {
        ui.update(|_, cx| shell.read(cx).stopping_forwards.is_empty())
    });
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let state = &s.vault_subpages.port_forwarding;
        assert!(state.delete_target.is_none() && !state.deleting);
        assert!(state.aside_open && state.form_error.is_some());
        assert_eq!(state.rules.len(), 3);
        assert_eq!(UiInputRegistry::value(s.input_owner, &label, cx), "Unpublished");
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert_eq!(reopened.payload().port_forwarding_rules[0].label, "Edited elsewhere");
    });
    app.quit();
}
