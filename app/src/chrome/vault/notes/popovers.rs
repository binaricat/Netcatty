use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn append_notes_popovers<V: 'static>(
    root: gpui_kit::Stateful<Div>,
    group_trigger: netcatty_ui::overlay::MenuTriggerBounds,
    tokens: &NetcattyTokens,
    ui: UiTokens,
    state: &NotesState,
    active_note: Option<&VaultNoteItem>,
    sidebar: bool,
    show_tree: bool,
    compact_header: bool,
    notes_sidebar_w: f32,
    any_popover_open: bool,
    markdown_focus: FocusHandle,
    copy_item_focus: FocusHandle,
    zip_focus: FocusHandle,
    return_focus: FocusHandle,
    labels: netcatty_ui::i18n::Messages,
    fg: Hsla,
    muted: Hsla,
    border: Hsla,
    hover_bg: Hsla,
    on_action: impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> gpui_kit::Stateful<Div> {
    let root = root
        // Shared outside-click dismiss backdrop for all 5 floating popovers (`Z_POPOVER`)
        .when(any_popover_open, |this| {
            let weak_dismiss = cx.entity().downgrade();
            let cb_dismiss = on_action.clone();
            this.child(render_popover_dismiss_backdrop(
                "notes-popover-backdrop",
                move |window, cx| {
                    if let Some(view) = weak_dismiss.upgrade() {
                        let cb = cb_dismiss.clone();
                        view.update(cx, |v, cx| {
                            cb(v, NotesAction::ClosePopovers, window, cx);
                        });
                    }
                },
            ))
        })
        .when_some(state.insert_dialog.as_ref(), |this, dialog| {
            this.child(dialog.render(ui, labels, notes_action_callback(cx, on_action.clone())))
        });

    let menus = workspace_frame(state, sidebar).relative()
        // Floating Mode Dropdown (`NoteModeDropdown`)
        .when(state.mode_menu_open, |this| {
            let modes = [NoteEditorMode::LivePreview, NoteEditorMode::Source, NoteEditorMode::Reading];
            let items: Vec<AnyElement> = modes
                .into_iter()
                .map(|mode| {
                    let active = state.editor_mode == mode;
                    let cb = on_action.clone();
                    div()
                        .id(SharedString::from(format!("note-mode-opt-{}", mode.label())))
                        .debug_selector(move || format!("note-mode-opt-{}", mode.label()))
                        .h(px(36.0))
                        .px(px(8.0))
                        .rounded(px(RADIUS_SM))
                        .flex().flex_row().items_center().gap(px(8.0))
                        .cursor_pointer()
                        .text_size(px(14.0))
                        .when(active, |el| el.bg(ui.primary.alpha(0.09)).text_color(fg))
                        .when(!active, |el| el.text_color(fg).hover(move |s| s.bg(hover_bg)))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            cb(v, NotesAction::SetEditorMode(mode), w, cx);
                        }))
                        .child(Icon::new(mode.icon()).size(px(15.)).text_color(if active { ui.primary } else { muted }))
                        .child(mode.localized_label(labels))
                        .when(active, |el| el.child(div().ml_auto().child(
                            Icon::new(IconName::Check).size(px(14.)).text_color(ui.primary)
                        )))
                        .into_any_element()
                })
                .collect();

            this.child(
                div()
                    .absolute()
                    // Sidebar has a 32px Back row above the title and only Share after Mode.
                    .top(px(if sidebar { 88.0 } else { 60.0 }))
                    .right(px(if sidebar { 56. } else if compact_header { 114. } else { 140. }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        NcPopover::new("note-mode-dropdown", &ui)
                            .width(168.0)
                            .p(4.0)
                            .children(items),
                    ),
            )
        })
        // Floating Export / Share Dropdown (`NoteExportMenu.tsx`, deferred z-order via `NcPopover`)
        .when(state.export_menu_open && !state.notes.is_empty(), |this| {
            let active_id = active_note.map(|n| n.id.clone());
            let mut choices = Vec::new();
            if let Some(id) = &active_id {
                choices.push((markdown_focus.clone(), NotesAction::ExportSingleNote(id.clone())));
                choices.push((copy_item_focus.clone(), NotesAction::CopyMarkdown(id.clone())));
            }
            choices.push((zip_focus.clone(), NotesAction::ExportNotes));
            let key_trigger = return_focus.clone();
            let on_menu_key = on_action.clone();
            let single_focus = return_focus.clone();
            let copy_focus = return_focus.clone();
            let on_exp_single = on_action.clone();
            let on_copy_md = on_action.clone();
            let on_exp_zip = on_action.clone();
            let mut items = div().w_full().flex().flex_col().py(px(6.0));
            if let Some(nid) = active_id {
                let nid_copy = nid.clone();
                items = items
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(4.0))
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(labels.text("notes.export.currentNote").to_uppercase()),
                    )
                    .child(
                        div()
                            .id("note-menu-export-md").debug_selector(|| "note-menu-export-md".into())
                            .key_context(NOTE_EXPORT_KEYS)
                            .track_focus(&markdown_focus)
                            .role(Role::MenuItem)
                            .aria_label(labels.text("notes.export.exportMarkdown"))
                            .h(px(32.0))
                            .px(px(12.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .text_size(px(14.0))
                            .text_color(fg)
                            .hover(move |s| s.bg(ui.muted))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                w.focus(&single_focus, cx);
                                on_exp_single(
                                    v,
                                    NotesAction::ExportSingleNote(nid.clone()),
                                    w,
                                    cx,
                                );
                            }))
                            .child(
                                Icon::new(IconName::FileText)
                                    .size(px(14.0))
                                    .text_color(tokens.primary),
                            )
                            .child(labels.text("notes.export.exportMarkdown")),
                    )
                    .child(
                        div()
                            .id("note-menu-copy-md")
                            .key_context(NOTE_EXPORT_KEYS)
                            .track_focus(&copy_item_focus)
                            .role(Role::MenuItem)
                            .aria_label(labels.text("notes.export.copyMarkdown"))
                            .h(px(32.0))
                            .px(px(12.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .text_size(px(14.0))
                            .text_color(fg)
                            .hover(move |s| s.bg(ui.muted))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                w.focus(&copy_focus, cx);
                                on_copy_md(
                                    v,
                                    NotesAction::CopyMarkdown(nid_copy.clone()),
                                    w,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::Copy).size(px(14.0)).text_color(muted))
                            .child(labels.text("notes.export.copyMarkdown")),
                    )
                    .child(div().my(px(4.0)).h(px(1.0)).bg(border));
            }
            items = items
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(4.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(labels.text("notes.export.allNotes").to_uppercase()),
                )
                .child(
                    div()
                        .id("note-menu-export-zip")
                        .key_context(NOTE_EXPORT_KEYS)
                        .track_focus(&zip_focus)
                        .role(Role::MenuItem)
                        .aria_label(labels.text("notes.export.exportAllZip"))
                        .h(px(32.0))
                        .px(px(12.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .text_size(px(14.0))
                        .text_color(fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.muted))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            w.focus(&return_focus, cx);
                            on_exp_zip(v, NotesAction::ExportNotes, w, cx);
                        }))
                        .child(
                            Icon::new(IconName::FileText)
                                .size(px(14.0))
                                .text_color(rgb(EMERALD_500)),
                        )
                        .child(labels.text("notes.export.exportAllZip")),
                );

            this.child(
                div()
                    .absolute()
                    .top(px(if sidebar && !show_tree { 88.0 } else if sidebar { 38.0 } else { 56.0 }))
                    .right(px(if sidebar && !show_tree { 16.0 } else if sidebar { 6. } else if compact_header { 46. } else { 68. }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                        let current = choices.iter().position(|(handle, _)| handle.is_focused(w)).unwrap_or(0);
                        let n = choices.len();
                        match ev.keystroke.key.as_str() {
                            "up" => w.focus(&choices[(current + n - 1) % n].0, cx),
                            "down" => w.focus(&choices[(current + 1) % n].0, cx),
                            "home" => w.focus(&choices[0].0, cx),
                            "end" => w.focus(&choices[n - 1].0, cx),
                            "enter" | "space" => {
                                w.focus(&key_trigger, cx);
                                on_menu_key(v, choices[current].1.clone(), w, cx);
                            }
                            "escape" => {
                                w.focus(&key_trigger, cx);
                                on_menu_key(v, NotesAction::ClosePopovers, w, cx);
                            }
                            "tab" => {
                                w.focus(&key_trigger, cx);
                                on_menu_key(v, NotesAction::ClosePopovers, w, cx);
                                if ev.keystroke.modifiers.shift { w.focus_prev(cx); } else { w.focus_next(cx); }
                            }
                            _ => return,
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    }))
                    .child(NcPopover::new("note-export-dropdown", &ui).width(224.0).p(0.0).child(items)),
            )
        })
        // Floating Heading Level Popover (`NoteToolbar.tsx:419-448`, deferred z-order)
        .when(state.heading_menu_open, |this| {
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
            let active_id = active_note.map(|n| n.id.clone()).unwrap_or_default();
            let b_key = format!("{NOTES_BODY_PREFIX}{active_id}.{}.{mode_tag}", state.editor_rev);
            let headings_list = [
                ("h1", labels.text("notes.toolbar.h1"), 18.0_f32, MarkdownAction::H1),
                ("h2", labels.text("notes.toolbar.h2"), 16.0_f32, MarkdownAction::H2),
                ("h3", labels.text("notes.toolbar.h3"), 14.5_f32, MarkdownAction::H3),
                ("h4", labels.text("notes.toolbar.h4"), 13.0_f32, MarkdownAction::H4),
            ];
            let items: Vec<AnyElement> = headings_list
                .into_iter()
                .map(|(id, label, sz, action)| {
                    let nid = active_id.clone();
                    let bk = b_key.clone();
                    let cb = on_action.clone();
                    div()
                        .id(SharedString::from(format!("note-heading-opt-{id}")))
                        .debug_selector(move || format!("note-heading-opt-{id}"))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .h(px(30.0))
                        .px(px(10.0))
                        .rounded(px(RADIUS_SM))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(sz))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            cb(v, NotesAction::ClosePopovers, w, cx);
                            dispatch_toolbar_markdown_action(
                                v,
                                &nid,
                                &bk,
                                active_mode,
                                action,
                                &cb,
                                w,
                                cx,
                            );
                        }))
                        .child(label)
                        .into_any_element()
                })
                .collect();
            this.child(
                div()
                    .absolute()
                    .top(px(124.0))
                    .left(px(116.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        deferred(anchored().snap_to_window_with_margin(px(8.)).child(
                            NcPopover::new("note-heading-popover", &ui)
                                .non_deferred().width(156.0).p(4.0).children(items),
                        )).with_priority(Z_POPOVER + 2),
                    ),
            )
        })
        .when(state.typography_menu_open, |this| {
            this.child(font_menu::FontMenu {
                ui,
                left: 79.0,
                body_size: state.editor_font_size_px,
                code_size: state.code_font_size_px,
                family: state.code_font_family.clone(),
                dispatch: notes_action_callback(cx, on_action.clone()),
            })
        });

    let has_menu = state.mode_menu_open || state.export_menu_open
        || state.heading_menu_open || state.typography_menu_open;
    root
        .when(has_menu, |root| {
            let tree = if show_tree && !sidebar { notes_sidebar_w } else { 0. };
            root.child(div().absolute().inset_0().left(px(tree)).flex().child(menus))
        })
        // Floating Note Row Action Menu (triggered by non-colliding `Ellipsis` icon)
        .when_some(state.group_menu.as_ref(), |this, (group, pos)| {
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let dispatch_menu = notes_action_callback(cx, on_action.clone());
            let target_new_note = group.clone();
            let target_new_folder = group.clone();
            let target_import = group.clone();
            let target_export = group.clone();
            let target_rename = group.clone();
            let target_delete = group.clone();

            let d1 = dispatch_menu.clone();
            let d2 = dispatch_menu.clone();
            let d3 = dispatch_menu.clone();
            let d4 = dispatch_menu.clone();
            let d5 = dispatch_menu.clone();
            let d6 = dispatch_menu.clone();
            let d_close = dispatch_menu;

            let entries = vec![
                NcContextMenuEntry::item("notes-group-new-note", messages.text("notes.action.newNote"))
                    .with_icon(IconName::FileText)
                    .on_click(move |_, w, cx| {
                        d1(NotesAction::CreateNoteInGroup(target_new_note.clone()), w, cx);
                    }),
                NcContextMenuEntry::item("notes-group-new-folder", messages.text("notes.action.newGroup"))
                    .with_icon(IconName::FolderPlus)
                    .on_click(move |_, w, cx| {
                        UiInputRegistry::remove_prefix(
                            w.window_handle().window_id(),
                            NOTES_FOLDER_PREFIX,
                            cx,
                        );
                        d2(
                            NotesAction::BeginNewSubfolder(Some(target_new_folder.clone())),
                            w,
                            cx,
                        );
                    }),
                NcContextMenuEntry::item("notes-group-import", messages.text("notes.action.importMarkdown"))
                    .with_icon(IconName::Upload)
                    .on_click(move |_, w, cx| {
                        d3(NotesAction::ImportMarkdownInGroup(target_import.clone()), w, cx);
                    }),
                NcContextMenuEntry::item("notes-group-export", messages.text("notes.action.exportGroup"))
                    .with_icon(IconName::Download)
                    .on_click(move |_, w, cx| {
                        d4(NotesAction::ExportGroup(target_export.clone()), w, cx);
                    }),
                NcContextMenuEntry::item("notes-group-rename", messages.text("common.rename"))
                    .with_icon(IconName::Pencil)
                    .on_click(move |_, w, cx| {
                        d5(NotesAction::BeginRenameGroup(target_rename.clone()), w, cx);
                    }),
                NcContextMenuEntry::item("notes-group-delete", messages.text("common.delete"))
                    .with_icon(IconName::Trash)
                    .destructive()
                    .on_click(move |_, w, cx| {
                        d6(
                            NotesAction::RequestDelete(NoteDeleteTarget::Group(target_delete.clone())),
                            w,
                            cx,
                        );
                    }),
            ];
            this.child(
                NcContextMenu::new("notes-group-context", entries, &ui)
                    .trigger(&group_trigger)
                    .position(pos.x.into(), pos.y.into())
                    .on_close(move |w, cx| {
                        d_close(NotesAction::ClosePopovers, w, cx);
                    }),
            )
        })
        .when_some(state.row_menu_note_id.as_ref(), |this, menu_note_id| {
            let pos = state.row_menu_position;
            let dispatch = notes_action_callback(cx, on_action.clone());
            let item = |id: &'static str, label, icon, action: NotesAction| {
                let send = dispatch.clone();
                NcContextMenuEntry::item(id, label).with_icon(icon)
                    .on_click(move |_, w, cx| send(action.clone(), w, cx))
            };
            let copy = labels.text("action.copy");
            let note = state.notes.iter().find(|n| &n.id == menu_note_id);
            let pinned = note.is_some_and(|n| n.pinned);
            let mut entries = vec![
                item("note-row-act-rename", labels.text("common.rename"), IconName::Pencil,
                    NotesAction::BeginRenameNote(menu_note_id.clone())),
                item("note-row-act-dup", copy, IconName::Copy,
                    NotesAction::DuplicateNote(menu_note_id.clone(), copy)),
                item("note-row-act-export", labels.text("notes.action.exportNote"), IconName::Download,
                    NotesAction::ExportSingleNote(menu_note_id.clone())),
                item("note-row-act-pin", labels.text(if pinned {"vault.hosts.unpin"} else {"vault.hosts.pinToTop"}),
                    IconName::Pin, NotesAction::TogglePin(menu_note_id.clone())),
            ];
            if let Some(note) = note {
                for (id, name) in &note.linked_host_ids {
                    let send = dispatch.clone();
                    let action = NotesAction::ConnectLinkedHost(id.clone());
                    let label = format!("{} {name}", labels.text("common.connect"));
                    entries.push(NcContextMenuEntry::item(format!("note-link-{id}"), label)
                        .with_icon(IconName::Terminal)
                        .on_click(move |_, w, cx| send(action.clone(), w, cx)));
                }
            }
            entries.push(item("note-row-act-del", labels.text("action.delete"), IconName::Trash,
                NotesAction::RequestDelete(NoteDeleteTarget::Note(menu_note_id.clone()))).destructive());
            this.child(
                NcContextMenu::new("notes-row-context", entries, &ui)
                    .position(pos.x.into(), pos.y.into())
                    .on_close(move |w, cx| dispatch(NotesAction::ClosePopovers, w, cx)),
            )
        })
}
