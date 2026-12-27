use super::paste_tests::with_window;
use super::wave2_ui_tests::click_selector;
use super::*;
use crate::ComposeSnippet;
use gpui_kit::{test::TestWindowExt, VisualTestContext};

fn press(ui: &mut VisualTestContext, key: &str) {
    ui.update(|w, cx| w.press(key, cx));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
fn option(id: &str, label: &str) -> ComposeSnippet {
    ComposeSnippet {
        id: id.to_owned(),
        label: label.to_owned(),
        command: format!("preview {id}"),
        package: None,
    }
}
#[::core::prelude::v1::test]
fn quick_manager_cycles_visible_snippets_and_restores_the_trigger_without_sending() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.compose.open = true;
                s.compose.pinned_customized = true;
                s.compose.draft = "keep this".into();
                s.compose.available_snippets = vec![option("z", "Zulu"), option("a", "Alpha")];
                cx.notify();
            });
            w.render_frame(cx);
        });
        let pins = |ui: &mut VisualTestContext| {
            ui.read(|cx| session.read(cx).compose.effective_pinned_ids())
        };
        let filter_focused = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                view.read(cx)
                    .compose_popover_filter
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(w)
            })
        };
        click_selector(ui, "compose-manage-snippets");
        assert!(filter_focused(ui));
        press(ui, "tab");
        press(ui, "enter");
        assert_eq!(pins(ui), ["a"]);
        press(ui, "tab");
        press(ui, "space");
        assert_eq!(pins(ui), ["a", "z"]);
        press(ui, "tab");
        assert!(filter_focused(ui));
        press(ui, "shift-tab");
        press(ui, "enter");
        assert_eq!(pins(ui), ["a"]);
        press(ui, "escape");
        assert!(ui.debug_bounds("quick-manager").is_none());
        press(ui, "enter");
        assert!(ui.debug_bounds("quick-manager").is_some());
        assert!(filter_focused(ui));
        ui.simulate_input("zulu");
        press(ui, "tab");
        press(ui, "space");
        assert_eq!(pins(ui), ["a", "z"]);
        press(ui, "tab");
        assert!(filter_focused(ui));
        assert_eq!(
            ui.read(|cx| session.read(cx).compose.draft.clone()),
            "keep this"
        );
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn quick_manager_reverse_tab_reveals_the_last_row_and_empty_search_keeps_focus() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.compose.open = true;
                s.compose.pinned_customized = true;
                s.compose.available_snippets = (0..30)
                    .map(|i| option(&i.to_string(), &format!("Row {i:02}")))
                    .collect();
                cx.notify();
            });
            w.render_frame(cx);
        });
        click_selector(ui, "compose-manage-snippets");
        press(ui, "shift-tab");
        let list = ui.debug_bounds("quick-list").unwrap();
        let last = ui.debug_bounds("quick-option-29").unwrap();
        assert!(list.contains(&last.center()), "{last:?} outside {list:?}");
        press(ui, "enter");
        assert_eq!(
            ui.read(|cx| session.read(cx).compose.effective_pinned_ids()),
            ["29"]
        );
        press(ui, "tab");
        ui.simulate_input("no matches here");
        press(ui, "shift-tab");
        assert!(ui.debug_bounds("quick-empty").is_some());
        ui.update(|w, cx| {
            let field = view
                .read(cx)
                .compose_popover_filter
                .as_ref()
                .unwrap()
                .read(cx);
            assert!(field.focus_handle(cx).is_focused(w));
        });
        press(ui, "escape");
        assert!(ui.debug_bounds("quick-manager").is_none());
        assert!(sink.written_utf8().is_empty());
    });
}
