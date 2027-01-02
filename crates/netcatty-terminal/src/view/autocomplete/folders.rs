use super::*;

pub(super) struct Folder {
    pub(super) parent: String,
    entries: Vec<Suggestion>,
    selection: usize,
    scroll: ScrollHandle,
    focus_when_loaded: bool,
    // Dropping a panel cancels the corresponding reply, even if the same
    // path is opened again before its previous listing arrives.
    _listing: gpui_kit::Task<()>,
}
impl Folder {
    pub(super) fn has_entries(&self) -> bool {
        !self.entries.is_empty()
    }
}

impl TerminalView {
    pub(super) fn open_completion_folder(
        &mut self,
        choice: Suggestion,
        level: usize,
        focus: bool,
        cx: &mut Context<Self>,
    ) {
        self.completion.folders.truncate(level + 1);
        if choice.kind != "folder" {
            self.completion.folders.truncate(level);
            return;
        }
        if self
            .completion
            .folders
            .get(level)
            .is_some_and(|p| p.parent == choice.text)
        {
            if focus {
                self.focus_completion_folder(level, cx);
            }
            return;
        }
        let Some(mut path) = crate::autocomplete::PathQuery::parse(&choice.text) else {
            return;
        };
        path.folders_only = false;
        let session = self.session.read(cx);
        if session.is_network_device {
            return;
        }
        let limit = 50;
        let Some(rx) = session
            .sink
            .completion_paths(path.listing_request(
                session.cwd.clone(),
                self.completion.prompt_base.as_deref(),
                limit,
            ))
        else {
            return;
        };
        self.completion.folders.truncate(level);
        let parent = choice.text.clone();
        let revision = self.completion.revision;
        let listing = cx.spawn(async move |this, cx| {
            let rows = rx.recv().await.unwrap_or_default();
            let mut entries = vec![];
            path.extend(&mut entries, rows, limit);
            let _ = this.update(cx, |v, cx| {
                if v.completion.revision != revision {
                    return;
                }
                let Some(folder) = v
                    .completion
                    .folders
                    .get_mut(level)
                    .filter(|f| f.parent == choice.text)
                else {
                    return;
                };
                if entries.is_empty() {
                    v.completion.folders.truncate(level);
                } else {
                    folder.entries = entries;
                    if folder.focus_when_loaded {
                        v.focus_completion_folder(level, cx);
                    }
                }
                cx.notify()
            });
        });
        self.completion.folders.push(Folder {
            parent,
            entries: vec![],
            selection: 0,
            scroll: Default::default(),
            focus_when_loaded: focus,
            _listing: listing,
        });
    }

    fn focus_completion_folder(&mut self, level: usize, cx: &mut Context<Self>) {
        let folder = &mut self.completion.folders[level];
        let Some(first) = folder.entries.first().cloned() else {
            folder.focus_when_loaded = true;
            return;
        };
        // Right highlights the first child without typing its path. Only
        // Up/Down live-preview entries. Tab/Enter explicitly accept them.
        folder.selection = 0;
        folder.scroll.scroll_to_item(0);
        self.completion.focused_folder = Some(level);
        self.open_completion_folder(first, level + 1, false, cx);
    }

    fn preview_folder_entry(&mut self, level: usize, observed: &str, cx: &mut Context<Self>) {
        let Some(choice) = self
            .completion
            .folders
            .get(level)
            .and_then(|p| p.entries.get(p.selection))
            .cloned()
        else {
            return;
        };
        let old = self.completion.visible_line.clone();
        if self.session.update(cx, |s, cx| {
            s.preview_completion_line(observed, &old, &choice.text, cx)
        }) {
            self.completion.pending_echo = Some((choice.text.clone(), Instant::now()));
            self.completion.visible_line = choice.text.clone();
            self.completion.tracker.typed_input_buffer = choice.text.clone();
            self.completion.tracker.typed_buffer_reliable = true;
            self.completion.tracker.preview_active = true;
            self.completion.tracker.last_accepted_command = Some(choice.text.clone());
        }
        self.open_completion_folder(choice, level + 1, false, cx);
    }
    fn choose_folder_entry(
        &mut self,
        level: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(choice) = self
            .completion
            .folders
            .get(level)
            .and_then(|f| f.entries.get(index))
            .cloned()
        else {
            return false;
        };
        let Some((line, _, _)) = self.completion_input(window, cx) else {
            return false;
        };
        // A folder selection inserts text only. Never forward a confirming
        // Enter to the shell while it is still echoing a known preview.
        let pending = self.completion.visible_line != line;
        if pending && !self.completion.preview_echo_pending(&line) {
            return false;
        }
        if !self.session.update(cx, |s, cx| {
            if pending {
                s.preview_completion_line(&line, &self.completion.visible_line, &choice.text, cx)
            } else {
                s.replace_completion_line(&line, &choice.text, cx)
            }
        }) {
            return pending;
        }
        self.completion.tracker.typed_input_buffer = choice.text.clone();
        self.completion.tracker.typed_buffer_reliable = true;
        self.completion.tracker.preview_active = false;
        self.completion.tracker.last_accepted_command = None;
        if choice.kind == "folder" {
            // Wait for the actual PTY echo before querying the new directory.
            self.completion.clear();
            self.completion.dismissed = None;
            self.completion.pending_echo = Some((choice.text, Instant::now()));
        } else {
            self.completion.dismiss(choice.text);
        }
        cx.notify();
        true
    }
    pub(super) fn folder_key(
        &mut self,
        key: &str,
        observed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(level) = self.completion.focused_folder else {
            if key == "right" {
                if let Some(choice) = self
                    .completion
                    .selected
                    .and_then(|i| self.completion.suggestions.get(i))
                    .filter(|s| {
                        s.kind == "folder" && self.completion.folders.first()
                            .is_some_and(|f| f.parent == s.text && f.has_entries())
                    })
                    .cloned()
                {
                    self.open_completion_folder(choice, 0, true, cx);
                    cx.notify();
                    return true;
                }
            }
            return false;
        };
        let Some(folder) = self.completion.folders.get_mut(level) else {
            self.completion.focused_folder = None;
            return false;
        };
        if key == "left" || key == "escape" {
            // Left retains the preview panel, Escape removes it.
            self.completion.folders.truncate(if key == "left" { level + 1 } else { level });
            self.completion.focused_folder = level.checked_sub(1);
            cx.notify();
            return true;
        }
        let len = folder.entries.len();
        if len == 0 {
            return false;
        }
        match key {
            "down" | "up" => {
                folder.selection = if key == "down" {
                    (folder.selection + 1) % len
                } else {
                    (folder.selection + len - 1) % len
                };
                folder.scroll.scroll_to_item(folder.selection);
                self.completion.folders.truncate(level + 1);
                self.preview_folder_entry(level, observed, cx);
                cx.notify();
                true
            }
            "right" => {
                let choice = folder.entries[folder.selection].clone();
                if choice.kind == "folder" {
                    self.open_completion_folder(choice, level + 1, true, cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            "enter" | "tab" => {
                let index = folder.selection;
                self.choose_folder_entry(level, index, window, cx)
            }
            _ => false,
        }
    }
    pub(super) fn render_completion_folders(
        &self,
        widths: &[f32],
        height: f32,
        paint: &PopupPaint,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut panels = vec![];
        for (level, folder) in self.completion.folders.iter().enumerate() {
            let Some(w) = widths.get(level).copied() else { break };
            if w < 60. || folder.entries.is_empty() {
                break;
            }
            let h = (folder.entries.len() as f32 * 28. + 8.).min(height);
            let mut panel = div()
                .id(("completion-folder", level))
                .debug_selector(move || format!("terminal-completion-folder-{level}"))
                .cursor_pointer()
                .w(px(w))
                .h(px(h))
                .flex_shrink_0()
                .overflow_y_scroll()
                .track_scroll(&folder.scroll)
                .shadow(paint.shadow.clone())
                .rounded(px(6.))
                .border_1()
                .border_color(paint.border)
                .bg(paint.bg)
                .text_color(paint.fg)
                .text_size(px(13.))
                .py(px(4.))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_scroll(|_, _, cx| cx.stop_propagation());
            for (i, entry) in folder.entries.iter().enumerate() {
                let focused = self.completion.focused_folder == Some(level);
                let selected = focused && i == folder.selection;
                let ancestor = self.completion.focused_folder.is_some_and(|focus| level < focus)
                    && i == folder.selection;
                panel = panel.child(
                    div()
                        .id(("completion-child", level * 1000 + i))
                        .debug_selector(move || format!("terminal-folder-{level}-{i}"))
                        .h(px(28.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .when(selected, |row| row.bg(paint.selected).shadow(paint.rail.clone()))
                        .when(!selected && ancestor, |row| row.bg(paint.hover))
                        .when(!selected && !ancestor, |row| row.hover(|style| style.bg(paint.hover)))
                        .children(path_completion_icon(entry.kind))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(paint.fg)
                                .child(entry.label.clone()),
                        )
                        .when(entry.kind == "folder", |row| {
                            row.child(dir_chevron(level + 1, i, selected || ancestor, paint.dim))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |v, _, w, cx| {
                                w.prevent_default();
                                cx.stop_propagation();
                                v.choose_folder_entry(level, i, w, cx);
                            }),
                        ),
                );
            }
            panels.push(panel.into_any_element());
        }
        panels
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod folder_navigation_tests;
