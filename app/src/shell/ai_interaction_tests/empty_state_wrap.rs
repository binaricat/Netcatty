use super::*;
use netcatty_ui::i18n::Messages;

#[::core::prelude::v1::test]
fn empty_chat_hint_wraps_inside_the_panel() {
    check_empty_text("ai-empty-hint");
}

#[::core::prelude::v1::test]
fn empty_chat_composer_placeholder_wraps_inside_the_input() {
    check_empty_text("ai-composer-placeholder");
}

fn check_empty_text(selector: &'static str) {
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    #[cfg(target_os = "macos")]
    let (_test, shell, mut ui) = crate::shell::ui_test_support::window_with_app(dir.path(), {
        let app = TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        app.update(|cx| {
            cx.text_system()
                .add_fonts(crate::assets::bundled_font_bytes().unwrap())
                .unwrap();
        });
        app
    });
    #[cfg(not(target_os = "macos"))]
    let (_test, shell, mut ui) = crate::shell::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "empty-tab".into(),
                title: "Empty".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("empty-tab".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    for (locale, width) in [("en", 320.), ("en", 420.), ("zh-CN", 320.), ("zh-CN", 420.)] {
        let labels = Messages::for_locale(locale);
        ui.update(|w, cx| {
            cx.set_global(labels);
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                cx.notify();
            });
            w.render_frame(cx);
        });
        let bounds = await_window(&mut ui, |ui| ui.debug_bounds(selector));
        let hint = selector == "ai-empty-hint";
        if hint {
            assert!(bounds.size.width <= px(width - 48.) + px(1.));
        } else {
            let body = ui.debug_bounds("ai-input-body").unwrap();
            assert!(bounds.size.width <= body.size.width - px(32.) + px(1.));
            assert!(bounds.bottom() <= body.bottom());
        }
        // The default TestAppContext uses NoopTextSystem, which cannot measure wrapping.
        #[cfg(target_os = "macos")]
        ui.update(|w, cx| {
            use crate::chrome::side_panel::state::AiAgentKind;
            let family = shell.read(cx).appearance.read(cx).effective_ui_font_family();
            let mut font = crate::theme::ui_font(family);
            let (text, line_height) = if hint {
                (labels.text("ai.chat.emptyHint").to_owned(), px(19.5))
            } else {
                font.weight = FontWeight::MEDIUM;
                let agent = AiAgentKind::Catty.display_name();
                (labels.format("ai.chat.placeholder", &[("agent", agent)]), px(20.))
            };
            let mut run = w.text_style().to_run(text.len());
            run.font = font;
            let lines = w.text_system()
                .shape_text(text.into(), px(13.), &[run], Some(bounds.size.width), None)
                .unwrap();
            let line = &lines[0];
            assert!(line.unwrapped_layout.width > px(0.));
            assert_eq!(
                !line.wrap_boundaries().is_empty(),
                line.unwrapped_layout.width > bounds.size.width,
                "{locale} {width} {selector}"
            );
            assert!(
                (line.size(line_height).height - bounds.size.height).abs() <= px(1.),
                "{locale} {width} {selector}: {bounds:?}"
            );
        });
    }
    if selector == "ai-composer-placeholder" {
        let hint = ui.debug_bounds(selector).unwrap();
        let field = ui.update(|w, cx| {
            let ai = &shell.read(cx).side_panel_state.ai;
            let key = composer_input_key(ai, &ai.terminal_scope);
            UiInputRegistry::ensure_textarea(&key, "", "", w, cx)
        });
        super::super::ui_test_support::click(&mut ui, "ai-input-body");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(field.focus_handle(cx).is_focused(w));
            let (caret, _) = field.read(cx).cursor_layout().unwrap();
            assert!((caret.left() - hint.left()).abs() <= px(1.), "{caret:?} vs {hint:?}");
            assert!((caret.center().y - hint.top() - px(10.)).abs() <= px(2.), "{caret:?} vs {hint:?}");
        });
        assert!(ui.debug_bounds(selector).is_none(), "hide the empty hint on focus");
        ui.update(|w, cx| { w.blur(cx); w.render_frame(cx); });
        assert!(ui.debug_bounds(selector).is_some());
        super::super::ui_test_support::click(&mut ui, "ai-input-body");
        ui.update(|w, cx| { w.input("测试", cx); w.blur(cx); w.render_frame(cx); });
        assert!(ui.debug_bounds(selector).is_none());
    }
}
