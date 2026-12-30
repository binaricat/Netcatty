use super::*;
use netcatty_ui::vault::{toolbar_fill, vault_toolbar};

pub(super) fn render_vault_hosts_header<V: 'static>(
    input_owner: gpui_kit::WindowId,
    props: &VaultRenderProps<'_>,
    is_host_aside_open: bool,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tokens = props.tokens;
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let secondary_btn_bg = toolbar_fill(fg, false);
    let secondary_btn_hover = toolbar_fill(fg, true);

    let on_clear = on_action.clone();
    let on_enter_connect = on_action.clone();
    let on_connect_click = on_action.clone();
    let on_view_dd = on_action.clone();
    let on_tag_dd = on_action.clone();
    let on_sort_dd = on_action.clone();
    let on_multi = on_action.clone();
    let on_new_host = on_action.clone();
    let on_new_host_dd = on_action.clone();
    let on_terminal = on_action.clone();
    let on_serial_key = on_action.clone();
    let on_serial = on_action;

    let has_search = !props.search_query.is_empty();
    let has_tags = !props.selected_tags.is_empty();
    let is_search_quick_connect = is_quick_connect_input(props.search_query);
    let (connect_bg, connect_fg, connect_hover) = if is_search_quick_connect {
        (tokens.primary, tokens.primary_foreground, tokens.primary.alpha(0.90))
    } else {
        (fg.alpha(0.05), fg, fg.alpha(0.10))
    };
    let search_query_for_enter = props.search_query.to_string();
    let search_input_for_clear = props.search_input.clone();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let connect_label = messages.text("vault.hosts.connect").to_owned();

    vault_toolbar(tokens.border)
        .when(messages.is_rtl(), |row| row.flex_row_reverse())
        .id("vault-hosts-header")
        .child(
            div()
                .id("vault-search-box")
                .flex_1()
                .min_w(px(100.0))
                .rounded(px(8.0))
                .when(is_search_quick_connect, |el| {
                    el.debug_selector(|| "vault-search-box-quick-connect".into())
                        .border_1()
                        .border_color(tokens.primary.alpha(0.5))
                        .shadow(vec![gpui_kit::BoxShadow::new(
                            px(0.0),
                            px(0.0),
                            tokens.primary.alpha(0.20),
                        )
                        .blur_radius(px(0.0))
                        .spread_radius(px(1.0))])
                })
                .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "enter"
                        && is_quick_connect_input(&search_query_for_enter)
                    {
                        cx.stop_propagation();
                        on_enter_connect(view, VaultAction::TriggerConnect, window, cx);
                    }
                }))
                .child({
                    let input = netcatty_forms::NcInput::new(props.search_input, &to_ui_tokens(tokens))
                        .size(NcInputSize::VaultSearch);
                    if has_search {
                        input.trailing(
                            div()
                                .flex()
                                .flex_row()
                                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                .items_center()
                                .gap(px(4.0))
                                .flex_shrink_0()
                                .when(is_search_quick_connect, |adorn| {
                                    adorn.child(
                                        div()
                                            .debug_selector(|| "vault-search-quick-connect-zap".into())
                                            .flex()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::Zap)
                                                    .size(px(14.0))
                                                    .text_color(tokens.primary),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .id("vault-search-clear")
                                        .debug_selector(|| "vault-search-clear".into())
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .flex_shrink_0()
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_color(muted)
                                        .hover(move |s| s.bg(secondary_btn_hover).text_color(fg))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            on_clear(view, VaultAction::ClearSearch, window, cx);
                                            search_input_for_clear.update(cx, |s, cx| {
                                                s.focus(window, cx);
                                            });
                                        }))
                                        .child(Icon::new(IconName::X).size(px(14.0))),
                                ),
                        )
                    } else {
                        input
                    }
                }),
        )
        .child(
            div()
                .id("vault-connect-btn")
                .debug_selector(|| "vault-connect-btn".into())
                .h(px(40.0))
                .px(px(if is_search_quick_connect { 16.0 } else { 12.0 }))
                .flex_shrink_0()
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .bg(connect_bg)
                .text_color(connect_fg)
                .hover(move |s| s.bg(connect_hover))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_connect_click(view, VaultAction::TriggerConnect, window, cx);
                }))
                .child(connect_label),
        )
        // 3. View mode, tag filter, sort, and multi-select controls (`gap-1`, `rounded-md`)
        .child(
            div()
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                // View mode dropdown trigger (`LayoutGrid` / `List` / `Network` + `ChevronDown`)
                .child(
                    div()
                        .id("vault-view-mode-trigger")
                        .debug_selector(|| "vault-view-mode-trigger".into())
                        .relative()
                        .child(props.dropdown_anchors.track(VaultDropdown::ViewMode, props.active_dropdown == Some(VaultDropdown::ViewMode)))
                        .h(px(40.0))
                        .w(px(40.0))
                        .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .cursor_pointer()
                        .when(props.active_dropdown == Some(VaultDropdown::ViewMode), |this| {
                            this.bg(secondary_btn_hover).text_color(fg)
                        })
                        .when(props.active_dropdown != Some(VaultDropdown::ViewMode), |this| {
                            this.text_color(fg)
                                .hover(move |s| s.bg(secondary_btn_hover).text_color(fg))
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_view_dd(
                                view,
                                VaultAction::ToggleDropdown(VaultDropdown::ViewMode),
                                window,
                                cx,
                            );
                        }))
                        .child(Icon::new(view_mode_icon(props.view_mode)).size(px(16.0)))
                        .child(Icon::new(IconName::ChevronDown).size(px(10.0))),
                )
                // Tag filter trigger (`Tag` + `ChevronDown`)
                .child(
                    div()
                        .id("vault-tag-filter-trigger")
                        .debug_selector(|| "vault-tag-filter-trigger".into())
                        .relative()
                        .child(props.dropdown_anchors.track(VaultDropdown::TagFilter, props.active_dropdown == Some(VaultDropdown::TagFilter)))
                        .h(px(40.0))
                        .w(px(40.0))
                        .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .cursor_pointer()
                        .when(
                            has_tags || props.active_dropdown == Some(VaultDropdown::TagFilter),
                            |this| {
                                this.bg(secondary_btn_hover).text_color(if has_tags {
                                    tokens.primary
                                } else {
                                    fg
                                })
                            },
                        )
                        .when(
                            !has_tags && props.active_dropdown != Some(VaultDropdown::TagFilter),
                            |this| {
                                this.text_color(fg)
                                    .hover(move |s| s.bg(secondary_btn_hover).text_color(fg))
                            },
                        )
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_tag_dd(
                                view,
                                VaultAction::ToggleDropdown(VaultDropdown::TagFilter),
                                window,
                                cx,
                            );
                        }))
                        .child(Icon::new(IconName::Tag).size(px(14.0)))
                        .child(Icon::new(if props.active_dropdown == Some(VaultDropdown::TagFilter) { IconName::ChevronUp } else { IconName::ChevronDown }).size(px(10.0))),
                )
                // Sort dropdown trigger
                .child(
                    div()
                        .id("vault-sort-trigger")
                        .debug_selector(|| "vault-sort-trigger".into())
                        .relative()
                        .child(props.dropdown_anchors.track(VaultDropdown::Sort, props.active_dropdown == Some(VaultDropdown::Sort)))
                        .h(px(40.0))
                        .w(px(40.0))
                        .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .cursor_pointer()
                        .when(props.active_dropdown == Some(VaultDropdown::Sort), |this| {
                            this.bg(secondary_btn_hover).text_color(fg)
                        })
                        .when(props.active_dropdown != Some(VaultDropdown::Sort), |this| {
                            this.text_color(fg)
                                .hover(move |s| s.bg(secondary_btn_hover).text_color(fg))
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_sort_dd(
                                view,
                                VaultAction::ToggleDropdown(VaultDropdown::Sort),
                                window,
                                cx,
                            );
                        }))
                        .child(Icon::new(sort_mode_icon(props.sort_mode)).size(px(16.0)))
                        .child(Icon::new(if props.active_dropdown == Some(VaultDropdown::Sort) { IconName::ChevronUp } else { IconName::ChevronDown }).size(px(10.0))),
                )
                // Multi-select toggle (`SquareCheck` + Tooltip `"Multi-select"`)
                .child(
                    div()
                        .id("vault-multiselect-toggle")
                        .role(Role::Button).aria_label(messages.text("vault.hosts.multiSelect"))
                        .h(px(40.0))
                        .w(px(40.0))
                        .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .tooltip(|window, cx| netcatty_ui::controls::text_tooltip(crate::chrome::i18n::Messages::current(cx).text("vault.hosts.multiSelect")).build(window, cx))
                        .when(props.multi_select_mode, |this| {
                            this.bg(secondary_btn_hover).text_color(fg)
                        })
                        .when(!props.multi_select_mode, |this| {
                            this.text_color(fg)
                                .hover(move |s| s.bg(secondary_btn_hover).text_color(fg))
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            VaultUiOverlayState::clear_group_selection(input_owner, cx);
                            on_multi(view, VaultAction::ToggleMultiSelect, window, cx);
                        }))
                        .child(Icon::new(IconName::SquareCheckBig).size(px(16.0))),
                ),
        )
        // 4. Official New Host split button — auto collapses/expands with 200ms ease-in-out
        // animation when host details / new-host aside is open (`VaultViewLayout.tsx:1074`).
        .child({
            let (split_outer_r, split_left_r, split_right_r) = vault_new_host_split_radii();
            let new_host_wrapper = div()
                .id("vault-new-host-actions")
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .flex_shrink_0()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(
                    div()
                        .id("vault-new-host-split")
                        .h(px(40.0))
                        .flex_shrink_0()
                        .rounded(px(split_outer_r))
                        .overflow_hidden()
                        .bg(tokens.primary)
                        .text_color(tokens.primary_foreground)
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        // Main button: Plus + "New Host" (default SSH, `rounded-md rounded-r-none`)
                        .child(
                            div()
                                .id("vault-new-host-main")
                                .debug_selector(|| "vault-new-host-main".into())
                                .h_full()
                                .px(px(12.0))
                                .gap(px(8.0))
                                .rounded_tl(px(split_left_r))
                                .rounded_bl(px(split_left_r))
                                .flex()
                                .flex_row()
                                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                                .items_center()
                                .when(!is_host_aside_open, |el| {
                                    el.cursor_pointer().hover(move |s| s.bg(white().alpha(0.10)))
                                })
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if is_host_aside_open {
                                        return;
                                    }
                                    on_new_host(
                                        view,
                                        VaultAction::OpenNewHostAside(HostProtocol::Ssh),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(Icon::new(IconName::Plus).size(px(14.)))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .whitespace_nowrap()
                                        .child(messages.text("vault.hosts.newHost")),
                                ),
                        )
                        // Chevron dropdown trigger (`rounded-md rounded-l-none`)
                        .child(
                            div()
                                .id("vault-new-host-chevron")
                                .debug_selector(|| "vault-new-host-chevron".into())
                                .relative()
                                .child(props.dropdown_anchors.track(VaultDropdown::NewHost, props.active_dropdown == Some(VaultDropdown::NewHost)))
                                .h_full()
                                .px(px(8.0))
                                .border_l_1()
                                .border_color(tokens.primary_foreground.alpha(0.2))
                                .rounded_tr(px(split_right_r))
                                .rounded_br(px(split_right_r))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!is_host_aside_open, |el| {
                                    el.cursor_pointer().hover(move |s| s.bg(white().alpha(0.10)))
                                })
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if is_host_aside_open {
                                        return;
                                    }
                                    on_new_host_dd(
                                        view,
                                        VaultAction::ToggleDropdown(VaultDropdown::NewHost),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(Icon::new(IconName::ChevronDown).size(px(14.0))),
                        ),
                );

            let (max_w, opacity, ml) = toolbar_collapse_metrics_from_openness(
                props.toolbar_openness,
                VAULT_NEW_HOST_EXPANDED_MAX_W,
                VAULT_HEADER_GAP,
            );
            new_host_wrapper
                .max_w(px(max_w))
                .when(max_w <= 0.5, |el| el.w(px(0.0)))
                .opacity(opacity)
                .ml(px(ml))
        })
        // 5. Terminal + Serial buttons — auto collapse/expand together with New Host
        // (`VaultViewLayout.tsx:1182`: `max-w-[320px]` <-> `max-w-0`, 200ms ease-in-out).
        .child({
            let terminal_label = messages.text("common.terminal").to_owned();
            let serial_label = messages.text("serial.button");
            let session_wrapper = div()
                .id("vault-session-actions")
                .debug_selector(|| "vault-session-actions".into())
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .gap(px(VAULT_HEADER_GAP))
                .flex_shrink_0()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(
                    div()
                        .id("vault-terminal-btn")
                        .debug_selector(|| "vault-terminal-btn".into())
                        .h(px(40.0))
                        .px(px(12.0))
                        .gap(px(16.0))
                        .flex_shrink_0()
                        .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                        .bg(secondary_btn_bg)
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .when(!is_host_aside_open, |el| {
                            el.cursor_pointer().hover(move |s| s.bg(secondary_btn_hover))
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if is_host_aside_open {
                                return;
                            }
                            on_terminal(view, VaultAction::OpenLocalTerminal, window, cx);
                        }))
                        .child(Icon::new(IconName::SquareTerminal).size(px(14.0)))
                        .child(
                            div()
                                .whitespace_nowrap()
                                .debug_selector({
                                    let label = terminal_label.clone();
                                    move || format!("vault-terminal-label-{label}").into()
                                })
                                .child(terminal_label),
                        ),
                )
                .child(
                    div()
                        .id("vault-serial-btn")
                        .debug_selector(|| "vault-serial-btn".into())
                        .role(Role::Button).aria_label(serial_label)
                        .when(!is_host_aside_open, |el| el.focusable().tab_index(0))
                        .h(px(40.0))
                        .px(px(12.0))
                        .gap(px(16.0))
                        .flex_shrink_0()
                        .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                        .bg(secondary_btn_bg)
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .when(!is_host_aside_open, |el| {
                            el.cursor_pointer().hover(move |s| s.bg(secondary_btn_hover))
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if is_host_aside_open {
                                return;
                            }
                            on_serial(view, VaultAction::OpenModal(VaultModal::Serial), window, cx);
                        }))
                        .on_key_down(cx.listener(move |view, event: &gpui_kit::KeyDownEvent, window, cx| {
                            if !is_host_aside_open && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                cx.stop_propagation();
                                on_serial_key(view, VaultAction::OpenModal(VaultModal::Serial), window, cx);
                            }
                        }))
                        .child(Icon::new(IconName::Usb).size(px(14.0)))
                        .child(div().whitespace_nowrap().child(serial_label)),
                );

            let (max_w, opacity, ml) = toolbar_collapse_metrics_from_openness(
                props.toolbar_openness,
                VAULT_SESSION_ACTIONS_EXPANDED_MAX_W,
                VAULT_HEADER_GAP,
            );
            session_wrapper
                .max_w(px(max_w))
                .when(max_w <= 0.5, |el| el.w(px(0.0)))
                .opacity(opacity)
                .ml(px(ml))
        })
}

pub(super) fn render_multi_select_bar<V: 'static>(
    input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    selected_hosts_count: usize,
    selected_groups_count: usize,
    select_all: VaultAction,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.secondary;
    let on_all = on_action.clone();
    let on_clear = on_action.clone();
    let on_bulk_conn = on_action.clone();
    let on_bulk_del = on_action.clone();
    let on_close = on_action;
    let total_selected = selected_hosts_count + selected_groups_count;
    let summary_text = messages.format(
        "vault.hosts.selectedSummary",
        &[
            ("hosts", &selected_hosts_count.to_string()),
            ("groups", &selected_groups_count.to_string()),
        ],
    );

    div()
        .id("vault-multi-select-bar")
        .debug_selector(|| "vault-multi-select-bar".into())
        .w_full()
        .px(px(16.0))
        .py(px(6.0))
        .bg(tokens.background)
        .border_b_1()
        .border_color(tokens.border.alpha(0.40))
        .flex()
        .flex_row()
        .when(messages.is_rtl(), |row| row.flex_row_reverse())
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .debug_selector(|| "vault-multi-select-summary".into())
                .text_size(px(12.0))
                .text_color(muted)
                .child(summary_text),
        )
        .child(div().flex_1())
        .child(
            div()
                .id("vault-select-all-btn")
                .debug_selector(|| "vault-select-all-btn".into())
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_all(view, select_all.clone(), window, cx);
                }))
                .child(messages.text("vault.hosts.selectAll")),
        )
        .child(
            div()
                .id("vault-deselect-all-btn")
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    VaultUiOverlayState::clear_group_selection(input_owner, cx);
                    on_clear(view, VaultAction::ClearSelection, window, cx);
                    on_clear(view, VaultAction::ToggleMultiSelect, window, cx);
                }))
                .child(messages.text("vault.hosts.deselectAll")),
        )
        // Connect Selected (N) — always visible, primary fill, disabled when 0 (`VaultViewLayout.tsx:1259-1270`)
        .child(
            div()
                .id("vault-bulk-connect-btn")
                .debug_selector(|| "vault-bulk-connect-btn".into())
                .h(px(28.0))
                .px(px(8.0))
                .gap(px(4.0))
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .bg(tokens.primary)
                .text_color(tokens.primary_foreground)
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .when(selected_hosts_count == 0, |b| b.opacity(0.45))
                .when(selected_hosts_count > 0, |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(tokens.primary.alpha(0.90)))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            VaultUiOverlayState::clear_group_selection(input_owner, cx);
                            on_bulk_conn(view, VaultAction::BulkConnectSelected, window, cx);
                        }))
                })
                .child(Icon::new(IconName::Plug).size(px(12.0)))
                .child(messages.format("vault.hosts.connectSelected", &[("count", &selected_hosts_count.to_string())])),
        )
        // Move Selected (N) (`VaultViewLayout.tsx:1271-1283`)
        .child(
            div()
                .id("vault-bulk-move-btn")
                .role(Role::Button).aria_label(messages.format("vault.hosts.moveSelected", &[("count", &selected_hosts_count.to_string())]))
                .debug_selector(|| "vault-bulk-move-btn".into())
                .h(px(28.0))
                .px(px(8.0))
                .gap(px(4.0))
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .bg(tokens.secondary)
                .text_color(fg)
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .when(selected_hosts_count == 0, |b| b.opacity(0.45))
                .when(selected_hosts_count > 0, |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(tokens.secondary.alpha(0.80)))
                        .on_click(move |_, _, cx| {
                            VaultUiOverlayState::open_move_hosts(input_owner, cx);
                        })
                })
                .child(Icon::new(IconName::FolderTree).size(px(12.0)))
                .child(messages.format("vault.hosts.moveSelected", &[("count", &selected_hosts_count.to_string())])),
        )
        // Delete Selected (N) (`VaultViewLayout.tsx:1284-1305`)
        .child(
            div()
                .id("vault-bulk-delete-btn")
                .debug_selector(|| "vault-bulk-delete-btn".into())
                .h(px(28.0))
                .px(px(8.0))
                .gap(px(4.0))
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .bg(tokens.destructive)
                .text_color(white())
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .when(total_selected == 0, |b| b.opacity(0.45))
                .when(total_selected > 0, |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(tokens.destructive.alpha(0.90)))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let overlay = VaultUiOverlayState::snapshot(input_owner, cx);
                            if overlay.selected_group_paths.is_empty() {
                                on_bulk_del(view, VaultAction::BulkDeleteSelected, window, cx);
                            } else {
                                let paths: Vec<String> =
                                    overlay.selected_group_paths.into_iter().collect();
                                on_bulk_del(view,VaultAction::RequestRemoveGroups(paths,true),window,cx);
                            }
                        }))
                })
                .child(Icon::new(IconName::Trash).size(px(12.0)))
                .child(messages.format("vault.hosts.deleteSelected", &[("count", &total_selected.to_string())])),
        )
        .child(
            div()
                .id("vault-close-multiselect-btn")
                .w(px(28.0))
                .h(px(28.0))
                .rounded(px(VAULT_TOOLBAR_BUTTON_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    VaultUiOverlayState::clear_group_selection(input_owner, cx);
                    on_close(view, VaultAction::ToggleMultiSelect, window, cx);
                }))
                .child(Icon::new(IconName::X).size(px(12.0))),
        )
}

