use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::rc::Rc;

// VaultTreeRow exposes the unabridged label through its native title attribute.
struct TreeTitleTip {
    text: SharedString,
    ui: UiTokens,
}

impl Render for TreeTitleTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "notes-tree-title-tip".into())
            .max_w((window.viewport_size().width - px(16.)).clamp(px(1.), px(360.)))
            .px(px(10.)).py(px(4.)).rounded(px(6.))
            .bg(self.ui.primary).text_color(self.ui.primary_foreground)
            .text_size(px(12.)).line_height(px(18.)).whitespace_normal()
            .shadow_md()
            .child(self.text.clone())
    }
}

fn tree_label(text: String, folder: bool, ui: UiTokens, selector: impl FnOnce() -> String) -> impl IntoElement {
    let text = SharedString::from(text);
    div()
        .id("tree-label")
        .debug_selector(selector)
        .flex_1().min_w_0().truncate()
        .text_size(px(14.)).line_height(px(20.))
        .when(folder, |el| el.font_weight(FontWeight::MEDIUM))
        .child(text.clone())
        .tooltip(move |_, cx| {
            cx.new(|_| TreeTitleTip { text: text.clone(), ui }).into()
        })
}

struct NotesTreeListState {
    list: ListState,
    layout: (usize, Option<(usize, u64)>),
}

enum OwnedNoteTreeRow {
    Note {
        id: String,
        title: String,
        depth: usize,
        active: bool,
        editing: bool,
    },
    NewFolderInput {
        parent: Option<String>,
        depth: usize,
    },
    Group {
        path: String,
        depth: usize,
        expanded: bool,
        has_children: bool,
        is_selected: bool,
        is_editing: bool,
        group_open: bool,
    },
}

#[derive(IntoElement)]
struct NotesTreeVirtualList {
    sidebar: bool,
    input_owner: gpui_kit::WindowId,
    folder_rev: u64,
    ui: UiTokens,
    secondary: Hsla,
    fg: Hsla,
    muted: Hsla,
    hover_bg: Hsla,
    note_hover_bg: Hsla,
    menu_hover_bg: Hsla,
    group_trigger: netcatty_ui::overlay::MenuTriggerBounds,
    dispatch: NotesActionCallback,
    rows: Rc<Vec<OwnedNoteTreeRow>>,
}

impl RenderOnce for NotesTreeVirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.rows.len();
        let creating = self.rows.iter()
            .position(|row| matches!(row, OwnedNoteTreeRow::NewFolderInput { .. }))
            .map(|index| (index, self.folder_rev));
        let next_layout = (count, creating);
        let state = window.use_keyed_state(
            if self.sidebar {
                "notes-tree-list-state-sidebar"
            } else {
                "notes-tree-list-state-vault"
            },
            cx,
            |_, _| NotesTreeListState {
                list: ListState::new(0, ListAlignment::Top, px(300.0)),
                layout: (0, None),
            },
        );
        let list_state = state.update(cx, |s, _| {
            if s.list.item_count() != count || s.layout != next_layout {
                s.list.reset_with_uniform_height(count, px(32.0));
                if let Some((index, _)) = creating.filter(|entry| Some(*entry) != s.layout.1) {
                    // The inline editor needs to mount even if its parent was off-screen.
                    s.list.scroll_to_reveal_item(index);
                }
                s.layout = next_layout;
            }
            s.list.clone()
        });

        let input_owner = self.input_owner;
        let folder_rev = self.folder_rev;
        let ui = self.ui;
        let secondary = self.secondary;
        let fg = self.fg;
        let muted = self.muted;
        let hover_bg = self.hover_bg;
        let note_hover_bg = self.note_hover_bg;
        let menu_hover_bg = self.menu_hover_bg;
        let group_trigger = self.group_trigger;
        let dispatch = self.dispatch;
        let rows = self.rows;
        let messages = netcatty_ui::i18n::Messages::current(cx);

        div()
            .id("notes-list-scroll")
            .map(|row| tree_drag::root(row, dispatch.clone()))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                gpui_kit::list(list_state.clone(), move |ix, _, _| {
                    let item = match &rows[ix] {
                        OwnedNoteTreeRow::Note {
                            id,
                            title,
                            depth,
                            active, editing,
                        } => {
                            let id_sel = id.clone();
                            let id_menu = id.clone();
                            let context_id = id.clone();
                            let cb_sel = dispatch.clone();
                            let cb_context = dispatch.clone();
                            let cb_menu = dispatch.clone();
                            let left_pad = 24.0 + (*depth as f32) * 16.0;
                            let display_title = if title.is_empty() {
                                messages.text("notes.title.placeholder").to_owned()
                            } else {
                                title.clone()
                            };
                            let selector = format!("note-item-{id}");
                            let aria_menu = format!("{} · {display_title}", messages.text("common.more"));
                            let menu_id = format!("note-row-menu-{id}");

                            div()
                                .id(SharedString::from(format!("note-item-{id}")))
                                .debug_selector(move || selector)
                                .when(!*editing, |row| tree_drag::row(
                                    row, TreeItem::Note(id.clone()), display_title.clone(), dispatch.clone(), ui,
                                ))
                                .group("note-row")
                                .w_full()
                                .h(px(28.0))
                                .pl(px(left_pad))
                                .pr(px(8.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .when(*active, |el| el.bg(secondary).text_color(fg))
                                .when(!*active, |el| {
                                    el.text_color(fg.alpha(0.90))
                                        .hover(move |s| s.bg(note_hover_bg))
                                })
                                .on_mouse_down(MouseButton::Right, move |_, w, cx| {
                                    cx.stop_propagation();
                                    cb_context(NotesAction::ToggleRowMenu(context_id.clone(), w.mouse_position()), w, cx);
                                })
                                .on_click(move |_, w, cx| {
                                    cb_sel(NotesAction::SelectNote(id_sel.clone()), w, cx);
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    Icon::new(IconName::FileText)
                                        .size(px(16.0)).flex_shrink_0()
                                        .text_color(muted),
                                )
                                .child(if *editing {
                                    NotesInlineTreeRename {
                                        input_owner, item: TreeItem::Note(id.clone()), initial_name: title.clone(),
                                        folder_rev, tokens: ui, dispatch: dispatch.clone(),
                                    }.into_any_element()
                                } else {
                                    tree_label(display_title, false, ui, || format!("note-item-{id}-label")).into_any_element()
                                })
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .id(SharedString::from(menu_id.clone())).debug_selector(move || menu_id.clone())
                                                .role(Role::Button)
                                                .aria_label(SharedString::from(aria_menu))
                                                .size(px(24.0)).flex_shrink_0()
                                                .rounded(px(4.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_color(muted.alpha(0.70)).opacity(0.).group_hover("note-row", |s| s.opacity(1.))
                                                .hover(move |s| s.bg(menu_hover_bg).text_color(fg))
                                                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                                                    w.prevent_default();
                                                    cx.stop_propagation();
                                                })
                                                .on_click(move |_, w, cx| {
                                                    cx.stop_propagation();
                                                    cb_menu(
                                                        NotesAction::ToggleRowMenu(id_menu.clone(), w.mouse_position()),
                                                        w,
                                                        cx,
                                                    );
                                                })
                                                .child(Icon::new(IconName::Ellipsis).size(px(14.0))),
                                        ),
                                )
                                .into_any_element()
                        }
                        OwnedNoteTreeRow::NewFolderInput { parent, depth } => {
                            let folder_key = format!("{NOTES_FOLDER_PREFIX}{folder_rev}.name");
                            let left_pad = 24.0 + (*depth as f32) * 16.0;

                            div()
                                .id("notes-new-folder-row")
                                .debug_selector(|| "notes-new-folder-row".into())
                                .w_full()
                                .h(px(28.0))
                                .pl(px(left_pad))
                                .pr(px(8.0))
                                .rounded(px(6.0))
                                .bg(ui.card)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(Icon::new(IconName::Folder).size(px(16.0)))
                                .child(NotesFolderInputBox {
                                    input_owner,
                                    folder_key,
                                    parent: parent.clone(),
                                    folder_rev,
                                    tokens: ui,
                                    dispatch: dispatch.clone(),
                                })
                                .into_any_element()
                        }
                        OwnedNoteTreeRow::Group {
                            path,
                            depth,
                            expanded,
                            has_children,
                            is_selected,
                            is_editing,
                            group_open,
                        } => {
                            let group_name = path;
                            let leaf = group_name
                                .rsplit('/')
                                .next()
                                .unwrap_or(group_name)
                                .to_owned();
                            let menu_group = group_name.clone();
                            let more_group = group_name.clone();
                            let more_selector = format!("notes-group-more-{more_group}");
                            let open_menu = dispatch.clone();
                            let open_more = dispatch.clone();
                            let grp_click = group_name.clone();
                            let cb_grp = dispatch.clone();
                            let group_open = *group_open;
                            let row_group_id = SharedString::from(format!("note-group-{group_name}"));

                            div()
                                .id(row_group_id.clone())
                                .when(!*is_editing, |row| tree_drag::row(
                                    row, TreeItem::Folder(group_name.clone()), leaf.clone(), dispatch.clone(), ui,
                                ))
                                .group("note-row")
                                .debug_selector(move || row_group_id.to_string())
                                .w_full()
                                .h(px(28.0))
                                .pl(px(4.0 + *depth as f32 * 16.0))
                                .pr(px(8.0))
                                .rounded(px(6.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .cursor_pointer()
                                .when(*is_selected, |el| el.bg(secondary).text_color(fg))
                                .when(!*is_selected, |el| {
                                    el.text_color(fg).hover(move |s| s.bg(hover_bg))
                                })
                                .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, w, cx| {
                                    cx.stop_propagation();
                                    open_menu(
                                        NotesAction::OpenGroupMenu(menu_group.clone(), e.position),
                                        w,
                                        cx,
                                    );
                                })
                                .on_click(move |_, w, cx| {
                                    cb_grp(
                                        NotesAction::ToggleGroupExpanded(grp_click.clone()),
                                        w,
                                        cx,
                                    );
                                })
                                .child(
                                    div()
                                        .w(px(16.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(muted)
                                        .when(*has_children, |el| {
                                            el.child(
                                                Icon::new(if *expanded {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                })
                                                .size(px(14.0)),
                                            )
                                        }),
                                )
                                .child(
                                    Icon::new(if *expanded && *has_children {
                                        IconName::FolderOpen
                                    } else {
                                        IconName::Folder
                                    })
                                    .size(px(16.0)).flex_shrink_0()
                                    .text_color(fg.alpha(0.85)),
                                )
                                .child(if *is_editing {
                                    NotesInlineTreeRename {
                                        input_owner,
                                        item: TreeItem::Folder(group_name.clone()),
                                        initial_name: leaf,
                                        folder_rev,
                                        tokens: ui,
                                        dispatch: dispatch.clone(),
                                    }
                                    .into_any_element()
                                } else {
                                    tree_label(leaf, true, ui, || format!("note-group-{group_name}-label")).into_any_element()
                                })
                                .child(
                                    div()
                                        .id(SharedString::from(more_selector.clone()))
                                        .when(!group_open, |el| el.opacity(0.).group_hover("note-row", |s| s.opacity(1.)))
                                        .debug_selector(move || more_selector.clone())
                                        .when(group_open, |b| {
                                            b.relative().child(group_trigger.marker())
                                        })
                                        .role(Role::Button)
                                        .aria_label(SharedString::from(format!(
                                            "Actions for {more_group}"
                                        )))
                                        .size(px(24.0)).flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.0))
                                        .hover(move |s| s.bg(hover_bg))
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            let action = if group_open {
                                                NotesAction::ClosePopovers
                                            } else {
                                                NotesAction::OpenGroupMenu(
                                                    more_group.clone(),
                                                    w.mouse_position(),
                                                )
                                            };
                                            open_more(action, w, cx);
                                        })
                                        .child(Icon::new(IconName::Ellipsis).size(px(14.0))),
                                )
                                .into_any_element()
                        }
                    };
                    div()
                        .w_full()
                        .pb(px(if ix + 1 == rows.len() { 0.0 } else { 4.0 }))
                        .child(item)
                        .into_any_element()
                })
                .size_full()
                .px(px(6.0))
                .pt(px(6.0))
                .pb(px(16.0)),
            )
            .child(
                Scrollbar::vertical(&list_state)
                    .id("notes-list-scrollbar")
                    .mode(ScrollbarMode::Always)
                    .styles(move |styles| {
                        styles
                            .track(|s| s.bg(Hsla::transparent_black()))
                            .thumb(move |s| {
                                s.bg(muted.alpha(0.32))
                                    .width(px(4.0))
                                    .inset(px(3.0))
                                    .radius(px(2.0))
                            })
                    }),
            )
    }
}

pub fn render_notes_view<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    state: &NotesState,
    host_source: NoteHostSource<'_>,
    surface: NotesSurface,
    on_action: impl Fn(&mut V, NotesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let border = ui.border.alpha(0.60);
    let hover_bg = ui.secondary.alpha(0.60);
    let icon_hover_bg = netcatty_ui::vault::toolbar_fill(fg, true);

    let search_key = format!("{NOTES_SEARCH_PREFIX}{}", state.search_rev);
    let live_query = live_input_value(input_owner, &search_key, &state.search_query, cx);
    let query_lower = state::trim_note_field(&live_query).to_lowercase();
    let show_search = state.search_open;
    let filter_active = show_search || !query_lower.is_empty();
    let can_expand_collapse = (!state.groups.is_empty() || state.notes.iter().any(|n| !n.group.is_empty())) && query_lower.is_empty();
    let visible: Vec<&VaultNoteItem> = state
        .notes
        .iter()
        .filter(|n| {
            if state.pinned_only && !n.pinned {
                return false;
            }
            matches_query(n, &query_lower, state, &host_source)
        })
        .collect();

    let sidebar = matches!(&surface, NotesSurface::Sidebar(_));
    let editor = match surface {
        NotesSurface::Sidebar(editor) => editor,
        NotesSurface::Vault => None,
    };
    let selected_id = editor.as_ref().unwrap_or(&state.selected_note_id);
    let active_note = if editor.is_none() && selected_id.is_empty() && state.selected_group.is_some() {
        None
    } else {
        state
            .notes
            .iter()
            .find(|n| &n.id == selected_id)
            .or_else(|| visible.first().copied())
    };

    let show_tree = if sidebar { editor.is_none() } else { !state.layout.tree_hidden };
    let tree_rows = if show_tree {
        note_tree_rows(state, &visible, &query_lower)
    } else {
        Vec::new()
    };
    let tree_is_empty = tree_rows.is_empty();
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tool = |id: &'static str, key: &'static str| {
        let label = labels.text(key);
        div().id(id).debug_selector(move || id.into())
            .role(Role::Button).aria_label(label)
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                    div().debug_selector(move || label.into()).child(label)
                }).build(w, cx)
            })
    };

    let search_on_change =
        view_text_callback(cx, on_action.clone(), NotesAction::SetSearchQuery);
    let on_clear_search = on_action.clone();
    let on_search_toggle = on_action.clone();
    let on_new_note = on_action.clone();
    let on_new_group = on_action.clone();
    let on_import = on_action.clone();
    let on_export_all = on_action.clone();
    let on_expand_all = on_action.clone();
    let on_collapse_all = on_action.clone();
    let on_dismiss_notice = on_action.clone();
    let resize_snap = ResizeLayoutGlobal::snapshot(input_owner, cx);
    if state.export_menu_open && !cx.has_global::<NoteExportBindings>() {
        cx.bind_keys(["escape", "tab", "shift-tab", "enter", "space"]
            .map(|key| KeyBinding::new(key, NoAction, Some(NOTE_EXPORT_KEYS))));
        cx.set_global(NoteExportBindings);
    }
    // Retained across every render, including before the trigger's first activation.
    let [share_focus, markdown_focus, copy_item_focus, zip_focus] = state.export_focus
        .get_or_init(|| std::array::from_fn(|_| cx.focus_handle())).clone();
    let return_focus = share_focus.clone();
    let sidebar_back_row = (sidebar && !show_tree).then(|| {
        let back = on_action.clone();
        div().h(px(32.0)).flex_shrink_0().flex().items_center().gap(px(4.0))
            .px(px(6.0)).border_b_1().border_color(border)
            .child(div().id("sidebar-notes-back").debug_selector(|| "sidebar-notes-back".into())
                .role(Role::Button).aria_label(labels.text("common.back"))
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(labels.text("common.back"), ui))
                .rounded(px(6.)).flex_shrink_0()
                .size(px(24.)).flex().items_center().justify_center().cursor_pointer()
                .on_click(cx.listener(move |v, _, w, cx| back(v, NotesAction::SidebarBack, w, cx)))
                .child(Icon::new(IconName::ArrowLeft).size(px(14.)).text_color(muted)))
            .child(div().flex_1().min_w_0().truncate().px(px(4.)).text_size(px(12.))
                .font_weight(FontWeight::MEDIUM).line_height(px(16.)).child(
                    active_note.map(|n| n.title.clone()).filter(|title| !title.is_empty())
                        .unwrap_or_else(|| labels.text("notes.title.placeholder").to_string())))
    });
    let notes_sidebar_w = resize_snap.dims.notes_sidebar_width;
    // Preserve all eight targets even when the tree is dragged down to 160px.
    let tree_tool_width = if sidebar { 24. } else { ((notes_sidebar_w - 12.) / 8.).min(24.) };
    let tree_gap = if sidebar { 4. } else { ((notes_sidebar_w - 12. - 8. * 24.) / 7.).clamp(0., 4.) };
    let tree_toggle = |cx: &mut Context<V>| {
        let callback = on_action.clone();
        let (key, icon) = if show_tree {
            ("notes.layout.hideTree", IconName::PanelLeftClose)
        } else {
            ("notes.layout.showTree", IconName::PanelLeftOpen)
        };
        tool("note-tree-toggle", key)
            .tab_index(0)
            .w(px(if show_tree { tree_tool_width } else { 24. }))
            .h(px(24.)).flex_shrink_0().rounded(px(6.))
            .flex().items_center().justify_center().cursor_pointer()
            .text_color(muted)
            .hover(move |el| el.bg(icon_hover_bg).text_color(fg))
            .on_click(cx.listener(move |v, _, w, cx| callback(v, NotesAction::ToggleTree, w, cx)))
            .child(Icon::new(icon).size(px(15.)))
    };
    let is_dragging_notes_sidebar = resize_snap
        .active_drag
        .is_some_and(|d| d.target == ResizeTarget::NotesSidebar);
    let any_popover_open = state.insert_dialog.is_some() || state.format_menu_open
        || state.mode_menu_open
        || state.export_menu_open
        || state.heading_menu_open
        || state.typography_menu_open;
    let on_esc = on_action.clone();
    let esc_new_folder = state.new_folder_open;
    let esc_editing_group = state.editing_group_path.is_some();
    let esc_add_tag = state.add_tag_open;

    let group_trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
    let root = div()
        .id("vault-notes-view")
        .relative()
        .flex_1()
        .h_full()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                if any_popover_open {
                    on_esc(v, NotesAction::ClosePopovers, w, cx);
                } else if esc_editing_group {
                    on_esc(v, NotesAction::CancelRenameGroup, w, cx);
                } else if esc_new_folder {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), NOTES_FOLDER_PREFIX, cx);
                    on_esc(v, NotesAction::ToggleNewFolderInput, w, cx);
                } else if esc_add_tag {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), NOTES_TAG_PREFIX, cx);
                    on_esc(v, NotesAction::ToggleAddTagInput, w, cx);
                }
            }
        }))
        // 1. Left Notes Tree Sidebar (`NotesManager.tsx:1649-1857`, resizable 200..=460px)
        .when(show_tree, |root| root.child(
            div()
                .when(sidebar, |tree| tree.w_full()).when(!sidebar, |tree| tree.w(px(notes_sidebar_w)))
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                // Compact h-8 (`32px`) icon toolbar matching `electron-vault-notes.png`
                .child(
                    div()
                        .h(px(32.0))
                        .flex_shrink_0()
                        .px(px(6.0))
                        .when(!show_search, |bar| bar.border_b_1().border_color(border))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(tree_gap))
                        // Search toggle
                        .child(
                            tool("notes-tree-search-toggle", "notes.search.placeholder")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(filter_active, |el| {
                                    el.bg(tokens.secondary).text_color(fg)
                                })
                                .when(!filter_active, |el| {
                                    el.text_color(muted).hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                })
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    on_search_toggle(v, NotesAction::ToggleSearchPanel, w, cx);
                                }))
                                .child(Icon::new(IconName::Search).size(px(14.0))),
                        )
                        // New Note
                        .child(
                            tool("notes-new", "notes.action.newNote")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(muted)
                                .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    on_new_note(v, NotesAction::CreateNote, w, cx);
                                }))
                                .child(Icon::new(IconName::FileText).size(px(14.0))),
                        )
                        // New Folder (toggles inline real NcInput)
                        .child(
                            tool("notes-new-folder", "notes.action.newGroup")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(state.new_folder_open, |el| {
                                    el.bg(ui.secondary).text_color(fg)
                                })
                                .when(!state.new_folder_open, |el| {
                                    el.text_color(muted)
                                        .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                })
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), NOTES_FOLDER_PREFIX, cx);
                                    on_new_group(v, NotesAction::ToggleNewFolderInput, w, cx);
                                }))
                                .child(Icon::new(IconName::FolderPlus).size(px(14.0))),
                        )
                        // Import Markdown
                        .child(
                            tool("notes-import", "notes.action.importMarkdown")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(muted)
                                .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    on_import(v, NotesAction::ImportMarkdown, w, cx);
                                }))
                                .child(Icon::new(IconName::Upload).size(px(14.0))),
                        )
                        // Export All
                        .when(sidebar || !state.notes.is_empty(), |bar| bar.child(
                            tool("notes-export", "notes.action.exportAll")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .when(state.notes.is_empty(), |button| button.opacity(0.5))
                                .when(!state.notes.is_empty(), |button| button.cursor_pointer()
                                    .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_export_all(v, NotesAction::ExportNotes, w, cx);
                                    })))
                                .child(Icon::new(IconName::Download).size(px(14.0)))
                                .a11y_disabled(state.notes.is_empty()),
                        ))
                        // Expand All
                        .child(
                            tool("notes-expand-all", "vault.tree.expandAll")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .when(!can_expand_collapse, |b| b.opacity(0.5))
                                .when(can_expand_collapse, |b| b.cursor_pointer()
                                    .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_expand_all(v, NotesAction::ExpandAllGroups, w, cx);
                                    })))
                                .child(Icon::new(IconName::Expand).size(px(14.0)))
                                .a11y_disabled(!can_expand_collapse),
                        )
                        // Collapse All
                        .child(
                            tool("notes-collapse-all", "vault.tree.collapseAll")
                                .w(px(tree_tool_width))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .when(!can_expand_collapse, |b| b.opacity(0.5))
                                .when(can_expand_collapse, |b| b.cursor_pointer()
                                    .hover(move |s| s.bg(icon_hover_bg).text_color(fg))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_collapse_all(v, NotesAction::CollapseAllGroups, w, cx);
                                    })))
                                .child(Icon::new(IconName::Minimize2).size(px(14.0)))
                                .a11y_disabled(!can_expand_collapse),
                        )
                        .when(!sidebar, |bar| bar.child(tree_toggle(cx).ml_auto())),
                )
                // Collapsible Search Row with real NcInput (`NotesManager.tsx:1767-1806`)
                .when(show_search, |this| {
                    this.child(
                        div()
                            .debug_selector(|| "notes-tree-search-row".into())
                            .capture_action(preserve_live_selection(search_key.clone()))
                            .flex_shrink_0()
                            .flex().items_center().h(px(36.0))
                            .pl(px(10.0)).pr(px(6.0))
                            .border_b_1().border_color(border)
                            .child(Icon::new(IconName::Search).size(px(12.0)).text_color(muted))
                            .child(div().flex_1().min_w_0().ml(px(8.0)).mr(px(6.0))
                                .child(NotesSearchInput {
                                    key: search_key.clone(),
                                    input: VaultLiveInput::new(
                                        search_key.clone(),
                                        state.search_query.clone(),
                                        labels.text("notes.search.placeholder"),
                                        &ui,
                                    )
                                    .size(NcInputSize::Inline)
                                    .borderless()
                                    .on_change(search_on_change),
                                }))
                            .when(!query_lower.is_empty(), |row| row.child(
                                tool("notes-tree-search-clear", "common.clear")
                                    .size(px(24.0)).flex_shrink_0().rounded(px(6.0))
                                    .flex().items_center().justify_center().cursor_pointer()
                                    .text_color(muted).hover(move |s| s.bg(icon_hover_bg))
                                    .child(Icon::new(IconName::X).size(px(14.0)))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        UiInputRegistry::set_value(&search_key, "", w, cx);
                                        on_clear_search(v, NotesAction::SetSearchQuery(String::new()), w, cx);
                                        UiInputRegistry::focus(&search_key, w, cx);
                                    })),
                            )),
                    )
                })
                // Scrollable Folder & Notes Tree (`VaultTreeGroupRow` + `VaultTreeItemRow`)
                .child(if tree_is_empty {
                    let empty = if state.pinned_only {
                        "No pinned notes."
                    } else if !query_lower.is_empty() {
                        labels.text("notes.search.noResults")
                    } else {
                        labels.text("notes.empty.group")
                    };
                    div()
                        .id("notes-list-scroll")
                        .flex_1()
                        .min_h_0()
                        .px(px(6.0))
                        .pt(px(6.0))
                        .pb(px(16.0))
                        .child(
                            div()
                                .p(px(16.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(tokens.border.alpha(0.7))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Icon::new(IconName::Search)
                                        .size(px(20.0))
                                        .text_color(muted.alpha(0.65)),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .text_color(muted)
                                        .debug_selector(move || empty.into())
                                        .child(empty),
                                ),
                        )
                        .into_any_element()
                } else {
                    let owned_rows: Rc<Vec<OwnedNoteTreeRow>> = Rc::new(
                        tree_rows
                            .into_iter()
                            .map(|row| match row {
                                NoteTreeRow::Note(note, depth) => OwnedNoteTreeRow::Note {
                                    id: note.id.clone(),
                                    title: note.title.clone(),
                                    depth,
                                    active: note.id == state.selected_note_id,
                                    editing: state.editing_note_id.as_ref() == Some(&note.id),
                                },
                                NoteTreeRow::NewFolderInput { parent, depth } => {
                                    OwnedNoteTreeRow::NewFolderInput { parent, depth }
                                }
                                NoteTreeRow::Group {
                                    path,
                                    depth,
                                    expanded,
                                    has_children,
                                } => OwnedNoteTreeRow::Group {
                                    is_selected: state.selected_note_id.is_empty()
                                        && state.selected_group.as_deref() == Some(path.as_str()),
                                    is_editing: state.editing_group_path.as_deref()
                                        == Some(path.as_str()),
                                    group_open: state
                                        .group_menu
                                        .as_ref()
                                        .is_some_and(|(id, _)| id == &path),
                                    path,
                                    depth,
                                    expanded,
                                    has_children,
                                },
                            })
                            .collect(),
                    );
                    NotesTreeVirtualList {
                        sidebar,
                        input_owner,
                        folder_rev: state.folder_rev,
                        ui,
                        secondary: tokens.secondary,
                        fg,
                        muted,
                        hover_bg,
                        note_hover_bg: tokens.secondary.alpha(0.45),
                        menu_hover_bg: tokens.foreground.alpha(0.10),
                        group_trigger: group_trigger.clone(),
                        dispatch: notes_action_callback(cx, on_action.clone()),
                        rows: owned_rows,
                    }
                    .into_any_element()
                }),
        ))
        // Resizable divider between Notes sidebar & workspace (`ResizeTarget::NotesSidebar`)
        .when(show_tree && !sidebar, |root| root.child(render_notes_tree_divider(
            "notes-sidebar-resize-handle",
            notes_sidebar_w,
            is_dragging_notes_sidebar,
            tokens.border,
            tokens.primary,
        )))
    ;
    let compact_header = !sidebar && WindowState::<NotesUiTransientState>::get(input_owner, cx)
        .is_some_and(|st| st.compact_header);
    let root = append_notes_workspace_pane(
        root,
        input_owner,
        tokens,
        ui,
        state,
        active_note,
        host_source,
        sidebar,
        show_tree,
        compact_header,
        sidebar_back_row.map(|e| e.into_any_element()),
        &share_focus,
        &markdown_focus,
        labels,
        fg,
        muted,
        hover_bg,
        icon_hover_bg,
        on_action.clone(),
        cx,
    );
    // The restore button belongs to the workspace, independent of the selected note,
    // document width, scrolling, and the presence of an editor header.
    let root = root.when(!sidebar && !show_tree, |root| {
        root.child(tree_toggle(cx).absolute().left(px(5.)).top(px(4.)))
    });
    append_notes_popovers(
        root,
        group_trigger,
        tokens,
        ui,
        state,
        active_note,
        sidebar,
        show_tree,
        compact_header,
        notes_sidebar_w,
        any_popover_open,
        markdown_focus,
        copy_item_focus,
        zip_focus,
        return_focus,
        labels,
        fg,
        muted,
        border,
        hover_bg,
        on_action,
        cx,
    )
}

fn matches_query(
    note: &VaultNoteItem,
    query: &str,
    state: &NotesState,
    source: &NoteHostSource<'_>,
) -> bool {
    if query.is_empty() {
        return true;
    }
    if [&note.title, &note.markdown, &note.group]
        .into_iter()
        .chain(&note.tags)
        .any(|s| s.to_lowercase().contains(query))
    {
        return true;
    }
    if note.linked_host_ids.is_empty() {
        return false;
    }
    let linked = |id: &str| note.linked_host_ids.iter().any(|(hid, _)| hid == id);
    let addresses = if state.hosts.is_empty() {
        source
            .0
            .iter()
            .flat_map(|g| &g.hosts)
            .chain(source.1)
            .filter(|h| linked(&h.id))
            .map(|h| format!("{} {}", h.label, h.hostname))
            .collect::<Vec<_>>()
    } else {
        state
            .hosts
            .iter()
            .filter(|h| linked(&h.id))
            .map(|h| format!("{} {}", h.label, h.hostname))
            .collect::<Vec<_>>()
    };
    addresses.join(" ").to_lowercase().contains(query)
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn notes_search_matches_unicode_and_only_linked_hosts() {
        let mut state = NotesState::default();
        state.apply(NotesAction::CreateNote);
        state.notes[0].title = "ÉCOLE".into();
        state.hosts.push(NoteHostCandidate {
            id: "a".into(),
            label: "Atlas".into(),
            hostname: "Edge.invalid".into(),
            username: String::new(),
            port: 22,
            protocol: "ssh".into(),
            tags: vec![],
        });
        let source = NoteHostSource::default();
        assert!(matches_query(&state.notes[0], "école", &state, &source));
        assert!(!matches_query(&state.notes[0], "edge", &state, &source));
        state.notes[0]
            .linked_host_ids
            .push(("a".into(), "Atlas".into()));
        assert!(matches_query(&state.notes[0], "edge", &state, &source));
    }
}
