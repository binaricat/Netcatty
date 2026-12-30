use super::*;
use gpui_kit::test::TestWindowExt;

struct FindPage(CodeEditorState);

impl Render for FindPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.0.modal.as_ref().unwrap().as_tab_projection();
        render_editor_pane_for_tab(
            &NetcattyTokens::snow(),
            &self.0,
            &tab,
            EditorChromeMode::Modal,
            |page: &mut Self, action, _, cx| {
                page.0.apply(action);
                cx.notify();
            },
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn alt_enter_keeps_exact_primary_in_document_order_and_refocuses_on_no_match() {
    // The two outer "cat" occurrences must never join the selection.
    for (query, initial, expected) in [
        ("cat", 12..15, vec![12..15, 4..7, 8..11]),
        ("cat", 12..12, vec![4..7, 8..11, 12..15]),
        ("cat", 13..15, vec![4..7, 8..11, 12..15]),
        ("dog", 4..15, vec![4..15]),
    ] {
        let app = TestAppContext::single();
        let (handle, page) = app.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                let mut state = CodeEditorState::default();
                state
                    .open_modal(
                        "local",
                        "owner",
                        "host",
                        "Local",
                        "a.txt",
                        "/a.txt",
                        "cat cat cat cat cat",
                        None,
                    )
                    .unwrap();
                let modal = state.modal.as_mut().unwrap();
                modal.find.open_query(Some(query.into()), false);
                modal.find_scope = Some(vec![4..15]);
                cx.new(|_| FindPage(state))
            })
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        ui.simulate_resize(size(px(900.), px(480.)));
        let key = ui.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            format!(
                "modal-{}",
                page.read(cx).0.modal.as_ref().unwrap().instance_id
            )
        });
        ui.run_until_parked();
        ui.update(|window, cx| {
            window.render_frame(cx);
            let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[&key];
            let editor = binding.entity.clone();
            let field = binding.find_field.as_ref().unwrap().upgrade().unwrap();
            editor.update(cx, |s, cx| s.set_selected_range(initial.clone(), cx));
            field.update(cx, |s, cx| s.focus(window, cx));
            window.render_frame(cx);
            assert!(field.focus_handle(cx).is_focused(window));
        });
        ui.simulate_keystrokes("alt-enter");
        ui.update(|window, cx| {
            window.render_frame(cx);
            let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[&key];
            assert!(
                binding.entity.focus_handle(cx).is_focused(window),
                "{query}"
            );
            let active = binding.entity.read(cx).selected_range();
            assert_eq!(
                binding.selections.borrow().current(active),
                expected,
                "{initial:?}"
            );
            let modal = page.read(cx).0.modal.as_ref().unwrap();
            assert!(modal.find.find_open);
            assert_eq!(modal.find.find_query, query);
            assert_eq!(modal.find_scope.as_deref(), Some(&[4..15][..]));
        });
    }
}
