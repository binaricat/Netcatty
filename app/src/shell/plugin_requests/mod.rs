use super::*;
use crate::chrome::vault::host_picker::{self, TargetAction, TargetKind, TargetPicker};
use netcatty_transport::plugin_host::{HostPicker, PluginRequest};
use serde_json::{json, Value as Json};

mod ai;
mod connection_review;
mod dialogs;
mod files;
mod host_sftp;
mod network;
mod port_forward;
mod quick_pick;
mod snippets;
mod terminals;
mod vault;
mod view;

const TEXT_LIMIT: usize = 4096;
const CLIPBOARD_LIMIT: usize = 4 * 1024 * 1024;

fn valid_clipboard(text: &str) -> bool {
    text.len() <= CLIPBOARD_LIMIT && !text.contains('\0')
}

fn valid_input(text: &str) -> bool {
    text.len() <= TEXT_LIMIT && !text.contains(['\0', '\n', '\r'])
}

fn valid_answer(request: &PluginRequest, text: &str) -> bool {
    if request.permission == "provider.authentication" {
        (1..=8192).contains(&text.chars().count()) && !text.contains(['\0', '\n', '\r'])
    } else {
        valid_input(text)
    }
}

fn valid_caption(value: &Json, max: usize) -> bool {
    value.as_str().is_some_and(|text| {
        (1..=max).contains(&text.chars().count()) && !text.chars().any(|c| c.is_ascii_control())
    })
}

fn external_url(options: &Json, authentication: bool) -> Option<url::Url> {
    if options
        .as_object()?
        .keys()
        .any(|key| !matches!(key.as_str(), "title" | "url"))
        || options
            .get("title")
            .is_some_and(|title| !valid_caption(title, if authentication { 512 } else { 128 }))
    {
        return None;
    }
    let raw = options["url"].as_str()?;
    if (!authentication && !raw.starts_with("https://"))
        || !(if authentication { 1..=8192 } else { 10..=2048 }).contains(&raw.chars().count())
        || raw
            .chars()
            .any(|c| c.is_whitespace() || c.is_ascii_control() || c == '\u{feff}')
    {
        return None;
    }
    let url = url::Url::parse(raw).ok()?;
    // Only an authentication challenge may open the local sign-in callback.
    let local_sign_in = authentication
        && url.scheme() == "http"
        && match url.host() {
            Some(url::Host::Domain(name)) => name == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
    ((url.scheme() == "https" || local_sign_in)
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn valid_dialog_request(request: &PluginRequest) -> bool {
    let a = &request.args;
    match request.method {
        "ui.input" | "ui.quickPick" | "ui.confirm"
            if request.permission == "provider.authentication" =>
        {
            valid_caption(
                if request.method == "ui.confirm" {
                    &a[0]["title"]
                } else {
                    &a[0]
                },
                512,
            )
        }
        "ui.openExternalUrl" => {
            external_url(&a[0], request.permission == "provider.authentication").is_some()
        }
        "ui.confirm" => {
            let details = &a[0];
            valid_caption(&details["title"], 128)
                && ["confirmLabel", "cancelLabel"].iter().all(|key| {
                    details
                        .get(*key)
                        .is_none_or(|label| valid_caption(label, 64))
                })
                && details.get("message").is_none_or(|msg| {
                    msg.as_str()
                        .is_some_and(|text| text.chars().count() <= 1024 && !text.contains('\0'))
                })
                && details.get("destructive").is_none_or(Json::is_boolean)
        }
        "ui.quickPick" | "clipboard.readText" => valid_caption(&a[0], 128),
        "ui.input" => {
            valid_caption(&a[0], 128) && (a[1].is_null() || a[1].as_str().is_some_and(valid_input))
        }
        "clipboard.writeText" => {
            valid_caption(&a[1], 128) && a[0].as_str().is_some_and(valid_clipboard)
        }
        _ => true,
    }
}

struct ClipboardPreview {
    // Share only the inspected snapshot, even if the clipboard changes.
    text: String,
    field: Entity<TextareaState>,
}

impl ClipboardPreview {
    fn new(text: String, window: &mut Window, cx: &mut Context<NetcattyShell>) -> Self {
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(text.clone())
        });
        Self { text, field }
    }
}

pub(super) struct Prompt {
    _dismiss: Task<()>,
    id: uuid::Uuid,
    close_focus: FocusHandle,
    return_workbench: Option<gpui_kit::WeakFocusHandle>,
    needs_initial_focus: bool,
    was_ask: bool,
    request: PluginRequest,
    input: Option<Entity<InputState>>,
    draft_field: Option<Entity<TextareaState>>,
    terminal_target: Option<netcatty_transport::plugin_host::CapturedTerminalTarget>,
    target_watch: Option<tokio_util::sync::CancellationToken>,
    quick_pick: Option<quick_pick::QuickPick>,
    preview: Option<ClipboardPreview>,
    open_failed: bool,
    selected: Vec<(String, String)>,
    connection: Option<connection_review::ConnectionReview>,
    remember_tunnel: bool,
    host_picker: Option<Entity<TargetPicker>>,
    host_approval: Option<std::sync::Arc<HostPicker>>,
}

impl NetcattyShell {
    pub(super) fn listen_for_plugin_requests(
        requests: tokio::sync::mpsc::Receiver<PluginRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Wire OS window minimize/hide/show into plugin view visibility.
        cx.observe_window_visibility(window, |shell, visibility, _, cx| {
            crate::runtime::plugin_host_views::set_window_visible(
                visibility.is_visible(),
                shell.active_tab_id == VAULT_TAB_ID,
                shell.app_locked,
                cx,
            );
        })
        .detach();

        // Keep TerminalSelectionAuthority and `api.terminals.onDidChange` lifecycle
        // events synchronized on every shell state transition (tab switch, close, lock).
        let mut last_terminal_events = std::collections::HashMap::new();
        cx.observe_self(move |shell, cx| {
            shell.sync_plugin_terminal_target(cx);
            shell.sync_plugin_terminal_events(&mut last_terminal_events, cx);
        })
        .detach();

        // Closing the channel cannot depend on a worker dropping its sender
        // or on the foreground executor polling a cancelled task during quit.
        let inbox = std::rc::Rc::new(std::cell::RefCell::new(requests));
        let receiver = std::rc::Rc::downgrade(&inbox);
        let listener = cx.spawn_in(window, async move |weak, cx| {
            let receive = |context: &mut std::task::Context<'_>| {
                let Some(inbox) = receiver.upgrade() else {
                    return std::task::Poll::Ready(None);
                };
                let result = inbox.borrow_mut().poll_recv(context);
                result
            };
            while let Some(request) = std::future::poll_fn(receive).await {
                let choosing = request.method == "vault.selectHosts";
                let temporary = matches!(request.method, "vault.requestConnect" | "network.stream.connectViaHost")
                    && request.args[0].get("hostBindingToken").is_none();
                let host_approval = if choosing || temporary {
                    let bindings = request.bindings.clone();
                    let handle = request.args[0]["target"]["handle"].as_str().map(str::to_owned);
                    let check = cx.background_executor().spawn(async move {
                        if choosing {
                            bindings.begin_picker()
                        } else {
                            bindings.verified_selection(handle.as_deref().ok_or("Invalid host selection")?)
                        }
                    });
                    match check.await {
                        Ok(approval) => Some(approval),
                        Err(error) => {
                            request.respond(Err(error));
                            continue;
                        }
                    }
                } else {
                    None
                };
                if weak
                    .update_in(cx, |shell, window, cx| {
                        shell.route_plugin_request(request, host_approval, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut pending = Some((inbox, listener));
        let quit = cx.on_app_quit(move |_, _| {
            drop(pending.take());
            std::future::ready(())
        });
        cx.on_release(move |_, _| drop(quit)).detach();
    }

    // Another window can lock the profile before this shell receives
    // its snapshot. Neither a new request nor a pending click may proceed.
    fn plugin_access_locked(&self, cx: &App) -> bool {
        self.app_locked || self.app_lock_runtime.read(cx).is_locked()
    }

    fn route_plugin_request(
        &mut self,
        request: PluginRequest,
        host_approval: Option<std::sync::Arc<HostPicker>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_access_locked(cx) || request.cancellation.is_cancelled() {
            return;
        }
        let is_terminal_interaction = matches!(
            request.method,
            "terminals.shareSelection" | "terminals.readSelection" | "terminals.proposeInput"
        );
        let tunnel = request.method == "network.stream.connectViaHost";
        if request.ask
            || (tunnel && request.args[0].get("hostBindingToken").is_none())
            || is_terminal_interaction
            || matches!(
                request.method,
                "vault.selectHosts"
                    | "vault.requestConnect"
                    | "ui.input"
                    | "ui.quickPick"
                    | "ui.confirm"
                    | "ui.openExternalUrl"
                    | "clipboard.writeText"
                    | "clipboard.readText"
            )
        {
            if self.plugin_prompts.len() >= 16 {
                request.respond(Err("Too many dialogs"));
                return;
            }
            if !valid_dialog_request(&request) {
                request.respond(Err("Invalid dialog parameters"));
                return;
            }
            // Re-validate `context.selected.read` BEFORE showing an Ask dialog.
            if request.ask
                && matches!(
                    request.method,
                    "selectedContext.read" | "context.selected.read"
                )
            {
                if let Err(err) = self.validate_selected_context_before_prompt(&request, cx) {
                    request.respond(Err(err));
                    return;
                }
            }
            // Validate active terminal target or selection handle BEFORE opening dialog.
            let mut terminal_target = None;
            let mut target_watch = host_approval.as_ref().map(|approval| approval.cancellation());
            let mut draft_field = None;
            let was_ask = request.ask;
            if is_terminal_interaction {
                self.sync_plugin_terminal_target(cx);
                let Some(controller) = crate::runtime::plugin_host_views::controller(
                    self.settings_runtime.as_ref().map(|s| s.root_dir()),
                    cx,
                ) else {
                    request.respond(Err("Plugin host unavailable"));
                    return;
                };
                let authority = controller.plugin_host_service().terminal_selection();
                let resolved = if request.method == "terminals.proposeInput" {
                    let handle = request.args[0]["handle"].as_str().unwrap_or_default();
                    authority.resolve(
                        handle,
                        &request.plugin_id,
                        &request.version,
                        request.runtime_id,
                    )
                } else {
                    authority.capture(&request.plugin_id)
                };
                match resolved {
                    Ok(target) => {
                        terminal_target = Some(target);
                        target_watch = Some(authority.watch_target());
                    }
                    Err(err) => {
                        request.respond(Err(err));
                        return;
                    }
                }
                if request.method == "terminals.proposeInput" {
                    let initial = request.args[0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let field = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .soft_wrap(true)
                            .default_value(initial)
                    });
                    cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    })
                    .detach();
                    draft_field = Some(field);
                }
            }
            // The permission sheet belongs to the main window. Bring it forward
            // only for a user operation in the active Sync settings window.
            if request.ask && request.permission == "provider.sync"
                && self.settings_window(cx).filter(|h| Some(*h)==cx.active_window())
                    .and_then(|h|h.update(cx, |root,_,cx| {
                        let Some(root)=root.downcast::<gpui_kit::base::Root>().ok() else{return false};
                        let Ok(view)=root.read(cx).view().clone().downcast::<crate::chrome::settings::SettingsWindowView>() else{return false};
                        let view=view.read(cx);
                        view.active_tab==crate::chrome::settings::SettingsTab::SyncCloud &&
                            view.state.sync_providers.iter().any(|row|row.busy && Some(row.id.as_str())==request.args[0].as_str())
                    }).ok()).unwrap_or(false)
            {
                window.activate_window();
            }
            let id = uuid::Uuid::new_v4();
            let mut quick_pick = None;
            let input = if !request.ask && request.method == "ui.quickPick" {
                let filter =
                    crate::chrome::i18n::Messages::current(cx).text("plugins.interaction.filter");
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(filter));
                quick_pick = quick_pick::QuickPick::new(id, &request, &input, cx);
                if quick_pick.is_none() {
                    request.respond(Err("Invalid quick pick items"));
                    return;
                }
                Some(input)
            } else if !request.ask && request.method == "ui.input" {
                let initial = request.args[1].as_str().unwrap_or_default();
                let challenge = &request.args[2];
                let masked = request.permission == "provider.authentication"
                    && matches!(challenge["kind"].as_str(), Some("password" | "otp"));
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(initial.to_owned())
                        .placeholder(
                            challenge["placeholder"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        )
                        .masked(masked)
                });
                cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
                Some(input)
            } else {
                None
            };
            let close_focus = cx.focus_handle();
            let host_picker = (!request.ask && request.method == "vault.selectHosts").then(|| {
                let owner = self.input_owner;
                cx.new(|cx: &mut Context<TargetPicker>| {
                    cx.on_release(move |picker, cx| {
                        picker.release_inputs(owner, id.as_u64_pair().0, cx);
                    })
                    .detach();
                    TargetPicker::new(id.to_string(), TargetKind::Hosts, true)
                })
            });
            // A guest can finish, time out, or lose permission while the
            // window is idle. Wake the shell without retaining the dialog.
            // Dropping an answered prompt also drops this cancellation waiter.
            let cancellation = request.cancellation.clone();
            let watch = target_watch.clone();
            let dismiss = cx.spawn(async move |this, cx| {
                if let Some(watch) = watch {
                    futures::future::select(
                        std::pin::pin!(cancellation.cancelled()),
                        std::pin::pin!(watch.cancelled()),
                    )
                    .await;
                } else {
                    cancellation.cancelled().await;
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            });
            let connection = if tunnel || (!request.ask && request.method == "vault.requestConnect") {
                let Some(review) = self.connection_review(&request) else {
                    request.respond(Err("Host connection unavailable"));
                    return;
                };
                Some(review)
            } else {
                None
            };
            self.plugin_prompts.push_back(Prompt {
                connection,
                remember_tunnel: tunnel && request.args[0]["durable"] == true,
                _dismiss: dismiss,
                close_focus,
                return_workbench: None,
                needs_initial_focus: true,
                was_ask,
                draft_field,
                terminal_target,
                target_watch,
                host_picker,
                host_approval,
                quick_pick,
                preview: None,
                open_failed: false,
                id,
                request,
                input,
                selected: Vec::new(),
            });
            cx.notify();
            return;
        }
        match request.method {
            "commands.execute" => request.respond(Ok(None)),
            "credentials.createLease" | "credentials.resolveLease" => {
                self.plugin_credential_lease(request, cx)
            }
            "views.open" | "views.setBadge" => self.plugin_view_action(request, window, cx),
            "ui.saveFile"
            | "ui.openFile"
            | "ui.readFileHandle"
            | "ui.writeFileHandle"
            | "ui.closeFileHandle"
            | "ui.bindFileHandle"
            | "ui.reopenFileHandle"
            | "ui.revokeFileBinding" => self.plugin_file_request(request, cx),
            m if m.starts_with("snippets.") => self.plugin_snippet_action(request, cx),
            m if m.starts_with("terminals.") || m.starts_with("workspace.") => {
                self.plugin_terminal_request(request, cx)
            }
            m if m.starts_with("vault.sftp.") => self.plugin_host_sftp_request(request, cx),
            m if m.starts_with("portForward.") => self.plugin_port_forward_request(request, cx),
            m if m.starts_with("vault.") => self.plugin_vault_request(request, cx),
            m if m.starts_with("network.") => self.plugin_network_request(request, cx),
            m if m.starts_with("ai.") || m.starts_with("agent.") => {
                self.plugin_ai_request(request, window, cx)
            }
            m if m.starts_with("selectedContext.") || m.starts_with("context.selected.") => {
                self.plugin_selected_context_request(request, cx)
            }
            _ => request.respond(Err("Unsupported request")),
        }
    }
}

#[cfg(feature = "ui-tests")]
impl Prompt {
    pub(super) fn picker_input_key(&self, cx: &App) -> String {
        self.host_picker
            .as_ref()
            .unwrap()
            .read(cx)
            .search_key(self.id.as_u64_pair().0)
    }
}

#[cfg(test)]
impl Prompt {
    #[cfg(feature = "ui-tests")]
    pub(super) fn asks_terminal(&self, method: &str) -> bool {
        self.request.ask && self.request.method == method
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn asks_snippet(&self, method: &str) -> bool {
        self.request.ask && self.request.method == method && method.starts_with("snippets.")
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn asks_provider(&self, provider: &str, operation: &str) -> bool {
        self.request.ask
            && self.request.method == "providers.invoke"
            && self.request.args[0] == provider
            && self.request.args[1] == operation
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn prompt_input(&self) -> WeakEntity<InputState> {
        self.input.as_ref().unwrap().downgrade()
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn preview_field(&self) -> WeakEntity<TextareaState> {
        self.preview.as_ref().unwrap().field.downgrade()
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn fixture_confirmation(&self, owner: &str) -> &Json {
        assert_eq!(self.request.plugin_id, owner);
        assert_eq!(self.request.method, "ui.confirm");
        assert!(!self.request.ask);
        &self.request.args[0]
    }

    pub(super) fn fixture_copy_asks_permission(&self, expected: &str) -> bool {
        assert_eq!(self.request.plugin_id, "com.binaricat.netcatty-database");
        assert_eq!(self.request.method, "clipboard.writeText");
        assert_eq!(self.request.args[0], expected);
        self.request.ask
    }

    pub(super) fn reviews_fixture_connection(&self, id: &str, mode: &str) -> bool {
        self.request.method == "vault.requestConnect" && self.connection.as_ref()
            .is_some_and(|review| review.host_id == id && review.mode_key == mode)
    }

    pub(super) fn fixture_tunnel_choice(&self) -> bool {
        self.remember_tunnel
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn is_direct_network_request(&self) -> bool {
        matches!(self.request.method, "network.stream.connect" | "network.request")
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn reviews_cloud_probe(&self, host: &str, path: &str, fallback: bool) -> bool {
        let req = &self.request;
        req.ask && req.plugin_id == "com.binaricat.netcatty-database"
            && match req.method {
                "network.request" if !fallback => req.args[0]["url"] == format!("https://{host}:443{path}"),
                "network.stream.connect" if fallback => req.args[0]["endpoint"] == format!("tls://{host}:443"),
                _ => false,
            }
    }

    #[cfg(feature = "ui-tests")]
    pub(super) fn is_fixture_request(&self, endpoint: &str) -> bool {
        let req = &self.request;
        if req.method == "network.stream.connectViaHost" {
            return req.plugin_id == "com.binaricat.netcatty-database"
                && self.connection.as_ref().is_some_and(|review| {
                    review.host_id == "test-ssh" && review.tunnel.as_deref() == Some(endpoint)
                });
        }
        req.ask
            && req.plugin_id == "com.binaricat.netcatty-database"
            && match req.method {
                "network.stream.connect" => req.args[0]["endpoint"] == endpoint,
                "network.request" => req.args[0]["url"].as_str().is_some_and(|url| {
                    url.starts_with(&format!(
                        "http://{}/",
                        endpoint.trim_start_matches("tcp://")
                    ))
                }),
                "secrets.getPlaintext" | "secrets.readOwn" | "secrets.get" | "secrets.set" => {
                    req.args.is_null() && (req.resource.starts_with("secret:netcatty.database.password.v1.")
                        || req.resource.starts_with("secret:netcatty.database.token.v1."))
                }
                "secrets.delete" | "secrets.setIfAbsent" => {
                    req.args.is_null() && req.resource.starts_with("secret:netcatty.database.token.v1.")
                }
                _ => false,
            }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn authentication_urls_limit_plain_http_to_loopback_and_keep_regular_links_https_only() {
    for raw in [
        "http://localhost:8080",
        "http://127.1.2.3/login",
        "http://[::1]/",
    ] {
        let options = json!({"url":raw});
        assert!(external_url(&options, true).is_some());
        assert!(external_url(&options, false).is_none());
    }
    for raw in [
        "http://localhost.example.invalid/",
        "https://user:pass@example.invalid",
        "http://[::2]/",
        "file:///tmp/x",
        "http://example.invalid",
        "javascript:alert(1)",
    ] {
        let options = json!({"url":raw});
        assert!(external_url(&options, true).is_none());
        assert!(external_url(&options, false).is_none());
    }
}
