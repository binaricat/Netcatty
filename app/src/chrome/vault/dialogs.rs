use super::*;

/// Floating dropdown menus rendered above the host list inside `vault-surface`.
pub(super) fn render_dropdown_overlay<V: 'static>(
    props: &VaultRenderProps<'_>,
    dropdown: VaultDropdown,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tokens = props.tokens;
    let on_dismiss = on_action.clone();

    let anchors = props.dropdown_anchors.clone();
    let Some(button) = anchors.buttons[dropdown as usize].get() else {
        return div().into_any_element();
    };
    let available = (anchors.viewport[dropdown as usize].get() - button.bottom() - px(12.)).max(px(1.));
    let width = match dropdown {
        VaultDropdown::ViewMode => 128.,
        VaultDropdown::TagFilter => 256.,
        VaultDropdown::Sort => 176.,
        VaultDropdown::NewHost => new_host_menu_width(crate::chrome::i18n::Messages::current(cx)),
    };

    anchored()
        .anchor(Anchor::TopRight)
        .position(point(button.right(), button.bottom() + px(4.)))
        .snap_to_window_with_margin(px(8.))
        .child(
            div()
                .id("vault-dropdown-panel")
                .debug_selector(|| "vault-dropdown-panel".into())
                .w(px(width))
                .max_h(available)
                .overflow_y_scroll()
                .on_mouse_down_out(cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    if !anchors.buttons[dropdown as usize].get().is_some_and(|rect| rect.contains(&event.position)) {
                        on_dismiss(view, VaultAction::CloseDropdown, window, cx);
                    }
                }))
                .rounded(px(VAULT_DROPDOWN_RADIUS))
                .bg(tokens.popover)
                .text_color(tokens.popover_foreground)
                .border_1()
                .border_color(tokens.border.alpha(0.60))
                .shadow(crate::ui_bridge::to_ui_tokens(tokens).shadow_md())
                .p(px(VAULT_DROPDOWN_PADDING))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                })
                .child(match dropdown {
                    VaultDropdown::ViewMode => {
                        render_view_mode_menu(tokens, props.view_mode, on_action, cx)
                            .into_any_element()
                    }
                    VaultDropdown::TagFilter => tag_filter::render(props, on_action, cx),
                    VaultDropdown::Sort => {
                        render_sort_menu(&crate::ui_bridge::to_ui_tokens(tokens), props.sort_mode, on_action, cx).into_any_element()
                    }
                    VaultDropdown::NewHost => {
                        render_new_host_menu(tokens, props.import_progress.is_some_and(|p| p.running()), on_action, cx).into_any_element()
                    }
                }),).into_any_element()
}

/// Official View Mode menu (`VaultViewLayout.tsx:1012-1034`):
/// Active mode uses `secondary` fill, others `ghost`.
pub(super) fn render_view_mode_menu<V: 'static>(
    tokens: &NetcattyTokens,
    current_mode: VaultViewMode,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.foreground.alpha(0.08);

    let messages = crate::chrome::i18n::Messages::current(cx);
    let items: &[(VaultViewMode, IconName, &'static str)] = &[
        (VaultViewMode::Grid, IconName::LayoutGrid, "Grid"),
        (VaultViewMode::List, IconName::List, "List"),
        (VaultViewMode::Tree, IconName::Network, "Tree"),
    ];

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(items.iter().copied().map(|(mode, icon, label)| {
            let active = mode == current_mode;
            let on_pick = on_action.clone();
            let key = match mode {
                VaultViewMode::Grid => "vault.view.grid",
                VaultViewMode::List => "vault.view.list",
                VaultViewMode::Tree => "vault.view.tree",
            };
            div()
                .id(SharedString::from(format!("vault-view-opt-{label}")))
                .debug_selector(move || format!("vault-view-opt-{label}"))
                .w_full()
                .h(px(36.0))
                .px(px(10.0))
                .gap(px(8.0))
                .rounded(px(VAULT_DROPDOWN_ITEM_RADIUS))
                .flex()
                .flex_row()
                .items_center()
                .cursor_pointer()
                .text_size(px(13.0))
                .when(active, |this| {
                    this.bg(tokens.secondary)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |this| {
                    this.text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_pick(view, VaultAction::SetViewMode(mode), window, cx);
                }))
                .child(Icon::new(icon).size(px(14.0)))
                .child(messages.text(key))
        }))
}

// Electron uses w-max with a 176px minimum. Reserve the full icon well
// even for the longest translated Shell and OpenSSH labels.
pub(crate) fn new_host_menu_width(messages: crate::chrome::i18n::Messages) -> f32 {
    let longest = ["vault.hosts.newLocalShell", "vault.hosts.newRdpHost", "vault.hosts.newVncHost",
        "vault.hosts.newGroup", "vault.hosts.import", "vault.hosts.export", "vault.hosts.export.sshConfig"]
        .into_iter().map(|key| messages.text(key).chars().map(|c| if c as u32 >= 0x2e80 { 14. } else { 7.2 }).sum::<f32>())
        .fold(0., f32::max);
    (longest + 72.).ceil().max(176.)
}

/// Official New Host chevron dropdown menu (`VaultViewLayout.tsx:1107-1176`):
/// 7 items with exact 20x20 tinted icon wells (blue/teal/emerald/amber/violet/sky)
/// and official English labels.
pub(super) fn render_new_host_menu<V: 'static>(
    tokens: &NetcattyTokens,
    importing: bool,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let hover_bg = tokens.foreground.alpha(0.08);

    struct MenuItemSpec {
        id: &'static str,
        label: &'static str,
        tint_hex: u32,
        icon: AnyElement,
        action: VaultAction,
    }

    let messages = crate::chrome::i18n::Messages::current(cx);
    let items = vec![
        MenuItemSpec {
            id: "new-host-menu-rdp",
            label: messages.text("vault.hosts.newRdpHost"),
            tint_hex: BLUE_500,
            icon: render_protocol_icon(HostProtocol::Rdp, 13.0, rgb(BLUE_500).into()),
            action: VaultAction::OpenNewHostAside(HostProtocol::Rdp),
        },
        MenuItemSpec {
            id: "new-host-menu-vnc",
            label: messages.text("vault.hosts.newVncHost"),
            tint_hex: TEAL_500,
            icon: render_protocol_icon(HostProtocol::Vnc, 13.0, rgb(TEAL_500).into()),
            action: VaultAction::OpenNewHostAside(HostProtocol::Vnc),
        },
        MenuItemSpec {
            id: "new-host-menu-local-shell",
            label: messages.text("vault.hosts.newLocalShell"),
            tint_hex: EMERALD_500,
            icon: Icon::new(IconName::SquareTerminal)
                .size(px(13.0))
                .text_color(rgb(EMERALD_500))
                .into_any_element(),
            action: VaultAction::OpenNewLocalShellAside,
        },
        MenuItemSpec {
            id: "new-host-menu-group",
            label: messages.text("vault.hosts.newGroup"),
            tint_hex: AMBER_500,
            icon: Icon::new(IconName::FolderTree)
                .size(px(13.0))
                .text_color(rgb(AMBER_500))
                .into_any_element(),
            action: VaultAction::OpenModal(VaultModal::NewGroup),
        },
        MenuItemSpec {
            id: "new-host-menu-import",
            label: messages.text("vault.hosts.import"),
            tint_hex: VIOLET_500,
            icon: Icon::new(IconName::Upload)
                .size(px(13.0))
                .text_color(rgb(VIOLET_500))
                .into_any_element(),
            action: VaultAction::OpenModal(VaultModal::Import),
        },
        MenuItemSpec {
            id: "new-host-menu-export",
            label: messages.text("vault.hosts.export"),
            tint_hex: SKY_500,
            icon: Icon::new(IconName::Download)
                .size(px(13.0))
                .text_color(rgb(SKY_500))
                .into_any_element(),
            action: VaultAction::ExportVaultFormat(crate::runtime::vault_runtime::ExportFormat::Csv),
        },
        MenuItemSpec {
            id: "new-host-menu-export-ssh",
            label: messages.text("vault.hosts.export.sshConfig"),
            tint_hex: SKY_500,
            icon: Icon::new(IconName::Download)
                .size(px(13.0))
                .text_color(rgb(SKY_500))
                .into_any_element(),
            action: VaultAction::ExportVaultFormat(crate::runtime::vault_runtime::ExportFormat::OpenSshConfig),
        },
    ];

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_0()
        .children(items.into_iter().map(|item| {
            let disabled = importing && item.id == "new-host-menu-import";
            let action = item.action;
            let on_click = on_action.clone();
            div()
                .id(item.id)
                .debug_selector(move || item.id.to_owned())
                .w_full()
                .h(px(40.0))
                .flex_shrink_0()
                .px(px(16.0))
                .gap(px(10.0))
                .rounded(px(VAULT_DROPDOWN_ITEM_RADIUS))
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .when_else(disabled, |d| d.opacity(0.5), |d| {
                    d.cursor_pointer().hover(move |s| s.bg(hover_bg))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_click(view, action.clone(), window, cx);
                        }))
                })
                .child(render_tinted_icon_well(item.tint_hex, item.icon))
                .child(div().whitespace_nowrap().child(item.label))
        }))
}

pub(super) fn render_sort_menu<V: 'static>(
    tokens: &netcatty_ui::prelude::UiTokens,
    current_sort: VaultSortMode,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.foreground.alpha(0.08);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(VaultSortMode::ALL.iter().copied().map(|mode| {
            let active = mode == current_sort;
            let on_pick = on_action.clone();
            let key = match mode {
                VaultSortMode::Manual => "sort.manual",
                VaultSortMode::Az => "sort.az",
                VaultSortMode::Za => "sort.za",
                VaultSortMode::Newest => "sort.newest",
                VaultSortMode::Oldest => "sort.oldest",
                VaultSortMode::Group => "sort.group",
                VaultSortMode::Ip => "sort.ip",
            };
            div()
                .id(SharedString::from(format!("vault-sort-{}", mode.label())))
                .debug_selector(move || format!("vault-sort-{}", mode.label()))
                .w_full()
                .h(px(36.0))
                .px(px(10.0))
                .gap(px(8.0))
                .rounded(px(VAULT_DROPDOWN_ITEM_RADIUS))
                .flex()
                .flex_row()
                .items_center()
                .cursor_pointer()
                .text_size(px(13.0))
                .when(active, |this| {
                    this.bg(tokens.secondary)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |this| {
                    this.text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_pick(view, VaultAction::SetSortMode(mode), window, cx);
                }))
                .child(Icon::new(sort_mode_icon(mode)).size(px(16.0)))
                .child(div().flex_1().child(messages.text(key)))
                .when(active, |this| {
                    this.child(Icon::new(IconName::Check).size(px(12.0)))
                })
        }))
}

#[derive(IntoElement)]
struct DeleteGroupPath {
    label: &'static str,
    path: String,
}

impl RenderOnce for DeleteGroupPath {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let prefix = format!("{}: ", self.label);
        let mut path = style.to_run(self.path.len());
        path.font.family = crate::theme::MONO_FONT_FAMILY.into();
        StyledText::new(format!("{prefix}{}", self.path))
            .with_runs(vec![style.to_run(prefix.len()), path])
    }
}

pub(crate) fn render_delete_group_dialog<V:'static>(
    input_owner: gpui_kit::WindowId,
    del_state: DeleteGroupDialogState,
    tree: bool,
    ui: netcatty_ui::tokens::UiTokens,
    on_action:impl Fn(&mut V,VaultAction,&mut Window,&mut Context<V>)+Clone+'static,
    cx:&mut Context<V>,
)->AnyElement{
        let delete_paths=del_state.group_paths.clone();
        let confirmed=del_state.managed_files.clone();
        let is_multi = del_state.group_paths.len() > 1;
        let has_managed = del_state.has_managed_groups();
        // A tree parent may contain linked subgroups and ordinary hosts.
        // Only the latter are optional. The grid and bulk dialog use the
        // original all-or-nothing managed-group presentation.
        let tree_single = tree && !del_state.is_bulk && delete_paths.len() == 1;
        let mixed = tree_single && has_managed
            && !confirmed.iter().any(|source| source.group == delete_paths[0]);
        let warn_files = has_managed
            && (!tree_single || confirmed.iter().any(|source| !source.path.is_empty()));
        let messages=crate::chrome::i18n::Messages::current(cx);
        let title=messages.text(if is_multi {"vault.groups.deleteDialog.bulkTitle"} else {"vault.groups.deleteDialogTitle"});
        let desc = messages.text(if mixed && warn_files {
            "vault.groups.deleteDialog.mixedDesc"
        } else if has_managed && !mixed {
            "vault.groups.deleteDialog.managedDesc"
        } else if is_multi {
            "vault.groups.deleteDialog.bulkDesc"
        } else {
            "vault.groups.deleteDialog.desc"
        });
        let on_del_bulk = on_action.clone();
        let is_bulk = del_state.is_bulk;

        let dialog = NcDialog::new("vault-delete-group-dialog", title, &ui)
            .description(desc)
            .shadcn_layout()
            .backdrop_alpha(0.)
            .width(512.0)
            .on_close(move |_, _, cx| {
                VaultUiOverlayState::update(input_owner, cx, |s| s.delete_group = None);
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(16.)).py(px(16.))
                    .child(
                        div()
                            .text_size(px(14.)).line_height(px(20.))
                            .text_color(ui.muted_foreground)
                            .w_full().min_w_0().whitespace_normal()
                            .map(|row| match del_state.group_paths.as_slice() {
                                [path] => row.child(DeleteGroupPath {
                                    label: messages.text("vault.groups.pathLabel"),
                                    path: path.clone(),
                                }),
                                paths => row.child(messages.format(
                                    "vault.groups.selectedCount", &[("count", &paths.len().to_string())],
                                )),
                            }),
                    )
                    .when(warn_files, |box_el| {
                        box_el.child(
                            div()
                                .w_full()
                                .p(px(12.0))
                                .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                                .border_1()
                                .border_color(ui.destructive.alpha(0.40))
                                .bg(ui.destructive.alpha(0.10))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(14.)).line_height(px(20.))
                                        .text_color(ui.destructive)
                                        .child(messages.text("vault.groups.deleteDialog.managedWarning")),
                                )
                                .child({
                                    let mut seen = HashSet::new();
                                    let paths = del_state.managed_files.iter()
                                        .filter(|file| !file.path.is_empty() && seen.insert(file.path.as_str()));
                                    // Different paths may need different numbers of wrapped lines.
                                    div()
                                        .id("vault-delete-managed-files-list")
                                        .debug_selector(|| "vault-delete-managed-files-list".into())
                                        .w_full().min_w_0().max_h(px(160.))
                                        .flex().flex_col().gap(px(4.)).overflow_y_scroll()
                                        .children(paths.enumerate().map(|(ix, file)| {
                                            div()
                                                .debug_selector(move || format!("vault-delete-managed-file-{ix}"))
                                                .w_full().min_w_0().flex_shrink_0().whitespace_normal()
                                                .font_family(crate::theme::MONO_FONT_FAMILY)
                                                .text_size(px(12.)).line_height(px(16.))
                                                .text_color(ui.muted_foreground)
                                                .child(messages.format(
                                                    "vault.groups.deleteDialog.managedFile",
                                                    &[("file", &file.path)],
                                                ))
                                        }))
                                }),
                        )
                    })
                    .when(!has_managed || mixed, |box_el| {
                        let label=messages.text(if is_multi {"vault.groups.deleteDialog.bulkDeleteHosts"} else {"vault.groups.deleteDialog.deleteHosts"});
                        box_el.child(
                            NcCheckbox::new(
                                "vault-delete-group-with-hosts",
                                del_state.delete_hosts,
                                &ui,
                            )
                            .label(label)
                            .on_change(move |next, _, cx| {
                                VaultUiOverlayState::update(input_owner, cx, |s| {
                                    if let Some(d) = s.delete_group.as_mut() {
                                        d.delete_hosts = next;
                                    }
                                });
                            }),
                        )
                    }),
            )
            .footer(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        NcButton::new("vault-delete-group-cancel", &ui)
                            .accessibility_label(messages.text("common.cancel"))
                            .variant(NcButtonVariant::Ghost)
                            .label(messages.text("common.cancel"))
                            .on_click(move |_, _, cx| {
                                VaultUiOverlayState::update(input_owner, cx, |s| s.delete_group = None);
                            }),
                    )
                    .child(
                        NcButton::new("vault-delete-group-confirm", &ui)
                            .accessibility_label(messages.text("common.delete"))
                            .variant(NcButtonVariant::Destructive)
                            .label(messages.text("common.delete"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let delete_hosts=VaultUiOverlayState::snapshot(input_owner, cx).delete_group.is_some_and(|d|d.delete_hosts);
                                on_del_bulk(view,VaultAction::RemoveGroups(delete_paths.clone(),delete_hosts,is_bulk,confirmed.clone()),window,cx);
                            })),
                    ),
            );
        dialog.into_any_element()
}

pub(super) fn render_vault_ui_overlays<V: 'static>(
    input_owner: gpui_kit::WindowId,
    props: &VaultRenderProps<'_>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    let overlay = VaultUiOverlayState::snapshot(input_owner, cx);
    let ui = to_ui_tokens(props.tokens);
    let mut elements = Vec::new();

    if let Some((path,position))=overlay.group_menu{
        use netcatty_ui::prelude::{NcContextMenu,NcContextMenuEntry};
        let m=crate::chrome::i18n::Messages::current(cx);
        let tree = props.view_mode == VaultViewMode::Tree;
        let new = on_action.clone();
        let new_path = path.clone();
        let new_label = if tree { "vault.hosts.newGroup" } else { "vault.groups.newSubgroup" };
        let mut entries = vec![
            NcContextMenuEntry::item("group-menu-new", m.text(new_label))
                .with_icon(if tree { IconName::Folder } else { IconName::FolderPlus })
                .on_click(cx.listener(move |v, _, w, cx| {
                    new(v, VaultAction::NewSubgroup(new_path.clone()), w, cx)
                })),
        ];
        let edit = on_action.clone();
        let edit_path = path.clone();
        if tree {
            entries.push(NcContextMenuEntry::item("group-menu-rename", m.text("vault.groups.rename"))
                .with_icon(IconName::FolderOpen).on_click(cx.listener(move |v, _, w, cx| {
                    edit(v, VaultAction::RenameInline(VaultListItem::Group(edit_path.clone())), w, cx)
                })));
        } else {
            entries.push(NcContextMenuEntry::item("group-menu-edit", m.text("vault.groups.settings"))
                .with_icon(IconName::Pencil).on_click(cx.listener(move |v, _, w, cx| {
                    edit(v, VaultAction::OpenGroupAside(edit_path.clone()), w, cx)
                })));
        }
        let delete = on_action.clone();
        let delete_path = path.clone();
        entries.push(NcContextMenuEntry::item("group-menu-delete", m.text("vault.groups.delete"))
            .with_icon(if tree { IconName::FolderOpen } else { IconName::Trash })
            .destructive().on_click(cx.listener(move |v, _, w, cx| {
                delete(v, VaultAction::RequestRemoveGroups(vec![delete_path.clone()], false), w, cx)
            })));
        if tree && props.managed_groups.contains(&path) {
            let unlink = on_action.clone();
            entries.push(NcContextMenuEntry::item("group-menu-unmanage", m.text("vault.managedSource.unmanage"))
                .with_icon(IconName::FileSymlink).on_click(cx.listener(move |v, _, w, cx| {
                    unlink(v, VaultAction::UnmanageGroup(path.clone()), w, cx)
                })));
        }
        elements.push(deferred(anchored().position(position).snap_to_window_with_margin(px(12.)).child(NcContextMenu::new("group-context-menu",entries,&ui).min_w(if tree {180.} else {148.}).on_close(move |_,cx|VaultUiOverlayState::update(input_owner, cx,|s|s.group_menu=None)))).with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU).into_any_element());
    }

    let ui=ui.security_surface();
    // 1. QuickConnect overlay (`VaultViewLayout.tsx:2031-2048`, `02a-014`/`02a-068`/`02a-095`)
    if let Some(qc) = overlay.quick_connect {
        let proto_label = match qc.target.protocol {
            Some(QuickConnectProtocol::Rdp) => "RDP",
            Some(QuickConnectProtocol::Vnc) => "VNC",
            None => "SSH",
        };
        let default_port = match qc.target.protocol {
            Some(QuickConnectProtocol::Rdp) => 3389,
            Some(QuickConnectProtocol::Vnc) => 5900,
            None => 22,
        };
        let port_display = qc.target.port.unwrap_or(default_port);
        let title = if qc.target.hostname.is_empty() {
            "Quick Connect".to_string()
        } else {
            format!("Connect to {}:{}", qc.target.hostname, port_display)
        };
        let target_protocol = quick_connect_host_protocol(&qc.target);
        let on_save = on_action.clone();
        let on_clear = on_action.clone();

        let dialog = NcDialog::new("vault-quick-connect-dialog", title, &ui)
            .description(format!("{proto_label} quick connect"))
            .width(440.0)
            .on_close(move |_, _, cx| {
                VaultUiOverlayState::update(input_owner, cx, |s| s.quick_connect = None);
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(!qc.warnings.is_empty(), |box_el| {
                        box_el.child(crate::chrome::overlays::quick_connect_warning(
                            &qc.warnings, crate::chrome::i18n::Messages::current(cx),
                        ))
                    })
                    .child(
                        div()
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(RADIUS_SM))
                            .bg(ui.secondary.alpha(0.5))
                            .border_1()
                            .border_color(ui.border.alpha(0.60))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .text_size(px(12.0))
                            .text_color(ui.foreground)
                            .child(format!("Protocol: {proto_label}"))
                            .child(format!(
                                "Host: {}",
                                if qc.target.hostname.is_empty() {
                                    "(enter address in search bar)"
                                } else {
                                    qc.target.hostname.as_str()
                                }
                            ))
                            .child(format!("Port: {port_display}"))
                            .when_some(qc.target.username.clone(), |d, u| {
                                d.child(format!("Username: {u}"))
                            })
                            .when_some(qc.target.domain.clone(), |d, dom| {
                                d.child(format!("Domain: {dom}"))
                            }),
                    ),
            )
            .footer(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        NcButton::new("vault-qc-cancel", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .label("Cancel")
                            .on_click(move |_, _, cx| {
                                VaultUiOverlayState::update(input_owner, cx, |s| s.quick_connect = None);
                            }),
                    )
                    .child(
                        NcButton::new("vault-qc-open-aside", &ui)
                            .variant(NcButtonVariant::Default)
                            .label("Configure & Save")
                            .on_click(cx.listener(move |view, _, window, cx| {
                                VaultUiOverlayState::update(input_owner, cx, |s| s.quick_connect = None);
                                on_clear(view, VaultAction::ClearSearch, window, cx);
                                on_save(
                                    view,
                                    VaultAction::OpenNewHostAside(target_protocol),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        elements.push(dialog.into_any_element());
    }

    // 2. Rename Group dialog (`VaultViewLayout.tsx:1788-1835`, `02a-091`, `02a-162`)
    if let Some(rename_state) = overlay.rename_group {
        let existing_groups: Vec<String> = props
            .groups
            .iter()
            .flat_map(|g| netcatty_domain::host_tree::ancestor_group_paths(&g.path))
            .chain(
                props
                    .custom_groups
                    .iter()
                    .flat_map(|g| netcatty_domain::host_tree::ancestor_group_paths(g)),
            )
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let target_path_submit = rename_state.target_path.clone();
        let target_path_enter = rename_state.target_path.clone();
        let groups_enter = existing_groups.clone();
        let on_confirm_rename = on_action.clone();
        let on_enter_rename = on_action.clone();
        let messages = super::super::i18n::Messages::current(cx);
        let title = messages.text("vault.groups.renameDialogTitle").to_owned();
        let desc = messages.text("vault.groups.renameDialog.desc").to_owned();
        let name_label = messages.text("vault.groups.field.name").to_owned();
        let placeholder = messages.text("vault.groups.placeholder.example").to_owned();
        let path_label = messages.text("vault.groups.pathLabel").to_owned();
        let cancel_label = messages.text("common.cancel").to_owned();
        let rename_label = messages.text("common.rename").to_owned();

        let dialog = NcDialog::new("vault-rename-group-dialog", title.clone(), &ui)
            .accessibility_label(format!("{title}. {desc}"))
            .header_padding(24., 32., 9., 24.)
            .shadcn_layout()
            .backdrop_alpha(0.)
            .width(512.0)
            .on_close(move |_, _, cx| {
                VaultUiOverlayState::update(input_owner, cx, |s| s.rename_group = None);
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .py(px(16.))
                    .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "enter" {
                            let val = UiInputRegistry::value(window.window_handle().window_id(), KEY_RENAME_GROUP_INPUT, cx);
                            match validate_rename_group_input(
                                &target_path_enter,
                                &val,
                                &groups_enter,
                            ) {
                                Ok(next_path) => {
                                    cx.stop_propagation();
                                    if next_path == target_path_enter {
                                        VaultUiOverlayState::update(input_owner, cx, |s| s.rename_group = None);
                                    } else {
                                        on_enter_rename(
                                            view,
                                            VaultAction::RenameGroupPath(
                                                target_path_enter.clone(),
                                                next_path,
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                }
                                Err(msg) => {
                                    let message =
                                        super::super::i18n::Messages::current(cx).text(msg).to_owned();
                                    VaultUiOverlayState::update(input_owner, cx, |s| {
                                        if let Some(rg) = s.rename_group.as_mut() {
                                            rg.error = Some(message);
                                        }
                                    });
                                }
                            }
                        }
                    }))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.foreground)
                            .child(name_label),
                    )
                    .child(
                        NcRegisteredInput::new(
                            KEY_RENAME_GROUP_INPUT,
                            "",
                            placeholder,
                            &ui,
                        )
                        .size(NcInputSize::HostField),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(11.5))
                            .text_color(ui.muted_foreground)
                            .child(format!("{path_label}:"))
                            .child(
                                div()
                                    .font_family(crate::theme::MONO_FONT_FAMILY)
                                    .child(rename_state.target_path.clone()),
                            ),
                    )
                    .when_some(rename_state.error.clone(), |el, err| {
                        el.child(
                            div()
                                .debug_selector(|| "vault-rename-group-error".into())
                                .text_size(px(11.5))
                                .text_color(ui.destructive)
                                .child(err),
                        )
                    }),
            )
            .footer(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        div()
                            .debug_selector(|| "vault-rename-group-cancel".into())
                            .child(
                                NcButton::new("vault-rename-group-cancel", &ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .label(cancel_label)
                                    .on_click(move |_, _, cx| {
                                        VaultUiOverlayState::update(input_owner, cx, |s| s.rename_group = None);
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "vault-rename-group-confirm".into())
                            .child(
                                NcButton::new("vault-rename-group-confirm", &ui)
                                    .variant(NcButtonVariant::Default)
                                    .label(rename_label)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        let val =
                                            UiInputRegistry::value(window.window_handle().window_id(), KEY_RENAME_GROUP_INPUT, cx);
                                        match validate_rename_group_input(
                                            &target_path_submit,
                                            &val,
                                            &existing_groups,
                                        ) {
                                            Ok(next_path) => {
                                                if next_path == target_path_submit {
                                                    VaultUiOverlayState::update(input_owner, cx, |s| {
                                                        s.rename_group = None
                                                    });
                                                } else {
                                                    on_confirm_rename(
                                                        view,
                                                        VaultAction::RenameGroupPath(
                                                            target_path_submit.clone(),
                                                            next_path,
                                                        ),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }
                                            Err(msg) => {
                                                let message = super::super::i18n::Messages::current(cx)
                                                    .text(msg)
                                                    .to_owned();
                                                VaultUiOverlayState::update(input_owner, cx, |s| {
                                                    if let Some(rg) = s.rename_group.as_mut() {
                                                        rg.error = Some(message);
                                                    }
                                                });
                                            }
                                        }
                                    })),
                            ),
                    ),
            );
        elements.push(dialog.into_any_element());
    }

    if let Some(state) = overlay.delete_group {
        elements.push(render_delete_group_dialog(input_owner, state, props.view_mode == VaultViewMode::Tree, ui, on_action.clone(), cx));
    }

    // 4. Move Selected Hosts dialog (`VaultViewLayout.tsx:1970-2005`, `02a-093`, `02a-165`)
    if let Some(move_state) = overlay.move_hosts {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let host_count = props.selected_host_ids.len();
        let all_paths = props.custom_groups.iter().map(String::as_str)
            .chain(props.tree_hosts.iter().filter_map(|h| h.group.as_deref()))
            .flat_map(netcatty_domain::host_tree::ancestor_group_paths)
            .filter(|path| !path.is_empty())
            .collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        let target = move_state.target_group;
        let filtered_paths = filter_move_target_group_paths(&all_paths, props.custom_groups);
        let valid_target = target.is_empty() || filtered_paths.contains(&target);
        let on_move = on_action;

        let dialog = NcDialog::new(
            "vault-move-hosts-dialog",
            crate::chrome::i18n::Messages::current(cx).format("vault.hosts.moveSelected", &[("count",&host_count.to_string())]),
            &ui,
        )
        .description(crate::chrome::i18n::Messages::current(cx).text("vault.hosts.moveSelected.description"))
        .width(420.0)
        .on_close(move |_, _, cx| {
            VaultUiOverlayState::update(input_owner, cx, |s| s.move_hosts = None);
        })
        .child(super::aside::group_picker::GroupPicker::move_hosts(
            input_owner, target.clone(), filtered_paths, ui,
        ))
        .footer(
            div()
                .w_full()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    NcButton::new("vault-move-hosts-cancel", &ui)
                        .accessibility_label(messages.text("common.cancel"))
                        .variant(NcButtonVariant::Ghost)
                        .label(messages.text("common.cancel"))
                        .on_click(move |_, _, cx| {
                            VaultUiOverlayState::update(input_owner, cx, |s| s.move_hosts = None);
                        }),
                )
                .child(
                    NcButton::new("vault-move-hosts-confirm", &ui)
                        .accessibility_label(messages.format("vault.hosts.moveSelected", &[("count", &host_count.to_string())]))
                        .variant(NcButtonVariant::Default)
                        .disabled(host_count == 0 || !valid_target)
                        .label(messages.format("vault.hosts.moveSelected", &[("count", &host_count.to_string())]))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_move(view, VaultAction::MoveSelectedToGroup(target.clone()), window, cx);
                        })),
                ),
        );
        elements.push(dialog.into_any_element());
    }

    elements
}

