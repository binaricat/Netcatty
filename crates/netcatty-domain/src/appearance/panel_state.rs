//! Verbatim port of official `components/terminalLayer/useTerminalThemePanelState.ts`
//! and `components/terminalLayer/useTerminalThemePanelState.test.ts`.
//!
//! Pure focused-session theme/font panel state machine & command dispatcher covering:
//! - Focused host resolution (workspace `focusedSessionId` vs standalone `activeSession`)
//! - Local / ephemeral vs saved vault host detection (`is_saved_vault_host`)
//! - Intent clearing on side-panel close or leaving the Theme tab in manual mode
//! - All 8 mutation & reset handlers (`theme`, `font_family`, `font_size`, `font_weight`)
//!   with synchronous target snapshotting so deferred commits never mutate a newly focused host
//! - Scoped top-tabs theme ID (`get_scoped_top_tabs_theme_id`)
//! - Split-workspace `compose_bar_theme_colors` resolution

use std::collections::HashMap;

use super::runtime::{ResolvedAppearance, TerminalAppearanceHostScope};
use super::sync::{get_scoped_top_tabs_theme_id, TopTabsSidePanelTab};
use super::terminal_appearance::{
    clear_host_font_family_override, clear_host_font_size_override,
    clear_host_font_weight_override, clear_host_theme_override, has_host_font_family_override,
    has_host_font_size_override, has_host_font_weight_override, has_host_theme_override,
    is_same_resolved_terminal_font, is_saved_vault_host, resolve_host_terminal_font_family_id,
    resolve_host_terminal_font_size, resolve_host_terminal_font_weight,
    resolve_host_terminal_theme_id, TerminalTheme, TerminalThemeColors,
};
use crate::models::Host;
use crate::workspace::Workspace;

/// Input snapshot for `TerminalThemePanelState` (`UseTerminalThemePanelStateOptions`).
pub struct TerminalThemePanelInputs<'a> {
    pub active_session_id: Option<&'a str>,
    pub active_side_panel_tab: Option<TopTabsSidePanelTab>,
    pub active_workspace: Option<&'a Workspace>,
    pub follow_app_terminal_theme: bool,
    pub focused_session_id: Option<&'a str>,
    pub global_font_size: f32,
    pub host_map: &'a HashMap<String, Host>,
    pub is_side_panel_open_for_current_tab: bool,
    pub is_visible: bool,
    pub session_hosts_map: &'a HashMap<String, Host>,
    pub global_font_family_id: &'a str,
    pub global_font_weight: u16,
    pub global_terminal_theme: &'a TerminalTheme,
    pub navigator_platform: &'a str,
}

/// Side-effect commands emitted by the 8 focused-session handlers.
#[derive(Debug, Clone, PartialEq)]
pub enum TerminalThemePanelCommand {
    ClearIntent,
    PickTheme {
        theme_id: String,
        follow_app: bool,
        scope_host_id: Option<String>,
    },
    UpdateHost(Host),
    UpdateTerminalThemeId(String),
    UpdateTerminalFontFamilyId(String),
    UpdateTerminalFontSize(f32),
    UpdateTerminalFontWeight(u16),
    UpdateSessionFontSize {
        session_id: String,
        font_size: f32,
    },
    ClearSessionFontSizeOverride(String),
}

/// Snapshot of focused target captured synchronously at callback invocation time
/// (prevents deferred commits from mutating a different host after a focus change).
#[derive(Debug, Clone)]
pub struct FocusedTargetSnapshot {
    pub active_session_id: Option<String>,
    pub has_active_workspace: bool,
    pub focused_session_id: Option<String>,
    pub focused_host: Option<Host>,
    pub raw_focused_host: Option<Host>,
    pub is_focused_host_ephemeral: bool,
    pub follow_app_terminal_theme: bool,
    pub list_selected_theme_id: String,
    pub focused_font_family_id: String,
    pub focused_font_size: f32,
    pub focused_font_weight: u16,
    pub navigator_platform: String,
}

/// Computed state mirroring the return value of `useTerminalThemePanelState`.
#[derive(Debug, Clone)]
pub struct TerminalThemePanelSnapshot {
    pub should_clear_intent: bool,
    pub focused_host: Option<Host>,
    pub is_focused_host_local: bool,
    pub is_focused_host_ephemeral: bool,
    pub raw_focused_host: Option<Host>,
    pub preview_target_session_id: Option<String>,
    pub focused_theme_id: String,
    pub focused_font_family_id: String,
    pub focused_font_size: f32,
    pub focused_font_weight: u16,
    pub focused_theme_overridden: bool,
    pub focused_font_family_overridden: bool,
    pub focused_font_size_overridden: bool,
    pub focused_font_weight_overridden: bool,
    pub visible_focused_theme_id: String,
    pub list_selected_theme_id: String,
    pub previewed_or_visible_theme_id: String,
    pub resolved_preview_theme: TerminalTheme,
    pub active_top_tabs_theme_id: Option<String>,
    pub compose_bar_theme_colors: TerminalThemeColors,
    pub target_snapshot: FocusedTargetSnapshot,
}

/// Compute whether intent should be cleared (`useTerminalThemePanelState.ts:78-86`).
pub fn should_clear_theme_panel_intent(
    is_side_panel_open_for_current_tab: bool,
    follow_app_terminal_theme: bool,
    active_side_panel_tab: Option<TopTabsSidePanelTab>,
) -> bool {
    if is_side_panel_open_for_current_tab {
        !follow_app_terminal_theme && active_side_panel_tab != Some(TopTabsSidePanelTab::Theme)
    } else {
        true
    }
}

/// Compute full `TerminalThemePanelSnapshot` matching `useTerminalThemePanelState`.
pub fn compute_terminal_theme_panel_snapshot<F>(
    inputs: &TerminalThemePanelInputs<'_>,
    resolve_focused_appearance: F,
) -> TerminalThemePanelSnapshot
where
    F: Fn(TerminalAppearanceHostScope<'_>) -> ResolvedAppearance,
{
    let should_clear_intent = should_clear_theme_panel_intent(
        inputs.is_side_panel_open_for_current_tab,
        inputs.follow_app_terminal_theme,
        inputs.active_side_panel_tab,
    );

    let focused_host: Option<Host> = if inputs.active_workspace.is_some() {
        inputs
            .focused_session_id
            .and_then(|sid| inputs.session_hosts_map.get(sid))
            .cloned()
    } else {
        inputs
            .active_session_id
            .and_then(|sid| inputs.session_hosts_map.get(sid))
            .cloned()
    };

    let is_focused_host_local = focused_host.as_ref().is_some_and(|h| {
        h.protocol.as_ref().is_some_and(|p| p.as_str() == "local") || h.id.starts_with("local-")
    });

    let raw_focused_host = focused_host
        .as_ref()
        .and_then(|h| inputs.host_map.get(&h.id))
        .cloned();

    let is_focused_host_ephemeral = if is_focused_host_local {
        true
    } else if let Some(ref h) = focused_host {
        !is_saved_vault_host(inputs.host_map.get(&h.id))
    } else {
        true
    };

    let focused_scope = TerminalAppearanceHostScope {
        host: focused_host.as_ref(),
        is_ephemeral: is_focused_host_ephemeral,
    };
    let focused_appearance = resolve_focused_appearance(focused_scope);

    let preview_target_session_id = inputs
        .active_workspace
        .and_then(|ws| ws.focused_session_id.clone())
        .or_else(|| inputs.active_session_id.map(str::to_string));

    let focused_theme_id =
        resolve_host_terminal_theme_id(focused_host.as_ref(), &inputs.global_terminal_theme.id);
    let focused_font_family_id = resolve_host_terminal_font_family_id(
        focused_host.as_ref(),
        inputs.global_font_family_id,
    );
    let focused_font_size =
        resolve_host_terminal_font_size(focused_host.as_ref(), inputs.global_font_size);
    let focused_font_weight =
        resolve_host_terminal_font_weight(focused_host.as_ref(), inputs.global_font_weight);

    let focused_theme_overridden = has_host_theme_override(focused_host.as_ref());
    let focused_font_family_overridden = has_host_font_family_override(focused_host.as_ref());
    let focused_font_size_overridden = has_host_font_size_override(focused_host.as_ref());
    let focused_font_weight_overridden = has_host_font_weight_override(focused_host.as_ref());

    let visible_focused_theme_id = if inputs.follow_app_terminal_theme {
        inputs.global_terminal_theme.id.clone()
    } else {
        focused_theme_id.clone()
    };
    let list_selected_theme_id = if inputs.follow_app_terminal_theme {
        inputs.global_terminal_theme.id.clone()
    } else {
        focused_appearance.theme_id.clone()
    };
    let previewed_or_visible_theme_id = list_selected_theme_id.clone();
    let resolved_preview_theme = focused_appearance.theme;

    let active_top_tabs_theme_id = get_scoped_top_tabs_theme_id(
        inputs.active_side_panel_tab,
        None,
        inputs.active_workspace,
        inputs.follow_app_terminal_theme,
        inputs.is_visible,
        preview_target_session_id.as_deref(),
        &previewed_or_visible_theme_id,
        |session_id| {
            let host = inputs.session_hosts_map.get(session_id);
            let is_ephemeral = match host {
                None => true,
                Some(h) => !is_saved_vault_host(inputs.host_map.get(&h.id)),
            };
            Some(
                resolve_focused_appearance(TerminalAppearanceHostScope { host, is_ephemeral })
                    .theme_id,
            )
        },
    );

    let compose_bar_theme_colors =
        if inputs.active_workspace.is_some() && inputs.focused_session_id.is_some() {
            resolved_preview_theme.colors.clone()
        } else {
            inputs.global_terminal_theme.colors.clone()
        };

    let target_snapshot = FocusedTargetSnapshot {
        active_session_id: inputs.active_session_id.map(str::to_string),
        has_active_workspace: inputs.active_workspace.is_some(),
        focused_session_id: inputs.focused_session_id.map(str::to_string),
        focused_host: focused_host.clone(),
        raw_focused_host: raw_focused_host.clone(),
        is_focused_host_ephemeral,
        follow_app_terminal_theme: inputs.follow_app_terminal_theme,
        list_selected_theme_id: list_selected_theme_id.clone(),
        focused_font_family_id: focused_font_family_id.clone(),
        focused_font_size,
        focused_font_weight,
        navigator_platform: inputs.navigator_platform.to_string(),
    };

    TerminalThemePanelSnapshot {
        should_clear_intent,
        focused_host,
        is_focused_host_local,
        is_focused_host_ephemeral,
        raw_focused_host,
        preview_target_session_id,
        focused_theme_id,
        focused_font_family_id,
        focused_font_size,
        focused_font_weight,
        focused_theme_overridden,
        focused_font_family_overridden,
        focused_font_size_overridden,
        focused_font_weight_overridden,
        visible_focused_theme_id,
        list_selected_theme_id,
        previewed_or_visible_theme_id,
        resolved_preview_theme,
        active_top_tabs_theme_id,
        compose_bar_theme_colors,
        target_snapshot,
    }
}

impl FocusedTargetSnapshot {
    /// `handleThemeChangeForFocusedSession` (`useTerminalThemePanelState.ts:232-260`).
    pub fn handle_theme_change(&self, theme_id: &str) -> Vec<TerminalThemePanelCommand> {
        if theme_id == self.list_selected_theme_id {
            return Vec::new();
        }
        if self.focused_host.is_none() && !self.follow_app_terminal_theme {
            return Vec::new();
        }
        if self.follow_app_terminal_theme {
            return vec![TerminalThemePanelCommand::PickTheme {
                theme_id: theme_id.to_string(),
                follow_app: true,
                scope_host_id: None,
            }];
        }

        let scope_host_id = self
            .raw_focused_host
            .as_ref()
            .or(self.focused_host.as_ref())
            .map(|h| h.id.clone());

        let mut cmds = vec![TerminalThemePanelCommand::PickTheme {
            theme_id: theme_id.to_string(),
            follow_app: false,
            scope_host_id,
        }];
        if self.is_focused_host_ephemeral {
            cmds.push(TerminalThemePanelCommand::UpdateTerminalThemeId(
                theme_id.to_string(),
            ));
        } else if let Some(ref raw) = self.raw_focused_host {
            let mut updated = raw.clone();
            updated.theme = Some(theme_id.to_string());
            updated.theme_override = Some(true);
            cmds.push(TerminalThemePanelCommand::UpdateHost(updated));
        }
        cmds
    }

    /// `handleThemeResetForFocusedSession` (`useTerminalThemePanelState.ts:262-273`).
    pub fn handle_theme_reset(&self) -> Vec<TerminalThemePanelCommand> {
        let mut cmds = vec![TerminalThemePanelCommand::ClearIntent];
        if self.focused_host.is_none() || self.is_focused_host_ephemeral {
            return cmds;
        }
        if let Some(ref raw) = self.raw_focused_host {
            cmds.push(TerminalThemePanelCommand::UpdateHost(
                clear_host_theme_override(raw),
            ));
        }
        cmds
    }

    /// `handleFontFamilyChangeForFocusedSession` (`useTerminalThemePanelState.ts:275-296`).
    pub fn handle_font_family_change(&self, font_family_id: &str) -> Vec<TerminalThemePanelCommand> {
        if self.focused_host.is_none()
            || is_same_resolved_terminal_font(
                Some(font_family_id),
                Some(&self.focused_font_family_id),
                &self.navigator_platform,
            )
        {
            return Vec::new();
        }
        if self.is_focused_host_ephemeral {
            return vec![TerminalThemePanelCommand::UpdateTerminalFontFamilyId(
                font_family_id.to_string(),
            )];
        }
        if let Some(ref raw) = self.raw_focused_host {
            let mut updated = raw.clone();
            updated.font_family = Some(font_family_id.to_string());
            updated.font_family_override = Some(true);
            return vec![TerminalThemePanelCommand::UpdateHost(updated)];
        }
        Vec::new()
    }

    /// `handleFontFamilyResetForFocusedSession` (`useTerminalThemePanelState.ts:298-307`).
    pub fn handle_font_family_reset(&self) -> Vec<TerminalThemePanelCommand> {
        if self.focused_host.is_none() || self.is_focused_host_ephemeral {
            return Vec::new();
        }
        if let Some(ref raw) = self.raw_focused_host {
            return vec![TerminalThemePanelCommand::UpdateHost(
                clear_host_font_family_override(raw),
            )];
        }
        Vec::new()
    }

    /// `handleFontSizeChangeForFocusedSession` (`useTerminalThemePanelState.ts:309-345`).
    pub fn handle_font_size_change(&self, new_font_size: f32) -> Vec<TerminalThemePanelCommand> {
        if self.focused_host.is_none() || (new_font_size - self.focused_font_size).abs() < f32::EPSILON {
            return Vec::new();
        }
        if self.has_active_workspace {
            if let Some(ref sid) = self.focused_session_id {
                return vec![TerminalThemePanelCommand::UpdateSessionFontSize {
                    session_id: sid.clone(),
                    font_size: new_font_size,
                }];
            }
        }
        if self.is_focused_host_ephemeral {
            if let Some(target_sid) = self
                .focused_session_id
                .as_ref()
                .or(self.active_session_id.as_ref())
            {
                return vec![TerminalThemePanelCommand::UpdateSessionFontSize {
                    session_id: target_sid.clone(),
                    font_size: new_font_size,
                }];
            }
            return vec![TerminalThemePanelCommand::UpdateTerminalFontSize(
                new_font_size,
            )];
        }
        if let Some(ref raw) = self.raw_focused_host {
            let mut updated = raw.clone();
            updated.font_size = Some(new_font_size);
            updated.font_size_override = Some(true);
            return vec![TerminalThemePanelCommand::UpdateHost(updated)];
        }
        Vec::new()
    }

    /// `handleFontSizeResetForFocusedSession` (`useTerminalThemePanelState.ts:347-370`).
    pub fn handle_font_size_reset(&self) -> Vec<TerminalThemePanelCommand> {
        if self.focused_host.is_none() {
            return Vec::new();
        }
        if self.has_active_workspace {
            if let Some(ref sid) = self.focused_session_id {
                return vec![TerminalThemePanelCommand::ClearSessionFontSizeOverride(
                    sid.clone(),
                )];
            }
        }
        if self.is_focused_host_ephemeral {
            if let Some(target_sid) = self
                .focused_session_id
                .as_ref()
                .or(self.active_session_id.as_ref())
            {
                return vec![TerminalThemePanelCommand::ClearSessionFontSizeOverride(
                    target_sid.clone(),
                )];
            }
            return Vec::new();
        }
        if let Some(ref raw) = self.raw_focused_host {
            return vec![TerminalThemePanelCommand::UpdateHost(
                clear_host_font_size_override(raw),
            )];
        }
        Vec::new()
    }

    /// `handleFontWeightChangeForFocusedSession` (`useTerminalThemePanelState.ts:372-394`).
    pub fn handle_font_weight_change(&self, new_font_weight: u16) -> Vec<TerminalThemePanelCommand> {
        if self.focused_host.is_none() || new_font_weight == self.focused_font_weight {
            return Vec::new();
        }
        if self.is_focused_host_ephemeral {
            return vec![TerminalThemePanelCommand::UpdateTerminalFontWeight(
                new_font_weight,
            )];
        }
        if let Some(ref raw) = self.raw_focused_host {
            let mut updated = raw.clone();
            updated.font_weight = Some(new_font_weight);
            updated.font_weight_override = Some(true);
            return vec![TerminalThemePanelCommand::UpdateHost(updated)];
        }
        Vec::new()
    }

    /// `handleFontWeightResetForFocusedSession` (`useTerminalThemePanelState.ts:396-408`).
    pub fn handle_font_weight_reset(&self) -> Vec<TerminalThemePanelCommand> {
        if self.focused_host.is_none() || self.is_focused_host_ephemeral {
            return Vec::new();
        }
        if let Some(ref raw) = self.raw_focused_host {
            return vec![TerminalThemePanelCommand::UpdateHost(
                clear_host_font_weight_override(raw),
            )];
        }
        Vec::new()
    }
}
