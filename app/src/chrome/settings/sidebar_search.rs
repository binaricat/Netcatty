//! Search state belongs to one settings window. Hold the most recent result
//! set so typing, the hover state and Enter operate on the same ordering.
use super::*;

const SEARCH: &str = "settings.sidebar.search";

#[derive(Default)]
pub(super) struct Results {
    query: String,
    locale: &'static str,
    pub hits: Vec<SettingsSearchHit>,
    pub scroll: ScrollHandle,
    // The close button precedes the result buttons in the reference tab order.
    pub buttons: Vec<FocusHandle>,
}

impl SettingsWindowView {
    pub(super) fn refresh_search(&mut self, cx: &App) {
        if !self.search_expanded {
            return;
        }
        let m = crate::chrome::i18n::Messages::current(cx);
        let query = UiInputRegistry::value(self.input_owner, SEARCH, cx);
        if self.search_results.query == query && self.search_results.locale == m.locale() {
            return;
        }
        let hits = search_catalog::localized_hits(&query, SettingsPlatform::current(), 12, m, self.sidepanel_controller.is_some());
        self.search_results = Results {
            query,
            locale: m.locale(),
            buttons: (0..=hits.len()).map(|_| cx.focus_handle().tab_stop(true)).collect(),
            hits,
            scroll: ScrollHandle::new(),
        };
        self.search_active_index = 0;
    }

    pub(crate) fn open_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_select_id = None;
        self.search_expanded = true;
        let placeholder =
            crate::chrome::i18n::Messages::current(cx).text("settings.search.placeholder");
        let input = UiInputRegistry::ensure(SEARCH, "", placeholder, window, cx);
        input.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell_ui.editor.is_some() { return; }
        if self.agent_dialog.is_some() {
            if event.keystroke.key == "escape" && self.open_select_id.is_none() {
                self.close_agent_dialog(window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if self.active_tab == SettingsTab::Ai && tab_ai::picker_search_key(self, event, window, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.search_form.as_ref().is_some_and(|form| form.editing) {
            if key == "escape" {
                self.finish_search_connection(false, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        let mods = event.keystroke.modifiers;
        if self.state.proxy_editor_open {
            if key == "escape" {
                self.finish_proxy(false, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if self.state.sftp_editor_open || self.state.sftp_assoc_adding {
            if key == "escape" {
                self.finish_sftp_dialog(false, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if self.pending_local_reset.is_some()
            || self.plugin_preferences.is_some()
            || self.state.app_lock_dialog_mode.is_some()
            || self.state.pending_restore.is_some()
            || self.state.sync_provider_dialog.is_some()
            || self.state.sync_backup_history_open
            || self.state.sync_unlock_dialog.is_some()
            || self.state.sync_backup_retention_open
            || self.state.ai_mcp_editor_open
            || self.quick_editor.is_some()
            || self.state.mcp_dialog.is_some()
        {
            return;
        }
        let field = UiInputRegistry::input(self.input_owner, SEARCH, cx);
        if self.search_expanded && field.as_ref().is_some_and(|f| f.read(cx).is_composing()) {
            return;
        }
        let focused_button = self.search_results.buttons.iter().position(|f| f.is_focused(window));
        if (mods.platform || mods.control) && key.eq_ignore_ascii_case("f") {
            self.open_sidebar_search(window, cx);
        } else if !self.search_expanded {
            if mods.control || mods.platform || mods.alt {
                return;
            }
            let opener = self.search_opener.is_focused(window);
            match (key, mods.shift) {
                ("tab", true) if opener || self.focus_handle.is_focused(window) => window.focus_prev(cx),
                ("tab", false) if self.focus_handle.is_focused(window) => window.focus(&self.search_opener, cx),
                ("tab", false) if opener => self.focus_navigation(window, cx),
                ("enter" | "space", false) if opener => self.open_sidebar_search(window, cx),
                _ => return,
            }
        } else if key == "escape" {
            self.collapse_search(window, cx);
            window.focus(&self.search_opener, cx);
        } else if key == "tab" && !mods.control && !mods.platform && !mods.alt {
            // Results render in a deferred popover. Their default GPUI tab
            // position would put them after the settings content.
            self.refresh_search(cx);
            let Some(input) = field.map(|f| f.focus_handle(cx)) else { return };
            let buttons = &self.search_results.buttons;
            let next = if input.is_focused(window) && !mods.shift {
                Some(0)
            } else if self.nav_focus.is_focused(window) && mods.shift {
                buttons.len().checked_sub(1)
            } else if let Some(index) = focused_button {
                if mods.shift { index.checked_sub(1) } else { Some(index + 1) }
            } else {
                return;
            };
            match next {
                None => window.focus(&input, cx),
                Some(index) if index < buttons.len() => {
                    window.focus(&buttons[index], cx);
                    if index > 0 {
                        self.search_results.scroll.scroll_to_item(index - 1);
                    }
                }
                Some(_) => self.focus_navigation(window, cx),
            }
            cx.notify();
        } else if let Some(index) = focused_button.filter(|_| {
            matches!(key, "enter" | "space") && mods == Default::default()
        }) {
            if index == 0 {
                self.collapse_search(window, cx);
                window.focus(&self.search_opener, cx);
            } else if let Some(hit) = self.search_results.hits.get(index - 1) {
                self.select_search_hit(hit.entry, window, cx);
            }
        } else if field.is_some_and(|f| f.focus_handle(cx).is_focused(window)) {
            self.refresh_search(cx);
            let len = self.search_results.hits.len();
            match key {
                "up" | "down" | "arrowup" | "arrowdown" => {
                    if len > 0 {
                        let step = if matches!(key, "up" | "arrowup") {
                            len - 1
                        } else {
                            1
                        };
                        self.search_active_index = (self.search_active_index + step) % len;
                        self.search_results
                            .scroll
                            .scroll_to_item(self.search_active_index);
                        cx.notify();
                    }
                }
                "enter" => {
                    if let Some(hit) = self.search_results.hits.get(self.search_active_index) {
                        self.select_search_hit(hit.entry, window, cx);
                    }
                }
                _ => return,
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

/// Reuse the keyboard pane's scroll, generation check and reduced-motion
/// highlight. Leave unrelated rows untouched, including their element IDs.
pub(super) trait SearchTarget: IntoElement + Sized {
    fn at_setting(self, id: &'static str, view: &SettingsWindowView, cx: &App) -> AnyElement {
        // Keep the wrapper and its keyed child focus handles mounted when
        // the transient highlight expires.
        if view.settings_focus.active != Some(id) {
            return self.into_any_element();
        }
        keyboard::settings_anchor(
            div().id(id).child(self),
            id,
            view.search_focus(id, cx),
            view,
            &view.tokens(cx),
            cx,
        )
    }
}
impl<T: IntoElement> SearchTarget for T {}

impl SettingsWindowView {
    pub(super) fn visible_search_target(&self, entry: &SettingsSearchEntry) -> &'static str {
        if entry.id == "shortcuts-section-custom"
            && self.state.hotkey_scheme == HotkeyScheme::Disabled
        {
            return "shortcuts-scheme";
        }
        if entry.id == "external-editor-ssh-bridge"
            && self.state.sftp_external_editor.connection_mode != "bridge"
        {
            return "external-editor-mode";
        }
        let hidden = match entry.id {
            "system-network-proxy-url" | "system-network-proxy-bypass" => {
                self.state.network_proxy_mode != "Custom proxy"
            }
            "system-app-lock-timeout" => !self.state.app_lock_enabled,
            "ai-web-search-api-key" => self
                .search_form
                .as_ref()
                .is_some_and(|form| !form.config.provider_id.requires_key()),
            "terminal-server-stats-refresh-interval" => !self.state.terminal_server_stats,
            "terminal-host-info-bar-title-mode" => !self.state.terminal_show_host_info_bar,
            id if id.starts_with("terminal-inline-images-") => !self.state.terminal_inline_images.enabled,
            id if id.starts_with("terminal-hibernate-") => !self.state.hibernate_hidden_tabs,
            _ => false,
        };
        if hidden {
            entry.fallback.unwrap_or(entry.id)
        } else {
            entry.id
        }
    }
}

impl SettingsWindowView {
    // Select triggers register their focus handles while constructing the row.
    fn search_focus(&self, id: &str, cx: &App) -> FocusHandle {
        if self.agent_dialog.is_some() {
            return self.agent_close.clone();
        }
        let trigger = match id {
            "terminal-link-browser" => "term-link-browser",
            "terminal-autocomplete-history-scope" => "term-autocomplete-scope",
            "external-editor-mode" | "external-editor-connection-mode" => "sftp-ext-editor-conn-mode",
            "external-editor-default-trust" => "sftp-ext-editor-trust-policy",
            "system-remote-desktop-recordings-fps" => "rd-record-fps",
            "system-remote-desktop-recordings-max-mb" => "rd-record-space",
            "system-remote-desktop-recordings-retention" => "rd-record-days",
            "ai-default-agent" => "ai-default-agent",
            "ai-safety-permission-mode" => "ai-permission-mode",
            "ai-web-search-provider" => "ai-web-search-provider",
            "ai-chat-history-title-model" => "ai-title-provider",
            "appearance-language" => "appearance-language",
            "appearance-vault-notes-font" => "appearance-notes-font",
            "external-editor-default" => "sftp-external-editor-preset",
            "sftp-default-opener" => "sftp-default-opener",
            "shortcuts-scheme" => "shortcuts-scheme",
            "sync-strategy" => "sync-strategy-select",
            "system-app-lock-timeout" => "sys-app-lock-timeout",
            "system-network-proxy-mode" => "sys-network-proxy",
            "system-startup-landing" => "sys-startup-landing",
            "terminal-cursor-style" => "term-cursor-style",
            "terminal-default-proxy" => "term-default-proxy-profile",
            "terminal-emulation-type" => "term-emulation",
            "terminal-host-info-bar-title-mode" => "term-host-info-bar-title-mode",
            "terminal-link-modifier" => "term-link-modifier",
            "terminal-local-shell" => "term-local-shell",
            "terminal-local-shell-side-panel-auto-open-pane" => "term-local-side-panel-tab",
            "terminal-osc52-clipboard" => "term-osc52-clipboard",
            "terminal-side-panel-auto-open-pane" => "term-side-panel-tab",
            "terminal-workspace-focus-style" => "term-workspace-focus",
            _ => id,
        };
        if let Some(focus) = self.select_triggers.borrow().get(trigger) {
            return focus.clone();
        }
        let input = match id {
            "terminal-local-shell-start-dir" => UiInputRegistry::input(self.input_owner, "settings.terminal.local_start_dir", cx),
            "terminal-x11-display" => UiInputRegistry::input(self.input_owner, "settings.terminal.x11_display", cx),
            "system-network-proxy-url" => {
                UiInputRegistry::input(self.input_owner, "settings.system.proxy.url", cx)
            }
            "system-network-proxy-bypass" => {
                UiInputRegistry::input(self.input_owner, "settings.system.proxy.bypass", cx)
            }
            "ai-web-search-api-key" => self.search_form.as_ref().map(|form| form.key.clone()),
            "ai-web-search-api-host" => self.search_form.as_ref().map(|form| form.host.clone()),
            "ai-web-search-max-results" => self.search_form.as_ref().map(|form| form.limit.clone()),
            _ => None,
        };
        input
            .map(|field| field.focus_handle(cx))
            .unwrap_or_else(|| self.settings_focus.row.clone())
    }
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn capture_tab_top(&mut self, tab: super::SettingsTab, cx: &mut Context<Self>) {
        self.select_tab(tab, cx);
        self.settings_focus.scroll.set_offset(point(px(0.), px(0.)));
    }

    // Metal capture emulates the reference fixture's unavailable key store.
    pub(crate) fn capture_unavailable_backup_store(&mut self) {
        self.local_backups_loaded = true;
        self.state.backup_encryption_available = false;
    }

    pub(crate) fn capture_search_target(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = search_catalog::SETTINGS_SEARCH_CATALOG
            .iter()
            .find(|e| e.id == id)
            .unwrap();
        self.select_search_hit(entry, window, cx);
    }
}
