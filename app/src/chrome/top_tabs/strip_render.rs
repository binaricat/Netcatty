use super::*;

#[allow(clippy::too_many_arguments)]
pub fn render_top_tabs<V: 'static>(
    tokens: &NetcattyTokens,
    tabs: &[WorkTabItem],
    tab_avatar: impl Fn(&WorkTabItem, &App) -> TabAvatar,
    editor_tabs: &[EditorTopTabItem],
    order: &[String],
    active_tab_id: &str,
    show_host_tree_chrome: bool,
    sidebar_open: bool,
    tree_fraction: f32,
    root_tabs_anim_gen: u64,
    transfer_badge: super::super::sftp::global_center::Badge,
    sync_status: &super::super::overlays::SyncPopoverSummary,
    sync_trigger:Rc<Cell<Option<Bounds<Pixels>>>>,
    transfer_trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    controls_trigger: Rc<Cell<Option<Bounds<Pixels>>>>,
    tabs_scroll_handle: &ScrollHandle,
    active_scroll: &scroll::ActiveTabScroll,
    overflow_menu: &crate::chrome::overlays::TabOverflowMenu,
    active_popover: Option<TopBarPopover>,
    app_lock_enabled: bool,
    drag_pending: &Rc<Cell<bool>>,
    on_action: impl Fn(&mut V, TopTabsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    window: &Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let sizing = netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx);
    let tab_height = sizing.top_tab_height();
    let utility_icon_px = sizing.utility_icon_size();
    let height = titlebar_height(cx);
    let show_sftp_tab = cx.try_global::<crate::chrome::vault::HostListPreferences>().is_none_or(|prefs| prefs.show_sftp_tab);
    let show_shortcut_badges = cx.try_global::<shortcuts::NumberShortcuts>().is_some_and(|prefs|prefs.show_badges(window.modifiers()));
    let shell_only = cx.try_global::<crate::chrome::vault::HostListPreferences>().is_some_and(|p|p.shell_only_tab_numbers);
    let targets = shortcut_tabs(order.iter().map(String::as_str), shell_only, show_sftp_tab);
    let shortcut = |id: &str| if show_shortcut_badges { targets.iter().position(|entry|entry == id).map(|i|i+1) } else { None };
    let overflow_menu_open = active_popover == Some(TopBarPopover::TabOverflow);
    let transfers_open = active_popover == Some(TopBarPopover::TransferCenter);
    let sync_open = active_popover == Some(TopBarPopover::SyncStatus);
    let quick_controls_open = active_popover == Some(TopBarPopover::QuickControls);
    let hover_bg = tokens.foreground.alpha(0.10);
    let active_fg = tokens.top_tabs_fg;
    let muted_fg = tokens.top_tabs_muted;
    let root_tabs_compact = show_host_tree_chrome;
    let left_padding = top_tabs_left_padding(cfg!(target_os = "macos"), window.is_fullscreen());
    let live_host_tree_w = ResizeLayoutGlobal::snapshot(window.window_handle().window_id(), cx).dims.host_tree_width;
    let gutter_w = host_tree_tab_gutter_width_for(
        show_host_tree_chrome,
        true,
        left_padding,
        live_host_tree_w,
        show_sftp_tab,
    ) * tree_fraction;

    let reduced_motion = cx.reduce_motion();
    let mut motion = active_scroll.motion();
    let frame = motion.sample(
        cx.background_executor().now(), order, show_host_tree_chrome, gutter_w, reduced_motion,
    );
    let gutter_w = frame.gutter;
    // The remaining width is resolved by flex layout, just like measuring
    // toggleRight in TopTabs.tsx. It automatically follows root label widths,
    // the SFTP preference, fullscreen padding and the clipped button.
    let cluster_min = if show_host_tree_chrome && tree_fraction > 0. {
        (live_host_tree_w * tree_fraction - left_padding).max(0.)
    } else { 0. };
    let is_client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });
    // On macOS, native traffic lights provide window controls. On real Linux windows, only draw
    // custom caption buttons when client-side decorations are active so server-decorated windows
    // do not get duplicate controls. On Windows (where gpui-windows returns the trait default
    // `Decorations::Server` even for custom titlebars) and in `TestPlatform` unit tests (where
    // `TestWindow` defaults to `Decorations::Server`), keep custom controls enabled.
    let show_window_controls = if cfg!(target_os = "macos") {
        false
    } else if cfg!(target_os = "linux") && !cfg!(test) {
        is_client_decorated
    } else {
        true
    };
    let is_maximized = window.is_maximized();
    let viewport_width: f32 = window.viewport_size().width.into();
    let scroll_offset_x: f32 = tabs_scroll_handle.offset().x.into();
    let scroll_max_x: f32 = tabs_scroll_handle.max_offset().x.into();
    let plugin_menu = crate::shell::application_menu_button(tokens, window, cx, |open, toggle, cx| {
        render_clickable_utility_icon_button(
            "plugin-application-menu", IconName::Puzzle, utility_icon_px, muted_fg, hover_bg, open, toggle, cx,
        )
    });
    let plugin_width = if plugin_menu.is_some() { sizing.utility_button_size() + 2. } else { 0. };
    let overflow = compute_top_tabs_overflow_for(
        viewport_width - plugin_width - frame.width,
        left_padding,
        root_tabs_compact,
        show_sftp_tab,
        false, // Animated button width already subtracted above.
        gutter_w,
        show_window_controls,
        order.len(),
        scroll_offset_x,
        scroll_max_x,
        sizing,
    );

    let drag_out = drag_pending.clone();
    let drag_down = drag_pending.clone();
    let drag_up = drag_pending.clone();
    let drag_move = drag_pending.clone();

    let on_select_vault = on_action.clone();
    let on_select_sftp = on_action.clone();
    let on_toggle_sb = on_action.clone();
    let on_toggle_press = on_action.clone();
    let on_add_tab = on_action.clone();
    let on_overflow = on_action.clone();
    let on_transfers = on_action.clone();
    let on_ai = on_action.clone();
    let on_sync = on_action.clone();
    let on_lock = on_action.clone();
    let on_qc = on_action.clone();
    let on_settings = on_action.clone();
    let total_tabs = order.len();
    let shift = cx.try_global::<TopTabDragHover>()
        .filter(|_| cx.has_active_drag())
        .and_then(|drag| drag.sibling_shift(order));
    let work: std::collections::HashMap<_, _> = tabs.iter().map(|t| (t.id.as_str(),t)).collect();
    let mut names = std::collections::HashMap::new();
    for tab in editor_tabs { *names.entry(tab.file_name.as_str()).or_insert(0usize) += 1; }
    let editors: std::collections::HashMap<_, _> = editor_tabs.iter().map(|t| (t.id.as_str(), t)).collect();
    let wheel_scroll_handle = tabs_scroll_handle.clone();
    let measured_scroll=tabs_scroll_handle.clone();
    let scroll_state=active_scroll.clone();
    let scroll_id=active_tab_id.to_owned();
    let scroll_index=order.iter().position(|id|id==active_tab_id);

    let top_tabs_bg = tokens.top_tabs_bg;
    if let Some(registry) = cx.try_global::<TopTabBounds>() {
        registry.window_width.set(window.viewport_size().width);
        let live: Vec<String> = tabs
            .iter()
            .map(|tab| tab.id.clone())
            .chain(editor_tabs.iter().map(|tab| tab.id.clone()))
            .chain(order.iter().filter(|id|id.starts_with(crate::runtime::plugin_host_views::overlay::PREFIX)).cloned())
            .collect();
        registry.retain(&live);
    }
    if !cx.has_active_drag()
        && cx
            .try_global::<TopTabDragHover>()
            .is_some_and(|s| s.dragged_id.is_some() || s.hover.is_some())
    {
        cx.set_global(TopTabDragHover::default());
    }
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let host_tree_tooltip = SharedString::from(messages.text(if sidebar_open {
        "terminal.layer.hostTree.collapse"
    } else {
        "terminal.layer.hostTree.expand"
    }));
    let add_tab_tooltip = SharedString::from(messages.text("topTabs.openQuickSwitcher"));
    let overflow_tooltip = SharedString::from(messages.text("topTabs.moreTabs"));
    let transfers_tooltip = SharedString::from(messages.text("sftp.transferCenter.title"));
    let sync_tooltip = SharedString::from(messages.text("sync.cloudSync"));

    div()
        .id("top-tabs-root").debug_selector(||"top-tabs-root".into())
        .w_full()
        .h(px(height))
        .flex_shrink_0()
        .bg(tokens.top_tabs_bg)
        .text_color(tokens.top_tabs_fg)
        .flex()
        .flex_row()
        .items_end()
        .pl(px(left_padding))
        .pr(px(if show_window_controls { 0.0 } else { 12.0 }))
        // Titlebar drag & double-click maximize/restore on empty regions
        .on_mouse_down_out(move |_, _, _| {
            drag_out.set(false);
        })
        .on_mouse_down(MouseButton::Left, move |_, window, _| {
            drag_down.set(!window.default_prevented());
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| {
            drag_up.set(false);
        })
        .on_mouse_move(move |event, window, cx| {
            if event.pressed_button != Some(MouseButton::Left) {
                drag_move.set(false);
                return;
            }
            if drag_move.replace(false) {
                cx.stop_active_drag(window);
                window.start_window_move();
            }
        })
        .on_click(|event, window, _cx| {
            if event.click_count() == 2 {
                #[cfg(target_os = "macos")]
                window.titlebar_double_click();
                #[cfg(not(target_os = "macos"))]
                crate::main_window::zoom(window, _cx);
            }
        })
        .when(cfg!(target_os = "linux") && is_client_decorated, |this| {
            this.on_mouse_down(MouseButton::Right, |event, window, _| {
                if !window.default_prevented() {
                    window.show_window_menu(event.position);
                }
            })
        })
        // Fixed left root tabs: Vaults & SFTP
        .child(
            div()
                .flex()
                .flex_row()
                .items_end()
                .flex_shrink_0()
                .child(render_root_tab(
                    "root-tab-vault",
                    "Vaults",
                    shortcut(VAULT_TAB_ID),
                    IconName::FolderLock,
                    active_tab_id == VAULT_TAB_ID,
                    true, // Official Vaults tab keeps flat active state (`suppressActiveBg`)
                    root_tabs_compact,
                    root_tabs_anim_gen,
                    tokens,
                    move |view, window, cx| {
                        on_select_vault(
                            view,
                            TopTabsAction::SelectTab(VAULT_TAB_ID.to_string()),
                            window,
                            cx,
                        );
                    },
                    cx,
                ))
                .when(show_sftp_tab, |row| row.child(render_root_tab(
                    "root-tab-sftp",
                    "SFTP",
                    shortcut(SFTP_TAB_ID),
                    IconName::Folder,
                    active_tab_id == SFTP_TAB_ID,
                    false,
                    root_tabs_compact,
                    root_tabs_anim_gen,
                    tokens,
                    move |view, window, cx| {
                        on_select_sftp(
                            view,
                            TopTabsAction::SelectTab(SFTP_TAB_ID.to_string()),
                            window,
                            cx,
                        );
                    },
                    cx,
                )))
                .h_full()
                .min_w(px(cluster_min))
                // Host tree sidebar toggle button (only on session/work tabs, matching TopTabs.tsx)
                .when(show_host_tree_chrome, |this| {
                    let host_tree_aria = host_tree_tooltip.clone();
                    let host_tree_tip = host_tree_tooltip.clone();
                    this.child(
                        div()
                            .id("top-tabs-host-tree-toggle").debug_selector(||"top-tabs-host-tree-toggle".into())
                            .role(Role::Button).tab_index(0)
                            .aria_label(host_tree_aria)
                            .tooltip(move |w, cx| {
                                netcatty_ui::controls::text_tooltip(host_tree_tip.clone())
                                    .build(w, cx)
                            })
                            .h(px(tab_height))
                            .w(px(frame.width.max(1.)))
                            .opacity(frame.opacity)
                            .overflow_hidden()
                            .flex_shrink_0()
                            .rounded_none()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(move |view, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                on_toggle_press(view, TopTabsAction::ToggleSidebar, window, cx);
                            }))
                            .on_mouse_down(MouseButton::Right, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                if !matches!(event, ClickEvent::Mouse(_)) {
                                    on_toggle_sb(view, TopTabsAction::ToggleSidebar, window, cx);
                                }
                            }))
                            .child(host_tree_icon(if sidebar_open { active_fg } else { muted_fg }, tab_height, sizing.top_tab_icon_size())),
                    )
                })
                // The slot keeps collapsing after the active surface has changed.
                // Its outgoing icon must no longer catch clicks or participate in tab order.
                .when(!show_host_tree_chrome && frame.width > 0., |this| {
                    this.child(
                        div().debug_selector(|| "host-tree-toggle-exit".into())
                            .h(px(tab_height)).w(px(frame.width)).flex_shrink_0()
                            .opacity(frame.opacity).overflow_hidden().flex()
                            .child(host_tree_icon(if sidebar_open { active_fg } else { muted_fg }, tab_height, sizing.top_tab_icon_size())),
                    )
                })
                // On exit, the panel is already gone. Keep its outgoing spacer.
                .when(cluster_min > 0. || gutter_w > 0., |this| {
                    this.child(
                        div().id("host-tree-tab-gutter").debug_selector(|| "host-tree-tab-gutter".into())
                            .when(show_host_tree_chrome, |gap| gap.flex_grow(1.))
                            .when(!show_host_tree_chrome, |gap| gap.w(px(gutter_w)))
                            .h_full()
                            .flex_shrink_0()
                            .window_control_area(WindowControlArea::Drag),
                    )
                })
        )
        // Official `TopTabs.tsx:1255-1295`: scrollable tab viewport + permanent >=20px drag spacer OUTSIDE viewport
        .child(
            div()
                .relative()
                .min_w_0()
                .flex_1()
                .h_full()
                .flex()
                .flex_row()
                .items_end()
                .overflow_hidden()
                // Scrollable tab strip container with 36px left/right edge fades (`index.css:737-749`)
                .child(
                    div()
                        .relative()
                        .min_w_0()
                        .max_w_full()
                        .h_full()
                        .flex()
                        .flex_row()
                        .items_end()
                        .overflow_hidden()
                        .child(
                            div()
                                .on_children_prepainted(move |_,w,_|{
                                    if frame.running { w.request_animation_frame(); }
                                    scroll_state.follow(&scroll_id,scroll_index,&measured_scroll,w,reduced_motion);
                                })
                                .id("top-tab-scroll-viewport").debug_selector(||"top-tab-scroll-viewport".into())
                                .min_w_0()
                                .max_w_full()
                                .h_full()
                                .overflow_x_scroll()
                                .track_scroll(tabs_scroll_handle)
                                .flex()
                                .flex_row()
                                .items_end()
                                .on_drag_move::<TopTabDrag>(move |event, window, cx| {
                                    if !event.bounds.contains(&event.event.position)
                                        && cx
                                            .try_global::<TopTabDragHover>()
                                            .is_some_and(|s| s.hover.is_some())
                                    {
                                        let dragged_id = cx
                                            .try_global::<TopTabDragHover>()
                                            .and_then(|s| s.dragged_id.clone());
                                        cx.set_global(TopTabDragHover {
                                            dragged_id,
                                            hover: None,
                                        });
                                        window.refresh();
                                    }
                                })
                                .on_scroll(cx.listener(move |_, ev: &ScrollEvent, _, cx| {
                                    // Translate vertical wheel delta to horizontal scroll (`TopTabs.tsx:388-393`)
                                    let delta = ev.delta.pixel_delta(px(24.0));
                                    let dx: f32 = delta.x.into();
                                    let dy: f32 = delta.y.into();
                                    let max_x: f32 = wheel_scroll_handle.max_offset().x.into();
                                    if max_x > 0.0 && dy.abs() > 0.01 && dx.abs() < 0.01 {
                                        let cur_x: f32 = wheel_scroll_handle.offset().x.into();
                                        let next_x = (cur_x + dy).clamp(-max_x, 0.0);
                                        wheel_scroll_handle.set_offset(point(px(next_x), px(0.0)));
                                    }
                                    cx.notify();
                                }))
                                .children(order.iter().enumerate().filter_map(|(idx, id)| {
                                    let active = id == active_tab_id;
                                    // Electron keeps top-tab-enter during a reorder. Dropping
                                    // the transform on drag start would snap the source by up to 12px.
                                    let entry = motion.entering(id).then_some(frame.entry);
                                    let offset = shift.as_ref()
                                        .filter(|(range, _)| range.contains(&idx))
                                        .map(|(_, offset)| *offset);
                                    let tab = if let Some(plugin) = crate::runtime::plugin_host_views::overlay::tab(id,cx).cloned() {
                                        render_document_top_tab(DocumentTab::Plugin(id,&plugin), false, idx, total_tabs, offset, entry, shortcut(id), active, tokens, on_action.clone(), cx).into_any_element()
                                    } else if let Some(editor_id) = id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
                                        let ed = editors.get(editor_id)?;
                                        render_document_top_tab(DocumentTab::Editor(ed), names.get(ed.file_name.as_str()).copied().unwrap_or(0)>1, idx, total_tabs, offset, entry, shortcut(id), active, tokens, on_action.clone(), cx).into_any_element()
                                    } else {
                                        let tab = work.get(id.as_str())?;
                                        render_work_tab(tab, tab_avatar(tab, cx), idx, total_tabs, offset, entry, active, shortcut(id), tokens, on_action.clone(), cx).into_any_element()
                                    };
                                    // ScrollHandle derives the content span from its direct
                                    // children. Keep the slot still while the tab slides, so
                                    // the 12px translation cannot hide the trailing add button.
                                    Some(if entry.is_some() {
                                        div().flex().flex_shrink_0().child(tab).into_any_element()
                                    } else {
                                        tab
                                    })
                                }))
                                // "+" quick switcher button follows last tab ONLY when not overflowing (`TopTabs.tsx:1274`)
                                .when(!overflow.has_overflow, |el| {
                                    let add_aria = add_tab_tooltip.clone();
                                    let add_tip = add_tab_tooltip.clone();
                                    el.child(
                                        render_clickable_utility_icon_button(
                                            "top-tabs-add",
                                            IconName::Plus,
                                            sizing.top_tab_icon_size(),
                                            muted_fg,
                                            hover_bg,
                                            false,
                                            move |view, window, cx| {
                                                on_add_tab(
                                                    view,
                                                    TopTabsAction::OpenQuickSwitcher,
                                                    window,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .rounded_none()
                                        .role(Role::Button)
                                        .aria_label(add_aria)
                                        .tooltip(move |w, cx| {
                                            netcatty_ui::controls::text_tooltip(
                                                add_tip.clone(),
                                            )
                                            .build(w, cx)
                                        }),
                                    )
                                }),
                        )
                        // Left edge fade gradient when scrolled right (`--tab-fade-left: 36px`)
                        .when(overflow.can_scroll_left, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .bottom_0()
                                    .h(px(tab_height))
                                    .w(px(TOP_TABS_FADE_WIDTH_PX))
                                    .bg(linear_gradient(
                                        90.0,
                                        linear_color_stop(top_tabs_bg, 0.0),
                                        linear_color_stop(top_tabs_bg.alpha(0.0), 1.0),
                                    )),
                            )
                        })
                        // Right edge fade gradient when more tabs exist off-screen (`--tab-fade-right: 36px`)
                        .when(overflow.can_scroll_right, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .bottom_0()
                                    .h(px(tab_height))
                                    .w(px(TOP_TABS_FADE_WIDTH_PX))
                                    .bg(linear_gradient(
                                        90.0,
                                        linear_color_stop(top_tabs_bg.alpha(0.0), 0.0),
                                        linear_color_stop(top_tabs_bg, 1.0),
                                    )),
                            )
                        }),
                )
                // Unused drag space + permanent >=20px drag-handle gap so tabs NEVER collide into right controls!
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .window_control_area(WindowControlArea::Drag),
                )
                .child(
                    div()
                        .id("top-tabs-drag-spacer")
                        .w(px(TOP_TABS_MIN_DRAG_SPACER_PX))
                        .min_w(px(TOP_TABS_MIN_DRAG_SPACER_PX))
                        .h(px(tab_height))
                        .flex_shrink_0()
                        .window_control_area(WindowControlArea::Drag),
                ),
        )
        // Official `TopTabOverflowMenu` trigger (`h-7 w-5`, shown only when tabs overflow, `TopTabs.tsx:1300`)
        .when(overflow.has_overflow, |this| {
            let overflow_aria = overflow_tooltip.clone();
            let overflow_tip = overflow_tooltip.clone();
            let record_bounds = overflow_menu.trigger_bounds.clone();
            this.child(
                div()
                    .id("top-tabs-overflow-menu").debug_selector(||"top-tabs-overflow-menu".into())
                    .role(Role::Button)
                    .aria_label(overflow_aria)
                    .track_focus(&overflow_menu.trigger)
                    .focus(move |s| s.bg(hover_bg))
                    .aria_expanded(overflow_menu_open)
                    .tooltip(move |w, cx| {
                        netcatty_ui::controls::text_tooltip(overflow_tip.clone())
                            .build(w, cx)
                    })
                    .relative()
                    .h(px(tab_height))
                    .w(px(OVERFLOW_TRIGGER_WIDTH_PX))
                    .flex_shrink_0()
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(muted_fg)
                    .when(overflow_menu_open, |el| el.bg(hover_bg))
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        on_overflow(view, TopTabsAction::ToggleTabOverflowMenu, window, cx);
                    }))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                let previous = record_bounds.replace(Some(bounds));
                                if overflow_menu_open && previous != Some(bounds) {
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    )
                    .child(Icon::new(IconName::EllipsisVertical).size(px(14.0))),
            )
        })
        // Right utility controls cluster (tracks dynamic tab_height and utility_icon_px)
        .child(
            div()
                .id("top-tabs-utility-actions")
                .h(px(tab_height))
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(
                    {
                        let transfers_aria = transfers_tooltip.clone();
                        let transfers_tip = transfers_tooltip.clone();
                        div()
                            .id("top-tabs-transfers").debug_selector(|| "top-tabs-transfers".into())
                            .role(Role::Button)
                            .aria_label(transfers_aria)
                            .tooltip(move |w, cx| {
                                netcatty_ui::controls::text_tooltip(transfers_tip.clone())
                                    .build(w, cx)
                            })
                            .focusable()
                            .tab_index(0)
                            .relative()
                            .h(px(tab_height))
                            .w(px(tab_height))
                            .flex_shrink_0()
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(muted_fg)
                            .when(transfers_open, |el| el.bg(hover_bg))
                            .hover(move |s| s.bg(hover_bg))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                on_transfers(view, TopTabsAction::ToggleTransferCenter, window, cx);
                            }))
                            .child(canvas(move |bounds,w,_| {
                                let previous=transfer_trigger_bounds.replace(Some(bounds));
                                if transfers_open && previous!=Some(bounds) {w.request_animation_frame();}
                            },|_,_,_,_|{}).absolute().inset_0().size_full())
                            .child(Icon::new(IconName::ArrowDownUp).size(px((utility_icon_px - 1.0).max(12.0))))
                            .when(transfer_badge.count > 0, |el| el.child(
                                div().debug_selector(|| "top-tabs-transfer-badge".into())
                                    .absolute().top(px(-2.)).right(px(-2.))
                                    .min_w(px(12.)).h(px(12.)).px(px(2.)).rounded_full()
                                    .flex().items_center().justify_center().bg(tokens.primary)
                                    .text_color(tokens.primary_foreground).text_size(px(8.))
                                    .child(if transfer_badge.count > 99 { "99+".into() } else { transfer_badge.count.to_string() })
                            ))
                            .when(transfer_badge.attention, |el| el.child(
                                div().debug_selector(|| "top-tabs-transfer-attention".into())
                                    .absolute().top_0().right_0().size(px(8.)).rounded_full().bg(tokens.destructive)
                            ))
                    },
                )
                .child(render_clickable_utility_icon_button(
                    "top-tabs-ai",
                    IconName::Sparkles,
                    utility_icon_px,
                    muted_fg,
                    hover_bg,
                    false,
                    move |view, window, cx| {
                        on_ai(view, TopTabsAction::ToggleAiPanel, window, cx);
                    },
                    cx,
                ).role(Role::Button)
                 .aria_label(netcatty_ui::i18n::Messages::current(cx).text("topTabs.aiAssistant"))
                 .tooltip(|w, cx| netcatty_ui::controls::text_tooltip(
                     netcatty_ui::i18n::Messages::current(cx).text("topTabs.aiAssistant"),
                 ).build(w, cx)))
                .child({
                    let sync_aria = sync_tooltip.clone();
                    let sync_tip = sync_tooltip.clone();
                    let cloud = if sync_status.provider_name.is_some() { IconName::Cloud } else { IconName::CloudOff };
                    tab_items::render_utility_button(
                        "top-tabs-sync",
                        sync_status.icon("sync-trigger-spinner", cloud, 16., window),
                        muted_fg,
                        hover_bg,
                        sync_open,
                        move |view, window, cx| {
                            on_sync(view, TopTabsAction::ToggleSyncPopover, window, cx);
                        },
                        cx,
                    )
                    .role(Role::Button)
                    .aria_label(sync_aria)
                    .tooltip(move |w, cx| {
                        netcatty_ui::controls::text_tooltip(sync_tip.clone()).build(w, cx)
                    })
                    .relative()
                    .children(sync_status.indicator().map(|color| {
                        // 8px dot with a 2px outer ring (SyncStatusButton).
                        let dot = div().debug_selector(|| "top-tabs-sync-indicator".into())
                            .absolute().top_0().right_0().size(px(12.)).border_2()
                            .border_color(tokens.background).rounded_full().bg(color);
                        if sync_status.is_syncing && window.is_window_active() {
                            dot.with_animation(
                                "sync-dot-pulse",
                                Animation::new(Duration::from_secs(2)).repeat(),
                                |dot, phase| dot.opacity(0.75 + 0.25 * (phase * std::f32::consts::TAU).cos()),
                            ).into_any_element()
                        } else {
                            dot.into_any_element()
                        }
                    }))
                    .child(canvas(move |bounds, w, _| {
                        let old = sync_trigger.replace(Some(bounds));
                        if sync_open && old != Some(bounds) { w.request_animation_frame(); }
                    }, |_, _, _, _| {}).absolute().inset_0().size_full())
                })
                // Lock App utility button renders ONLY when App Lock is enabled (`TopTabs.tsx:1333-1348`)
                .when(app_lock_enabled, |bar| {
                    let lock_tooltip = SharedString::from(
                        netcatty_ui::i18n::Messages::current(cx).text("topTabs.lockApp"),
                    );
                    let lock_aria = lock_tooltip.clone();
                    bar.child(
                        render_clickable_utility_icon_button(
                            "top-tabs-lock",
                            IconName::Lock,
                            utility_icon_px,
                            muted_fg,
                            hover_bg,
                            false,
                            move |view, window, cx| {
                                on_lock(view, TopTabsAction::ToggleLockApp, window, cx);
                            },
                            cx,
                        )
                        .role(Role::Button)
                        .aria_label(lock_aria)
                        .tooltip(move |window, cx| {
                            netcatty_ui::controls::text_tooltip(lock_tooltip.clone())
                                .build(window, cx)
                        }),
                    )
                })
                .children(plugin_menu)
                .child({
                    let qc_tooltip = SharedString::from(
                        netcatty_ui::i18n::Messages::current(cx).text("topTabs.controlPanel"),
                    );
                    let qc_aria = qc_tooltip.clone();
                    render_clickable_utility_icon_button(
                        "top-tabs-quick-controls",
                        IconName::SlidersHorizontal,
                        utility_icon_px,
                        muted_fg,
                        hover_bg,
                        quick_controls_open,
                        move |view, window, cx| {
                            on_qc(view, TopTabsAction::ToggleQuickControls, window, cx);
                        },
                        cx,
                    )
                    .role(Role::Button)
                    .aria_expanded(quick_controls_open)
                    .aria_label(qc_aria)
                    .relative()
                    .child(canvas(move |bounds, window, _| {
                        let previous = controls_trigger.replace(Some(bounds));
                        if quick_controls_open && previous != Some(bounds) {
                            window.request_animation_frame();
                        }
                    }, |_, _, _, _| {}).absolute().inset_0().size_full())
                    .tooltip(move |window, cx| {
                        netcatty_ui::controls::text_tooltip(qc_tooltip.clone())
                            .build(window, cx)
                    })
                })
                .child(render_clickable_utility_icon_button(
                    "top-tabs-settings",
                    IconName::Settings,
                    utility_icon_px,
                    muted_fg,
                    hover_bg,
                    false,
                    move |view, window, cx| {
                        on_settings(view, TopTabsAction::OpenSettings, window, cx);
                    },
                    cx,
                ).role(Role::Button)
                 .aria_label(netcatty_ui::i18n::Messages::current(cx).text("topTabs.openSettings"))
                 .tooltip(|window, cx| netcatty_ui::controls::text_tooltip(
                     netcatty_ui::i18n::Messages::current(cx).text("topTabs.openSettings"),
                 ).build(window, cx))),
        )
        // Official macOS `w-2` (8px) trailing drag shim (`TopTabs.tsx:1379`)
        .when(cfg!(target_os = "macos") && !show_window_controls, |this| {
            this.child(
                div()
                    .w(px(TOP_TABS_MAC_RIGHT_SHIM_PX))
                    .h_full()
                    .flex_shrink_0()
                    .window_control_area(WindowControlArea::Drag),
            )
        })
        // Linux/Windows frameless window controls (min / max / close), matching `WindowControls`
        .when(show_window_controls, |this| {
            this.child(render_window_controls(tokens, is_maximized, height, tab_height))
        })
}


fn host_tree_icon(color: Hsla, btn_size: f32, icon_size: f32) -> impl IntoElement {
    div().size(px(btn_size)).flex_shrink_0()
        .flex().items_center().justify_center()
        .child(Icon::new(IconName::Menu).size(px(icon_size)).text_color(color))
}
