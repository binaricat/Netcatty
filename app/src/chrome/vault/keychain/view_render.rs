use super::*;

pub(super) fn entity_well_colors(
    tokens: &NetcattyTokens,
    light_bg: u32,
    dark_bg: u32,
) -> (Hsla, Hsla) {
    if tokens.resolved_mode == ResolvedThemeMode::Dark {
        (rgb(dark_bg).into(), rgb(0x020617).into())
    } else {
        (rgb(light_bg).into(), white())
    }
}

pub fn render_keychain_view<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    state: &KeychainState,
    viewport_width: f32,
    host_editor_open: bool,
    custom_groups: &[String],
    host_groups: &[crate::model::HostGroup],
    ungrouped_hosts: &[crate::model::HostEntry],
    on_action: impl Fn(&mut V, KeychainAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let list_hover_bg = ui.secondary.alpha(0.60);
    let aside_open = state.aside.is_some();
    // Electron `KeychainManager.tsx:772,824`: `grid-cols-1 md:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4`.
    let grid_cols: u16 = if viewport_width >= 1280.0 {
        4
    } else if viewport_width >= 1024.0 {
        3
    } else if viewport_width >= 768.0 {
        2
    } else {
        1
    };
    // Keep the Electron breakpoints unless the icon, gaps, padding and edit
    // button (126 px) would leave less than 46 px for the caption.
    let resize_snap = ResizeLayoutGlobal::snapshot(input_owner, cx);
    let dims = &resize_snap.dims;
    let aside_w = if host_editor_open {
        dims.vault_aside_width
    } else if aside_open {
        dims.vault_utility_aside_width
    } else {
        0.
    };
    // Stage gutter, surface borders and scroll body padding.
    let grid_width = viewport_width - dims.vault_sidebar_width - aside_w - 8. - 2. - 24.;
    let fitting_cols = ((grid_width + 12.) / (172. + 12.)) as u16;
    let grid_cols = grid_cols.min(fitting_cols.max(1));

    let search_key = format!("{KEYCHAIN_SEARCH_PREFIX}{}", state.search_rev);
    let live_query = live_input_value(input_owner, &search_key, &state.search_query, cx);
    let query = if trim_key_field(&live_query).is_empty() { String::new() } else { live_query.to_lowercase() };

    let filtered_keys: Vec<(usize, &SshKeyEntry)> = state
        .keys
        .iter()
        .enumerate()
        .filter(|(_, k)| {
            query.is_empty()
                || k.label.to_lowercase().contains(&query)
                || k.key_type.to_lowercase().contains(&query)
                || state.key_sizes.get(&k.id).is_some_and(|size|
                    format!("{} {size}", k.key_type.to_lowercase()).contains(&query))
                || k.public_key.to_lowercase().contains(&query)
        })
        .collect();
    let mut filtered_identities: Vec<(usize, &IdentityEntry)> = state
        .identities
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            query.is_empty()
                || i.label.to_lowercase().contains(&query)
                || i.username.to_lowercase().contains(&query)
        })
        .collect();

    filtered_identities.sort_by_key(|(_, i)| state.identity_ranks.get(&i.id).copied().unwrap_or(usize::MAX));
    let total_key_items = filtered_keys.len();
    let total_store_items = state.keys.len() + state.identities.len();
    let total_filtered_items = total_key_items + filtered_identities.len();
    let show_search_no_results =
        should_show_search_no_results(&live_query, total_filtered_items, total_store_items);
    let show_keys_section = state.active_tab != KeychainTab::Identities
        && should_show_key_section(state.identities.len(), total_key_items);
    let show_identities_section = state.active_tab != KeychainTab::Certificates
        && should_show_identity_section(
            state.identities.len(),
            filtered_identities.len(),
            total_key_items,
            &live_query,
        );

    let search_on_change =
        view_text_callback(cx, on_action.clone(), KeychainAction::SetSearchQuery);

    let weak_import = cx.entity().downgrade();
    let on_import = on_action.clone();
    let weak_menu = cx.entity().downgrade();
    let on_menu_toggle = on_action.clone();
    let weak_cert = cx.entity().downgrade();
    let on_cert = on_action.clone();
    let weak_new_ident = cx.entity().downgrade();
    let on_new_ident = on_action.clone();
    let weak_view = cx.entity().downgrade();
    let on_view_toggle = on_action.clone();

    let (key_well_bg, key_well_fg) = entity_well_colors(tokens, 0x0891b2, 0x22d3ee);
    let (cert_well_bg, cert_well_fg) = entity_well_colors(tokens, 0x0d9488, 0x2dd4bf);
    let (ident_well_bg, ident_well_fg) = entity_well_colors(tokens, 0x059669, 0x34d399);

    let on_esc = on_action.clone();
    let has_pending_delete = state.pending_delete.is_some();
    let has_open_popover = state.aside_menu_open || state.new_key_menu_open
        || state.context_menu.is_some()
        || state.draft_identity_cred_popover_open;
    let has_open_aside = state.aside.is_some();
    let software_pending = state.software_request.is_some();
    let picker_open = state.export_picker.is_some();
    let picker_menu_open = state.export_picker.as_ref().is_some_and(TargetPicker::has_open_menu);

    div()
        .id("vault-keychain-view")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                if picker_open && !host_editor_open {
                    let action = if picker_menu_open { HostPickerAction::DismissMenu } else { HostPickerAction::Close };
                    on_esc(v, KeychainAction::ExportPicker(action), w, cx);
                    cx.stop_propagation();
                } else if has_pending_delete {
                    on_esc(v, KeychainAction::CancelDelete, w, cx);
                } else if has_open_popover {
                    on_esc(v, KeychainAction::ClosePopovers, w, cx);
                } else if has_open_aside && !software_pending {
                    remove_vault_editor_prefix(w.window_handle().window_id(), KEYCHAIN_FORM_PREFIX, cx);
                    on_esc(v, KeychainAction::CloseAside, w, cx);
                }
            }
        }))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                // Official VaultPageHeader (`KeychainManager.tsx:597-670`)
                .child(
                    netcatty_ui::vault::vault_toolbar(ui.border)
                        .id("keychain-page-header")
                        // Electron draws its divider over the 8px padding.
                        .pb(px(7.))
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        // Left action cluster: unified split `+ New Key` `v` + `Import Certificate` + `New Identity`
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                .items_center()
                                .gap(px(4.0))
                                .flex_wrap()
                                .child(
                                    div()
                                        .id("keychain-new-key-split")
                                        .h(px(40.0))
                                        .rounded(px(RADIUS_MD))
                                        .bg(netcatty_ui::vault::toolbar_fill(fg, false))
                                        .text_color(fg)
                                        .flex()
                                        .flex_row()
                                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                        .items_center()
                                        .child(
                                            div()
                                                .id("keychain-import-btn")
                                                .debug_selector(||"keychain-import-btn".into())
                                                .role(Role::Button).aria_label(messages.text("keychain.panel.newKey"))
                                                .h_full()
                                                .px(px(12.0))
                                                .rounded_l(px(RADIUS_MD))
                                                .flex()
                                                .flex_row()
                                                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                                .items_center()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .hover(move |s| s.bg(netcatty_ui::vault::toolbar_fill(fg, true)))
                                                .on_click(move |_, window, cx| {
                                                    remove_vault_editor_prefix(window.window_handle().window_id(),
                                                        KEYCHAIN_FORM_PREFIX,
                                                        cx,
                                                    );
                                                    if let Some(view) = weak_import.upgrade() {
                                                        let cb = on_import.clone();
                                                        view.update(cx, |v, cx| {
                                                            cb(
                                                                v,
                                                                KeychainAction::OpenAside(
                                                                    KeychainAside::Import,
                                                                ),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                })
                                                .child(Icon::new(IconName::Plus).size(px(14.0)))
                                                .child(messages.text("keychain.panel.newKey")),
                                        )
                                        .child(
                                            div()
                                                .id("keychain-new-key-chevron")
                                                .debug_selector(|| "keychain-new-key-chevron".into())
                                                .role(Role::Button).aria_label("New key options")
                                                .h_full()
                                                .px(px(8.0))
                                                .rounded_r(px(RADIUS_MD))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(netcatty_ui::vault::toolbar_fill(fg, true)))
                                                .on_click(move |_, window, cx| {
                                                    if let Some(view) = weak_menu.upgrade() {
                                                        let cb = on_menu_toggle.clone();
                                                        view.update(cx, |v, cx| {
                                                            cb(
                                                                v,
                                                                KeychainAction::ToggleNewKeyMenu,
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                })
                                                .child(
                                                    Icon::new(IconName::ChevronDown).size(px(14.0)),
                                                ),
                                        ),
                                )
                                .child(
                                    NcButton::new("keychain-import-cert-btn", &ui)
                                        .variant(NcButtonVariant::VaultHeader)
                                        .font_size(px(14.))
                                        .icon_size(px(14.))
                                        .size(NcButtonSize::Default)
                                        .icon(IconName::BadgeCheck)
                                        .accessibility_label(messages.text("keychain.action.importCertificate"))
                        .label(messages.text("keychain.action.importCertificate"))
                                        .on_click(move |_, window, cx| {
                                            remove_vault_editor_prefix(window.window_handle().window_id(), KEYCHAIN_FORM_PREFIX, cx);
                                            if let Some(view) = weak_cert.upgrade() {
                                                let cb = on_cert.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(
                                                        v,
                                                        KeychainAction::OpenAside(
                                                            KeychainAside::Import,
                                                        ),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                )
                                .child(
                                    NcButton::new("keychain-new-identity-btn", &ui)
                                        .variant(NcButtonVariant::VaultHeader)
                                        .font_size(px(14.))
                                        .icon_size(px(14.))
                                        .size(NcButtonSize::Default)
                                        .icon(IconName::UserPlus)
                                        .label(messages.text("keychain.action.newIdentity"))
                                        .accessibility_label(messages.text("keychain.action.newIdentity"))
                                        .on_click(move |_, window, cx| {
                                            remove_vault_editor_prefix(window.window_handle().window_id(), KEYCHAIN_FORM_PREFIX, cx);
                                            if let Some(view) = weak_new_ident.upgrade() {
                                                let cb = on_new_ident.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(
                                                        v,
                                                        KeychainAction::OpenAside(
                                                            KeychainAside::Identity(None),
                                                        ),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                ),
                        )
                        // Right cluster: Search (hidden while aside open, `KeychainManager.tsx:656`) + View Mode toggle
                        .child(
                            div()
                                .when(!messages.is_rtl(), |row| row.ml_auto())
                                .flex()
                                .flex_row()
                                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .when(!aside_open, |row| {
                                    row.child(
                                        div()
                                            .id("keychain-search-filter").debug_selector(|| "keychain-search-filter".into())
                                            .w(px(256.0))
                                            .child(
                                                VaultLiveInput::new(
                                                    search_key,
                                                    state.search_query.clone(),
                                                    messages.text("common.searchPlaceholder"),
                                                    &ui,
                                                )
                                                .size(NcInputSize::VaultSearch)
                                                .cleanable(true)
                                                .on_change(search_on_change),
                                            ),
                                    )
                                })
                                .child(crate::chrome::vault::aside::choice::view_mode_menu(
                                    "keychain-view-mode",
                                    state.list_mode,
                                    &ui,
                                    move |window, cx| {
                                        if let Some(view) = weak_view.upgrade() {
                                            let cb = on_view_toggle.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, KeychainAction::ToggleListMode, window, cx);
                                            });
                                        }
                                    },
                                )),
                        ),
                )
                // Official New Key dropdown popover (`KeychainManager.tsx:612-627`):
                // `w-44` (176px) containing ONLY `Generate Key`, toggle on 2nd click + outside click / Esc.
                .when(state.new_key_menu_open, |this| {
                    let weak_dismiss = cx.entity().downgrade();
                    let cb_dismiss = on_action.clone();
                    let weak_gen = cx.entity().downgrade();
                    let cb_gen = on_action.clone();
                    let hover_bg = ui.accent;
                    this.child(render_popover_dismiss_backdrop(
                        "keychain-new-key-backdrop",
                        move |window, cx| {
                            if let Some(view) = weak_dismiss.upgrade() {
                                let cb = cb_dismiss.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, KeychainAction::ClosePopovers, window, cx);
                                });
                            }
                        },
                    ))
                    .child(
                        div()
                            .absolute()
                            .when(!messages.is_rtl(), |el| el.left(px(16.)))
                            .when(messages.is_rtl(), |el| el.right(px(16.)))
                            .top(px(8. + 40. + 4.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                NcPopover::new("keychain-new-key-menu", &ui)
                                    .width(176.0)
                                    .p(4.)
                                    .shadow_md()
                                    .child(
                                        div()
                                            .id("keychain-menu-generate")
                                            .debug_selector(|| "keychain-menu-generate".into())
                                            .role(Role::Button).aria_label(messages.text("keychain.action.generateKey"))
                                            .w_full()
                                            .px(px(16.0))
                                            .h(px(40.0))
                                            .rounded(px(RADIUS_MD))
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover_bg))
                                            .on_click(move |_, window, cx| {
                                                UiInputRegistry::remove_prefix(window.window_handle().window_id(),
                                                    KEYCHAIN_FORM_PREFIX,
                                                    cx,
                                                );
                                                if let Some(view) = weak_gen.upgrade() {
                                                    let cb = cb_gen.clone();
                                                    view.update(cx, |v, cx| {
                                                        cb(
                                                            v,
                                                            KeychainAction::OpenAside(
                                                                KeychainAside::Generate,
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }
                                            })
                                            .flex()
                                            .flex_row()
                                            .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                            .items_center()
                                            .gap(px(8.0))
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(fg)
                                            .child(
                                                Icon::new(IconName::Key)
                                                    .size(px(14.0))
                                                    .text_color(fg),
                                            )
                                            .child(messages.text("keychain.action.generateKey")),
                                    ),
                            ),
                    )
                })
                // Status banner
                .when_some(state.status_banner.as_ref(), |el, msg| {
                    el.child(
                        div()
                            .id("keychain-status")
                            .role(Role::Status)
                            .aria_label(msg.clone())
                            .mx(px(16.0))
                            .mt(px(10.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .bg(ui.primary.alpha(0.10))
                            .border_1()
                            .border_color(ui.primary.alpha(0.28))
                            .text_size(px(12.0))
                            .text_color(fg)
                            .child(msg.clone()),
                    )
                })
                // Scrollable Keys + Identities sections
                .child(
                    render_keychain_scroll_body(
                        tokens, &ui, state, fg, muted, list_hover_bg, grid_cols,
                        &live_query, filtered_keys, filtered_identities,
                        total_key_items, total_store_items, show_search_no_results,
                        show_keys_section, show_identities_section,
                        key_well_bg, key_well_fg, cert_well_bg, cert_well_fg,
                        ident_well_bg, ident_well_fg, on_action.clone(), cx,
                    ),
                ),
        )
        // Official Resizable NcAsidePanel (`ResizeTarget::VaultUtilityAside`)
        .when_some(state.aside.filter(|_| !host_editor_open), |this, aside| {
            if let Some(picker) = state.export_picker.as_ref().filter(|_| matches!(aside,KeychainAside::ExportToHost(_))) {
                let choose = on_action.clone();
                return this.child(host_picker::render(input_owner, picker,state.export_picker_revision,state.export_host.as_slice(),&[],
                    custom_groups,host_groups,ungrouped_hosts,&ui,move|view,a,w,cx|choose(view,KeychainAction::ExportPicker(a),w,cx),cx));
            }
            let dragging = resize_snap
                .active_drag
                .is_some_and(|d| d.target == ResizeTarget::VaultUtilityAside);
            let cb_aside = on_action.clone();
            // The aside owns its divider. Overlay the resize target in the
            // trailing gutter without shrinking the grid or drawing a second line.
            let handle = resize_drag_handle(
                "keychain-aside-resize-handle",
                ResizeTarget::VaultUtilityAside,
                aside_w,
                0.0,
            )
            .w(px(6.))
            .ml(px(-6.))
            .h_full()
            .flex_none()
            .when(dragging, |el| el.bg(tokens.primary.alpha(0.24)))
            .hover(|style| style.bg(tokens.border.alpha(0.5)));
            this.child(handle)
            .child(render_keychain_aside(input_owner, &to_ui_tokens(&tokens.security_surface()), state, host_groups, ungrouped_hosts, aside, aside_w, cb_aside, cx))
        })
        // Right-click context menu (`KeyCard.tsx:96-114`)
        .when_some(state.context_menu.clone(), |this, menu| {
            let weak_dismiss = cx.entity().downgrade();
            let cb_dismiss = on_action.clone();
            let (mx, my) = menu.position;
            let mut entries: Vec<NcContextMenuEntry> = Vec::new();
            let copy_menu_entry = |id: String, available: bool| {
                let weak = cx.entity().downgrade();
                let cb = on_action.clone();
                NcContextMenuEntry::item("kc-ctx-copy", messages.text("action.copyPublicKey"))
                    .with_icon(IconName::Copy)
                    .disabled(!available)
                    .on_click(move |_, w, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |v, cx| cb(v, KeychainAction::CopyPublicKey(id.clone()), w, cx));
                        }
                    })
            };
            match menu.target {
                KeychainContextTarget::Key(idx) => {
                    if let Some(k) = state.keys.get(idx) {
                        let has_pub = has_exportable_public_key(Some(k.public_key.as_str()));
                        let weak_exp = cx.entity().downgrade();
                        let cb_exp = on_action.clone();
                        let weak_edit = cx.entity().downgrade();
                        let cb_edit = on_action.clone();
                        let weak_del = cx.entity().downgrade();
                        let cb_del = on_action.clone();
                        let key_id_del = k.id.clone();

                        let old_export = matches!(state.aside, Some(KeychainAside::ExportToHost(_)))
                            .then_some(state.form_rev);
                        entries.push(copy_menu_entry(k.id.clone(), has_pub));
                        entries.push(
                            NcContextMenuEntry::item("kc-ctx-export", messages.text("action.keyExport"))
                                .with_icon(IconName::ExternalLink)
                                .on_click(move |_, window, cx| {
                                    if let Some(rev) = old_export {
                                        let prefix = format!("{KEYCHAIN_FORM_PREFIX}{rev}.export.");
                                        remove_vault_editor_prefix(window.window_handle().window_id(), &prefix, cx);
                                    }
                                    if let Some(view) = weak_exp.upgrade() {
                                        let cb = cb_exp.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                KeychainAction::OpenAside(
                                                    KeychainAside::ExportToHost(idx),
                                                ),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        );
                        entries.push(
                            NcContextMenuEntry::item("kc-ctx-edit", messages.text("action.edit"))
                                .with_icon(IconName::Pencil)
                                .on_click(view_cards::edit_key_card(
                                    idx, old_export.is_some(), weak_edit, cb_edit,
                                )),
                        );
                        entries.push(NcContextMenuEntry::Separator);
                        entries.push(
                            NcContextMenuEntry::item("kc-ctx-delete", messages.text("action.delete"))
                                .with_icon(IconName::Trash)
                                .destructive()
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_del.upgrade() {
                                        let cb = cb_del.clone();
                                        let id = key_id_del.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                KeychainAction::RequestDeleteKey(id),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        );
                    }
                }
                KeychainContextTarget::Identity(idx) => {
                    if let Some(ident) = state.identities.get(idx) {
                        let weak_edit = cx.entity().downgrade();
                        let cb_edit = on_action.clone();
                        let weak_del = cx.entity().downgrade();
                        let cb_del = on_action.clone();
                        let ident_id = ident.id.clone();

                        entries.push(
                            NcContextMenuEntry::item("kc-ctx-ident-edit", messages.text("action.edit"))
                                .with_icon(IconName::Pencil)
                                .on_click(move |_, window, cx| {
                                    remove_vault_editor_prefix(window.window_handle().window_id(), KEYCHAIN_FORM_PREFIX, cx);
                                    if let Some(view) = weak_edit.upgrade() {
                                        let cb = cb_edit.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                KeychainAction::OpenAside(
                                                    KeychainAside::Identity(Some(idx)),
                                                ),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        );
                        entries.push(NcContextMenuEntry::Separator);
                        entries.push(
                            NcContextMenuEntry::item("kc-ctx-ident-delete", messages.text("common.delete"))
                                .with_icon(IconName::Trash)
                                .destructive()
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_del.upgrade() {
                                        let cb = cb_del.clone();
                                        let id = ident_id.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                KeychainAction::RequestDeleteIdentity(id),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        );
                    }
                }
            }

            let dismiss = move |window: &mut Window, cx: &mut App| {
                if let Some(view) = weak_dismiss.upgrade() {
                    let cb = cb_dismiss.clone();
                    view.update(cx, |v, cx| {
                        cb(v, KeychainAction::ClosePopovers, window, cx);
                    });
                }
            };
            this.child(render_popover_dismiss_backdrop("keychain-context-backdrop", dismiss.clone()))
            .child(
                NcContextMenu::new("keychain-context-menu", entries, &ui)
                    .standard_rows(14.)
                    .min_w(128.)
                    .position(mx, my)
                    .on_close(dismiss),
            )
        })
        // VaultDeleteConfirmDialog (`KeychainManager.tsx:1049-1059`)
        .when_some(state.pending_delete.clone(), |this, pending| {
            use crate::chrome::vault::aside::{
                VaultDeleteConfirmDialogProps, render_generic_vault_delete_confirm_dialog,
            };
            let name = match &pending {
                PendingKeychainDelete::Key { label, .. }
                | PendingKeychainDelete::Identity { label, .. } => label.as_str(),
            };
            let props = VaultDeleteConfirmDialogProps {
                title: messages.format("vault.deleteConfirm.title", &[("name", name)]),
                description: messages.text("vault.deleteConfirm.desc").into(),
                confirm_label: messages.text("common.delete").into(),
                disabled: false,
            };
            let confirm = on_action.clone();
            let cancel = on_action.clone();
            this.child(render_generic_vault_delete_confirm_dialog(
                tokens, &props, None,
                move |v, w, cx| confirm(v, KeychainAction::ConfirmPendingDelete, w, cx),
                move |v, w, cx| cancel(v, KeychainAction::CancelDelete, w, cx),
                cx,
            ))
        })
}

