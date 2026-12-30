use super::*;

mod keys;
mod clipboard;
mod scaling;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbar_popover<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    host_id: &str,
    protocol: HostProtocol,
    host_title: &str,
    hostname: &str,
    port: u16,
    resolution_label: &str,
    popover: RemoteDesktopToolbarPopover,
    status: SessionStatus,
    recording: bool,
    stopping_recording: bool,
    session_ui: &RemoteDesktopSessionUi,
    telemetry: &RemoteDesktopTelemetry,
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))] shared_folders: &[RemoteDesktopSharedFolder],
    #[cfg(any(target_os = "linux", target_os = "macos", windows))] drives: Option<netcatty_transport::remote_desktop::DriveControl>,
    ai_state: &RemoteDesktopAiControlState,
    audit_count: usize,
    live_frame: Option<Arc<DesktopSurface>>,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let is_rdp = protocol == HostProtocol::Rdp;
    let sid_dismiss = session_id.to_string();
    let weak_dismiss = cx.weak_entity();

    let (align_right, left_px, body): (bool, f32, AnyElement) = match popover {
        RemoteDesktopToolbarPopover::SpecialKeys => keys::menu(
            tokens, ui_tokens, session_id, protocol, session_ui, on_action, cx,
        ),
        RemoteDesktopToolbarPopover::Display => scaling::menu(
            tokens, ui_tokens, session_id, is_rdp, session_ui, resolution_label,
            status == SessionStatus::Connected, on_action, cx,
        ),
        RemoteDesktopToolbarPopover::Clipboard => clipboard::menu(
            ui_tokens, session_id, session_ui, is_rdp, status == SessionStatus::Connected, on_action, cx,
        ),
        other @ (RemoteDesktopToolbarPopover::SharedFolders
        | RemoteDesktopToolbarPopover::Audio
        | RemoteDesktopToolbarPopover::Telemetry) => render_toolbar_popover_tools(
            tokens,
            ui_tokens,
            session_id,
            host_id,
            protocol,
            resolution_label,
            other,
            status,
            session_ui,
            telemetry,
            #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
            shared_folders,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            drives,
            on_action,
            cx,
        ),
        other => render_toolbar_popover_actions(
            tokens,
            ui_tokens,
            session_id,
            protocol,
            host_title,
            hostname,
            port,
            resolution_label,
            other,
            status,
            recording,
            stopping_recording,
            session_ui,
            ai_state,
            audit_count,
            live_frame,
            on_action,
            cx,
        ),
    };

    let trigger = { let t=session_ui.triggers.borrow(); t.get(&popover).or_else(||t.get(&RemoteDesktopToolbarPopover::Overflow)).copied() };
    let body = if (cfg!(any(target_os = "linux", target_os = "macos", windows)) && popover == RemoteDesktopToolbarPopover::SharedFolders) || matches!(popover, RemoteDesktopToolbarPopover::Overflow | RemoteDesktopToolbarPopover::SpecialKeys | RemoteDesktopToolbarPopover::Display) {
        // The overflow list tracks individual controls for keyboard scrolling.
        body
    } else {
        ToolbarPanel {
            id: format!("rd-panel-{session_id}-{popover:?}").into(),
            top: trigger.map(|r| r.bottom()).unwrap_or(px(TERMINAL_TOPBAR_HEIGHT)),
            body,
        }.into_any_element()
    };
    let card = div()
        .id("rd-toolbar-popover-anchor")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(NcPopover::new("rd-toolbar-popover-card", ui_tokens)
            .non_deferred()
            .p(match popover {
                RemoteDesktopToolbarPopover::SpecialKeys | RemoteDesktopToolbarPopover::Screenshot => 6.,
                _ => 8.,
            })
            .child(body));
    let panel = if let Some(rect) = trigger {
        let end = !matches!(popover, RemoteDesktopToolbarPopover::Display | RemoteDesktopToolbarPopover::SpecialKeys);
        anchored().anchor(if end { Anchor::TopRight } else { Anchor::TopLeft })
            .position(point(if end {rect.right()} else {rect.left()}, rect.bottom()+px(4.)))
            .snap_to_window_with_margin(px(4.)).child(card).into_any_element()
    } else {
        div().absolute().top(px(TERMINAL_TOPBAR_HEIGHT + 4.))
            .when(!align_right, |el| el.left(px(left_px)))
            .when(align_right, |el| el.right(px(left_px)))
            .child(card).into_any_element()
    };
    deferred(
        div().id("rd-toolbar-popover-backdrop").absolute().inset_0()
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                mutate_session_ui(&sid_dismiss, cx, |s| s.open_popover = None);
                let _ = weak_dismiss.update(cx, |_, cx| cx.notify());
            })
            .child(panel),
    ).with_priority(Z_POPOVER)
}

// Deduct the trigger gap, popover border and padding, and edge clearance.
pub(super) fn available_height(w: &Window, trigger_bottom: Pixels) -> Pixels {
    (w.viewport_size().height - trigger_bottom - px(4. + 18. + 8.)).max(px(40.))
}

#[derive(IntoElement)]
struct ToolbarPanel {
    id: SharedString,
    top: Pixels,
    body: AnyElement,
}

impl RenderOnce for ToolbarPanel {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::component::scroll::Scrollbar;
        let scroll = w.use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx).clone();
        div().relative().flex().flex_col()
            .child(div().id(self.id)
                .debug_selector(|| "rd-toolbar-scroll".into())
                .max_h(available_height(w, self.top))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(self.body))
            .child(Scrollbar::vertical(&scroll))
    }
}
