use super::*;

impl TerminalEngine {
    pub(crate) fn set_conpty_supported(&self, enabled: bool) {
        self.inner.lock().screen_switch.set_win32(enabled.then_some(false));
    }
}

impl TerminalSessionEntity {
    pub fn display_status(&self) -> SessionStatus {
        if self.auto_reconnect_notice.is_some() {
            SessionStatus::Reconnecting
        } else {
            self.status
        }
    }

    pub fn set_transport_protocol(&mut self, protocol: &str, cx: &mut Context<Self>) {
        if self.protocol == protocol {
            return;
        }
        self.protocol = protocol.to_owned();
        self.engine.set_conpty_supported(cfg!(windows) && protocol == "local");
        self.file_path_shell = None;
        self.pending_path_draft = None;
        self.local_cwd_probe.reset_protocol();
        self.resolve_local_startup = None;
        self.engine.inner.lock().title_signals.configure(
            crate::session_title::Mode::current(cx), protocol == "ssh",
        );
    }

    pub fn new(
        session_id: impl Into<String>,
        label: impl Into<String>,
        address: impl Into<String>,
        protocol: impl Into<String>,
        sink: Arc<dyn TerminalByteSink>,
        stream: Option<TerminalByteStream>,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        cx: &mut Context<Self>,
    ) -> Self {
        let session_id = session_id.into();
        let engine = Arc::new(TerminalEngine::new(80, 24, config.scrollback));
        engine.configure_images(config.inline_images);
        let protocol_str: String = protocol.into();
        engine.set_conpty_supported(cfg!(windows) && protocol_str == "local");
        engine.inner.lock().title_signals.configure(crate::session_title::Mode::current(cx), protocol_str == "ssh");
        let kitty_enabled=cx.try_global::<crate::input::KeyboardPreferences>()
            .map(|p|p.kitty_protocol).unwrap_or(config.kitty_keyboard_protocol);
        engine.inner.lock().keyboard=keyboard_negotiation::Negotiation::new(kitty_enabled);
        let mut config=config;
        config.kitty_keyboard_protocol=kitty_enabled;
        let keyboard_preferences=cx.observe_global::<crate::input::KeyboardPreferences>(|_,cx|{
            cx.notify();
        });
        if let Some(prefs) = cx.try_global::<crate::input::MousePreferences>() {
            config.normalize_text_on_copy = prefs.normalize_text;
            config.word_separators.clone_from(&prefs.word_separators);
        }
        if let Some(prefs)=cx.try_global::<crate::input::PastePreferences>() {prefs.apply(&mut config);}
        let paste_preferences=cx.observe_global::<crate::input::PastePreferences>(|session,cx| {
            cx.global::<crate::input::PastePreferences>().apply(&mut session.config);
            cx.notify();
        });
        if let Some(prefs) = cx.try_global::<crate::input::ScrollPreferences>() {
            prefs.apply(&mut config);
            engine.set_scrollback(config.scrollback);
            engine.inner.lock().screen_switch.preserve_scrollback_on_clear = !prefs.clear_wipes_scrollback;
        }
        let prompt_enabled = cx.try_global::<crate::input::ForcePromptNewLine>().is_some_and(|p| p.0);
        engine.set_force_prompt_new_line(prompt_enabled);
        let prompt_line_preference = cx.observe_global::<crate::input::ForcePromptNewLine>(|session, cx| {
            session.engine.set_force_prompt_new_line(cx.global::<crate::input::ForcePromptNewLine>().0);
        });
        engine.set_scroll_on_output(config.scroll_on_output);
        let scroll_preferences = cx.observe_global::<crate::input::ScrollPreferences>(|session, cx| {
            let prefs = cx.global::<crate::input::ScrollPreferences>();
            prefs.apply(&mut session.config);
            session.engine.inner.lock().screen_switch.preserve_scrollback_on_clear = !prefs.clear_wipes_scrollback;
            session.engine.set_scrollback(session.config.scrollback);
            session.engine.set_scroll_on_output(session.config.scroll_on_output);
            cx.notify();
        });
        engine.set_word_separators(&config.word_separators);
        let mouse_preferences = cx.observe_global::<crate::input::MousePreferences>(|session,cx| {
            let prefs = cx.global::<crate::input::MousePreferences>();
            session.config.normalize_text_on_copy = prefs.normalize_text;
            session.config.word_separators.clone_from(&prefs.word_separators);
            session.engine.set_word_separators(&prefs.word_separators);
            cx.notify();
        });
        let allow_passwords = cx.try_global::<crate::backend::BroadcastPasswordPreference>().is_some_and(|p|p.enabled);
        let broadcast_password = cx.observe_global::<crate::backend::BroadcastPasswordPreference>(|session,cx| {
            session.compose.allow_broadcast_during_password = cx.global::<crate::backend::BroadcastPasswordPreference>().enabled;
            cx.notify();
        });
        if !cx.has_global::<crate::backend::TerminalSearchPreference>() {
            cx.set_global(crate::backend::TerminalSearchPreference { open: false, save: None });
        }
        let search_open = cx.global::<crate::backend::TerminalSearchPreference>().open;
        let search_preference = cx.observe_global::<crate::backend::TerminalSearchPreference>(|session, cx| {
            let open = cx.global::<crate::backend::TerminalSearchPreference>().open;
            if session.search.open != open {
                session.search.open = open;
                if !open && should_reset_on_shared_search_close(&session.search.query) {
                    session.search.reset();
                    session.engine.clear_selection();
                }
                cx.notify();
            }
        });
        if !cx.has_global::<crate::backend::TerminalComposePreference>() {
            cx.set_global(crate::backend::TerminalComposePreference::default());
        }
        let compose_open = cx.global::<crate::backend::TerminalComposePreference>().open;
        let compose_preference = cx.observe_global::<crate::backend::TerminalComposePreference>(|session, cx| {
            let open = cx.global::<crate::backend::TerminalComposePreference>().open;
            if session.compose.open != open {
                session.set_compose_visibility(open);
                cx.notify();
            }
        });
        let highlight_enabled = config.keyword_highlight_enabled;
        let highlight_rules = default_keyword_highlight_rules();
        let compiled_highlights = if highlight_enabled {
            compile_highlight_rules(&highlight_rules)
        } else {
            Vec::new()
        };
        let theme = theme.unwrap_or_else(default_dark_theme);

        // Background pump ingests raw bytes directly into `TerminalEngine` off the UI thread (#1711).
        let pump_task = stream.map(|rx| Self::pump_stream(Arc::clone(&engine), rx, cx));

        // 16ms (~60Hz) frame-coalesced UI wakeup so high-output floods never saturate GPUI (#1711).
        let engine_tick = Arc::clone(&engine);
        let frame_task = Some(cx.spawn(async move |this, cx| {
            let mut pending_search = None;
            loop {
                // Sleep indefinitely when nothing can change the frame. Producers
                // signal the false-to-true dirty transition, including off-thread
                // byte ingestion and terminal side events. Keep the old 16ms
                // cadence while coalescing output, expiring a synchronized frame
                // or waiting for a pending search refresh.
                if !engine_tick.dirty.needs_tick(
                    engine_tick.synchronized_output(),
                    pending_search.is_some(),
                ) {
                    engine_tick.dirty.wait().await;
                }
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let now = cx.background_executor().now();
                let dirty = engine_tick.take_dirty();
                let due = pending_search.is_some_and(|(_, deadline)| now >= deadline);
                if !dirty && !due { continue; }
                let res = this.update(cx, |session, cx| {
                    if dirty {
                        session.drain_engine_side_events(cx);
                        session.restore_split_directory_if_ready();
                        session.observe_local_prompt(cx);
                    }
                    let revision = session.engine.search_revision();
                    if !session.search.open || session.search.query.is_empty() || session.search.last_search_revision == revision {
                        pending_search = None;
                    } else if pending_search.is_none_or(|(previous, _)| previous != revision) {
                        pending_search = Some((revision, now + Duration::from_millis(200)));
                    } else if due {
                        session.engine.find(&mut session.search, search::Step::Refresh);
                        pending_search = None;
                    }
                    cx.notify();
                });
                if res.is_err() { break; }
            }
        }));

        let label_str = label.into();
        let address_str = address.into();
        let sensitive_flag = Arc::clone(&engine.sensitive_input);
        let sensitive_reader_guard =
            crate::broadcast_policy::register_terminal_sensitive_input_reader(
                session_id.clone(),
                move || sensitive_flag.load(Ordering::Acquire),
            );

        Self {
            weak_self:cx.weak_entity(),
            _keyboard_preferences:keyboard_preferences,
            _search_preference: search_preference,
            _compose_preference: compose_preference,
            _broadcast_password:broadcast_password,
            _mouse_preferences:mouse_preferences,
            _paste_preferences:paste_preferences,
            _scroll_preferences: scroll_preferences,
            _prompt_line_preference: prompt_line_preference,
            _title_mode: cx.observe_global::<crate::session_title::Mode>(|session,cx| {
                session.engine.inner.lock().title_signals.configure(crate::session_title::Mode::current(cx), session.protocol=="ssh");
                cx.notify();
            }),
            presentation: Default::default(),
            launch_agent: None,
            custom_name: None,
            session_id,
            host_id: None,
            host_theme_override: None,
            host_theme_id: None,
            is_ephemeral: true,
            host_font_family: None,
            host_font_size: None,
            host_font_weight: None,
            session_font_size: None,
            pending_initial_cwd: None,
            archive_links_eligible: cfg!(target_os = "linux") && protocol_str == "local",
            distro: None,
            file_path_shell: None,
            pending_path_draft: None,
            completion_os: if protocol_str == "local" { std::env::consts::OS } else { "" },
            completion_group:None,
            completion_block_rewrites: protocol_str!="local",
            manual_distro: None,
            os_override: None,
            avatar_override: None,
            label: label_str,
            connection_address: address_str.clone(),
            network_target: None,
            ssh_transport: None,
            require_fresh_connection: false,
            ephemeral_host: false,
            address: address_str,
            file_drop_policy: netcatty_domain::protocol::terminal_drop_policy(Some(&protocol_str), false, false),
            protocol: protocol_str,
            encoding: "utf-8".to_string(),
            session_logging: false,
            can_open_session_log: false,
            status: SessionStatus::Connecting,
            connection_stage: Some(TerminalConnectionStage::Connecting),
            connection_attempt: 0,
            has_ever_connected: false,
            connection_progress_pct: CONNECTION_PROGRESS_START,
            connection_detail: None,
            auto_reconnect_notice:None,
            reconnect_message:None,
            chain_progress: None,
            connection_clock:Default::default(),
            is_awaiting_user_input: false,
            restore_disconnected: false,
            last_error: None,
            exit_code: None,
            title: None,
            cwd: None,
            local_cwd_probe: Default::default(),
            win32_prompt: None,
            stats: None,
            active_prompt: None,
            paste_sequence:0,
            paste_echo_timer: None,
            auth_username: String::new(),
            auth_retry_message: None,
            auth_keys: Vec::new(),
            auth_identities: Vec::new(),
            connection_logs: Vec::new(),
            is_network_device: false,
            system_sidebar_eligible: false,
            network_tip_eligible: false,
            network_tip_visible: None,
            ctrl_h_backspace: false,
            file_upload: None,
            zmodem_overwrite: None,
            osc52_read_prompt: None,
            pending_osc52_reads: VecDeque::new(),
            osc8_link_confirm: None,
            osc7_setup_open: false,
            osc7_setup_running: false,
            osc7337_confirm: None,
            telnet_local_echo: false,
            pane_focused_in_active_window: false,
            companion_rdp: false,
            companion_vnc: false,
            script_recording: crate::chrome::ScriptRecordingBarState::default(),
            script_banner: None,
            notifications: Vec::new(),
            search: SearchState { open: search_open, ..Default::default() },
            compose: ComposeState {open:compose_open,allow_broadcast_during_password:allow_passwords,..ComposeState::default()},
            config,
            theme,
            highlight_enabled,
            highlight_rules,
            compiled_highlights,
            engine,
            sink,
            history_prompt: None,
            resolve_local_startup: None,
            on_history_command: None,
            on_bell: None,
            on_osc7337: None,
            on_osc_notification: None,
            broadcast: None,
            broadcast_suffix: None,
            compose_group: None,
            workspace_compose: false,
            external_mcp_owned: false,
            attached_popup: false,
            _pump_task: pump_task,
            startup_task: None,
            pending_startup: None,
            snippet_replaces_startup: false,
            startup_line_delay: false,
            _frame_task: frame_task,
            _sensitive_reader_guard: sensitive_reader_guard,
        }
    }

    pub fn is_external_mcp_owned(&self) -> bool {
        self.external_mcp_owned
    }

    /// Ownership follows the live terminal across reconnects and pane moves.
    pub fn mark_external_mcp_owned(&mut self, global: &BroadcastBus) {
        self.external_mcp_owned = true;
        global.mark_external_mcp_owned(&self.session_id);
        for bus in self.broadcast.iter().chain(self.compose_group.iter()) {
            bus.mark_external_mcp_owned(&self.session_id);
        }
    }

    pub fn register_broadcast_peer(&self, bus: &BroadcastBus) {
        if self.external_mcp_owned {
            bus.mark_external_mcp_owned(&self.session_id);
        }
        bus.register_keyboard(&self.session_id,self.weak_self.clone());
        bus.register_guarded(self.session_id.clone(), Arc::clone(&self.sink), self.engine.sensitive_input.clone());
    }

    pub fn set_compose_group(&mut self, group: Arc<BroadcastBus>, workspace: bool) {
        self.workspace_compose = workspace;
        self.register_broadcast_peer(&group);
        self.compose_group = Some(group);
    }

    pub fn compose_group(&self) -> Option<&Arc<BroadcastBus>> {
        self.compose_group.as_ref().or(self.broadcast.as_ref())
    }

    pub(crate) fn broadcast_toggle_scope(&self) -> Option<crate::backend::BroadcastScope> {
        let bus = self.broadcast.as_ref()?;
        (self.workspace_compose || self.compose_group()?.has_multiple_members()).then(|| bus.scope())
    }

    pub fn attach_broadcast(&mut self, bus: Arc<BroadcastBus>) {
        self.register_broadcast_peer(&bus);
        self.broadcast = Some(bus);
    }

    /// Feed raw bytes directly into the underlying VT engine (thread-safe; coalesced by the 16ms frame pump).
    pub fn push_bytes(&self, bytes: &[u8]) {
        self.engine.feed_bytes(bytes);
    }

    /// Replace the outbound byte sink (e.g. on reconnect) while keeping scrollback and view identity.
    pub fn replace_sink(&mut self, sink: Arc<dyn TerminalByteSink>) {
        let keep_restored_cwd = self.restore_disconnected
            && self.protocol == "local"
            && self.cwd.is_some()
            && self.local_cwd_probe.source.is_none();
        self.local_cwd_probe.cancel();
        self.startup_task = None;
        self.pending_startup = None;
        self.snippet_replaces_startup = false;
        self.engine.prepare_reconnect();
        self.stats = None;
        self.reconnect_message = None;
        self.connection_attempt = self.connection_attempt.wrapping_add(1);
        self.reset_attempt_feedback();
        sink.set_text_encoding(&self.encoding);
        // The view may already match the retained grid and never send a resize
        // after reconnecting. Seed the replacement transport with that grid.
        let (cols, rows) = self.engine.dimensions();
        sink.resize(cols as u16, rows as u16);
        self.sink = sink;
        if let Some(prompt) = self.zmodem_overwrite.take() {
            (prompt.respond)(ZmodemOverwriteAction::Cancel, false);
        }
        if let Some(upload) = self.file_upload.take() { (upload.cancel)(); }
        self.osc7337_confirm = None;
        self.osc52_read_prompt = None;
        self.pending_osc52_reads.clear();
        self.osc8_link_confirm = None;
        self.telnet_local_echo = false;
        let restored = keep_restored_cwd.then(|| self.cwd.take()).flatten();
        self.end_compose_attempt();
        self.cwd = restored;
        self.local_cwd_probe.skip_initial = false;
        self.compose.pending_shell_input = 0;
        self.pending_path_draft = None;
        self.broadcast_suffix = None;
        self.compose.wait_for_output = None;
        if let Some(group) = &self.compose_group {
            self.register_broadcast_peer(group);
        }
        if let Some(bus) = &self.broadcast {
            bus.register_guarded(self.session_id.clone(), Arc::clone(&self.sink), self.engine.sensitive_input.clone());
        }
    }

    pub fn detach_stream(&mut self) {
        self._pump_task = None;
    }

    /// Attach or replace the inbound event stream pump (e.g. after reconnect).
    pub fn attach_stream(&mut self, stream: TerminalByteStream, cx: &mut Context<Self>) {
        self._pump_task = Some(Self::pump_stream(Arc::clone(&self.engine), stream, cx));
    }

    pub(super) fn pump_stream(
        engine: Arc<TerminalEngine>,
        stream: TerminalByteStream,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        use std::future::{poll_fn, Future};
        use std::task::Poll;
        cx.spawn(async move |this, cx| {
            let mut fragment: Option<prompt_line_break::PromptFragment> = None;
            loop {
                let event = if let Some(partial) = fragment.as_ref() {
                    let remaining = partial.deadline.saturating_duration_since(std::time::Instant::now());
                    let mut timer = std::pin::pin!(cx.background_executor().timer(remaining));
                    let mut incoming = std::pin::pin!(stream.recv());
                    poll_fn(|cx| {
                        // Drain already queued writes using producer timestamps. A busy
                        // window can otherwise merge writes that arrived far apart.
                        if let Poll::Ready(event) = incoming.as_mut().poll(cx) {
                            return Poll::Ready(Some(event));
                        }
                        timer.as_mut().poll(cx).map(|()| None)
                    })
                    .await
                } else {
                    Some(stream.recv().await)
                };
                let mut partial = fragment.take();
                if let (Some(chunk), Some(Ok(TerminalByteEvent::Output { bytes: data, received_at }))) = (&mut partial, &event) {
                    if chunk.append(data, *received_at) {
                        if chunk.complete() {
                            chunk.write(&engine);
                        } else {
                            fragment = partial;
                        }
                        continue;
                    }
                }
                if let Some(chunk) = partial {
                    chunk.write(&engine);
                }
                match event {
                    Some(Ok(TerminalByteEvent::Output { bytes: data, received_at })) => {
                        fragment = prompt_line_break::PromptFragment::start(&engine, &data, received_at);
                        if fragment.is_none() {
                            engine.feed_bytes(&data);
                        }
                    }
                    Some(Ok(other)) => {
                        let _ = this.update(cx, |session, cx| session.apply_backend_event(other, cx));
                    }
                    Some(Err(_)) => break,
                    None => {}
                }
            }
        })
    }

    /// Append a line to the connection progress log list (capped at `MAX_CONNECTION_PROGRESS_LOGS` = 300).
    pub fn push_connection_log(&mut self, line: impl Into<String>) {
        let text = line.into();
        if text.trim().is_empty() {
            return;
        }
        self.connection_logs.push(text);
        if self.connection_logs.len() > MAX_CONNECTION_PROGRESS_LOGS {
            let excess = self.connection_logs.len() - MAX_CONNECTION_PROGRESS_LOGS;
            self.connection_logs.drain(0..excess);
        }
    }

    /// Update the known OS / distro key (e.g. `"ubuntu"`, `"debian"`, `"macos"`, `"linux"`)
    /// used by `TerminalConnectionDialog` to render the real `DistroAvatar` SVG badge.
    pub fn set_distro(&mut self, distro: Option<String>, cx: &mut Context<Self>) {
        self.distro = distro;
        cx.notify();
    }

    /// Associate this session with a vault host & optional per-host theme override metadata
    /// for live resolution through `GlobalTerminalAppearance`.
    pub fn resolved_colors(
        &self,
        cx: &gpui_kit::App,
    ) -> (
        crate::themes::TerminalPalette,
        crate::themes::TerminalChromeColors,
    ) {
        if let Some(appearance) = cx.try_global::<crate::themes::GlobalTerminalAppearance>() {
            let resolved = appearance.resolve_for_host(
                self.host_id.as_deref(),
                self.host_theme_override,
                self.host_theme_id.as_deref(),
                self.is_ephemeral,
            );
            (resolved.palette, resolved.chrome)
        } else {
            (self.theme.palette(), self.theme.chrome_colors())
        }
    }

    pub fn resolved_config(&self, cx: &gpui_kit::App) -> TerminalConfig {
        let mut config = self.config.clone();
        if let Some(keys)=cx.try_global::<crate::input::KeyboardPreferences>() {keys.apply(&mut config);}
        if let Some(global) = cx.try_global::<crate::themes::GlobalTerminalAppearance>() {
            config.font_family = self
                .host_font_family
                .as_ref()
                .unwrap_or(&global.terminal_font_family)
                .clone();
            config.font_size = self
                .session_font_size
                .or(self.host_font_size)
                .unwrap_or(global.terminal_font_size);
            config.font_weight = self.host_font_weight.unwrap_or(global.terminal_font_weight);
            global.text_options.apply(&mut config);
        }
        config
    }

    pub(crate) fn copy_hostname(&self) -> Option<&str> {
        if self.protocol == "local" { return None; }
        // Do not copy a display label, username or port. Restored panes can
        // have an address before their structured endpoint has been attached.
        let hostname = if let Some(target) = &self.network_target {
            target.hostname.trim()
        } else {
            let addr = self.address.trim().rsplit('@').next()?;
            if let Some(bracketed) = addr.strip_prefix('[') {
                bracketed.split_once(']')?.0
            } else if let Some((name, port)) = addr.split_once(':') {
                if port.parse::<u16>().is_ok() {name} else {addr}
            } else {addr}
        };
        (!hostname.is_empty() && hostname != "localhost").then_some(hostname)
    }

    pub fn set_host_appearance_meta(
        &mut self,
        host_id: Option<String>,
        host_theme_override: Option<bool>,
        host_theme_id: Option<String>,
        is_ephemeral: bool,
        cx: &mut Context<Self>,
    ) {
        if self.host_id != host_id { self.network_tip_visible = None; }
        self.host_id = host_id;
        self.host_theme_override = host_theme_override;
        self.host_theme_id = host_theme_id;
        self.is_ephemeral = is_ephemeral;
        cx.notify();
    }

    /// Switch active terminal text encoding (canonicalized via `terminal_encoding::normalize_terminal_encoding`).
    pub fn set_encoding(&mut self, encoding: impl Into<String>, cx: &mut Context<Self>) {
        let raw = encoding.into();
        self.encoding = crate::terminal_encoding::normalize_terminal_encoding(Some(&raw)).to_owned();
        self.sink.set_text_encoding(&self.encoding);
        cx.notify();
    }

    /// Update the toolbar after the session log owner changes state.
    pub fn set_session_log_status(&mut self, active: bool, can_open: bool, cx: &mut Context<Self>) {
        if self.session_logging != active || self.can_open_session_log != can_open {
            self.session_logging = active;
            self.can_open_session_log = can_open;
            cx.notify();
        }
    }

    /// Populate vault snippets available to the Compose Bar quick-snippets popover.
    pub fn set_compose_snippets(&mut self, snippets: Vec<ComposeSnippet>, cx: &mut Context<Self>) {
        self.compose.available_snippets = snippets;
        cx.notify();
    }

    /// Populate directory picker entries & optional home directory for `ComposeDirectoryPicker`.
    pub fn set_compose_directories(
        &mut self,
        entries: Vec<ComposeDirectoryEntry>,
        home: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.compose.directory_list_generation=self.compose.directory_list_generation.wrapping_add(1);
        self.compose.directory_entries = entries;
        if home.is_some() {
            self.compose.cwd_home = home;
        }
        self.compose.directory_loading = false;
        cx.notify();
    }

    /// Apply a structured connection progress event emitted by the transport layer.
    pub fn refresh_connection_clock(&mut self){
        let hop=self.chain_progress.as_ref().map_or(1,|p|p.current_hop);
        let running=matches!(self.status,SessionStatus::Connecting|SessionStatus::Reconnecting)
            && !matches!(self.protocol.as_str(),"local"|"serial") && self.auto_reconnect_notice.is_none();
        self.connection_clock.observe(std::time::Instant::now(),hop,self.connection_stage,running,
            self.is_awaiting_user_input || self.active_prompt.is_some(),self.connection_progress_pct);
    }
    pub fn apply_connection_progress(&mut self, ev: TerminalConnectionProgress) {
        if ev.stage == TerminalConnectionStage::Connecting
            && ev.hop <= 1
            && self.status != SessionStatus::Connecting
        {
            self.connection_progress_pct = CONNECTION_PROGRESS_START;
        }
        self.connection_stage = Some(ev.stage);
        let hop_pct = if ev.progress_percent > 0 {
            ev.progress_percent.min(CONNECTION_PROGRESS_CAP)
        } else {
            resolve_hop_connection_progress(ev.hop, ev.total_hops)
        };
        self.connection_progress_pct =
            advance_monotonic_connection_progress(self.connection_progress_pct, hop_pct);
        self.is_awaiting_user_input = ev
            .detail
            .as_deref()
            .is_some_and(|d| d.to_ascii_lowercase().contains("waiting for user input"));
        self.connection_detail = ev.detail.clone();
        self.chain_progress = if ev.total_hops > 1 {
            Some(ChainProgress {
                current_hop: ev.hop.max(1),
                total_hops: ev.total_hops,
                current_host_label: (!ev.label.is_empty()).then_some(ev.label.clone()),
                current_host_address: (!ev.address.is_empty()).then_some(ev.address.clone()),
            })
        } else {
            None
        };
        if !ev.log_line.trim().is_empty() {
            self.push_connection_log(ev.log_line.clone());
        }
        if ev.stage == TerminalConnectionStage::Error {
            self.last_error = ev.detail.or_else(|| {
                (!ev.log_line.trim().is_empty()).then_some(ev.log_line)
            });
            self.active_prompt = None;
            self.is_awaiting_user_input = false;
            self.auth_retry_message = None;
            self.status = SessionStatus::Error;
        } else if ev.stage == TerminalConnectionStage::Connected
            || ev.stage == TerminalConnectionStage::Shell
        {
            self.is_awaiting_user_input = false;
        }
        self.refresh_connection_clock();
    }

    /// Update the session connection status and notify observers.
    pub fn can_reconnect_on_enter(&self) -> bool {
        !self.attached_popup
            && matches!(self.status, SessionStatus::Disconnected | SessionStatus::Error)
            && self.active_prompt.is_none()
            && self.file_upload.is_none()
            && self.zmodem_overwrite.is_none()
            && self.script_banner.is_none()
            && self.osc52_read_prompt.is_none()
            && self.osc8_link_confirm.is_none()
            && !self.osc7_setup_open
            && self.osc7337_confirm.is_none()
    }

    pub fn apply_terminal_config(&mut self, mut next: TerminalConfig, cx: &mut Context<Self>) {
        // Keep session's resolved Kitty protocol selection intact unless restarted.
        next.kitty_keyboard_protocol = self.config.kitty_keyboard_protocol;
        self.engine.configure_images(next.inline_images);
        self.engine.set_scrollback(next.scrollback);
        self.engine.set_word_separators(&next.word_separators);
        self.engine.set_scroll_on_output(next.scroll_on_output);
        self.engine.set_user_cursor_preference(next.cursor_shape, next.cursor_blink);
        if self.highlight_enabled != next.keyword_highlight_enabled {
            self.highlight_enabled = next.keyword_highlight_enabled;
            self.compiled_highlights = if self.highlight_enabled {
                compile_highlight_rules(&self.highlight_rules)
            } else {
                Vec::new()
            };
        }
        self.config = next;
        cx.notify();
    }

    pub fn request_osc8_link_confirm(&mut self, uri: String, cx: &mut Context<Self>) {
        self.osc8_link_confirm = Some(uri);
        cx.notify();
    }

    pub fn respond_osc8_link_confirm(
        &mut self,
        confirm: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let uri = self.osc8_link_confirm.take();
        cx.notify();
        if confirm { uri } else { None }
    }

    pub fn request_osc7337_confirm(
        &mut self,
        req: Osc7337ExternalEditorRequest,
        cx: &mut Context<Self>,
    ) {
        self.osc7337_confirm = Some(req);
        cx.notify();
    }

    pub fn respond_osc7337_confirm(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Osc7337ExternalEditorRequest> {
        let req = self.osc7337_confirm.take();
        cx.notify();
        req
    }

    pub fn respond_osc52_read(&mut self, allow: bool, cx: &mut Context<Self>) {
        if let Some(prompt) = self.osc52_read_prompt.take() {
            if allow && self.status == SessionStatus::Connected {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let reply = (prompt.format)(&text);
                self.sink.send_bytes_sensitive(Bytes::from(reply.into_bytes()));
            }
        }
        if allow {
            // Do not keep stale queued read requests after a prompt if disconnected.
            if self.status == SessionStatus::Connected {
                self.osc52_read_prompt = self.pending_osc52_reads.pop_front();
            } else {
                self.pending_osc52_reads.clear();
            }
        } else {
            self.pending_osc52_reads.clear();
        }
        cx.notify();
    }

    pub(super) fn reset_attempt_feedback(&mut self) {
        self.osc7_setup_open = false;
        self.osc7_setup_running = false;
        self.connection_clock.restart();
        self.auth_retry_message = None;
        self.active_prompt = None;
        self.exit_code = None;
        self.connection_progress_pct = CONNECTION_PROGRESS_START;
        self.connection_stage = Some(TerminalConnectionStage::Connecting);
        self.connection_detail = None;
        self.chain_progress = None;
        self.is_awaiting_user_input = false;
        self.restore_disconnected = false;
        self.last_error = None;
    }

    pub fn set_status(&mut self, status: SessionStatus, cx: &mut Context<Self>) {
        if status != SessionStatus::Connected {
            self.local_cwd_probe.cancel();
        }
        if matches!(status, SessionStatus::Disconnected | SessionStatus::Error) {
            if self.status != status {
                self.end_compose_attempt();
            }
            self.startup_task = None;
            self.pending_startup = None;
            self.osc7_setup_open = false;
            self.osc7_setup_running = false;
            self.osc7337_confirm = None;
            self.osc52_read_prompt = None;
            self.pending_osc52_reads.clear();
            self.telnet_local_echo = false;
        }
        if self.status != status {
            self.auth_retry_message = None;
            match status {
                SessionStatus::Connecting | SessionStatus::Reconnecting => self.reset_attempt_feedback(),
                SessionStatus::Connected => {
                    self.has_ever_connected = true;
                    self.last_error = None;
                    self.connection_stage = Some(TerminalConnectionStage::Connected);
                    self.connection_progress_pct = 100;
                    self.is_awaiting_user_input = false;
                }
                SessionStatus::Disconnected => {
                    self.active_prompt = None;
                    self.connection_detail = None;
                    self.chain_progress = None;
                    self.is_awaiting_user_input = false;
                }
                SessionStatus::Error => {
                    self.active_prompt = None;
                    self.chain_progress = None;
                    self.connection_stage = Some(TerminalConnectionStage::Error);
                    self.is_awaiting_user_input = false;
                }
            }
        }
        if matches!(status, SessionStatus::Connected | SessionStatus::Disconnected | SessionStatus::Error) {
            self.reconnect_message = None;
        }
        let connected = status == SessionStatus::Connected && self.status != status;
        self.status = status;
        if connected {
            if let Some((command, session_override, delay_ms)) = self.pending_startup.take() {
                self.schedule_startup(command, session_override, delay_ms, cx);
            }
        }
        self.refresh_connection_clock();
        if connected && self.compose.open { self.refresh_compose_context(false,cx); }
        cx.notify();
    }

    /// Update compose-bar Git branch, branch list & dirty-file / diff stats.
    pub fn set_git_status(&mut self, branch: Option<String>, dirty_count: usize, cx: &mut Context<Self>) {
        self.compose.git_branch = branch;
        self.compose.git_dirty_count = dirty_count;
        cx.notify();
    }



    pub fn agent_icon(&self, cx: &gpui_kit::App) -> Option<(&'static str, crate::session_title::Activity)> {
        self.presentation.agent_icon(crate::session_title::Mode::current(cx), self.launch_agent)
    }

    /// Electron resolveSessionTabTitle keeps external MCP provenance visible
    /// through OSC title changes and renames, without persisting the prefix.
    pub fn tab_title(&self, cx: &gpui_kit::App) -> String {
        if self.external_mcp_owned {
            let connection = self.custom_name.as_deref().filter(|name| !name.is_empty())
                .unwrap_or_else(|| if self.label.is_empty() { &self.address } else { &self.label });
            format!("[AI] {connection}")
        } else {
            self.display_title(cx).to_owned()
        }
    }

    /// The focus sidebar searches the stored presentation independently
    /// of the custom name, display-only prefixes and raw OSC title.
    pub(crate) fn dynamic_title(&self) -> Option<&str> {
        self.presentation.dynamic.as_deref()
    }

    pub fn display_title<'a>(&'a self, cx: &gpui_kit::App) -> &'a str {
        let label = if self.label.is_empty() { self.address.as_str() } else { &self.label };
        self.presentation.display(crate::session_title::Mode::current(cx), label, self.custom_name.as_deref())
    }

    pub(super) fn update_reported_title(&mut self, title: Option<String>, cx: &gpui_kit::App) {
        self.presentation.report_title(title.as_deref().unwrap_or_default(), crate::session_title::Mode::current(cx));
        self.engine.inner.lock().title_signals.set_known(self.presentation.provider.is_some());
        self.title = title;
    }

}
