use super::*;
use crate::chrome::editor::{CodeEditorState, EditorAction};

#[::core::prelude::v1::test]
fn editor_unsaved_replacement_releases_modal_guard_and_unmount_invalidates_prompt() {
    let mut state = CodeEditorState::default();
    let id = state.open_file_scoped(
        "s".into(),
        "owner".into(),
        "h".into(),
        "host".into(),
        "a".into(),
        "/a".into(),
        "a".into(),
    );
    state.apply(EditorAction::UpdateContent {
        tab_id: id.clone(),
        content: "tab draft".into(),
    });
    state
        .open_modal("s", "owner", "h", "host", "b", "/b", "b", None)
        .unwrap();
    state.modal.as_mut().unwrap().content = "modal draft".into();
    state.request_close_modal();
    let original = state.unsaved_prompt.pending.clone().unwrap();
    state.request_close_modal();
    assert_eq!(state.unsaved_prompt.pending.as_ref(), Some(&original));
    state.request_close_tab(&id);
    assert_eq!(state.unsaved_prompt.cancelled_prior_ids, vec![original.id]);
    let modal = state.modal.as_ref().unwrap();
    assert!(!modal.close_prompt_in_flight);
    assert_eq!(modal.content, "modal draft");
    state.request_close_modal();
    assert_eq!(
        state.unsaved_prompt.pending.as_ref().unwrap().target,
        PendingCloseTarget::Modal
    );
    state
        .open_modal("s", "owner", "h", "host", "c", "/c", "replacement", None)
        .unwrap();
    assert!(!state.unsaved_prompt.is_open());
    state.resolve_unsaved_prompt(UnsavedChoice::Discard);
    assert_eq!(state.modal.as_ref().unwrap().content, "replacement");
    state.request_close_tab(&id);
    assert!(state.unsaved_prompt.is_open());
    state.force_close_tab(&id);
    assert!(!state.unsaved_prompt.is_open());
}

#[cfg(feature = "ui-tests")]
#[::core::prelude::v1::test]
fn editor_unsaved_keyboard_traps_focus_resets_and_restores_it() {
    use gpui_kit::test::TestWindowExt;
    struct Host {
        prior: FocusHandle,
        pending: Option<PendingUnsavedPrompt>,
        choice: Option<UnsavedChoice>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().track_focus(&self.prior).when_some(
                self.pending.as_ref(),
                |el, prompt| {
                    el.child(render_unsaved_changes_dialog(
                        &NetcattyTokens::snow(),
                        prompt,
                        |view: &mut Self, choice, _, cx| {
                            view.choice = Some(choice);
                            view.pending = None;
                            cx.notify();
                        },
                        cx,
                    ))
                },
            )
        }
    }
    let app = TestAppContext::single();
    let (handle, host) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| Host {
                prior: cx.focus_handle(),
                pending: None,
                choice: None,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(900.), px(440.)));
    ui.update(|window, cx| {
        window.activate_window();
        host.read(cx).prior.clone().focus(window, cx);
        window.render_frame(cx);
    });
    use UnsavedChoice::*;
    for (i, (keys, expected)) in [
        ("enter", Cancel),
        ("tab space", Discard),
        ("tab tab enter", Save),
        ("shift-tab enter", Cancel),
        ("tab escape", Cancel),
        ("tab tab enter", Cancel),
    ]
    .into_iter()
    .enumerate()
    {
        if i == 5 {
            ui.simulate_resize(size(px(380.), px(440.)));
        }
        ui.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.choice = None;
                host.pending = Some(PendingUnsavedPrompt {
                    id: i as u64,
                    file_name: "a.ini".into(),
                    target: if i == 5 {
                        PendingCloseTarget::ReloadTab("a".into())
                    } else {
                        PendingCloseTarget::Modal
                    },
                });
                cx.notify();
            });
            window.render_frame(cx);
        });
        let cancel = ui.debug_bounds("editor-unsaved-cancel").unwrap();
        let discard = ui.debug_bounds("editor-unsaved-discard").unwrap();
        assert_eq!(cancel.size.height, px(40.));
        if i == 5 {
            assert!(cancel.origin.y > discard.origin.y);
            assert!(ui.debug_bounds("editor-unsaved-save").is_none());
        } else {
            assert_eq!(cancel.origin.y, discard.origin.y);
            assert!(cancel.origin.x < discard.origin.x);
        }
        if i == 0 {
            // A reentrant prompt replaces this one before it leaves the tree.
            // Enter must land on Cancel even when Discard was focused.
            ui.simulate_keystrokes("tab");
            ui.update(|window, cx| {
                host.update(cx, |host, cx| {
                    host.pending.as_mut().unwrap().id = 99;
                    cx.notify();
                });
                window.render_frame(cx);
            });
        }
        ui.simulate_keystrokes(keys);
        ui.run_until_parked();
        ui.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(host.read(cx).choice, Some(expected), "{keys}");
            assert!(host.read(cx).prior.is_focused(window), "{keys}");
        });
    }
}
