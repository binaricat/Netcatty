use super::*;

pub(super) fn render_encoding_menu<V: 'static>(
    tokens: &NetcattyTokens,
    pane: &SftpPaneState,
    text: bool,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let p = side.id_prefix();
    let prefix = if text { "text-enc" } else { "enc" };
    let tab = pane.active_tab();
    let options: Vec<_> = if text {
        crate::chrome::editor::SUPPORTED_ENCODINGS.iter().map(|&encoding| {
            let active = tab.is_some_and(|t| t.text_encoding == encoding);
            (encoding, encoding, active, SftpAction::SetTextEncoding { side, encoding })
        }).collect()
    } else {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let mut items: Vec<_> = SftpEncoding::ALL.iter().map(|&encoding| {
            let label = match encoding {
                SftpEncoding::Auto => messages.text("sftp.encoding.auto"),
                SftpEncoding::Utf8 => messages.text("sftp.encoding.utf8"),
                SftpEncoding::Gb18030 => messages.text("sftp.encoding.gb18030"),
                SftpEncoding::Named(enc) => enc.name(),
            };
            let active = tab.is_some_and(|t| t.encoding == encoding);
            (encoding.label(), label, active, SftpAction::SetEncoding { side, encoding })
        }).collect();
        if let Some(active_enc @ SftpEncoding::Named(enc)) = tab.map(|t| t.encoding) {
            items.push((
                active_enc.label(),
                enc.name(),
                true,
                SftpAction::SetEncoding { side, encoding: active_enc },
            ));
        }
        items
    };
    let fg = tokens.foreground;
    let hover_bg = tokens.foreground.alpha(0.08);

    div()
        .w(px(134.0))
        .flex()
        .flex_col()
        .children(options.into_iter().map(|(id, label, active, action)| {
            let on_pick = on_action.clone();
            div()
                .id(SharedString::from(format!("sftp-{prefix}-opt-{p}-{id}")))
                .role(Role::Button)
                .aria_label(label)
                .debug_selector(move || format!("sftp-{prefix}-opt-{p}-{id}"))
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(4.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(12.0))
                .when(active, |el| {
                    el.bg(tokens.primary.alpha(0.14)).text_color(tokens.primary)
                })
                .when(!active, |el| {
                    el.text_color(fg).hover(move |s| s.bg(hover_bg))
                })
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_pick(view, action.clone(), window, cx);
                }))
                .child(label)
                .when(active, |el| {
                    el.child(Icon::new(IconName::Check).size(px(12.0)))
                })
        }))
}

#[derive(IntoElement)]
pub(super) struct FileMenuPopup {
    pub(super) position: Point<Pixels>,
    pub(super) panel: Stateful<Div>,
}

impl RenderOnce for FileMenuPopup {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (top, _, bottom, _) = netcatty_ui::overlay::MENU_COLLISION_PADDING;
        let panel = self.panel.max_h((window.viewport_size().height - px(top + bottom)).max(px(32.)));
        deferred(netcatty_ui::overlay::pointer_context_menu(self.position, panel, window))
            .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU)
    }
}

pub(super) struct FileMenuRows {
    pub(super) keyboard: Option<netcatty_ui::overlay::MenuRows>,
    pub(super) scroll: ScrollHandle,
    pub(super) indices: Vec<usize>,
    pub(super) child_count: usize,
}

impl FileMenuRows {
    pub(super) fn new(state: &SftpWorkspaceState) -> Self {
        Self {
            keyboard: state.file_menu_focus.as_ref().map(|focus| focus.rows()),
            scroll: state.file_menu_scroll.clone(),
            indices: Vec::new(),
            child_count: 0,
        }
    }

    pub(super) fn decoration(&mut self, element: impl IntoElement) -> AnyElement {
        self.child_count += 1;
        element.into_any_element()
    }

    pub(super) fn separator(&mut self, tokens: &NetcattyTokens) -> AnyElement {
        self.decoration(
            div()
                .flex_shrink_0()
                .h(px(1.0))
                .mx(px(-4.0))
                .my(px(4.0))
                .bg(tokens.border),
        )
    }

    pub(super) fn panel(self, panel: Stateful<Div>, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
        match self.keyboard {
            Some(rows) => rows.scrollable_panel(panel, dismiss, self.scroll, self.indices),
            None => panel.track_scroll(&self.scroll).overflow_y_scroll(),
        }
    }
}

pub(super) fn render_row_context_menu<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    entry_name: &str,
    entry_path: Option<&str>,
    editor_label: &'static str,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let mut keyboard = FileMenuRows::new(state);
    let close = on_action.clone();
    let dismiss = cx.listener(move |v, _: &(), w, cx| close(v, SftpAction::ClosePopover, w, cx));
    let side = pane.side;
    let p = side.id_prefix();
    let tab = pane.active_tab();
    let is_local = tab.map(|t| t.is_local).unwrap_or(true);
    let target = entry_path.map(str::to_owned).unwrap_or_else(|| join_posix_path(tab.map_or("/", |t| t.toolbar_display_path()),entry_name));
    let parent = super::super::state::parent_posix_path(&target);
    let entry = tab.and_then(|t| {
        state
            .raw_entries(&t.fs_key, &parent)
            .iter()
            .find(|e| e.name == entry_name)
    });
    let is_dir = entry.map(|e| e.is_navigable_dir()).unwrap_or(false);
    let is_archive = entry.map(|e| e.is_archive()).unwrap_or(false);
    let name = entry_name.to_string();
    let selected_paths = state.action_paths(side);
    let focused = state.focused_side == side;
    let selected = focused && selected_paths.contains(&target);
    let selected_paths = if selected_paths.contains(&target) { selected_paths } else { vec![target.clone()] };
    let scoped_names: Vec<String> = if entry_path.is_some() { selected_paths.clone() }
        else { tab.map(|t| get_selected_transfer_sources(t, entry_name)).unwrap_or_else(|| vec![name.clone()]) };
    let only = selected && scoped_names.len() == 1;
    let editor_label = if editor_label.is_empty() { "Zed" } else { editor_label };
    let create_dir = if entry_name.is_empty() {
        tab.map(|t| t.current_path.clone()).unwrap_or_else(|| "/".to_owned())
    } else if is_dir { target.clone() } else { parent.clone() };
    let tree_directory = tab
        .filter(|tab| tab.view_mode == SftpViewMode::Tree)
        .map(|_| create_dir.clone());
    let folder_shortcut = focused && tree_directory.as_ref().is_none_or(|dir| tab.is_some_and(|t| &t.current_path == dir));
    let is_multi_select = scoped_names.len() > 1;
    let transfer_label = crate::chrome::i18n::Messages::current(cx).text("sftp.context.copyToOtherPane");
    let transfer_icon = IconName::Copy;
    let transfer_action = if is_multi_select {
        SftpAction::TransferSelectedToOpposite(side)
    } else {
        SftpAction::TransferEntryToOpposite {
            side,
            name: target.clone(),
        }
    };

    let close_outside = on_action.clone();
    let panel = div()
        .id(SharedString::from(format!("sftp-file-menu-{p}")))
        .role(Role::Menu)
        .min_w(px(128.0))
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.popover)
        .text_color(tokens.popover_foreground)
        .shadow(to_ui_tokens(tokens).shadow_md())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(move |v, _, w, c| close_outside(v, SftpAction::ClosePopover, w, c)))
        .flex()
        .flex_col()
        // A background click has no file target. Never offer operations on the current directory.
        .when(entry.is_some(), |panel| panel
        .child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-open-{p}"),
            if is_dir { IconName::Folder } else { IconName::ExternalLink },
            crate::chrome::i18n::Messages::current(cx).text("sftp.context.open"),
            false,
            tokens,
            if is_dir && entry_path.is_some() {
                SftpAction::ToggleTreeDir { side, dir_path: target.clone() }
            } else if entry_path.is_some() {
                SftpAction::ActivateTreePath { side, entry_path: target.clone() }
            } else {
                SftpAction::ActivateEntry { side, name: name.clone() }
            },
            on_action.clone(),
            cx,
        ).children(ctx_menu_hint(tokens, "sftp-open", only && (is_dir || entry_path.is_some()), cx)))
        .when(is_dir, |menu| {
            menu.child(ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-navigate-{p}"),
                IconName::ArrowRight,
                crate::chrome::i18n::Messages::current(cx).text("sftp.context.navigateTo"),
                false,
                tokens,
                SftpAction::NavigateTo { side, path: target.clone() },
                on_action.clone(),
                cx,
            ).children(ctx_menu_hint(tokens, "sftp-navigate-to", only, cx)))
        })
        .when(!is_local && entry.is_some(), |menu| {
            menu.child(ctx_menu_item(
            &mut keyboard,
                format!("sftp-ctx-external-editor-{p}"),
                IconName::CodeXml,
                crate::chrome::i18n::Messages::current(cx).format("sftp.context.openInExternalEditor",&[("editor",editor_label)]),
                false,
                tokens,
                SftpAction::FileMenu {side, command:super::super::state::FileMenuCommand::ExternalEditor, target:target.clone()},
                on_action.clone(),
                cx,
            ))
        })
        .when(!is_dir && entry.is_some(), |menu| {
            let messages = crate::chrome::i18n::Messages::current(cx);
            menu.child(ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-open-default-{p}"),
                IconName::AppWindow,
                messages.text("sftp.context.openWithDefault"),
                false,
                tokens,
                SftpAction::FileMenu {
                    side,
                    command: super::super::state::FileMenuCommand::OpenDefault,
                    target: target.clone(),
                },
                on_action.clone(),
                cx,
            ))
            .child(ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-open-with-{p}"),
                IconName::ExternalLink,
                messages.text("sftp.context.openWith"),
                false,
                tokens,
                SftpAction::FileMenu {
                    side,
                    command: super::super::state::FileMenuCommand::OpenWith,
                    target: target.clone(),
                },
                on_action.clone(),
                cx,
            ))
            .when(!crate::chrome::editor::is_known_binary_file(&name), |el| {
                el.child(ctx_menu_item(
                    &mut keyboard,
                    format!("sftp-ctx-edit-{p}"),
                    IconName::Pencil,
                    messages.text("sftp.context.edit"),
                    false,
                    tokens,
                    SftpAction::FileMenu {
                        side,
                        command: super::super::state::FileMenuCommand::Edit,
                        target: target.clone(),
                    },
                    on_action.clone(),
                    cx,
                ))
            })
        })
        .when(!is_local || !is_dir, |menu| menu.child(ctx_menu_item(
            &mut keyboard, format!("sftp-download-{p}"), IconName::Download,
            crate::chrome::i18n::Messages::current(cx).text("sftp.context.download"), false, tokens,
            SftpAction::RequestDownloadToLocal { side, paths: state.menu_download_paths(side, &target, &selected_paths) }, on_action.clone(), cx,
        )))
        .when(is_archive, |el| {
            el.child(ctx_menu_item(
            &mut keyboard,
                format!("sftp-ctx-extract-{p}"),
                IconName::Archive,
                crate::chrome::i18n::Messages::current(cx).text("sftp.context.extract"),
                false,
                tokens,
                SftpAction::ExtractArchive {
                    side,
                    archive_name: target.clone(),
                },
                on_action.clone(),
                cx,
            ))
        })
        .when(!is_local,|el|el.child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-archive-{p}"),
            IconName::Archive,
            crate::chrome::i18n::Messages::current(cx).text("sftp.archive.action"),
            false,
            tokens,
            SftpAction::OpenArchiveCreateModal {
                side,
                names: scoped_names.clone(),
            },
            on_action.clone(),
            cx,
        )))
        .child(keyboard.separator(tokens))
        .child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-tx-{p}"),
            transfer_icon,
            transfer_label,
            false,
            tokens,
            transfer_action,
            {
                let dispatch = on_action.clone();
                let list = entry_path.is_none();
                move |view, action, window, cx| {
                    dispatch(view, action, window, cx);
                    // The list menu consumes the selection on click, never on completion.
                    if list { dispatch(view, SftpAction::ClearSelection(side), window, cx); }
                }
            },
            cx,
        ))
        .child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-duplicate-{p}"),
            IconName::CopyPlus,
            crate::chrome::i18n::Messages::current(cx).text("sftp.context.duplicate"),
            false,
            tokens,
            SftpAction::FileMenu {
                side,
                command: super::super::state::FileMenuCommand::Duplicate,
                target: target.clone(),
            },
            on_action.clone(),
            cx,
        ))
        .child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-copy-path-{p}"),
            IconName::ClipboardCopy,
            crate::chrome::i18n::Messages::current(cx).text("sftp.context.copyPath"),
            false,
            tokens,
            SftpAction::FileMenu {
                side,
                command: super::super::state::FileMenuCommand::CopyPath,
                target: target.clone(),
            },
            on_action.clone(),
            cx,
        ))
        .child(keyboard.separator(tokens))
        .when(parent != super::super::state::parent_posix_path(&parent), |menu| {
            menu.child(ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-move-parent-{p}"),
                IconName::ArrowUp,
                crate::chrome::i18n::Messages::current(cx).text("sftp.context.moveToParent"),
                false,
                tokens,
                SftpAction::FileMenu {
                    side,
                    command: super::super::state::FileMenuCommand::MoveToParent,
                    target: target.clone(),
                },
                on_action.clone(),
                cx,
            ))
        })
        .when(entry_path.is_some(), |menu| {
            menu.child(ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-move-{p}"),
                IconName::FolderInput,
                crate::chrome::i18n::Messages::current(cx).text("sftp.context.moveTo"),
                false,
                tokens,
                SftpAction::OpenMoveCopyModal {
                    side,
                    names: scoped_names.clone(),
                    is_copy: false,
                },
                on_action.clone(),
                cx,
            ))
        })
        .child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-rename-{p}"),
            IconName::Pencil,
            crate::chrome::i18n::Messages::current(cx).text("common.rename"),
            false,
            tokens,
            SftpAction::OpenRenameModal {
                side,
                name: target.clone(),
            },
            on_action.clone(),
            cx,
        ).children(ctx_menu_hint(tokens, "sftp-rename", only, cx)))
        .when(!is_local,|el|el.child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-chmod-{p}"),
            IconName::Shield,
            crate::chrome::i18n::Messages::current(cx).text("sftp.context.permissions"),
            false,
            tokens,
            SftpAction::OpenChmodModal {
                side,
                name: target.clone(),
            },
            on_action.clone(),
            cx,
        )))
        .child(ctx_menu_item(
            &mut keyboard,
            format!("sftp-ctx-delete-{p}"),
            IconName::Trash,
            crate::chrome::i18n::Messages::current(cx).text("common.delete"),
            true,
            tokens,
            SftpAction::OpenDeleteConfirm {
                side,
                targets: scoped_names,
            },
            on_action.clone(),
            cx,
        ).children(ctx_menu_hint(tokens, "sftp-delete", selected, cx)))
        .child(keyboard.separator(tokens))
        )
        .child(
            ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-refresh-{p}"),
                IconName::RefreshCw,
                crate::chrome::i18n::Messages::current(cx).text(if entry_name.is_empty() {
                    "sftp.context.refresh"
                } else {
                    "common.refresh"
                }),
                false,
                tokens,
                SftpAction::RefreshPane(side),
                on_action.clone(),
                cx,
            )
            .children(ctx_menu_hint(tokens, "sftp-refresh", focused && entry_path.is_none(), cx)),
        )
        .children([
            (true, "new-folder", IconName::FolderPlus, "sftp.newFolder"),
            (false, "new-file", IconName::FilePlus, "sftp.newFile"),
        ].into_iter().map(|(is_folder, id, icon, key)| {
            let item = ctx_menu_item(
                &mut keyboard,
                format!("sftp-ctx-{id}-{p}"),
                icon,
                crate::chrome::i18n::Messages::current(cx).text(key),
                false,
                tokens,
                SftpAction::OpenNewEntryModal { side, is_folder, tree_directory: tree_directory.clone() },
                on_action.clone(),
                cx,
            );
            if is_folder {
                item.children(ctx_menu_hint(tokens, "sftp-new-folder", folder_shortcut, cx))
            } else {
                item
            }
        }))
        .when_some(tab.and_then(|tab| crate::chrome::sftp::interactions::upload_menu(tab, entry, &target)), |menu, upload| {
            let messages = crate::chrome::i18n::Messages::current(cx);
            menu.child(ctx_menu_item(&mut keyboard, format!("sftp-upload-files-{p}"), IconName::Upload,
                messages.text(upload.files_label), false, tokens, SftpAction::RequestUploadFiles { side, target_dir: upload.target_dir.clone() }, on_action.clone(), cx))
            .child(ctx_menu_item(&mut keyboard, format!("sftp-upload-folder-{p}"), IconName::Upload,
                messages.text(upload.folder_label), false, tokens, SftpAction::RequestUploadFolder { side, target_dir: upload.target_dir }, on_action.clone(), cx))
            .when_some(upload.alternative, |menu, target| {
                menu.child(ctx_menu_item(&mut keyboard, format!("sftp-upload-files-target-{p}"), IconName::Upload,
                    messages.format("sftp.context.uploadFilesToNamedDir", &[("name", &target.display_name)]), false, tokens,
                    SftpAction::RequestUploadFiles { side, target_dir: target.path.clone() }, on_action.clone(), cx))
                    .child(ctx_menu_item(&mut keyboard, format!("sftp-upload-folder-target-{p}"), IconName::Upload,
                        messages.format("sftp.context.uploadFolderToNamedDir", &[("name", &target.display_name)]), false, tokens,
                        SftpAction::RequestUploadFolder { side, target_dir: target.path }, on_action.clone(), cx))
            })
        })
        .map(|panel| keyboard.panel(panel, move |w, cx| dismiss(&(), w, cx)));
    FileMenuPopup { position: state.file_menu_position, panel }
}

pub(super) fn ctx_menu_hint(tokens: &NetcattyTokens, id: &'static str, enabled: bool, cx:&App) -> Option<impl IntoElement> {
    if !enabled {return None;}
    let text = cx.try_global::<super::super::shortcuts::FileShortcuts>()?.menu_shortcut(id)?;
    let marker = format!("sftp-menu-hint-{id}-{text}");
    Some(div()
        .debug_selector(move || marker.clone())
        .ml_auto()
        .flex_shrink_0()
        .pl(px(8.0)) // Together with the row gap, Electron's pl-4.
        .text_size(px(12.0))
        .text_color(tokens.muted_foreground)
        .child(text))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn ctx_menu_item<V: 'static>(
    keyboard: &mut FileMenuRows,
    id: String,
    icon: IconName,
    label: impl Into<SharedString>,
    destructive: bool,
    tokens: &NetcattyTokens,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let fg = if destructive {
        tokens.destructive
    } else {
        tokens.popover_foreground
    };
    let hover_bg = tokens.accent;
    let hover_fg = tokens.accent_foreground;

    let label = label.into();
    div()
        .id(SharedString::from(id.clone()))
        .role(Role::MenuItem)
        .aria_label(label.clone())
        .debug_selector(move || id.clone())
        .w_full()
        .px(px(8.0))
        .h(px(32.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .cursor_default()
        .whitespace_nowrap()
        .text_size(px(14.0))
        .text_color(fg)
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .map(|row| bind_file_menu_item(keyboard, row, &label, hover_bg, action, on_action, cx))
        .focus(move |s| s.bg(hover_bg).text_color(hover_fg))
        .child(Icon::new(icon).size(px(14.0)))
        .child(label)
}

pub(super) fn bind_file_menu_item<V: 'static>(
    keyboard: &mut FileMenuRows,
    row: Stateful<Div>,
    label: &str,
    accent: Hsla,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let activate = cx.listener(move |v, _: &(), w, cx| {
        let mut action = action.clone();
        // Keep Copy To available as the alternate action in both file menus.
        if let SftpAction::OpenMoveCopyModal { is_copy, .. } = &mut action {
            *is_copy |= w.modifiers().alt;
        }
        on_action(v, action, w, cx);
    });
    keyboard.indices.push(keyboard.child_count);
    keyboard.child_count += 1;
    match &mut keyboard.keyboard {
        Some(rows) => rows.item(row, label, std::rc::Rc::new(move |w, cx| activate(&(), w, cx)), accent, cx),
        None => row.on_click(move |_, w, cx| { cx.stop_propagation(); activate(&(), w, cx); }),
    }
}

/// Official `SftpPaneEmptyState.tsx` rendered when a pane has no active connection/tab.
pub(super) fn render_pane_empty_state<V: 'static>(
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    entry: HostPickerEntry,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let msg = netcatty_ui::i18n::Messages::current(cx);
    let p = side.id_prefix();
    let is_left = side == SftpPaneSide::Left;
    let icon = if is_left {
        IconName::Monitor
    } else {
        IconName::HardDrive
    };
    let weak = cx.weak_entity();

    div()
        .id(SharedString::from(format!("sftp-pane-empty-{p}")))
        .debug_selector(move || format!("sftp-pane-empty-{p}"))
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(24.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .text_center()
                .gap(px(16.0))
                .child(
                    div()
                        .w(px(56.0))
                        .h(px(56.0))
                        .rounded(px(12.0))
                        .bg(tokens.secondary.alpha(0.6))
                        .text_color(tokens.primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon).size(px(24.0))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.foreground)
                                .child(msg.text("sftp.pane.selectHostToStart")),
                        )
                        .child(
                            div()
                                .relative()
                                .top(px(-1.0))
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .text_color(tokens.muted_foreground)
                                .child(msg.text("sftp.pane.chooseFilesystem")),
                        ),
                )
                .child(
                    NcButton::new(SharedString::from(format!("sftp-empty-select-host-{p}")), &ui_tokens)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Default)
                        .gap_px(px(8.0))
                        .icon(IconName::Plus)
                        .icon_size(px(14.0))
                        .font_size(px(14.0))
                        .label(msg.text("sftp.pane.selectHost"))
                        .accessibility_label(msg.text("sftp.pane.selectHost"))
                        .on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |view, cx| {
                                on_action(
                                    view,
                                    SftpAction::TogglePopover(SftpPopover::HostPicker(side, entry)),
                                    window,
                                    cx,
                                );
                            });
                        }),
                ),
        )
}
