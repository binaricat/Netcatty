use super::ui_test_support::{click, scroll_click, offline_window as window};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn settings_provider_icon_selection_upload_save_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let raw = serde_json::json!({"id":"example","providerId":"openai","name":"Example","baseURL":"http://127.0.0.1:1/v1","enabled":false,"models":[]});
    let mut prefs = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    prefs
        .update_settings(|s| s.ai.providers = vec![raw])
        .unwrap();
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let open = |main: &mut VisualTestContext| {
        main.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_settings(w, cx);
                s.settings_window(cx).unwrap()
            })
        })
    };
    let mut ui = VisualTestContext::from_window(open(&mut main), &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    assert!(
        ui.debug_bounds("ai-provider-icon-ai/providers/openai.svg")
            .is_some()
    );
    scroll_click(&mut ui, "ai-prov-edit-example");
    scroll_click(&mut ui, "ai-provider-icon-trigger");
    scroll_click(&mut ui, "ai-icon-pick-deepseek");
    assert_eq!(
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), "settings.ai.provider.name", cx)),
        "DeepSeek"
    );
    scroll_click(&mut ui, "ai-icon-upload");
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-provider-uploaded-icon").is_none());
    let file = dir.path().join("test.png");
    image::RgbaImage::from_pixel(12, 24, image::Rgba([0, 60, 240, 255]))
        .save(&file)
        .unwrap();
    scroll_click(&mut ui, "ai-icon-upload");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple && !opts.directories);
        Some(vec![file])
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds("ai-provider-uploaded-icon").is_some() {
            break;
        }
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    scroll_click(&mut ui,"ai-icon-close");
    click(&mut ui,"ai-provider-save");
    let saved = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let record = &saved.settings().ai.providers[0];
    assert!(
        record["iconDataUrl"]
            .as_str()
            .is_some_and(|v| v.starts_with("data:image/webp;base64,"))
    );
    assert_eq!(record["name"], "DeepSeek");
    ui.update(|w, _| w.remove_window());
    main.run_until_parked();
    let mut next = VisualTestContext::from_window(open(&mut main), &app);
    next.update(|w, cx| w.render_frame(cx));
    click(&mut next, "settings-tab-ai");
    assert!(next.debug_bounds("ai-provider-uploaded-icon").is_some());
}

#[::core::prelude::v1::test]
fn short_window_ai_provider_dialog_scrolls_to_custom_provider() {
    use gpui_kit::EntityInputHandler;

    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "ai-add-provider");
    app.simulate_window_resize(handle.into(), size(px(540.), px(400.)));
    ui.update(|w, cx| w.render_frame(cx));
    let dialog = ui.debug_bounds("ai-add-provider-modal-card").unwrap();
    let list = ui.debug_bounds("ai-add-modal-grid-scroll").unwrap();
    let close = ui.debug_bounds("ai-add-modal-close").unwrap();
    assert!((dialog.size.width-px(508.)).abs() <= px(1.));
    assert!((dialog.size.height-px(328.)).abs() <= px(1.));
    assert!(dialog.top()>px(0.) && dialog.bottom()<px(400.));
    assert!(dialog.contains(&close.center()) && list.top()>close.bottom());
    click(&mut ui, "ai-add-modal-close");
    assert!(ui.debug_bounds("ai-add-provider-modal-card").is_none());
    app.simulate_window_resize(handle.into(), size(px(900.), px(720.)));
    ui.update(|w,cx| w.render_frame(cx));
    scroll_click(&mut ui, "ai-add-provider");
    let large = ui.debug_bounds("ai-add-provider-modal-card").unwrap();
    assert_eq!(large.size, size(px(760.), px(560.)));
    app.simulate_window_resize(handle.into(), size(px(540.), px(400.)));
    ui.update(|w,cx| w.render_frame(cx));
    let custom = "ai-modal-pick-custom";
    assert!(ui.debug_bounds(custom).unwrap().center().y > list.bottom());
    for _ in 0..12 {
        if list.contains(&ui.debug_bounds(custom).unwrap().center()) { break; }
        ui.simulate_event(ScrollEvent {
            position: list.center(), delta: ScrollDelta::Pixels(point(px(0.),px(-260.))),
            ..Default::default()
        });
        ui.update(|w,cx|w.render_frame(cx));
    }
    assert!(list.contains(&ui.debug_bounds(custom).unwrap().center()));
    assert_eq!(close, ui.debug_bounds("ai-add-modal-close").unwrap());
    click(&mut ui, custom);
    assert!(ui.debug_bounds("ai-add-provider-modal-card").is_none());
    let save = ui.debug_bounds("ai-provider-save").unwrap();
    let body = ui.debug_bounds("ai-provider-editor-body").unwrap();
    assert!(save.top() >= body.bottom() && save.bottom() < px(400.));
    ui.simulate_event(ScrollEvent { position: body.center(), delta: ScrollDelta::Pixels(point(px(0.),px(-520.))), ..Default::default() });
    ui.update(|w,cx| w.render_frame(cx));
    assert_eq!(ui.debug_bounds("ai-provider-save"), Some(save));
    ui.simulate_input("Discard draft");
    let (name, draft) = ui.update(|w, cx| {
        let field = UiInputRegistry::input(w.window_handle().window_id(), "settings.ai.provider.name", cx).unwrap();
        assert!(field.focus_handle(cx).is_focused(w));
        let draft = field.read(cx).value().to_string();
        field.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "zh", Some(2..2), w, cx);
            assert!(input.is_composing());
        });
        (field, draft)
    });
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert_eq!(ui.debug_bounds("ai-provider-save"), Some(save));
    ui.update(|_, cx| {
        assert!(!name.read(cx).is_composing());
        assert_eq!(name.read(cx).value().to_string(), draft);
    });
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-provider-save").is_none());
    assert!(SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().ai.providers.is_empty());
}

#[::core::prelude::v1::test]
fn provider_dialog_wheel_never_scrolls_the_settings_page_under_it() {
    let root = tempfile::tempdir().unwrap();
    let mut prefs = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    prefs.update_settings(|s| {
        s.ai.providers = (0..16).map(|i| serde_json::json!({
            "id": format!("scroll-{i}"), "name": format!("Provider {i}"), "providerId":"custom",
            "enabled": false, "models": []
        })).collect();
    }).unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w,cx| shell.update(cx, |s,cx| {
        s.open_settings(w,cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui = VisualTestContext::from_window(handle, &app);
    app.simulate_window_resize(handle.into(), size(px(900.), px(550.)));
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    let wheel = |ui: &mut VisualTestContext, position, delta| {
        ui.simulate_event(ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.),px(delta))), ..Default::default() });
        ui.update(|w,cx| w.render_frame(cx));
    };
    let page = ui.debug_bounds("settings-scroll-pane").unwrap();
    let marker = |ui: &mut VisualTestContext| ui.debug_bounds("ai-add-provider").unwrap().top();
    let original = marker(&mut ui);
    wheel(&mut ui, page.center(), -40.);
    let page_start = marker(&mut ui);
    assert!(page_start < original, "The page must scroll before opening");
    click(&mut ui, "ai-add-provider");
    let card = ui.debug_bounds("ai-add-provider-modal-card").unwrap();
    let body = ui.debug_bounds("ai-add-modal-grid-scroll").unwrap();
    let close = ui.debug_bounds("ai-add-modal-close").unwrap();
    let first = |ui: &mut VisualTestContext| ui.debug_bounds("ai-modal-pick-custom").unwrap().top();
    let top = first(&mut ui);
    for (place, position) in [("header", point(card.center().x,close.center().y)), ("close button",close.center()),
        ("backdrop",point(page.right()-px(4.),page.center().y)), ("top of list",body.center())] {
        wheel(&mut ui, position, 240.);
        assert_eq!(marker(&mut ui), page_start,"Wheel escaped at {place}");
        assert_eq!(first(&mut ui), top);
    }
    wheel(&mut ui, body.center(), -115.);
    assert!(first(&mut ui) < top);
    assert_eq!(marker(&mut ui), page_start);
    wheel(&mut ui, body.center(), -4000.);
    let bottom = first(&mut ui);
    assert!(bottom < top - px(115.));
    for (place, position) in [("list end",body.center()),("close button",close.center()),
        ("backdrop",point(page.right()-px(4.),page.center().y))] {
        wheel(&mut ui, position, -300.);
        assert_eq!(marker(&mut ui), page_start,"Wheel escaped at {place}");
        assert_eq!(first(&mut ui), bottom);
    }
    click(&mut ui, "ai-add-modal-close");
    wheel(&mut ui, page.center(), -100.);
    assert!(marker(&mut ui) < page_start);
}

#[::core::prelude::v1::test]
fn provider_picker_first_input_localized_terms_and_keyboard_scope() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| {
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("zh-CN"));
        w.render_frame(cx);
    });
    click(&mut ui, "settings-tab-ai");
    click(&mut ui, "ai-add-provider");
    ui.simulate_input("本地与自定义");
    let paint = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    paint(&mut ui);
    assert!(ui.debug_bounds("ai-modal-pick-openai").is_none());
    assert!(ui.debug_bounds("ai-modal-pick-ollama").is_some());
    assert!(ui.debug_bounds("ai-modal-pick-custom").is_some());
    click(&mut ui,"ai-modal-tab-Official");
    assert!(ui.debug_bounds("ai-modal-use-custom").is_some());
    ui.simulate_keystrokes("ctrl-f escape");
    paint(&mut ui);
    assert!(ui.debug_bounds("ai-modal-pick-openai").is_some());
    assert!(ui.debug_bounds("ai-modal-pick-ollama").is_none());
    ui.simulate_keystrokes("escape");
    paint(&mut ui);
    assert!(ui.debug_bounds("ai-add-provider-modal-card").is_none());
    click(&mut ui,"ai-add-provider");
    ui.simulate_input("赞助商 发票 CLAUDE");
    paint(&mut ui);
    assert!(ui.debug_bounds("ai-modal-pick-hualong").is_some());
    assert!(ui.debug_bounds("ai-modal-pick-anthropic").is_none());
    click(&mut ui, "ai-add-modal-clear-search");
    ui.simulate_input("no-such-provider");
    paint(&mut ui);
    click(&mut ui, "ai-modal-use-custom");
    assert!(ui.debug_bounds("ai-provider-save").is_some());
    ui.update(|w,cx| UiInputRegistry::set_value("settings.ai.provider.name", "My draft", w, cx));
    click(&mut ui, "ai-provider-save");
    let saved = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert_eq!(saved.settings().ai.providers.len(), 1);
    assert_eq!(saved.settings().ai.providers[0]["name"], "My draft");
}

#[::core::prelude::v1::test]
fn remove_provider_cancels_then_prunes_current_bindings_in_one_revision() {
    use serde_json::{json, Value};
    let root = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let provider = |id: &str| json!({"id":id,"providerId":"openai","name":id,"enabled":false,"models":[]});
    let mut runtime = open();
    let key = "netcatty_ai_agent_provider_map_v1";
    runtime.update_local_ui(key, |map: &mut Value| *map = json!({"old":"remove"})).unwrap();
    runtime.update_settings(|s| {
        s.ai.providers = vec![provider("remove"),provider("keep")];
        s.ai.active_provider_id = Some("remove".into());
        s.ai.extras.insert("titleModel".into(),json!({"providerId":"remove","modelId":"test"}));
    }).unwrap();
    let (app, shell, mut main) = window(root.path());
    let handle = main.update(|w,cx| shell.update(cx,|s,cx| {
        s.open_settings(w,cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    click(&mut ui,"ai-prov-rm-remove");
    ui.simulate_keystrokes("escape");
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("ai-remove-provider-confirm").is_none());
    assert_eq!(open().settings().ai.providers.len(),2);
    click(&mut ui,"ai-prov-rm-remove");
    let revision = open().update_settings(|s| {
        s.ai.providers.push(provider("concurrent"));
        s.ai.extras.insert("agentProviderMap".into(),json!({"catty":"remove","other":"concurrent"}));
        s.ai.extras.insert("agentModelMap".into(),json!({"catty":"gone","other":"keep","offline":"also-keep"}));
    }).unwrap();
    click(&mut ui,"ai-remove-provider-confirm");
    let saved = open();
    let ai = &saved.settings().ai;
    assert_eq!(saved.revision(),revision+1);
    assert_eq!(ai.providers,vec![provider("keep"),provider("concurrent")]);
    assert!(ai.active_provider_id.is_none());
    assert!(ai.extras["titleModel"].is_null());
    assert_eq!(ai.extras["agentProviderMap"],json!({"other":"concurrent"}));
    assert_eq!(ai.extras["agentModelMap"],json!({"other":"keep","offline":"also-keep"}));
    assert_eq!(saved.local_ui::<Value>(key).unwrap(),ai.extras["agentProviderMap"]);
    assert!(ui.debug_bounds("ai-prov-rm-concurrent").is_some());
}

include!("provider_model_interaction_tests.rs");

#[::core::prelude::v1::test]
fn unread_provider_key_requires_replacement_and_invalidates_old_metadata() {
    use crate::chrome::settings::SettingsWindowView;
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let raw = serde_json::json!({
        "id":"locked","providerId":"openai","name":"Demo","enabled":false,
        "baseURL":"http://127.0.0.1:1/v1","models":[],"apiKey":"enc:v1:invalid",
        "modelContextWindows":{"demo":64000}
    });
    open().update_settings(|s| s.ai.providers = vec![raw.clone()]).unwrap();
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w,cx| {
        SettingsWindowView::use_memory_provider_secrets(cx);
        shell.update(cx,|s,cx| {
            s.open_settings(w,cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.simulate_resize(size(px(1160.),px(1450.)));
    let paint = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
    };
    paint(&mut ui);
    click(&mut ui,"settings-tab-ai");
    click(&mut ui,"ai-prov-edit-locked");
    for _ in 0..100 {
        paint(&mut ui);
        if ui.debug_bounds("ai-provider-key-unread").is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    const KEY: &str = "settings.ai.provider.api_key";
    assert!(ui.debug_bounds("ai-provider-key-unread").is_some());
    assert!(ui.update(|w,cx| UiInputRegistry::value(w.window_handle().window_id(), KEY, cx)).is_empty());
    click(&mut ui,"ai-provider-save");
    assert_eq!(open().settings().ai.providers[0],raw);
    ui.update(|w,cx| {
        let field = UiInputRegistry::input(w.window_handle().window_id(),KEY,cx).unwrap();
        field.focus_handle(cx).focus(w,cx);
    });
    ui.simulate_input("synthetic-replacement");
    paint(&mut ui);
    paint(&mut ui);
    assert!(ui.debug_bounds("ai-provider-key-unread").is_none());
    click(&mut ui,"ai-provider-save");
    wait_provider_closed(&mut ui);
    let prefs = open();
    let saved = &prefs.settings().ai.providers[0];
    assert!(saved["apiKey"].as_str().is_some_and(|k|k.starts_with("enc:v1:") && k != raw["apiKey"]));
    assert!(saved["modelContextWindows"]["demo"].is_null());
}

#[::core::prelude::v1::test]
fn provider_save_merges_other_records_and_refuses_to_recreate_deleted_target() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let record = |id:&str| json!({"id":id,"name":id,"providerId":"openai",
        "enabled":false,"models":["future-model"],"future":{"option":1}});
    open().update_settings(|s|s.ai.providers=vec![record("a")]).unwrap();
    let (app,shell,mut main) = window(dir.path());
    let handle = main.update(|w,cx|shell.update(cx,|s,cx| {
        s.open_settings(w,cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.simulate_resize(size(px(1160.),px(1450.)));
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    click(&mut ui,"ai-prov-edit-a");
    open().update_settings(|s| {
        s.ai.providers.push(record("b"));
        s.ai.extras.insert("titleModel".into(),json!({"providerId":"b"}));
    }).unwrap();
    ui.update(|w,cx|UiInputRegistry::set_value("settings.ai.provider.name","renamed",w,cx));
    click(&mut ui,"ai-provider-save");
    let prefs = open();
    let ai = &prefs.settings().ai;
    assert_eq!(ai.providers[0]["name"],"renamed");
    assert_eq!(ai.providers[0]["future"]["option"],1);
    assert_eq!(ai.providers[1],record("b"));
    assert_eq!(ai.extras["titleModel"]["providerId"],"b");
    click(&mut ui,"ai-prov-edit-a");
    let rev = open().remove_ai_provider("a").unwrap();
    click(&mut ui,"ai-provider-save");
    assert_eq!(open().revision(),rev);
    assert_eq!(open().settings().ai.providers,vec![record("b")]);
    assert!(ui.debug_bounds("ai-provider-cancel").is_some());
    click(&mut ui,"ai-provider-cancel");
    assert!(ui.debug_bounds("ai-prov-edit-a").is_none());
    assert!(ui.debug_bounds("ai-prov-edit-b").is_some());
}

#[::core::prelude::v1::test]
fn provider_header_unlock_preserves_metadata_until_user_edit() {
    use crate::chrome::settings::SettingsWindowView;
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    open().update_settings(|s|s.ai.providers = vec![serde_json::json!({
        "id":"headers","providerId":"openai","enabled":false,"name":"test",
        "baseURL":"http://127.0.0.1:1/v1","apiKey":"test-only",
        "customHeaders":{"X-Demo":"fixture-value"},"modelContextWindows":{"demo":64000}
    })]).unwrap();
    let (app,shell,mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w,cx| {
        SettingsWindowView::use_memory_provider_secrets(cx);
        shell.update(cx,|s,cx| {
            s.open_settings(w,cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.simulate_resize(size(px(1160.),px(1450.)));
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    const VALUE:&str = "settings.ai.provider.hdr.0.value";
    for edit in [false,true] {
        click(&mut ui,"ai-prov-edit-headers");
        let hydrated = |ui: &mut VisualTestContext| ui.update(|w,cx| {
            UiInputRegistry::value(w.window_handle().window_id(), VALUE,cx) == "fixture-value"
        });
        for _ in 0..100 {
            ui.run_until_parked();
            ui.update(|w,cx| w.render_frame(cx));
            if hydrated(&mut ui) { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(hydrated(&mut ui));
        if edit {
            ui.update(|w,cx| UiInputRegistry::set_value(VALUE,"changed",w,cx));
            ui.update(|w,cx| w.render_frame(cx));
        }
        click(&mut ui,"ai-provider-save");
        wait_provider_closed(&mut ui);
        let saved = open();
        let provider = &saved.settings().ai.providers[0];
        assert!(provider["customHeaders"]["X-Demo"].as_str().is_some_and(|v|v.starts_with("enc:v1:")));
        assert_eq!(provider["modelContextWindows"]["demo"].as_u64(),(!edit).then_some(64000));
    }
}

fn wait_provider_closed(ui: &mut VisualTestContext) {
    super::ui_test_support::wait(ui, "provider save completes", |ui| {
        ui.debug_bounds("ai-provider-cancel").is_none()
    });
}

#[::core::prelude::v1::test]
fn fixed_provider_cancel_pending_save_then_retry_failed_storage() {
    use crate::chrome::settings::SettingsWindowView;
    use netcatty_domain::{DomainError, storage::SecretStore};
    use std::sync::{Arc, Mutex, mpsc};
    use super::ui_test_support::wait;

    struct DelayedStore {
        started: mpsc::Sender<()>,
        finish: Mutex<mpsc::Receiver<bool>>,
    }
    impl SecretStore for DelayedStore {
        fn get_secret(&self, _: &str) -> Result<Option<String>, DomainError> {
            self.started.send(()).unwrap();
            let ok = self.finish.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5));
            match ok {
                Ok(true) => Ok(None),
                _ => Err(DomainError::SecretStore("test-only failure".into())),
            }
        }
        fn set_secret(&self, _: &str, _: &str) -> Result<(), DomainError> { Ok(()) }
        fn delete_secret(&self, _: &str) -> Result<(), DomainError> { unreachable!() }
    }

    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let original = serde_json::json!({
        "id":"fixed","providerId":"opencode-go","enabled":false,"name":"fixture",
        "baseURL":"http://127.0.0.1:1/v1","customHeaders":{"X-Hidden":"preserve-me"}
    });
    open().update_settings(|s| s.ai.providers = vec![original.clone()]).unwrap();
    let (started, pending) = mpsc::channel();
    let (release, finish) = mpsc::channel();
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w,cx| {
        SettingsWindowView::use_provider_test_store(cx, Arc::new(DelayedStore {
            started, finish: Mutex::new(finish),
        }));
        shell.update(cx, |s,cx| {
            s.open_settings(w,cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.simulate_resize(size(px(1160.),px(1450.)));
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    let submit = |ui: &mut VisualTestContext, key| {
        click(ui,"ai-prov-edit-fixed");
        assert!(ui.debug_bounds("ai-hdr-add").is_none());
        ui.update(|w,cx| UiInputRegistry::set_value("settings.ai.provider.api_key",key,w,cx));
        ui.update(|w,cx| w.render_frame(cx));
        click(ui,"ai-provider-save");
        wait(ui, "credential worker starts", |_| pending.try_recv().is_ok());
    };
    submit(&mut ui, "first-fixture");
    click(&mut ui, "ai-provider-save");
    click(&mut ui, "ai-provider-cancel");
    click(&mut ui, "ai-prov-edit-fixed");
    ui.update(|w,cx| UiInputRegistry::set_value("settings.ai.provider.api_key","second-fixture",w,cx));
    ui.update(|w,cx| w.render_frame(cx));
    release.send(true).unwrap();
    click(&mut ui, "ai-provider-save");
    wait(&mut ui, "second save starts", |_| pending.try_recv().is_ok());
    release.send(false).unwrap();
    wait(&mut ui, "fixed protocol save error visible", |ui| {
        ui.debug_bounds("ai-provider-form-error").is_some()
    });
    assert_eq!(open().settings().ai.providers[0], original);
    assert_eq!(ui.update(|w,cx| UiInputRegistry::value(w.window_handle().window_id(),
        "settings.ai.provider.api_key", cx)), "second-fixture");
    ui.update(|_,cx| SettingsWindowView::use_memory_provider_secrets(cx));
    click(&mut ui, "ai-provider-save");
    wait_provider_closed(&mut ui);
    let saved = open();
    let record = &saved.settings().ai.providers[0];
    assert_eq!(record["customHeaders"],original["customHeaders"]);
    assert!(record["apiKey"].as_str().is_some_and(|s|s.starts_with("enc:v1:")));
    assert_eq!(record["defaultModel"], "kimi-k2.7-code");
    assert!(pending.try_recv().is_err());
}

#[::core::prelude::v1::test]
fn provider_reserved_and_duplicate_headers_block_save_until_row_removed() {
    use crate::chrome::settings::SettingsWindowView;
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let original = serde_json::json!({
        "id":"row","providerId":"custom","enabled":false,"name":"fixture",
        "baseURL":"http://127.0.0.1:1/v1"
    });
    open().update_settings(|s| s.ai.providers = vec![original.clone()]).unwrap();
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w,cx| {
        SettingsWindowView::use_memory_provider_secrets(cx);
        shell.update(cx, |s,cx| {
            s.open_settings(w,cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.simulate_resize(size(px(1160.),px(1450.)));
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    click(&mut ui,"ai-prov-edit-row");
    click(&mut ui,"ai-hdr-add");
    const FIRST: &str = "settings.ai.provider.hdr.0.name";
    const VALUE: &str = "settings.ai.provider.hdr.0.value";
    let verify_blocked = |ui: &mut VisualTestContext| {
        ui.update(|w,cx| w.render_frame(cx));
        assert!(ui.debug_bounds("ai-provider-form-error").is_some());
        click(ui, "ai-provider-save");
        assert_eq!(open().settings().ai.providers[0], original);
        assert!(ui.debug_bounds("ai-provider-cancel").is_some());
    };
    for name in ["Content-Length", " Transfer-Encoding ", "invalid name"] {
        ui.update(|w,cx| UiInputRegistry::set_value(FIRST, name, w,cx));
        verify_blocked(&mut ui);
    }
    click(&mut ui,"ai-hdr-add");
    ui.update(|w,cx| {
        UiInputRegistry::set_value(FIRST, "X-Test", w,cx);
        UiInputRegistry::set_value("settings.ai.provider.hdr.1.name", "x-test", w,cx);
        UiInputRegistry::set_value("settings.ai.provider.hdr.1.value", "synth-value", w,cx);
    });
    verify_blocked(&mut ui);
    click(&mut ui,"ai-hdr-rm-0");
    assert!(ui.debug_bounds("ai-provider-form-error").is_none());
    ui.update(|w,cx| {
        let id = w.window_handle().window_id();
        assert_eq!(UiInputRegistry::value(id, VALUE, cx), "synth-value");
        assert!(UiInputRegistry::input(id, VALUE, cx).unwrap().read(cx)
            .context_menu_capabilities().is_masked());
    });
    click(&mut ui,"ai-provider-save");
    wait_provider_closed(&mut ui);
    let saved = open();
    let headers = &saved.settings().ai.providers[0]["customHeaders"];
    assert_eq!(headers.as_object().unwrap().len(), 1);
    assert!(headers["x-test"].as_str().unwrap().starts_with("enc:v1:"));
}
