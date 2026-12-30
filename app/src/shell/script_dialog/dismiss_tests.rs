use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;
use serde_json::json;

#[::core::prelude::v1::test]
fn script_modal_dismissal_cancels_instead_of_submitting_an_answer() {
    use ScriptDialogKind::*;
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    let previous = ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        w.focused(cx).unwrap()
    });
    for (kind, card) in [
        (Alert, "script-alert"),
        (
            WaitForTimeout {
                pattern: "ready".into(),
                timeout_ms: 100,
            },
            "script-wait-timeout",
        ),
        (
            Prompt {
                default_value: "prefilled".into(),
                sensitive: true,
            },
            "script-prompt",
        ),
        (
            Form {
                fields: netcatty_domain::script_form::parse_fields(
                    &json!([{"name":"city","type":"number"}]),
                )
                .unwrap(),
                labels: Default::default(),
            },
            "script-form",
        ),
        (Confirm, "script-confirm"),
    ] {
        for action in ["backdrop", "escape", "close", "accept"] {
            let (response, result) = async_channel::bounded(1);
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.script_dialogs.dialogs.push_back(ScriptDialogRequest {
                        id: uuid::Uuid::new_v4(),
                        run_id: "dismiss".into(),
                        kind: kind.clone(),
                        message: "Continue?".into(),
                        response,
                    });
                    cx.notify();
                });
                w.render_frame(cx);
            });
            let bounds = ui.debug_bounds(card).unwrap();
            let mut expected = ScriptDialogReply::Cancelled;
            match action {
                "backdrop" => ui.simulate_click(point(px(8.), px(8.)), Modifiers::default()),
                "escape" => {
                    assert!(!ui.update(|w, _| previous.is_focused(w)), "{card}");
                    if matches!(kind, Form { .. }) {
                        click(&mut ui, "script-form-input-city");
                    }
                    ui.simulate_keystrokes("escape");
                }
                "close" => ui.simulate_click(
                    point(bounds.right() - px(34.), bounds.top() + px(30.)),
                    Modifiers::default(),
                ),
                _ => {
                    let (button, value) = match kind {
                        Alert => ("script-alert-ok", json!(null)),
                        WaitForTimeout { .. } => ("script-timeout-abort", json!("abort")),
                        Prompt { .. } => ("script-prompt-submit", json!("prefilled")),
                        Confirm => ("script-confirm-cancel", json!(false)),
                        Form { .. } => ("script-form-cancel", json!(null)),
                    };
                    click(&mut ui, button);
                    if !matches!(kind, Form { .. }) {
                        expected = ScriptDialogReply::Submitted(value);
                    }
                }
            }
            assert_eq!(result.try_recv(), Ok(expected), "{card} {action}");
            drop(result);
            ui.update(|w, cx| {
                shell.update(cx, |_, cx| cx.notify());
                w.render_frame(cx);
            });
            ui.run_until_parked();
            assert!(
                ui.update(|w, _| previous.is_focused(w)),
                "{card} {action} lost focus"
            );
        }
    }
}

#[::core::prelude::v1::test]
fn script_text_prompt_escape_preserves_the_original_focus() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    let (response, result) = async_channel::bounded(1);
    let previous = ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        let previous = w.focused(cx).unwrap();
        shell.update(cx, |s, cx| {
            s.script_dialogs.prompts.push_back(ScriptTextPrompt {
                id: uuid::Uuid::new_v4(),
                message: "Prompt".into(),
                default_value: "default".into(),
                sensitive: true,
                response,
            });
            cx.notify();
        });
        w.render_frame(cx);
        previous
    });
    ui.simulate_keystrokes("escape");
    assert_eq!(result.try_recv(), Ok(None));
    drop(result);
    ui.update(|w, cx| {
        shell.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
    });
    ui.run_until_parked();
    assert!(ui.update(|w, _| previous.is_focused(w)));
}

#[::core::prelude::v1::test]
fn script_dialog_queue_keeps_focus_inside_until_the_last_response() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    let (first, prompt) = async_channel::bounded(1);
    let (second, alert) = async_channel::bounded(1);
    let previous = ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        let previous = w.focused(cx).unwrap();
        shell.update(cx, |s, cx| {
            for (kind, response) in [
                (
                    ScriptDialogKind::Prompt {
                        default_value: "first".into(),
                        sensitive: true,
                    },
                    first,
                ),
                (ScriptDialogKind::Alert, second),
            ] {
                s.script_dialogs.dialogs.push_back(ScriptDialogRequest {
                    id: uuid::Uuid::new_v4(),
                    run_id: "queued".into(),
                    kind,
                    message: "Queued".into(),
                    response,
                });
            }
            cx.notify();
        });
        w.render_frame(cx);
        previous
    });
    let refresh = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |_, cx| cx.notify());
            w.render_frame(cx);
        });
        ui.run_until_parked();
    };
    ui.simulate_keystrokes("enter");
    assert_eq!(
        prompt.try_recv(),
        Ok(ScriptDialogReply::Submitted(json!("first")))
    );
    assert!(alert.try_recv().is_err());
    drop(prompt);
    refresh(&mut ui);
    assert!(ui.debug_bounds("script-alert").is_some());
    assert!(!ui.update(|w, _| previous.is_focused(w)));
    ui.simulate_keystrokes("escape");
    assert_eq!(alert.try_recv(), Ok(ScriptDialogReply::Cancelled));
    drop(alert);
    refresh(&mut ui);
    assert!(ui.update(|w, _| previous.is_focused(w)));
}
