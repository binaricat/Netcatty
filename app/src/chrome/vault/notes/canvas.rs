use super::*;

#[derive(IntoElement)]
pub(super) struct NotesSearchInput {
    pub(super) key: String,
    pub(super) input: VaultLiveInput,
}

impl RenderOnce for NotesSearchInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Tree navigation owns the query. Release superseded input revisions
        // instead of retaining one field for every terminal tab switch.
        let owner = window.window_handle().window_id();
        if UiInputRegistry::input(owner, &self.key, cx).is_none() {
            UiInputRegistry::forget_prefix(owner, NOTES_SEARCH_PREFIX, cx);
        }
        // The registry entry is created by render. Focus only on mount, including
        // when reopening an existing filter, not on each subsequent view update.
        let input = RenderOnce::render(self.input, window, cx).into_any_element();
        window.use_keyed_state("notes-search-mounted", cx, |window, cx| {
            UiInputRegistry::focus(&self.key, window, cx);
        });
        input
    }
}

// Like native single-line inputs, live search and title edits preserve both
// selection and focus on Enter. Let IME composition finish normally.
pub(super) fn preserve_live_selection(
    key: String,
) -> impl Fn(&gpui_kit::base::input::Enter, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        let owner = window.window_handle().window_id();
        if UiInputRegistry::input(owner, &key, cx).is_some_and(|input| !input.read(cx).is_composing()) {
            cx.stop_propagation();
        }
    }
}

// Commit via blur before GPUI's default Enter handling can replace the
// selected range. An empty tag stays open, while an empty rename is valid.
pub(super) fn submit_inline_text(
    input: &Entity<InputState>,
    allow_empty: bool,
) -> impl Fn(&gpui_kit::base::input::Enter, &mut Window, &mut App) + 'static {
    let input = input.clone();
    move |_, window, cx| {
        if input.read(cx).is_composing() {
            return;
        }
        cx.stop_propagation();
        if allow_empty || !state::trim_note_field(&input.read(cx).value()).is_empty() {
            window.blur(cx);
        }
    }
}

#[derive(IntoElement)]
pub(super) struct NotesInlineTreeRename {
    pub(super) input_owner: gpui_kit::WindowId,
    pub(super) item: TreeItem,
    pub(super) initial_name: String,
    pub(super) folder_rev: u64,
    pub(super) tokens: UiTokens,
    pub(super) dispatch: NotesActionCallback,
}

impl RenderOnce for NotesInlineTreeRename {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let existing = WindowState::<NotesUiTransientState>::get(self.input_owner, cx)
            .and_then(|st| st.inline_rename.clone())
            .filter(|r| r.item == self.item && r.rev == self.folder_rev);

        let rename_state = if let Some(existing) = existing {
            existing
        } else {
            let init_val = self.initial_name.clone();
            let field = cx.new(|cx| {
                let mut f = InputState::new(window, cx);
                f.set_value(init_val, window, cx);
                f
            });
            let committed = std::rc::Rc::new(std::cell::Cell::new(false));
            let committed_sub = committed.clone();
            let item = self.item.clone();
            let revision = self.folder_rev;
            let dispatch_sub = self.dispatch.clone();
            let sub = window.subscribe(&field, cx, move |field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur)
                    || (matches!(event, InputEvent::PressEnter { .. }) && !field.read(cx).is_composing())
                {
                    if !committed_sub.replace(true) {
                        let new_name = field.read(cx).value().to_string();
                        dispatch_sub(
                            match &item {
                                TreeItem::Note(id) => NotesAction::RenameNote { id: id.clone(), title: new_name, revision },
                                TreeItem::Folder(path) => NotesAction::RenameGroup { old_path: path.clone(), new_name },
                                TreeItem::Root => return,
                            },
                            window,
                            cx,
                        );
                    }
                }
            });
            field.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            let entry = NotesInlineRename {
                item: self.item.clone(),
                rev: self.folder_rev,
                field,
                _subscription: std::rc::Rc::new(sub),
                committed,
            };
            WindowState::<NotesUiTransientState>::get_mut(self.input_owner, cx).inline_rename =
                Some(entry.clone());
            entry
        };

        let composing = rename_state.field.clone();
        let committed_esc = rename_state.committed.clone();
        let dispatch_esc = self.dispatch;
        let (selector, cancel) = match self.item {
            TreeItem::Note(_) => ("notes-note-inline-rename", NotesAction::CancelRenameNote),
            _ => ("notes-group-inline-rename", NotesAction::CancelRenameGroup),
        };
        div()
            .id(selector)
            .debug_selector(move || selector.into())
            .flex_1()
            .min_w_0()
            .h(px(22.0))
            .px(px(4.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(t.primary.alpha(0.50))
            .bg(t.background.alpha(0.85))
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(submit_inline_text(&rename_state.field, true))
            .capture_key_down(move |ev: &KeyDownEvent, w, cx| {
                if ev.keystroke.key == "escape" && !composing.read(cx).is_composing() {
                    committed_esc.set(true);
                    w.prevent_default();
                    cx.stop_propagation();
                    dispatch_esc(cancel.clone(), w, cx);
                }
            })
            .child(Input::new(&rename_state.field).appearance(false))
    }
}

#[derive(IntoElement)]
pub(super) struct NotesFolderInputBox {
    pub(super) input_owner: gpui_kit::WindowId,
    pub(super) folder_key: String,
    pub(super) parent: Option<String>,
    pub(super) folder_rev: u64,
    pub(super) tokens: UiTokens,
    pub(super) dispatch: NotesActionCallback,
}

impl RenderOnce for NotesFolderInputBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = netcatty_ui::i18n::Messages::current(cx).text("notes.action.newGroup");
        let field = UiInputRegistry::ensure(&self.folder_key, label, "", window, cx);
        let (need_wire, need_focus) = {
            let st = WindowState::<NotesUiTransientState>::get_mut(self.input_owner, cx);
            (
                st.folder_input_sub
                    .as_ref()
                    .is_none_or(|(k, _)| k != &self.folder_key),
                st.focused_new_folder_rev != Some(self.folder_rev),
            )
        };
        if need_wire {
            let owner = self.input_owner;
            let key = self.folder_key.clone();
            let current_key = key.clone();
            let parent_sub = self.parent.clone();
            let dispatch_sub = self.dispatch.clone();
            let sub = window.subscribe(&field, cx, move |entity, event: &InputEvent, window, cx| {
                let enter = matches!(event, InputEvent::PressEnter { .. }) && !entity.read(cx).is_composing();
                // Escape, Enter and switching to another draft can all produce a late blur.
                if (enter || matches!(event, InputEvent::Blur))
                    && UiInputRegistry::contains(owner, &current_key, cx)
                {
                    let name = entity.read(cx).value().to_string();
                    UiInputRegistry::remove_inputs(owner, [current_key.clone()], cx);
                    dispatch_sub(
                        NotesAction::CreateGroupWithNameIn {
                            parent: parent_sub.clone(),
                            name,
                        },
                        window,
                        cx,
                    );
                }
            });
            WindowState::<NotesUiTransientState>::get_mut(owner, cx).folder_input_sub =
                Some((key, sub));
        }
        if need_focus {
            WindowState::<NotesUiTransientState>::get_mut(self.input_owner, cx)
                .focused_new_folder_rev = Some(self.folder_rev);
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all(window, cx);
            });
        }
        let composing = field.clone();
        let dispatch_esc = self.dispatch;
        div()
            .id("notes-new-folder-input")
            .debug_selector(|| "notes-new-folder-input".into())
            .flex_1()
            .min_w_0()
            .h(px(22.0))
            .px(px(4.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(self.tokens.primary.alpha(0.50))
            .bg(self.tokens.background.alpha(0.80))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .capture_action(submit_inline_text(&field, true))
            .capture_key_down(move |ev: &KeyDownEvent, w, cx| {
                if ev.keystroke.key == "escape" && !composing.read(cx).is_composing() {
                    UiInputRegistry::remove_prefix(
                        w.window_handle().window_id(),
                        NOTES_FOLDER_PREFIX,
                        cx,
                    );
                    w.prevent_default();
                    cx.stop_propagation();
                    dispatch_esc(NotesAction::ToggleNewFolderInput, w, cx);
                }
            })
            .child(Input::new(&field).appearance(false))
    }
}

#[derive(IntoElement)]
pub(super) struct NotesMarkdownCanvas {
    pub(super) input_owner: gpui_kit::WindowId,
    pub(super) body_key: String,
    pub(super) note_id: String,
    pub(super) initial_markdown: String,
    pub(super) scroll_inset: Pixels,
    pub(super) reserve_corner: bool,
    pub(super) mode: NoteEditorMode,
    pub(super) tokens: UiTokens,
    pub(super) font_size_px: f32,
    pub(super) code_font_size_px: f32,
    pub(super) code_font_family: SharedString,
    pub(super) hosts: NoteHosts,
    pub(super) on_body_change: crate::chrome::vault::known_hosts::LiveTextCallback,
    pub(super) dispatch: NotesActionCallback,
}

pub(super) fn active_code_row(
    editor: &Entity<BlockEditorState>,
    bounds: Bounds<Pixels>,
    code_font_size: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Bounds<Pixels>> {
    let state = editor.read(cx);
    if state.is_readonly() || !state.focus_handle(cx).is_focused(window) {
        return None;
    }
    let doc = state.model().document();
    let block = doc.block(state.model().caret()?.block)?;
    if block.kind() != BlockKind::CodeBlock || block.parent()?.kind() != BlockKind::Root {
        return None;
    }
    let caret = editor.update(cx, |editor, cx| {
        let selected = editor.selected_text_range(false, window, cx)?;
        let head = if selected.reversed {
            selected.range.start
        } else {
            selected.range.end
        };
        editor.bounds_for_range(head..head, bounds, window, cx)
    })?;
    let height = window.pixel_snap(typography::code_line_height(code_font_size));
    let width = bounds.size.width - px(2.0 * NOTES_BODY_INSET + 4.8 * 16.0);
    (width > px(0.)).then(|| {
        Bounds::new(
            point(bounds.left() + px(NOTES_BODY_INSET), caret.center().y - height / 2.0),
            size(width, height),
        )
    })
}

impl RenderOnce for NotesMarkdownCanvas {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let is_reading = self.mode == NoteEditorMode::Reading;
        let owner = self.input_owner;
        let body_key = self.body_key.clone();
        let note_id = self.note_id.clone();

        WindowState::<NotesUiTransientState>::get_mut(owner, cx).active_hosts =
            self.hosts.clone();

        if let Some(block_ed) = get_block_editor_entity(owner, &body_key, cx) {
            ensure_note_block_editor_wired_cb(
                owner,
                &body_key,
                &note_id,
                self.mode,
                &block_ed,
                self.dispatch.clone(),
                window,
                cx,
            );
        } else {
            let need_wire = WindowState::<NotesUiTransientState>::get(owner, cx)
                .is_none_or(|st| st.pending_wire_key.as_deref() != Some(&body_key));
            if need_wire {
                WindowState::<NotesUiTransientState>::get_mut(owner, cx).pending_wire_key =
                    Some(body_key.clone());
                let key_wire = body_key.clone();
                let nid_wire = note_id.clone();
                let dispatch_wire = self.dispatch.clone();
                let mode_wire = self.mode;
                window.on_next_frame(move |window, cx| {
                    if let Some(ed) = get_block_editor_entity(owner, &key_wire, cx) {
                        ensure_note_block_editor_wired_cb(
                            owner,
                            &key_wire,
                            &nid_wire,
                            mode_wire,
                            &ed,
                            dispatch_wire,
                            window,
                            cx,
                        );
                    }
                });
            }
        }

        let picker_snap = (!is_reading)
            .then(|| {
                WindowState::<NotesUiTransientState>::get(owner, cx)
                    .and_then(|st| {
                        let p = st.host_picker.as_ref().filter(|p| p.open && p.body_key == body_key)?;
                        let canvas = st.canvas_bounds.get(&body_key).copied();
                        Some((p.clone(), canvas))
                    })
            })
            .flatten();
        let hovered_snap = (!is_reading)
            .then(|| {
                WindowState::<NotesUiTransientState>::get(owner, cx)
                    .and_then(|st| st.hovered_link.clone())
                    .filter(|hl| hl.body_key == body_key)
            })
            .flatten();

        let filtered_hosts = picker_snap
            .as_ref()
            .map(|(p, _)| filter_host_picker_hosts(&self.hosts, &p.query))
            .unwrap_or_default();

        let source = SharedString::from(self.initial_markdown);
        let mut editor = VaultLiveMarkdownEditor::new(body_key.clone(), source.clone(), &t)
            // Let the last line scroll above both buttons without reflowing the text.
            .scroll_insets(self.scroll_inset, if self.reserve_corner { px(84.) } else { px(0.) })
            .readonly(is_reading)
            .font_size(self.font_size_px)
            .code_font_size(self.code_font_size_px)
            .code_font_family(self.code_font_family);
        if !is_reading && get_block_editor_entity(owner, &body_key, cx).is_none() {
            editor = editor.on_change(reading::preserve_markers(
                source.clone(),
                body_key.clone().into(),
                self.on_body_change.clone(),
                window,
            ));
        }

        let canvas_id = if is_reading {
            "note-reading-canvas"
        } else {
            "note-live-preview-canvas"
        };
        let key_bounds = body_key.clone();
        let key_row = body_key.clone();

        let mut root = div()
            .id(canvas_id)
            .debug_selector(move || canvas_id.to_string())
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        WindowState::<NotesUiTransientState>::get_mut(owner, cx)
                            .canvas_bounds
                            .insert(key_bounds.clone(), bounds);
                    },
                    move |bounds, _, window, cx| {
                        if is_reading {
                            return;
                        }
                        if let Some(row) = get_block_editor_entity(owner, &key_row, cx)
                            .and_then(|editor| active_code_row(&editor, bounds, self.code_font_size_px, window, cx))
                        {
                            window.paint_quad(fill(row, t.primary.alpha(0.08)));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(editor);

        let task_key = body_key.clone();
        let spelling = is_reading.then(|| {
            window.use_keyed_state(SharedString::from(format!("task-spelling:{task_key}")), cx, |_, _| source.clone())
        });
        root = root.on_click(move |event, window, cx| {
            let ClickEvent::Mouse(click) = event else { return };
            let Some(editor) = get_block_editor_entity(owner, &task_key, cx) else { return };
            if let Some(next) = editor.update(cx, |ed, cx| {
                let original = spelling.as_ref().map(|s| s.read(cx).clone());
                reading::toggle_task(ed, &source, original.as_deref(), click, window, cx)
            }) {
                cx.stop_propagation();
                (self.on_body_change)(next, window, cx);
            }
        });
        if is_reading {
            let key_click = self.body_key;
            let nid_click = note_id.clone();
            let hosts_click = self.hosts.clone();
            let dispatch_click = self.dispatch.clone();
            root = root.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                let Some(block_ed) = get_block_editor_entity(owner, &key_click, cx) else {
                    return;
                };
                let link_info = {
                    let ed = block_ed.read(cx);
                    ed.link_at(ev.position).map(|(bid, range, url)| {
                        let lbl = ed
                            .model()
                            .document()
                            .block(bid)
                            .and_then(|b| b.text())
                            .and_then(|t| t.get(range))
                            .map(|s| s.replace('\u{FFFC}', ""))
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| url.to_string());
                        (url.to_string(), lbl)
                    })
                };
                if let Some((href, label)) = link_info {
                    if let Some(target) = classify_note_link_action(&hosts_click, &href, Some(&label)) {
                        cx.stop_propagation();
                        let dedup = format!("reading:{nid_click}:{href}");
                        dispatch_note_link_target_cb(
                            owner,
                            target,
                            &dedup,
                            &dispatch_click,
                            window,
                            cx,
                        );
                    }
                }
            });
            return root;
        }

        // Clicking empty canvas below short/empty notes focuses the BlockEditor and
        // ensures event wiring is active immediately.
        let key_focus = body_key.clone();
        let nid_focus = note_id.clone();
        let mode_focus = self.mode;
        let dispatch_focus = self.dispatch.clone();
        root = root.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            if let Some(block_ed) = get_block_editor_entity(owner, &key_focus, cx) {
                ensure_note_block_editor_wired_cb(
                    owner,
                    &key_focus,
                    &nid_focus,
                    mode_focus,
                    &block_ed,
                    dispatch_focus.clone(),
                    window,
                    cx,
                );
                let handle = block_ed.read(cx).focus_handle(cx);
                if !handle.is_focused(window) {
                    window.focus(&handle, cx);
                    block_ed.update(cx, |ed, cx| {
                        if ed.model().caret().is_none() {
                            let end = ed.model().document().last_caret();
                            let _ = ed.set_selection(BlockSelection::caret(end), cx);
                        }
                    });
                }
                window.prevent_default();
                cx.stop_propagation();
            }
        });

        root = image_toolbar::attach(root, owner, &body_key, self.dispatch.clone(), t, window, cx);

        // Mouse move hover-zone guard for the floating link-action chip
        let key_hover = body_key.clone();
        root = root.on_mouse_move(move |ev: &MouseMoveEvent, window, cx| {
            let (hl_opt, canvas_opt) = {
                let Some(st) = WindowState::<NotesUiTransientState>::get(owner, cx) else {
                    return;
                };
                (
                    st.hovered_link.as_ref().filter(|hl| hl.body_key == key_hover).cloned(),
                    st.canvas_bounds.get(&key_hover).copied(),
                )
            };
            let (Some(hl), Some(canvas)) = (hl_opt, canvas_opt) else {
                return;
            };
            let on_link = get_block_editor_entity(owner, &key_hover, cx)
                .is_some_and(|ed| ed.read(cx).link_at(ev.position).is_some());
            if on_link {
                return;
            }
            let px_x = f32::from(ev.position.x - canvas.origin.x);
            let px_y = f32::from(ev.position.y - canvas.origin.y);
            if !is_pointer_inside_link_action_hover_zone(hl.left, hl.top, px_x, px_y) {
                WindowState::<NotesUiTransientState>::get_mut(owner, cx).hovered_link = None;
                window.refresh();
            }
        });

        // Floating `ExternalLink` hover chip in LivePreview (`InlineMarkdownEditor.tsx:2122-2142`)
        if let Some(hl) = hovered_snap {
            let nid_chip = note_id.clone();
            let dispatch_chip = self.dispatch.clone();
            let target_chip = hl.target.clone();
            let href_chip = hl.href.clone();
            root = root.child(
                div()
                    .id("note-link-action-chip")
                    .debug_selector(|| "note-link-action-chip".into())
                    .role(Role::Button)
                    .aria_label(SharedString::from(format!("Open {}", hl.label)))
                    .absolute()
                    .left(px(hl.left))
                    .top(px(hl.top))
                    .w(px(LINK_ACTION_SIZE))
                    .h(px(LINK_ACTION_SIZE))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(t.border.alpha(0.75))
                    .bg(t.popover)
                    .shadow_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(t.muted_foreground)
                    .hover(move |s| s.bg(t.secondary).text_color(t.foreground))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let dedup = format!("chip:{nid_chip}:{href_chip}");
                        dispatch_note_link_target_cb(
                            owner,
                            target_chip.clone(),
                            &dedup,
                            &dispatch_chip,
                            window,
                            cx,
                        );
                    })
                    .child(Icon::new(IconName::ExternalLink).size(px(14.0))),
            );
        }

        // Floating `@` / `/` Host Picker (`InlineMarkdownEditor.tsx:2143-2192`)
        if let Some((picker, canvas_opt)) = picker_snap {
            let viewport_h = f32::from(window.viewport_size().height);
            let container = canvas_opt.unwrap_or_else(|| {
                Bounds::new(point(px(0.0), px(0.0)), size(px(640.0), px(480.0)))
            });
            let anchor = picker.anchor_bounds.unwrap_or_else(|| {
                Bounds::new(
                    point(container.origin.x + px(32.0), container.origin.y + px(36.0)),
                    size(px(2.0), px(20.0)),
                )
            });
            let pos = resolve_host_picker_popup_position(
                anchor,
                container,
                filtered_hosts.len(),
                viewport_h,
            );
            let popup_w = (f32::from(container.size.width) - 16.0)
                .clamp(220.0, HOST_PICKER_WIDTH);
            let list_h = if filtered_hosts.is_empty() {
                HOST_PICKER_EMPTY_HEIGHT
            } else {
                (filtered_hosts.len() as f32 * HOST_PICKER_ROW_HEIGHT
                    + HOST_PICKER_LIST_VERTICAL_PADDING)
                    .min(HOST_PICKER_LIST_MAX_HEIGHT)
            };
            let header_text = if picker.query.is_empty() {
                "Select host".to_string()
            } else {
                format!("{}{}", picker.trigger, picker.query)
            };

            let mut list = div()
                .id("note-host-picker-list")
                .debug_selector(|| "note-host-picker-list".into())
                .track_scroll(&picker.scroll)
                .w_full()
                .h(px(list_h))
                .overflow_y_scroll()
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(1.0));

            if filtered_hosts.is_empty() {
                list = list.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .text_size(px(12.5))
                        .text_color(t.muted_foreground)
                        .child("No matching hosts"),
                );
            } else {
                for (idx, host) in filtered_hosts.iter().enumerate() {
                    let selected = idx == picker.selected_index;
                    let host_label = get_host_link_label(host);
                    let host_endpoint = if host.username.trim().is_empty() {
                        host.hostname.clone()
                    } else {
                        format!("{}@{}", host.username.trim(), host.hostname)
                    };
                    let host_pick = host.clone();
                    let key_pick = body_key.clone();
                    let row_id = SharedString::from(format!("note-host-picker-item-{idx}"));
                    list = list.child(
                        div()
                            .id(row_id.clone())
                            .debug_selector(move || row_id.to_string())
                            .w_full()
                            .h(px(HOST_PICKER_ROW_HEIGHT - 1.0))
                            .flex_shrink_0()
                            .px(px(8.0))
                            .rounded(px(4.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .when(selected, |el| {
                                el.bg(t.secondary).text_color(t.foreground)
                            })
                            .when(!selected, |el| {
                                el.text_color(t.popover_foreground)
                                    .hover(move |s| s.bg(t.secondary.alpha(0.70)))
                            })
                            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                                w.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                if let Some(block_ed) = get_block_editor_entity(owner, &key_pick, cx) {
                                    accept_host_picker_selection_cb(
                                        owner,
                                        &key_pick,
                                        &host_pick,
                                        &block_ed,
                                        window,
                                        cx,
                                    );
                                }
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(host_label),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.5))
                                    .text_color(t.muted_foreground)
                                    .child(host_endpoint),
                            ),
                    );
                }
            }

            root = root.child(
                div()
                    .id("note-host-picker")
                    .debug_selector(|| "note-host-picker".into())
                    .absolute()
                    .left(px(pos.left))
                    .top(px(pos.top))
                    .w(px(popup_w))
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(t.border.alpha(0.75))
                    .bg(t.popover)
                    .text_color(t.popover_foreground)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(t.border.alpha(0.60))
                            .text_size(px(12.0))
                            .text_color(t.muted_foreground)
                            .child(header_text),
                    )
                    .child(list),
            );
        }

        root
    }
}

pub(super) enum NoteTreeRow<'a> {
    Group { path: String, depth: usize, expanded: bool, has_children: bool },
    NewFolderInput { parent: Option<String>, depth: usize },
    Note(&'a VaultNoteItem, usize),
}

pub(super) fn note_tree_rows<'a>(state: &NotesState, visible: &[&'a VaultNoteItem], query: &str) -> Vec<NoteTreeRow<'a>> {
    use netcatty_domain::models::{ancestor_note_group_paths, clean_note_group_path};
    let mut notes = BTreeMap::<String, Vec<&'a VaultNoteItem>>::new();
    let mut matches = BTreeSet::new();
    for &note in visible {
        let path = clean_note_group_path(&note.group);
        matches.extend(ancestor_note_group_paths(&path));
        notes.entry(path).or_default().push(note);
    }
    let groups = state.all_group_names();
    if !query.is_empty() {
        for path in &groups {
            if path.to_lowercase().contains(query) {
                matches.extend(ancestor_note_group_paths(path));
            }
        }
    }
    let mut children = BTreeMap::<String, Vec<String>>::new();
    for path in groups {
        if !query.is_empty() && !matches.contains(&path) {
            continue;
        }
        let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        children.entry(parent.to_owned()).or_default().push(path);
    }
    let creating_parent = state
        .new_folder_open
        .then(|| state.creating_group_parent.clone().flatten())
        .flatten();
    let creating_at_root = state.new_folder_open && creating_parent.is_none();

    fn append<'a>(
        parent: &str,
        depth: usize,
        state: &NotesState,
        searching: bool,
        creating_parent: Option<&str>,
        children: &BTreeMap<String, Vec<String>>,
        notes: &BTreeMap<String, Vec<&'a VaultNoteItem>>,
        rows: &mut Vec<NoteTreeRow<'a>>,
    ) {
        if !parent.is_empty() && creating_parent == Some(parent) {
            rows.push(NoteTreeRow::NewFolderInput {
                parent: Some(parent.to_owned()),
                depth,
            });
        }
        for path in children.get(parent).into_iter().flatten() {
            let force_expand_for_create =
                creating_parent.is_some_and(|target| netcatty_domain::models::is_note_group_inside(Some(target), path));
            let expanded = searching || force_expand_for_create || state.expanded_groups.contains(path);
            let has_children = children.contains_key(path) || notes.contains_key(path);
            rows.push(NoteTreeRow::Group {
                path: path.clone(),
                depth,
                expanded,
                has_children,
            });
            if expanded {
                append(
                    path,
                    depth + 1,
                    state,
                    searching,
                    creating_parent,
                    children,
                    notes,
                    rows,
                );
            }
        }
        if let Some(items) = notes.get(parent) {
            rows.extend(items.iter().map(|note| NoteTreeRow::Note(note, depth)));
        }
    }
    let mut rows = Vec::new();
    if creating_at_root {
        rows.push(NoteTreeRow::NewFolderInput {
            parent: None,
            depth: 0,
        });
    }
    append(
        "",
        0,
        state,
        !query.is_empty(),
        creating_parent.as_deref(),
        &children,
        &notes,
        &mut rows,
    );
    rows
}

pub enum NotesSurface {
    Vault,
    Sidebar(Option<String>),
}

/// Electron draws the tree's `border-r border-border/60` as the last pixel of the
/// 300px aside and keeps the resize separator absolutely positioned on it
/// (`NotesManager.tsx:1655-1657`), so the workspace starts right after the border.
/// The shared 6px handle would add 5px of layout width; this one takes none.
pub(super) fn render_notes_tree_divider(
    id: &'static str,
    current_value: f32,
    is_dragging: bool,
    border_color: gpui::Hsla,
    primary_color: gpui::Hsla,
) -> impl IntoElement {
    let line_idle = border_color.alpha(0.60);
    let line_hover = border_color.alpha(0.85);
    let line_active = primary_color.alpha(0.85);
    div()
        .relative()
        .w(px(1.0))
        .h_full()
        .flex_shrink_0()
        .ml(px(-1.0))
        .bg(if is_dragging { line_active } else { line_idle })
        .child(
            resize_drag_handle(id, ResizeTarget::NotesSidebar, current_value, 0.0)
                .absolute()
                .left(px(-3.0))
                .w(px(7.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(if is_dragging { 2.0 } else { 1.0 }))
                        .h_full()
                        .bg(if is_dragging { line_active } else { line_idle })
                        .hover(move |s| s.w(px(2.0)).bg(line_hover)),
                ),
        )
}


// Keep the host clipboard intact. A local clipboard item also preserves the
// editor's native undo transaction and replaces only the current selection.
pub(super) fn paste_html(editor: &Entity<BlockEditorState>, cx: &mut App) -> bool {
    let state = editor.read(cx);
    if state.is_readonly() || state.block_kind_at_caret() == Some(BlockKind::CodeBlock) {
        return false;
    }
    let Some(item) = cx.read_from_clipboard() else { return false };
    if item.metadata().is_some() { return false; }
    let Some(raw) = item.text() else { return false };
    if !netcatty_notes_core::looks_like_html(&raw) { return false; }
    let md = netcatty_notes_core::convert_html_to_markdown(&raw);
    // An image rejected by the converter must not be reinserted by native paste.
    // A canonical dimensioned image or fenced example can already equal the input.
    if md.is_empty() { return raw.to_ascii_lowercase().contains("<img"); }
    if md == raw && !raw.to_ascii_lowercase().contains("<img") { return false; }
    let tag = if md.contains('\n') || md.starts_with("#") || md.starts_with("- ") || md.starts_with("> ") {
        "gpui-kit/block-editor/blocks-markdown/v1"
    } else {
        insert_dialog::INLINE_MARKDOWN
    };
    editor.update(cx, |ed, cx| ed.paste(ClipboardItem::new_string_with_metadata(md, tag.to_owned()), false, cx));
    true
}
