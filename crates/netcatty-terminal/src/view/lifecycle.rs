use super::*;

impl TerminalView {
    pub(super) fn header_extras(&self, width: f32, cx: &Context<Self>) -> Option<gpui_kit::AnyElement> {
        let sid = self.session.read(cx).session_id.clone();
        let extra = self.callbacks.render_toolbar_extras.as_ref()
            .and_then(|render| render(&sid, width, cx));
        let Some(prefs) = cx.try_global::<crate::backend::ToolbarPreference>()
            .filter(|prefs| (prefs.recording)(&sid, cx))
        else { return extra };
        let stop = prefs.stop_recording.clone();
        let title = netcatty_ui::i18n::Messages::current(cx).text("scripts.recording.active");
        let badge = div().id("terminal-stop-recording")
            .debug_selector(||"terminal-stop-recording".into())
            .role(gpui_kit::Role::Button).aria_label(title)
            .flex_shrink_0().cursor_pointer().rounded(px(4.)).px(px(5.)).py(px(2.))
            .text_size(px(11.)).bg(gpui_kit::rgb(0xb91c1c)).text_color(gpui_kit::white())
            .child("■ REC")
            .tooltip(move |w,cx| gpui_kit::component::tooltip::Tooltip::new(title).build(w,cx))
            .on_mouse_down(MouseButton::Left,cx.listener(move |_,_,w,cx| {
                cx.stop_propagation();
                stop(&sid,w,cx);
                cx.notify();
            }));
        Some(div().flex().items_center().gap(px(4.)).child(badge).children(extra).into_any_element())
    }

    /// Focus and editor observers belong to the window that created them.
    /// Recreate them on the next render while retaining the live session.
    pub fn set_popup_mode(&mut self, moved: bool, cx: &mut Context<Self>) {
        if self.standalone_popup == moved { return; }
        self.standalone_popup = moved;
        self.hidden_release = None;
        self.release_keyboard(cx);
        self.keyboard_focus_subscriptions.clear();
        self.password_assist = Default::default();
        self.hovered_link = None;
        self.selection_hover = None;
        self.pending_auto_copy = None;
        self.pending_link_click = None;
        self.changes_poll = None;
        self.search_subscription = None;
        self.search_input = None;
        self.compose_input_subscription = None;
        self.compose_input = None;
        self.session.update(cx, |s, _| {
            s.pane_focused_in_active_window = false;
            s.attached_popup = moved;
        });
        cx.notify();
    }

    pub(super) fn can_release_window(&self, cx: &gpui_kit::App) -> bool {
        let Some(policy) = cx.try_global::<HiddenTabs>() else { return false; };
        if self.standalone_popup || !policy.enabled { return false; }
        let s = self.session.read(cx);
        eligible_remote(&s.protocol, s.search.open, s.file_upload.is_some() || s.zmodem_overwrite.is_some())
            && matches!(s.status, SessionStatus::Connected | SessionStatus::Disconnected)
            && s.active_prompt.is_none() && self.keyboard_challenge.is_none()
            && !self.ime.is_composing() && self.snippet_form.is_none() && !self.highlight_popover_open
            && !(policy.skip_alt_screen && s.engine.mode().contains(TermMode::ALT_SCREEN))
            && self.kitty_held.is_empty()
            // Image sessions stay soft-hidden outside the warm-view budget.
            && !s.engine.has_inline_images()
    }

    #[cfg(feature="ui-tests")]
    pub fn probe_bound(&self) -> bool { !self.keyboard_focus_subscriptions.is_empty() }

    pub fn schedule_hidden_release(&mut self, owner: Option<gpui_kit::WeakEntity<crate::workspace::SplitWorkspaceView>>, cx: &mut Context<Self>) {
        self.session.read(cx).sink.set_server_stats_interval(None);
        self.pending_auto_copy = None;
        self.selection_hover = None;
        self.hidden_release = None;
        if !self.can_release_window(cx) { return; }
        let attempt = self.session.read(cx).connection_attempt;
        let timer = cx.background_executor().timer(cx.global::<HiddenTabs>().delay);
        self.hidden_release = Some(cx.spawn(async move |view, cx| {
            timer.await;
            let _ = view.update(cx, |view, cx| {
                let state = view.session.read(cx);
                if state.pane_focused_in_active_window || state.connection_attempt != attempt
                    || !view.can_release_window(cx) { return; }
                if let Some(owner) = owner {
                    let weak = cx.weak_entity();
                    let entries = &mut cx.global_mut::<WarmViews>().entries;
                    entries.retain(|(pane, _)| pane != &weak);
                    entries.insert(0, (weak, owner));
                    cx.defer(WarmViews::trim);
                    return;
                }
                view.keyboard_focus_subscriptions.clear();
                view.cursor_blink_timer = None;
                view.changes_poll = None;
                view.refresh_changes_on_show = true;
            });
        }));
    }

    pub fn new(
        session: Entity<TerminalSessionEntity>,
        callbacks: TerminalViewCallbacks,
        cx: &mut Context<Self>,
    ) -> Self {
        if !cx.has_global::<CanvasBindings>(){
            let canvas=Some("NetcattyTerminalCanvas");
            cx.bind_keys([gpui_kit::KeyBinding::new("tab",NativeTerminalTab,canvas),gpui_kit::KeyBinding::new("shift-tab",NativeTerminalBackTab,canvas),gpui_kit::KeyBinding::new("escape",NativeTerminalEscape,canvas)]);
            cx.bind_keys([gpui_kit::KeyBinding::new("tab",crate::chrome::FocusBranchDelete,Some("NetcattyComposeBranches"))]);
            cx.bind_keys([gpui_kit::KeyBinding::new("escape", NativeSearchClose, Some("NetcattyTerminalSearch"))]);
            crate::chrome::compose_picker::quick::bind(cx);
            cx.set_global(CanvasBindings);
        }
        cx.observe_global::<DisconnectedNoticeMode>(|_,cx|cx.notify()).detach();
        cx.observe_global::<HiddenTabs>(|view, _| view.hidden_release = None).detach();
        cx.observe_global::<PasswordAssistMode>(|view,cx|{
            if PasswordAssistMode::current(cx)==PasswordAssistMode::Off {view.password_assist=Default::default();}
            cx.notify();
        }).detach();
        Self::observe_snippets(&session,cx);
        Self::observe_compose_height(&session, cx);
        let focus_handle = cx.focus_handle();
        let overwrite_focus = cx.focus_handle();
        // Shared visibility mounts sibling bars without requesting focus.
        // Only a new token on this session should reselect an existing query.
        let search_focus_token = session.read(cx).search.focus_token;
        cx.observe(&session, |view,session,cx| {
            if view.hidden_release.is_some() && !view.can_release_window(cx) {
                view.hidden_release = None;
            }
            if session.read(cx).status == SessionStatus::Disconnected && cx.try_global::<WarmViews>()
                .is_some_and(|warm| warm.entries.iter().any(|(pane, _)| pane == &cx.weak_entity())) {
                cx.defer(WarmViews::trim);
            }
            let state = session.read(cx);
            if !state.search.open {
                view.search_subscription = None;
                view.search_input = None;
                view.focus_search_pending = false;
            }
            let next=match state.active_prompt {Some(TerminalPrompt::MultilinePasteConfirm{id,..})=>Some(id),_=>None};
            let next_overwrite = state.zmodem_overwrite.clone();
            view.sync_overwrite_prompt_state(next_overwrite.as_ref());
            if view.reported_paste!=next {
                view.reported_paste=next;
                if let Some(report)=view.callbacks.on_paste_confirmation.clone(){
                    let source=cx.weak_entity();
                    cx.defer(move|cx|report(source,next,cx));
                }
            }
            cx.notify();
        }).detach();
        // Live re-render whenever UI theme, followAppTerminalTheme, accent, or host theme changes (#228).
        cx.observe_global::<crate::themes::GlobalTerminalAppearance>(|_, cx| {
            cx.notify();
        })
        .detach();
        use crate::backend::ToolbarPreference;
        cx.observe_global::<ToolbarPreference>(|view, cx| {
            view.toolbar_layout = cx.global::<ToolbarPreference>().layout.clone();
            cx.notify();
        }).detach();
        Self {
            session,
            focus_handle,
            toolbar_layout: cx.try_global::<ToolbarPreference>().map(|prefs| prefs.layout.clone()).unwrap_or_default(),
            standalone_popup: false,
            show_close_button: false,
            remeasure_after_split: false,
            pane_workspace: None,
            pane_magnified: None,
            dimmed: false,
            callbacks,
            completion: autocomplete::Completion::default(),
            ime: ImeState::new(),
            deferred_key: None,
            painted_images: Vec::new(),
            kitty_held: Default::default(),
            keyboard_focus_subscriptions:Vec::new(),
            embedded: None,
            hidden_release: None,
            changes_poll: None,
            wheel_scroll: Default::default(),
            history_preview: None,
            password_assist:Default::default(),
            scrollbar: Default::default(),
            last_changes: None,
            refresh_changes_on_show: false,
            metrics: Arc::new(Mutex::new(TerminalLayoutMetrics::default())),
            selecting: false,
            selection_before_extension: None,
            selection_scroll: None,
            selection_hover: None,
            pending_auto_copy: None,
            select_started:None,
            right_press: None,
            middle_pressed: false,
            reported_paste:None,
            left_reported: false,
            last_mouse_motion: None,
            hovered_link: None,
            pending_archive: None,
            pending_link_click: None,
            compact_actions_open: false,
            overflow_menu_open: false,
            overflow_submenu: None,
            compose_popover: None,
            compose_menu_anchor: None,
            compose_popover_filter: None,
            compose_popover_query: String::new(),
            compose_pickers:Default::default(),
            compose_resize_drag: None,
            snippet_form: None,
            quick_drag: None,
            snippet_seed_pending: false,
            context_menu: None,
            toolbar_submenu: None,
            menu_focus: None,
            search_input: None,
            cursor_blink_timer:None,
            connection_display: None,
            connection_tick:None,
            cursor_blink_position:None,
            cursor_blink_visible:true,
            search_subscription: None,
            focus_search_pending: false,
            search_focus_token,
            compose_input: None,
            compose_input_generation: 0,
            compose_input_subscription: None,
            compose_history_clear_version: 0,
            branch_enter_held: false,
            staged_compose_selection: None,
            prompt_inputs: Vec::new(),
            prompt_textarea: None,
            prompt_revealed: Vec::new(),
            prompt_signature: None,
            keyboard_challenge:None,
            prompt_remember: false,
            auth_method: TerminalAuthMethod::Password,
            auth_selected_key_id: None,
            auth_selected_identity_id: None,
            auth_key_dropdown_open: false,
            auth_identity_dropdown_open: false,
            auth_submit_menu_open: false,
            show_connection_logs: false,
            connection_dialog_dismissed: false,
            last_seen_status: SessionStatus::Connecting,
            last_connection_attempt: 0,
            last_auto_notice: None,
            highlight_popover_open: false,
            hl_label_input: None,
            hl_pattern_input: None,
            hl_selected_color: HIGHLIGHT_COLOR_SWATCHES[0].to_string(),
            hl_error: None,
            overwrite_apply_to_rest: false,
            overwrite_focus,
            osc7_setup_focus: None,
            focus_overwrite_pending: false,
            last_overwrite_respond: None,
            active_stats_hover: None,
            stats_hover_task: None,
            _input_subscriptions: Vec::new(),
        }
    }

    pub(super) fn sync_overwrite_prompt_state(
        &mut self,
        prompt: Option<&crate::engine::ZmodemOverwritePrompt>,
    ) {
        match prompt {
            None => {
                self.overwrite_apply_to_rest = false;
                self.focus_overwrite_pending = false;
                self.last_overwrite_respond = None;
            }
            Some(prompt) => {
                let same_prompt = self
                    .last_overwrite_respond
                    .as_ref()
                    .and_then(|weak| weak.upgrade())
                    .is_some_and(|prev| std::rc::Rc::ptr_eq(&prev, &prompt.respond));
                if !same_prompt {
                    self.overwrite_apply_to_rest = false;
                    self.focus_overwrite_pending = true;
                    self.last_overwrite_respond = Some(std::rc::Rc::downgrade(&prompt.respond));
                }
            }
        }
    }

    pub(super) fn respond_zmodem_overwrite(
        &mut self,
        action: crate::engine::ZmodemOverwriteAction,
        apply_to_rest: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = self.session.update(cx, |s, cx| {
            let taken = s.zmodem_overwrite.take();
            if taken.is_some() {
                cx.notify();
            }
            taken
        });
        self.overwrite_apply_to_rest = false;
        self.focus_overwrite_pending = false;
        self.last_overwrite_respond = None;
        self.focus_handle.focus(window, cx);
        if let Some(prompt) = prompt {
            (prompt.respond)(action, apply_to_rest);
        }
        cx.notify();
    }

    pub fn ime_state(&self) -> &ImeState {
        &self.ime
    }

    pub fn active_context_menu(&self) -> Option<TerminalContextMenuKind> {
        self.context_menu.map(|(k, _)| k)
    }

    pub fn screen_opacity(&self) -> f32 {
        if self.dimmed && self.active_context_menu() != Some(TerminalContextMenuKind::Canvas) {
            0.82
        } else {
            1.0
        }
    }

    /// Expose measured grid bounds for parent `SplitWorkspaceView` hit-testing.
    pub fn pane_bounds(&self) -> Bounds<Pixels> {
        self.metrics.lock().bounds
    }

    pub(super) fn ensure_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let placeholder = netcatty_ui::i18n::Messages::current(cx).text("terminal.search.placeholder");
        if let Some(existing) = &self.search_input {
            if existing.read(cx).presentation().placeholder().as_ref() != placeholder {
                existing.update(cx, |input, cx| input.set_placeholder(placeholder,window,cx));
            }
            return existing.clone();
        }
        let initial = self.session.read(cx).search.query.clone();
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(placeholder);
            if !initial.is_empty() {
                s.set_value(initial, window, cx);
            }
            s
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    this.session.update(cx, |s, cx| s.set_search_query(query, cx));
                }
                InputEvent::PressEnter { shift, secondary } => {
                    if !*shift
                        && !*secondary
                        && !state.read(cx).is_composing()
                        && window.modifiers() == Default::default()
                        && this.request_enter_reconnect(cx)
                    {
                        return;
                    }
                    if *shift {
                        this.session.update(cx, |s, cx| s.search_prev(cx));
                    } else {
                        this.session.update(cx, |s, cx| s.search_next(cx));
                    }
                }
                _ => {}
            },
        );
        self.search_subscription = Some(sub);
        self.search_input = Some(input.clone());
        input
    }

    pub(super) fn has_ui_blocking_overlay(&self) -> bool {
        self.context_menu.is_some()
            || self.overflow_menu_open
            || self.highlight_popover_open
            || self.compose_popover.is_some()
            || self.snippet_form.is_some()
    }

    pub(crate) fn focus_disconnected_pane(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        if self.callbacks.on_enter_reconnect.is_some()
            && !self.has_ui_blocking_overlay()
            && self.session.read(cx).can_reconnect_on_enter()
        {
            self.focus_handle.focus(window, cx);
        }
    }

    pub(super) fn request_enter_reconnect(&self, cx: &gpui_kit::App) -> bool {
        if self.has_ui_blocking_overlay() {
            return false;
        }
        let session=self.session.read(cx);
        if !session.can_reconnect_on_enter() {return false;}
        if let Some(callback)=&self.callbacks.on_enter_reconnect {
            callback(session.session_id.clone());
            return true;
        }
        false
    }

    pub(super) fn is_http_or_https_url(uri: &str) -> bool {
        let trimmed = uri.trim();
        let lower = trimmed.to_ascii_lowercase();
        lower.starts_with("https://") || lower.starts_with("http://")
    }

    pub(super) fn has_url_open_handler(&self) -> bool {
        self.callbacks.on_open_url_for_session.is_some() || self.callbacks.on_open_url.is_some()
    }

    pub(super) fn link_under_cursor(
        &self,
        position: Point<Pixels>,
        cx: &gpui_kit::App,
    ) -> Option<HoverSpan> {
        let (col, row) = self.link_cell(position, None, cx)?;
        self.session.read(cx).engine.hover_link_span(col, row)
    }

    pub(super) fn activation_target(
        &self,
        position: Point<Pixels>,
        modifiers: Option<gpui_kit::Modifiers>,
        cx: &gpui_kit::App,
    ) -> Option<crate::engine::LinkActivation> {
        let (col, row) = self.link_cell(position, modifiers, cx)?;
        let link = self.session.read(cx).engine.activation_link(col, row)?;
        Self::is_http_or_https_url(&link.uri).then_some(link)
    }

    fn link_cell(
        &self,
        position: Point<Pixels>,
        modifiers: Option<gpui_kit::Modifiers>,
        cx: &gpui_kit::App,
    ) -> Option<(usize, usize)> {
        if !self.has_url_open_handler()
            || self.history_preview.is_some()
            || self.has_ui_blocking_overlay()
        {
            return None;
        }
        let metrics = *self.metrics.lock();
        if metrics.bounds.size.width <= px(0.0)
            || metrics.bounds.size.height <= px(0.0)
            || !metrics.bounds.contains(&position)
        {
            return None;
        }
        let (col, row) = metrics.pixel_to_cell(position);
        if !metrics.cell_bounds(col, row).contains(&position) {
            return None;
        }
        let session = self.session.read(cx);
        if session.active_prompt.is_some()
            || session.file_upload.is_some()
            || session.zmodem_overwrite.is_some()
            || session.osc52_read_prompt.is_some()
            || session.osc8_link_confirm.is_some()
            || session.osc7_setup_open
            || session.osc7337_confirm.is_some()
        {
            return None;
        }
        let config = session.resolved_config(cx);
        if modifiers.is_some_and(|m| !config.link_modifier.matches_modifiers(m)) {
            return None;
        }
        Some((col, row))
    }

    pub(super) fn open_detected_url(&self, url: String, cx: &mut gpui_kit::App) {
        if !Self::is_http_or_https_url(&url) {
            return;
        }
        let (session_id, open_internal) = {
            let s = self.session.read(cx);
            (s.session_id.clone(), s.resolved_config(cx).link_browser_internal)
        };
        if let Some(cb) = &self.callbacks.on_open_url_for_session {
            cb(&session_id, url, open_internal, cx);
        } else if let Some(cb) = &self.callbacks.on_open_url {
            cb(url);
        }
    }

    pub(super) fn ensure_compose_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let placeholder = netcatty_ui::i18n::Messages::current(cx).text("terminal.composeBar.placeholder");
        let generation = self.session.read(cx).compose.editor_generation;
        if self.compose_input_generation != generation {
            self.compose_input_subscription = None;
            self.compose_input = None;
            self.compose_popover = None;
            self.compose_popover_query.clear();
            self.staged_compose_selection = None;
            self.compose_input_generation = generation;
        }
        if let Some(existing) = &self.compose_input {
            if existing.read(cx).presentation().placeholder().as_ref() != placeholder {
                existing.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
            }
            return existing.clone();
        }
        let initial = self.session.read(cx).compose.draft.clone();
        let input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx)
                .submit_on_enter(true)
                .placeholder(placeholder);
            if !initial.is_empty() {
                s.set_value(initial, window, cx);
            }
            s
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let val = state.read(cx).value().to_string();
                    this.session.update(cx, |s, _| {
                        s.compose.edit_draft(val);
                    });
                }
                InputEvent::PressEnter { shift, secondary } => {
                    if !*shift && !state.read(cx).is_composing() {
                        let val = state.read(cx).value().to_string();
                        if val.is_empty() && !secondary && window.modifiers()==Default::default() {
                            this.request_empty_compose_reconnect(cx);
                            return;
                        }
                        if !val.is_empty() {
                            this.session.update(cx, |s, cx| {
                                s.compose.draft = val;
                                s.submit_compose(cx);
                            });
                            let next=this.session.read(cx).compose.draft.clone();
                            state.update(cx, |s, cx| s.set_value(next, window, cx));
                        }
                    }
                }
                _ => {}
            },
        );
        self.compose_input_subscription = Some(sub);
        self.compose_input = Some(input.clone());
        input
    }

    #[cfg(feature="ui-tests")]
    pub fn terminal_search_field(&self) -> Option<Entity<InputState>> { self.search_input.clone() }

    #[cfg(feature="ui-tests")]
    pub fn compose_editor_field(&self) -> Option<Entity<TextareaState>> {
        self.compose_input.clone()
    }

    #[cfg(feature="ui-tests")]
    pub fn directory_search_field(&self)->Option<Entity<InputState>>{self.compose_popover_filter.clone()}

    #[cfg(feature="ui-tests")]
    pub fn branch_delete_focus(&self) -> Option<gpui_kit::FocusHandle> {
        self.compose_pickers.branches.delete_focus.clone()
    }

    pub(super) fn ensure_compose_popover_filter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(existing) = &self.compose_popover_filter {
            return existing.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter..."));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.compose_popover_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        self._input_subscriptions.push(sub);
        self.compose_popover_filter = Some(input.clone());
        input
    }

    pub fn cancel_window_paste(&mut self,id:u64,cx:&mut Context<Self>) {
        self.session.update(cx,|s,cx| {
            if matches!(s.active_prompt, Some(TerminalPrompt::MultilinePasteConfirm{id:current,..}) if current==id) {
                s.active_prompt=None;
                cx.notify();
            }
        });
    }

    pub fn window_paste_dialog(&mut self,id:u64,window:&mut Window,cx:&mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let prompt=self.session.read(cx).active_prompt.clone()?;
        if !matches!(&prompt,TerminalPrompt::MultilinePasteConfirm{id:current,..} if *current==id){return None;}
        self.sync_prompt_inputs(Some(&prompt),window,cx);
        let colors=cx.try_global::<crate::themes::GlobalTerminalAppearance>().and_then(|a|a.protected_dialog_colors).unwrap_or_else(||self.session.read(cx).resolved_colors(cx).1);
        let source=cx.weak_entity();
        Some(render_prompt_modal(netcatty_ui::i18n::Messages::current(cx),window.viewport_size().width,&prompt,&self.prompt_inputs,self.prompt_textarea.as_ref(),&self.prompt_revealed,self.prompt_remember,&colors,
            move |action,w,cx|{let _=source.update(cx,|view,cx| {
                if matches!(view.session.read(cx).active_prompt,Some(TerminalPrompt::MultilinePasteConfirm{id:current,..}) if current==id){view.handle_chrome_action(action,w,cx);}
            });}))
    }

    pub(super) fn sync_prompt_inputs(
        &mut self,
        prompt: Option<&TerminalPrompt>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_sig = prompt.map(|p| match p {
            TerminalPrompt::Password { title, prompt, .. } => format!("pw:{title}:{prompt}"),
            TerminalPrompt::Passphrase { key_label, .. } => format!("pp:{key_label}"),
            TerminalPrompt::KeyboardInteractive {
                name,
                prompts,
                totp_suggestion,
                ..
            } => format!(
                "kbi:{name}:{}:{}",
                prompts.len(),
                totp_suggestion.is_some()
            ),
            TerminalPrompt::HostKeyVerify {
                hostname,
                port,
                fingerprint_sha256,
                ..
            } => format!("hk:{hostname}:{port}:{fingerprint_sha256}"),
            TerminalPrompt::FidoTouch { message, .. } => format!("fido:{message}"),
            TerminalPrompt::FidoPrompt {
                request_id, kind, ..
            } => format!("fidop:{request_id}:{kind:?}"),
            TerminalPrompt::MultilinePasteConfirm { id, .. } => {
                format!("paste:{id}")
            }
        });
        let next_challenge=match prompt {
            Some(TerminalPrompt::KeyboardInteractive{respond,..})=>Some(respond),
            _=>None,
        };
        let same_challenge=match (self.keyboard_challenge.as_ref(),next_challenge) {
            (Some(previous),Some(next))=>previous.same_channel(next),
            (None,None)=>true,
            _=>false,
        };
        if next_sig==self.prompt_signature && same_challenge { return; }
        self.keyboard_challenge=next_challenge.cloned();
        self.prompt_signature = next_sig;
        self.prompt_inputs.clear();
        self.prompt_textarea = None;
        self.prompt_revealed.clear();
        self.prompt_remember = false;
        self.auth_key_dropdown_open = false;
        self.auth_identity_dropdown_open = false;
        self.auth_submit_menu_open = false;

        let Some(p) = prompt else {
            return;
        };

        // Editable monospace Textarea for `MultilinePasteConfirmDialog` (`04b-136`).
        if let TerminalPrompt::MultilinePasteConfirm { text, .. } = p {
            let initial_text = crate::input::normalize_multiline_paste_text(text);
            let ta = cx.new(|cx| {
                let mut s = TextareaState::new(window, cx);
                s.set_value(initial_text, window, cx);
                s
            });
            ta.read(cx).focus_handle(cx).focus(window, cx);
            self.prompt_textarea = Some(ta);
            return;
        }

        let mut focus_index: usize = 0;
        let specs: Vec<(String, bool, Option<String>)> = match p {
            TerminalPrompt::Password {username,hostname,port,reason,..} => {
                let initial_username=username.clone();
                let saved_password = if *reason == netcatty_domain::ssh_login::LoginPromptReason::Rejected {
                    self.callbacks.saved_retry_password.as_ref().and_then(|lookup| {
                        lookup(&self.session.read(cx).session_id, hostname, *port, username, cx)
                    })
                } else { None };
                self.auth_method=TerminalAuthMethod::Password;
                self.auth_selected_key_id=None;
                self.auth_selected_identity_id=None;
                if !initial_username.is_empty() {
                    focus_index = 1;
                }
                vec![
                    (
                        "Username".to_string(),
                        false,
                        (!initial_username.is_empty()).then_some(initial_username),
                    ),
                    (netcatty_ui::i18n::Messages::current(cx).text("terminal.auth.password.placeholder").to_owned(), true, saved_password),
                    (netcatty_ui::i18n::Messages::current(cx).text("terminal.auth.passphrase.placeholder").to_owned(), true, None),
                ]
            }
            TerminalPrompt::Passphrase { .. } => {
                vec![("Enter key passphrase".to_string(), true, None)]
            }
            TerminalPrompt::FidoPrompt {
                kind: FidoPromptKind::Pin,
                ..
            } => {
                vec![("Enter security key PIN".to_string(), true, None)]
            }
            TerminalPrompt::KeyboardInteractive {
                prompts,
                saved_password,
                ..
            } => {
                let password_idx = crate::first_password_prompt_index(prompts);
                let prefill_password = saved_password
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let placements = visible_totp_fill_placements(prompts);
                if let Some(pref) = placements
                    .iter()
                    .position(|pl| *pl == TotpFillPlacement::Preferred)
                {
                    focus_index = pref;
                } else if password_idx == Some(0)
                    && prefill_password.is_some()
                    && prompts.len() > 1
                {
                    focus_index = 1;
                }
                prompts
                    .iter()
                    .enumerate()
                    .map(|(idx, (text, echo))| {
                        let prefill = if password_idx == Some(idx) {
                            prefill_password.clone()
                        } else {
                            None
                        };
                        (text.clone(), !*echo, prefill)
                    })
                    .collect()
            }
            _ => Vec::new(),
        };

        for (placeholder, masked, prefill) in specs {
            let input = cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(placeholder);
                if masked {
                    s = s.masked(true);
                }
                if let Some(val) = prefill {
                    s.set_value(val, window, cx);
                }
                s
            });
            let sub = cx.subscribe_in(
                &input,
                window,
                |this, _state, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.submit_active_prompt(window, cx),
                        InputEvent::Change => {
                            if this.auth_selected_identity_id.is_some() {
                                let password_index = if this.auth_method == TerminalAuthMethod::Password { 1 } else { 2 };
                                if let (Some(user), Some(secret)) = (this.prompt_inputs.first(), this.prompt_inputs.get(password_index)) {
                                    let username = user.read(cx).value();
                                    let password = secret.read(cx).value();
                                    if this.selected_password_identity(username.trim(), &password, cx).is_none() {
                                        this.auth_selected_identity_id = None;
                                    }
                                }
                            }
                            cx.notify();
                        },
                        _ => {}
                    }
                },
            );
            self._input_subscriptions.push(sub);
            self.prompt_inputs.push(input);
            self.prompt_revealed.push(!masked);
        }

        if let Some(target) = self
            .prompt_inputs
            .get(focus_index)
            .or_else(|| self.prompt_inputs.first())
        {
            target.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    pub(super) fn ensure_highlight_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        if let (Some(l), Some(p)) = (&self.hl_label_input, &self.hl_pattern_input) {
            return (l.clone(), p.clone());
        }
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let label_in = cx.new(|cx| InputState::new(window, cx)
            .placeholder(messages.text("terminal.toolbar.hostHighlight.labelPlaceholder")));
        let pattern_in = cx.new(|cx| InputState::new(window, cx)
            .placeholder(messages.text("terminal.toolbar.hostHighlight.patternPlaceholder")));
        for (input, pattern) in [(&label_in, false), (&pattern_in, true)] {
            // These are standalone fields, not a submit form. Enter must
            // not persist a partially typed regex or a just-confirmed IME draft.
            let sub = cx.subscribe_in(input, window, move |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    if pattern && this.hl_error.is_some()
                        && regex::Regex::new(state.read(cx).value().as_ref()).is_ok() {
                        this.hl_error = None;
                    }
                    cx.notify();
                }
            });
            self._input_subscriptions.push(sub);
        }
        self.hl_label_input = Some(label_in.clone());
        self.hl_pattern_input = Some(pattern_in.clone());
        (label_in, pattern_in)
    }

    pub(super) fn selected_password_identity<'a>(&'a self, username: &str, secret: &str, cx: &gpui_kit::App) -> Option<&'a str> {
        self.auth_selected_identity_id.as_deref().filter(|id| {
            secret.is_empty()
                && self.session.read(cx).auth_identities.iter().any(|i| i.id == *id && i.username == username)
        })
    }

    pub(super) fn login_form_ready(&self, cx: &gpui_kit::App) -> bool {
        let (Some(user), Some(input)) = (self.prompt_inputs.first(), self.prompt_inputs.get(1)) else {
            return false;
        };
        let username = user.read(cx).value();
        let username = username.trim();
        if username.is_empty() { return false; }
        let secret = input.read(cx).value();
        match self.auth_method {
            TerminalAuthMethod::Password => !secret.is_empty() || self.selected_password_identity(username, &secret, cx).is_some(),
            TerminalAuthMethod::Key | TerminalAuthMethod::Certificate => self.auth_selected_key_id.is_some(),
        }
    }

    pub(super) fn submit_active_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let login = self
            .session
            .read(cx)
            .active_prompt
            .as_ref()
            .and_then(|prompt| match prompt {
                TerminalPrompt::Password {
                    respond,
                    hostname,
                    port,
                    username,
                    ..
                } => Some((respond.clone(), hostname.clone(), *port, username.clone())),
                _ => None,
            });
        let submitted = if let Some((respond, hostname, port, previous_username)) = login {
            if respond.is_closed() || !self.login_form_ready(cx) { return; }
            let username = self.prompt_inputs[0].read(cx).value().trim().to_owned();
            let secret = self.prompt_inputs[1].read(cx).value().to_string();
            let identity_id = if self.auth_method == TerminalAuthMethod::Password {
                self.selected_password_identity(&username, &secret, cx).map(str::to_owned)
            } else {
                None
            };
            let result = if let Some(resolve) = &self.callbacks.resolve_login {
                resolve(
                    TerminalLoginSelection {
                        session_id: self.session.read(cx).session_id.clone(),
                        hostname,
                        port,
                        previous_username,
                        username: username.clone(),
                        method: self.auth_method,
                        key_id: self.auth_selected_key_id.clone(),
                        identity_id,
                        secret,
                        remember: self.prompt_remember,
                    },
                    cx,
                )
            } else {
                Ok(Some(netcatty_domain::ssh_login::SshLogin::password(
                    username.clone(),
                    secret,
                    self.prompt_remember,
                )))
            };
            match result {
                Ok(None) => {
                    self.session.update(cx, |s, cx| {
                        s.auth_username = username;
                        s.active_prompt = None;
                        cx.notify();
                    });
                    true
                }
                Ok(Some(answer)) if !respond.is_closed() => {
                    let sent = respond.try_send(Some(answer)).is_ok();
                    if sent {
                        self.session.update(cx, |s, cx| {
                            s.auth_username = username;
                            s.active_prompt = None;
                            cx.notify();
                        });
                    }
                    sent
                }
                Err(err) => {
                    self.session.update(cx, |s, cx| {
                        s.push_connection_log(err);
                        cx.notify();
                    });
                    false
                }
                _ => false,
            }
        } else {
            let values = self
                .prompt_inputs
                .iter()
                .map(|e| e.read(cx).value().to_string())
                .collect();
            self.session.update(cx, |s, cx| {
                s.submit_auth_prompt(values, self.prompt_remember, cx)
            })
        };
        if submitted {
            self.prompt_inputs.clear();
            self.prompt_textarea = None;
            self.prompt_signature = None;
            self.prompt_remember = false;
            self.auth_key_dropdown_open = false;
            self.auth_identity_dropdown_open = false;
            self.auth_submit_menu_open = false;
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

}
