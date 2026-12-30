#[::core::prelude::v1::test]
fn settings_provider_model_list_filters_selects_without_credentials_and_saves_tls() {
    let dir = tempfile::tempdir().unwrap();
    // Presets, no API key. No live provider, credentials or probe.
    let raw = serde_json::json!({"id":"preset-test","providerId":"zhenapi","name":"Demo","baseURL":"https://127.0.0.1:1/v1","enabled":false,"models":[]});
    let mut prefs = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    prefs
        .update_settings(|s| s.ai.providers = vec![raw])
        .unwrap();
    let (app, shell, mut main) = window(dir.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, _| w.activate_window());
    ui.simulate_resize(size(px(1280.), px(1100.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "ai-prov-edit-preset-test");
    scroll_click(&mut ui, "ai-provider-model-input");
    let render = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
    };
    render(&mut ui);
    assert!(ui.debug_bounds("ai-model-selector-refresh").is_none());
    assert!(ui.debug_bounds("ai-model-selector-toggle").is_some());
    assert!(
        ui.update(|w, cx| UiInputRegistry::input(
            w.window_handle().window_id(),
            "settings.ai.provider.default_model",
            cx
        )
        .unwrap()
        .focus_handle(cx)
        .is_focused(w)),
        "model input lacks focus"
    );
    assert!(ui.debug_bounds("ai-model-selector-dropdown").is_some());
    assert!(ui.debug_bounds("ai-model-opt-0").is_some());
    assert!(ui.debug_bounds("ai-model-opt-2").is_some());
    ui.simulate_input("deep");
    render(&mut ui);
    assert!(ui.debug_bounds("ai-model-opt-1").is_none());
    click(&mut ui, "ai-model-opt-0");
    render(&mut ui);
    let value = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            UiInputRegistry::value(
                w.window_handle().window_id(),
                "settings.ai.provider.default_model",
                cx,
            )
        })
    };
    assert_eq!(value(&mut ui), "deepseek-flash");
    assert!(ui.debug_bounds("ai-model-selector-dropdown").is_none());
    scroll_click(&mut ui, "ai-provider-model-input");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("sonnet");
    render(&mut ui);
    assert!(ui.debug_bounds("ai-model-opt-0").is_some());
    ui.simulate_keystrokes("enter");
    render(&mut ui);
    assert_eq!(value(&mut ui), "claude-sonnet-5-5");
    assert!(ui.debug_bounds("ai-model-selector-dropdown").is_none());
    scroll_click(&mut ui, "ai-provider-skip-tls-row");
    scroll_click(&mut ui, "ai-provider-adv-toggle");
    ui.simulate_resize(size(px(1100.), px(1800.)));
    render(&mut ui);
    let mut previous = None;
    for (field, keys) in [
        ("ai-provider-param-max_tokens", "up up down"),
        ("ai-provider-param-temperature", "up up up"),
        ("ai-provider-param-top_p", "up up up down"),
        ("ai-provider-param-frequency_penalty", "down"),
        ("ai-provider-param-presence_penalty", "down down"),
    ] {
        let bounds = ui.debug_bounds(field).unwrap();
        assert_eq!(bounds.size.height, px(32.));
        assert!(bounds.size.width > px(480.));
        if let Some(bottom) = previous {
            assert!(bounds.top() > bottom);
        }
        previous = Some(bounds.bottom());
        click(&mut ui, field);
        ui.simulate_keystrokes(keys);
        render(&mut ui);
    }
    click(&mut ui, "ai-adv-reasoning-effort");
    ui.simulate_keystrokes("down down enter");
    render(&mut ui);
    scroll_click(&mut ui, "ai-provider-save");
    render(&mut ui);
    let saved = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let record = &saved.settings().ai.providers[0];
    assert_eq!(record["defaultModel"], "claude-sonnet-5-5");
    assert_eq!(record["skipTLSVerify"], true);
    assert_eq!(record["advancedParams"], serde_json::json!({
        "maxTokens":1, "temperature":0.3, "topP":0.1,
        "frequencyPenalty":-0.1, "presencePenalty":-0.2, "reasoningEffort":"medium"
    }));

    scroll_click(&mut ui, "ai-prov-edit-preset-test");
    ui.update(|w, cx| UiInputRegistry::set_value("settings.ai.provider.base_url", "https://127.0.0.1:1/other", w, cx));
    render(&mut ui);
    scroll_click(&mut ui, "ai-provider-save");
    render(&mut ui);
    let reopened = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let record = &reopened.settings().ai.providers[0];
    assert_eq!(record["baseURL"], "https://127.0.0.1:1/other");
    assert!(record.get("skipTLSVerify").is_none());
}
