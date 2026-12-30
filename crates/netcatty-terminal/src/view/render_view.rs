use super::*;

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

// The keyed state lives only while this pane is mounted and measurable.
// A newly visible pane fits immediately. In-window layout changes (e.g.
// adding a split) have their own commit path and do not restart this timer.
struct WindowFit {
    viewport: gpui_kit::Size<gpui_kit::Pixels>,
    pending: Option<gpui_kit::Task<()>>,
}

fn window_fit_ready(window: &mut Window, cx: &mut Context<TerminalView>) -> bool {
    let viewport = window.viewport_size();
    let fit = window.use_keyed_state("terminal-window-fit", cx, |_, _| WindowFit {
        viewport,
        pending: None,
    });
    if fit.read(cx).viewport != viewport {
        fit.update(cx, |state, cx| {
            state.viewport = viewport;
            let timer = cx.background_executor().timer(std::time::Duration::from_millis(250));
            state.pending = Some(cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = weak.update(cx, |state, cx| {
                    state.pending = None;
                    cx.notify();
                });
            }));
        });
    }
    fit.read(cx).pending.is_none()
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hidden_release = None;
        if let Some((surface, _)) = &self.embedded {
            return div().relative().size_full().overflow_hidden()
                .child(surface.clone()).into_any_element();
        }
        if cx.try_global::<WarmViews>().is_some_and(|warm| !warm.entries.is_empty()) {
            let weak = cx.weak_entity();
            cx.global_mut::<WarmViews>().entries.retain(|(pane, _)| pane != &weak);
        }
        if self.keyboard_focus_subscriptions.is_empty(){
            self.keyboard_focus_subscriptions.push(cx.on_focus(&self.focus_handle, window, |view, window, cx| {
                let pane_focused = window.is_window_active();
                view.session.update(cx, |s, _| s.pane_focused_in_active_window = pane_focused);
            }));
            self.keyboard_focus_subscriptions.push(cx.on_blur(&self.focus_handle,window,|view,_,cx|{
                view.password_assist=Default::default();
                view.hovered_link = None;
                view.pending_link_click = None;
                for image in view.painted_images.drain(..) {
                    cx.drop_image(image, None);
                }
                view.session.update(cx, |s, _| s.pane_focused_in_active_window = false);
                view.release_keyboard(cx);
            }));
            self.keyboard_focus_subscriptions.push(cx.observe_window_activation(window,|view,window,cx|{
                let pane_focused = window.is_window_active() && view.focus_handle.is_focused(window);
                view.session.update(cx, |s, _| s.pane_focused_in_active_window = pane_focused);
                if !window.is_window_active(){
                    view.password_assist=Default::default();
                    view.hovered_link = None;
                    view.pending_link_click = None;
                    view.release_keyboard(cx);
                }
            }));
            self.keyboard_focus_subscriptions.push(cx.observe_window_visibility(window, |view, visibility, _, cx| {
                view.changes_poll = None;
                let is_vis = visibility.is_visible();
                view.refresh_changes_on_show = is_vis;
                let s = view.session.read(cx);
                s.engine.set_output_pressure_visibility(is_vis);
                s.sink.set_server_stats_visibility(is_vis);
                if !is_vis {
                    s.sink.set_server_stats_interval(None);
                }
                cx.notify();
            }));
            self.keyboard_focus_subscriptions.push(cx.on_release(|view,cx|{
                view.session.update(cx, |s, _| s.pane_focused_in_active_window = false);
                view.release_keyboard(cx);
            }));
        }
        if window.is_visible() {
            let session = self.session.read(cx);
            if session.config.scroll_on_output { session.engine.consume_output_scroll(); }
            self.advance_wheel_scroll(window, cx);
        }
        self.schedule_changes(window, cx);
        self.seed_snippets(cx);
        if !cx.has_active_drag(){self.quick_drag=None;}
        let focused = self.focus_handle.is_focused(window);
        let pane_focused = focused && window.is_window_active();
        if self.session.read(cx).pane_focused_in_active_window != pane_focused {
            self.session.update(cx, |s, _| s.pane_focused_in_active_window = pane_focused);
        }

        let waiting_for_auto_reconnect=self.session.read(cx).auto_reconnect_notice.is_some();
        let (
            session_id,
            _host_id,
            distro,
            title,
            address,
            protocol,
            encoding,
            session_logging,
            status,
            connection_stage,
            connection_progress_pct,
            connection_detail,
            chain_progress,
            connection_clock,
            is_awaiting_user_input,
            restore_disconnected,
            last_error,
            stats,
            search,
            compose,
            prompt,
            connection_logs,
            config,
            (palette,chrome_colors),
            compiled_highlights,
            broadcast_scope,
            snapshot,
        ) = {
            let s = self.session.read(cx);
            let title = if s.is_external_mcp_owned() || s.protocol.eq_ignore_ascii_case("local") {
                s.tab_title(cx)
            } else if let Some(custom) = s.custom_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                custom.to_owned()
            } else if !s.label.trim().is_empty() {
                s.label.clone()
            } else {
                s.display_title(cx).to_owned()
            };
            let address = if !s.address.trim().is_empty() {
                s.address.clone()
            } else {
                s.connection_address.clone()
            };
            let config=s.resolved_config(cx);
            s.engine.set_user_cursor_preference(config.cursor_shape,config.cursor_blink);
            let colors=s.resolved_colors(cx);
            s.engine.set_base_palette(&colors.0);
            let snap = s.engine.snapshot(config.show_line_timestamps);
            (
                s.session_id.clone(),
                s.host_id.clone(),
                s.manual_distro.clone().or_else(|| s.distro.clone()),
                title,
                address,
                s.protocol.clone(),
                s.encoding.clone(),
                s.session_logging,
                s.display_status(),
                s.connection_stage,
                s.connection_progress_pct,
                s.auto_reconnect_notice.clone().or_else(||s.connection_detail.clone()),
                s.chain_progress.clone(),
                s.connection_clock.clone(),
                s.is_awaiting_user_input,
                s.restore_disconnected,
                s.last_error.clone(),
                s.stats.clone(),
                s.search.clone(),
                self.compose_snapshot(cx),
                s.active_prompt.clone(),
                s.connection_logs.clone(),
                config,
                colors,
                s.compiled_highlights.clone(),
                s.broadcast_toggle_scope(),
                snap,
            )
        };

        let attempt = self.session.read(cx).connection_attempt;
        if self.last_connection_attempt != attempt {
            self.last_connection_attempt = attempt;
            self.show_connection_logs = true;
            self.connection_dialog_dismissed = false;
            self.sync_prompt_inputs(None, window, cx);
        }
        let waiting = self.session.read(cx).auto_reconnect_notice.as_ref();
        if self.last_auto_notice.as_ref() != waiting {
            self.last_auto_notice = waiting.cloned();
            if waiting.is_some() {
                self.show_connection_logs = true;
                self.connection_dialog_dismissed = false;
            }
        }
        if status != self.last_seen_status {
            if matches!(
                status,
                SessionStatus::Connecting | SessionStatus::Reconnecting | SessionStatus::Error
            ) {
                self.connection_dialog_dismissed = false;
            }

            self.last_seen_status = status;
        }

        let pane_width = f32::from(self.metrics.lock().bounds.size.width);
        if matches!(protocol.as_str(), "ssh" | "local") {
            let s = self.session.read(cx);
            let eligible = protocol == "local" || crate::engine::should_collect_terminal_server_stats(
                s.is_network_device, s.distro.as_deref(), s.os_override.as_deref(),
            );
            let visible = eligible && window.is_visible() && status == SessionStatus::Connected
                && !self.standalone_popup && config.show_host_info_bar
                && crate::chrome::should_show_inline_server_stats(pane_width, config.show_server_stats);
            s.sink.set_server_stats_interval(visible.then_some(config.server_stats_refresh_interval));
        }
        let measured = *self.metrics.lock();
        if std::mem::take(&mut self.remeasure_after_split) {
            // The last measurement still describes a preview. Let prepaint
            // record the committed layout before sizing the session grid.
            let id = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(id));
        } else if window.is_visible()
            && measured.bounds.size.width > px(32.0)
            && measured.bounds.size.height > px(24.0)
            && !self.pane_workspace.as_ref().and_then(|ws| ws.upgrade())
                .is_some_and(|ws| ws.read(cx).split_resize_active())
            // Observe even when the previous frame's grid still matches.
            && window_fit_ready(window, cx)
            && (measured.cols != snapshot.cols || measured.rows != snapshot.rows)
        {
            self.session.update(cx, |s, cx| {
                s.resize_grid(measured.cols as u16, measured.rows as u16, cx);
            });
        }

        let blink=focused && window.is_window_active() && config.cursor_blink && snapshot.cursor_visible;
        let position=blink.then_some((snapshot.cursor_col,snapshot.cursor_row));
        if self.cursor_blink_position!=position {
            self.cursor_blink_timer=None;
            self.cursor_blink_visible=true;
            self.cursor_blink_position=position;
        }
        if blink && self.cursor_blink_timer.is_none() {
            let timer=cx.background_executor().timer(std::time::Duration::from_millis(600));
            self.cursor_blink_timer=Some(cx.spawn(async move |view,cx|{
                timer.await;
                let _=view.update(cx,|view,cx|{
                    view.cursor_blink_timer=None;
                    view.cursor_blink_visible=!view.cursor_blink_visible;
                    cx.notify();
                });
            }));
        }
        self.refresh_link_hover(window, cx);
        let snapshot=self.preview_snapshot(snapshot);
        if config.inline_images.enabled {
            self.session.read(cx).engine.image_cell_size(
                f32::from(measured.cell_width),
                f32::from(measured.line_height),
                window.scale_factor(),
            );
        }
        if !self.painted_images.is_empty() || !snapshot.image_spans.is_empty() {
            let mut next = Vec::new();
            for span in &snapshot.image_spans {
                if !next.iter().any(|v| Arc::ptr_eq(v, &span.image)) {
                    next.push(span.image.clone());
                }
            }
            for old in std::mem::replace(&mut self.painted_images, next) {
                if !self.painted_images.iter().any(|v| Arc::ptr_eq(v, &old)) {
                    let _ = window.drop_image(old);
                }
            }
        }
        let in_preview=self.history_preview.is_some();
        let mut paint_config=config.clone();
        if in_preview {paint_config.font_ligatures=false; paint_config.highlight_cursor_line=false;paint_config.show_line_timestamps=false;}
        let focus_for_paint = self.focus_handle.clone();
        let entity_for_paint = cx.entity();
        let element = TerminalElement::new(
            gpui_kit::SharedString::from(format!("terminal-grid-{session_id}")),
            snapshot,
            palette,
            paint_config,
            if in_preview {Default::default()} else {compiled_highlights},
            if in_preview {Default::default()} else {search.painted_matches()},
            search.active_index,
            self.ime.marked_text().map(str::to_string),
            focused && window.is_window_active(),
            Arc::clone(&self.metrics),
            None,
        )
        .with_active_search(if in_preview { None } else { search.active_match().cloned() }, search.paint_origin)
        .with_grid_insets(in_preview, config.show_host_info_bar && !self.standalone_popup, search.open)
        .with_cursor_phase(self.cursor_blink_visible)
        .with_hovered_span(if in_preview { None } else { self.hovered_link })
        .with_paint_input(move |bounds, window, cx| {
            if !focus_for_paint.is_focused(window) { return; }
            window.handle_input(
                &focus_for_paint,
                ElementInputHandler::new(bounds, entity_for_paint),
                cx,
            );
        });

        let view_entity = cx.entity();
        let dispatch_action =
            move |act: TerminalChromeAction, window: &mut Window, cx: &mut gpui_kit::App| {
                view_entity.update(cx, |this, cx| this.handle_chrome_action(act, window, cx));
            };

        // Lazily initialize real editable inputs & apply pending auto-focus.
        let search_input_opt = if search.open {
            // TerminalSearchBar focuses and selects on mount, including a
            // restored open bar. Only the focused grid may yield its focus:
            // the shared preference also mounts bars in sibling panes.
            let mount_over_grid = self.search_input.is_none()
                && self.focus_handle.is_focused(window)
                && prompt.is_none()
                && !self.has_ui_blocking_overlay()
                && !self.ime.is_composing();
            // Consume a session focus request in the frame that selects
            // the text, even when notifications run later than this render.
            let refocus = self.search_input.is_some() && self.search_focus_token != search.focus_token;
            self.search_focus_token = search.focus_token;
            let inp = self.ensure_search_input(window, cx);
            if self.focus_search_pending || mount_over_grid || refocus {
                self.focus_search_pending = false;
                inp.read(cx).focus_handle(cx).focus(window, cx);
                inp.update(cx, |input, cx| input.select_all(window, cx));
            }
            Some(inp)
        } else {
            self.search_subscription = None;
            self.search_input = None;
            None
        };
        self.sync_prompt_inputs(prompt.as_ref(), window, cx);
        let highlight_inputs_opt = if self.highlight_popover_open {
            Some(self.ensure_highlight_inputs(window, cx))
        } else {
            None
        };

        // External files belong to this pane even over the host strip, search
        // field or command bar. A workspace can contain other drop targets.
        let mut root = div()
            .group("terminal-file-drop")
            .on_drop(cx.listener(Self::receive_dropped_paths))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(palette.background)
            .track_focus(&self.focus_handle)
            // An outside-grid capture runs before the header can handle a short press.
            // Cancel only outside this pane or if no child handled the release.
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::pointer_up_outside))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::pointer_up_outside))
            .on_action(cx.listener(|view, _: &NativeTerminalFind, window, cx| {
                view.request_search_focus(cx);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &NativeSearchClose, window, cx| {
                view.handle_chrome_action(TerminalChromeAction::CloseSearch, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_key_up(cx.listener(|this, event: &gpui_kit::KeyUpEvent, window, cx| {
                this.flush_deferred_release(&event.keystroke, window, cx);
                if let Some(i)=this.kitty_held.iter().position(|(key,_)|crate::input::win32::same_key(&key.key, &event.keystroke.key)) {
                    let (_,recipients)=this.kitty_held.remove(i);
                    let stroke = crate::input::kitty::restore_shift(&event.keystroke,
                        window.modifiers().shift && this.session.read(cx).engine.win32_epoch().is_none());
                    this.session.update(cx,|s,cx|s.send_keyboard_release(&stroke,recipients,cx));
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }));
        if self.compose_resize_drag.is_some() {
            root = root
                .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                    v.drag_compose_height(e.position.y, cx);
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_compose_resize))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_compose_resize));
        }
        if focused || self.session.read(cx).osc7_setup_open {
            root=root.key_context("NetcattyTerminalCanvas")
                .on_action(cx.listener(|v,_:&NativeTerminalTab,w,cx|v.dispatch_canvas_key("tab",w,cx)))
                .on_action(cx.listener(|v,_:&NativeTerminalBackTab,w,cx|v.dispatch_canvas_key("shift-tab",w,cx)))
                .on_action(cx.listener(|v,_:&NativeTerminalEscape,w,cx|v.dispatch_canvas_key("escape",w,cx)));
        }

        let tool_host_id = self.session.read(cx).host_id.clone();
        let mut visible_toolbar = self.toolbar_layout.clone();
        let s = self.session.read(cx);
        if !s.offers_osc7_setup() || self.callbacks.on_osc7_setup.is_none() {
            visible_toolbar.order.retain(|&i| i != TerminalToolbarItem::ConfigureOsc7);
            visible_toolbar.shown.retain(|&i| i != TerminalToolbarItem::ConfigureOsc7);
            visible_toolbar.collapsed.retain(|&i| i != TerminalToolbarItem::ConfigureOsc7);
        }
        if !s.can_open_session_log {
            visible_toolbar.order.retain(|&i| i != TerminalToolbarItem::OpenSessionLog);
            visible_toolbar.shown.retain(|&i| i != TerminalToolbarItem::OpenSessionLog);
        }
        if status != SessionStatus::Connected || cx.try_global::<crate::backend::ToolbarPreference>()
            .is_some_and(|prefs| (prefs.recording)(&s.session_id, cx)) {
            visible_toolbar.shown.retain(|&i| i != TerminalToolbarItem::Recording);
            visible_toolbar.collapsed.retain(|&i| i != TerminalToolbarItem::Recording);
        }
        // Searching always docks the controls above the input. The floating
        // compact toggle must not cover results or the first terminal row.
        if !self.standalone_popup && (config.show_host_info_bar || search.open) {
            self.compact_actions_open = false;
            root = root.child(render_terminal_topbar(
                &title,
                &address,
                &protocol,
                tool_host_id.as_deref(),
                self.session.read(cx).copy_hostname(),
                self.session.read(cx).system_sidebar_eligible,
                status,
                stats.as_ref(),
                config.show_host_info_bar,
                config.host_info_bar_title_mode,
                config.show_server_stats,
                config.show_line_timestamps,
                pane_width,
                self.compact_actions_open,
                search.open,
                compose.open,
                session_logging,
                self.show_close_button,
                self.pane_magnified,
                broadcast_scope,
                &self.session.read(cx).session_id,
                netcatty_ui::i18n::Messages::current(cx),
                &visible_toolbar,
                &chrome_colors,
                netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx),
                self.header_extras(pane_width, cx),
                |bar| Self::header_pointer_surface(bar, cx),
                dispatch_action.clone(),
            ));
            if let (Some(card), Some(st)) = (self.active_stats_hover, stats.as_ref()) {
                if crate::chrome::should_show_inline_server_stats(pane_width, config.show_server_stats) {
                    root = root.child(crate::chrome::render_server_stats_hover_card(
                        card,
                        st,
                        pane_width,
                        netcatty_ui::i18n::Messages::current(cx),
                        &chrome_colors,
                        dispatch_action.clone(),
                    ));
                }
            }
        }

        // Exact 1:1 inline slim full-width TerminalSearchBar docked directly under topbar (`TerminalSearchBar.tsx`)
        if let Some(search_inp) = &search_input_opt {
            root = root.child(render_search_bar(
                &search,
                search_inp,
                netcatty_ui::i18n::Messages::current(cx),
                &chrome_colors,
                dispatch_action.clone(),
            ));
        }

        if !self.standalone_popup && !in_preview {
            if let Some(tip) = self.network_device_tip(&chrome_colors, !config.show_host_info_bar && !search.open, cx) {
                root = root.child(tip);
            }
        }
        let session = self.session.read(cx);
        let show_notice = !cx.try_global::<DisconnectedNoticeMode>().is_some_and(|mode|mode.dialog)
            && session.has_ever_connected && !restore_disconnected && !is_awaiting_user_input
            && prompt.is_none() && status != SessionStatus::Connected;
        let hint_enabled = !self.has_ui_blocking_overlay()
            && session.can_reconnect_on_enter()
            && self.callbacks.on_enter_reconnect.is_some();
        // Terminal grid container
        let interactive_grid = div().debug_selector(|| "terminal-file-drop-target".into()).size_full()
            .opacity(self.screen_opacity())
            .when(show_notice, |grid| grid.pb(px(28.)))
            .when(config.scrollback > 0, |e|e.pr(px(scrollbar::WIDTH)))
            .when(!in_preview, |g| g.cursor_text())
            .when(!in_preview && self.hovered_link.is_some(), |g| g.cursor(gpui_kit::CursorStyle::PointingHand))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, e, w, cx| {
                v.pending_archive = None;
                v.pending_link_click = None;
                v.cancel_preview_drag();
                if v.left_reported || v.selecting {
                    v.handle_mouse_up(e, w, cx);
                }
            }))
            .on_mouse_up_out(MouseButton::Middle,cx.listener(|v,_,_,_|v.middle_pressed=false))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .when(self.selecting || self.left_reported || self.right_press.is_some(),
                |grid| grid.child(self.pointer_drag_capture(cx)))
            .child(element);
        let grid_selector=self.session.read(cx).session_id.clone();
        let mut grid_host = div().id("terminal-grid-area").debug_selector(move||format!("terminal-grid-{grid_selector}"))
            .on_hover(cx.listener(|v, inside, _, cx| {
                v.scrollbar.hover_grid(*inside);
                if !*inside {
                    v.hovered_link = None;
                    v.selection_hover = None;
                }
                cx.notify();
            }))
            .relative().flex_1().min_h_0().w_full().child(interactive_grid)
            // Electron listens inside this terminal's xterm container only.
            // A click in a sibling pane must leave this pane's history in place.
            .when(in_preview, |grid| grid.debug_selector(|| "terminal-history-preview".into()));

        if let Some(bar) = self.vertical_scrollbar(palette.foreground, window, cx) { grid_host = grid_host.child(bar); }
        if let Some(upload) = self.session.read(cx).file_upload.clone() {
            grid_host = grid_host.child(file_drop::progress(upload, &chrome_colors, cx));
        }
        if let Some(menu) = self.password_assist_overlay(focused,&palette,cx) {grid_host=grid_host.child(menu);}
        if let Some(menu)=self.completion_overlay(window,&palette,cx){grid_host=grid_host.child(menu);}

        // Floating "Ask AI" selection overlay pill (`TerminalSelectionAIOverlay.tsx`).
        // Search selects its active match just like a pointer selection.
        let selection_anchor = if in_preview {
            None
        } else {
            self.session.read(cx).engine.selection_ai_anchor()
        };
        if !self.selecting && cx.try_global::<SelectionAiAction>().is_none_or(|value|value.0)
            && self.callbacks.on_ask_ai.is_some() && !self.session.read(cx).engine.sensitive_input.load(std::sync::atomic::Ordering::Acquire)
            && self.context_menu.is_none() && !self.overflow_menu_open && self.compose_popover.is_none()
            && prompt.is_none() && !self.highlight_popover_open {
            if let Some((col,row))=selection_anchor {
                let cell = measured.cell_bounds(col, row);
                let mut position = cell.origin - measured.bounds.origin;
                // Electron clamps against the whole terminal pane. GPUI positions
                // relative to the grid, so include the docked toolbar in both
                // coordinates before clamping. Keep the search field unobstructed.
                let toolbar_height = if !self.standalone_popup && config.show_host_info_bar && !search.open {
                    netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx).terminal_topbar_height()
                } else {
                    0.
                };
                if toolbar_height > 0. {
                    position.y += px(toolbar_height);
                } else if position.y < px(36.) {
                    position.y += cell.size.height + px(28. + 8. + 8.);
                }
                // The pill is positioned against the host, not the narrower grid.
                let host_width = measured.bounds.size.width.as_f32()
                    + if config.scrollback > 0 { scrollbar::WIDTH } else { 0. };
                let host_height = measured.bounds.size.height.as_f32() + toolbar_height
                    + if show_notice { 28. } else { 0. };
                grid_host = grid_host.child(render_selection_ai_overlay(
                    position, host_width, host_height, &chrome_colors,
                    netcatty_ui::i18n::Messages::current(cx), dispatch_action.clone(),
                ));
            }
        }

        let is_inline_conn_prompt = matches!(
            prompt.as_ref(),
            Some(TerminalPrompt::HostKeyVerify { .. } | TerminalPrompt::Password { .. })
        );
        let show_connection_dialog = !show_notice && should_show_connection_dialog(
            status,
            &protocol,
            is_inline_conn_prompt,
            self.connection_dialog_dismissed,
            prompt.is_some() && !is_inline_conn_prompt,
        );

        let is_local_or_serial = protocol.eq_ignore_ascii_case("local")
            || protocol.eq_ignore_ascii_case("serial");
        let show_timeout = !waiting_for_auto_reconnect && matches!(status, SessionStatus::Connecting | SessionStatus::Reconnecting)
            && !is_local_or_serial
            && !is_awaiting_user_input
            && !is_inline_conn_prompt;

        let dialog_colors=cx.try_global::<crate::themes::GlobalTerminalAppearance>()
            .and_then(|appearance|appearance.protected_dialog_colors).unwrap_or(chrome_colors);
        let now=std::time::Instant::now();
        let mut display_progress = f32::from(connection_progress_pct);
        let mut second_unlocked = connection_clock.second_unlocked(now);
        let next = if show_connection_dialog {
            let display = self.connection_display.get_or_insert_with(Default::default);
            display.update(now, connection_progress_pct, show_timeout && connection_clock.remaining(now).is_some());
            display_progress = display.value;
            second_unlocked |= display.second_unlocked(now);
            connection_clock.next_tick(now).map(|d| now + d)
                .into_iter().chain(display.next_refresh(now)).min()
        } else {
            self.connection_display = None;
            None
        };
        if self.connection_tick.as_ref().map(|(at,_)|*at)!=next{
            self.connection_tick=next.map(|at|{
                let timer=cx.background_executor().timer(at.saturating_duration_since(now));
                (at,cx.spawn(async move|view,cx|{timer.await;let _=view.update(cx,|view,cx|{view.connection_tick=None;cx.notify();});}))
            });
        }
        if show_connection_dialog {
            let (auth_retry_message, auth_keys, auth_identities) = {
                let s = self.session.read(cx);
                (
                    s.auth_retry_message.clone(),
                    s.auth_keys.clone(),
                    s.auth_identities.clone(),
                )
            };
            let auth_ui = AuthDialogUiProps {
                can_submit: self.login_form_ready(cx),
                method: self.auth_method,
                retry_message: auth_retry_message.as_deref(),
                keys: &auth_keys,
                identities: &auth_identities,
                selected_key_id: self.auth_selected_key_id.as_deref(),
                selected_identity_id: self.auth_selected_identity_id.as_deref(),
                key_dropdown_open: self.auth_key_dropdown_open,
                identity_dropdown_open: self.auth_identity_dropdown_open,
                submit_menu_open: self.auth_submit_menu_open,
            };
            grid_host = grid_host.child(render_connection_dialog(
                netcatty_ui::i18n::Messages::current(cx),
                window.viewport_size().width,
                &self.session.read(cx).label,
                distro.as_deref(),
                self.session.read(cx).avatar_override,
                &self.session.read(cx).connection_address,
                &protocol,
                status,
                display_progress,
                second_unlocked,
                connection_stage,
                connection_detail.as_deref(),
                chain_progress.as_ref(),
                show_timeout.then(||connection_clock.remaining(now)).flatten(),
                is_awaiting_user_input,
                restore_disconnected,
                false,
                None,
                !self.session.read(cx).attached_popup && self.callbacks.on_reconnect.is_some(),
                last_error.as_deref(),
                self.show_connection_logs,
                &connection_logs,
                if is_inline_conn_prompt {
                    prompt.as_ref()
                } else {
                    None
                },
                &auth_ui,
                &self.prompt_inputs,
                &self.prompt_revealed,
                self.prompt_remember,
                &dialog_colors,
                dispatch_action.clone(),
            ));
        } else if show_notice {
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let msg = if matches!(status, SessionStatus::Connecting | SessionStatus::Reconnecting) {
                let session = self.session.read(cx);
                session.auto_reconnect_notice.as_deref().or(session.reconnect_message.as_deref())
            } else {
                last_error.as_deref()
            }.filter(|message| !message.is_empty()).unwrap_or_else(|| messages.text("terminal.progress.disconnected"));
            let focus = self.focus_handle.clone();
            grid_host = grid_host.child(render_disconnected_notice(
                msg,
                hint_enabled.then(|| messages.text("terminal.progress.enterReconnectHint")),
                &chrome_colors,
                move |window, cx| focus.focus(window, cx),
            ));
        }

        if let Some(active_prompt) = &prompt {
            if !is_inline_conn_prompt && !(self.callbacks.on_paste_confirmation.is_some() && matches!(active_prompt, TerminalPrompt::MultilinePasteConfirm{..})) {
                grid_host = grid_host.child(render_prompt_modal(
                    netcatty_ui::i18n::Messages::current(cx),
                    window.viewport_size().width,
                    active_prompt,
                    &self.prompt_inputs,
                    self.prompt_textarea.as_ref(),
                    &self.prompt_revealed,
                    self.prompt_remember,
                    &dialog_colors,
                    dispatch_action.clone(),
                ));
            }
        }

        root = root.child(grid_host);
        // The speed dial belongs at the top of the pane even when a network tip offsets the grid.
        if !self.standalone_popup && !config.show_host_info_bar && !search.open {
            root = root.child(render_terminal_topbar(
                &title,
                &address,
                &protocol,
                tool_host_id.as_deref(),
                self.session.read(cx).copy_hostname(),
                self.session.read(cx).system_sidebar_eligible,
                status,
                stats.as_ref(),
                false,
                config.host_info_bar_title_mode,
                config.show_server_stats,
                config.show_line_timestamps,
                pane_width,
                self.compact_actions_open,
                search.open,
                compose.open,
                session_logging,
                self.show_close_button,
                self.pane_magnified,
                broadcast_scope,
                &self.session.read(cx).session_id,
                netcatty_ui::i18n::Messages::current(cx),
                &visible_toolbar,
                &chrome_colors,
                netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx),
                self.header_extras(pane_width, cx),
                |bar| Self::header_pointer_surface(bar, cx)
                    .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                        if view.compact_actions_open && !view.has_ui_blocking_overlay() {
                            view.compact_actions_open = false;
                            cx.notify();
                        }
                    })),
                dispatch_action.clone(),
            ));
        }


        if !in_preview {
            if let Some(pill) = self.render_companion_desktop_overlay(
                &protocol, status, config.show_host_info_bar, &chrome_colors, cx,
            ) {
                root = root.child(pill);
            }
            if let Some(rec) = self.render_script_recording_overlay(&chrome_colors, cx) {
                root = root.child(rec);
            }
        }
        if let Some(banner) = self.session.read(cx).script_banner.clone() {
            root = root.child(banner);
        }

        if !self.session.read(cx).workspace_compose {
            root = root.children(self.render_compose_controls(window, cx));
        }

        if prompt.is_none() {
            if let Some(dialog) = self.parameter_dialog(&chrome_colors, window, cx) {
                root = root.child(dialog);
            }
        }
        let overwrite_prompt = self.session.read(cx).zmodem_overwrite.clone();
        self.sync_overwrite_prompt_state(overwrite_prompt.as_ref());
        if overwrite_prompt.is_some() {
            if self.focus_overwrite_pending {
                self.focus_overwrite_pending = false;
                if self.focus_handle.is_focused(window) || window.focused(cx).is_none() {
                    self.overwrite_focus.focus(window, cx);
                }
            }
        } else if self.overwrite_focus.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }
        if let Some(overwrite) = overwrite_prompt {
            let toggle_view = cx.weak_entity();
            let respond_view = cx.weak_entity();
            root = root.child(file_drop::overwrite_dialog(
                overwrite,
                self.overwrite_apply_to_rest,
                window.viewport_size().width,
                &self.overwrite_focus,
                &dialog_colors,
                move |_, cx| {
                    let _ = toggle_view.update(cx, |view, cx| {
                        view.overwrite_apply_to_rest = !view.overwrite_apply_to_rest;
                        cx.notify();
                    });
                },
                move |action, apply_to_rest, window, cx| {
                    let _ = respond_view.update(cx, |view, cx| {
                        view.respond_zmodem_overwrite(action, apply_to_rest, window, cx);
                    });
                },
                cx,
            ));
        }
        let osc52_prompt_open = self.session.read(cx).osc52_read_prompt.is_some();
        let osc8_link_confirm = self.session.read(cx).osc8_link_confirm.clone();
        if osc52_prompt_open {
            root = root.child(render_osc52_read_prompt_modal(
                netcatty_ui::i18n::Messages::current(cx),
                window.viewport_size().width,
                &dialog_colors,
                dispatch_action.clone(),
            ));
        }
        if let Some(uri) = osc8_link_confirm {
            root = root.child(render_osc8_link_confirm_modal(
                &uri,
                netcatty_ui::i18n::Messages::current(cx),
                window.viewport_size().width,
                &dialog_colors,
                dispatch_action.clone(),
            ));
        }
        let (osc7_setup_open, osc7_setup_running, osc7337_confirm) = {
            let s = self.session.read(cx);
            (s.osc7_setup_open, s.osc7_setup_running, s.osc7337_confirm.clone())
        };
        if osc7_setup_open {
            let handles = self.osc7_setup_focus.get_or_insert_with(|| {
                let handles: [FocusHandle; 3] = std::array::from_fn(|_| cx.focus_handle());
                handles[0].focus(window, cx);
                handles
            });
            let setup_colors = cx.try_global::<crate::themes::GlobalTerminalAppearance>()
                .and_then(|a| a.protected_dialog_colors.or(a.app_dialog_colors))
                .unwrap_or(dialog_colors);
            root = root.child(crate::chrome::osc7_setup_modal(
                Some(handles.clone()),
                status,
                osc7_setup_running,
                netcatty_ui::i18n::Messages::current(cx),
                window.viewport_size().width,
                Some(window.viewport_size().height),
                &setup_colors,
                dispatch_action.clone(),
            ));
        } else if let Some(handles) = self.osc7_setup_focus.take() {
            // Only restore the terminal if asynchronous completion did not
            // outlive a tab change or another modal taking keyboard focus.
            if handles.iter().any(|h| h.is_focused(window)) {
                self.focus_handle.focus(window, cx);
            }
        }
        if let Some(req) = osc7337_confirm {
            root = root.child(crate::chrome::render_osc7337_confirm_modal(
                &req,
                netcatty_ui::i18n::Messages::current(cx),
                window.viewport_size().width,
                &dialog_colors,
                dispatch_action.clone(),
            ));
        }
        if self.overflow_menu_open {
            root = root.child(render_toolbar_overflow_popover(
                &visible_toolbar,
                &protocol,
                tool_host_id.as_deref(),
                status,
                &encoding,
                session_logging,
                self.session.read(cx).can_open_session_log,
                self.overflow_submenu,
                netcatty_ui::i18n::Messages::current(cx),
                &chrome_colors,
                dispatch_action.clone(),
            ));
        }

        if let Some((hl_label, hl_pattern, (hl_enabled, hl_rules))) = highlight_inputs_opt
            .and_then(|(label, pattern)| self.saved_highlights(cx).map(|rules| (label, pattern, rules)))
        {
            root = root.child(render_keyword_highlight_popover(
                hl_enabled,
                &hl_rules,
                &hl_label,
                &hl_pattern,
                &self.hl_selected_color,
                self.hl_error.as_deref(),
                &chrome_colors,
                dispatch_action.clone(),
                window,
                cx,
            ));
        }

        if let Some((menu_kind, position)) = self.context_menu {
            let (menu_focus, menu_scroll) = self
                .menu_focus
                .get_or_insert_with(|| {
                    (
                        netcatty_ui::overlay::MenuFocus::open(window, cx),
                        ScrollHandle::new(),
                    )
                })
                .clone();
            let menu_el = match menu_kind {
                TerminalContextMenuKind::Canvas => {
                    let state = self.canvas_menu_state(cx);
                    let clipboard_only = self.history_preview.is_some() && !state.has_selection
                        && self.session.read(cx).engine.has_selection();
                    let extras = self.callbacks.canvas_menu_extras.as_ref().map_or_else(Vec::new, |resolve| {
                        resolve(&self.session.read(cx).session_id, state, chrome_colors.muted_fg, cx)
                    });
                    let owner = cx.weak_entity();
                    render_terminal_context_menu(
                        position,
                        window,
                        state.has_selection || clipboard_only,
                        !clipboard_only && self.callbacks.on_ask_ai.is_some() && prompt.is_none()
                            && !self.session.read(cx).engine.sensitive_input.load(std::sync::atomic::Ordering::Acquire),
                        (!self.standalone_popup && self.callbacks.workspace_pane_close.is_some())
                            .then(|| self.session.read(cx).session_id.clone()),
                        extras,
                        move |cx| owner.upgrade().is_some_and(|entity| {
                            let view = entity.read(cx);
                            view.active_context_menu() == Some(TerminalContextMenuKind::Canvas)
                                && view.canvas_menu_state(cx) == state
                        }),
                        netcatty_ui::i18n::Messages::current(cx).text("terminal.menu.pasteSelection"),
                        self.callbacks.on_save_screen.as_ref().map(|_|netcatty_ui::i18n::Messages::current(cx).text("terminal.menu.saveScreen")),
                        self.can_upload_clipboard_image(cx).then(||netcatty_ui::i18n::Messages::current(cx).text("terminal.menu.uploadClipboardImage")),
                        (protocol.eq_ignore_ascii_case("serial") && status == SessionStatus::Connected).then(|| {
                            let msg = netcatty_ui::i18n::Messages::current(cx);
                            (msg.text("terminal.menu.sendYmodem"), msg.text("terminal.menu.receiveYmodem"))
                        }),
                        state.reconnectable,
                        (status == SessionStatus::Connected && crate::chrome::toolbar_item_available_for_host(
                            TerminalToolbarItem::Sftp, &protocol, tool_host_id.as_deref(),
                        )).then(|| netcatty_ui::i18n::Messages::current(cx).text("terminal.toolbar.openSftp")),
                        crate::chrome::toolbar_item_available_for_host(
                            TerminalToolbarItem::Browser, &protocol, tool_host_id.as_deref(),
                        ).then(|| netcatty_ui::i18n::Messages::current(cx).text("terminal.browser.open")),
                        broadcast_scope,
                        config.show_line_timestamps,
                        self.callbacks.workspace_pane_close.as_ref()
                            .and_then(|resolve| resolve(&self.session.read(cx).session_id, cx)),
                        &chrome_colors,
                        &menu_focus,
                        menu_scroll,
                        dispatch_action,
                        cx,
                    )
                }
                TerminalContextMenuKind::Topbar => render_topbar_context_menu(
                    &protocol, tool_host_id.as_deref(),
                    position,
                    window,
                    &visible_toolbar,
                    session_logging,
                    self.toolbar_submenu.as_ref(),
                    &chrome_colors,
                    &menu_focus,
                    menu_scroll,
                    dispatch_action,
                    cx,
                ),
                TerminalContextMenuKind::HostInfo => crate::chrome::render_host_info_context_menu(
                    position,
                    window,
                    &visible_toolbar,
                    config.show_host_info_bar,
                    config.show_server_stats,
                    config.show_line_timestamps,
                    &chrome_colors,
                    &menu_focus,
                    menu_scroll,
                    dispatch_action,
                    cx,
                ),
            };
            root = root.child(menu_el);
        } else if let Some((previous, _)) = self.menu_focus.take() {
            previous.restore(window, cx);
        }

        root.child(file_drop::overlay(self.session.read(cx).file_drop_policy.mode, &chrome_colors, cx)).into_any_element()
    }
}

