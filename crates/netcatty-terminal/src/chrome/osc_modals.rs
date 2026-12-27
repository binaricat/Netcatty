use super::*;

/// Render the OSC 52 clipboard read confirmation modal (`TerminalView.tsx:1293-1313`).
pub fn render_osc52_read_prompt_modal<F>(
    messages: netcatty_ui::i18n::Messages,
    viewport_width: Pixels,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let title = messages.text("terminal.osc52.readPrompt.title");
    let desc = messages.text("terminal.osc52.readPrompt.desc");
    let deny_label = messages.text("terminal.osc52.readPrompt.deny");
    let allow_label = messages.text("terminal.osc52.readPrompt.allow");

    let on_backdrop = on_action.clone();
    let on_esc = on_action.clone();
    let on_deny = on_action.clone();
    let on_allow = on_action;

    let mut backdrop = hex_rgb(0x000000);
    backdrop.a = 0.45;
    let hover_bg = colors.toolbar_btn_hover;

    let card = div()
        .id("osc52-read-prompt-dialog")
        .debug_selector(|| "osc52-read-prompt-dialog".into())
        .role(gpui_kit::Role::Dialog)
        .aria_label(title)
        .w(px(384.0).min((viewport_width - px(32.0)).max(px(1.0))))
        .rounded(px(12.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                window.prevent_default();
                cx.stop_propagation();
                on_esc(TerminalChromeAction::RespondOsc52Read(false), window, cx);
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .h(px(32.0))
                        .w(px(32.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(colors.accent.opacity(0.12))
                        .text_color(colors.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Clipboard).size(px(16.0))),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.surface_fg)
                        .child(title),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_fg)
                .child(desc),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .pt(px(4.0))
                .child(
                    div()
                        .id("osc52-read-deny")
                        .debug_selector(|| "osc52-read-deny".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(deny_label)
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.surface_bg.opacity(0.50))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_deny(TerminalChromeAction::RespondOsc52Read(false), window, cx);
                        })
                        .child(deny_label),
                )
                .child(
                    div()
                        .id("osc52-read-allow")
                        .debug_selector(|| "osc52-read-allow".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(allow_label)
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .bg(colors.accent)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hex_rgb(0xffffff))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.90))
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_allow(TerminalChromeAction::RespondOsc52Read(true), window, cx);
                        })
                        .child(allow_label),
                ),
        );

    deferred(
        div()
            .id("osc52-read-prompt-backdrop")
            .debug_selector(|| "osc52-read-prompt-backdrop".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_backdrop(TerminalChromeAction::RespondOsc52Read(false), window, cx);
            })
            .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(card),
    )
    .with_priority(20)
    .into_any_element()
}

/// Render the OSC 8 hyperlink navigation confirmation modal (`createXTermRuntime.ts:708-710`).
pub fn render_osc8_link_confirm_modal<F>(
    uri: &str,
    messages: netcatty_ui::i18n::Messages,
    viewport_width: Pixels,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let cancel_label = messages.text("common.cancel");
    let continue_label = messages.text("common.continue");
    let on_backdrop = on_action.clone();
    let on_esc = on_action.clone();
    let on_cancel = on_action.clone();
    let on_confirm = on_action;

    let mut backdrop = hex_rgb(0x000000);
    backdrop.a = 0.45;
    let hover_bg = colors.toolbar_btn_hover;

    let card = div()
        .id("osc8-link-confirm-dialog")
        .debug_selector(|| "osc8-link-confirm-dialog".into())
        .role(gpui_kit::Role::Dialog)
        .aria_label("Open External Link")
        .w(px(448.0).min((viewport_width - px(32.0)).max(px(1.0))))
        .rounded(px(12.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                window.prevent_default();
                cx.stop_propagation();
                on_esc(TerminalChromeAction::RespondOsc8Link(false), window, cx);
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .h(px(32.0))
                        .w(px(32.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(colors.status_connecting.opacity(0.14))
                        .text_color(colors.status_connecting)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::ShieldAlert).size(px(16.0))),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.surface_fg)
                        .child("Open External Link"),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_fg)
                .child("Do you want to navigate to this link? WARNING: This link could potentially be dangerous."),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .rounded(px(6.4))
                .border_1()
                .border_color(colors.border)
                .bg(colors.surface_bg)
                .px(px(10.0))
                .py(px(8.0))
                .font_family("monospace")
                .text_xs()
                .text_color(colors.surface_fg)
                .child(SharedString::from(uri.to_owned())),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .pt(px(4.0))
                .child(
                    div()
                        .id("osc8-link-cancel")
                        .debug_selector(|| "osc8-link-cancel".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(cancel_label)
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.surface_bg.opacity(0.50))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_cancel(TerminalChromeAction::RespondOsc8Link(false), window, cx);
                        })
                        .child(cancel_label),
                )
                .child(
                    div()
                        .id("osc8-link-confirm")
                        .debug_selector(|| "osc8-link-confirm".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(continue_label)
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .bg(colors.accent)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hex_rgb(0xffffff))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.90))
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_confirm(TerminalChromeAction::RespondOsc8Link(true), window, cx);
                        })
                        .child(continue_label),
                ),
        );

    deferred(
        div()
            .id("osc8-link-confirm-backdrop")
            .debug_selector(|| "osc8-link-confirm-backdrop".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_backdrop(TerminalChromeAction::RespondOsc8Link(false), window, cx);
            })
            .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(gpui_kit::MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(card),
    )
    .with_priority(20)
    .into_any_element()
}

/// Target shell rc files updated by the OSC 7 setup helper (`osc7Setup.ts:3-7`).
pub const OSC7_SETUP_TARGETS: [&str; 3] = [
    "~/.bashrc",
    "${ZDOTDIR:-~}/.zshrc",
    "~/.config/fish/config.fish",
];

/// Modal confirming OSC 7 directory-tracking shell hook installation (`TerminalView.tsx:1351-1385`).
pub fn render_osc7_setup_modal<F>(
    status: SessionStatus,
    running: bool,
    messages: netcatty_ui::i18n::Messages,
    viewport_width: Pixels,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    osc7_setup_modal(None, status, running, messages, viewport_width, None, colors, on_action)
}

pub(crate) fn osc7_setup_modal<F>(
    handles: Option<[gpui_kit::FocusHandle; 3]>,
    status: SessionStatus,
    running: bool,
    messages: netcatty_ui::i18n::Messages,
    viewport_width: Pixels,
    viewport_height: Option<Pixels>,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let title = messages.text("terminal.osc7Setup.title");
    let desc = messages.text("terminal.osc7Setup.desc");
    let targets_label = messages.text("terminal.osc7Setup.targets");
    let cancel_label = messages.text("common.cancel");
    let run_label = if running {
        messages.text("terminal.osc7Setup.running")
    } else {
        messages.text("terminal.osc7Setup.run")
    };
    let run_disabled = status != SessionStatus::Connected || running;

    let on_backdrop = on_action.clone();
    let on_esc = on_action.clone();
    let on_cancel = on_action.clone();
    let on_run = on_action;
    let on_close = on_run.clone();
    let accent = colors.accent;
    let ring = move |style: gpui_kit::StyleRefinement| style.shadow(vec![
        gpui_kit::BoxShadow::new(px(0.), px(0.), accent).spread_radius(px(2.)),
    ]);
    let keys = handles.clone();
    let hover_bg = colors.toolbar_btn_hover;

    let mut target_chips = div().flex().flex_wrap().gap(px(8.0));
    for (idx, target) in OSC7_SETUP_TARGETS.iter().enumerate() {
        target_chips = target_chips.child(
            div()
                .debug_selector(move || format!("osc7-setup-target-{idx}"))
                .rounded(px(4.0))
                .bg(colors.surface_bg)
                .px(px(8.0))
                .py(px(4.0))
                .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                .text_size(px(11.0)).line_height(px(16.5))
                .text_color(colors.surface_fg)
                .child(*target),
        );
    }

    let mut run_btn = div()
        .id("osc7-setup-run")
        .debug_selector(|| "osc7-setup-run".into())
        .role(gpui_kit::Role::Button)
        .aria_label(run_label)
        .h(px(40.0))
        .px(px(16.0))
        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
        .bg(if run_disabled {
            colors.accent.opacity(0.45)
        } else {
            colors.accent
        })
        .text_color(hex_rgb(0xffffff))
        .text_size(px(14.0)).line_height(px(20.0))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .when(!run_disabled, |b| b.cursor_pointer().focusable().tab_index(0)
            .when_some(handles.as_ref(), |b, h| b.track_focus(&h[1])).focus_visible(ring))
        .child(run_label);
    if !run_disabled {
        run_btn = run_btn.on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_run(TerminalChromeAction::ConfirmOsc7Setup, window, cx);
        });
    }
    let run_btn = run_btn.a11y_disabled(run_disabled);

    let card = div()
        .id("osc7-setup-dialog")
        .debug_selector(|| "osc7-setup-dialog".into())
        .relative()
        .role(gpui_kit::Role::Dialog)
        .aria_label(title)
        .w(px(640.0).min((viewport_width - px(32.0)).max(px(1.0))))
        .mx(px(16.0))
        .when_some(viewport_height, |d, h| d.max_h((h - px(24.)).max(px(1.))).overflow_y_scroll())
        .rounded(px(netcatty_ui::tokens::RADIUS_LG))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_bg)
        .p(px(24.0))
        .shadow(netcatty_ui::tokens::UiTokens::standard_dialog_shadow())
        .flex()
        .flex_col()
        .gap(px(16.0))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .capture_key_down(move |ev, window, cx| {
            let key = ev.keystroke.key.as_str();
            if key == "escape" {
                window.prevent_default();
                cx.stop_propagation();
                on_esc(TerminalChromeAction::DismissOsc7Setup, window, cx);
                return;
            }
            let Some(h) = &keys else { return };
            let Some(current) = h.iter().position(|handle| handle.is_focused(window)) else { return };
            window.prevent_default();
            cx.stop_propagation();
            if !ev.is_held && matches!(key, "enter" | "space") {
                if current != 1 {
                    on_esc(TerminalChromeAction::DismissOsc7Setup, window, cx);
                } else if !run_disabled {
                    on_esc(TerminalChromeAction::ConfirmOsc7Setup, window, cx);
                }
            }
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(18.0)).line_height(px(24.75))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.surface_fg)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(14.0)).line_height(px(20.0))
                        .text_color(colors.muted_fg)
                        .child(desc),
                ),
        )
        .child(
            div()
                .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                .border_1()
                .border_color(colors.border.opacity(0.70))
                .bg(colors.toolbar_btn_hover.opacity(0.35))
                .p(px(12.0))
                .child(
                    div()
                        .mb(px(8.0))
                        .text_size(px(12.0)).line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_fg)
                        .child(targets_label),
                )
                .child(target_chips),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    div()
                        .id("osc7-setup-cancel")
                        .debug_selector(|| "osc7-setup-cancel".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(cancel_label)
                        .focusable()
                        .tab_index(0)
                        .when_some(handles.as_ref(), |b, h| b.track_focus(&h[0]))
                        .focus_visible(ring)
                        .h(px(40.0))
                        .px(px(16.0))
                        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                        .bg(colors.toolbar_btn_active)
                        .text_color(colors.surface_fg)
                        .text_size(px(14.0)).line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_cancel(TerminalChromeAction::DismissOsc7Setup, window, cx);
                        })
                        .child(cancel_label),
                )
                .child(run_btn),
        )
        .child(
            div().id("osc7-setup-close").debug_selector(|| "osc7-setup-close".into())
                .role(gpui_kit::Role::Button).aria_label(messages.text("common.close"))
                .absolute().top(px(16.)).right(px(16.)).size(px(24.)).rounded(px(6.))
                .flex().items_center().justify_center()
                .focusable().tab_index(0)
                .when_some(handles.as_ref(), |b, h| b.track_focus(&h[2]))
                .focus_visible(ring)
                .cursor_pointer().text_color(colors.muted_fg).hover(move |s| s.bg(hover_bg))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_close(TerminalChromeAction::DismissOsc7Setup, w, cx);
                })
                .child(Icon::new(IconName::X).size(px(16.))),
        );

    let backdrop = div()
            .id("osc7-setup-backdrop")
            .debug_selector(|| "osc7-setup-backdrop".into())
            .map(|d| match viewport_height {
                Some(h) => d.relative().w(viewport_width).h(h),
                None => d.absolute().inset_0(),
            })
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_backdrop(TerminalChromeAction::DismissOsc7Setup, window, cx);
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(card);
    // Match the window-level dialog portal even when opened from a split.
    let overlay = if viewport_height.is_some() {
        gpui_kit::anchored()
            .position(gpui_kit::point(px(0.),px(0.)))
            .child(backdrop)
            .into_any_element()
    } else {
        backdrop.into_any_element()
    };
    deferred(overlay)
    .with_priority(20)
    .into_any_element()
}

/// Modal confirming an OSC 7337 remote external-editor open request (`TerminalView.tsx:1316-1349`).
pub fn render_osc7337_confirm_modal<F>(
    req: &crate::engine::Osc7337ExternalEditorRequest,
    messages: netcatty_ui::i18n::Messages,
    viewport_width: Pixels,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    use crate::engine::Osc7337Decision;
    let title = messages.format(
        "terminal.externalEditor.prompt.title",
        &[("editor", req.editor_label.as_str())],
    );
    let desc = messages.format(
        "terminal.externalEditor.prompt.desc",
        &[
            ("host", req.host_label.as_str()),
            ("editor", req.editor_label.as_str()),
        ],
    );
    let deny_label = messages.text("terminal.externalEditor.prompt.deny");
    let allow_once_label = messages.text("terminal.externalEditor.prompt.allowOnce");
    let always_trust_label = messages.text("terminal.externalEditor.prompt.alwaysTrust");

    let on_esc = on_action.clone();
    let on_deny = on_action.clone();
    let on_allow_once = on_action.clone();
    let on_always_trust = on_action;
    let backdrop = colors.surface_bg.opacity(0.60);
    let hover_bg = colors.toolbar_btn_hover;

    let card = div()
        .id("osc7337-confirm-dialog")
        .debug_selector(|| "osc7337-confirm-dialog".into())
        .role(gpui_kit::Role::Dialog)
        .aria_label(title.clone())
        .w(px(448.0).min((viewport_width - px(32.0)).max(px(1.0))))
        .mx(px(16.0))
        .rounded(px(netcatty_ui::tokens::RADIUS_LG))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .p(px(16.0))
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                window.prevent_default();
                cx.stop_propagation();
                on_esc(
                    TerminalChromeAction::RespondOsc7337(Osc7337Decision::Deny),
                    window,
                    cx,
                );
            }
        })
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.surface_fg)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(colors.muted_fg)
                .child(desc),
        )
        .child(
            div()
                .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                .border_1()
                .border_color(colors.border.opacity(0.70))
                .bg(colors.toolbar_btn_hover.opacity(0.40))
                .px(px(10.0))
                .py(px(6.0))
                .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                .text_size(px(12.0))
                .text_color(colors.surface_fg)
                .child(SharedString::from(req.remote_path.clone())),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .pt(px(4.0))
                .child(
                    div()
                        .id("osc7337-deny")
                        .debug_selector(|| "osc7337-deny".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(deny_label)
                        .focusable()
                        .tab_index(0)
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.toolbar_btn_hover)
                        .text_color(colors.surface_fg)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_deny(
                                TerminalChromeAction::RespondOsc7337(Osc7337Decision::Deny),
                                window,
                                cx,
                            );
                        })
                        .child(deny_label),
                )
                .child(
                    div()
                        .id("osc7337-allow-once")
                        .debug_selector(|| "osc7337-allow-once".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(allow_once_label)
                        .focusable()
                        .tab_index(0)
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                        .border_1()
                        .border_color(colors.border)
                        .text_color(colors.surface_fg)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_allow_once(
                                TerminalChromeAction::RespondOsc7337(Osc7337Decision::AllowOnce),
                                window,
                                cx,
                            );
                        })
                        .child(allow_once_label),
                )
                .child(
                    div()
                        .id("osc7337-always-trust")
                        .debug_selector(|| "osc7337-always-trust".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(always_trust_label)
                        .focusable()
                        .tab_index(0)
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                        .bg(colors.accent)
                        .text_color(hex_rgb(0xffffff))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_always_trust(
                                TerminalChromeAction::RespondOsc7337(Osc7337Decision::AlwaysTrust),
                                window,
                                cx,
                            );
                        })
                        .child(always_trust_label),
                ),
        );

    deferred(
        div()
            .id("osc7337-confirm-backdrop")
            .debug_selector(|| "osc7337-confirm-backdrop".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(card),
    )
    .with_priority(20)
    .into_any_element()
}

pub(super) fn modal_btn<F: Fn(&mut Window, &mut App) + 'static>(
    label: &'static str,
    primary: bool,
    colors: &TerminalChromeColors,
    on_click: F,
) -> AnyElement {
    div()
        .debug_selector(move || format!("connection-action-{label}"))
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .bg(if primary {
            colors.accent
        } else {
            colors.toolbar_btn_hover
        })
        .text_color(if primary {
            hex_rgb(0xffffff)
        } else {
            colors.surface_fg
        })
        .text_xs()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label)
        .into_any_element()
}

