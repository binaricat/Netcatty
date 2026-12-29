use super::*;
use crate::chrome::editor::{
    EditorTabPlacement, EditorWindowControlAction, render_editor_window_page,
};

struct EditorWindow {
    lock_screen: SecondaryWindowLock,
    owner: WeakEntity<NetcattyShell>,
    _owner_changed: Subscription,
    _close_shortcut: Subscription,
}

impl NetcattyShell {
    // A close batch from the owner selects the first survivor when it removes
    // the active document. An ordinary tab-strip close has its own focus rule.
    pub(super) fn restore_detached_owner_focus(&mut self, previous: Option<String>) {
        let state = &mut self.editor_state;
        if previous.is_some_and(|id| !state.tabs.iter().any(|t| t.id == id)) {
            state.active_detached_tab_id = state.tabs.iter()
                .find(|t| t.placement == EditorTabPlacement::Window)
                .map(|t| t.id.clone());
        }
    }

    fn finish_detaching_active_editor(&mut self) {
        if self.active_tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX).is_some_and(|id|self.editor_state.tabs.iter().any(|tab|tab.id==id && tab.placement==crate::chrome::editor::EditorTabPlacement::Window)) {
            self.set_active_tab_id(VAULT_TAB_ID.to_owned());
        }
    }

    pub(super) fn show_editor_window(&mut self, cx: &mut Context<Self>) {
        // Official `editorWindow.cjs:372-426`: reject incoming transfers while closing.
        if self.closing_editor_window {
            return;
        }
        let owner = cx.entity();
        cx.defer(move |cx| {
            if !owner.read(cx).editor_state.has_detached_tabs() {
                return;
            }
            if let Some(handle) = owner.read(cx).editor_window {
                if handle
                    .update(cx, |_, window, _| window.activate_window())
                    .is_ok()
                {
                    owner.update(cx, |s,cx|{s.finish_detaching_active_editor(); cx.notify();});
                    return;
                }
            }
            // Center on the requesting shell's display (editorWindow.cjs:210-230).
            let source = owner.read(cx).input_owner;
            let display_id = cx.windows().into_iter()
                .find(|handle| handle.window_id() == source)
                .and_then(|handle| handle.update(cx, |_, window, cx| {
                    window.display(cx).map(|display| display.id())
                }).ok().flatten());
            let options = WindowOptions {
                #[cfg(target_os = "linux")]
                app_id: Some("netcatty".into()),
                display_id,
                window_bounds: Some(WindowBounds::centered(display_id, size(px(1100.), px(760.)), cx)),
                window_min_size: Some(size(px(640.), px(420.))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(TitlebarOptions {
                    title: Some(netcatty_ui::i18n::Messages::current(cx).text("sftp.editor.windowTitle").into()),
                    appears_transparent: true,
                    traffic_light_position: crate::macos_traffic_light_position(),
                }),
                ..Default::default()
            };
            let created = gpui_kit::open_window(options, cx, |window, cx| {
                let weak = owner.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    weak.update(cx, |s, cx| {
                        s.request_close_editor_window(cx);
                        if s.editor_state.has_detached_tabs() {
                            return false;
                        }
                        s.editor_window = None;
                        true
                    })
                    .unwrap_or(true)
                });
                // Tab-strip clicks can leave no focused editor surface. The
                // window still owns command-close until its last tab is gone.
                let target = window.window_handle();
                let weak = owner.downgrade();
                let close_shortcut = cx.intercept_keystrokes(move |event, window, cx| {
                    if window.window_handle() != target || window.default_prevented()
                        || !crate::chrome::editor::editor_close_shortcut(&event.keystroke, cx)
                    {
                        return;
                    }
                    let Some(shell) = weak.upgrade() else { return };
                    if shell.read(cx).app_locked { return; }
                    window.prevent_default();
                    cx.stop_propagation();
                    shell.update(cx, |s, cx| {
                        if let Some(tab) = s.editor_state.active_detached_tab() {
                            let action = EditorAction::RequestCloseDetachedTab(tab.id.clone());
                            s.handle_editor_action(action, cx);
                        } else {
                            s.editor_window = None;
                            window.remove_window();
                        }
                    });
                });
                cx.new(|cx| EditorWindow {
                    _close_shortcut: close_shortcut,
                    lock_screen: SecondaryWindowLock::new(
                        owner.clone(),
                        owner.read(cx).lock_screen_snapshot(cx),
                        window,
                        cx,
                    ),
                    owner: owner.downgrade(),
                    _owner_changed: cx.observe(&owner, |_, _, cx| cx.notify()),
                })
            });
            owner.update(cx, |s, cx| {
                match created {
                    Ok((handle, _)) => {s.editor_window = Some(handle);s.finish_detaching_active_editor();},
                    Err(err) => {
                        if let Some(id) = s.editor_state.active_detached_tab_id.clone() {
                            s.editor_state.dock_detached_tab(&id);
                            s.set_active_tab_id(format!("{EDITOR_TAB_ID_PREFIX}{id}"));
                        }
                        toast_error(err.to_string(), Some("Editor".into()));
                    }
                }
                cx.notify();
            });
        });
    }

    pub(super) fn close_detached_editors_for_source(&mut self, source: AnyWindowHandle, cx: &mut Context<Self>) -> bool {
        if !self.editor_state.has_detached_tabs() {
            return true;
        }
        self.request_close_editor_window(cx);
        if self.editor_state.has_detached_tabs() {
            self.source_waiting_for_editor_close = Some(source);
            return false;
        }
        if let Some(handle) = self.editor_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        true
    }

    pub(super) fn request_close_editor_window(&mut self, cx: &mut Context<Self>) {
        // Official `editorWindow.cjs:263-280,372-426`: bypass when quitting; coalesce repeated close requests.
        if self.is_quitting {
            self.editor_state
                .tabs
                .retain(|t| t.placement != EditorTabPlacement::Window);
            self.editor_state.active_detached_tab_id = None;
            self.closing_editor_window = false;
            cx.notify();
            return;
        }
        self.closing_editor_window = true;
        if self.editor_state.detached_unsaved_prompt.is_open() {
            return;
        }
        let ids = self
            .editor_state
            .tabs
            .iter()
            .filter(|t| t.placement == EditorTabPlacement::Window)
            .map(|t| t.id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.editor_state.active_detached_tab_id = Some(id.clone());
            // A dirty editor can be confirmed while a normal write is running.
            // Only a Save and close that the user already chose must await its receipt.
            if self.editor_state.pending_close_after_save.contains(&id) {
                return;
            }
            if matches!(
                self.editor_state.request_close_tab(&id),
                crate::chrome::editor::CloseRequestOutcome::PromptOpened { .. }
            ) {
                if let Some(handle) = self.editor_window {
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, _| window.activate_window());
                    });
                }
                cx.notify();
                return;
            }
        }
        self.closing_editor_window = false;
        cx.notify();
    }
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(screen) = self.lock_screen.render_if_locked(window, cx) {
            super::sync_window_title("Netcatty", window, cx);
            return screen;
        }
        let page = self
            .owner
            .update(cx, |s, cx| {
                let tokens = s.appearance.read(cx).tokens();
                let title = crate::chrome::editor::compute_editor_window_title(
                    s.editor_state.active_detached_tab(),
                    netcatty_ui::i18n::Messages::current(cx),
                );
                super::sync_window_title(&title, window, cx);
                render_editor_window_page(
                    &tokens,
                    &s.editor_state,
                    cfg!(target_os = "macos"),
                    window,
                    |s: &mut NetcattyShell, action, _, cx| {
                        s.editor_state.dispatch_to_detached = true;
                        s.handle_editor_action(action, cx);
                        s.editor_state.dispatch_to_detached = false;
                    },
                    |s, action, window, cx| match action {
                        EditorWindowControlAction::Minimize => window.minimize_window(),
                        EditorWindowControlAction::ToggleMaximize => window.zoom_window(),
                        EditorWindowControlAction::CloseWindow => {
                            s.request_close_editor_window(cx);
                            if !s.editor_state.has_detached_tabs() {
                                s.editor_window = None;
                                window.remove_window();
                            }
                        }
                    },
                    cx,
                )
                .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element());
        self.lock_screen
            .track_activity(div().size_full())
            .child(page)
            .into_any_element()
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
mod save_tests;
