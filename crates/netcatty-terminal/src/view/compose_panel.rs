use super::*;
use crate::engine::ComposeState;

impl TerminalView {
    // Git draft mode owns Enter even after the command has been erased.
    // Only an ordinary empty composer may request a reconnect.
    pub(super) fn request_empty_compose_reconnect(&self, cx: &gpui_kit::App) {
        if self.session.read(cx).compose.staged_branch.is_none() {
            self.request_enter_reconnect(cx);
        }
    }

    pub(super) fn compose_snapshot(&self, cx: &gpui_kit::App) -> ComposeState {
        let session = self.session.read(cx);
        let mut compose = session.compose.clone();
        compose.quick_drag.clone_from(&self.quick_drag);
        if let Some(group) = session.compose_group() {
            compose.can_toggle_target = session.workspace_compose || group.has_multiple_members();
            compose.send_to_all = Some(compose.can_toggle_target && group.compose_target());
        } else {
            compose.can_toggle_target = false;
            compose.send_to_all = Some(false);
        }
        compose
    }

    /// A workspace owns one visible textarea while command history belongs to its focused session.
    pub(crate) fn hand_off_workspace_draft(
        &mut self,
        next: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session.read(cx).compose.open {
            return;
        }
        let walking_history = self.session.read(cx).compose.history_cursor.is_some();
        let previous_selection = self.staged_compose_selection.take();
        let draft = self.session.update(cx, |s, cx| {
            s.compose.leave_history_walk();
            s.cancel_branch_draft();
            cx.notify();
            std::mem::take(&mut s.compose.draft)
        });
        let mut selection = previous_selection
            .or_else(|| {
                self.compose_input
                    .as_ref()
                    .map(|input| input.read(cx).selected_range())
            })
            .unwrap_or(draft.len()..draft.len());
        if walking_history
            || selection.end > draft.len()
            || !draft.is_char_boundary(selection.start)
            || !draft.is_char_boundary(selection.end)
        {
            selection = draft.len()..draft.len();
        }
        if let Some(input) = &self.compose_input {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.compose_popover = None;
        self.compose_popover_query.clear();
        next.update(cx, |view, cx| {
            view.session.update(cx, |s, cx| {
                s.cancel_branch_draft();
                s.compose.leave_history_walk();
                s.compose.edit_draft(draft.clone());
                cx.notify();
            });
            let input = view.ensure_compose_input(window, cx);
            input.update(cx, |state, cx| {
                state.set_value(draft, window, cx);
                state.set_selected_range(selection, cx);
            });
        });
    }

    fn navigate_compose_history_key(
        &mut self,
        direction: ComposeBarHistoryDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.compose_input.clone() else {
            return false;
        };
        if !editor.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        if editor.read(cx).is_composing() {
            return true;
        }
        if self.session.read(cx).compose.staged_branch.is_some() {
            return false;
        }
        let input = editor.read(cx);
        let selection = input.selected_range();
        let value = input.value();
        if !selection.is_empty() {
            return false;
        }
        let cursor = value[..selection.start].chars().count();
        if !can_navigate_compose_bar_history(&value, cursor, direction, cursor) {
            return false;
        }
        let compose = &self.session.read(cx).compose;
        let index = compose
            .history_cursor
            .unwrap_or(compose.history_walk_entries().len());
        if (direction == ComposeBarHistoryDirection::Up && index == 0)
            || (direction == ComposeBarHistoryDirection::Down
                && index == compose.history_walk_entries().len())
        {
            return false;
        }
        let recalled = self.session.update(cx, |s, cx| match direction {
            ComposeBarHistoryDirection::Up => s.compose_history_prev(cx),
            ComposeBarHistoryDirection::Down => s.compose_history_next(cx),
        });
        let caret = if direction == ComposeBarHistoryDirection::Up {
            0
        } else {
            recalled.len()
        };
        editor.update(cx, |s, cx| {
            s.set_value(recalled, window, cx);
            s.set_selected_range(caret..caret, cx);
        });
        true
    }

    pub(crate) fn render_compose_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let session = self.session.read(cx);
        if !session.compose.open || self.compose_popover != Some(ComposePopoverKind::ManageSnippets) {
            self.compose_pickers.quick = None;
        }
        if !session.compose.open {
            self.compose_popover = None;
            return Vec::new();
        }
        let cwd = session.compose_cwd().map(str::to_owned);
        let broadcast_scope = session
            .broadcast
            .as_ref()
            .map(|group| group.scope())
            .unwrap_or(BroadcastScope::Off);
        let chrome_colors = session.resolved_colors(cx).1;
        let compose = self.compose_snapshot(cx);
        let owner = cx.entity();
        let dispatch_action = move |action, window: &mut Window, cx: &mut gpui_kit::App| {
            owner.update(cx, |view, cx| view.handle_chrome_action(action, window, cx));
        };
        let mounting_editor = self.compose_input.is_none()
            || self.compose_input_generation != compose.editor_generation;
        let compose_inp = self.ensure_compose_input(window, cx);
        if mounting_editor {
            let field = compose_inp.read(cx).focus_handle(cx);
            let previous = window.focused(cx);
            let timer = cx.background_executor().timer(std::time::Duration::from_millis(50));
            cx.spawn_in(window, async move |this, cx| {
                timer.await;
                let _ = this.update_in(cx, |view, window, cx| {
                    let session = view.session.read(cx);
                    if session.compose.open && session.active_prompt.is_none()
                        && view.compose_popover.is_none() && field.is_rendered(window)
                        && (window.focused(cx) == previous || view.focus_handle.is_focused(window))
                    {
                        field.focus(window, cx);
                    }
                });
            }).detach();
        }
        {
            let inp = &compose_inp;
            if self.compose_history_clear_version != compose.history_clear_version {
                self.compose_history_clear_version = compose.history_clear_version;
                if inp.read(cx).value().as_ref() != compose.draft {
                    inp.update(cx, |input, cx| {
                        input.set_value(compose.draft.clone(), window, cx)
                    });
                }
            }
            if compose.staged_branch.is_none() {
                if let Some(selection) = self.staged_compose_selection.take() {
                    inp.update(cx, |s, cx| {
                        s.set_value(compose.draft.clone(), window, cx);
                        s.set_selected_range(selection, cx);
                    });
                }
            }
        }
        let compose_filter_opt = if matches!(
            self.compose_popover,
            Some(
                ComposePopoverKind::DirectoryPicker
                    | ComposePopoverKind::GitBranchPicker
                    | ComposePopoverKind::ManageSnippets
            )
        ) {
            Some(self.ensure_compose_popover_filter(window, cx))
        } else {
            None
        };
        self.compose_pickers.manager_focus.get_or_insert_with(|| cx.focus_handle().tab_index(0));
        if self.compose_popover == Some(ComposePopoverKind::ManageSnippets) {
            if let Some(input) = &compose_filter_opt {
                crate::chrome::compose_picker::QuickNavigation::prepare(
                    &mut self.compose_pickers.quick,
                    input.read(cx).focus_handle(cx),
                    &compose.available_snippets,
                    cx,
                );
            }
        }
        let compose_inp_key = compose_inp.clone();
        let escape_editor = compose_inp.clone();
        let compose_bar = div()
            .capture_action(move |_: &gpui_kit::component::input::Escape, window, cx| {
                if escape_editor.read(cx).is_composing() {
                    escape_editor.update(cx, |input, cx| input.unmark_text(window, cx));
                    window.prevent_default();
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            })
            .capture_action(cx.listener(
                |view, _: &gpui_kit::component::input::MoveUp, window, cx| {
                    if view.navigate_compose_history_key(ComposeBarHistoryDirection::Up, window, cx)
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                },
            ))
            .capture_action(cx.listener(
                |view, _: &gpui_kit::component::input::MoveDown, window, cx| {
                    if view.navigate_compose_history_key(
                        ComposeBarHistoryDirection::Down,
                        window,
                        cx,
                    ) {
                        window.prevent_default();
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                },
            ))
            .capture_key_up(cx.listener(|this, ev: &gpui_kit::KeyUpEvent, _, _| {
                if ev.keystroke.key == "enter" {
                    this.branch_enter_held = false;
                }
            }))
            .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let input = compose_inp_key.read(cx);
                if !input.focus_handle(cx).is_focused(window) {
                    return;
                }
                if input.is_composing() {
                    if matches!(
                        ev.keystroke.key.as_str(),
                        "enter" | "escape" | "up" | "down"
                    ) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    return;
                }
                if ev.keystroke.key == "escape" && this.compose_popover.is_some() {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.handle_chrome_action(
                        TerminalChromeAction::CloseComposePopover,
                        window,
                        cx,
                    );
                    return;
                }
                if ev.keystroke.key == "enter" && !ev.keystroke.modifiers.shift {
                    let staged = this.session.read(cx).compose.staged_branch.is_some();
                    if ev.is_held && (staged || this.branch_enter_held) {
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    this.branch_enter_held = staged;
                    let empty = input.value().is_empty();
                    window.prevent_default();
                    cx.stop_propagation();
                    if empty {
                        if !ev.is_held && ev.keystroke.modifiers==Default::default() {
                            this.request_empty_compose_reconnect(cx);
                        }
                    } else {
                        this.handle_chrome_action(TerminalChromeAction::SubmitCompose, window, cx);
                    }
                    return;
                }
                if this.session.read(cx).compose.staged_branch.is_some() {
                    if ev.keystroke.key == "escape" {
                        this.session.update(cx, |s, cx| {
                            s.cancel_branch_draft();
                            cx.notify();
                        });
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                    return;
                }
                if ev.keystroke.modifiers != Default::default() {
                    return;
                }
                let direction = match ev.keystroke.key.as_str() {
                    "up" => ComposeBarHistoryDirection::Up,
                    "down" => ComposeBarHistoryDirection::Down,
                    _ => return,
                };
                if this.navigate_compose_history_key(direction, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(render_compose_bar_localized(
                &compose,
                &compose_inp,
                cwd.as_deref(),
                broadcast_scope,
                self.compose_popover,
                &chrome_colors,
                Some(&self.compose_pickers),
                netcatty_ui::i18n::Messages::current(cx),
                dispatch_action.clone(),
            ));
        let mut elements = vec![compose_bar.into_any_element()];

        if self.compose_popover == Some(ComposePopoverKind::GitBranchPicker)
            && self
                .compose_pickers
                .branches
                .opened_scope
                .as_ref()
                .is_some_and(|(dir, root)| {
                    dir.as_ref() != cwd.as_ref() || root != &compose.context_worktree
                })
        {
            self.compose_popover = None;
            self.compose_popover_query.clear();
        }
        if let Some(pop_kind) = self.compose_popover {
            if pop_kind == ComposePopoverKind::DirectoryPicker {
                let moved = self.compose_pickers.directory.cwd.is_some()
                    && self.compose_pickers.directory.cwd.as_deref() != cwd.as_deref();
                if moved {
                    self.compose_popover_query.clear();
                    if let Some(field) = &self.compose_popover_filter {
                        field.update(cx, |s, cx| s.set_value("", window, cx));
                    }
                    if cwd.is_some() && !compose.directory_loading && compose.directories_cwd != cwd
                    {
                        self.session
                            .update(cx, |s, cx| s.refresh_compose_context(true, cx));
                    }
                }
                self.compose_pickers.directory.update(
                    &compose,
                    cwd.as_deref(),
                    &self.compose_popover_query,
                );
            }
            if pop_kind == ComposePopoverKind::GitBranchPicker {
                self.compose_pickers
                    .branches
                    .delete_focus
                    .get_or_insert_with(|| cx.focus_handle());
                self.compose_pickers
                    .branches
                    .update(&compose, &self.compose_popover_query);
            }
            elements.push(
                render_compose_popover_localized(
                    pop_kind,
                    self.compose_menu_anchor,
                    Some(&self.compose_pickers),
                    &compose,
                    broadcast_scope,
                    cwd.as_deref(),
                    compose_filter_opt.as_ref(),
                    &self.compose_popover_query,
                    &chrome_colors,
                    netcatty_ui::i18n::Messages::current(cx),
                    dispatch_action.clone(),
                )
                .into_any_element(),
            );
        }

        elements
    }

    pub(crate) fn workspace_compose_drag(&mut self, y: gpui_kit::Pixels, cx: &mut Context<Self>) {
        if self.compose_resize_drag.is_some() {
            self.drag_compose_height(y, cx);
        }
    }

    pub(crate) fn finish_workspace_compose_drag(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.compose_resize_drag.is_some() {
            self.finish_compose_resize(event, window, cx);
        }
    }
}
