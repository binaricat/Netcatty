use super::*;

/// Render the 28px non-blocking `TerminalDisconnectedNotice` at the bottom of the pane.
pub fn render_disconnected_notice<F>(
    message: &str,
    hint: Option<&str>,
    colors: &TerminalChromeColors,
    on_focus: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let tooltip = message.to_owned();
    div()
        .id("terminal-disconnected-notice")
        .debug_selector(|| "terminal-disconnected-notice".into())
        .absolute().bottom(px(4.)).left(px(4.)).right(px(4.))
        .h(px(DISCONNECTED_NOTICE_HEIGHT)).px(px(8.)).rounded(px(4.))
        .border_1().border_color(colors.border).bg(colors.topbar_bg)
        .flex().items_center().gap(px(8.)).overflow_hidden().text_size(px(11.))
        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_focus(window, cx);
        })
        .child(div().flex_shrink_0().size(px(6.)).rounded_full().bg(colors.status_disconnected))
        .child(div().id("disconnected-message").flex_1().min_w_0().truncate().text_color(colors.surface_fg)
            .tooltip(move |w,cx| gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(w,cx))
            .child(gpui_kit::component::live_region::LiveRegion::new("disconnect-status",message.to_owned()).truncate()))
        .when_some(hint, |row, hint| row.child(div().flex_shrink_0()
            .debug_selector(|| "terminal-disconnected-enter-hint".into())
            .text_color(colors.surface_fg.opacity(0.62)).child(SharedString::from(hint.to_owned()))))
        .into_any_element()
}


pub(super) fn effective_session_distro<'a>(distro: Option<&'a str>, protocol: &str) -> Option<&'a str> {
    distro.or_else(|| protocol.eq_ignore_ascii_case("local").then_some(std::env::consts::OS))
}

pub fn render_terminal_distro_avatar(distro: Option<&str>, protocol: &str, edge_px: f32) -> AnyElement {
    crate::distro_avatar::render_sized_host_badge(
        effective_session_distro(distro, protocol),
        Some(protocol),
        None,
        edge_px,
        (edge_px * 0.25).clamp(4.0, 12.0),
        (edge_px * 0.5).clamp(10.0, 22.0),
    ).into_any_element()
}

/// Format the non-chain protocol+address subtitle (`TerminalConnectionDialog.test.ts:258-291`).
/// - `plugin:*` -> `"Plugin connection"` (never `"{providerId}:22"`).
/// - `et` -> ensures ET port (defaults to `2022` when no port specified).
pub fn format_connection_address_line(address: &str, protocol: &str) -> String {
    let p_lower = protocol.trim().to_ascii_lowercase();
    if p_lower.starts_with("plugin:") {
        return "Plugin connection".to_string();
    }
    let proto_upper = if p_lower.is_empty() {
        "SSH".to_string()
    } else {
        p_lower.to_ascii_uppercase()
    };
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return proto_upper;
    }
    if p_lower == "et" && !trimmed.contains(':') {
        return format!("ET {trimmed}:2022");
    }
    format!("{proto_upper} {trimmed}")
}

/// Official `resolveChainProgressAddressLine` (`TerminalConnectionDialog.tsx` +
/// `TerminalConnectionDialog.test.ts:196-256`):
/// - Jump hops (`current_hop < total_hops`) always show `"SSH <hop_address>"`.
/// - Final hop keeps the target's protocol & port (e.g. `"ET 10.0.0.5:2022"`).
/// - Missing hop address falls back to the target line.
pub fn resolve_chain_progress_address_line(
    chain: &ChainProgress,
    target_address: &str,
    protocol: &str,
) -> String {
    let target_line = format_connection_address_line(target_address, protocol);
    let is_final_hop = chain.current_hop >= chain.total_hops;
    if is_final_hop {
        return target_line;
    }
    if let Some(hop_addr) = chain
        .current_host_address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("SSH {hop_addr}");
    }
    target_line
}

/// Compute `(first_segment_pct, second_segment_pct)` in `0.0..=1.0` from real `progress_value`
/// (`0..=100`) and `second_segment_unlocked` (`TerminalConnectionDialog.tsx:264-305`,
/// `TerminalConnectionDialog.test.ts:158-174`).
pub fn connection_stepper_segment_widths_from_progress(
    status: SessionStatus,
    prompt: Option<&TerminalPrompt>,
    progress_value: impl Into<f64>,
    second_segment_unlocked: bool,
) -> (f32, f32) {
    let progress_value = progress_value.into() as f32;
    let is_host_key = matches!(prompt, Some(TerminalPrompt::HostKeyVerify { .. }));
    let is_auth = matches!(
        prompt,
        Some(
            TerminalPrompt::Password { .. }
                | TerminalPrompt::Passphrase { .. }
                | TerminalPrompt::KeyboardInteractive { .. }
                | TerminalPrompt::FidoTouch { .. }
        )
    );
    if is_auth {
        return (0.0, 0.0);
    }
    if is_host_key {
        return (1.0, 0.0);
    }
    let should_complete = matches!(
        status,
        SessionStatus::Connected | SessionStatus::Disconnected | SessionStatus::Error
    );
    if should_complete {
        return (1.0, 1.0);
    }
    let first = (progress_value * 2.0 / 100.0).clamp(0.0, 1.0);
    let target_second = ((progress_value - 50.0) * 2.0 / 100.0).clamp(0.0, 1.0);
    let second = if second_segment_unlocked {
        target_second
    } else {
        0.0
    };
    (first, second)
}

/// Compute `(first_segment_pct, second_segment_pct)` in `0.0..=1.0` for the 3-stage
/// `TerminalConnectionDialog` stepper (`Plug -> Fingerprint -> Terminal`), matching
/// `TerminalConnectionDialog.tsx:264-271`.
///
/// `phase` is an indeterminate `[0.0..=1.0]` animation progress value while connecting.
pub fn connection_stepper_segment_widths(
    status: SessionStatus,
    prompt: Option<&TerminalPrompt>,
    phase: f32,
) -> (f32, f32) {
    let is_host_key = matches!(prompt, Some(TerminalPrompt::HostKeyVerify { .. }));
    let is_auth = matches!(
        prompt,
        Some(
            TerminalPrompt::Password { .. }
                | TerminalPrompt::Passphrase { .. }
                | TerminalPrompt::KeyboardInteractive { .. }
                | TerminalPrompt::FidoTouch { .. }
        )
    );
    if is_auth {
        return (0.0, 0.0);
    }
    if is_host_key {
        return (1.0, 0.0);
    }
    match status {
        SessionStatus::Connected | SessionStatus::Disconnected | SessionStatus::Error => (1.0, 1.0),
        SessionStatus::Connecting | SessionStatus::Reconnecting => {
            let p = phase.clamp(0.0, 1.0);
            let seg1 = (p * 2.0).clamp(0.0, 1.0);
            let seg2 = ((p - 0.5) * 2.0).clamp(0.0, 0.92);
            (seg1, seg2)
        }
    }
}

pub(super) fn render_connection_log_list(
    logs: &[String],
    error: Option<&str>,
    colors: &TerminalChromeColors,
) -> AnyElement {
    let emerald = hex_rgb(0x00bc7d);
    // Keep padding INSIDE the scrollable log body (`p-2.5 pb-4 pr-4`, TerminalConnectionDialog.test.ts:176-194).
    let mut rows = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pt(px(10.0))
        .pl(px(10.0))
        .pb(px(16.0))
        .pr(px(16.0))
        .text_xs()
        .text_color(colors.surface_fg.opacity(0.90));

    for (i,line) in logs.iter().enumerate() {
        let marker=format!("connection-log-row-{i}");
        rows = rows.child(
            div().debug_selector(move||marker)
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(
                    div()
                        .mt(px(6.4))
                        .h(px(6.0))
                        .w(px(6.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(emerald),
                )
                .child(div().min_w_0().flex_1().line_height(px(20.)).child(SharedString::from(line.clone()))),
        );
    }
    if let Some(err) = error.filter(|e|!e.is_empty()) {
            rows = rows.child(
                div().id("connection-log-error").debug_selector(||"connection-log-error".into()).role(gpui_kit::Role::Alert)
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .text_color(colors.status_disconnected)
                    .child(
                        div()
                            .mt(px(6.4))
                            .h(px(6.0))
                            .w(px(6.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(colors.status_disconnected),
                    )
                    .child(div().min_w_0().flex_1().line_height(px(20.)).child(SharedString::from(err.to_string()))),
            );
    }

    div()
        .debug_selector(|| "connection-log-frame".into())
        .w_full()
        .overflow_hidden()
        .rounded(px(6.4))
        .border_1()
        .border_color(colors.border.opacity(0.35))
        .bg(colors.surface_bg.opacity(0.4))
        .child(
            div()
                .id("terminal-connection-log-list")
                .debug_selector(|| "terminal-connection-log-list".into())
                .w_full()
                .max_h(px(176.0))
                .overflow_y_scroll()
                .child(rows),
        )
        .into_any_element()
}

pub(super) fn render_modal_password_field<F: Fn(&mut Window, &mut App) + 'static>(
    input: &Entity<InputState>,
    revealed: bool,
    colors: &TerminalChromeColors,
    on_toggle_mask: F,
) -> AnyElement {
    render_login_secret(input, revealed, colors, false, on_toggle_mask)
}

pub(super) fn render_login_secret<F: Fn(&mut Window, &mut App) + 'static>(
    input: &Entity<InputState>,
    revealed: bool,
    colors: &TerminalChromeColors,
    disabled: bool,
    on_toggle_mask: F,
) -> AnyElement {
    let hover_fg = colors.surface_fg;
    div().debug_selector(|| "connection-password-frame".into())
        .w_full()
        .h(px(38.0))
        .pl(px(10.0))
        .pr(px(6.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_bg)
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_sm()
        .text_color(colors.surface_fg)
        .child(
            div()
                .debug_selector(||"connection-password-input".into())
                .flex_1()
                .min_w_0()
                .child(Input::new(input).appearance(false).disabled(disabled)),
        )
        .child(
            div()
                .id("connection-auth-toggle-mask")
                .debug_selector(move || if disabled {
                    "connection-password-disabled".into()
                } else if revealed {
                    "connection-password-hide".into()
                } else {
                    "connection-password-show".into()
                })
                .h(px(28.0))
                .w(px(28.0))
                .flex_shrink_0()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .text_color(colors.muted_fg)
                .when(disabled, |eye| eye.opacity(0.5))
                .when(!disabled, |eye| eye.cursor_pointer()
                    .hover(move |s| s.text_color(hover_fg))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                        cx.stop_propagation();
                        on_toggle_mask(w, cx);
                    }))
                .child(
                    Icon::new(if revealed {
                        IconName::EyeOff
                    } else {
                        IconName::Eye
                    })
                    .size(px(15.0)),
                ).a11y_disabled(disabled),
        )
        .into_any_element()
}

pub(super) fn render_outline_small_btn<F: Fn(&mut Window, &mut App) + 'static>(
    label: impl Into<SharedString>,
    colors: &TerminalChromeColors,
    on_click: F,
) -> AnyElement {
    let hover_bg = colors.toolbar_btn_hover;
    let label = label.into();
    let selector = label.clone();
    div()
        .id(SharedString::from(format!("connection-action-{label}")))
        .debug_selector(move || format!("connection-action-{selector}"))
        .role(gpui_kit::Role::Button)
        .aria_label(label.clone())
        .focusable()
        .tab_index(0)
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(6.4))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_bg.opacity(0.50))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.surface_fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label)
        .into_any_element()
}

pub(super) fn render_ghost_small_btn<F: Fn(&mut Window, &mut App) + 'static>(
    label: impl Into<SharedString>,
    colors: &TerminalChromeColors,
    on_click: F,
) -> AnyElement {
    let hover_bg = colors.toolbar_btn_hover;
    let label = label.into();
    let selector = label.clone();
    div()
        .id(SharedString::from(format!("connection-action-{label}")))
        .debug_selector(move || format!("connection-action-{selector}"))
        .role(gpui_kit::Role::Button)
        .aria_label(label.clone())
        .focusable()
        .tab_index(0)
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(6.4))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.muted_fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label)
        .into_any_element()
}

/// Transient UI state for the inline `TerminalAuthDialog` (`TerminalAuthDialog.tsx`, `04b-050..058`).
#[derive(Debug, Clone, Default)]
pub struct AuthDialogUiProps<'a> {
    pub can_submit: bool,
    pub method: TerminalAuthMethod,
    pub retry_message: Option<&'a str>,
    pub keys: &'a [TerminalAuthKeyOption],
    pub identities: &'a [TerminalAuthIdentityOption],
    pub selected_key_id: Option<&'a str>,
    pub selected_identity_id: Option<&'a str>,
    pub key_dropdown_open: bool,
    pub identity_dropdown_open: bool,
    pub submit_menu_open: bool,
}


impl TerminalAuthMethod {
    /// Both the host probe and the terminal display the active secret at index 1.
    /// Swap its editor together with its visibility, never copy one secret into another.
    pub fn switch_login_tab(
        &mut self,
        next: Self,
        inputs: &mut [Entity<InputState>],
        revealed: &mut [bool],
        keys: &[TerminalAuthKeyOption],
        selected: Option<&str>,
    ) {
        if inputs.len() != 3 || revealed.len() != 3 {
            return;
        }
        if (next == Self::Password) != (*self == Self::Password) {
            inputs.swap(1, 2);
            revealed.swap(1, 2);
        }
        *self = if next == Self::Key
            && keys.iter().any(|key| key.is_certificate && Some(key.id.as_str()) == selected)
        {
            Self::Certificate
        } else {
            next
        };
    }
}
