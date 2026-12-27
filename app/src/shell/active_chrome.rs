use super::*;
use crate::theme::NetcattyTokens;
use netcatty_terminal::themes::{GlobalTerminalAppearance, TerminalTheme};

/// AccessKit snapshots the window label before rendering the view. A title
/// changed during render therefore needs a subsequent frame even on an idle tab.
pub(crate) fn sync_window_title(title: &str, window: &mut Window, cx: &mut App) {
    let previous = window.use_keyed_state("netcatty-window-title", cx, |_, _| None::<String>);
    if previous.read(cx).as_deref() != Some(title) {
        window.set_window_title(title);
        previous.update(cx, |value, _| *value = Some(title.to_owned()));
        window.request_animation_frame();
    }
}

struct ChromePaletteCache(netcatty_domain::appearance::ChromeThemeCache<NetcattyTokens>);
impl Global for ChromePaletteCache {}
impl ChromePaletteCache {
    fn resolve(theme: &TerminalTheme, cx: &mut App) -> NetcattyTokens {
        let project = crate::theme::netcatty_tokens_from_terminal_theme;
        if !cx.has_global::<Self>() {
            cx.set_global(Self(netcatty_domain::appearance::ChromeThemeCache::new()));
        }
        cx.global_mut::<Self>()
            .0
            .get_or_insert(&crate::theme::renderer_to_domain_theme(theme), project)
    }
}
impl NetcattyShell {
    pub(super) fn is_work_surface(&self, tab_id: &str) -> bool {
        !matches!(tab_id, VAULT_TAB_ID | SFTP_TAB_ID)
            && !tab_id.starts_with("plugin-view:")
            && (tab_id.starts_with(EDITOR_TAB_ID_PREFIX)
                || self.tabs.iter().any(|t| t.id == tab_id)
                || self.log_replays.get(tab_id).is_some()
                || self.workspace_controller.get_workspace(tab_id).is_some()
                || self.workspace_controller.sessions.get_session(tab_id).is_some())
    }

    pub(super) fn host_tree_active_host(&self, cx: &App) -> Option<String> {
        let id = self.active_tab_id.as_str();
        if let Some(editor) = id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            return self.editor_state.tabs.iter().find(|t| t.id == editor).map(|t| t.host_id.clone());
        }
        if let Some(ws) = self.workspace_controller.get_workspace(id) {
            return ws.read(cx).target_pane()?.read(cx).session.read(cx).host_id.clone();
        }
        if let Some(session) = self.workspace_controller.sessions.get_session(id) {
            return session.read(cx).host_id.clone();
        }
        // Desktop sessions are work tabs too, but have no terminal pane.
        self.tabs.iter().find(|t| t.id == id && t.kind != WorkTabKind::Log)?.host_id.clone()
    }

    fn theme_for_chrome(&self, cx: &App) -> Option<TerminalTheme> {
        if !self.is_work_surface(&self.active_tab_id) {
            return None;
        }
        if let Some(ws) = self.workspace_controller.get_workspace(&self.active_tab_id) {
            return Some(ws.read(cx).resolve_focused_visual(cx).theme);
        }
        let global = GlobalTerminalAppearance::current(cx);
        if let Some(log) = self
            .log_replays
            .get(&self.active_tab_id)
            .and_then(|replay| replay.logs.first())
        {
            return Some(global.visual_for_log(log.theme_id.as_deref()).theme);
        }
        let host_id = if let Some(id) = self.active_tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            &self.editor_state.tabs.iter().find(|t| t.id == id)?.host_id
        } else {
            self.tabs
                .iter()
                .find(|tab| tab.id == self.active_tab_id)?
                .host_id
                .as_ref()?
        };
        let host = self
            .vault_runtime
            .as_ref()
            .and_then(|v| v.find_domain_host(host_id));
        let effective = host.and_then(|h| {
            if h.group.as_deref().is_some_and(|g| !g.is_empty()) {
                Some(
                    netcatty_domain::host_tree::resolve_effective_host(
                        h,
                        &self.vault_runtime.as_ref()?.payload().group_configs,
                        None,
                    )
                    .host,
                )
            } else {
                None
            }
        });
        let host = effective.as_ref().or(host);
        Some(
            global
                .resolve_for_host(
                    Some(host_id),
                    host.and_then(|h| h.theme_override),
                    host.and_then(|h| h.theme.as_deref()),
                    host.is_none(),
                )
                .theme,
        )
    }

    pub(super) fn active_chrome_tokens(&mut self, cx: &mut App) -> Option<NetcattyTokens> {
        let theme = self.theme_for_chrome(cx)?;
        if let Some((_, tokens)) = self
            .chrome_palette_cache
            .as_ref()
            .filter(|(t, _)| t == &theme)
        {
            return Some(*tokens);
        }
        let tokens = ChromePaletteCache::resolve(&theme, cx);
        self.chrome_palette_cache = Some((theme, tokens));
        Some(tokens)
    }

    pub(super) fn update_active_window_title(&self, window: &mut Window, cx: &mut App) {
        if self.app_locked {
            sync_window_title("Netcatty", window, cx);
            return;
        }
        let title = if self.active_tab_id == VAULT_TAB_ID {
            "Vaults".to_owned()
        } else if self.active_tab_id == SFTP_TAB_ID {
            "SFTP".to_owned()
        } else if let Some(id) = self.active_tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            self.editor_state
                .tabs
                .iter()
                .find(|t| t.id == id)
                .map(|t| {
                    if self
                        .editor_state
                        .tabs
                        .iter()
                        .filter(|ed| ed.title == t.title)
                        .count()
                        > 1
                    {
                        let parent = t
                            .path
                            .rsplit('/')
                            .nth(1)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("/");
                        format!("{} · {parent}", t.title)
                    } else {
                        t.title.clone()
                    }
                })
                .unwrap_or_else(|| "Editor".into())
        } else {
            self.tabs
                .iter()
                .find(|t| t.id == self.active_tab_id)
                .map(|t| t.title.clone())
                .unwrap_or_else(|| "Netcatty".into())
        };
        sync_window_title(&title, window, cx);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "active_chrome_tests.rs"]
pub(super) mod tests;
