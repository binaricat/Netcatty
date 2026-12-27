//! Render host-owned plugin permission & interaction dialogs.

use super::super::*;
use super::permission_copy::{
    allow_for_session_label, generic_ask_copy, scope_heading, sync_prompt_title,
};
use crate::chrome::i18n::Messages;
use crate::chrome::plugins::{
    contribution_hosts::MAX_HOST_ACTION_SELECTION, Z_HOST_SECURITY_DIALOG,
};
use crate::runtime::plugin_host_views as views;
use netcatty_forms::{NcInput, NcMultilineTextarea};
use netcatty_transport::plugin_host::MAX_SELECTION_TEXT_BYTES;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant, NcDialog, NcSelectPopover};

impl NetcattyShell {
    pub(in crate::shell) fn render_plugin_prompt(
        &mut self,
        tokens: &crate::theme::NetcattyTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let locked = self.plugin_access_locked(cx);
        self.plugin_prompts.retain(|p| {
            if locked || p.is_cancelled() {
                p.release_fields(window, cx);
                return false;
            }
            true
        });
        // A queued request should not allocate a large text editor until it is visible.
        let pending = self.plugin_prompts.front_mut()?;
        if !pending.request.ask
            && pending.request.method == "clipboard.writeText"
            && pending.preview.is_none()
        {
            let text = pending.request.args[0].as_str()?;
            pending.preview = Some(ClipboardPreview::new(text.to_owned(), window, cx));
        }
        // Focus the dialog cleanly once while the window is active; never steal focus
        // when the window is blurred or after the user moves focus inside the dialog.
        if pending.needs_initial_focus && window.is_window_active() {
            pending.needs_initial_focus = false;
            if !pending.request.ask && pending.request.method == "ui.confirm" {
                pending.return_workbench =
                    views::focused_workbench(&pending.request.plugin_id, window, cx);
            }
            if let Some(input) = &pending.input {
                input.focus_handle(cx).focus(window, cx);
            } else if let Some(draft) = &pending.draft_field {
                draft.focus_handle(cx).focus(window, cx);
            } else {
                pending.close_focus.focus(window, cx);
            }
        }
        let prompt = self.plugin_prompts.front()?;
        let id = prompt.id;
        let request = &prompt.request;
        let a = &request.args;
        let t = crate::ui_bridge::to_ui_tokens(&tokens.security_surface());
        let cancel = cx.listener(move |shell, _, window, cx| {
            shell.respond_plugin_prompt(id, false, window, cx)
        });
        let terminal_share = matches!(
            request.method,
            "terminals.shareSelection" | "terminals.readSelection"
        );
        let terminal_draft = request.method == "terminals.proposeInput";
        let authenticating = request.permission == "provider.authentication" && !request.ask;
        // A rapid second click can land on a newly displayed request at the
        // same position. Every approval, including a session grant, needs
        // its own click. Keyboard activation reports a click count of one.
        let accept = cx.listener(move |shell, event: &gpui_kit::ClickEvent, window, cx| {
            if event.click_count() <= 1 {
                shell.respond_plugin_prompt(id, true, window, cx);
            }
        });
        let allow_session_btn = request.ask && request.allow_session_scope
            && request.method != "network.stream.connectViaHost";
        let accept_session = cx.listener(move |shell, event: &gpui_kit::ClickEvent, window, cx| {
            if event.click_count() <= 1 {
                shell.respond_plugin_prompt_with_scope(id, true, true, window, cx);
            }
        });
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(t.foreground);
        let m = Messages::current(cx);
        if authenticating {
            if let Some(message) = a[2]["message"].as_str() {
                body = body.child(message.to_owned());
            }
            if request.method == "ui.openExternalUrl" && a[2]["kind"] == "deviceCode" {
                let code = a[2]["userCode"].as_str()?;
                let copy = m.text("plugins.interaction.copy");
                body = body
                    .child(m.text("plugins.authentication.deviceCode"))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(code.to_owned()),
                    )
                    .when(valid_caption(&a[2]["userCode"], 256), |body| {
                        body.child(
                            NcButton::new("plugin-copy-device-code", &t)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Sm)
                                .label(copy.to_owned())
                                .accessibility_label(copy.to_owned())
                                .on_click(cx.listener(
                                    move |shell, event: &gpui_kit::ClickEvent, _, cx| {
                                        if event.click_count() <= 1 {
                                            shell.copy_device_code(id, cx);
                                        }
                                    },
                                )),
                        )
                    });
            }
        }
        let host_label;
        let mut label = m.text("common.continue");
        let mut cancel_label = m.text("common.cancel");
        let mut enabled = true;
        let mut danger = false;
        let title = if terminal_share {
            let target = prompt.terminal_target.as_ref()?;
            body = body
                .child(m.text("plugins.interaction.terminalDisclosure"))
                .child(format!(
                    "{}: {} ({})",
                    m.text("plugins.interaction.terminalTarget"),
                    target.label,
                    target.session_id
                ));
            if let Some(preview) = &prompt.preview {
                label = m.text("plugins.interaction.share");
                let escaped = serde_json::to_string(&preview.text).unwrap_or_default();
                body = body
                    .child(
                        div()
                            .debug_selector(|| "plugin-terminal-selection-preview".to_owned())
                            .child(
                                NcMultilineTextarea::new(&preview.field, &t)
                                    .readonly(true)
                                    .aria_label(m.text("plugins.interaction.preview"))
                                    .h(140.)
                                    .monospace(true)
                                    .font_size(12.),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "plugin-terminal-exact-text".to_owned())
                            .p(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(t.border)
                            .text_size(px(11.5))
                            .text_color(t.muted_foreground)
                            .child(escaped),
                    );
            } else {
                label = m.text("plugins.interaction.terminalPreview");
            }
            a[0]["title"]
                .as_str()
                .unwrap_or(m.text("plugins.interaction.title"))
        } else if terminal_draft {
            let target = prompt.terminal_target.as_ref()?;
            let draft = prompt.draft_field.as_ref()?;
            let current = draft.read(cx).value().to_string();
            let over_limit = current.len() > MAX_SELECTION_TEXT_BYTES || current.contains('\0');
            enabled = !over_limit;
            label = m.text("plugins.interaction.closeDraft");
            let escaped = serde_json::to_string(&current).unwrap_or_default();
            body = body
                .child(m.text("plugins.interaction.draftNote"))
                .child(format!(
                    "{}: {} ({})",
                    m.text("plugins.interaction.terminalTarget"),
                    target.label,
                    target.session_id
                ))
                .child(
                    div()
                        .debug_selector(|| "plugin-terminal-draft-input".to_owned())
                        .child(
                            NcMultilineTextarea::new(draft, &t)
                                .aria_label(m.text("plugins.interaction.draft"))
                                .h(140.)
                                .monospace(true)
                                .font_size(12.),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "plugin-terminal-exact-text".to_owned())
                        .p(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if over_limit { t.destructive } else { t.border })
                        .text_size(px(11.5))
                        .text_color(t.muted_foreground)
                        .child(escaped),
                );
            a[0]["title"]
                .as_str()
                .unwrap_or(m.text("plugins.interaction.draft"))
        } else if request.method == "network.stream.connectViaHost" {
            let review = prompt.connection.as_ref()?;
            body = body
                .child(review.label.clone())
                .child(review.destination.clone())
                .child(review.tunnel.clone()?)
                .child(m.text("plugins.hostActions.streamNote"));
            if a[0].get("hostBindingToken").is_none() {
                let weak = cx.weak_entity();
                body = body.child(
                    div().debug_selector(|| "plugin-tunnel-remember".into()).child(
                        netcatty_ui::controls::NcCheckbox::new("plugin-tunnel-remember", prompt.remember_tunnel, &t)
                            .label(m.text("plugins.hostActions.rememberTunnel"))
                            .on_change(move |value, _, cx| {
                                let _ = weak.update(cx, |shell, cx| {
                                    if let Some(p) = shell.plugin_prompts.front_mut().filter(|p| p.id == id) {
                                        p.remember_tunnel = value;
                                        cx.notify();
                                    }
                                });
                            }),
                    ),
                );
            }
            label = m.text("common.connect");
            m.text(review.mode_key)
        } else if request.ask && request.method == "providers.invoke" {
            let detail = netcatty_domain::plugin_market::describe_plugin_permission_localized(
                request.permission,
                m.locale(),
            );
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            body = body
                .child(detail.description)
                .child(a[0].as_str()?.to_owned());
            match (request.permission, a[1].as_str()?) {
                ("provider.importer", "detect") => m.text("plugins.interaction.importSample"),
                ("provider.importer", "parse") => m.text("plugins.interaction.importFile"),
                ("provider.sync", operation) => {
                    let title = sync_prompt_title(m.locale(), operation);
                    enabled = title.is_some();
                    danger = operation == "deleteObject";
                    title.unwrap_or(detail.label)
                }
                _ => detail.label,
            }
        } else if request.ask
            && (request.method.starts_with("terminals.")
                || request.method.starts_with("workspace."))
        {
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            let (title, explanation) = terminals::approval(m.locale(), request.method)?;
            body = body.child(explanation);
            danger = matches!(
                request.method,
                "terminals.sendInput" | "terminals.openLocal" | "workspace.focusTab"
            );
            title
        } else if request.ask && request.method.starts_with("vault.sftp.") {
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            let (title, explanation) = host_sftp::approval(m.locale(), request.method)?;
            body = body.child(explanation);
            danger = request.permission == "sftp.write";
            title
        } else if request.ask && request.method.starts_with("portForward.") {
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            let (title, explanation) = port_forward::approval(m.locale(), request.method)?;
            body = body.child(explanation);
            danger = request.permission == "portForward.manage";
            title
        } else if request.ask
            && matches!(
                request.method,
                "vault.listGroups" | "vault.updateHostNotes" | "vault.updateHostTags"
            )
        {
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            let (title, explanation) = vault::approval(m.locale(), request.method)?;
            body = body.child(explanation);
            danger = request.permission == "vault.write";
            title
        } else if request.ask && request.method.starts_with("snippets.") {
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            let (title, explanation) = snippets::approval(m.locale(), request.method)?;
            body = body.child(explanation);
            danger = request.permission == "snippets.write";
            title
        } else if request.ask {
            let selected_label = matches!(
                request.method,
                "selectedContext.read" | "context.selected.read"
            )
            .then(|| {
                let handle = a[0]["handle"].as_str()?;
                let version = a[0]["version"].as_str()?;
                let ctrl = views::controller(
                    self.settings_runtime.as_ref().map(|s| s.root_dir()),
                    cx,
                )?;
                let summary = ctrl.plugin_host_service().selected_context().describe(
                    handle,
                    version,
                    &request.plugin_id,
                    request.runtime_id,
                )?;
                Some(format!("{} · {}", summary.title, summary.scope))
            })
            .flatten();
            let copy = generic_ask_copy(request, m.locale(), selected_label);
            label = m.text("terminal.externalEditor.prompt.allowOnce");
            body = body.child(copy.description);
            if !copy.resources.is_empty() {
                let mut scope_list = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(t.muted.alpha(0.35))
                    .text_size(px(12.))
                    .text_color(t.muted_foreground)
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.foreground)
                            .child(scope_heading(m.locale())),
                    );
                for item in copy.resources {
                    scope_list = scope_list.child(div().child(item));
                }
                body = body.child(scope_list);
            }
            copy.title
        } else {
            match request.method {
                "ui.openExternalUrl" if authenticating => {
                    let url = external_url(&a[0], true)?;
                    label = m.text("plugins.authentication.continue");
                    let open = m.text("plugins.authentication.openBrowser");
                    body = body
                        .child(
                            div()
                                .debug_selector(|| "plugin-url-preview".to_owned())
                                .child(url.to_string()),
                        )
                        .child(
                            NcButton::new("plugin-browser", &t)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Sm)
                                .label(open.to_owned())
                                .accessibility_label(open.to_owned())
                                .on_click(cx.listener(
                                    move |shell, event: &gpui_kit::ClickEvent, _, cx| {
                                        if event.click_count() <= 1 {
                                            shell.open_sign_in(id, cx)
                                        }
                                    },
                                )),
                        );
                    if prompt.open_failed {
                        body = body.child(
                            div()
                                .debug_selector(|| "plugin-open-failed".to_owned())
                                .child(m.text("plugins.interaction.failed")),
                        );
                    }
                    a[0]["title"].as_str()?
                }
                "ui.openExternalUrl" => {
                    label = m.text("plugins.interaction.openUrlAction");
                    let url = external_url(&a[0], false)?;
                    body = body.child(m.text("plugins.interaction.openUrlNote")).child(
                        div()
                            .debug_selector(|| "plugin-url-preview".to_owned())
                            .child(url.to_string()),
                    );
                    a[0]["title"]
                        .as_str()
                        .unwrap_or(m.text("plugins.interaction.openUrlTitle"))
                }
                "ui.confirm" => {
                    let caption = |key: &str| {
                        let value = &a[0][key];
                        value.as_str().filter(|text| {
                            !text.trim().is_empty() && valid_caption(value, if authenticating { 128 } else { 64 })
                        })
                    };
                    label = caption("confirmLabel").unwrap_or(label);
                    cancel_label = caption("cancelLabel").unwrap_or(cancel_label);
                    danger = a[0]["destructive"] == true;
                    body = body.child(a[0]["message"].as_str().unwrap_or_default().to_owned());
                    a[0]["title"].as_str().unwrap_or("Confirm")
                }
                "clipboard.writeText" | "clipboard.readText" => {
                    let write = request.method == "clipboard.writeText";
                    if let Some(preview) = &prompt.preview {
                        label = m.text(if write {
                            "plugins.interaction.copy"
                        } else {
                            "plugins.interaction.share"
                        });
                        if !write {
                            body = body.child(m.text("plugins.interaction.sharing"));
                        }
                        body = body.child(
                            div()
                                .debug_selector(|| "plugin-clipboard-preview".to_owned())
                                .child(
                                    NcMultilineTextarea::new(&preview.field, &t)
                                        .readonly(true)
                                        .aria_label(m.text("plugins.interaction.preview"))
                                        .h(156.)
                                        .monospace(true)
                                        .font_size(12.),
                                ),
                        );
                    } else {
                        label = m.text("plugins.interaction.previewAction");
                        body = body.child(m.text("plugins.interaction.previewNote"));
                    }
                    a[usize::from(write)].as_str().unwrap_or(label)
                }
                "ui.input" => {
                    let input = prompt.input.as_ref()?;
                    enabled = valid_answer(request, &input.read(cx).value());
                    let mut input_label = m.text("plugins.interaction.input");
                    body = body.child(m.text("plugins.interaction.sharing"));
                    if authenticating {
                        let (key, selector) = match a[2]["kind"].as_str() {
                            Some("password") => ("plugins.authentication.password", "plugin-auth-password"),
                            Some("otp") => ("plugins.authentication.code", "plugin-auth-otp"),
                            _ => ("plugins.authentication.value", "plugin-auth-value"),
                        };
                        input_label = m.text(key);
                        body = body.child(
                            div()
                                .debug_selector(move || selector.to_owned())
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(input_label),
                        );
                    }
                    body = body.child(
                        div()
                            .debug_selector(|| "plugin-prompt-input".to_owned())
                            .child(
                                NcInput::new(input, &t)
                                    .aria_label(input_label)
                                    .error(!enabled),
                            ),
                    );
                    if !enabled {
                        body = body.child(
                            div()
                                .debug_selector(|| "plugin-input-error".to_owned())
                                .text_color(t.destructive)
                                .whitespace_normal()
                                .child(super::permission_copy::input_hint(m.locale(), authenticating)),
                        );
                    }
                    a[0].as_str().unwrap_or("Input")
                }
                "vault.selectHosts" => {
                    let m = Messages::current(cx);
                    let picker = prompt.host_picker.as_ref()?;
                    let selected: Vec<_> = prompt.selected.iter().map(|s| s.0.clone()).collect();
                    let over_limit = selected.len() > MAX_HOST_ACTION_SELECTION;
                    enabled = !selected.is_empty() && !over_limit;
                    host_label = m.format(
                        "selectHost.continueWithCount",
                        &[("count", &selected.len().to_string())],
                    );
                    label = &host_label;
                    let mut note = div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .pt(px(10.))
                        .px(px(16.))
                        .text_size(px(12.))
                        .text_color(t.muted_foreground)
                        .child(m.text("plugins.hostActions.selectionNote"));
                    if a[0]["durable"] == true {
                        note = note.child(div().text_color(t.foreground).child(
                            m.text("plugins.hostActions.durableSelection")
                        ));
                    }
                    if let Some(title) = a[0]["title"].as_str() {
                        note = note.child(
                            div()
                                .truncate()
                                .text_color(t.foreground)
                                .child(title.chars().take(128).collect::<String>()),
                        );
                    }
                    if over_limit {
                        note = note.child(
                            div()
                                .text_color(t.destructive)
                                .child(m.text("plugins.hostActions.selectionLimit")),
                        );
                    }
                    let weak = cx.weak_entity();
                    let choices = picker.update(cx, |picker, cx| {
                        host_picker::render_body(
                            picker,
                            id.as_u64_pair().0,
                            &selected,
                            &[],
                            self.vault_runtime
                                .as_ref()
                                .map(|vault| vault.payload().custom_groups.as_slice())
                                .unwrap_or_default(),
                            &self.groups,
                            &self.ungrouped_hosts,
                            vault::shareable,
                            &t,
                            move |picker, action, w, cx| {
                                let _ = weak.update(cx, |shell, cx| {
                                    if !shell.plugin_prompts.front().is_some_and(|p| p.id == id) {
                                        return;
                                    }
                                    match action {
                                        TargetAction::Hosts(ids) => {
                                            shell.toggle_plugin_hosts(id, ids)
                                        }
                                        TargetAction::Close => {
                                            shell.respond_plugin_prompt(id, false, w, cx)
                                        }
                                        other => picker.navigate(other),
                                    }
                                    cx.notify();
                                });
                            },
                            cx,
                        )
                    });
                    body = body
                        .flex_1()
                        .min_h_0()
                        .child(note)
                        .child(choices.track_focus(&prompt.close_focus));
                    m.text("plugins.hostActions.select")
                }
                "ui.quickPick" => {
                    let picker = prompt.quick_pick.as_ref()?;
                    enabled = picker.answer().is_some();
                    let weak = cx.weak_entity();
                    let list = NcSelectPopover::new("plugin-prompt-choices", picker.options(), &t)
                        .when(!authenticating, |list| list.wrap_options())
                        .inside_popover(picker.focus.clone())
                        .option_focus(vec![], picker.scroll.clone())
                        .active_index(picker.index)
                        .when_some(
                            picker.selected().filter(|_| picker.checked.is_none()),
                            |list, item| list.selected(item.value.clone()),
                        )
                        .max_h(256.)
                        .empty_text(m.text("common.noResultsFound"))
                        .on_select(move |value, _, cx| {
                            let _ = weak.update(cx, |shell, cx| {
                                if let Some(picker) = shell
                                    .plugin_prompts
                                    .front_mut()
                                    .filter(|p| p.id == id)
                                    .and_then(|p| p.quick_pick.as_mut())
                                {
                                    picker.choose(value.as_ref());
                                    cx.notify();
                                }
                            });
                        });
                    if let Some(ids) = &picker.checked {
                        let reviewing = picker.reviewing();
                        let caption = if reviewing {
                            m.text("common.back").to_owned()
                        } else {
                            m.format(
                                "plugins.authentication.review",
                                &[("count", &ids.len().to_string())],
                            )
                        };
                        let button_id = if reviewing {
                            "plugin-auth-back"
                        } else {
                            "plugin-auth-review"
                        };
                        body = body.child(
                            NcButton::new(button_id, &t)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Sm)
                                .wrap_label()
                                .label(caption.clone())
                                .accessibility_label(caption)
                                .disabled(!reviewing && ids.is_empty())
                                .on_click(cx.listener(move |shell, _, window, cx| {
                                    let Some(prompt) =
                                        shell.plugin_prompts.front_mut().filter(|p| p.id == id)
                                    else {
                                        return;
                                    };
                                    let Some(picker) = prompt.quick_pick.as_mut() else {
                                        return;
                                    };
                                    if picker.reviewing() != reviewing {
                                        return;
                                    }
                                    picker.toggle_review();
                                    if picker.reviewing() {
                                        picker.focus.focus(window, cx);
                                    } else if let Some(input) = &prompt.input {
                                        input.focus_handle(cx).focus(window, cx);
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                    if picker.reviewing() {
                        body = body.child(
                            div()
                                .debug_selector(|| "plugin-auth-review-hint".to_owned())
                                .child(m.text("plugins.authentication.reviewHint")),
                        );
                    } else {
                        body = body.child(
                            NcInput::new(prompt.input.as_ref()?, &t)
                                .aria_label(m.text("plugins.interaction.filter"))
                                .cleanable(true),
                        );
                    }
                    body = body.child(list);
                    // The compact list truncates descriptions. Let users inspect the
                    // entire highlighted identity before approving authentication.
                    if authenticating {
                        if let Some(item) = picker.selected() {
                            body = body.child(
                                div()
                                    .id(gpui_kit::SharedString::from(format!(
                                        "auth-detail-{id}-{}", item.value
                                    )))
                                    .debug_selector(|| "plugin-auth-choice-detail".to_owned())
                                    .max_h(px(96.))
                                    .overflow_y_scroll()
                                    .child(div().child(item.label.clone()))
                                    .when_some(item.description.clone(), |el, description| {
                                        el.child(
                                            div().text_color(t.muted_foreground).child(description),
                                        )
                                    }),
                            );
                        }
                    }
                    a[0].as_str().unwrap_or("Select")
                }
                "vault.requestConnect" => {
                    label = m.text("common.connect");
                    if let Some(review) = &prompt.connection {
                        body = body
                            .child(review.label.clone())
                            .child(review.destination.clone())
                            .child(m.text(review.mode_key))
                            .child(m.text(if review.scripts {
                                "plugins.hostActions.scriptsRun"
                            } else {
                                "plugins.hostActions.noScripts"
                            }))
                            .child(m.text("plugins.hostActions.connectionNote"));
                    } else {
                        body = body.child(m.text("plugins.hostActions.failed"));
                        enabled = false;
                    }
                    m.text("plugins.hostActions.connect")
                }
                _ => return None,
            }
        };
        // Keep the host heading distinct from plugin-provided text. Dialog
        // headers ellipsize; the scrollable body can show the entire question.
        let title = if !request.ask && matches!(
            request.method,
            "ui.confirm" | "ui.input" | "ui.quickPick" | "ui.openExternalUrl"
                | "clipboard.readText" | "clipboard.writeText"
        ) {
            body = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .debug_selector(|| "plugin-interaction-title".to_owned())
                        .text_size(px(14.))
                        .text_color(t.foreground)
                        .whitespace_normal()
                        .child(title.to_owned()),
                )
                .when(request.method == "ui.quickPick" && !authenticating, |el| {
                    el.child(div().text_size(px(13.)).child(m.text("plugins.interaction.sharing")))
                })
                .child(body);
            m.text("plugins.interaction.title")
        } else {
            title
        };
        let session_label = allow_for_session_label(m.locale());
        // Keep Cancel and both grant scopes reachable when the combined
        // captions are wider than the dialog, even after a window resize.
        let mut footer = div()
            .w_full()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(8.))
            .child(
                NcButton::new("plugin-cancel", &t)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .wrap_label()
                    .label(cancel_label.to_owned())
                    .accessibility_label(cancel_label.to_owned())
                    .on_click(cancel),
            );
        if allow_session_btn {
            footer = footer.child(
                NcButton::new("plugin-approve-session", &t)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .wrap_label()
                    .label(session_label.to_owned())
                    .accessibility_label(session_label.to_owned())
                    .disabled(!enabled)
                    .on_click(accept_session),
            );
        }
        // Authentication confirmations allow 128 characters. Keep the final
        // distinguishing words in both the visible and accessible caption.
        let approve_label: String = label.chars().take(if authenticating { 128 } else { 64 }).collect();
        footer = footer.child(
            NcButton::new("plugin-approve", &t)
                .variant(if danger {
                    NcButtonVariant::Destructive
                } else {
                    NcButtonVariant::Default
                })
                .size(NcButtonSize::Sm)
                .wrap_label()
                .label(approve_label.clone())
                .accessibility_label(approve_label)
                .disabled(!enabled)
                .on_click(accept),
        );
        let dialog = NcDialog::new(
            "plugin-operation",
            title.chars().take(128).collect::<String>(),
            &t,
        )
        .description(format!("{} · {}", request.plugin_id, request.version))
        .width(520.)
        .when(prompt.host_picker.is_some(), |d| {
            d.list_viewport(0.85, 640., 8.).on_dismiss({
                let weak = cx.weak_entity();
                move |window, cx| {
                    let _ = weak.update(cx, |shell, cx| {
                        if shell.plugin_prompts.front().is_some_and(|p| p.id == id) {
                            shell.cancel_plugin_prompt(window, cx);
                        }
                    });
                }
            })
        })
        .when(prompt.host_picker.is_none(), |d| {
            d.confirm_keyboard(
                &prompt.close_focus,
                cx.listener(move |shell, ev: &KeyDownEvent, window, cx| {
                    let Some(prompt) = shell.plugin_prompts.front_mut().filter(|p| p.id == id)
                    else {
                        return;
                    };
                    if prompt
                        .input
                        .as_ref()
                        .is_some_and(|input| input.read(cx).is_composing())
                    {
                        return;
                    }
                    let key = ev.keystroke.key.as_str();
                    match key {
                        "escape" => shell.respond_plugin_prompt(id, false, window, cx),
                        "up" | "down" if prompt.quick_pick.is_some() => {
                            prompt.quick_pick.as_mut().unwrap().navigate(key == "down");
                            cx.notify();
                        }
                        "enter"
                            if prompt
                                .input
                                .as_ref()
                                .is_some_and(|i| i.focus_handle(cx).is_focused(window)) =>
                        {
                            if let Some(picker) =
                                prompt.quick_pick.as_mut().filter(|p| p.checked.is_some())
                            {
                                // Enter in a multi-select filter toggles the active
                                // option. Only the confirmation button submits it.
                                if let Some(value) = picker.selected().map(|item| item.value.clone())
                                {
                                    picker.choose(value.as_ref());
                                    cx.notify();
                                }
                            } else if enabled || prompt.request.method == "ui.input" {
                                // Input validity may have changed since the last paint.
                                shell.respond_plugin_prompt(id, true, window, cx);
                            }
                        }
                        _ => return,
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
        })
        .on_close(cx.listener(move |shell, _, window, cx| {
            shell.respond_plugin_prompt(id, false, window, cx)
        }))
        .child(body)
        .footer(footer);
        Some(
            deferred(dialog)
                .with_priority(Z_HOST_SECURITY_DIALOG)
                .into_any_element(),
        )
    }
}
