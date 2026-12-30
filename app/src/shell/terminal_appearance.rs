mod device_preferences;
mod network_tip;
use super::{NetcattyShell, SidePanelAction};
use crate::theme::terminal_appearance::terminal_font_family_name;
use gpui_kit::{App, Context, Entity, Global};
use netcatty_domain::appearance;
use netcatty_domain::models::{AppSettings, Host, KeywordHighlightRule as DomainHighlightRule};
use netcatty_domain::models::settings::SessionSshTransport;
use netcatty_terminal::{
    CursorShape, GlobalTerminalAppearance, HostInfoBarTitleMode, KeywordHighlightRule,
    LinkModifier, Osc52Policy, OscNotificationMode, TerminalConfig, TerminalSessionEntity,
};

#[derive(Clone)]
pub(crate) struct DefaultHostTerminalConfig(pub TerminalConfig);

impl Global for DefaultHostTerminalConfig {}

fn to_terminal_highlight_rule(rule: &DomainHighlightRule) -> KeywordHighlightRule {
    KeywordHighlightRule {
        id: rule.id.clone(),
        label: rule.label.clone(),
        patterns: rule.patterns.clone(),
        color: rule.color.clone(),
        enabled: rule.enabled,
        customized: rule.customized.unwrap_or(false),
    }
}

pub(crate) fn keyword_highlight_config(
    settings: Option<&AppSettings>,
    host: Option<&Host>,
) -> (Vec<KeywordHighlightRule>, bool) {
    let global_enabled = settings.is_none_or(|s| s.terminal_settings.keyword_highlight_enabled);
    let global_rules = settings
        .map(|s| {
            netcatty_settings_core::normalize_keyword_highlight_rules(
                &s.terminal_settings.keyword_highlight_rules,
            )
        })
        .unwrap_or_else(netcatty_settings_core::official_default_keyword_highlight_rules);
    let host_enabled = host
        .and_then(|h| {
            h.extras
                .get("keywordHighlightEnabled")
                .and_then(|v| v.as_bool())
        })
        .unwrap_or(false);
    let host_rules: Vec<DomainHighlightRule> = host
        .and_then(|h| h.extras.get("keywordHighlightRules"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let mut merged = Vec::new();
    if global_enabled {
        merged.extend(global_rules.iter().map(to_terminal_highlight_rule));
    }
    if host_enabled {
        merged.extend(host_rules.iter().map(to_terminal_highlight_rule));
    }
    (merged, global_enabled || host_enabled)
}

pub(crate) fn build_terminal_config(
    settings: Option<&AppSettings>,
    appearance: Option<&GlobalTerminalAppearance>,
    host: Option<&Host>,
) -> TerminalConfig {
    let mut config = TerminalConfig::default();
    config.encoding_preference_key = host.and_then(|host| {
        let protocol = host.protocol.as_ref().map(|p| p.as_str());
        netcatty_domain::terminal_encoding::should_sync_terminal_encoding_on_attach(protocol)
            .then(|| netcatty_domain::terminal_encoding::create_terminal_encoding_storage_key(
                Some(&host.id), protocol, Some(&host.hostname), host.port, Some(&host.username),
            ))
    });
    if let Some(app_settings) = settings {
        let ts = &app_settings.terminal_settings;
        let kp = netcatty_terminal::input::KeyboardPreferences::from(ts);
        config.inline_images = netcatty_domain::terminal_images::ImageOptions::read(&ts.extras);
        config.scrollback = netcatty_terminal::input::resolved_scrollback(ts.scrollback);
        if !app_settings.terminal_font_family.is_empty() {
            config.font_family = terminal_font_family_name(&app_settings.terminal_font_family);
        }
        config.font_size = app_settings
            .terminal_font_size
            .clamp(appearance::MIN_FONT_SIZE, appearance::MAX_FONT_SIZE);
        config.font_weight = ts.font_weight.clamp(100, 900);
        config.font_weight_bold = ts.font_weight_bold;
        config.font_ligatures = ts.font_ligatures;
        config.font_smoothing = ts.font_smoothing;
        config.line_padding = ts.line_padding.clamp(0.0, 10.0);
        config.minimum_contrast = ts.minimum_contrast_ratio.round().clamp(1.0, 21.0) as u8;
        config.draw_bold_in_bright_colors = ts.draw_bold_in_bright_colors;
        config.cursor_shape = CursorShape::parse(&ts.cursor_shape);
        config.cursor_blink = ts.cursor_blink;
        config.cursor_bar_width = if ts.cursor_bar_width.is_finite() {
            ts.cursor_bar_width.round().clamp(1.0, 4.0)
        } else {
            2.0
        };
        config.highlight_cursor_line = ts.highlight_cursor_line;
        kp.apply(&mut config);
        config.kitty_keyboard_protocol = kp.kitty_protocol;
        config.copy_on_select = ts.copy_on_select;
        config.normalize_text_on_copy = ts.normalize_text_on_copy;
        config.disable_bracketed_paste = ts.disable_bracketed_paste;
        config.confirm_before_multiline_paste = ts.confirm_before_multiline_paste;
        config.multiline_paste_min_lines = ts.multiline_paste_confirm_min_lines.clamp(1, 1000) as usize;
        config.scroll_on_input = ts.scroll_on_input;
        config.scroll_on_output = ts.scroll_on_output;
        config.scroll_on_key_press = ts.scroll_on_key_press;
        config.smooth_scrolling = ts.smooth_scrolling;
        config.scroll_on_paste = ts.scroll_on_paste;
        config.auto_close_on_exit = ts.auto_close_on_exit;
        config.show_host_info_bar = ts.show_host_info_bar;
        config.host_info_bar_title_mode = HostInfoBarTitleMode::parse(&ts.host_info_bar_title_mode);
        config.show_server_stats = ts.show_server_stats;
        config.server_stats_refresh_interval = ts.server_stats_refresh_interval.clamp(5, 300);
        config.show_line_timestamps = ts.show_line_timestamps;
        config.show_context_menu_over_fullscreen_apps = ts.show_context_menu_over_fullscreen_apps;
        config.word_separators = ts.word_separators.clone();
        config.osc52_clipboard = Osc52Policy::parse(&ts.osc52_clipboard);
        config.osc_notifications = OscNotificationMode::parse(&ts.osc_notifications);
        config.link_modifier = LinkModifier::parse(&ts.link_modifier);
        config.context_chips_enabled =
            ts.extras.get("contextChipsEnabled").and_then(|v| v.as_bool()) != Some(false);
        config.link_browser_internal =
            ts.extras.get("linkBrowser").and_then(|v| v.as_str()) != Some("system");
    }
    if let Some(global) = appearance {
        config.font_family = global.terminal_font_family.clone();
        config.font_size = global.terminal_font_size;
        config.font_weight = global.terminal_font_weight;
        global.text_options.apply(&mut config);
    }
    let (_, kw_enabled) = keyword_highlight_config(settings, host);
    config.keyword_highlight_enabled = kw_enabled;
    if let Some(host) = host {
        if let Some(timestamps) = host.show_line_timestamps {
            config.show_line_timestamps = timestamps;
        }
    }
    config
}

impl NetcattyShell {
    pub(crate) fn terminal_config_for_host(&self, host: Option<&Host>, cx: &App) -> TerminalConfig {
        let settings = self.settings_runtime.as_ref().map(|r| r.settings());
        let appearance = cx.try_global::<GlobalTerminalAppearance>();
        build_terminal_config(settings, appearance, host)
    }

    pub(crate) fn publish_default_terminal_config(&self, cx: &mut App) {
        let config = self.terminal_config_for_host(None, cx);
        cx.set_global(DefaultHostTerminalConfig(config));
    }

    pub(super) fn terminal_interaction_host(
        &self,
        workspace: &str,
        host_id: &str,
        selection: Option<&SessionSshTransport>,
    ) -> Option<Host> {
        let saved = self.vault_runtime.as_ref().and_then(|vault| vault.find_domain_host(host_id));
        let source = if selection.is_some() && saved.is_some() {
            ""
        } else {
            workspace
        };
        let mut host = self.resolved_session_host(source, host_id)?;
        if let Some(selection) = selection {
            selection.apply_to_host(&mut host);
        }
        Some(netcatty_domain::protocol::suppress_device_type_for_shell_transport(host))
    }

    pub(super) fn initialize_terminal_host(
        &self,
        session: &Entity<TerminalSessionEntity>,
        host: Option<&Host>,
        declared_host: Option<&Host>,
        cx: &mut App,
    ) {
        if let Some(host) = declared_host.or(host) {
            if let Some(selection) = SessionSshTransport::from_host(host) {
                session.update(cx, |session, _| {
                    session.ssh_transport = Some(selection);
                    session.network_target = Some(Self::terminal_host_endpoint(host));
                });
            }
        }
        self.apply_host_appearance_inner(session, host, true, cx);
    }

    pub(super) fn apply_terminal_device_profile(session: &mut TerminalSessionEntity, host: Option<&Host>) {
        let network = host.is_some_and(netcatty_domain::protocol::is_terminal_network_device);
        session.is_network_device = network;
        session.network_tip_eligible = host.is_some_and(netcatty_domain::protocol::suggest_network_device_mode);
        if host.is_some_and(|h| h.device_type.as_deref()==Some("network")) {
            session.network_tip_visible=Some(false);
        }
        // Serial has independent device overrides and applies them after line editing.
        session.ctrl_h_backspace = session.protocol != "serial"
            && host.and_then(|h| h.backspace_behavior.as_deref()) == Some("ctrl-h");
        session.engine.set_allow_host_style_greater_than(network);
        session.compose.context_chips_enabled = session.config.context_chips_enabled
            && matches!(session.protocol.as_str(), "ssh" | "local") && !network;
        let declared_local = session.protocol == "local"
            && session.ssh_transport.is_none()
            && session.network_target.is_none();
        let declared_protocol = if declared_local {
            Some("local")
        } else if let Some(host) = host {
            host.protocol.as_ref().map(|protocol| protocol.as_str())
        } else if session.protocol == "local" {
            Some("ssh")
        } else {
            Some(session.protocol.as_str())
        };
        let roaming = host.is_some_and(|host| host.mosh_enabled == Some(true) || host.et_enabled == Some(true))
            || (host.is_none() && session.ssh_transport.as_ref().is_some_and(|choice| {
                choice.mosh_enabled == Some(true) || choice.et_enabled == Some(true)
            }));
        session.file_drop_policy = netcatty_domain::protocol::terminal_drop_policy(declared_protocol, roaming, network);
        let os = if declared_local {
            std::env::consts::OS
        } else {
            host.map_or("unknown", netcatty_domain::host_tree::resolve_host_os)
        };
        session.system_sidebar_eligible = !network && !declared_local
            && matches!(os,"linux" | "macos")
            && matches!(declared_protocol,None | Some("ssh" | "mosh" | "et"));
        // Unknown systems use Linux completions, but must never offer archive commands.
        session.archive_links_eligible = os == "linux"
            && (declared_local || (!network && matches!(declared_protocol, None | Some("ssh" | "mosh" | "et"))));
        session.completion_os = match os {
            "macos" => "macos",
            "windows" => "windows",
            _ => "linux",
        };
        session.completion_block_rewrites = session.protocol == "serial" || os == "unknown";
    }

    pub(super) fn apply_host_appearance(
        &self,
        session: &Entity<TerminalSessionEntity>,
        host: Option<&Host>,
        cx: &mut App,
    ) {
        self.apply_host_appearance_inner(session, host, true, cx);
    }

    // Vault labels are live metadata. Leave user-named panes and synthetic
    // sessions alone, and never replace the connection endpoint on rename.
    fn sync_terminal_host_label(&self, session: &mut TerminalSessionEntity) {
        let Some(id) = session.host_id.as_deref().filter(|id| !id.is_empty()) else { return };
        if session.custom_name.as_deref().is_some_and(|name| !name.trim().is_empty()) {
            return;
        }
        let Some(host) = self.vault_runtime.as_ref().and_then(|v| v.find_domain_host(id)) else {
            return;
        };
        if !host.label.is_empty() && host.label != session.label {
            session.label.clone_from(&host.label);
        }
    }

    pub(super) fn refresh_renamed_host_labels(&self, host_id: &str, cx: &mut App) {
        for tab in &self.tabs {
            let Some(ws) = self.workspace_controller.get_workspace(&tab.id) else { continue };
            for id in ws.read(cx).root.collect_session_ids() {
                let Some(session) = ws.read(cx).session(&id, cx) else { continue };
                if session.read(cx).host_id.as_deref() == Some(host_id) {
                    session.update(cx, |s, cx| {
                        self.sync_terminal_host_label(s);
                        cx.notify();
                    });
                }
            }
        }
    }

    fn apply_host_appearance_inner(
        &self,
        session: &Entity<TerminalSessionEntity>,
        host: Option<&Host>,
        sync_highlights: bool,
        cx: &mut App,
    ) {
        let saved = host.filter(|h| {
            appearance::is_saved_vault_host(
                self.vault_runtime
                    .as_ref()
                    .and_then(|vault| vault.find_domain_host(&h.id)),
            )
        });
        let interaction = host.map(|host| {
            let mut effective = host.clone();
            if let Some(selection) = session.read(cx).ssh_transport.as_ref() {
                if let Some(resolved) = saved.and_then(|_| {
                    self.terminal_interaction_host("", &host.id, Some(selection))
                }) {
                    return resolved;
                }
                selection.apply_to_host(&mut effective);
            }
            netcatty_domain::protocol::suppress_device_type_for_shell_transport(effective)
        });
        let config_host = saved.or(interaction.as_ref()).or(host);
        let mut config = self.terminal_config_for_host(config_host, cx);
        let settings = self.settings_runtime.as_ref().map(|r| r.settings());
        let highlight = sync_highlights.then(|| keyword_highlight_config(settings, config_host));
        session.update(cx, |s, cx| {
            self.sync_terminal_host_label(s);
            // Restored panes can be constructed before their vault host is resolved.
            // Only initialize on first binding, never reset a live session on theme changes.
            if host.is_none() {
                config.encoding_preference_key.clone_from(&s.config.encoding_preference_key);
            }
            if config.encoding_preference_key != s.config.encoding_preference_key
                && netcatty_domain::terminal_encoding::should_sync_terminal_encoding_on_attach(Some(&s.protocol))
            {
                if let Some(remembered) = config.encoding_preference_key.as_deref().and_then(|key|
                    cx.try_global::<netcatty_terminal::backend::HostEncodingPreference>()
                        .and_then(|prefs| (prefs.load)(key)))
                {
                    let charset = config_host.and_then(|h|h.charset.as_deref());
                    s.set_encoding(netcatty_domain::terminal_encoding::resolve_terminal_encoding_preference(
                        charset, Some(&remembered), None,
                    ), cx);
                }
            }
            s.config.context_chips_enabled = config.context_chips_enabled;
            Self::apply_terminal_device_profile(s, interaction.as_ref());
            if host.is_some_and(|host| !appearance::is_saved_vault_host(Some(host))) {
                s.ephemeral_host = true;
            }
            if s.network_target.is_none() && matches!(s.protocol.as_str(), "ssh" | "telnet") {
                s.network_target = host.map(Self::terminal_host_endpoint);
            }
            s.startup_line_delay = host.and_then(|h| h.startup_command_run_mode)
                == Some(netcatty_domain::models::MultiLineRunMode::LineDelay);

            if !sync_highlights {
                config.keyword_highlight_enabled = s.highlight_enabled;
            }
            s.apply_terminal_config(config, cx);
            if let Some((kw_rules, kw_enabled)) = highlight {
                s.set_highlight_config(kw_enabled, kw_rules, cx);
            }
            s.host_font_family = saved
                .filter(|h| appearance::has_host_font_family_override(Some(h)))
                .and_then(|h| h.font_family.as_deref())
                .map(terminal_font_family_name);
            s.host_font_size = saved
                .filter(|h| appearance::has_host_font_size_override(Some(h)))
                .and_then(|h| h.font_size);
            s.host_font_weight = saved
                .filter(|h| appearance::has_host_font_weight_override(Some(h)))
                .and_then(|h| h.font_weight);
            s.set_host_appearance_meta(
                host.map(|h| h.id.clone()),
                saved.and_then(|h| h.theme_override),
                saved.and_then(|h| h.theme.clone()),
                saved.is_none(),
                cx,
            );
        });
    }

    pub(super) fn refresh_all_terminal_configs(&self, cx: &mut App) {
        for tab in &self.tabs {
            let Some(ws) = self.workspace_controller.get_workspace(&tab.id) else {
                continue;
            };
            for id in ws.read(cx).root.collect_session_ids() {
                let Some(session) = ws.read(cx).session(&id, cx) else { continue };
                let host_id = session.read(cx).host_id.clone();
                let resolved = host_id
                    .as_deref()
                    .and_then(|id| self.resolved_session_host(&tab.id, id));
                self.apply_host_appearance_inner(&session, resolved.as_ref(), true, cx);
            }
        }
    }

    pub(super) fn zoom_terminal_font(
        &mut self,
        id: &str,
        action: netcatty_terminal::input::font_zoom::Zoom,
        cx: &mut Context<Self>,
    ) {
        use netcatty_domain::appearance::terminal_appearance::{font_zoom_target, FontZoomTarget};
        let Some(session) = self.workspace_controller.sessions.get_session(id) else {
            return;
        };
        let Some(tab) = self.tabs.iter().find_map(|tab| {
            let ws = self.workspace_controller.get_workspace(&tab.id)?.read(cx);
            ws.panes.contains_key(id).then(|| tab.id.clone())
        }) else {
            return;
        };
        let active = session.read(cx);
        let current = active.resolved_config(cx).font_size;
        let next = action.apply(current);
        if next == current {
            return;
        }
        let host_id = active.host_id.as_deref();
        let raw = host_id.and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id));
        let host = host_id.and_then(|id| self.resolved_session_host(&tab, id));
        let explicit_ephemeral = self.transient_hosts.get(&tab).is_some_and(|h| {
            host_id.is_none_or(|id| id == h.id) && !appearance::is_saved_vault_host(Some(h))
        });
        match font_zoom_target(
            // A workspace can retain a single member after close or detach.
            self.is_workspace_add_target(&tab, cx),
            explicit_ephemeral,
            active.protocol.eq_ignore_ascii_case("local"),
            host.as_ref(),
            raw,
        ) {
            Some(FontZoomTarget::Session) => {
                session.update(cx, |s, cx| {
                    s.session_font_size = Some(next);
                    cx.notify();
                });
                self.persist_session_tabs(cx);
            }
            Some(FontZoomTarget::Global) => {
                if let Some(settings) = self.settings_runtime.as_mut() {
                    if let Err(e) = settings.update_settings(|s| s.terminal_font_size = next) {
                        super::toast_error(e.to_string(), None);
                        return;
                    }
                }
                self.appearance
                    .update(cx, |s, cx| s.set_terminal_font_size(next, cx));
            }
            Some(FontZoomTarget::Host) => {
                let Some(mut updated) = raw.cloned() else {
                    return;
                };
                updated.font_size = Some(next);
                updated.font_size_override = Some(true);
                if let Some(vault) = self.vault_runtime.as_mut() {
                    if let Err(e) = vault.upsert_host(updated.clone()) {
                        super::toast_error(e.to_string(), None);
                        return;
                    }
                }
                self.refresh_host_terminal_appearance_inner(&updated, false, cx);
            }
            None => return,
        }
        self.sync_theme_panel(cx);
        cx.notify();
    }

    pub(super) fn set_host_line_timestamps(
        &mut self,
        id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        let Some(previous) = vault.find_domain_host(id).cloned() else {
            return;
        };
        let updated = appearance::merge_terminal_host_update(
            &previous,
            &appearance::TerminalHostUpdate {
                id: id.to_owned(),
                show_line_timestamps: Some(enabled),
                ..Default::default()
            },
        );
        match vault.upsert_host(updated.clone()) {
            Ok(()) => self.refresh_host_terminal_appearance_inner(&updated, false, cx),
            Err(error) => {
                super::toast_error(error.to_string(), None);
                self.refresh_host_terminal_appearance_inner(&previous, false, cx);
            }
        }
    }

    pub(super) fn refresh_host_terminal_appearance(&self, host: &Host, cx: &mut App) {
        self.refresh_host_terminal_appearance_inner(host, true, cx);
    }

    fn refresh_host_terminal_appearance_inner(
        &self,
        host: &Host,
        sync_highlights: bool,
        cx: &mut App,
    ) {
        for tab in &self.tabs {
            let Some(ws) = self.workspace_controller.get_workspace(&tab.id) else {
                continue;
            };
            for id in ws.read(cx).root.collect_session_ids() {
                let Some(session) = ws.read(cx).session(&id, cx) else { continue };
                if session.read(cx).host_id.as_deref() == Some(&host.id) {
                    let resolved = self.resolved_session_host(&tab.id, &host.id);
                    self.apply_host_appearance_inner(
                        &session,
                        resolved.as_ref().or(Some(host)),
                        sync_highlights,
                        cx,
                    );
                }
            }
        }
    }

    pub(super) fn focused_appearance_target(&self, cx: &App) -> Option<appearance::FocusedTargetSnapshot> {
        let ws = self
            .workspace_controller
            .get_workspace(&self.active_tab_id)?;
        let ws = ws.read(cx);
        let id = &ws.focused_session_id;
        let session = self.workspace_controller.sessions.get_session(id)?;
        let session = session.read(cx);
        let raw = session
            .host_id
            .as_deref()
            .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id))
            .filter(|h| appearance::is_saved_vault_host(Some(h)));
        let host = session
            .host_id
            .as_deref()
            .and_then(|id| self.resolved_session_host(&self.active_tab_id, id));
        let saved = raw.and(host.as_ref());
        let local = host.as_ref().is_some_and(|h| {
            h.id.starts_with("local-") || h.protocol.as_ref().is_some_and(|p| p.as_str() == "local")
        });
        let panel_host = saved.filter(|_| !local);
        let store = self.appearance.read(cx);
        let theme_id = store
            .resolved_terminal_appearance_for_host(panel_host)
            .theme_id;
        let scope_host = host.clone().unwrap_or_else(|| Host {
            id: id.clone(),
            ..Host::default()
        });
        Some(appearance::FocusedTargetSnapshot {
            active_session_id: Some(id.clone()),
            focused_session_id: Some(id.clone()),
            has_active_workspace: self.is_workspace_add_target(&self.active_tab_id, cx),
            focused_host: Some(scope_host),
            raw_focused_host: raw.cloned(),
            is_focused_host_ephemeral: panel_host.is_none(),
            follow_app_terminal_theme: store.follow_app_terminal_theme,
            list_selected_theme_id: theme_id,
            focused_font_family_id: appearance::resolve_host_terminal_font_family_id(
                saved,
                &store.terminal_font_family,
            ),
            focused_font_size: session.session_font_size.unwrap_or_else(|| {
                appearance::resolve_host_terminal_font_size(saved, store.terminal_font_size)
            }),
            focused_font_weight: appearance::resolve_host_terminal_font_weight(
                saved,
                store.terminal_font_weight,
            ),
            navigator_platform: std::env::consts::OS.to_owned(),
        })
    }

    pub(super) fn sync_theme_panel(&mut self, cx: &App) {
        let Some(target) = self.focused_appearance_target(cx) else {
            return;
        };
        let host = target.focused_host.as_ref();
        let session_size = target
            .focused_session_id
            .as_deref()
            .and_then(|id| self.workspace_controller.sessions.get_session(id))
            .and_then(|session| session.read(cx).session_font_size);
        let panel = &mut self.side_panel_state.theme_font;
        panel.selected_theme_id = target.list_selected_theme_id;
        panel.follow_app_theme = target.follow_app_terminal_theme;
        panel.font_family = target.focused_font_family_id;
        panel.font_size = target.focused_font_size;
        panel.font_weight = target.focused_font_weight;
        panel.theme_overridden = appearance::has_host_theme_override(host);
        panel.font_family_overridden = appearance::has_host_font_family_override(host);
        panel.font_size_overridden =
            if target.has_active_workspace || target.is_focused_host_ephemeral {
                session_size.is_some()
            } else {
                appearance::has_host_font_size_override(host)
            };
        panel.font_weight_overridden = appearance::has_host_font_weight_override(host);
    }

    pub(super) fn apply_terminal_appearance_action(
        &mut self,
        action: &SidePanelAction,
        cx: &mut Context<Self>,
    ) {
        use appearance::TerminalThemePanelCommand as Cmd;
        let mut persist = false;
        if matches!(action, SidePanelAction::ThemeToggleFollowApp) {
            self.appearance.update(cx, |store, cx| {
                store.set_follow_app_terminal_theme(!store.follow_app_terminal_theme, cx)
            });
            persist = true;
        } else if let Some(target) = self.focused_appearance_target(cx) {
            let commands = match action {
                SidePanelAction::ThemeSelect(id) => target.handle_theme_change(id),
                SidePanelAction::ThemeResetSelection => target.handle_theme_reset(),
                SidePanelAction::ThemeSelectFont(id) => target.handle_font_family_change(id),
                SidePanelAction::ThemeResetFontFamily => target.handle_font_family_reset(),
                SidePanelAction::ThemeFontSizeDelta(delta) => target.handle_font_size_change(
                    (target.focused_font_size + delta)
                        .clamp(appearance::MIN_FONT_SIZE, appearance::MAX_FONT_SIZE),
                ),
                SidePanelAction::ThemeResetFontSize => target.handle_font_size_reset(),
                SidePanelAction::ThemeSetFontWeight(weight) => {
                    target.handle_font_weight_change(*weight)
                }
                SidePanelAction::ThemeResetFontWeight => target.handle_font_weight_reset(),
                _ => return,
            };
            let mut picked_theme = None;
            for command in commands {
                match command {
                    Cmd::UpdateHost(host) => {
                        let result = self
                            .vault_runtime
                            .as_mut()
                            .map(|v| v.upsert_host(host.clone()));
                        if let Some(Err(err)) = result {
                            self.side_panel_state.theme_font.status_notice = Some(err.to_string());
                            continue;
                        }
                        self.refresh_host_terminal_appearance_inner(&host, false, cx);
                    }
                    Cmd::UpdateSessionFontSize {
                        session_id,
                        font_size,
                    } => {
                        if let Some(session) =
                            self.workspace_controller.sessions.get_session(&session_id)
                        {
                            session.update(cx, |s, cx| {
                                s.session_font_size = Some(font_size);
                                cx.notify();
                            });
                        }
                    }
                    Cmd::ClearSessionFontSizeOverride(session_id) => {
                        if let Some(session) =
                            self.workspace_controller.sessions.get_session(&session_id)
                        {
                            session.update(cx, |s, cx| {
                                s.session_font_size = None;
                                cx.notify();
                            });
                        }
                    }
                    Cmd::ClearIntent => self.appearance.update(cx, |s, cx| {
                        s.set_theme_user_intent(appearance::ThemeUserIntent::Idle, cx)
                    }),
                    Cmd::PickTheme {
                        theme_id,
                        follow_app,
                        scope_host_id,
                    } => {
                        if follow_app
                            && appearance::get_follow_app_terminal_theme_selection_update(&theme_id)
                                .is_some()
                        {
                            self.appearance
                                .update(cx, |s, cx| s.set_terminal_theme_id(theme_id.clone(), cx));
                            persist = true;
                        }
                        picked_theme = Some((theme_id, scope_host_id));
                    }
                    command => {
                        self.appearance.update(cx, |s, cx| match command {
                            Cmd::UpdateTerminalThemeId(theme_id) => {
                                s.set_terminal_theme_id(theme_id, cx)
                            }
                            Cmd::UpdateTerminalFontFamilyId(id) => {
                                s.set_terminal_font_family(id, cx)
                            }
                            Cmd::UpdateTerminalFontSize(size) => s.set_terminal_font_size(size, cx),
                            Cmd::UpdateTerminalFontWeight(weight) => {
                                s.set_terminal_font_weight(weight, cx)
                            }
                            _ => unreachable!(),
                        });
                        persist = true;
                    }
                }
            }
            if let Some((theme, scope)) = picked_theme {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                self.appearance.update(cx, |s, cx| {
                    s.set_theme_user_intent(
                        appearance::picking_theme_user_intent(theme, now, scope),
                        cx,
                    )
                });
            }
        }

        if persist {
            if let Some(runtime) = self.settings_runtime.as_mut() {
                let store = self.appearance.read(cx);
                if let Err(err) = runtime.update_settings(|settings| {
                    settings.theme = store.theme_mode.id().to_owned();
                    settings
                        .light_ui_theme_id
                        .clone_from(&store.light_ui_theme_id);
                    settings
                        .dark_ui_theme_id
                        .clone_from(&store.dark_ui_theme_id);
                    store.write_terminal_settings(settings);
                }) {
                    self.side_panel_state.theme_font.status_notice = Some(err.to_string());
                }
            }
        }
        if matches!(
            action,
            SidePanelAction::ThemeFontSizeDelta(_) | SidePanelAction::ThemeResetFontSize
        ) {
            self.persist_session_tabs(cx);
        }
        self.sync_theme_panel(cx);
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "terminal_appearance_tests.rs"]
mod tests;

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn build_terminal_config_and_keyword_highlight_config_merge_settings_and_host() {
        let mut settings = AppSettings::default();
        settings.terminal_settings.scrollback = 12_345;
        settings.terminal_settings.word_separators = " :".into();
        settings.terminal_settings.link_modifier = "alt".into();
        settings.terminal_settings.extras.insert("contextChipsEnabled".into(), serde_json::json!(false));
        settings
            .terminal_settings
            .extras
            .insert("linkBrowser".into(), serde_json::json!("system"));
        settings.terminal_settings.osc52_clipboard = "read-write".into();
        settings.terminal_settings.osc_notifications = "unfocused".into();
        settings.terminal_settings.show_host_info_bar = false;
        settings.terminal_settings.host_info_bar_title_mode = "label".into();
        settings.terminal_settings.show_server_stats = false;
        settings.terminal_settings.normalize_text_on_copy = false;
        settings.terminal_settings.keyword_highlight_enabled = true;

        let mut host = Host::default();
        host.show_line_timestamps = Some(true);
        host.extras
            .insert("keywordHighlightEnabled".into(), serde_json::json!(true));
        host.extras.insert(
            "keywordHighlightRules".into(),
            serde_json::json!([{
                "id": "host-rule",
                "label": "HostRule",
                "patterns": ["\\bfault\\b"],
                "color": "#F87171",
                "enabled": true
            }]),
        );

        let cfg = build_terminal_config(Some(&settings), None, Some(&host));
        assert_eq!(cfg.scrollback, 12_345);
        assert_eq!(cfg.word_separators, " :");
        assert_eq!(cfg.link_modifier, LinkModifier::Alt);
        assert!(!cfg.link_browser_internal);
        assert!(!cfg.context_chips_enabled);
        assert_eq!(cfg.osc52_clipboard, Osc52Policy::ReadWrite);
        assert_eq!(cfg.osc_notifications, OscNotificationMode::Unfocused);
        assert!(!cfg.show_host_info_bar);
        assert_eq!(cfg.host_info_bar_title_mode, HostInfoBarTitleMode::Label);
        assert!(!cfg.show_server_stats);
        assert!(cfg.show_line_timestamps);
        assert!(!cfg.normalize_text_on_copy);
        assert!(cfg.keyword_highlight_enabled);

        let (rules, enabled) = keyword_highlight_config(Some(&settings), Some(&host));
        assert!(enabled);
        assert!(rules.iter().any(|r| r.id == "error"));
        assert!(rules.iter().any(|r| r.id == "host-rule"));

        let compiled = netcatty_terminal::compile_highlight_rules(&rules);
        let row = "FAULT 1.1.1.1 /r/r/r/r https://www.example.com, aa:bb:cc:dd:ee:ff fe80::1 '/a b' version 1.2.3.4";
        let map: Vec<usize> = (0..=row.len()).collect();
        let ansi = vec![false; row.len()];
        let spans = netcatty_terminal::match_keyword_highlights_on_row(row, &map, &ansi, &compiled);
        assert_eq!(
            spans.iter().map(|s| &row[s.col_start..s.col_end]).collect::<Vec<_>>(),
            ["FAULT", "1.1.1.1", "/r/r/r/r", "https://www.example.com", "aa:bb:cc:dd:ee:ff", "fe80::1", "/a b"]
        );
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "terminal_panel_preferences_tests.rs"]
mod terminal_panel_preferences_tests;
