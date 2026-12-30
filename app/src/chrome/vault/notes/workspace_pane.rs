use super::*;

// Keep the editable area and its anchored menus on the same horizontal grid.
pub(super) fn workspace_frame(state: &NotesState, sidebar: bool) -> Div {
    let outline = if state.show_outline { NOTES_OUTLINE_WIDTH } else { 0. };
    div().flex_1().min_w_0().h_full()
        .when(!sidebar && state.layout.centered, |el| {
            el.max_w(px(800. + 2. * NOTES_BODY_INSET + outline)).mx_auto()
        })
}

fn header_button(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    selected: bool,
    ui: UiTokens,
    action: NotesAction,
    dispatch: NotesActionCallback,
) -> impl IntoElement {
    div().id(id).debug_selector(move || id.into())
        .role(Role::Button).tab_index(0).aria_label(label)
        .when(!(selected && matches!(action, NotesAction::ToggleModeMenu)), |el| {
            el.tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui))
        })
        .size(px(32.)).flex_shrink_0().rounded(px(6.))
        .flex().items_center().justify_center().cursor_pointer()
        .text_color(ui.muted_foreground)
        .when(selected, |el| el.bg(ui.primary.alpha(0.09)).text_color(ui.primary))
        .hover(move |el| el.bg(ui.secondary).text_color(ui.foreground))
        .on_click(move |_, w, cx| dispatch(action.clone(), w, cx))
        .child(Icon::new(icon).size(px(16.)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_notes_workspace_pane<V: 'static>(
    root: gpui_kit::Stateful<Div>,
    input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    ui: UiTokens,
    state: &NotesState,
    active_note: Option<&VaultNoteItem>,
    host_source: NoteHostSource<'_>,
    sidebar: bool,
    show_tree: bool,
    compact_header: bool,
    sidebar_back_row: Option<AnyElement>,
    share_focus: &FocusHandle,
    markdown_focus: &FocusHandle,
    labels: netcatty_ui::i18n::Messages,
    fg: Hsla,
    muted: Hsla,
    hover_bg: Hsla,
    icon_hover_bg: Hsla,
    on_action: impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> gpui_kit::Stateful<Div> {
    let on_dismiss_notice = on_action.clone();
    let restore_tree = !sidebar && !show_tree;
    // Keep the lower slot even when there is no selected note or scroll handle.
    let mut buttons = Vec::new();
    if restore_tree {
        let dispatch = notes_action_callback(cx, on_action.clone());
        buttons.push(scroll::floating_button(
            "note-tree-toggle", labels.text("notes.layout.showTree"), IconName::ArrowRightFromLine, ui,
            move |w, cx| dispatch(NotesAction::ToggleTree, w, cx),
        ).into_any_element());
    }
    let corner = |buttons: Vec<AnyElement>| div().absolute().right(px(20.)).bottom(px(20.))
        .flex().flex_col_reverse().gap(px(8.)).children(buttons);
    root
        // 2. Right Note Workspace (`NotesManager.tsx:1861-2131`)
        .when(!sidebar || !show_tree, |root| root.child(
            workspace_frame(state, sidebar)
                .flex()
                .flex_col()
                .overflow_hidden()
                .when_some(sidebar_back_row, |col, row| col.child(row))
                .when_some(state.status_notice.as_ref(), |el, msg| {
                    let text = msg.clone();
                    el.child(
                        div()
                            .mx(px(32.0))
                            .mt(px(10.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(tokens.primary.alpha(0.12))
                            .border_1()
                            .border_color(tokens.primary.alpha(0.24))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().text_size(px(12.0)).text_color(fg).child(text))
                            .child(
                                div()
                                    .id("notes-dismiss-notice")
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_dismiss_notice(v, NotesAction::DismissNotice, w, cx);
                                    }))
                                    .child(Icon::new(IconName::X).size(px(12.0))),
                            ),
                    )
                })
                .when_some(active_note, |this, note| {
                    let note_id_del = note.id.clone();
                    let note_id_tag = note.id.clone();
                    let note_id_fmt = note.id.clone();
                    let dispatch = notes_action_callback(cx, on_action.clone());
                    let on_del = on_action.clone();
                    let on_add_tag = on_action.clone();

                    let active_mode = if !state.preview_mode {
                        NoteEditorMode::Source
                    } else if state.editor_mode == NoteEditorMode::Reading {
                        NoteEditorMode::Reading
                    } else {
                        NoteEditorMode::LivePreview
                    };

                    let mode_tag = match active_mode {
                        NoteEditorMode::LivePreview => "live",
                        NoteEditorMode::Source => "src",
                        NoteEditorMode::Reading => "read",
                    };
                    let title_key = format!("{NOTES_TITLE_PREFIX}{}.{}.{}", note.id, state.editor_rev, state.title_rev);
                    let body_key =
                        format!("{NOTES_BODY_PREFIX}{}.{}.{mode_tag}", note.id, state.editor_rev);
                    // Parsing a document on every repaint makes scrolling long notes costly.
                    // The terminal overlay never shares the full Vault outline pane.
                    let show_outline = !sidebar && state.show_outline;
                    let headings = if show_outline {
                        let body = live_input_value(input_owner, &body_key, &note.markdown, cx);
                        let cache = &mut WindowState::<NotesUiTransientState>::get_mut(input_owner, cx).outline;
                        if cache.as_ref().is_some_and(|(previous, _)| previous != &body) {
                            *cache = None;
                        }
                        cache.get_or_insert_with(|| {
                            let headings = extract_note_headings(&body);
                            (body, headings.into())
                        }).1.clone()
                    } else {
                        WindowState::<NotesUiTransientState>::get_mut(input_owner, cx).outline = None;
                        Default::default()
                    };

                    let metadata_chip = || div()
                        .h(px(20.))
                        .px(px(if compact_header { 5. } else { 8. }))
                        .rounded(px(6.))
                        .bg(fg.alpha(if ui.is_dark { 0.08 } else { 0.045 }))
                        .flex().items_center().gap(px(4.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg);
                    let nid_title = note.id.clone();
                    let on_title_change = view_text_callback(cx, on_action.clone(), move |val| {
                        NotesAction::UpdateNoteTitle(nid_title.clone(), val)
                    });
                    let nid_body = note.id.clone();
                    let on_body_change = view_text_callback(cx, on_action.clone(), move |val| {
                        NotesAction::UpdateNoteMarkdown(nid_body.clone(), val)
                    });

                    let scroll = scroll::DocumentScroll::for_body(input_owner, &body_key, active_mode, cx);
                    let distance = scroll.as_ref().map(|s| s.distance(cx)).unwrap_or_default();
                    let effect = if sidebar {
                        scroll::HeaderEffect::VISIBLE
                    } else {
                        let now = cx.background_executor().now();
                        let reduced = cx.reduce_motion();
                        let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                        st.header_motion.frame(&body_key, distance, st.header_height, active_mode, now, reduced)
                    };
                    let header = div().flex().flex_col().flex_shrink_0().relative()
                        .id("note-header")
                        .debug_selector(|| "note-header".into())
                        .mb(-effect.overlap)
                        .opacity(effect.opacity)
                        .when(effect.opacity == 0., |el| el.invisible())
                        .when(!sidebar, |el| el.child(
                            canvas(move |bounds, w, cx| {
                                let compact = bounds.size.width < px(560.);
                                let st = WindowState::<NotesUiTransientState>::get_mut(input_owner, cx);
                                if st.compact_header != compact || st.header_height != bounds.size.height {
                                    st.compact_header = compact;
                                    st.header_height = bounds.size.height;
                                    w.on_next_frame(|w, _| w.refresh());
                                }
                            }, |_, _, _, _| {}).absolute().inset_0()
                        ))
                        // Keep all document actions the same size in every editor mode.
                        .child(
                            div()
                                .min_h(px(54.0))
                                .flex_shrink_0()
                                .relative()
                                .pl(px(if sidebar { 16. } else { NOTES_BODY_INSET }))
                                .pr(px(if sidebar { 16. } else if compact_header { 12. } else { NOTES_BODY_INSET }))
                                .pt(px(if sidebar { 20.0 } else { 24.0 }))
                                .pb(px(4.0))
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(if compact_header { 2. } else if sidebar { 8. } else { 4. }))
                                .child(
                                    div()
                                        .id("note-title-input-wrap")
                                        .when(sidebar, |el| el.capture_action(preserve_live_selection(title_key.clone())))
                                        .when(!sidebar, |el| el.mr(px(if compact_header { 10. } else { 16. })))
                                        .debug_selector(|| "note-title-input-wrap".into())
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            VaultBorderlessTitleInput::new(
                                                title_key,
                                                note.title.clone(),
                                                labels.text("notes.title.placeholder"),
                                                &ui,
                                            )
                                            .compact(sidebar)
                                            // Reading mode locks only Markdown, as in NoteTitleInput.
                                            .readonly(false)
                                            .on_change(on_title_change),
                                        ),
                                )
                                .when(!sidebar, |row| {
                                    let centered = state.layout.centered;
                                    row.child(header_button(
                                        "note-width-toggle",
                                        labels.text(if centered { "notes.layout.fullWidth" } else { "notes.layout.center" }),
                                        if centered { IconName::UnfoldHorizontal } else { IconName::FoldHorizontal },
                                        centered, ui, NotesAction::ToggleWidth, dispatch.clone(),
                                    ))
                                })
                                .child(header_button(
                                    "note-toggle-preview", active_mode.localized_label(labels),
                                    active_mode.icon(), state.mode_menu_open, ui,
                                    NotesAction::ToggleModeMenu, dispatch.clone(),
                                ))
                                .when(!sidebar, |row| row.child(header_button(
                                    "note-outline-toggle", labels.text("notes.outline.title"),
                                    IconName::ListTree, state.show_outline, ui,
                                    NotesAction::ToggleOutline, dispatch,
                                )))
                                // Export / Share menu trigger (`Share2`)
                                .child(
                                    note_share_button(&share_focus, &markdown_focus, muted, fg,
                                        icon_hover_bg, ui, state.export_menu_open, on_action.clone(), cx),
                                )
                                // Delete Note (`Trash`)
                                .when(!sidebar, |row| row.child(
                                    div()
                                        .id("note-delete-btn")
                                        .role(Role::Button)
                                        .aria_label(labels.text("common.delete"))
                                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(labels.text("common.delete"), ui))
                                        .w(px(32.0))
                                        .h(px(32.0))
                                        .flex_shrink_0()
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_color(muted)
                                        .hover({
                                            let dest = tokens.destructive;
                                            move |s| s.bg(dest.alpha(0.10)).text_color(dest)
                                        })
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            on_del(
                                                v,
                                                NotesAction::RequestDelete(NoteDeleteTarget::Note(note_id_del.clone())),
                                                w,
                                                cx,
                                            );
                                        }))
                                        .child(Icon::new(IconName::Trash).size(px(15.0))),
                                )),
                        )
                        // Metadata Pills Row: Folder, Tags, + Add tag (`NotesManager.tsx:1939-2016`)
                        .when(!sidebar, |row| row.child(
                            div()
                                .flex_shrink_0()
                                .px(px(NOTES_BODY_INSET))
                                .pt(px(2.0))
                                .pb(px(8.0))
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(if compact_header { 5. } else { 8. }))
                                .when(!note.group.is_empty(), |row| {
                                    row.child(
                                        metadata_chip()
                                            .child(
                                                Icon::new(IconName::Folder)
                                                    .size(px(12.0))
                                                    .text_color(muted),
                                            )
                                            .child(note.group.clone()),
                                    )
                                })
                                // Tags
                                .children(note.tags.iter().map(|tag| {
                                    let nid = note.id.clone();
                                    let tag_c = tag.clone();
                                    let cb_rm = on_action.clone();
                                    let remove_id = format!("note-rm-tag-{}-{tag}", note.id);
                                    metadata_chip()
                                        .child(
                                            Icon::new(IconName::Hash)
                                                .size(px(11.0))
                                                .text_color(muted),
                                        )
                                        .child(tag.clone())
                                        .child(
                                            div()
                                                .id(SharedString::from(remove_id.clone()))
                                                .debug_selector(move || remove_id.clone())
                                                .role(Role::Button)
                                                .aria_label(labels.text("notes.tag.remove"))
                                                .focusable().tab_index(0)
                                                .w(px(14.0))
                                                .h(px(14.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_color(muted)
                                                .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                                .on_click(cx.listener(move |v, _, w, cx| {
                                                    cb_rm(
                                                        v,
                                                        NotesAction::RemoveTag(
                                                            nid.clone(),
                                                            tag_c.clone(),
                                                        ),
                                                        w,
                                                        cx,
                                                    );
                                                }))
                                                .child(Icon::new(IconName::X).size(px(9.5))),
                                        )
                                }))
                                // `+ Add tag` pill or live inline NcInput
                                .child(if state.add_tag_open {
                                    NoteTagInput {
                                        note_id: note_id_tag,
                                        revision: state.tag_rev,
                                        ui,
                                        dispatch: notes_action_callback(cx, on_action.clone()),
                                    }.into_any_element()
                                } else {
                                    div()
                                        .id("note-add-tag-pill")
                                        .debug_selector(|| "note-add-tag-pill".into())
                                        .role(Role::Button)
                                        .aria_label(labels.text("notes.tag.add"))
                                        .focusable().tab_index(0)
                                        .h(px(20.0))
                                        .px(px(if compact_header { 5. } else { 8. }))
                                        .rounded(px(6.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted)
                                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            UiInputRegistry::remove_prefix(w.window_handle().window_id(), NOTES_TAG_PREFIX, cx);
                                            on_add_tag(v, NotesAction::ToggleAddTagInput, w, cx);
                                        }))
                                        .child(Icon::new(IconName::Plus).size(px(if compact_header { 14. } else { 11. })))
                                        .when(compact_header, |el| el.tooltip(netcatty_ui::controls::nc_tooltip_builder(
                                            labels.text("notes.tag.add"), ui,
                                        )))
                                        .when(!compact_header, |el| el.child(labels.text("notes.tag.add")))
                                        .into_any_element()
                                }),
                        ));
                    this.child(header)
                        // Official NoteToolbar formatting strip (`NoteToolbar.tsx:71-91, 450-478`)
                        .when(active_mode.show_format_toolbar(), |el| {
                            el.child(render_note_format_toolbar(
                                tokens,
                                state,
                                &note_id_fmt,
                                &body_key,
                                active_mode,
                                on_action.clone(),
                                cx,
                            ))
                        })
                        // Main Document + Optional Right Table of Contents Outline
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .overflow_hidden()
                                // Document Canvas:
                                // Live Preview and Reading share the Notes block renderer.
                                .child({
                                    let dispatch_canvas = notes_action_callback(cx, on_action.clone());
                                    let family = font_menu::editor_family(state.code_font_family.as_deref(), active_mode, cx);
                                    let hosts = || host_source.resolve(state,
                                        WindowState::<NotesUiTransientState>::get(input_owner, cx)
                                            .map(|st| &st.active_hosts));
                                    let document = match active_mode {
                                        NoteEditorMode::LivePreview | NoteEditorMode::Reading => NotesMarkdownCanvas {
                                            input_owner,
                                            body_key: body_key.clone(),
                                            note_id: note.id.clone(),
                                            initial_markdown: note.markdown.clone(),
                                            mode: active_mode,
                                            scroll_inset: effect.overlap,
                                            reserve_corner: restore_tree,
                                            tokens: ui,
                                            font_size_px: state.editor_font_size_px,
                                            code_font_size_px: state.code_font_size_px,
                                            code_font_family: family,
                                            hosts: hosts(),
                                            on_body_change: on_body_change.clone(),
                                            dispatch: dispatch_canvas,
                                        }
                                        .into_any_element(),
                                        NoteEditorMode::Source => div()
                                            .map(|el| source_input(el, body_key.clone(), cx))
                                            .id("note-source-canvas").debug_selector(|| "note-source-canvas".into())
                                            // Source has no trailing scroll space. Keep its scrollbar clear too.
                                            .when(restore_tree, |el| el.pr(px(64.)))
                                            .flex_1()
                                            .min_h_0()
                                            .min_w_0()
                                            .h_full()
                                            .flex()
                                            .flex_col()
                                            .overflow_hidden()
                                            .child(
                                                VaultLiveCodeEditor::new(
                                                    body_key.clone(),
                                                    note.markdown.clone(),
                                                    labels.text("notes.editor.placeholder"),
                                                    "plaintext",
                                                    &ui,
                                                )
                                                .line_numbers(true)
                                                .bordered(false)
                                                .font_size(state.code_font_size_px)
                                                .font_family(family)
                                                .on_change(on_body_change),
                                            )
                                            .into_any_element(),
                                    };
                                    if let Some(s) = scroll.as_ref().filter(|_| !sidebar && distance > px(0.)) {
                                        buttons.push(s.button(ui, labels.text("notes.backToTop")).into_any_element());
                                    }
                                    div().relative().flex_1().min_h_0().min_w_0().h_full().flex().flex_col()
                                        .child(document)
                                        // Use the workspace margin unless the outline owns it.
                                        .when(show_outline && !buttons.is_empty(), |el| el.child(corner(std::mem::take(&mut buttons))))
                                        // A resize or caret reveal can change the offset during layout.
                                        .when_some(scroll.filter(|_| !sidebar), |el, s| el.child(canvas(move |_, w, cx| {
                                            if s.distance(cx) != distance {
                                                w.on_next_frame(|w, _| w.refresh());
                                            } else if effect.animating {
                                                w.request_animation_frame();
                                            }
                                        }, |_, _, _, _| {}).absolute().inset_0()))
                                })
                                // Optional Right Outline (`NoteOutline.tsx`)
                                .when(show_outline, |body| {
                                    let on_close_outline = on_action.clone();
                                    let messages = netcatty_ui::i18n::Messages::current(cx);
                                    let outline_title = messages.text("notes.outline.title");
                                    let outline_empty = messages.text("notes.outline.empty");
                                    let outline_empty_hint = messages.text("notes.outline.emptyHint");
                                    let min_level = headings
                                        .iter()
                                        .map(|h| h.level)
                                        .min()
                                        .unwrap_or(1);
                                    let mut occ_counts: HashMap<(u8, String), usize> = HashMap::new();
                                    let heading_entries: Vec<(usize, NoteHeadingItem, usize)> = headings
                                        .iter()
                                        .enumerate()
                                        .map(|(idx, h)| {
                                            let count = occ_counts
                                                .entry((h.level, h.text.clone()))
                                                .or_insert(0);
                                            let occ = *count;
                                            *count += 1;
                                            (idx, h.clone(), occ)
                                        })
                                        .collect();
                                    body.child(
                                        div()
                                            .w(px(NOTES_OUTLINE_WIDTH))
                                            .h_full()
                                            .flex_shrink_0()
                                            .debug_selector(|| "note-outline".into())
                                            .bg(tokens.background)
                                            .flex()
                                            .flex_col()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .px(px(14.0))
                                                    .pt(px(12.0))
                                                    .pb(px(8.0))
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .child(
                                                                Icon::new(IconName::ListTree)
                                                                    .size(px(14.))
                                                                    .text_color(muted),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(12.0))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(fg)
                                                                    .child(outline_title),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.0))
                                                                    .text_color(muted.alpha(0.70))
                                                                    .child(format!(
                                                                        "{}",
                                                                        headings.len()
                                                                    )),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("note-outline-close")
                                                        .debug_selector(|| "note-outline-close".into())
                                                        .role(Role::Button).tab_index(0)
                                                        .aria_label(messages.text("common.close"))
                                                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(messages.text("common.close"), ui))
                                                            .w(px(22.0))
                                                            .h(px(22.0))
                                                            .rounded(px(6.))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .text_color(muted)
                                                            .hover(move |s| {
                                                                s.bg(hover_bg).text_color(fg)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |v, _, w, cx| {
                                                                    on_close_outline(
                                                                        v,
                                                                        NotesAction::ToggleOutline,
                                                                        w,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::X)
                                                                    .size(px(14.)),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("note-outline-scroll")
                                                    .flex_1()
                                                    .min_h_0()
                                                    .overflow_y_scroll()
                                                    .px(px(8.0))
                                                    .pb(px(12.0))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .when(heading_entries.is_empty(), |col| {
                                                        col.child(
                                                            div()
                                                                .px(px(12.))
                                                                .py(px(32.))
                                                                .flex()
                                                                .flex_col()
                                                                .items_center()
                                                                .gap(px(4.0))
                                                                .text_center()
                                                                .child(
                                                                    div()
                                                                        .text_size(px(12.0))
                                                                        .text_color(muted)
                                                                        .child(outline_empty),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(11.0))
                                                                        .text_color(muted.alpha(0.70))
                                                                        .child(outline_empty_hint),
                                                                ),
                                                        )
                                                    })
                                                    .children(heading_entries.into_iter().map(|(idx, h, occ)| {
                                                        let indent = (h
                                                            .level
                                                            .saturating_sub(min_level)
                                                            .min(4)
                                                            as f32)
                                                            * 12.0
                                                            + 10.0;
                                                        let is_active = state.active_heading_id.as_deref()
                                                            == Some(h.id.as_str());
                                                        let item_id = SharedString::from(format!(
                                                            "note-outline-item-{idx}"
                                                        ));
                                                        let selector = item_id.clone();
                                                        let cb_outline = on_action.clone();
                                                        let bkey = body_key.clone();
                                                        let hid = h.id.clone();
                                                        let htext = h.text.clone();
                                                        let tooltip = htext.clone();
                                                        let hlevel = h.level;
                                                        let hline = h.line;
                                                        let active_bg = tokens.secondary.alpha(0.60);
                                                        let inactive_hover = tokens.secondary.alpha(0.40);
                                                        div()
                                                            .id(item_id)
                                                            .debug_selector(move || selector.to_string())
                                                            .w_full()
                                                            .pl(px(indent))
                                                            .pr(px(8.0))
                                                            .py(px(6.))
                                                            .line_height(px(20.))
                                                            .flex_shrink_0()
                                                            .role(Role::Button).tab_index(0)
                                                            .aria_label(htext.clone())
                                                            .tooltip(move |w, cx| {
                                                                let text = tooltip.clone();
                                                                gpui_kit::component::tooltip::Tooltip::element(move |window, _| {
                                                                    netcatty_ui::controls::tooltip_content(window)
                                                                        .child(div().max_w(px(320.)).child(text.clone()))
                                                                }).build(w, cx)
                                                            })
                                                            .rounded(px(6.))
                                                            .text_size(px(12.0))
                                                            .cursor_pointer()
                                                            .when(is_active, |el| {
                                                                el.bg(active_bg)
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(fg)
                                                            })
                                                            .when(!is_active, |el| {
                                                                el.text_color(muted).hover(move |s| {
                                                                    s.bg(inactive_hover).text_color(fg)
                                                                })
                                                            })
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .text_ellipsis()
                                                            .on_click(cx.listener(move |v, _, w, cx| {
                                                                cb_outline(
                                                                    v,
                                                                    NotesAction::SelectOutlineHeading {
                                                                        id: hid.clone(),
                                                                        level: hlevel,
                                                                        text: htext.clone(),
                                                                        line: hline,
                                                                        occurrence: occ,
                                                                    },
                                                                    w,
                                                                    cx,
                                                                );
                                                                scroll_note_editor_to_heading(
                                                                    input_owner,
                                                                    &bkey,
                                                                    active_mode,
                                                                    hlevel,
                                                                    &htext,
                                                                    hline,
                                                                    occ,
                                                                    w,
                                                                    cx,
                                                                );
                                                            }))
                                                            .child(h.text)
                                                    })),
                                            ),
                                    )
                                }),
                        )
                })
                // Empty state when no notes exist
                .when(active_note.is_none(), |this| {
                    let on_create = on_action.clone();
                    this.child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(64.0))
                                    .h(px(64.0))
                                    .rounded(px(16.0))
                                    .bg(tokens.secondary.alpha(0.80))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Pencil)
                                            .size(px(28.0))
                                            .text_color(muted.alpha(0.70)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(labels.text("notes.empty.title")),
                            )
                            .child(
                                div()
                                    .max_w(px(340.0))
                                    .text_center()
                                    .text_size(px(13.0))
                                    .text_color(muted)
                                    .child(labels.text("notes.empty.desc")),
                            )
                            .child(
                                div()
                                    .id("notes-empty-create")
                                    .debug_selector(|| "notes-empty-create".into())
                                    .mt(px(4.0))
                                    .h(px(34.0))
                                    .px(px(14.0))
                                    .rounded(px(8.0))
                                    .bg(tokens.primary)
                                    .text_color(tokens.primary_foreground)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_create(v, NotesAction::CreateNote, w, cx);
                                    }))
                                    .child(Icon::new(IconName::Plus).size(px(14.0)))
                                    .child(labels.text("notes.action.newNote")),
                            ),
                    )
                }),
        ))
        .when(!buttons.is_empty(), |root| root.child(corner(buttons)))
}

// NoteSourceEditor replaces the active selection with two spaces even for Shift+Tab.
// Scope this override to the Markdown source body, leaving the other code editors alone.
fn source_input(el: Div, key: String, cx: &mut App) -> Div {
    use gpui_kit::base::input::{Undo, Redo};
    struct SourceBindings;
    impl Global for SourceBindings {}
    if !cx.has_global::<SourceBindings>() {
        let context = Some("NoteSource > Input");
        cx.bind_keys([
            KeyBinding::new("ctrl-z", Undo, context),
            KeyBinding::new("ctrl-shift-z", Redo, context),
            KeyBinding::new("ctrl-y", Redo, context),
            KeyBinding::new("ctrl-shift-y", Redo, context),
        ]);
        cx.set_global(SourceBindings);
    }
    let undo_key = key.clone();
    let redo_key = key.clone();
    use gpui_kit::base::input::{IndentInline, OutdentInline};
    let insert = move |window: &mut Window, cx: &mut App| {
        let Some(editor) = get_code_editor_entity(window.window_handle().window_id(), &key, cx) else {
            return;
        };
        if editor.focus_handle(cx).is_focused(window) {
            cx.stop_propagation();
            editor.update(cx, |ed, cx| ed.replace("  ", window, cx));
        }
    };
    let tab = insert.clone();
    el.key_context("NoteSource")
        .capture_action(move |_: &Undo, w, cx| observe_source_history(&undo_key, true, w, cx))
        .capture_action(move |_: &Redo, w, cx| observe_source_history(&redo_key, false, w, cx))
        .capture_action(move |_: &IndentInline, w, cx| tab(w, cx))
        .capture_action(move |_: &OutdentInline, w, cx| insert(w, cx))
}

// Native transactions remember the caret at the end of a replacement. Source
// mode instead restores the selection as it was when Undo or Redo was invoked.
// Keep only the cursor metadata and shared rope snapshots. Native history still
// owns the edits, composition grouping and invalidation of the redo branch.
type SourceSnapshot = (gpui_kit::base::input::Rope, std::ops::Range<usize>);

#[derive(Default)]
pub(super) struct SourceSelectionHistory {
    editor: Option<EntityId>,
    undo: Vec<SourceSnapshot>,
    redo: Vec<SourceSnapshot>,
}

fn observe_source_history(key: &str, undo: bool, window: &mut Window, cx: &mut App) {
    let owner = window.window_handle().window_id();
    let Some(editor) = get_code_editor_entity(owner, key, cx) else { return };
    if !editor.focus_handle(cx).is_focused(window) {
        return;
    }
    let before = (editor.read(cx).text().clone(), editor.read(cx).selected_range());
    window.defer(cx, move |_, cx| {
        let after = editor.read(cx).text().clone();
        if after == before.0 {
            return;
        }
        let restore = {
            let history = &mut WindowState::<NotesUiTransientState>::get_mut(owner, cx).source_selection;
            if history.editor != Some(editor.entity_id()) {
                *history = SourceSelectionHistory { editor: Some(editor.entity_id()), ..Default::default() };
            }
            let (from, to) = if undo {
                (&mut history.undo, &mut history.redo)
            } else {
                (&mut history.redo, &mut history.undo)
            };
            let restore = match from.pop() {
                Some((text, selection)) if text == after => Some(selection),
                Some(_) => {
                    // A new edit invalidated the native redo branch.
                    from.clear();
                    to.clear();
                    None
                }
                None => None,
            };
            to.push(before);
            // Match the source editor's per-stack budget in JavaScript code units.
            let mut units = to.iter().map(|(text, _)| text.len_utf16()).sum::<usize>();
            while to.len() > 1 && (to.len() > 200 || units > 8_000_000) {
                units -= to.remove(0).0.len_utf16();
            }
            restore
        };
        if let Some(selection) = restore {
            editor.update(cx, |state, cx| state.set_selected_range(selection, cx));
        }
    });
}

#[derive(IntoElement)]
struct NoteTagInput {
    note_id: String,
    revision: u64,
    ui: UiTokens,
    dispatch: NotesActionCallback,
}

impl RenderOnce for NoteTagInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let owner = window.window_handle().window_id();
        let key = format!("{NOTES_TAG_PREFIX}{}.{}", self.note_id, self.revision);
        let mounted = UiInputRegistry::contains(owner, &key, cx);
        let placeholder = netcatty_ui::i18n::Messages::current(cx).text("notes.tag.placeholder");
        let field = UiInputRegistry::ensure(&key, "", placeholder, window, cx);
        if !mounted {
            let dispatch = self.dispatch.clone();
            let id = self.note_id;
            let input_key = key.clone();
            window.subscribe(&field, cx, move |input, event: &InputEvent, window, cx| {
                let value = match event {
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        let value = input.read(cx).value().to_string();
                        if state::trim_note_field(&value).is_empty() { return; }
                        value
                    }
                    InputEvent::Blur => input.read(cx).value().to_string(),
                    _ => return,
                };
                // Enter and Escape unmount the input before the trailing blur.
                if !UiInputRegistry::contains(owner, &input_key, cx) { return; }
                UiInputRegistry::remove_inputs(owner, [input_key.clone()], cx);
                dispatch(NotesAction::AddTag(id.clone(), value), window, cx);
            }).detach();
            field.update(cx, |input, cx| input.focus(window, cx));
        }
        let dispatch = self.dispatch;
        let editing = field.clone();
        div()
            .id("note-add-tag-inline")
            .debug_selector(|| "note-add-tag-inline".into())
            .flex().items_center().gap(px(4.)).h(px(20.)).px(px(6.))
            .rounded(px(6.)).border_1().border_color(self.ui.primary.alpha(0.6))
            .bg(self.ui.background).text_size(px(11.))
            .capture_action(submit_inline_text(&field, false))
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" && !editing.read(cx).is_composing() {
                    window.prevent_default();
                    cx.stop_propagation();
                    UiInputRegistry::remove_inputs(owner, [key.clone()], cx);
                    dispatch(NotesAction::ToggleAddTagInput, window, cx);
                }
            })
            .child(Icon::new(IconName::Hash).size(px(12.)).text_color(self.ui.muted_foreground))
            .child(div().w(px(80.)).min_w_0().child(Input::new(&field).appearance(false)))
    }
}
