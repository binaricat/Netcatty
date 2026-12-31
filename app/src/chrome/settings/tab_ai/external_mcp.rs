use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::safety_section::{AiSafetyNumber, safety_number_control};
mod behavior;
mod dialog_order;
mod opener;
use super::*;
use netcatty_transport::external_mcp_loopback::{ExternalMcpMode, shared};

#[cfg(unix)]
mod clients;
pub(super) mod guidance;
mod http_config;
use http_config::{apply, open_http, BIND, HOST, PORT};
mod http_details;
use http_details::http_details;

pub(crate) struct DialogFocus {
    pub(crate) hover: Option<(&'static str, Point<Pixels>, Size<Pixels>)>,
    pub(crate) guidance: FocusHandle,
    pub(crate) loading_guide: FocusHandle,
    pub(crate) copy_guide: FocusHandle,
    pub(crate) dismiss_guide: FocusHandle,
    pub(crate) guide_scroll: ScrollHandle,
    pub(super) guide_reveal: guidance::GuideReveal,
    pub(crate) behavior: FocusHandle,
    pub(crate) focus_on_open: FocusHandle,
    pub(crate) silent: FocusHandle,
    pub(crate) dismiss_behavior: FocusHandle,
    behavior_scroll: ScrollHandle,
    pub(crate) http: FocusHandle,
    pub(crate) http_controls: http_config::HttpFocus,
    pub(crate) clients: FocusHandle,
    #[cfg(unix)]
    pub(crate) client_controls: clients::Controls,
    pub(crate) close: FocusHandle,
}

impl DialogFocus {
    pub(in crate::chrome::settings) fn new(cx: &mut Context<SettingsWindowView>) -> Self {
        Self {
            hover: None,
            guidance: cx.focus_handle(),
            loading_guide: cx.focus_handle(),
            copy_guide: cx.focus_handle(),
            dismiss_guide: cx.focus_handle(),
            guide_scroll: ScrollHandle::new(),
            guide_reveal: Default::default(),
            behavior: cx.focus_handle(),
            focus_on_open: cx.focus_handle(),
            silent: cx.focus_handle(),
            dismiss_behavior: cx.focus_handle(),
            behavior_scroll: ScrollHandle::new(),
            http: cx.focus_handle(),
            http_controls: http_config::HttpFocus::new(cx),
            clients: cx.focus_handle(),
            #[cfg(unix)]
            client_controls: clients::Controls::new(cx),
            close: cx.focus_handle(),
        }
    }
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn dismiss_tool_dialog(
        &mut self, window: &mut Window, cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.state.mcp_dialog.take() else { return };
        self.mcp_focus.guide_reveal = Default::default();
        self.mcp_copy_feedback = None;
        self.mcp_block_copy_failed = None;
        self.open_select_id = None;
        let opener = match dialog {
            Dialog::Behavior => &self.mcp_focus.behavior,
            Dialog::Http { .. } => &self.mcp_focus.http,
            Dialog::Guidance(_) | Dialog::Skills(_) | Dialog::LoadingSkills(_) => &self.mcp_focus.guidance,
            #[cfg(unix)]
            Dialog::Clients(state) => {
                self.mcp_focus.client_controls.remember(&state);
                &self.mcp_focus.clients
            },
            #[cfg(not(unix))]
            Dialog::Clients(_) => &self.mcp_focus.clients,
        };
        window.focus(opener, cx);
        cx.notify();
    }
}

// Keep one timer only while this section is mounted. A quiet refresh must
// never invoke local client discovery, installation or token generation.
struct StatusWatch {
    _task: Task<()>,
}

fn watch_status(window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let settings = cx.weak_entity();
    window.use_keyed_state("external-mcp-status-watch", cx, |_, cx| {
        let snapshot = |cx: &App| {
            let server = shared();
            (
                server.address(),
                server.http_address(),
                crate::shell::ai_context::external_scope::count(cx),
            )
        };
        let mut previous = snapshot(cx);
        let task = cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                let result = settings.update(cx, |view, cx| {
                    let current = snapshot(cx);
                    if previous == current {
                        return;
                    }
                    if previous.0 != current.0 || previous.1 != current.1 {
                        // Applying a new address in this dialog already hides the old
                        // credentials. Don't undo a subsequent reveal on the new endpoint.
                        if let Some(Dialog::Http { saved, revealed, .. }) = &mut view.state.mcp_dialog {
                            let same_endpoint = previous.0 == current.0
                                && current.1.is_some()
                                && current.1 == saved.address().ok();
                            if !same_endpoint {
                                revealed.clear();
                                view.mcp_copy_feedback = None;
                            }
                        } else {
                            view.mcp_copy_feedback = None;
                        }
                    }
                    previous = current;
                    cx.notify();
                });
                if result.is_err() {
                    break;
                }
            }
        });
        StatusWatch { _task: task }
    });
}

pub(super) fn section(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let active = shared().is_running();
    if active || matches!(view.state.mcp_dialog, Some(Dialog::Http { .. })) {
        watch_status(window, cx);
    }
    let mode = view
        .settings_runtime
        .as_ref()
        .map(|s| s.external_mcp_config().mode)
        .unwrap_or_default();
    let temporary = mode == ExternalMcpMode::Temporary;
    let ui = to_ui_tokens(&tokens);
    let status = labels.text(if active {
        "ai.externalMcp.status.running"
    } else {
        "ai.externalMcp.status.disabled"
    });
    let permission = match view.state.ai_permission_mode.setting() {
        "auto" => "ai.safety.permissionMode.auto",
        "observer" => "ai.safety.permissionMode.observer",
        _ => "ai.safety.permissionMode.confirm",
    };
    let rows = vec![
        setting_row(
            &tokens,
            labels.text("ai.externalMcp.title"),
            Some(&labels.text("ai.externalMcp.sessionsExposed").replace(
                "{count}",
                &crate::shell::ai_context::external_scope::count(cx).to_string(),
            )),
            render_toggle(
                "ai-external-mcp-enabled",
                &tokens,
                active,
                |view, _, cx| {
                    if let Some(settings) = view.settings_runtime.as_mut() {
                        if let Err(e) = settings.toggle_external_mcp(&TokioRuntime::handle(cx)) {
                            crate::chrome::overlays::toast_error(e, None);
                        }
                        cx.refresh_windows();
                    }
                },
                cx,
            ),
        ).at_setting("ai-external-mcp", view, cx),
        div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(16.))
            .py(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(labels.text("ai.externalMcp.permissionMode.label")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(20.))
                            .text_color(tokens.muted_foreground)
                            .child(labels.text("ai.externalMcp.permissionMode.hint")),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(px(192.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(labels.text(permission)),
            )
            .into_any_element(),
        setting_row(
            &tokens,
            labels.text("ai.toolSettings.behavior"),
            Some(labels.text(if temporary {
                "ai.externalMcp.mode.temporary"
            } else {
                "ai.externalMcp.mode.persistent"
            })),
            view.tool_opener("ai-configure-behavior", labels.text("ai.toolSettings.configureBehavior"), &view.mcp_focus.behavior, cx, SettingsWindowView::open_behavior),
        )
        .at_setting("ai-external-mcp-behavior", view, cx)
        .at_setting("ai-external-mcp-approval-alert", view, cx),
    ];
    let prefs = view
        .settings_runtime
        .as_ref()
        .map(|s| s.http_preferences())
        .unwrap_or_default();
    let header = |title: &'static str, status: &'static str| {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(section_header(&tokens, title))
            .child(
                div()
                    .rounded(px(14.))
                    .bg(tokens.muted)
                    .px(px(10.))
                    .py(px(2.))
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.muted_foreground)
                    .child(status),
            )
    };
    let note = |text: &'static str| {
        div()
            .text_size(px(12.))
            .line_height(px(20.))
            .text_color(tokens.muted_foreground)
            .child(text)
    };
    let help = [
        "ai.externalMcp.usage.title",
        "ai.externalMcp.usage.keepRunning",
        "ai.toolSettings.localClient",
        "ai.externalMcp.usage.permissions",
        "ai.externalMcp.http.warning",
    ]
    .map(|key| labels.text(key))
    .join("\n");
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(header(labels.text("ai.externalMcp.title"), status).min_h(px(32.)).mb(px(-8.)))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(note(labels.text("ai.externalMcp.description"))),
                )
                .child(
                    div()
                        .id("ai-mcp-help")
                        .flex_shrink_0()
                        .text_color(tokens.muted_foreground)
                        .tooltip(move |w, cx| {
                            netcatty_ui::controls::nc_tooltip_builder(help.clone(), ui)(w, cx)
                        })
                        .child(Icon::new(IconName::Info).size(px(13.))),
                ),
        )
        .child(setting_card(&tokens, rows))
        .child(header(
            labels.text("ai.externalMcp.http.title"),
            labels.text(if shared().http_address().is_some() {
                "ai.externalMcp.http.listening"
            } else {
                "ai.externalMcp.http.notListening"
            }),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .mt(px(-8.))
                .child(note(labels.text("ai.externalMcp.http.description")))
                .child(note(labels.text("ai.externalMcp.http.legacySseNote"))),
        )
        .child(div().mt(px(-8.)).child(setting_card(
            &tokens,
            vec![setting_row(
                &tokens,
                labels.text(if prefs.enabled {
                    "ai.toolSettings.httpOn"
                } else {
                    "ai.toolSettings.httpOff"
                }),
                Some(if prefs.allow_custom_bind {
                    labels.text("ai.externalMcp.http.warning")
                } else {
                    labels.text("ai.toolSettings.loopback")
                }),
                view.tool_opener("ai-configure-http", labels.text("ai.toolSettings.configureHttp"), &view.mcp_focus.http, cx, open_http),
            ).at_setting("ai-external-mcp-http", view, cx)],
        )))
        .child(setting_card(
            &tokens,
            vec![setting_row(
                &tokens,
                labels.text("ai.externalMcp.clientConfiguration"),
                Some(labels.text("ai.externalMcp.clientConfiguration.description")),
                div()
                    .debug_selector(|| "ai-configure-clients-btn".into())
                    .child(
                        view.tool_opener("ai-configure-clients", labels.text("ai.toolSettings.configureClients"), &view.mcp_focus.clients, cx, |view, w, cx| {
                                #[cfg(unix)]
                                clients::open(view, w, cx);
                                #[cfg(not(unix))]
                                {
                                    w.focus(&view.mcp_focus.close, cx);
                                    let id = view.settings_runtime.as_ref()
                                        .and_then(|s| s.client_profile())
                                        .unwrap_or_else(uuid::Uuid::new_v4);
                                    view.state.mcp_dialog = Some(Dialog::Clients(id));
                                }
                                cx.notify();
                            }),
                    ),
            ).at_setting("ai-external-mcp-client-configuration", view, cx)],
        ))
        .into_any_element()
}

use netcatty_transport::external_mcp_loopback::HttpPreferences;
pub(in crate::chrome::settings) enum Dialog {
    Behavior,
    Http {
        saved: HttpPreferences,
        _subscriptions: Vec<Subscription>,
        details: bool,
        revealed: std::collections::HashSet<&'static str>,
        enabled: bool,
        custom: bool,
        error: Option<http_config::HttpError>,
    },
    Guidance(guidance::Prompt),
    #[cfg(unix)]
    Clients(clients::State),
    #[cfg(not(unix))]
    Clients(uuid::Uuid),
    LoadingSkills(uuid::Uuid),
    Skills(Option<std::path::PathBuf>),
}

pub(in crate::chrome::settings) fn dialog(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let state = view.state.mcp_dialog.as_ref()?;
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let title = match state {
        Dialog::Behavior => "ai.toolSettings.behavior",
        Dialog::Http { .. } => "ai.externalMcp.http.title",
        Dialog::LoadingSkills(_) | Dialog::Skills(_) => "ai.toolAccess.skills.file",
        Dialog::Guidance(_) => "ai.toolAccess.mcpPrompt.title",
        Dialog::Clients(_) => "ai.externalMcp.clientConfiguration",
    };
    let base = NcDialog::new("ai-mcp-dialog", labels.text(title), &ui)
        .width(672.)
        .backdrop_alpha(0.)
        .title_font_size(18.)
        .close_button(16., 16., 24.)
        .header_padding(24., 24., 12., 24.)
        .content_padding(0., 24., 24., 24.)
        .footer_padding(16., 24., 16., 24.)
        .scroll_within_viewport(32.)
        .when(window.viewport_size().width < px(640.), |base| base.radius(0.))
        .when(matches!(state, Dialog::Guidance(_) | Dialog::Skills(_) | Dialog::LoadingSkills(_)), |base| {
            let scroll = &view.mcp_focus.guide_scroll;
            base.confirm_keyboard(&view.mcp_focus.dismiss_guide, cx.listener(guidance::handle_key))
                .track_body_scroll(scroll)
                .when(scroll.max_offset().y > px(0.), |base| base.content_padding(0., 34., 24., 24.))
        })
        // Settings handles Escape in order (select, then dialog) and restores focus.
        .dismiss_on_escape(false)
        .on_close(cx.listener(|v, _, w, cx| {
            v.dismiss_tool_dialog(w, cx);
        }));
    let close = NcButton::new("ai-mcp-close", &ui)
        .track_focus(&view.mcp_focus.close)
        .when(window.viewport_size().width < px(640.), |button| button.full_width())
        .accessibility_label(labels.text("common.close"))
        .height(px(40.))
        .variant(NcButtonVariant::Outline)
        .label(labels.text("common.close"))
        .on_click(cx.listener(|v, _, w, cx| {
            if matches!(&v.state.mcp_dialog, Some(Dialog::Http { .. })) {
                apply(v, w, cx);
                if matches!(
                    &v.state.mcp_dialog,
                    Some(Dialog::Http { error: Some(_), .. })
                ) {
                    return;
                }
            }
            v.dismiss_tool_dialog(w, cx);
        }));
    let divided = |rows: Vec<AnyElement>| {
        let mut body = div().w_full().flex().flex_col();
        for (i, row) in rows.into_iter().enumerate() {
            if i != 0 {
                body = body.child(div().h(px(1.)).w_full().bg(tokens.border));
            }
            body = body.child(row);
        }
        body
    };
    match state {
        Dialog::Behavior => {
            let temporary = view
                .settings_runtime
                .as_ref()
                .is_none_or(|s| s.external_mcp_config().mode == ExternalMcpMode::Temporary);
            let mut order = vec![view.select_trigger("ai-external-mcp-mode", cx)];
            let mut rows = vec![setting_row(
                &tokens,
                labels.text("ai.externalMcp.mode"),
                Some(labels.text("ai.externalMcp.mode.description")),
                render_select_dropdown(
                    "ai-external-mcp-mode",
                    view,
                    &tokens,
                    if temporary { "temporary" } else { "persistent" },
                    &[
                        ("temporary", labels.text("ai.externalMcp.mode.temporary")),
                        ("persistent", labels.text("ai.externalMcp.mode.persistent")),
                    ],
                    144.0,
                    |view, value, _, cx| {
                        let mode = if value.as_ref() == "persistent" {
                            ExternalMcpMode::Persistent
                        } else {
                            ExternalMcpMode::Temporary
                        };
                        if let Some(settings) = view.settings_runtime.as_mut() {
                            if let Err(e) = settings.set_mcp_availability(Some(mode), None) {
                                crate::chrome::overlays::toast_error(e.to_string(), None);
                            }
                        }
                        cx.notify();
                    },
                    cx,
                ),
            )];
            if temporary {
                let (field, focus) = safety_number_control(AiSafetyNumber::McpIdle, view, window, cx);
                order.push(focus);
                rows.push(setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.idleTimeout"),
                    Some(labels.text("ai.externalMcp.idleTimeout.description")),
                    field,
                ));
            }

            if let Some(runtime) = view.settings_runtime.as_ref() {
                // The main scroll target is the Behavior row behind this dialog.
                // Highlight the alert choice locally without moving the parent pane.
                order.insert(0, view.select_trigger("ai-mcp-alert", cx));
                let alert = setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.approvalAlert"),
                    Some(labels.text("ai.externalMcp.approvalAlert.description")),
                    render_select_dropdown(
                        "ai-mcp-alert",
                        view,
                        &tokens,
                        runtime.mcp_alert(),
                        &[
                            ("always", labels.text("ai.externalMcp.approvalAlert.always")),
                            (
                                "unfocused",
                                labels.text("ai.externalMcp.approvalAlert.unfocused"),
                            ),
                            ("off", labels.text("ai.externalMcp.approvalAlert.off")),
                        ],
                        160.,
                        |view, value, _, cx| {
                            if let Some(s) = view.settings_runtime.as_mut() {
                                if let Err(e) = s.set_mcp_alert(&value) {
                                    crate::chrome::overlays::toast_error(e.to_string(), None);
                                }
                            }
                            cx.notify();
                        },
                        cx,
                    ),
                );
                rows.insert(
                    0,
                    div()
                        .debug_selector(|| "mcp-approval-alert-choice".into())
                        .when(
                            view.highlighted_anchor_id == Some("ai-external-mcp-approval-alert"),
                            |el| el.rounded_md().bg(tokens.primary.alpha(0.12)),
                        )
                        .child(alert)
                        .into_any_element(),
                );
                rows.push(setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.focusOnHostOpen"),
                    Some(labels.text("ai.externalMcp.focusOnHostOpen.description")),
                    render_toggle(
                        "ai-mcp-focus",
                        &tokens,
                        runtime.mcp_focus(),
                        |view, _, cx| {
                            if let Some(s) = view.settings_runtime.as_mut() {
                                if let Err(e) = s.set_mcp_focus(!s.mcp_focus()) {
                                    crate::chrome::overlays::toast_error(e.to_string(), None);
                                }
                            }
                            cx.notify();
                        },
                        cx,
                    ).labelled_focus(view.mcp_focus.focus_on_open.clone(), labels.text("ai.externalMcp.focusOnHostOpen")),
                ));
                rows.push(setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.silentSessions"),
                    Some(labels.text("ai.externalMcp.silentSessions.description")),
                    render_toggle(
                        "ai-mcp-silent",
                        &tokens,
                        runtime.mcp_silent(),
                        |view, _, cx| {
                            if let Some(s) = view.settings_runtime.as_mut() {
                                if let Err(e) = s.set_mcp_silent(!s.mcp_silent()) {
                                    crate::chrome::overlays::toast_error(e.to_string(), None);
                                }
                            }
                            cx.notify();
                        },
                        cx,
                    ).labelled_focus(view.mcp_focus.silent.clone(), labels.text("ai.externalMcp.silentSessions")),
                ));
                let (field, focus) = safety_number_control(AiSafetyNumber::SessionIdle, view, window, cx);
                order.extend([view.mcp_focus.focus_on_open.clone(), view.mcp_focus.silent.clone(), focus]);
                rows.push(setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.sessionIdleTimeout"),
                    Some(labels.text("ai.externalMcp.sessionIdleTimeout.description")),
                    field,
                ));
            }
            let (base, body) = behavior::keyboard(base, divided(rows), order, view, cx);
            Some(
                base.header_padding(21., 24., 10., 24.).description(labels.text("ai.toolSettings.immediate"))
                    .child(body)
                    .footer(close)
                    .into_any_element(),
            )
        }
        Dialog::Http {
            details,
            saved,
            enabled,
            custom,
            error,
            ..
        } => {
            let controls = &view.mcp_focus.http_controls;
            let base = base.when(controls.scroll.max_offset().y > px(0.), |dialog| {
                dialog.content_padding(0., 34., 24., 24.)
            });
            let mut tab = dialog_order::TabOrder::default();
            let mut order = vec![controls.enable.clone()];
            let mut rows = vec![setting_row(
                &tokens,
                labels.text("ai.externalMcp.http.enable"),
                None,
                render_toggle(
                    "ai-http-enable",
                    &tokens,
                    *enabled,
                    |v, w, cx| {
                        if let Some(Dialog::Http { enabled, .. }) = &mut v.state.mcp_dialog {
                            *enabled = !*enabled;
                            apply(v, w, cx);
                        }
                    },
                    cx,
                ).labelled_focus(controls.enable.clone(), labels.text("ai.externalMcp.http.enable")),
            )];
            {
                let input = UiInputRegistry::ensure(PORT, "", "47391", window, cx);
                let focus = input.read(cx).focus_handle(cx);
                order.extend([focus.clone(), controls.bind.clone()]);
                let port_field = input.clone();
                let step = move |up: bool, w: &mut Window, cx: &mut App| {
                    port_field.read(cx).focus_handle(cx).focus(w, cx);
                    let current = port_field.read(cx).value().trim().parse::<i64>().unwrap_or_default();
                    let next = current.saturating_add(if up { 1 } else { -1 }).clamp(1024, 65535);
                    UiInputRegistry::set_value(PORT, &next.to_string(), w, cx);
                };
                let keyboard = step.clone();
                let port_field = input.clone();
                rows.push(setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.http.port"),
                    Some(labels.text("ai.externalMcp.http.portHint")),
                    div().id("ai-http-port").relative().group("ai-http-port").w(px(96.)).debug_selector(|| "ai-http-port".into())
                        .capture_key_down(move |event, window, cx| {
                            if !port_field.read(cx).focus_handle(cx).is_focused(window)
                                || port_field.read(cx).is_composing()
                                || event.keystroke.modifiers != Default::default()
                            {
                                return;
                            }
                            let up = match event.keystroke.key.as_str() {
                                "up" => true,
                                "down" => false,
                                _ => return,
                            };
                            keyboard(up, window, cx);
                            cx.stop_propagation();
                            window.prevent_default();
                        })
                        .child(NcInput::new(&input, &ui)
                        .aria_label(labels.text("ai.externalMcp.http.port"))
                        .size(NcInputSize::HostField).right_padding(px(23.))
                        .height(px(30.)).padding_x(px(8.)).font_size(px(14.))
                        .error(error.as_ref().is_some_and(|e| e.field == Some(PORT))))
                        .child(div().absolute().right(px(8.)).top(px(5.)).child(
                            super::number_stepper::buttons("ai-http-port", &ui, focus, window, cx, step)
                        )),
                ));
                rows.push(setting_row(
                    &tokens,
                    labels.text("ai.externalMcp.http.allowCustomBind"),
                    Some(labels.text("ai.externalMcp.http.allowCustomBind.description")),
                    render_toggle(
                        "ai-http-bind",
                        &tokens,
                        *custom,
                        |v, w, cx| {
                            if let Some(Dialog::Http { custom, .. }) = &mut v.state.mcp_dialog {
                                *custom = !*custom;
                                apply(v, w, cx);
                            }
                        },
                        cx,
                    ).labelled_focus(controls.bind.clone(), labels.text("ai.externalMcp.http.allowCustomBind")),
                ));
                if *custom {
                    let draft = UiInputRegistry::value(window.window_handle().window_id(), BIND, cx);
                    let wildcard = |s: &str| s.trim().parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_unspecified());
                    for (id, label, placeholder) in [
                        (BIND, "ai.externalMcp.http.listenAddress", "ai.externalMcp.http.listenAddress.placeholder"),
                        (HOST, "ai.externalMcp.http.clientHost", "ai.externalMcp.http.clientHost.placeholder"),
                    ] {
                        if id == HOST && !wildcard(&draft) && !(saved.allow_custom_bind && wildcard(&saved.listen_address)) {
                            continue;
                        }
                        let input = UiInputRegistry::ensure(id, "", labels.text(placeholder), window, cx);
                        order.push(input.read(cx).focus_handle(cx));
                        rows.push(setting_row(
                            &tokens,
                            labels.text(label),
                            (id == HOST).then(|| labels.text("ai.externalMcp.http.clientHost.description")),
                            div().debug_selector(move || id.into()).w(px(144.)).child(
                                NcInput::new(&input, &ui).aria_label(labels.text(label))
                                    .size(NcInputSize::HostField).height(px(30.)).padding_x(px(8.)).font_size(px(14.))
                                    .monospace(true)
                                    .error(error.as_ref().is_some_and(|e| e.field == Some(id))),
                            ),
                        ));
                    }
                }
            }
            let hint = |key: &'static str| {
                div()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(tokens.muted_foreground)
                    .child(labels.text(key).to_string())
            };
            let operation = error.as_ref().filter(|e| e.field.is_none());
            let mut dialog = base
                .header_padding(21., 24., 14., 24.)
                .content_gap(16.)
                .description(labels.text("ai.toolSettings.immediate"))
                .when(operation.is_some() || view.mcp_http_copy_failed, |dialog| {
                    let retryable = operation.is_some_and(|problem| problem.retryable);
                    if retryable {
                        tab.controls.push(controls.retry.clone());
                    }
                    dialog.child(
                        div().id("ai-http-operation-error").track_focus(&controls.error).role(gpui_kit::Role::Alert).flex().flex_col().gap(px(8.)).mb(px(8.))
                            .text_size(px(12.)).text_color(tokens.destructive)
                            .when_some(operation, |el, problem| el.child(problem.message.clone()))
                            .when(view.mcp_http_copy_failed, |el| el.child(
                                div().debug_selector(|| "ai-http-copy-error".into())
                                    .child(labels.text("ai.externalMcp.copyFailed"))
                            ))
                            .when(retryable, |el| el.child(
                                NcButton::new("ai-http-retry", &ui)
                                    .track_focus(&controls.retry)
                                    .height(px(36.))
                                    .variant(NcButtonVariant::Outline)
                                    .accessibility_label(labels.text("ai.toolSettings.retry"))
                                    .label(labels.text("ai.toolSettings.retry"))
                                    .on_click(cx.listener(|v, _, w, cx| apply(v, w, cx))),
                            )),
                    )
                })
                .child(hint("ai.externalMcp.http.description"))
                .child(tab.rows(divided(rows), order))
                .when(*custom, |dialog| dialog.child(hint("ai.externalMcp.http.warning").text_color(rgb(0xf59e0b))))
                .child(hint("ai.externalMcp.http.wslHint"))
                .when(*enabled && !shared().is_running(), |dialog| dialog.child(
                    hint("ai.externalMcp.http.requiresExternalMcp").text_color(rgb(0xf59e0b))))
                .when_some(error.as_ref().filter(|e| e.field.is_some()), |dialog, problem| {
                    dialog.child(div().id("ai-http-field-error").role(gpui_kit::Role::Alert).text_size(px(12.))
                        .text_color(tokens.destructive).child(problem.message.clone()))
                })
                .child(tab.row(div().child(
                    div()
                        .id("ai-http-details")
                        .track_focus(&controls.details)
                        .tab_index(0)
                        .role(gpui_kit::Role::Button)
                        .aria_expanded(*details)
                        .aria_label(labels.text("ai.toolSettings.connectionDetails"))
                        .debug_selector(|| "ai-http-details".into())
                        .w_full()
                        .cursor_pointer()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(20.))
                        .mb(px(19.))
                        .child(format!(
                            "{}  {}",
                            if *details { "▼" } else { "▶" },
                            labels.text("ai.toolSettings.connectionDetails")
                        ))
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(Dialog::Http { details, revealed, .. }) = &mut v.state.mcp_dialog {
                                revealed.clear();
                                *details = !*details;
                            }
                            cx.notify();
                        })),
                ), std::slice::from_ref(&controls.details)));
            if *details {
                dialog = dialog.child(http_details(saved, view, &mut tab, cx));
            }
            Some(tab.attach(dialog, &controls.scroll, &controls.dismiss, &view.mcp_focus.close, cx)
                .footer(close).into_any_element())
        }
        Dialog::Guidance(prompt) => Some(base.child(guidance::render(prompt, view, cx)).footer(close).into_any_element()),
        Dialog::LoadingSkills(_) => Some(base.track_title_focus(&view.mcp_focus.loading_guide).child(labels.text("systemManager.common.loading")).footer(close).into_any_element()),
        Dialog::Skills(files) => {
            let path = files.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let mut body = div().flex().flex_col().gap(px(12.))
                .text_size(px(12.)).line_height(px(20.)).text_color(tokens.muted_foreground)
                .child(labels.text("ai.toolAccess.skills.description"))
                .child(super::tools_section::copyable_code_block(
                    "cli-skill-file", Some(labels.text("ai.toolAccess.skills.file")),
                    path.clone(), view, cx, move |_, _| Some(path.clone()),
                ));
            if files.is_some() {
                body = body.child(div().font_family(MONO_FONT_FAMILY)
                    .text_color(tokens.muted_foreground.alpha(0.8)).child("netcatty-tool-cli"));
            } else {
                body = body.child(div().text_color(rgb(0xf59e0b))
                    .debug_selector(|| "ai-skill-unavailable".into())
                    .child(labels.text("ai.toolAccess.skills.unavailable")));
            }
            Some(base.child(body).footer(close).into_any_element())
        }
        #[cfg(unix)]
        Dialog::Clients(client) => {
            let mut tab = dialog_order::TabOrder::default();
            let body = clients::render(client, view, &mut tab, cx);
            let f = &view.mcp_focus.client_controls;
            let base = base.when(f.scroll.max_offset().y > px(0.), |dialog| {
                dialog.content_padding(0., 34., 24., 24.)
            });
            Some(tab.attach(base, &f.scroll, &f.dismiss, &view.mcp_focus.close, cx)
                .child(body).footer(close).into_any_element())
        },
        #[cfg(not(unix))]
        Dialog::Clients(id) => {
            let mut body = div().debug_selector(|| "mcp-connection-details".into())
                .flex().flex_col().gap(px(10.));
            let exe = std::env::current_exe()
                .ok()
                .and_then(|p| p.into_os_string().into_string().ok());
            if let Some(exe) = exe {
                let cmd = format!("{exe:?} --tool-cli capabilities --json");
                body = body.child(super::tools_section::copyable_code_block(
                    "cli-caps",
                    Some(labels.text("ai.externalMcp.cliCommand")),
                    cmd.clone(), view, cx, move |_, _| Some(cmd.clone()),
                ));
                if let Some(address) = shared().address().filter(|a| a.ip().is_loopback()) {
                    let id = *id;
                    let config = stdio_config(&exe, id);
                    body =
                        body.child(labels.text("ai.toolSettings.localClient"))
                            .child(super::tools_section::copyable_code_block(
                                "stdio-config",
                                Some("MCP · stdio"),
                                config.clone(),
                                view, cx,
                                move |view, cx| {
                                    if shared().address() != Some(address) { return None; }
                                    view.settings_runtime.as_mut()?
                                        .enable_client_profile(id, &TokioRuntime::handle(cx)).ok()?;
                                    Some(config.clone())
                                },
                            ));
                } else {
                    body = body.child(labels.text("ai.externalMcp.http.requiresExternalMcp"));
                }
            }
            if let Some(prefs) = view
                .settings_runtime
                .as_ref()
                .filter(|_| shared().http_address().is_some())
                .map(|s| s.http_preferences())
            {
                body = body.child(http_details(&prefs, view, &mut dialog_order::TabOrder::default(), cx));
            } else {
                body = body.child(
                    NcButton::new("ai-http-open", &ui)
                        .label(labels.text("ai.toolSettings.configureHttp"))
                        .on_click(cx.listener(|v, _, w, cx| open_http(v, w, cx))),
                );
            }
            Some(base.child(body).into_any_element())
        }
    }
}

#[cfg(not(unix))]
fn stdio_config(exe: &str, id: uuid::Uuid) -> String {
    serde_json::to_string_pretty(&json!({"mcpServers":{"netcatty":{
        "command":exe,"args":["--mcp-stdio", "--client-profile", id]
    }}}))
    .unwrap()
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn scroll_http_to_end(&self) {
        let scroll = &self.mcp_focus.http_controls.scroll;
        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
    }

    pub(crate) fn http_secret_visible(&self) -> bool {
        matches!(&self.state.mcp_dialog, Some(Dialog::Http { revealed, .. }) if !revealed.is_empty())
    }

    pub(crate) fn center_tool_capture(&mut self, button_y: Pixels) {
        // Match the reference fixture's scrollIntoView({block:"center"}).
        let scroll = &self.settings_focus.scroll;
        let centered = scroll.offset().y + scroll.bounds().center().y - button_y;
        scroll.set_offset(point(px(0.), centered.min(px(0.))));
    }

    pub(crate) fn capture_mcp_dialog(
        &mut self,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match name {
            #[cfg(unix)]
            "clients" => clients::open(self, w, cx),
            "privacy" => crate::chrome::settings::ai_privacy::open(self, w, cx),
            "prompt" => self.state.mcp_dialog = Some(Dialog::Guidance(guidance::Prompt::new(self))),
            "skills" => self.state.mcp_dialog = Some(guidance::skills(self, w, cx)),
            "skill-unavailable" => {
                w.focus(&self.mcp_focus.close, cx);
                self.state.mcp_dialog = Some(Dialog::Skills(None));
            }
            "behavior" => self.open_behavior(w, cx),
            "http" => open_http(self, w, cx),
            _ => self.state.mcp_dialog = None,
        }
    }
}
