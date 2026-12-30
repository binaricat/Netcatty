use super::*;
use netcatty_domain::script_form::{evaluate, Choice, FormLabels, Issue, ScriptFormField};

fn error_label(m: Messages, issue: &Issue) -> String {
    match issue {
        Issue::Required => m.text("scripts.dialog.required").into(),
        Issue::Number => m.text("scripts.dialog.numberInvalid").into(),
        Issue::Min(v) => m.format("scripts.dialog.numberMin", &[("min", &v.to_string())]),
        Issue::Max(v) => m.format("scripts.dialog.numberMax", &[("max", &v.to_string())]),
        Issue::Step(v) => m.format("scripts.dialog.numberStep", &[("step", &v.to_string())]),
    }
}

pub(super) fn render(
    host: Stateful<Div>,
    request: &ScriptDialogRequest,
    fields: &[ScriptFormField],
    labels: &FormLabels,
    ui: UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let messages = Messages::current(cx);
    let cancel_reply = request.response.clone();
    let dismiss_reply = request.response.clone();
    let rejected = window.use_keyed_state(
        SharedString::from(format!("script-form-rejected-{}", request.id)),
        cx,
        |_, _| serde_json::Map::<String, serde_json::Value>::new(),
    );
    enum FormFieldControl {
        Text(Entity<InputState>),
        Textarea(Entity<gpui_kit::component::input::TextareaState>),
        Checkbox(Entity<bool>),
        Select {
            selected: Entity<String>,
            open: Entity<bool>,
            options: Vec<Choice>,
        },
    }

    let mut field_controls: Vec<(String, String, FormFieldControl)> = Vec::new();
    for f in fields {
        let def = f
            .default_value
            .as_str()
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                if f.default_value.is_null() {
                    String::new()
                } else {
                    f.default_value.to_string()
                }
            });
        let label = if f.label.is_empty() {
            f.name.clone()
        } else {
            f.label.clone()
        };
        let control = match f.field_type.as_str() {
            "checkbox" => {
                let initial = f
                    .default_value
                    .as_bool()
                    .unwrap_or_else(|| def.eq_ignore_ascii_case("true") || def == "1");
                let state = window.use_keyed_state(
                    SharedString::from(format!("script-dlg-form-chk-{}-{}", request.id, f.name)),
                    cx,
                    |_, _| initial,
                );
                FormFieldControl::Checkbox(state)
            }
            "select" | "radio" => {
                let initial = def;
                let selected = window.use_keyed_state(
                    SharedString::from(format!("script-dlg-form-sel-{}-{}", request.id, f.name)),
                    cx,
                    |_, _| initial,
                );
                let open = window.use_keyed_state(
                    SharedString::from(format!(
                        "script-dlg-form-sel-open-{}-{}",
                        request.id, f.name
                    )),
                    cx,
                    |_, _| false,
                );
                FormFieldControl::Select {
                    selected,
                    open,
                    options: f.options.clone(),
                }
            }
            "textarea" => {
                let input = window.use_keyed_state(
                    SharedString::from(format!("script-dlg-form-ta-{}-{}", request.id, f.name)),
                    cx,
                    |window, cx| {
                        let mut state = gpui_kit::component::input::TextareaState::new(window, cx)
                            .placeholder(f.placeholder.clone());
                        state.set_value(def, window, cx);
                        state
                    },
                );
                FormFieldControl::Textarea(input)
            }
            _ => {
                let input = window.use_keyed_state(
                    SharedString::from(format!("script-dlg-form-{}-{}", request.id, f.name)),
                    cx,
                    |window, cx| {
                        let mut state =
                            InputState::new(window, cx).placeholder(f.placeholder.clone());
                        state.set_value(def, window, cx);
                        state
                    },
                );
                FormFieldControl::Text(input)
            }
        };
        field_controls.push((f.name.clone(), label, control));
    }

    let ok_reply = request.response.clone();
    let controls = Arc::new(field_controls);
    let values = |controls: &[(String, String, FormFieldControl)], cx: &App| {
        controls
            .iter()
            .map(|(name, _, ctrl)| {
                let v = match ctrl {
                    FormFieldControl::Text(e) => {
                        serde_json::Value::String(e.read(cx).value().to_string())
                    }
                    FormFieldControl::Textarea(e) => {
                        serde_json::Value::String(e.read(cx).value().to_string())
                    }
                    FormFieldControl::Checkbox(e) => serde_json::Value::Bool(*e.read(cx)),
                    FormFieldControl::Select { selected, .. } => {
                        serde_json::Value::String(selected.read(cx).clone())
                    }
                };
                (name.clone(), v)
            })
            .collect::<serde_json::Map<_, _>>()
    };
    let raw = values(&controls, cx);
    let evaluated = evaluate(fields, &raw);
    // Only a submit creates errors. Editing a field clears its own message,
    // even if the next draft is invalid. Revealing another field adds none.
    if rejected.read(cx).iter().any(|(key, old)| raw.get(key) != Some(old)) {
        rejected.update(cx, |previous, _| {
            previous.retain(|key, old| raw.get(key) == Some(&*old));
        });
    }
    let _subscriptions = window.use_keyed_state(
        SharedString::from(format!("script-form-observe-{}", request.id)),
        cx,
        |window, cx| {
            controls
                .iter()
                .map(|(_, _, c)| match c {
                    FormFieldControl::Text(e) => window.observe(e, cx, |_, w, _| w.refresh()),
                    FormFieldControl::Textarea(e) => window.observe(e, cx, |_, w, _| w.refresh()),
                    FormFieldControl::Checkbox(e) => window.observe(e, cx, |_, w, _| w.refresh()),
                    FormFieldControl::Select { selected, .. } => {
                        window.observe(selected, cx, |_, w, _| w.refresh())
                    }
                })
                .collect::<Vec<_>>()
        },
    );
    let mut body = div()
        .id(SharedString::from(format!(
            "script-form-scroll-{}",
            request.id
        )))
        .debug_selector(|| "script-form-scroll".into())
        .max_h(relative(0.65))
        .overflow_y_scroll()
        .pl(px(4.0))
        .pr(px(12.0))
        .py(px(4.0))
        .flex()
        .flex_col()
        .gap(px(10.0));
    if !request.message.is_empty() {
        body = body.child(
            div()
                .text_size(px(12.0))
                .text_color(ui.muted_foreground)
                .child(request.message.clone()),
        );
    }
    for ((name, label, control), field) in controls.iter().zip(fields) {
        if !evaluated.visible.contains(name) {
            continue;
        }
        let row = match control {
            FormFieldControl::Checkbox(state) => {
                let checked = *state.read(cx);
                let st = state.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        netcatty_ui::controls::NcCheckbox::new(
                            SharedString::from(format!("script-form-chk-{name}")),
                            checked,
                            &ui,
                        )
                        .on_change(move |next, _, cx| {
                            st.update(cx, |v, cx| {
                                *v = next;
                                cx.notify();
                            });
                        }),
                    )
                    .child(div().text_size(px(13.0)).child(label.clone()))
            }
            FormFieldControl::Select {
                selected, options, ..
            } if field.field_type == "radio" => {
                let mut group = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_size(px(12.)).child(label.clone()));
                for option in options {
                    let choice = option.value.clone();
                    let checked = selected.read(cx) == &choice;
                    let target = selected.clone();
                    let id = SharedString::from(format!("script-form-radio-{name}-{choice}"));
                    let row = div()
                        .id(id.clone())
                        .debug_selector(move || id.to_string())
                        .flex()
                        .gap(px(8.))
                        .items_center()
                        .text_size(px(13.))
                        .child(
                            div()
                                .size(px(14.))
                                .rounded_full()
                                .border_1()
                                .border_color(if checked {
                                    ui.primary
                                } else {
                                    ui.muted_foreground
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |d| {
                                    d.child(div().size(px(8.)).rounded_full().bg(ui.primary))
                                }),
                        )
                        .child(option.label.clone())
                        .when(!option.description.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_color(ui.muted_foreground)
                                    .child(option.description.clone()),
                            )
                        })
                        .when(option.disabled, |d| d.opacity(0.5))
                        .when(!option.disabled, |d| {
                            d.cursor_pointer().on_click(move |_, _, cx| {
                                target.update(cx, |v, cx| {
                                    *v = choice.clone();
                                    cx.notify();
                                })
                            })
                        });
                    group = group.child(row);
                }
                group
            }
            FormFieldControl::Select {
                selected,
                open,
                options,
            } => {
                let cur = selected.read(cx).clone();
                let choice = options.iter().find(|option| option.value == cur);
                let description = choice.filter(|o| !o.description.is_empty());
                let is_open = *open.read(cx);
                let open_toggle = open.clone();
                let sel = selected.clone();
                let op = open.clone();
                let popover = is_open.then(|| {
                    let opts: Vec<netcatty_ui::controls::NcSelectOption> = options
                        .iter()
                        .map(|o| {
                            let opt = netcatty_ui::controls::NcSelectOption::new(
                                o.value.clone(),
                                o.label.clone(),
                            )
                            .disabled(o.disabled);
                            if o.description.is_empty() {
                                opt
                            } else {
                                opt.description(o.description.clone())
                            }
                        })
                        .collect();
                    netcatty_ui::controls::NcSelectPopover::new(
                        SharedString::from(format!("script-form-sel-pop-{name}")),
                        opts,
                        &ui,
                    )
                    .selected(cur.clone())
                    .on_select(move |chosen, _, cx| {
                        let chosen = chosen.to_string();
                        sel.update(cx, |v, cx| {
                            *v = chosen;
                            cx.notify();
                        });
                        op.update(cx, |v, cx| {
                            *v = false;
                            cx.notify();
                        });
                    })
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().text_size(px(12.0)).child(label.clone()))
                    .child(
                        netcatty_ui::controls::NcSelectTrigger::new(
                            SharedString::from(format!("script-form-sel-{name}")),
                            choice.map(|o| o.label.clone()).unwrap_or(cur),
                            &ui,
                        )
                        .open(is_open)
                        .on_click(move |_, _, cx| {
                            open_toggle.update(cx, |v, cx| {
                                *v = !*v;
                                cx.notify();
                            });
                        })
                        .with_popover(popover),
                    )
                    .when_some(description, |row, option| {
                        let id = format!("script-form-selected-description-{name}");
                        row.child(
                            div()
                                .debug_selector(move || id.clone())
                                .text_size(px(12.))
                                .text_color(ui.muted_foreground)
                                .child(option.description.clone()),
                        )
                    })
            }
            FormFieldControl::Textarea(input) => div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(px(12.0)).child(label.clone()))
                .child(netcatty_forms::NcMultilineTextarea::new(input, &ui).min_h(72.0)),
            FormFieldControl::Text(input) => {
                let field_name = name.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().text_size(px(12.0)).child(label.clone()))
                    .child(
                        div()
                            .debug_selector(move || format!("script-form-input-{field_name}"))
                            .child(script_text_input(input, &ui, window, cx)),
                    )
            }
        };
        body = body.child(row.flex_shrink_0());
        if !field.description.is_empty() {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child(field.description.clone()),
            );
        }
        if let Some(error) = evaluated.errors.get(name).filter(|_| rejected.read(cx).contains_key(name)) {
            let id = format!("script-form-error-{name}");
            body = body.child(
                div()
                    .debug_selector(move || id.clone())
                    .text_size(px(12.))
                    .text_color(ui.destructive)
                    .child(error_label(messages, error)),
            );
        }
    }
    host
        .child(
            NcDialog::new(
                "script-form",
                if labels.title.is_empty() {
                    messages.text("scripts.dialog.title").to_string()
                } else {
                    labels.title.clone()
                },
                &ui,
            )
            .max_height_fraction(0.85)
            .on_dismiss(move |_, _| {
                let _ = dismiss_reply.try_send(ScriptDialogReply::Cancelled);
            })
            .child(body)
            .footer(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        NcButton::new("script-form-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .label(if labels.cancel.is_empty() {
                                messages.text("common.cancel").to_string()
                            } else {
                                labels.cancel.clone()
                            })
                            .on_click(move |_, _, _| {
                                let _ = cancel_reply.try_send(ScriptDialogReply::Cancelled);
                            }),
                    )
                    .child(
                        NcButton::new("script-form-submit", &ui)
                            .label(if labels.submit.is_empty() {
                                messages.text("scripts.dialog.ok").to_string()
                            } else {
                                labels.submit.clone()
                            })
                            .on_click({
                                let fields = fields.to_vec();
                                move |_, window, cx| {
                                    let mut raw = values(&controls, cx);
                                    let state = evaluate(&fields, &raw);
                                    if !state.errors.is_empty() {
                                        raw.retain(|name, _| state.errors.contains_key(name));
                                        rejected.update(cx, |value, cx| {
                                            *value = raw;
                                            cx.notify();
                                        });
                                        window.refresh();
                                        return;
                                    }
                                    let _ = ok_reply.try_send(ScriptDialogReply::Submitted(
                                        serde_json::Value::Object(state.values),
                                    ));
                                }
                            }),
                    ),
            ),
        )
        .into_any_element()
}
