//! Detached terminal popup windows ("Move Tab to New Window" / "Copy Tab to New Window" / observe).
//!
//! 1:1 port of official `electron/bridges/windowManager/terminalPopupPlacement.cjs` and
//! `electron/bridges/windowManager/terminalPopupWindow.cjs`.

use std::collections::HashMap;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, TitlebarOptions,
    WeakEntity, Window, WindowBounds, WindowOptions, assets::IconName, component::Icon, div,
    prelude::FluentBuilder as _, px, size,
};
use uuid::Uuid;

use super::{NetcattyShell, SecondaryWindowLock};

pub const DEFAULT_POPUP_WIDTH: f32 = 920.0;
pub const DEFAULT_POPUP_HEIGHT: f32 = 580.0;
pub const MIN_POPUP_WIDTH: f32 = 480.0;
pub const MIN_POPUP_HEIGHT: f32 = 320.0;
#[cfg(test)]
const POPUP_GAP: f32 = 12.0;

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[cfg(test)]
impl PopupRect {
    pub fn area(self) -> f32 {
        self.width.max(0.0) * self.height.max(0.0)
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = self.right().min(other.right());
        let y2 = self.bottom().min(other.bottom());
        if x2 <= x1 || y2 <= y1 {
            return None;
        }
        Some(Self {
            x: x1,
            y: y1,
            width: x2 - x1,
            height: y2 - y1,
        })
    }

    pub fn intersects(self, other: Self) -> bool {
        self.intersection(other).is_some()
    }
}

#[cfg(test)]
/// Clamp a popup frame strictly inside `work_area`, enforcing `MIN_POPUP_WIDTH x MIN_POPUP_HEIGHT`
/// (`terminalPopupPlacement.cjs:3-47`).
pub fn clamp_popup_frame(frame: PopupRect, work_area: PopupRect) -> PopupRect {
    let min_w = MIN_POPUP_WIDTH.min(work_area.width).max(1.0);
    let min_h = MIN_POPUP_HEIGHT.min(work_area.height).max(1.0);
    let width = frame.width.clamp(min_w, work_area.width.max(min_w));
    let height = frame.height.clamp(min_h, work_area.height.max(min_h));
    let max_x = (work_area.x + work_area.width - width).max(work_area.x);
    let max_y = (work_area.y + work_area.height - height).max(work_area.y);
    let x = frame.x.clamp(work_area.x, max_x);
    let y = frame.y.clamp(work_area.y, max_y);
    PopupRect {
        x: x.round(),
        y: y.round(),
        width: width.round(),
        height: height.round(),
    }
}

#[cfg(test)]
/// Official `placeTerminalPopup` (`terminalPopupPlacement.cjs:49-127`):
/// chooses the largest visible non-overlapping slot around `avoid` (right / left / bottom),
/// falling back to centered placement when no clear slot meets minimum dimensions.
pub fn place_terminal_popup(
    work_area: PopupRect,
    source_bounds: PopupRect,
    avoid: Option<PopupRect>,
    preferred_width: f32,
    preferred_height: f32,
) -> PopupRect {
    let pref_w = preferred_width.max(MIN_POPUP_WIDTH).min(work_area.width);
    let pref_h = preferred_height.max(MIN_POPUP_HEIGHT).min(work_area.height);
    let centered = clamp_popup_frame(
        PopupRect {
            x: source_bounds.x + (source_bounds.width - pref_w) * 0.5,
            y: source_bounds.y + (source_bounds.height - pref_h) * 0.5,
            width: pref_w,
            height: pref_h,
        },
        work_area,
    );
    let Some(avoid) = avoid else {
        return centered;
    };
    let candidates = [
        // Right of avoid
        PopupRect {
            x: avoid.right() + POPUP_GAP,
            y: avoid.y,
            width: (work_area.right() - (avoid.right() + POPUP_GAP)).min(pref_w),
            height: pref_h,
        },
        // Left of avoid
        PopupRect {
            x: (avoid.x - POPUP_GAP - pref_w).max(work_area.x),
            y: avoid.y,
            width: (avoid.x - POPUP_GAP - work_area.x).min(pref_w),
            height: pref_h,
        },
        // Below avoid
        PopupRect {
            x: centered.x,
            y: avoid.bottom() + POPUP_GAP,
            width: pref_w,
            height: (work_area.bottom() - (avoid.bottom() + POPUP_GAP)).min(pref_h),
        },
    ];

    let mut best: Option<PopupRect> = None;
    let mut best_area = 0.0f32;
    for raw in candidates {
        if raw.width < MIN_POPUP_WIDTH || raw.height < MIN_POPUP_HEIGHT {
            continue;
        }
        let clamped = clamp_popup_frame(raw, work_area);
        if clamped.intersects(avoid) {
            continue;
        }
        let area = clamped.area();
        if area > best_area {
            best_area = area;
            best = Some(clamped);
        }
    }
    best.unwrap_or(centered)
}

#[derive(Debug, Clone)]
pub struct TerminalPopupRecord {
    pub popup_id: String,
    pub attach_session_id: Option<String>,
    pub tab_id: String,
    pub owns_session_lifetime: bool,
    pub handle: Option<AnyWindowHandle>,
}

/// Registry enforcing unique `popup_id`, `attach_session_id` reuse deduplication, and pinned home ownership.
#[derive(Debug, Default)]
pub struct TerminalPopupRegistry {
    popups: HashMap<String, TerminalPopupRecord>,
    attach_to_popup: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenPopupRegistration {
    Reused { popup_id: String },
    Created { popup_id: String },
}

impl TerminalPopupRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        requested_popup_id: Option<String>,
        attach_session_id: Option<String>,
        tab_id: String,
        owns_session_lifetime: bool,
        handle: Option<AnyWindowHandle>,
    ) -> Result<OpenPopupRegistration, String> {
        if let Some(ref attach_id) = attach_session_id {
            if let Some(existing_id) = self.attach_to_popup.get(attach_id) {
                if self.popups.contains_key(existing_id) {
                    return Ok(OpenPopupRegistration::Reused {
                        popup_id: existing_id.clone(),
                    });
                }
            }
        }
        let popup_id = requested_popup_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        if self.popups.contains_key(&popup_id) {
            return Err(format!("Terminal popup ID is already active: {popup_id}"));
        }
        if let Some(ref attach_id) = attach_session_id {
            self.attach_to_popup
                .insert(attach_id.clone(), popup_id.clone());
        }
        self.popups.insert(
            popup_id.clone(),
            TerminalPopupRecord {
                popup_id: popup_id.clone(),
                attach_session_id,
                tab_id,
                owns_session_lifetime,
                handle,
            },
        );
        Ok(OpenPopupRegistration::Created { popup_id })
    }

    pub fn get(&self, popup_id: &str) -> Option<&TerminalPopupRecord> {
        self.popups.get(popup_id)
    }

    pub fn get_by_attach_session(&self, attach_session_id: &str) -> Option<&TerminalPopupRecord> {
        let popup_id = self.attach_to_popup.get(attach_session_id)?;
        self.popups.get(popup_id)
    }

    pub fn is_moved_tab(&self, tab_id: &str) -> bool {
        self.popups.values().any(|popup| popup.owns_session_lifetime
            && popup.attach_session_id.is_some() && popup.tab_id == tab_id)
    }

    pub(super) fn moved_tab_handle(&self, tab_id: &str) -> Option<AnyWindowHandle> {
        self.popups.values().find(|popup| popup.owns_session_lifetime
            && popup.attach_session_id.is_some() && popup.tab_id == tab_id).and_then(|popup| popup.handle)
    }

    pub fn remove(&mut self, popup_id: &str) -> Option<TerminalPopupRecord> {
        let removed = self.popups.remove(popup_id)?;
        if let Some(ref attach_id) = removed.attach_session_id {
            if self.attach_to_popup.get(attach_id).map(String::as_str) == Some(popup_id) {
                self.attach_to_popup.remove(attach_id);
            }
        }
        Some(removed)
    }

    pub fn all_handles(&self) -> Vec<AnyWindowHandle> {
        self.popups.values().filter_map(|p| p.handle).collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.popups.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.popups.is_empty()
    }
}

pub(super) enum PopupContent {
    Terminal {
        view: Entity<netcatty_terminal::TerminalView>,
        source: AnyWindowHandle,
    },
    Desktop {
        tab: super::WorkTabItem,
        host: super::HostEntry,
        controller: std::sync::Arc<crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController>,
    },
}

pub(crate) struct TerminalPopupWindow {
    popup_id: String,
    tab_id: String,
    title: String,
    content: PopupContent,
    can_dock: bool,
    appearance: Entity<crate::theme::AppearanceStore>,
    lock: SecondaryWindowLock,
    owner: WeakEntity<NetcattyShell>,
    _owner_obs: Subscription,
    _appearance_obs: Subscription,
    _desktop_closed: Option<Subscription>,
    _desktop_focus: Option<[Subscription; 2]>,
}

impl TerminalPopupWindow {
    fn input_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let PopupContent::Desktop { controller, .. } = &self.content {
            crate::chrome::remote_desktop_pane::window_input_changed(window, controller, cx);
            cx.notify();
        }
    }
}

impl Render for TerminalPopupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_owner = window.window_handle().window_id();
        if let Some(screen) = self.lock.render_if_locked(window, cx) {
            if let PopupContent::Desktop { controller, tab, .. } = &self.content {
                crate::chrome::remote_desktop_pane::release_hidden_inputs(
                    input_owner, std::slice::from_ref(&tab.id), controller, cx,
                );
            }
            super::sync_window_title("Netcatty", window, cx);
            return screen;
        }
        super::sync_window_title(&self.title, window, cx);
        let tokens = self.appearance.read(cx).tokens();
        let popup_id = self.popup_id.clone();
        let tab_id = self.tab_id.clone();
        let owner_for_dock = self.owner.clone();
        let left_pad = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            px(76.0)
        } else {
            px(12.0)
        };

        let (icon, content, dock_target) = match &self.content {
            PopupContent::Terminal { view, source } => {
                (IconName::Terminal, view.clone().into_any_element(), self.can_dock.then_some(*source))
            }
            PopupContent::Desktop { tab, host, controller } => {
                let owner = self.owner.clone();
                let snapshot = controller.snapshot(&tab.id);
                let target = tab.clone();
                let pane = crate::chrome::remote_desktop_pane::render_remote_desktop_pane(input_owner,
                    &tokens,
                    tab,
                    Some(host),
                    f32::from(window.viewport_size().width),
                    snapshot.as_ref(),
                    crate::chrome::remote_desktop_pane::DesktopPaneHost::Popup,
                    move |_: &mut TerminalPopupWindow, action, window, cx| {
                        use crate::chrome::remote_desktop_pane::RemoteDesktopAction;
                        if matches!(action, RemoteDesktopAction::PopOut(_) | RemoteDesktopAction::OpenAiChat(_)
                            | RemoteDesktopAction::AttachScreenToAi { .. }) {
                            return;
                        }
                        if let RemoteDesktopAction::CloseSession(id) = &action {
                            if id == &target.id {
                                window.remove_window();
                            }
                            return;
                        }
                        let _ = owner.update(cx, |shell, cx| {
                            shell.handle_desktop_tab_action(&target, action, cx);
                        });
                    },
                    cx,
                ).into_any_element();
                (IconName::Monitor, pane, None)
            }
        };
        self.lock
            .track_activity(
                div()
                    .id("terminal-popup-window-root")
                    .debug_selector(|| "terminal-popup-window-root".into())
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(tokens.background)
                    .text_color(tokens.foreground),
            )
            .child(
                div()
                    .h(px(36.0))
                    .flex_shrink_0()
                    .pl(left_pad)
                    .pr(px(12.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(tokens.top_tabs_bg)
                    .border_b_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(12.0))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(Icon::new(icon).size(px(14.0)))
                            .child(self.title.clone()),
                    )
                    .when_some(dock_target, |bar, source| {
                        bar.child(
                            div()
                                .id("terminal-popup-dock-btn")
                                .debug_selector(|| "terminal-popup-dock-btn".into())
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .text_size(px(11.0))
                                .cursor_pointer()
                                .bg(tokens.secondary)
                                .text_color(tokens.secondary_foreground)
                                .hover(|s| s.bg(tokens.accent))
                                .on_click(move |_, w, cx| {
                                    let _ = source.update(cx, |_, window, cx| {
                                        let _ = owner_for_dock.update(cx, |shell, cx| {
                                            shell.dock_terminal_popup(&popup_id, &tab_id, window, cx);
                                        });
                                        window.activate_window();
                                    });
                                    w.remove_window();
                                })
                                .child("Dock to Main Window"),
                        )
                    }),
            )
            .child(div().flex_1().min_h_0().child(content))
            .child(gpui_kit::canvas(|_, _, _| (), |_, _, window, _| {
                super::terminal_file_drop::track_external_drag_as_pointer_input(window);
            }).absolute().inset_0())
            .into_any_element()
    }
}

impl NetcattyShell {
    pub(super) fn move_terminal_tab_to_window(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A menu can outlive a disconnect, split, or earlier move. Resolve the
        // live source before waking its renderer or changing the active tab.
        if self.app_locked || self.workspace_tab_ids.contains(id)
            || self.workspace_controller.is_explicit_workspace(id)
            || self.catty_opened_sessions.is_silent(id) || self.terminal_popups.is_moved_tab(id)
            || !self.tabs.iter().any(|tab| tab.id == id && tab.status == super::SessionStatus::Connected)
        {
            return;
        }
        let Some(workspace) = self.workspace_controller.get_workspace(id) else { return };
        let ws = workspace.read(cx);
        if ws.root.pane_count() != 1 { return; }
        let sid = ws.focused_session_id.clone();
        let Some(session) = ws.session(&sid, cx) else { return };
        let terminal = session.read(cx);
        if terminal.status != netcatty_terminal::SessionStatus::Connected
            || terminal.protocol.starts_with("plugin:")
            || matches!(self.workspace_controller.sessions.session_launch_spec(&sid),
                Some(super::TerminalLaunchSpec::Plugin(_)))
        {
            return;
        }
        let title = terminal.tab_title(cx);
        workspace.update(cx, |ws, cx| ws.wake(cx));
        let Some(view) = workspace.read(cx).panes.get(&sid).cloned() else { return };
        let order = self.ordered_work_tab_ids();
        let result = self.open_terminal_popup_window(
            id.to_owned(), Some(sid), title,
            PopupContent::Terminal { view, source: window.window_handle() }, true, cx,
        );
        match result {
            Ok(_) if self.active_tab_id == id => {
                let next = super::tab_order::nearest_survivor(&order, id, |_| true)
                    .unwrap_or(super::VAULT_TAB_ID).to_owned();
                self.select_tab(next, window, cx);
            }
            Ok(_) => self.restore_tab_menu_focus(window, cx),
            Err(error) => {
                self.restore_tab_menu_focus(window, cx);
                super::toast_error(error, None);
            }
        }
    }

    pub(super) fn close_attached_terminal_popup(&mut self, tab: &str, cx: &mut App) {
        let popup = self.terminal_popups.popups.values()
            .find(|p| p.tab_id == tab && p.attach_session_id.is_some())
            .map(|p| p.popup_id.clone())
            .and_then(|id| self.terminal_popups.remove(&id));
        if let Some(handle) = popup.and_then(|p| p.handle) {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }

    /// Open or focus a detached `#/terminal-popup` window hosting a live `TerminalView` (`11d1-114`).
    pub(super) fn open_terminal_popup_window(
        &mut self,
        tab_id: String,
        attach_session_id: Option<String>,
        title: String,
        content: PopupContent,
        owns_session_lifetime: bool,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if let Some(ref attach_id) = attach_session_id {
            if let Some(existing) = self.terminal_popups.get_by_attach_session(attach_id) {
                let popup_id = existing.popup_id.clone();
                if let Some(handle) = existing.handle {
                    if handle.update(cx, |_, w, _| w.activate_window()).is_ok() {
                        return Ok(popup_id);
                    }
                }
                self.terminal_popups.remove(&popup_id);
            }
        }
        let popup_id = Uuid::new_v4().to_string();
        let owner = cx.entity();
        let lock_snapshot = self.lock_screen_snapshot(cx);
        let window_background = self.appearance.read(cx).window_background_appearance();
        let popup_title = if title.trim().is_empty() {
            "Terminal".to_owned()
        } else {
            title.trim().to_owned()
        };
        let options = WindowOptions {
            #[cfg(target_os = "linux")]
            app_id: Some("netcatty".into()),
            window_bounds: Some(WindowBounds::centered(
                None,
                size(px(DEFAULT_POPUP_WIDTH), px(DEFAULT_POPUP_HEIGHT)),
                cx,
            )),
            titlebar: Some(TitlebarOptions {
                title: Some(popup_title.clone().into()),
                appears_transparent: true,
                traffic_light_position: crate::macos_traffic_light_position(),
            }),
            window_background,
            window_min_size: Some(size(px(MIN_POPUP_WIDTH), px(MIN_POPUP_HEIGHT))),
            ..WindowOptions::default()
        };
        let popup_id_for_close = popup_id.clone();
        let tab_id_for_close = tab_id.clone();
        let owner_for_close = owner.downgrade();
        let popup_id_view = popup_id.clone();
        let tab_id_view = tab_id.clone();
        let title_view = popup_title.clone();
        let appearance_view = self.appearance.clone();
        let can_dock = !self.catty_opened_sessions.is_silent(&tab_id);
        let created = gpui_kit::open_window(options, cx, move |window, cx| {
            if let PopupContent::Terminal { view, .. } = &content {
                view.read(cx).focus_handle.clone().focus(window, cx);
            }
            let weak_close = owner_for_close.clone();
            let pid_close = popup_id_for_close.clone();
            let tid_close = tab_id_for_close.clone();
            let desktop = matches!(&content, PopupContent::Desktop { .. });
            let desktop_closed = desktop.then(|| {
                // The titlebar requests closure, but programmatic removal and platform
                // teardown can skip that request. Finalize only on actual window removal.
                let id = window.window_handle().window_id();
                let owner = weak_close.clone();
                let popup_id = pid_close.clone();
                let tab_id = tid_close.clone();
                cx.on_window_closed(move |cx, closed| {
                    if closed != id { return; }
                    let owner = owner.clone();
                    let popup_id = popup_id.clone();
                    let tab_id = tab_id.clone();
                    // close_all_terminal_popups may already hold a mutable shell borrow.
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |shell, cx| {
                            if shell.terminal_popups.get(&popup_id)
                                .is_some_and(|r| r.tab_id == tab_id && r.handle.is_some_and(|h| h.window_id() == id))
                            {
                                shell.handle_terminal_popup_closed(&popup_id, &tab_id, owns_session_lifetime, cx);
                            }
                        });
                    });
                })
            });
            window.on_window_should_close(cx, move |_, cx| {
                if !desktop {
                    let _ = weak_close.update(cx, |shell, cx| {
                        shell.handle_terminal_popup_closed(&pid_close, &tid_close, owns_session_lifetime, cx);
                    });
                }
                true
            });
            cx.new(|cx| TerminalPopupWindow {
                _appearance_obs: crate::theme::AppearanceStore::observe_window_opacity(&appearance_view, window, cx),
                _desktop_closed: desktop_closed,
                _desktop_focus: desktop.then(|| [
                    cx.observe_window_activation(window, TerminalPopupWindow::input_changed),
                    cx.observe_window_visibility(window, |popup, _, w, cx| popup.input_changed(w, cx)),
                ]),
                popup_id: popup_id_view,
                tab_id: tab_id_view,
                title: title_view,
                content,
                can_dock,
                appearance: appearance_view,
                lock: SecondaryWindowLock::new(owner.clone(), lock_snapshot, window, cx),
                owner: owner.downgrade(),
                _owner_obs: cx.observe(&owner, |_, _, cx| cx.notify()),
            })
        })
        .map_err(|e| e.to_string())?;

        self.terminal_popups.register(
            Some(popup_id.clone()),
            attach_session_id,
            tab_id.clone(),
            owns_session_lifetime,
            Some(created.0),
        )?;
        if self.terminal_popups.is_moved_tab(&tab_id) {
            self.workspace_controller.set_moved_to_popup(&tab_id, true, cx);
            cx.notify();
        }
        Ok(popup_id)
    }

    pub(super) fn dock_terminal_popup(
        &mut self,
        popup_id: &str,
        tab_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.catty_opened_sessions.is_silent(tab_id)
            || self.terminal_popups.get(popup_id).is_none_or(|p| p.tab_id != tab_id)
        {
            return;
        }
        self.terminal_popups.remove(popup_id);
        self.workspace_controller.set_moved_to_popup(tab_id, false, cx);
        if self.tabs.iter().any(|t| t.id == tab_id) {
            self.select_tab(tab_id.to_owned(), window, cx);
        }
        cx.notify();
    }

    pub(super) fn handle_terminal_popup_closed(
        &mut self,
        popup_id: &str,
        tab_id: &str,
        owns_session_lifetime: bool,
        cx: &mut Context<Self>,
    ) {
        let removed = self.terminal_popups.remove(popup_id);
        if removed.is_some() {
            if !self.tabs.iter().any(|t| t.id == tab_id) {
                self.close_popup_content(tab_id, cx);
            } else if owns_session_lifetime {
                self.workspace_controller.set_moved_to_popup(tab_id, false, cx);
                // Closing a popup restores its tab in the background. Only an
                // explicit dock activates the main tab and cancels suspension.
                if self.active_tab_id != tab_id {
                    if let Some(ws) = self.workspace_controller.get_workspace(tab_id) {
                        let panes: Vec<_> = ws.read(cx).panes.values().cloned().collect();
                        for pane in panes {
                            pane.update(cx, |v, cx| v.schedule_hidden_release(Some(ws.downgrade()), cx));
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn close_popup_content(&mut self, tab_id: &str, cx: &mut App) {
        if self.desktop_targets.remove(tab_id).is_some() {
            self.transient_hosts.remove(tab_id);
            self.close_desktop_log(tab_id);
            self.release_desktop_session(tab_id, cx);
        } else {
            self.workspace_controller.close_workspace(tab_id, cx);
        }
    }

    pub(super) fn close_all_terminal_popups(&mut self, cx: &mut App) {
        for handle in self.terminal_popups.all_handles() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
        let popup_tabs: Vec<_> = self.terminal_popups.popups.values()
            .map(|popup| popup.tab_id.clone())
            .collect();
        for id in popup_tabs {
            if !self.tabs.iter().any(|t| t.id == id) {
                self.close_popup_content(&id, cx);
            }
        }
        self.terminal_popups = TerminalPopupRegistry::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_terminal_popup_avoids_side_panel_and_clamps_to_work_area() {
        let work = PopupRect {
            x: 0.0,
            y: 25.0,
            width: 1920.0,
            height: 1055.0,
        };
        let source = PopupRect {
            x: 100.0,
            y: 100.0,
            width: 1400.0,
            height: 900.0,
        };
        // Side panel on left -> popup should land on the right without overlapping
        let avoid_left = PopupRect {
            x: 100.0,
            y: 100.0,
            width: 420.0,
            height: 900.0,
        };
        let placed = place_terminal_popup(
            work,
            source,
            Some(avoid_left),
            DEFAULT_POPUP_WIDTH,
            DEFAULT_POPUP_HEIGHT,
        );
        assert!(!placed.intersects(avoid_left));
        assert!(placed.x >= avoid_left.right());
        assert!(placed.width >= MIN_POPUP_WIDTH);
        assert!(placed.height >= MIN_POPUP_HEIGHT);
        assert!(placed.right() <= work.right());
        assert!(placed.bottom() <= work.bottom());

        // When avoid fills the screen so no non-overlapping slot fits, falls back centered & clamped
        let huge_avoid = PopupRect {
            x: 200.0,
            y: 100.0,
            width: 1500.0,
            height: 900.0,
        };
        let fallback = place_terminal_popup(
            work,
            source,
            Some(huge_avoid),
            DEFAULT_POPUP_WIDTH,
            DEFAULT_POPUP_HEIGHT,
        );
        assert_eq!(fallback.width, DEFAULT_POPUP_WIDTH);
        assert_eq!(fallback.height, DEFAULT_POPUP_HEIGHT);
        assert!(fallback.x >= work.x && fallback.right() <= work.right());
        assert!(fallback.y >= work.y && fallback.bottom() <= work.bottom());
    }

    #[test]
    fn terminal_popup_registry_deduplicates_attach_session_and_rejects_duplicate_popup_id() {
        let mut reg = TerminalPopupRegistry::new();
        let first = reg
            .register(
                Some("popup-1".into()),
                Some("sess-42".into()),
                "tab-1".into(),
                true,
                None,
            )
            .unwrap();
        assert_eq!(
            first,
            OpenPopupRegistration::Created {
                popup_id: "popup-1".into()
            }
        );

        // Same attach_session_id reuses existing popup
        let reused = reg
            .register(
                None,
                Some("sess-42".into()),
                "tab-1".into(),
                true,
                None,
            )
            .unwrap();
        assert_eq!(
            reused,
            OpenPopupRegistration::Reused {
                popup_id: "popup-1".into()
            }
        );
        assert_eq!(reg.len(), 1);

        // Duplicate explicit popup_id is rejected
        let dup = reg.register(
            Some("popup-1".into()),
            None,
            "tab-2".into(),
            false,
            None,
        );
        assert!(dup.is_err());

        // Removing releases attach_session_id mapping
        let removed = reg.remove("popup-1").unwrap();
        assert!(removed.owns_session_lifetime);
        assert!(reg.is_empty());
        assert!(reg.get_by_attach_session("sess-42").is_none());
    }
}
