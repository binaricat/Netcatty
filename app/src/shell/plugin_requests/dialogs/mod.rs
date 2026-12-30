//! Host security & interaction dialog lifecycle and decision routing.

mod permission_copy;
mod render;

use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::plugin_host::TerminalSelectionAuthority;

impl Prompt {
    pub(super) fn field_focus_handles(&self, cx: &App) -> impl Iterator<Item = FocusHandle> + use<> {
        [
            self.input.as_ref().map(|i| i.focus_handle(cx)),
            self.preview.as_ref().map(|p| p.field.focus_handle(cx)),
            self.draft_field.as_ref().map(|d| d.focus_handle(cx)),
        ]
        .into_iter()
        .flatten()
    }

    pub(super) fn release_fields(&self, window: &mut Window, cx: &mut App) {
        release_input_handles(self.field_focus_handles(cx), window, cx);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.request.cancellation.is_cancelled()
            || self
                .target_watch
                .as_ref()
                .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    }
}

fn release_input_handles(
    fields: impl IntoIterator<Item = FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    for focus in fields {
        if focus.is_focused(window) {
            window.blur(cx);
        }
        crate::ui_bridge::release_removed_input(focus, window, cx);
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn dismiss_plugin_prompts_for_lock(&mut self, cx: &mut Context<Self>) {
        // Lock notifications can arrive outside a window update. Cancel immediately
        // and keep only focus handles until the owning window can be updated.
        let fields: Vec<_> = self
            .plugin_prompts
            .drain(..)
            .flat_map(|prompt| prompt.field_focus_handles(cx))
            .collect();
        if fields.is_empty() {
            return;
        }
        let owner = self.input_owner;
        cx.defer(move |cx| {
            if let Some(handle) = cx.windows().into_iter().find(|w| w.window_id() == owner) {
                let _ = handle.update(cx, |_, window, cx| {
                    release_input_handles(fields, window, cx)
                });
            }
        });
    }

    pub(in crate::shell) fn cancel_plugin_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(picker) = self
            .plugin_prompts
            .front()
            .and_then(|p| p.host_picker.as_ref())
        {
            if picker.read(cx).has_open_menu() {
                picker.update(cx, |picker, _| picker.navigate(TargetAction::DismissMenu));
                cx.notify();
                return;
            }
        }
        if let Some(id) = self.plugin_prompts.front().map(|p| p.id) {
            self.respond_plugin_prompt(id, false, window, cx);
        }
    }

    fn open_prompt_url(&self, url: &url::Url) -> std::io::Result<()> {
        if let Some(opener) = &self.open_external_url {
            opener(url.as_str())
        } else {
            open::that_detached(url.as_str())
        }
    }

    fn active_sign_in(&self, id: uuid::Uuid, cx: &App) -> Option<&PluginRequest> {
        let prompt = self.plugin_prompts.front()?;
        let request = &prompt.request;
        if self.plugin_access_locked(cx)
            || prompt.id != id
            || prompt.is_cancelled()
            || request.ask
            || request.permission != "provider.authentication"
            || request.method != "ui.openExternalUrl"
        {
            return None;
        }
        let challenge = &request.args[2];
        if challenge["kind"] == "deviceCode"
            && challenge["expiresAt"].as_i64()? <= chrono::Utc::now().timestamp_millis()
        {
            return None;
        }
        Some(request)
    }

    fn copy_device_code(&self, id: uuid::Uuid, cx: &mut Context<Self>) {
        let Some(request) = self.active_sign_in(id, cx) else {
            return;
        };
        let challenge = &request.args[2];
        let Some(code) = challenge["userCode"].as_str() else {
            return;
        };
        if challenge["kind"] == "deviceCode" && valid_caption(&challenge["userCode"], 256) {
            cx.write_to_clipboard(ClipboardItem::new_string(code.to_owned()));
        }
    }

    // Opening the browser never submits a challenge. Keep the code on screen
    // until the user returns and explicitly continues or cancels.
    pub(super) fn open_sign_in(&mut self, id: uuid::Uuid, cx: &mut Context<Self>) {
        let Some(request) = self.active_sign_in(id, cx) else {
            return;
        };
        let Some(url) = external_url(&request.args[0], true) else {
            return;
        };
        let failed = self.open_prompt_url(&url).is_err();
        if let Some(prompt) = self.plugin_prompts.front_mut().filter(|p| p.id == id) {
            prompt.open_failed = failed;
            cx.notify();
        }
    }

    pub(super) fn respond_plugin_prompt(
        &mut self,
        id: uuid::Uuid,
        approve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.respond_plugin_prompt_with_scope(id, approve, false, window, cx);
    }

    pub(super) fn respond_plugin_prompt_with_scope(
        &mut self,
        id: uuid::Uuid,
        approve: bool,
        remember_session: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.plugin_prompts.front().filter(|p| p.id == id) else {
            return;
        };
        // Validate before dismissing. A paste or IME edit can race a click
        // on a button that was enabled in the previous frame.
        if approve && !current.request.ask && current.request.method == "ui.input" {
            let Some(input) = current.input.as_ref() else { return };
            let field = input.read(cx);
            if field.is_composing() || !valid_answer(&current.request, &field.value()) {
                cx.notify();
                return;
            }
        }
        let mut prompt = self.plugin_prompts.pop_front().unwrap();
        prompt.release_fields(window, cx);
        cx.notify();
        if self.plugin_access_locked(cx) || prompt.is_cancelled() {
            return;
        }

        if prompt.request.method == "network.stream.connectViaHost" {
            let mut request = prompt.request;
            if !approve || prompt.connection.is_none()
                || self.connection_review(&request) != prompt.connection
            {
                request.deny();
                return;
            }
            // Only the host-owned checkbox may grant persistence.
            request.args[0]["durable"] = json!(prompt.remember_tunnel);
            request.ask = false;
            self.plugin_network_request(request, cx);
            return;
        }

        // Phase 1 -> Phase 2 for `clipboard.readText`.
        if approve
            && !prompt.request.ask
            && prompt.request.method == "clipboard.readText"
            && prompt.preview.is_none()
        {
            let text = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default();
            if !valid_clipboard(&text) {
                prompt.request.respond(Err("Invalid clipboard text"));
                return;
            }
            // A delayed click on Preview must never count as consent to share.
            prompt.id = uuid::Uuid::new_v4();
            prompt.needs_initial_focus = true;
            prompt.preview = Some(ClipboardPreview::new(text, window, cx));
            self.plugin_prompts.push_front(prompt);
            return;
        }

        // Phase 1 -> Phase 2 (or direct return in `allow` mode) for `terminal.selection.read`.
        if matches!(
            prompt.request.method,
            "terminals.shareSelection" | "terminals.readSelection"
        ) {
            self.respond_terminal_selection_prompt(prompt, approve, window, cx);
            return;
        }

        // Editable host draft review for `terminal.input.propose` (never writes to PTY).
        if prompt.request.method == "terminals.proposeInput" {
            self.respond_terminal_draft_prompt(prompt, approve, cx);
            return;
        }

        let Prompt {
            mut request,
            connection,
            input,
            selected,
            host_approval,
            quick_pick,
            preview,
            ..
        } = prompt;
        if request.ask {
            if !approve {
                request.deny();
                return;
            }
            if remember_session && request.allow_session_scope {
                let granted = views::controller(
                    self.settings_runtime.as_ref().map(|s| s.root_dir()),
                    cx,
                )
                .is_some_and(|controller| {
                    controller.plugin_host_service().grant_session_permission(&request)
                });
                if !granted {
                    request.deny();
                    return;
                }
            }
            if (request.method == "credentials.createLease" && request.permission == "secrets")
                || request.method.starts_with("storage.")
                || request.method.starts_with("secrets.")
                || matches!(
                    request.method,
                    "views.activate"
                        | "commands.execute"
                        | "providers.invoke"
                        | "settings.get"
                        | "views.getState"
                        | "views.setState"
                )
            {
                request.respond(Ok(None));
                return;
            }
            request.ask = false;
            self.route_plugin_request(request, host_approval, window, cx);
            return;
        }
        match request.method {
            "ui.openExternalUrl" if request.permission == "provider.authentication" => {
                if approve {
                    request.respond(Ok(Some(json!(true))))
                } else {
                    request.deny()
                }
            }
            "ui.openExternalUrl" => {
                if approve {
                    let Some(url) = external_url(&request.args[0], false) else {
                        request.deny();
                        return;
                    };
                    if self.open_prompt_url(&url).is_err() {
                        request.respond(Err("Cannot open external URL"));
                        return;
                    }
                }
                request.respond(Ok(Some(json!(approve))));
            }
            "ui.confirm" => {
                if self.plugin_prompts.is_empty() && window.is_window_active() {
                    if let Some(root) = prompt.return_workbench.and_then(|weak| weak.upgrade()) {
                        if root.is_rendered(window) {
                            window.focus(&root, cx);
                        }
                    }
                }
                request.respond(Ok(Some(json!(approve))))
            }
            "clipboard.writeText" => {
                if approve {
                    let Some(preview) = preview else {
                        request.deny();
                        return;
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(preview.text));
                }
                request.respond(Ok(Some(json!(approve))));
            }
            "clipboard.readText" => request.respond(Ok(preview
                .filter(|_| approve)
                .map(|v| Json::String(v.text)))),
            "ui.input" => {
                let value = input
                    .filter(|_| approve)
                    .map(|i| i.read(cx).value().to_string());
                if value.as_ref().is_some_and(|s| !valid_answer(&request, s)) {
                    request.deny();
                    return;
                }
                request.respond(Ok(value.map(Json::String)));
            }
            "ui.quickPick" => request.respond(Ok(quick_pick
                .as_ref()
                .filter(|_| approve)
                .and_then(|p| p.answer()))),
            _ if !approve => request.respond(Ok(Some(json!({"cancelled":true})))),
            "vault.selectHosts" => match host_approval {
                Some(approval) => self.share_plugin_hosts(request, selected, approval, cx),
                None => request.respond(Err("Host binding unavailable")),
            },
            "vault.requestConnect" => self.plugin_connect(request, connection, window, cx),
            _ => request.deny(),
        }
    }

    fn respond_terminal_selection_prompt(
        &mut self,
        mut prompt: Prompt,
        approve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            prompt.request.respond(Err("Plugin host unavailable"));
            return;
        };
        let host = controller.plugin_host_service();
        let authority = host.terminal_selection();
        let Some(target) = prompt.terminal_target.clone() else {
            prompt
                .request
                .respond(Err("Select a live terminal in the main window first"));
            return;
        };
        if !approve {
            host.record_plugin_security_audit(
                &prompt.request.plugin_id,
                "terminal.selection.read",
                json!({ "action": "cancelled" }),
            );
            prompt.request.respond(Ok(None));
            return;
        }
        self.sync_plugin_terminal_target(cx);
        if !authority.is_current(&target) {
            prompt
                .request
                .respond(Err("Selected terminal connection or tab changed"));
            return;
        }

        // Phase 1: Preview click captures current selection text.
        if prompt.preview.is_none() {
            let text = match self.read_live_terminal_selection(&target, cx) {
                Ok(text) => text,
                Err(err) => {
                    prompt.request.respond(Err(err));
                    return;
                }
            };
            host.record_plugin_security_audit(
                &prompt.request.plugin_id,
                "terminal.selection.read",
                json!({ "action": "preview-confirmed" }),
            );
            // In `allow` mode, clicking Preview directly issues the handle and returns
            // (Electron `hostInteractionService.cjs:974-978` parity).
            if !prompt.was_ask {
                match authority.issue(&target, &prompt.request.version, prompt.request.runtime_id) {
                    Ok(issued) => {
                        host.record_plugin_security_audit(
                            &prompt.request.plugin_id,
                            "terminal.selection.read",
                            json!({ "action": "completed" }),
                        );
                        prompt.request.respond(Ok(Some(json!({
                            "text": text,
                            "handle": issued.handle,
                            "expiresAt": issued.expires_at,
                        }))));
                    }
                    Err(err) => prompt.request.respond(Err(err)),
                }
                return;
            }
            // In `ask` mode, transition to Phase 2 preview snapshot with fresh prompt id.
            prompt.id = uuid::Uuid::new_v4();
            prompt.needs_initial_focus = true;
            prompt.preview = Some(ClipboardPreview::new(text, window, cx));
            self.plugin_prompts.push_front(prompt);
            return;
        }

        // Phase 2: Share confirmation issues HMAC-signed opaque handle.
        let Some(preview) = prompt.preview.take() else {
            prompt.request.respond(Err("Terminal selection was not previewed"));
            return;
        };
        match authority.issue(&target, &prompt.request.version, prompt.request.runtime_id) {
            Ok(issued) => {
                host.record_plugin_security_audit(
                    &prompt.request.plugin_id,
                    "terminal.selection.read",
                    json!({ "action": "share-confirmed" }),
                );
                prompt.request.respond(Ok(Some(json!({
                    "text": preview.text,
                    "handle": issued.handle,
                    "expiresAt": issued.expires_at,
                }))));
            }
            Err(err) => prompt.request.respond(Err(err)),
        }
    }

    fn respond_terminal_draft_prompt(
        &mut self,
        prompt: Prompt,
        approve: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            prompt.request.respond(Err("Plugin host unavailable"));
            return;
        };
        let host = controller.plugin_host_service();
        let authority = host.terminal_selection();
        let handle = prompt.request.args[0]["handle"]
            .as_str()
            .unwrap_or_default();
        self.sync_plugin_terminal_target(cx);
        if let Err(err) = authority.resolve(
            handle,
            &prompt.request.plugin_id,
            &prompt.request.version,
            prompt.request.runtime_id,
        ) {
            prompt.request.respond(Err(err));
            return;
        }
        if !approve {
            host.record_plugin_security_audit(
                &prompt.request.plugin_id,
                "terminal.input.propose",
                json!({ "action": "cancelled" }),
            );
            prompt.request.respond(Ok(Some(json!(false))));
            return;
        }
        if let Some(draft) = prompt.draft_field.as_ref() {
            let current = draft.read(cx).value().to_string();
            if let Err(err) = TerminalSelectionAuthority::validate_draft_text(&current) {
                prompt.request.respond(Err(err));
                return;
            }
        }
        // Host draft dialog NEVER writes to the PTY — user copies manually if desired.
        host.record_plugin_security_audit(
            &prompt.request.plugin_id,
            "terminal.input.propose",
            json!({ "action": "draft-reviewed" }),
        );
        prompt.request.respond(Ok(Some(json!(true))));
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod pending_tests;
