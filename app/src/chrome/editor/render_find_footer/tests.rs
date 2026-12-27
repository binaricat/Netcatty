use super::*;
use gpui_kit::test::TestWindowExt;

struct EditorFixture {
    state: CodeEditorState,
    action: Option<EditorAction>,
}

impl Render for EditorFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.modal.as_ref().unwrap().as_tab_projection();
        render_editor_pane_for_tab(
            &NetcattyTokens::snow(),
            &self.state,
            &tab,
            EditorChromeMode::Modal,
            |view: &mut Self, action, _, _| view.action = Some(action),
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn editor_footer_loading_covers_only_document_and_preserves_stats() {
    let mut app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            let mut state = CodeEditorState::default();
            state
                .open_modal(
                    "remote",
                    "owner",
                    "host",
                    "production",
                    "notes.txt",
                    "/notes.txt",
                    "中文🙂\r\n",
                    None,
                )
                .unwrap();
            state.modal.as_mut().unwrap().loading = true;
            cx.new(|_| EditorFixture {
                state,
                action: None,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(900.), px(440.)));
    ui.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
    });
    let body = ui.debug_bounds("editor-document-container").unwrap();
    let overlay = ui.debug_bounds("editor-loading-overlay").unwrap();
    let spinner = ui.debug_bounds("editor-loading-spinner").unwrap();
    assert_eq!(overlay, body);
    assert_eq!(spinner.size, size(px(32.), px(32.)));
    assert_eq!(spinner.center(), body.center());
    let footer = ui.debug_bounds("editor-status-footer").unwrap();
    assert_eq!(footer.size.height, px(33.));
    assert_eq!(footer.top(), body.bottom());
    let stats = ui.debug_bounds("editor-status-stats").unwrap();
    assert_eq!(stats.right(), footer.right() - px(16.));
    assert_eq!(stats.size.height, px(16.));
    assert_eq!(
        ui.debug_bounds("editor-status-language").unwrap().left(),
        footer.left() + px(16.)
    );
    ui.update(|window, cx| {
        panel.update(cx, |view, cx| {
            view.state.modal.as_mut().unwrap().loading = false;
            view.state.status_notice = Some("Long notification ".repeat(20));
            cx.notify();
        });
        window.render_frame(cx);
    });
    assert!(ui.debug_bounds("editor-loading-overlay").is_none());
    assert_eq!(ui.debug_bounds("editor-status-stats").unwrap(), stats);
    let encoding = ui.debug_bounds("editor-btn-encoding").unwrap();
    ui.simulate_click(encoding.center(), Default::default());
    ui.read(|cx| {
        assert!(matches!(
            panel.read(cx).action,
            Some(EditorAction::ToggleEncodingPicker)
        ))
    });
}

#[::core::prelude::v1::test]
fn editor_footer_loading_monaco_language_mapping() {
    for lang in SUPPORTED_LANGUAGE_TABLE {
        let expected = match lang.id {
            "batch" => "bat",
            "json5" | "jsonc" => "json",
            "toml" => "ini",
            "vue" | "svelte" => "html",
            id => id,
        };
        assert_eq!(language_id_to_monaco(lang.id), expected, "{}", lang.id);
    }
    assert_eq!(language_id_to_monaco("unknown"), "plaintext");
}

#[::core::prelude::v1::test]
fn file_search_status_caps_decorations_and_uses_monaco_input_shortcuts() {
    let limit = search_matches::HIGHLIGHT_LIMIT;
    assert_eq!(match_status(0, 0), "No results");
    assert_eq!(match_status(1, 4), "2 of 4");
    assert_eq!(match_status(limit - 1, limit), "19999 of 19999+");
    assert_eq!(match_status(limit, limit), "? of 19999+");
    for (id, windows, mac) in [
        ("editor-find-case", "Match Case (Alt+C)", "Match Case (⌥⌘C)"),
        (
            "editor-find-whole-word",
            "Match Whole Word (Alt+W)",
            "Match Whole Word (⌥⌘W)",
        ),
        (
            "editor-find-regex",
            "Use Regular Expression (Alt+R)",
            "Use Regular Expression (⌥⌘R)",
        ),
        (
            "editor-find-prev",
            "Previous Match (Shift+Enter)",
            "Previous Match (⇧Enter)",
        ),
        (
            "editor-find-selection",
            "Find in Selection (Alt+L)",
            "Find in Selection (⌥⌘L)",
        ),
        (
            "editor-replace-preserve-case",
            "Preserve Case (Alt+P)",
            "Preserve Case (⌥⌘P)",
        ),
        (
            "editor-btn-replace-all",
            "Replace All (Ctrl+Alt+Enter)",
            "Replace All (⌘Enter)",
        ),
    ] {
        assert_eq!(find_layout::label(id, false), Some(windows));
        assert_eq!(find_layout::label(id, true), Some(mac));
    }
    for mac in [true, false] {
        assert_eq!(
            find_layout::label("editor-find-next", mac),
            Some("Next Match (Enter)")
        );
        assert_eq!(
            find_layout::label("editor-find-close", mac),
            Some("Close (Escape)")
        );
        assert_eq!(
            find_layout::label("editor-btn-replace-one", mac),
            Some("Replace (Enter)")
        );
    }
}

#[::core::prelude::v1::test]
fn file_search_field_alignment_and_nonempty_query_without_results() {
    let mut app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            let mut state = CodeEditorState::default();
            state
                .open_modal(
                    "local", "owner", "host", "Local", "a.txt", "/a.txt", "original", None,
                )
                .unwrap();
            let find = &mut state.modal.as_mut().unwrap().find;
            find.find_open = true;
            find.replace_open = true;
            find.find_query = "missing".into();
            cx.new(|_| EditorFixture {
                state,
                action: None,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(900.), px(480.)));
    ui.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|window, cx| window.render_frame(cx));
    let bar = ui.debug_bounds("editor-find-bar").unwrap();
    let count = ui.debug_bounds("editor-find-count").unwrap();
    let toggle = ui.debug_bounds("editor-find-toggle-rep").unwrap();
    let query = ui.debug_bounds("editor.find").unwrap();
    let replacement = ui.debug_bounds("editor.replace").unwrap();
    assert_eq!(bar.size, size(px(419.), px(62.)));
    assert_eq!(toggle.size, size(px(18.), px(61.)));
    assert_eq!(count.size.height, px(25.));
    assert!(count.size.width >= px(69.));
    assert_eq!(query.left(), replacement.left());
    assert_eq!(query.right(), replacement.right());
    for id in [
        "editor-find-next",
        "editor-find-prev",
        "editor-find-selection",
    ] {
        let button = ui.debug_bounds(id).unwrap();
        ui.simulate_click(button.center(), Default::default());
        ui.read(|cx| assert!(panel.read(cx).action.is_none(), "{id}"));
    }
    let replace = ui.debug_bounds("editor-btn-replace-all").unwrap();
    ui.simulate_click(replace.center(), Default::default());
    ui.read(|cx| {
        assert!(matches!(
            panel.read(cx).action,
            Some(EditorAction::ReplaceAll)
        ))
    });
}
