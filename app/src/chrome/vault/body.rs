use super::*;

pub(super) fn view_mode_icon(mode: VaultViewMode) -> IconName {
    match mode {
        VaultViewMode::Grid => IconName::LayoutGrid,
        VaultViewMode::List => IconName::List,
        VaultViewMode::Tree => IconName::Network,
    }
}

pub(super) fn sort_mode_icon(mode: VaultSortMode) -> IconName {
    match mode {
        VaultSortMode::Manual => IconName::GripVertical,
        VaultSortMode::Az => IconName::ArrowUpNarrowWide,
        VaultSortMode::Za => IconName::ArrowDownWideNarrow,
        VaultSortMode::Newest => IconName::Calendar,
        VaultSortMode::Oldest => IconName::CalendarClock,
        VaultSortMode::Group => IconName::FolderTree,
        VaultSortMode::Ip => IconName::Network,
    }
}

pub(crate) fn sync_host_editor_catalog(input_owner: gpui_kit::WindowId, subpages: &VaultSubpagesState, all_tags: &[String], cx: &mut App) {
        // HostDetailsPanel and GroupDetailsPanel use the saved category.
        // Only IdentityPanel reclassifies a key after a certificate is attached.
        use netcatty_domain::models::KeyCategory;
        let catalog = &subpages.keychain;
        let (certs, keys): (Vec<_>, Vec<_>) = catalog.keys.iter()
            .filter(|key| key.category != KeyCategory::Identity)
            .map(|k| SshKeyPickerItem {
                id: k.id.clone(),
                label: k.label.clone(),
                key_type: k.key_type.clone(),
                key_size: catalog.key_sizes.get(&k.id).copied(),
                is_certificate: k.category == KeyCategory::Certificate,
            })
            .partition(|item| item.is_certificate);
        let identities: Vec<(String, String, String)> = subpages
            .keychain
            .identities
            .iter()
            .map(|i| (i.id.clone(),i.label.clone(), i.username.clone()))
            .collect();
        HostAsideInteractiveState::sync_vault_catalog(input_owner,
            keys,
            certs,
            identities,
            all_tags.to_vec(),
            cx,
        );
}

pub(crate) fn visible_inline_host_editor_width(
    chosen: f32,
    viewport_width: f32,
    sidebar_width: f32,
    tokens: &NetcattyTokens,
) -> f32 {
    let shadow = to_ui_tokens(tokens).card_shadow();
    let stage_inset = px(8.0).max(netcatty_ui::tokens::shadow_outsets(&shadow).right);
    let surface_borders = 2.0;
    let host_area = host_collection::VAULT_HOST_GRID_MIN_CARD_WIDTH + 32.0;
    chosen.min((viewport_width - sidebar_width - stage_inset.as_f32() - surface_borders - host_area).max(0.0))
}

pub(crate) fn render_host_editor_panel<V: 'static>(
    input_owner: gpui_kit::WindowId,
    kind: VaultAsideKind,
    tokens: &NetcattyTokens,
    host: &HostAsideView<'_>,
    local: &LocalShellAsideView<'_>,
    group: &str,
    viewport_width: f32,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Div {
    let resize = ResizeLayoutGlobal::snapshot(input_owner, cx);
    let dragging = resize.active_drag.is_some_and(|d| d.target == ResizeTarget::VaultAside);
    div().relative().h_full().min_h_0().flex_shrink_0().occlude()
        .child(match kind {
            VaultAsideKind::Host => render_host_details_aside(input_owner, tokens, host, on_action, cx).into_any_element(),
            VaultAsideKind::LocalShell => render_local_shell_aside(input_owner, tokens, local, on_action, cx).into_any_element(),
            VaultAsideKind::Group => render_group_details_aside(input_owner, tokens, group, host, on_action, cx).into_any_element(),
            VaultAsideKind::Serial => render_serial_host_aside(input_owner, tokens, host, on_action, cx).into_any_element(),
        })
        .child(crate::ui_bridge::resize_drag_handle(
            "vault-aside-resize-handle", ResizeTarget::VaultAside, host.width, viewport_width,
        )
            .role(Role::Splitter)
            .aria_orientation(Orientation::Vertical)
            .aria_label(crate::chrome::i18n::Messages::current(cx).text("vault.panel.resizeWidth"))
            .absolute()
            .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |el| el.right(px(-4.)))
            .when(!netcatty_ui::i18n::Messages::current(cx).is_rtl(), |el| el.left(px(-4.)))
            .top_0().bottom_0().w(px(8.))
            .flex().items_center().justify_center().group("host-editor-resizer")
            .child(div().h_full().w(px(1.)).my(px(8.))
                .when(dragging, |line| line.bg(tokens.primary.alpha(0.7)))
                .group_hover("host-editor-resizer", |line| line.bg(tokens.border.alpha(0.7)))))
}

fn render_plugin_vault_page(
    plugin_page: &sidebar::PluginVaultNavDescriptor,
    is_host_aside_open: bool,
    tokens: &NetcattyTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ui = &to_ui_tokens(tokens);
    let view_id = plugin_page.plugin_view_id.clone();
    crate::runtime::plugin_host_views::ensure_view(&plugin_page.plugin_id, &view_id, cx);
    let content = crate::chrome::plugins::remote_surface::render_mounted_view(&view_id, ui, window, cx);
    // Match Electron `PluginVaultPages.tsx`: full-bleed plugin surface with no
    // redundant host title bar above the plugin's own header/workbench.
    div()
        .id("plugin-vault-page")
        .debug_selector(|| "plugin-vault-page".into())
        .flex_1()
        .min_w_0()
        .min_h_0()
        .size_full()
        .rounded_l(px(VAULT_SURFACE_RADIUS - 1.0))
        .when(!is_host_aside_open, |d| {
            d.rounded_r(px(VAULT_SURFACE_RADIUS - 1.0))
        })
        .flex()
        .flex_row()
        .overflow_hidden()
        .child(div().flex().flex_col().flex_1().min_w_0().h_full().overflow_hidden().child(content))
        .when_some(crate::runtime::plugin_host_views::assistant(&view_id, cx), |page, panel| {
            panel.update(cx, |this, _| this.tokens = *tokens);
            page.child(panel)
        })
        .into_any_element()
}

pub fn render_vault_view<V: 'static>(
    input_owner: gpui_kit::WindowId,
    props: &VaultRenderProps<'_>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    if props.active_aside.is_some() {
        sync_host_editor_catalog(input_owner, props.subpages, props.all_tags, cx);
    }

    let tokens = props.tokens;
    let ui = to_ui_tokens(tokens);
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let rtl = messages.is_rtl();
    let loading = netcatty_domain::profile_directory::profile_detached();
    let loading_view = || div()
        .id("vault-loading")
        .flex_1().flex().items_center().justify_center()
        .text_sm().text_color(tokens.muted_foreground)
        .child(messages.text("profile.loading"));
    let resize_state = ResizeLayoutGlobal::snapshot(input_owner, cx);
    let is_host_aside_open = props.active_aside.is_some();
    let sidebar_w = resize_state.dims.vault_sidebar_width;
    let plugin_page = sidebar::VaultNavSidebarPrefs::for_window(input_owner, cx).selected_plugin_page().cloned();
    let full_bleed = plugin_page.is_some();
    let aside_w = if is_host_aside_open {
        props.host_aside.width
    } else {
        0.0
    };
    let is_sidebar_dragging = resize_state
        .active_drag
        .is_some_and(|d| d.target == ResizeTarget::VaultSidebar);
    let available_grid_w = (props.viewport_width - sidebar_w - aside_w - 48.0).max(240.0);
    let grid_cols = compute_grid_columns(available_grid_w);

    let total_hosts = props
        .groups
        .iter()
        .map(|g| g.hosts.len())
        .sum::<usize>()
        + props.ungrouped_hosts.len();

    let surface_shadow = vec![BoxShadow::new(px(0.0), px(1.0), black().alpha(0.05)).blur_radius(px(2.0))];
    let paint = netcatty_ui::tokens::shadow_outsets(&surface_shadow);
    div()
        .id("vault-view")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(if props.translucent_window {
            transparent_black()
        } else {
            tokens.secondary
        })
        .flex()
        .flex_row()
        .when(rtl, |row| row.flex_row_reverse())
        .overflow_hidden()
        // 1. Left VaultNavSidebar + official vertical resize handle (`VaultViewLayout.tsx:913-924`)
        // Always mounted even when collapsed at 56px so the user can drag-expand back out (`02a-064`).
        .child(render_vault_nav_sidebar(
            input_owner,
            tokens,
            props.nav_section,
            props.sidebar_collapsed,
            on_action.clone(),
            cx,
        ))
        // 2. Right vault stage (`pr-2 pb-2`) + rounded-xl bordered surface with official `shadow-sm`
        .child(
            div()
                .id("vault-stage")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .pr(px(8.0).max(paint.right))
                .pb(px(8.0).max(paint.bottom))
                .flex()
                .child(
                    div()
                        .id("vault-surface")
                        .debug_selector(|| "vault-surface".into())
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .rounded(px(VAULT_SURFACE_RADIUS))
                        .bg(tokens.background)
                        .border_1()
                        .border_color(tokens.border.alpha(0.60))
                        .shadow(surface_shadow)
                        .flex()
                        .flex_row()
                        .when(rtl, |row| row.flex_row_reverse())
                        .overflow_hidden()
                        // Main content column (rounded_l so GPUI rectangular overflow clip never paints
                        // a 90-degree top-left corner over `vault-surface`'s 12px curve!)
                        .child(
                            div()
                                .id("vault-main")
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .h_full()
                                .rounded_l(px(VAULT_SURFACE_RADIUS - 1.0))
                                .when(!is_host_aside_open, |d| {
                                    d.rounded_r(px(VAULT_SURFACE_RADIUS - 1.0))
                                })
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(if let Some(plugin_page) = plugin_page {
                                    render_plugin_vault_page(
                                        &plugin_page,
                                        is_host_aside_open,
                                        tokens,
                                        window,
                                        cx,
                                    )
                                } else {
                                    match props.nav_section {
                                    VaultNavSection::Hosts => div()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .overflow_hidden()
                                        .child(render_vault_hosts_header(input_owner,
                                            props,
                                            props.active_aside.is_some_and(VaultAsideKind::collapses_host_toolbar),
                                            on_action.clone(),
                                            cx,
                                        ))
                                        .when(loading, |column| column.child(loading_view()))
                                        .when(!loading, |column| column.children(render_vault_host_collection(input_owner,
                                            tokens,
                                            props.groups,
                                            props.custom_groups,
                                            props.tree_hosts,
                                            props.group_configs,
                                            &props.managed_groups,
                                            props.ungrouped_hosts,
                                            props.host_meta,
                                            props.search_matches,
                                            props.viewport, props.list_focus, props.focused_item,
                                            props.show_recent_hosts,props.only_ungrouped_at_root,
                                            props.view_mode,
                                            props.sort_mode,
                                            props.search_query,
                                            props.selected_tags,
                                            props.selected_group_path,
                                            props.tree_expanded_paths,
                                            props.multi_select_mode,
                                            props.selected_host_ids,
                                            props.live_session_count,
                                            grid_cols,
                                            on_action.clone(),
                                            window,
                                            cx,
                                        )))
                                        .into_any_element(),
                                    _ if loading => loading_view().into_any_element(),
                                    VaultNavSection::Keychain => {
                                        let cb = on_action.clone();
                                        render_keychain_view(input_owner,
                                            tokens,
                                            &props.subpages.keychain,
                                            props.viewport_width,
                                            is_host_aside_open,
                                            props.custom_groups,
                                            props.groups,
                                            props.ungrouped_hosts,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(
                                                        VaultSubpageAction::Keychain(a),
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .into_any_element()
                                    }
                                    VaultNavSection::Proxies => {
                                        let cb = on_action.clone();
                                        render_proxies_view(input_owner,
                                            tokens,
                                            &props.subpages.proxies,
                                            props.viewport_width,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(
                                                        VaultSubpageAction::Proxies(a),
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .into_any_element()
                                    }
                                    VaultNavSection::PortForwarding => {
                                        let cb = on_action.clone();
                                        render_port_forwarding_view(input_owner,
                                            tokens,
                                            &props.subpages.port_forwarding,
                                            props.viewport_width,
                                            is_host_aside_open,
                                            props.custom_groups,
                                            props.groups,
                                            props.ungrouped_hosts,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(
                                                        VaultSubpageAction::PortForward(a),
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .into_any_element()
                                    }
                                    VaultNavSection::Scripts => {
                                        let cb = on_action.clone();
                                        render_snippets_view(input_owner, props.viewport_width, props.viewport_width - sidebar_w - aside_w,
                                            tokens,
                                            &props.subpages.snippets,
                                            is_host_aside_open,
                                            props.custom_groups,
                                            props.groups,
                                            props.ungrouped_hosts,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(
                                                        VaultSubpageAction::Snippets(a),
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .into_any_element()
                                    }
                                    VaultNavSection::Notes => {
                                        let cb = on_action.clone();
                                        render_notes_view(input_owner,
                                            tokens,
                                            &props.subpages.notes,
                                            notes::NoteHostSource(props.groups, props.ungrouped_hosts),
                                            notes::NotesSurface::Vault,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(
                                                        VaultSubpageAction::Notes(a),
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .into_any_element()
                                    }
                                    VaultNavSection::KnownHosts => {
                                        let cb = on_action.clone();
                                        render_known_hosts_view(input_owner,
                                            tokens,
                                            &props.subpages.known_hosts,
                                            props.viewport_width,
                                            grid_cols,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(
                                                        VaultSubpageAction::KnownHosts(a),
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .into_any_element()
                                    }
                                    VaultNavSection::Logs => {
                                        let cb = on_action.clone();
                                        render_connection_logs_view(
                                            tokens,
                                            &props.subpages.logs,
                                            move |v, a, w, cx| {
                                                cb(
                                                    v,
                                                    VaultAction::Subpage(VaultSubpageAction::Logs(
                                                        a,
                                                    )),
                                                    w,
                                                    cx,
                                                );
                                            },
                                                cx,
                                            )
                                            .into_any_element()
                                        }
                                    }
                                }),
                        )
                        // The inline editor shares the host surface and its left resize handle.
                        .when_some(props.active_aside, |this, aside_kind| {
                            this.child(render_host_editor_panel(input_owner, aside_kind, tokens, props.host_aside,
                                props.local_shell_aside, props.editing_group_path.unwrap_or_default(),
                                props.viewport_width, on_action.clone(), cx))
                        })
                        // Clip all 4 corner spandrels of `vault-surface` to `VAULT_SURFACE_RADIUS`
                        // right before `vault-surface`'s 1px rounded border paints on top, so
                        // full-bleed plugin surfaces (Monitor, Database, SplitPane, status bars)
                        // never bleed sharp 90° corners outside the rounded surface.
                        .when(!props.translucent_window, |this| {
                            this.child(
                                crate::chrome::plugins::remote_surface::render_rounded_surface_corner_mask(
                                    VAULT_SURFACE_RADIUS,
                                    1.0,
                                    tokens.secondary,
                                ),
                            )
                        })
                        // Floating dropdown overlay in a deferred top layer (`priority 10`) so it
                        // ALWAYS renders above every card, section title, and header!
                        .when_some(props.active_dropdown, |this, dropdown| {
                            this.child(
                                deferred(render_dropdown_overlay(
                                    props,
                                    dropdown,
                                    on_action.clone(),
                                    cx,
                                ))
                                .with_priority(10),
                            )
                        }),
                ),
        )
        // Full-bleed pages may have their own controls flush with the edge.
        // Keep the whole resize target on the navigation side in that case.
        .child(
            crate::ui_bridge::resize_drag_handle(
                "vault-sidebar-resize-handle",
                ResizeTarget::VaultSidebar,
                sidebar_w,
                props.viewport_width,
            )
            .absolute()
            .when(rtl, |el| el.right(px(sidebar_w - if full_bleed { 8. } else { 4. })))
            .when(!rtl, |el| el.left(px(sidebar_w - if full_bleed { 8. } else { 4. })))
            .top_0()
            .bottom_0()
            .w(px(8.))
            .group("vault-nav-divider")
            .flex()
            .when(full_bleed && !rtl, |d| d.justify_end())
            .when(!full_bleed, |d| d.justify_center())
            .py(px(8.))
            .child(div().w(px(1.)).h_full().when(is_sidebar_dragging, |line| {
                line.bg(tokens.primary.alpha(0.70))
            }).when(!is_sidebar_dragging, |line| {
                line.group_hover("vault-nav-divider", |style| style.bg(tokens.border.alpha(0.70)))
            })),
        )
        .when(props.active_aside == Some(VaultAsideKind::Host), |view| {
            view.children(aside::authenticator::render(input_owner, tokens, cx))
        })
        // Modal dialogs overlay (New Group / Import / Export / Serial)
        .when_some(props.active_modal, |this, modal| {
            this.child(render_vault_modal(input_owner,
                tokens,
                modal,
                props.new_group_input,
                props.new_group_parent,
                total_hosts,
                props.viewport_width,
                props.import_step,
                props.plugin_import,
                props.import_destination,
                props.groups,
                on_action.clone(),
                cx,
            ))
        })
        .when_some(props.import_progress, |view, progress| {
            view.child(import_dialog::render_progress_panel(
                progress,
                &ui,
                window,
                on_action.clone(),
                cx,
            ))
        })
        // Vault interactive overlay dialogs (QuickConnect / RenameGroup / DeleteGroup / MoveSelected)
        .children(render_vault_ui_overlays(input_owner, props, on_action, cx))
}

#[cfg(test)]
mod vault_plugin_frame_tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    struct PluginSurfaceHarness {
        page: sidebar::PluginVaultNavDescriptor,
        tokens: NetcattyTokens,
    }

    impl Render for PluginSurfaceHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let _ui = to_ui_tokens(&self.tokens);
            div()
                .size_full()
                .bg(self.tokens.secondary)
                .p(px(8.0))
                .flex()
                .child(
                    div()
                        .id("vault-surface")
                        .debug_selector(|| "vault-surface".into())
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .rounded(px(VAULT_SURFACE_RADIUS))
                        .bg(self.tokens.background)
                        .border_1()
                        .border_color(self.tokens.border.alpha(0.60))
                        .flex()
                        .flex_row()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("vault-main")
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .h_full()
                                .rounded_l(px(VAULT_SURFACE_RADIUS - 1.0))
                                .rounded_r(px(VAULT_SURFACE_RADIUS - 1.0))
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(render_plugin_vault_page(&self.page, false, &self.tokens, window, cx)),
                        )
                        .child(
                            crate::chrome::plugins::remote_surface::render_rounded_surface_corner_mask(
                                VAULT_SURFACE_RADIUS,
                                1.0,
                                self.tokens.secondary,
                            ),
                        ),
                )
        }
    }

    #[::core::prelude::v1::test]
    fn vault_plugin_page_has_no_top_title_bar_and_clips_rounded_corners() {
        let mut app = TestAppContext::single();
        let tokens = NetcattyTokens::midnight();
        let page = sidebar::PluginVaultNavDescriptor {
            nav_id: "plugin-vault:demo.monitor".into(),
            plugin_id: "demo.monitor.plugin".into(),
            plugin_view_id: "demo.monitor".into(),
            plugin_name: "Demo Monitor".into(),
            label: "Monitor".into(),
            icon: IconName::Gauge,
            badge: None,
        };
        let (_view, ui) = app.add_window_view(|_, _| PluginSurfaceHarness {
            page,
            tokens: tokens.clone(),
        });
        ui.update(|w, cx| w.render_frame(cx));

        let surface = ui.debug_bounds("vault-surface").expect("vault-surface bounds");
        let plugin_page = ui.debug_bounds("plugin-vault-page").expect("plugin-vault-page bounds");
        let content = ui
            .debug_bounds("plugin-host-drawn-demo.monitor")
            .expect("plugin-host-drawn bounds");

        // Issue #3: No redundant 56px top title bar — plugin content starts flush with page top.
        assert_eq!(content.top(), plugin_page.top());
        assert_eq!(content.size.height, plugin_page.size.height);

        // Issue #2: Plugin page stays strictly inside vault-surface's 1px border (no overflow).
        assert!(plugin_page.left() >= surface.left() + px(1.0));
        assert!(plugin_page.right() <= surface.right() - px(1.0));
        assert!(plugin_page.top() >= surface.top() + px(1.0));
        assert!(plugin_page.bottom() <= surface.bottom() - px(1.0));

        // Issue #2: Corner-spandrel mask quad paints with outer secondary color & exact 12px/23.5px radii
        // inside vault-surface's inner clip so full-bleed plugin panes cannot bleed sharp corners.
        ui.update(|w, _| {
            let scale = w.scale_factor();
            let mask = w.painted_quads().into_iter().find(|q| {
                q.background.is_transparent()
                    && q.border_color == tokens.secondary
                    && (q.border_widths.top.0 - VAULT_SURFACE_RADIUS * scale).abs() < 0.5
                    && (q.corner_radii.bottom_left.0 - (VAULT_SURFACE_RADIUS * 2.0 - 0.5) * scale)
                        .abs()
                        < 0.5
                    && (q.corner_radii.bottom_right.0 - (VAULT_SURFACE_RADIUS * 2.0 - 0.5) * scale)
                        .abs()
                        < 0.5
            });
            let mask = mask.expect("expected rounded-surface corner-spandrel mask quad");
            let expected_center_x = (surface.left().as_f32() + VAULT_SURFACE_RADIUS) * scale;
            let expected_center_y = (surface.top().as_f32() + VAULT_SURFACE_RADIUS) * scale;
            assert!(
                ((mask.bounds.origin.x.0 + mask.corner_radii.top_left.0) - expected_center_x).abs()
                    < 0.5
            );
            assert!(
                ((mask.bounds.origin.y.0 + mask.corner_radii.top_left.0) - expected_center_y).abs()
                    < 0.5
            );
        });
    }
}
