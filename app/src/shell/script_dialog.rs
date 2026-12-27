mod form;
use super::NetcattyShell;
use crate::chrome::i18n::Messages;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_transport::script_runner::{
    ScriptDialogKind, ScriptDialogReply, ScriptDialogRequest, ScriptRunner, ScriptTextPrompt,
};
use netcatty_ui::prelude::{NcButton, NcButtonVariant, NcDialog, RADIUS_MD, UiTokens};
use std::collections::VecDeque;
use std::sync::Arc;

// Keep the original return target across queued requests. A fresh request
// takes focus before a prompt installs its own input inside this scope.
fn modal_host(
    id: uuid::Uuid,
    dismiss: impl Fn() + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let scope = window.use_keyed_state("script-modal-focus", cx, |window, cx| {
        let previous = window.focused(cx);
        let focus = cx.focus_handle();
        cx.on_release_in(window, move |focus: &mut FocusHandle, window, cx| {
            if let Some(previous) = &previous {
                if previous.is_rendered(window)
                    && (focus.is_focused(window) || focus.contains_focused(window, cx)
                        || window.focused(cx).is_none_or(|current| !current.is_rendered(window)))
                {
                    previous.focus(window, cx);
                }
            }
        }).detach();
        focus
    });
    let focus = scope.read(cx).clone();
    window.use_keyed_state(SharedString::from(format!("script-focus-{id}")), cx, |window, cx| {
        focus.focus(window, cx);
    });
    div()
        .id("script-dialog-host")
        .absolute()
        .inset_0()
        .occlude()
        .track_focus(&focus)
        .on_action(move |_: &super::DismissOverlayAction, _, cx| {
            cx.stop_propagation();
            dismiss();
        })
}

fn script_text_input(
    input: &Entity<InputState>,
    ui: &UiTokens,
    window: &Window,
    cx: &App,
) -> Div {
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    div()
        .w_full()
        .h(px(36.0))
        .px(px(12.0))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(if focused { ui.ring } else { ui.input })
        .bg(ui.background)
        .when(focused, |el| {
            el.shadow(vec![
                BoxShadow::new(px(0.0), px(0.0), ui.ring.alpha(0.30)).spread_radius(px(2.0)),
            ])
        })
        .flex()
        .flex_row()
        .items_center()
        .text_size(px(13.0))
        .text_color(ui.foreground)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    Input::new(input)
                        .appearance(false)
                        .h_full()
                        .p_0()
                        .text_size(px(13.0)),
                ),
        )
}

fn script_actions(messages: Messages, cancel: NcButton, submit: NcButton) -> Div {
    div()
        .flex()
        .gap(px(8.0))
        .child(
            cancel
                .variant(NcButtonVariant::Outline)
                .label(messages.text("common.cancel")),
        )
        .child(submit.label(messages.text("scripts.dialog.ok")))
}

#[derive(Default)]
pub(super) struct ScriptDialogs {
    prompts: VecDeque<ScriptTextPrompt>,
    dialogs: VecDeque<ScriptDialogRequest>,
}

impl Drop for ScriptDialogs {
    fn drop(&mut self) {
        for prompt in &self.prompts {
            prompt.response.close();
        }
        for dialog in &self.dialogs {
            dialog.response.close();
        }
    }
}

impl ScriptDialogs {
    pub fn connect(cx: &mut Context<NetcattyShell>) -> Arc<ScriptRunner> {
        let (prompt_tx, prompt_rx) = async_channel::bounded::<ScriptTextPrompt>(32);
        let (dialog_tx, dialog_rx) = async_channel::bounded::<ScriptDialogRequest>(32);
        cx.spawn(async move |this, cx| {
            while let Ok(prompt) = prompt_rx.recv().await {
                let result = this.update(cx, |shell, cx| {
                    let closed = prompt.response.clone();
                    let id = prompt.id;
                    shell.script_dialogs.prompts.push_back(prompt);
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        closed.closed().await;
                        let _ = this.update(cx, |shell, cx| {
                            shell
                                .script_dialogs
                                .prompts
                                .retain(|request| request.id != id);
                            cx.notify();
                        });
                    })
                    .detach();
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(dialog) = dialog_rx.recv().await {
                let result = this.update(cx, |shell, cx| {
                    let closed = dialog.response.clone();
                    let id = dialog.id;
                    shell.script_dialogs.dialogs.push_back(dialog);
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        closed.closed().await;
                        let _ = this.update(cx, |shell, cx| {
                            shell
                                .script_dialogs
                                .dialogs
                                .retain(|request| request.id != id);
                            cx.notify();
                        });
                    })
                    .detach();
                });
                if result.is_err() {
                    break;
                }
            }
        })
        .detach();
        Arc::new(
            ScriptRunner::default()
                .with_prompts(prompt_tx)
                .with_dialogs(dialog_tx),
        )
    }

    pub fn render(&self, ui: UiTokens, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        if let Some(req) = self.dialogs.iter().find(|d| !d.response.is_closed()) {
            return Some(self.render_dialog_request(req, ui, window, cx));
        }
        let request = self.prompts.iter().find(|p| !p.response.is_closed())?;
        let escape = request.response.clone();
        let host = modal_host(request.id, move || { let _ = escape.try_send(None); }, window, cx);
        let input = window.use_keyed_state(
            SharedString::from(format!("script-text-{}", request.id)),
            cx,
            |window, cx| {
                let mut state = InputState::new(window, cx).masked(request.sensitive);
                state.set_value(request.default_value.clone(), window, cx);
                state.focus_handle(cx).focus(window, cx);
                state
            },
        );
        let reply = request.response.clone();
        let field = input.clone();
        let accept = move |cx: &mut App| {
            let _ = reply.try_send(Some(field.read(cx).value().to_string()));
        };
        let cancel = request.response.clone();
        let close = cancel.clone();
        let enter = accept.clone();
        let messages = Messages::current(cx);
        Some(
            host
                .capture_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "enter" {
                        window.prevent_default();
                        cx.stop_propagation();
                        enter(cx);
                    }
                })
                .child(
                    NcDialog::new("script-prompt", messages.text("scripts.dialog.title"), &ui)
                        .on_dismiss(move |_, _| {
                            let _ = close.try_send(None);
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(request.message.clone())
                                .child(
                                    div()
                                        .debug_selector(|| "script-prompt-input".into())
                                        .child(script_text_input(&input, &ui, window, cx)),
                                ),
                        )
                        .footer(script_actions(
                            messages,
                            NcButton::new("script-prompt-cancel", &ui).on_click(move |_, _, _| {
                                let _ = cancel.try_send(None);
                            }),
                            NcButton::new("script-prompt-submit", &ui)
                                .on_click(move |_, _, cx| accept(cx)),
                        )),
                )
                .into_any_element(),
        )
    }

    fn render_dialog_request(
        &self,
        request: &ScriptDialogRequest,
        ui: UiTokens,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let messages = Messages::current(cx);
        let cancel_reply = request.response.clone();
        let dismiss_reply = request.response.clone();
        let escape = request.response.clone();
        let host = modal_host(request.id, move || {
            let _ = escape.try_send(ScriptDialogReply::Cancelled);
        }, window, cx);
        match &request.kind {
            ScriptDialogKind::Alert => {
                let ok_reply = request.response.clone();
                host
                    .child(
                        NcDialog::new("script-alert", messages.text("scripts.dialog.title"), &ui)
                            .on_dismiss(move |_, _| {
                                let _ = dismiss_reply.try_send(ScriptDialogReply::Cancelled);
                            })
                            .child(div().child(request.message.clone()))
                            .footer(
                                div().flex().justify_end().child(
                                    NcButton::new("script-alert-ok", &ui)
                                        .label(messages.text("scripts.dialog.ok"))
                                        .on_click(move |_, _, _| {
                                            let _ = ok_reply.try_send(
                                                ScriptDialogReply::Submitted(serde_json::Value::Null),
                                            );
                                        }),
                                ),
                            ),
                    )
                    .into_any_element()
            }
            ScriptDialogKind::Confirm => {
                let ok_reply = request.response.clone();
                host
                    .child(
                        NcDialog::new("script-confirm", messages.text("scripts.dialog.title"), &ui)
                            .on_dismiss(move |_, _| {
                                let _ = dismiss_reply.try_send(ScriptDialogReply::Cancelled);
                            })
                            .child(div().child(request.message.clone()))
                            .footer(script_actions(
                                messages,
                                NcButton::new("script-confirm-cancel", &ui).on_click(
                                    move |_, _, _| {
                                        let _ = cancel_reply.try_send(ScriptDialogReply::Submitted(
                                            serde_json::Value::Bool(false),
                                        ));
                                    },
                                ),
                                NcButton::new("script-confirm-ok", &ui).on_click(move |_, _, _| {
                                    let _ = ok_reply.try_send(ScriptDialogReply::Submitted(
                                        serde_json::Value::Bool(true),
                                    ));
                                }),
                            )),
                    )
                    .into_any_element()
            }
            ScriptDialogKind::Prompt {
                default_value,
                sensitive,
            } => {
                let def = default_value.clone();
                let sens = *sensitive;
                let input = window.use_keyed_state(
                    SharedString::from(format!("script-dlg-prompt-{}", request.id)),
                    cx,
                    |window, cx| {
                        let mut state = InputState::new(window, cx).masked(sens);
                        state.set_value(def, window, cx);
                        state.focus_handle(cx).focus(window, cx);
                        state
                    },
                );
                let ok_reply = request.response.clone();
                let field = input.clone();
                let accept = move |cx: &mut App| {
                    let _ = ok_reply.try_send(ScriptDialogReply::Submitted(
                        serde_json::Value::String(field.read(cx).value().to_string()),
                    ));
                };
                let enter = accept.clone();
                host
                    .capture_key_down(move |ev, window, cx| {
                        if ev.keystroke.key == "enter" {
                            window.prevent_default();
                            cx.stop_propagation();
                            enter(cx);
                        }
                    })
                    .child(
                        NcDialog::new("script-prompt", messages.text("scripts.dialog.title"), &ui)
                            .on_dismiss(move |_, _| {
                                let _ = dismiss_reply.try_send(ScriptDialogReply::Cancelled);
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(request.message.clone())
                                    .child(
                                        div()
                                            .debug_selector(|| "script-prompt-input".into())
                                            .child(script_text_input(&input, &ui, window, cx)),
                                    ),
                            )
                            .footer(script_actions(
                                messages,
                                NcButton::new("script-prompt-cancel", &ui).on_click(
                                    move |_, _, _| {
                                        let _ = cancel_reply.try_send(ScriptDialogReply::Cancelled);
                                    },
                                ),
                                NcButton::new("script-prompt-submit", &ui)
                                    .on_click(move |_, _, cx| accept(cx)),
                            )),
                    )
                    .into_any_element()
            }
            ScriptDialogKind::Form { fields, labels } => {
                form::render(host, request, fields, labels, ui, window, cx)
            }
            ScriptDialogKind::WaitForTimeout { .. } => {
                let retry_reply = request.response.clone();
                let cont_reply = request.response.clone();
                let abort_reply = request.response.clone();
                host
                    .child(
                        NcDialog::new(
                            "script-wait-timeout",
                            messages.text("scripts.dialog.waitForTimeoutTitle"),
                            &ui,
                        )
                        .on_dismiss(move |_, _| {
                            let _ = dismiss_reply.try_send(ScriptDialogReply::Cancelled);
                        })
                        .child(div().child(request.message.clone()))
                        .footer(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(
                                    NcButton::new("script-timeout-abort", &ui)
                                        .variant(NcButtonVariant::Outline)
                                        .label(messages.text("scripts.dialog.abort"))
                                        .on_click(move |_, _, _| {
                                            let _ = abort_reply.try_send(
                                                ScriptDialogReply::Submitted(
                                                    serde_json::Value::String("abort".into()),
                                                ),
                                            );
                                        }),
                                )
                                .child(
                                    NcButton::new("script-timeout-continue", &ui)
                                        .variant(NcButtonVariant::Secondary)
                                        .label(messages.text("scripts.dialog.skip"))
                                        .on_click(move |_, _, _| {
                                            let _ = cont_reply.try_send(
                                                ScriptDialogReply::Submitted(
                                                    serde_json::Value::String("skip".into()),
                                                ),
                                            );
                                        }),
                                )
                                .child(
                                    NcButton::new("script-timeout-retry", &ui)
                                        .label(messages.text("scripts.dialog.retry"))
                                        .on_click(move |_, _, _| {
                                            let _ = retry_reply.try_send(
                                                ScriptDialogReply::Submitted(
                                                    serde_json::Value::String("retry".into()),
                                                ),
                                            );
                                        }),
                                ),
                        ),
                    )
                    .into_any_element()
            }
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn script_dialog_hidden_values_do_not_block_or_leak_into_submission() {
        use serde_json::json;
        let profile = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(profile.path());
        let fields = netcatty_domain::script_form::parse_fields(&json!([
            {"name":"target","type":"radio","options":["local","remote"]},
            {"name":"port","type":"number","min":1,"max":65535,"visibleWhen":{"field":"target","equals":"remote"}}
        ])).unwrap();
        let (response, result) = async_channel::bounded(1);
        ui.update(|w,cx| {
            shell.update(cx,|s,cx| {
                s.script_dialogs.dialogs.push_back(ScriptDialogRequest {
                    id: uuid::Uuid::new_v4(), run_id: "visibility".into(),
                    kind: ScriptDialogKind::Form{fields,labels:Default::default()},
                    message:"Deploy".into(), response,
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("script-form-input-port").is_none());
        click(&mut ui,"script-form-radio-target-remote");
        assert!(ui.debug_bounds("script-form-input-port").is_some());
        click(&mut ui,"script-form-submit");
        assert!(result.try_recv().is_err());
        assert!(ui.debug_bounds("script-form-error-port").is_some());
        click(&mut ui,"script-form-radio-target-local");
        assert!(ui.debug_bounds("script-form-error-port").is_none());
        click(&mut ui,"script-form-submit");
        assert_eq!(result.try_recv().unwrap(),ScriptDialogReply::Submitted(json!({"target":"local"})));
    }

    #[::core::prelude::v1::test]
    fn script_form_errors_belong_to_the_last_submission_and_clear_individually() {
        use serde_json::json;
        let profile = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(profile.path());
        let fields = netcatty_domain::script_form::parse_fields(&json!([
            {"name":"mode","type":"select","options":[{"value":"ssh","description":"Remote shell"}]},
            {"name":"port","type":"number","min":10},
            {"name":"extra","type":"number","visibleWhen":{"field":"port","truthy":true}}
        ])).unwrap();
        let (response, result) = async_channel::bounded(1);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.script_dialogs.dialogs.push_back(ScriptDialogRequest {
                    id: uuid::Uuid::new_v4(),
                    run_id: "form-errors".into(),
                    kind: ScriptDialogKind::Form { fields, labels: Default::default() },
                    message: "Deploy".into(),
                    response,
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("script-form-selected-description-mode").is_some());
        click(&mut ui, "script-form-submit");
        assert!(ui.debug_bounds("script-form-error-port").is_some());
        click(&mut ui, "script-form-input-port");
        ui.simulate_input("1");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("script-form-input-extra").is_some());
        assert!(ui.debug_bounds("script-form-error-port").is_none());
        assert!(ui.debug_bounds("script-form-error-extra").is_none());
        click(&mut ui, "script-form-submit");
        assert!(ui.debug_bounds("script-form-error-port").is_some());
        assert!(ui.debug_bounds("script-form-error-extra").is_some());
        click(&mut ui, "script-form-input-extra");
        ui.simulate_input("3");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("script-form-error-port").is_some());
        assert!(ui.debug_bounds("script-form-error-extra").is_none());
        assert!(result.try_recv().is_err());
    }

    #[::core::prelude::v1::test]
    fn script_dialog_actions_keep_layout_and_replies() {
        use ScriptDialogKind::*;
        use ScriptDialogReply::*;
        use serde_json::json;
        for language in ["en", "zh-CN"] {
            let profile = tempfile::tempdir().unwrap();
            crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(profile.path().into())
                .unwrap()
                .update_settings(|s| s.ui_language = language.into())
                .unwrap();
            let (mut app, shell, mut ui) = window(profile.path());
            let previous = ui.update(|w, cx| {
                crate::shell::bind_global_keybindings(cx);
                w.focused(cx).unwrap()
            });
            let messages = ui.update(|_, cx| Messages::current(cx));
            assert_eq!(messages.locale(), language);
            for (selector, expected) in [
                ("script-timeout-abort", "abort"),
                ("script-timeout-continue", "skip"),
                ("script-timeout-retry", "retry"),
            ] {
                let (response, result) = async_channel::bounded(1);
                ui.update(|w, cx| {
                    shell.update(cx, |s, cx| {
                        s.script_dialogs.dialogs.push_back(ScriptDialogRequest {
                            id: uuid::Uuid::new_v4(),
                            run_id: "timeout-fixture".into(),
                            kind: WaitForTimeout { pattern: "shell prompt".into(), timeout_ms: 30000 },
                            message: "Timed out waiting for the shell prompt".into(),
                            response,
                        });
                        cx.notify();
                    });
                    w.render_frame(cx);
                });
                click(&mut ui, selector);
                assert!(matches!(result.try_recv(), Ok(Submitted(v)) if v == expected));
                drop(result);
                ui.run_until_parked();
            }
            for (kind, cancel, submit, expected) in [
                (
                    Confirm,
                    "script-confirm-cancel",
                    "script-confirm-ok",
                    json!(true),
                ),
                (
                    Prompt {
                        default_value: String::new(),
                        sensitive: false,
                    },
                    "script-prompt-cancel",
                    "script-prompt-submit",
                    json!("sample"),
                ),
                (
                    Form {
                        labels: Default::default(),
                        fields: netcatty_domain::script_form::parse_fields(&json!([
                            {"type":"number", "name":"city", "defaultValue":12}
                        ])).unwrap(),
                    },
                    "script-form-cancel",
                    "script-form-submit",
                    json!({"city":12.0}),
                ),
            ] {
                let actions = match kind {
                    Confirm => vec!["escape", cancel, submit, "close", "backdrop", "escape"],
                    Prompt { .. } => vec![cancel, submit, "enter"],
                    _ => vec![cancel, submit],
                };
                for action in actions {
                    let prompt = matches!(kind, Prompt { .. });
                    let (response, result) = async_channel::bounded(1);
                    ui.update(|w, cx| {
                        shell.update(cx, |s, cx| {
                            s.script_dialogs.dialogs.push_back(ScriptDialogRequest {
                                id: uuid::Uuid::new_v4(),
                                run_id: "fixture".into(),
                                kind: kind.clone(),
                                message: "Example".into(),
                                response,
                            });
                            cx.notify();
                        });
                        w.render_frame(cx);
                    });
                    let left = ui.debug_bounds(cancel).unwrap();
                    let right = ui.debug_bounds(submit).unwrap();
                    println!(
                        "{language} {action} {} {left:?} {} {right:?}",
                        messages.text("common.cancel"),
                        messages.text("scripts.dialog.ok")
                    );
                    assert_eq!(left.right() + px(8.), right.left());
                    assert_eq!(left.center().y, right.center().y);
                    if matches!(kind, Form { .. }) {
                        let scroll = ui.debug_bounds("script-form-scroll").unwrap();
                        let field = ui.debug_bounds("script-form-input-city").unwrap();
                        assert!(field.left() - scroll.left() >= px(4.0), "{field:?} inside {scroll:?}");
                        assert!(scroll.right() - field.right() >= px(4.0), "{field:?} inside {scroll:?}");
                        assert!(field.top() - scroll.top() >= px(4.0), "{field:?} inside {scroll:?}");
                        assert!(scroll.bottom() - field.bottom() >= px(4.0), "{field:?} inside {scroll:?}");
                    }
                    if prompt {
                        ui.simulate_input("sample");
                    }
                    match action {
                        "enter" | "escape" => ui.simulate_keystrokes(action),
                        "close" => {
                            let card = ui.debug_bounds("script-confirm").unwrap();
                            ui.simulate_click(
                                point(card.right() - px(34.), card.top() + px(30.)),
                                Modifiers::default(),
                            );
                        }
                        "backdrop" => ui.simulate_click(point(px(8.), px(8.)), Modifiers::default()),
                        _ => click(&mut ui, action),
                    }
                    let reply = match action {
                        "script-confirm-cancel" => Submitted(json!(false)),
                        _ if action == submit || action == "enter" => Submitted(expected.clone()),
                        _ => Cancelled,
                    };
                    assert_eq!(result.try_recv().unwrap(), reply, "{language} {action}");
                    if matches!(kind, Confirm) && action == "escape" {
                        drop(result);
                        ui.update(|w, cx| {
                            shell.update(cx, |_, cx| cx.notify());
                            w.render_frame(cx);
                        });
                        ui.run_until_parked();
                        assert!(ui.update(|w, _| previous.is_focused(w)), "{language} {action}");
                    }
                }
            }
            app.quit();
        }
    }

    #[::core::prelude::v1::test]
    fn prompted_script_accepts_the_typed_value_or_cancels() {
        let storage =
            std::env::temp_dir().join(format!("netcatty-script-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&storage).unwrap();
        let (mut app, shell, mut ui) = window(&storage);
        for accept in [true, false] {
            let (response, result) = async_channel::bounded(1);
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.script_dialogs.prompts.retain(|p| !p.response.is_closed());
                    s.script_dialogs.prompts.push_back(ScriptTextPrompt {
                        id: uuid::Uuid::new_v4(),
                        message: "Enter sensitive value".into(),
                        default_value: String::new(),
                        sensitive: true,
                        response,
                    });
                    cx.notify();
                });
                w.render_frame(cx);
            });
            assert!(ui.debug_bounds("script-prompt-input").is_some());
            ui.simulate_input("test value");
            if accept {
                click(&mut ui, "script-prompt-submit");
                assert_eq!(result.try_recv().unwrap().as_deref(), Some("test value"));
            } else {
                click(&mut ui, "script-prompt-cancel");
                assert_eq!(result.try_recv().unwrap(), None);
            }
        }
        app.quit();
        std::fs::remove_dir_all(storage).unwrap();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod dismiss_tests;
