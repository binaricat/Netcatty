use super::*;
use crate::chrome::settings::sidebar_search::SearchTarget as _;

#[derive(Clone, Copy)]
pub(super) enum AiSafetyNumber {
    McpIdle,
    SessionIdle,
    ResponseIdle,
    CommandTimeout,
    Iterations,
    OutputLimit,
    MessageCap,
}
impl AiSafetyNumber {
    fn id(self) -> &'static str {
        match self {
            Self::McpIdle => "ai-mcp-idle",
            Self::SessionIdle => "ai-mcp-session-idle",
            Self::ResponseIdle => "ai-response-idle",
            Self::CommandTimeout => "ai-cmd-timeout",
            Self::Iterations => "ai-max-iter",
            Self::OutputLimit => "ai-output-cap",
            Self::MessageCap => "ai-chat-history-message-cap",
        }
    }
    fn value(self, view: &SettingsWindowView) -> u32 {
        match self {
            Self::SessionIdle => view
                .settings_runtime
                .as_ref()
                .map_or(480, |s| s.ai_session_idle_minutes()),
            Self::McpIdle => view.settings_runtime.as_ref().map_or(10, |s| {
                (s.external_mcp_config().idle_timeout_ms / 60_000) as u32
            }),
            Self::ResponseIdle => view.state.ai_response_idle_sec,
            Self::CommandTimeout => view.state.ai_command_timeout_sec,
            Self::Iterations => view.state.ai_max_iterations,
            Self::OutputLimit => view.state.ai_tool_output_max_chars,
            Self::MessageCap => view
                .settings_runtime
                .as_ref()
                .map_or(200, |s| s.settings().ai.session_message_cap() as u32),
        }
    }
    fn normalize(self, raw: i64) -> Option<u32> {
        if matches!(self, Self::McpIdle | Self::SessionIdle) {
            return Some(raw.clamp(1, 1440) as u32);
        }
        if matches!(self, Self::MessageCap) {
            return Some(raw.clamp(50, 2000) as u32);
        }
        if matches!(self, Self::OutputLimit) {
            return Some(raw.clamp(
                MIN_AI_TOOL_OUTPUT_MAX_CHARS.into(),
                MAX_AI_TOOL_OUTPUT_MAX_CHARS.into(),
            ) as u32);
        }
        if matches!(self, Self::Iterations) && raw <= 0 {
            return None;
        }
        let max = if matches!(self, Self::Iterations) {
            MAX_AI_MAX_ITERATIONS
        } else {
            MAX_AI_COMMAND_TIMEOUT_SEC
        };
        Some(raw.clamp(1, max.into()) as u32)
    }
    fn save(self, view: &mut SettingsWindowView, value: u32, cx: &mut Context<SettingsWindowView>) {
        if self.value(view) == value {
            return;
        }
        if let Some(runtime) = view.settings_runtime.as_mut() {
            if matches!(self, Self::SessionIdle) {
                if let Err(error) = runtime.set_ai_session_idle_minutes(value) {
                    crate::chrome::overlays::toast_error(error.to_string(), None);
                }
                cx.notify();
                return;
            }
            if matches!(self, Self::McpIdle) {
                if let Err(error) = runtime.set_mcp_availability(None, Some(value)) {
                    crate::chrome::overlays::toast_error(error.to_string(), None);
                }
                cx.notify();
                return;
            }
            if let Err(error) = runtime.update_settings(|s| match self {
                Self::McpIdle | Self::SessionIdle => unreachable!(),
                Self::ResponseIdle => {
                    s.ai.extras
                        .insert("responseIdleTimeout".into(), serde_json::json!(value));
                }
                Self::CommandTimeout => s.ai.command_timeout = value,
                Self::Iterations => s.ai.max_iterations = value,
                Self::MessageCap => {
                    s.ai.extras.insert("sessionMessageCap".into(), value.into());
                }
                Self::OutputLimit => {
                    s.ai.extras
                        .insert("toolOutputMaxChars".into(), value.into());
                }
            }) {
                crate::chrome::overlays::toast_error(error.to_string(), None);
                return;
            }
        }
        match self {
            Self::ResponseIdle => view.state.ai_response_idle_sec = value,
            Self::CommandTimeout => view.state.ai_command_timeout_sec = value,
            Self::Iterations => view.state.ai_max_iterations = value,
            Self::McpIdle | Self::SessionIdle | Self::MessageCap => {}
            Self::OutputLimit => view.state.ai_tool_output_max_chars = value,
        }
        cx.notify();
    }
}

pub(super) struct AiSafetyField {
    pub(super) input: Entity<gpui_kit::component::input::InputState>,
    pub(super) _subscription: Subscription,
}

pub(super) fn safety_number_field(
    kind: AiSafetyNumber,
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    safety_number_control(kind, view, window, cx).0
}

pub(super) fn safety_number_control(
    kind: AiSafetyNumber,
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> (AnyElement, FocusHandle) {
    use gpui_kit::component::input::{InputEvent, InputState};
    let value = kind.value(view);
    let id = kind.id();
    let minutes = matches!(kind, AiSafetyNumber::McpIdle | AiSafetyNumber::SessionIdle);
    let settings = cx.weak_entity();
    let field = window.use_keyed_state(
        SharedString::from(format!("settings-number-{id}")),
        cx,
        |w, cx| {
            let input = cx.new(|cx| {
                let mut f = InputState::new(w, cx);
                f.set_value(value.to_string(), w, cx);
                f
            });
            let sub = cx.subscribe_in(
                &input,
                w,
                move |_: &mut AiSafetyField, input, event, w, cx| {
                    let text = input.read(cx).value().to_string();
                    if matches!(event, InputEvent::Change) {
                        if let Ok(raw) = text.trim().parse::<i64>() {
                            if let Some(n) = kind.normalize(raw) {
                                if matches!(kind, AiSafetyNumber::OutputLimit)
                                    && raw != i64::from(n)
                                {
                                    return;
                                }
                                let _ = settings.update(cx, |view, cx| kind.save(view, n, cx));
                                if raw != i64::from(n) {
                                    input.update(cx, |f, cx| f.set_value(n.to_string(), w, cx));
                                }
                            }
                        }
                    } else if matches!(event, InputEvent::Blur)
                        || (matches!(kind, AiSafetyNumber::OutputLimit)
                            && matches!(event, InputEvent::PressEnter { .. }))
                    {
                        if matches!(kind, AiSafetyNumber::OutputLimit) {
                            if let Some(value) = text
                                .trim()
                                .parse::<f64>()
                                .ok()
                                .filter(|v| v.is_finite())
                                .and_then(|v| kind.normalize(v.round() as i64))
                            {
                                let _ = settings.update(cx, |view, cx| kind.save(view, value, cx));
                            }
                        }
                        if let Some(settings) = settings.upgrade() {
                            let saved = kind.value(settings.read(cx)).to_string();
                            if text != saved {
                                input.update(cx, |f, cx| f.set_value(saved, w, cx));
                            }
                        }
                    }
                },
            );
            AiSafetyField {
                input,
                _subscription: sub,
            }
        },
    );
    let ui = to_ui_tokens(&view.tokens(cx));
    let input = field.read(cx).input.clone();
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    let change = {
        let input = input.clone();
        let settings = cx.weak_entity();
        move |increment: bool, w: &mut Window, cx: &mut App| {
            input.read(cx).focus_handle(cx).focus(w, cx);
            let step = if matches!(kind, AiSafetyNumber::OutputLimit) {
                1000
            } else {
                1
            };
            let raw = input
                .read(cx)
                .value()
                .parse::<i64>()
                .unwrap_or(value.into());
            let next = if increment {
                raw.div_euclid(step).saturating_add(1).saturating_mul(step)
            } else {
                raw.saturating_sub(1).div_euclid(step).saturating_mul(step)
            };
            if let Some(n) = kind.normalize(next) {
                let _ = settings.update(cx, |view, cx| kind.save(view, n, cx));
                input.update(cx, |field, cx| field.set_value(n.to_string(), w, cx));
            }
        }
    };
    let keyboard = change.clone();
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let label = labels.text(match kind {
        AiSafetyNumber::McpIdle => "ai.externalMcp.idleTimeout",
        AiSafetyNumber::SessionIdle => "ai.externalMcp.sessionIdleTimeout",
        AiSafetyNumber::ResponseIdle => "ai.safety.responseIdleTimeout",
        AiSafetyNumber::CommandTimeout => "ai.safety.commandTimeout",
        AiSafetyNumber::Iterations => "ai.safety.maxIterations",
        AiSafetyNumber::OutputLimit => "ai.safety.toolOutputMaxChars",
        AiSafetyNumber::MessageCap => "ai.chatHistory.messageCap",
    });
    let editor = div()
        .id(id)
        .debug_selector(move || id.into())
        .w(px(if matches!(kind, AiSafetyNumber::OutputLimit) {
            96.
        } else {
            80.
        }))
        .h(px(if minutes { 30. } else { 36. }))
        .px(px(if minutes { 8. } else { 12. }))
        .rounded(px(6.))
        .border_1()
        .border_color(if focused { ui.ring } else { ui.input })
        .bg(ui.background)
        .flex()
        .items_center()
        .on_mouse_down(MouseButton::Left, {
            let input = input.clone();
            move |_, w, cx| input.read(cx).focus_handle(cx).focus(w, cx)
        })
        .group(id)
        .capture_key_down(move |e, w, cx| {
            if e.keystroke.modifiers != Default::default() {
                return;
            }
            let up = match e.keystroke.key.as_str() {
                "up" => true,
                "down" => false,
                _ => return,
            };
            keyboard(up, w, cx);
            w.prevent_default();
            cx.stop_propagation();
        })
        .child(
            div().flex_1().min_w_0().child(
                gpui_kit::component::input::Input::new(&input)
                    .aria_label(label)
                    .appearance(false)
                    .p_0()
                    .text_align(if minutes {
                        TextAlign::Left
                    } else {
                        TextAlign::Right
                    })
                    .text_size(px(14.)),
            ),
        )
        .child(super::number_stepper::buttons(
            id,
            &ui,
            input.read(cx).focus_handle(cx),
            window,
            cx,
            change,
        ));
    let unit = match kind {
        AiSafetyNumber::McpIdle | AiSafetyNumber::SessionIdle => {
            Some("ai.externalMcp.idleTimeout.minutes")
        }
        AiSafetyNumber::ResponseIdle => Some("ai.safety.responseIdleTimeout.unit"),
        AiSafetyNumber::CommandTimeout => Some("ai.safety.commandTimeout.unit"),
        AiSafetyNumber::Iterations => None,
        AiSafetyNumber::MessageCap => Some("ai.chatHistory.messageCap.unit"),
        AiSafetyNumber::OutputLimit => Some("ai.safety.toolOutputMaxChars.unit"),
    };
    let row = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(editor)
        .when_some(unit, |row, key| {
            row.child(
                div()
                    .text_size(px(12.))
                    .text_color(ui.muted_foreground)
                    .child(labels.text(key)),
            )
        })
        .into_any_element();
    (row, input.read(cx).focus_handle(cx))
}

pub(in crate::chrome::settings) fn history_message_cap(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    safety_number_field(AiSafetyNumber::MessageCap, view, window, cx)
}

pub(super) fn render_safety_subtab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let tokens = view.tokens(cx);
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let mode_options = [
        ("observer", labels.text("ai.safety.permissionMode.observer")),
        ("confirm", labels.text("ai.safety.permissionMode.confirm")),
        ("auto", labels.text("ai.safety.permissionMode.auto")),
    ];
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(section_header(&tokens, labels.text("ai.safety.title")).min_h(px(32.)))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(setting_card(
                    &tokens,
                    vec![
                        setting_row(
                            &tokens,
                            labels.text("ai.safety.permissionMode"),
                            Some(labels.text("ai.safety.permissionMode.description")),
                            div().w(px(256.)).child(render_select_dropdown(
                                "ai-permission-mode",
                                view,
                                &tokens,
                                view.state.ai_permission_mode.setting(),
                                &mode_options,
                                256.,
                                |view, chosen, _, cx| {
                                    use crate::chrome::side_panel::state::{
                                        AiPermissionMode, ChatPermissionChanged,
                                    };
                                    let mode = AiPermissionMode::from_setting(&chosen);
                                    if let Some(settings) = view.settings_runtime.as_mut() {
                                        if let Err(error) = settings.update_settings(|s| {
                                            s.ai.global_permission_mode = mode.setting().into();
                                        }) {
                                            crate::chrome::overlays::toast_error(
                                                error.to_string(),
                                                None,
                                            );
                                            return;
                                        }
                                        cx.set_global(ChatPermissionChanged(
                                            settings.root_dir().into(),
                                            mode,
                                        ));
                                    }
                                    view.state.ai_permission_mode = mode;
                                    cx.notify();
                                },
                                cx,
                            )),
                        )
                        .at_setting("ai-safety-permission-mode", view, cx),
                        setting_row(
                            &tokens,
                            labels.text("ai.safety.responseIdleTimeout"),
                            Some(labels.text("ai.safety.responseIdleTimeout.description")),
                            safety_number_field(AiSafetyNumber::ResponseIdle, view, window, cx),
                        )
                        .at_setting(
                            "ai-safety-response-idle-timeout",
                            view,
                            cx,
                        ),
                        setting_row(
                            &tokens,
                            labels.text("ai.safety.commandTimeout"),
                            Some(labels.text("ai.safety.commandTimeout.description")),
                            safety_number_field(AiSafetyNumber::CommandTimeout, view, window, cx),
                        )
                        .at_setting("ai-safety-command-timeout", view, cx),
                        setting_row(
                            &tokens,
                            labels.text("ai.safety.maxIterations"),
                            Some(labels.text("ai.safety.maxIterations.description")),
                            safety_number_field(AiSafetyNumber::Iterations, view, window, cx),
                        )
                        .at_setting("ai-safety-max-iterations", view, cx),
                        setting_row(
                            &tokens,
                            labels.text("ai.safety.toolOutputMaxChars"),
                            Some(labels.text("ai.safety.toolOutputMaxChars.description")),
                            safety_number_field(AiSafetyNumber::OutputLimit, view, window, cx),
                        )
                        .at_setting(
                            "ai-safety-tool-output-max-chars",
                            view,
                            cx,
                        ),
                    ],
                ))
                .child(super::blocklist::render(view, window, cx))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(tokens.muted_foreground)
                        .child(labels.text("ai.safety.note")),
                ),
        )
}
