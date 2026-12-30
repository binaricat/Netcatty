use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::rc::Rc;

struct ProxyRowSnapshot {
    id: String,
    name: String,
    summary: String,
    icon: IconName,
    well_bg: Hsla,
    well_fg: Hsla,
    is_selected: bool,
    usage: String,
}

pub fn render_proxies_view<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    state: &ProxiesState,
    viewport_width: f32,
    on_action: impl Fn(&mut V, ProxiesAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let list_hover_bg = ui.secondary.alpha(0.60);
    // Electron `ProxyProfilesManager.tsx:505`: `grid-cols-1 md:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4`.
    let grid_cols: u16 = if viewport_width >= 1280.0 {
        4
    } else if viewport_width >= 1024.0 {
        3
    } else if viewport_width >= 768.0 {
        2
    } else {
        1
    };

    let search_key = format!("{PROXIES_SEARCH_PREFIX}{}", state.search_rev);
    let live_query = live_input_value(input_owner, &search_key, &state.search_query, cx);
    let query = live_query.trim().to_lowercase();

    let filtered_profiles: Vec<&ProxyProfileItem> = state
        .profiles
        .iter()
        .filter(|p| p.matches_query(&query))
        .collect();

    let editing_profile = state
        .editing_id
        .as_deref()
        .and_then(|id| state.profiles.iter().find(|p| p.id == id));

    let search_on_change =
        view_text_callback(cx, on_action.clone(), ProxiesAction::SetSearchQuery);

    let weak_create = cx.entity().downgrade();
    let on_create = on_action.clone();
    let weak_empty_create = cx.entity().downgrade();
    let on_empty_create = on_action.clone();
    let weak_view = cx.entity().downgrade();
    let on_view_toggle = on_action.clone();

    let on_esc = on_action.clone();
    let has_pending_delete = state.pending_delete.is_some();
    let has_context_menu = state.context_menu.is_some();
    let aside_open = state.aside_open;

    div()
        .id("vault-proxies-view")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                if has_pending_delete {
                    on_esc(v, ProxiesAction::CancelDelete, w, cx);
                } else if has_context_menu {
                    on_esc(v, ProxiesAction::ClosePopovers, w, cx);
                } else if aside_open {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), PROXIES_FORM_PREFIX, cx);
                    on_esc(v, ProxiesAction::CloseAside, w, cx);
                }
            }
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                // Official VaultPageHeader (`ProxyProfilesManager.tsx:417-468`)
                .child(
                    netcatty_ui::vault::vault_toolbar(ui.border)
                        .id("proxies-page-header")
                        .child(
                            NcButton::new("proxies-new-btn", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Plus)
                                .label(messages.text("proxyProfiles.action.add"))
                                .on_click(move |_, window, cx| {
                                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), PROXIES_FORM_PREFIX, cx);
                                    if let Some(view) = weak_create.upgrade() {
                                        let cb = on_create.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, ProxiesAction::OpenCreate, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .id("proxies-search-box")
                                        .w(px(256.0))
                                        .child(
                                            VaultLiveInput::new(
                                                search_key,
                                                state.search_query.clone(),
                                                messages.text("proxyProfiles.search.placeholder"),
                                                &ui,
                                            )
                                            .size(NcInputSize::VaultSearch)
                                            .cleanable(true)
                                            .on_change(search_on_change),
                                        ),
                                )
                                .child(crate::chrome::vault::aside::choice::view_mode_menu(
                                    "proxies-view-mode",
                                    state.list_mode,
                                    &ui,
                                    move |window, cx| {
                                        if let Some(view) = weak_view.upgrade() {
                                            let cb = on_view_toggle.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, ProxiesAction::ToggleListMode, window, cx);
                                            });
                                        }
                                    },
                                )),
                        ),
                )
                // Scrollable Proxies section
                .child(
                    div()
                        .id("proxies-list-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(
                            div()
                                .px(px(16.0))
                                .pt(px(16.0))
                                .when(state.list_mode, |header| header.pb(px(12.)))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(muted)
                                        .child(messages.text("proxyProfiles.section.proxies")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child(messages.format("proxyProfiles.count.items", &[("count", &filtered_profiles.len().to_string())])),
                                ),
                        )
                        .child(if filtered_profiles.is_empty() {
                            div()
                                .px(px(16.0))
                                .h(px(256.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .h(px(64.0))
                                        .mb(px(16.0))
                                        .rounded(px(16.0))
                                        .bg(ui.secondary.alpha(0.80))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Globe)
                                                .size(px(32.0))
                                                .text_color(muted.alpha(0.60)),
                                        ),
                                )
                                .child(
                                    div()
                                        .mb(px(8.0))
                                        .text_size(px(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(messages.text("proxyProfiles.empty.title")),
                                )
                                .child(
                                    div()
                                        .mb(px(16.0))
                                        .max_w(px(360.0))
                                        .text_size(px(13.0))
                                        .text_color(muted)
                                        .child(
                                            messages.text("proxyProfiles.empty.desc"),
                                        ),
                                )
                                .child(
                                    NcButton::new("proxies-empty-add", &ui)
                                        .variant(NcButtonVariant::Default)
                                        .size(NcButtonSize::Sm)
                                        .icon(IconName::Plus)
                                        .label(messages.text("proxyProfiles.action.add"))
                                        .on_click(move |_, window, cx| {
                                            UiInputRegistry::remove_prefix(
                                                window.window_handle().window_id(),
                                                PROXIES_FORM_PREFIX,
                                                cx,
                                            );
                                            if let Some(view) = weak_empty_create.upgrade() {
                                                let cb = on_empty_create.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(v, ProxiesAction::OpenCreate, window, cx);
                                                });
                                            }
                                        }),
                                )
                                .into_any_element()
                        } else {
                            let is_grid = !state.list_mode;
                            let cols = if is_grid {
                                (grid_cols.max(1)) as usize
                            } else {
                                1
                            };
                            let items: Rc<Vec<ProxyRowSnapshot>> = Rc::new(
                                filtered_profiles
                                    .into_iter()
                                    .map(|p| {
                                        let (well_bg, well_fg) = p.kind.well_colors(tokens);
                                        ProxyRowSnapshot {
                                            id: p.id.clone(),
                                            name: p.name.clone(),
                                            summary: format_proxy_card_summary(p),
                                            usage: messages.format("proxyProfiles.usage",&[("count",
                                               &state.profile_usage_counts.get(&p.id).copied().unwrap_or(0).to_string())]),
                                            icon: p.kind.icon(),
                                            well_bg,
                                            well_fg,
                                            is_selected: state.aside_open
                                                && state.editing_id.as_deref()
                                                    == Some(p.id.as_str()),
                                        }
                                    })
                                    .collect(),
                            );
                            let row_count = items.len().div_ceil(cols);
                            let scroll = state.list_scroll.clone();
                            let weak = cx.entity().downgrade();
                            let action_cb = on_action.clone();
                            let list_id = if is_grid {
                                "proxies-grid-virtual-list"
                            } else {
                                "proxies-row-virtual-list"
                            };

                            let can_reorder = query.is_empty();
                            let render_proxy = move |p: &ProxyRowSnapshot| -> AnyElement {
                                let id_edit = p.id.clone();
                                let id_ctx = p.id.clone();
                                let cb_edit = action_cb.clone();
                                let cb_ctx = action_cb.clone();
                                let weak_edit = weak.clone();
                                let weak_ctx = weak.clone();
                                let is_selected = p.is_selected;

                                let inner = div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(44.0))
                                            .h(px(44.0))
                                            .flex_shrink_0()
                                            .rounded(px(RADIUS_XL))
                                            .bg(p.well_bg)
                                            .text_color(p.well_fg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                Icon::new(p.icon)
                                                    .size(px(18.0))
                                                    .text_color(p.well_fg),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .justify_center()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(14.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(fg)
                                                    .child(p.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .font_family(MONO_FONT_FAMILY)
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(p.summary.clone()),
                                            ),
                                    );

                                let on_right_click =
                                    move |ev: &MouseDownEvent, w: &mut Window, cx: &mut App| {
                                        cx.stop_propagation();
                                        if let Some(view) = weak_ctx.upgrade() {
                                            let cb = cb_ctx.clone();
                                            let id = id_ctx.clone();
                                            let pos = (
                                                f32::from(ev.position.x),
                                                f32::from(ev.position.y),
                                            );
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    ProxiesAction::OpenContextMenu(
                                                        ProxyContextMenu {
                                                            profile_id: id,
                                                            position: pos,
                                                        },
                                                    ),
                                                    w,
                                                    cx,
                                                );
                                            });
                                        }
                                    };
                                let on_left_click =
                                    move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                                        UiInputRegistry::remove_prefix(
                                            w.window_handle().window_id(),
                                            PROXIES_FORM_PREFIX,
                                            cx,
                                        );
                                        if let Some(view) = weak_edit.upgrade() {
                                            let cb = cb_edit.clone();
                                            let id = id_edit.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, ProxiesAction::OpenEdit(id), w, cx);
                                            });
                                        }
                                    };

                                let row = profile_row(p, is_grid, can_reorder, &ui, &weak, action_cb.clone());
                                if is_grid {
                                    row
                                        .h(px(VAULT_GRID_CARD_HEIGHT))
                                        .rounded(px(RADIUS_XL))
                                        .cursor_pointer()
                                        .when(is_selected, |el| {
                                            el.border_1().border_color(ui.primary)
                                        })
                                        .on_mouse_down(MouseButton::Right, on_right_click)
                                        .on_click(on_left_click)
                                        .child(
                                            NcSoftCard::new(&ui)
                                                .grid_hover_lift(format!("proxy-lift-{}", p.id))
                                                .p(12.0)
                                                .gap(0.0)
                                                .child(inner),
                                        )
                                        .into_any_element()
                                } else {
                                    row
                                        .w_full()
                                        .h(px(VAULT_LIST_ROW_HEIGHT))
                                        .px(px(12.0))
                                        .py(px(8.0))
                                        .rounded(px(VAULT_LIST_ROW_RADIUS))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .when(is_selected, |el| el.bg(ui.primary.alpha(0.10)))
                                        .when(!is_selected, |el| {
                                            el.hover(move |s| s.bg(list_hover_bg))
                                        })
                                        .on_mouse_down(MouseButton::Right, on_right_click)
                                        .on_click(on_left_click)
                                        .child(inner)
                                        .into_any_element()
                                }
                            };

                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(
                                    uniform_list(list_id, row_count, move |range, _, _| {
                                        range
                                            .map(|row_ix| {
                                                if is_grid {
                                                    let start = row_ix * cols;
                                                    let end = (start + cols).min(items.len());
                                                    div()
                                                        .w_full()
                                                        .pb(px(12.0))
                                                        .grid()
                                                        .grid_cols(grid_cols)
                                                        .gap(px(12.0))
                                                        .children(
                                                            items[start..end]
                                                                .iter()
                                                                .map(&render_proxy),
                                                        )
                                                        .into_any_element()
                                                } else {
                                                    div()
                                                        .w_full()
                                                        .pb(px(4.0))
                                                        .child(render_proxy(&items[row_ix]))
                                                        .into_any_element()
                                                }
                                            })
                                            .collect::<Vec<_>>()
                                    })
                                    .track_scroll(&scroll)
                                    .size_full()
                                    .px(px(16.0))
                                    // Keep the first card's hover lift inside the list clip.
                                    .when(is_grid, |list| list.pt(px(12.)))
                                    .pb(px(if is_grid { 4.0 } else { 12.0 })),
                                )
                                .child(
                                    Scrollbar::vertical(&scroll)
                                        .id("proxies-list-scrollbar")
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
                                .into_any_element()
                        }),
                ),
        )
        // Official Resizable NcAsidePanel (`ProxyProfilesManager.tsx:532-711`)
        .when(state.aside_open, |this| {
            let resize_snap = ResizeLayoutGlobal::snapshot(input_owner, cx);
            let aside_w = resize_snap.dims.vault_utility_aside_width;
            let dragging = resize_snap
                .active_drag
                .is_some_and(|d| d.target == ResizeTarget::VaultUtilityAside);
            let cb_aside = on_action.clone();
            this.child(render_vertical_resize_handle(
                "proxies-aside-resize-handle",
                ResizeTarget::VaultUtilityAside,
                aside_w,
                0.0,
                dragging,
                tokens.border,
                tokens.primary,
            ))
            .child(render_proxy_aside(
                input_owner, &ui,
                state,
                editing_profile,
                aside_w,
                cb_aside,
                cx,
            ))
        })
        // Right-click context menu (`ProxyProfilesManager.tsx:217-267`)
        .when_some(state.context_menu.clone(), |this, menu| {
            let weak_dismiss = cx.entity().downgrade();
            let cb_dismiss = on_action.clone();
            let weak_edit = cx.entity().downgrade();
            let cb_edit = on_action.clone();
            let weak_dup = cx.entity().downgrade();
            let cb_dup = on_action.clone();
            let weak_del = cx.entity().downgrade();
            let cb_del = on_action.clone();
            let pid_edit = menu.profile_id.clone();
            let pid_dup = menu.profile_id.clone();
            let copy_name = messages.format("proxyProfiles.copyName",&[("name",state.profiles.iter()
                .find(|p|p.id==pid_dup).map(|p|p.name.as_str()).unwrap_or_default())]);
            let pid_del = menu.profile_id.clone();
            let (mx, my) = menu.position;

            let entries = vec![
                NcContextMenuEntry::item("proxy-ctx-edit", messages.text("action.edit"))
                    .with_icon(IconName::Pencil)
                    .on_click(move |_, window, cx| {
                        UiInputRegistry::remove_prefix(input_owner, PROXIES_FORM_PREFIX, cx);
                        if let Some(view) = weak_edit.upgrade() {
                            let cb = cb_edit.clone();
                            let id = pid_edit.clone();
                            view.update(cx, |v, cx| {
                                cb(v, ProxiesAction::OpenEdit(id), window, cx);
                            });
                        }
                    }),
                NcContextMenuEntry::item("proxy-ctx-dup", messages.text("action.duplicate"))
                    .with_icon(IconName::Copy)
                    .on_click(move |_, window, cx| {
                        if let Some(view) = weak_dup.upgrade() {
                            let cb = cb_dup.clone();
                            let id = pid_dup.clone();
                            view.update(cx, |v, cx| {
                                cb(v, ProxiesAction::Duplicate{id, copy_name:copy_name.clone()}, window, cx);
                            });
                        }
                    }),
                NcContextMenuEntry::Separator,
                NcContextMenuEntry::item("proxy-ctx-delete", messages.text("action.delete"))
                    .with_icon(IconName::Trash)
                    .destructive()
                    .on_click(move |_, window, cx| {
                        if let Some(view) = weak_del.upgrade() {
                            let cb = cb_del.clone();
                            let id = pid_del.clone();
                            view.update(cx, |v, cx| {
                                cb(v, ProxiesAction::RequestDelete(id), window, cx);
                            });
                        }
                    }),
            ];

            let dismiss = move |window: &mut Window, cx: &mut App| {
                if let Some(view) = weak_dismiss.upgrade() {
                    let cb = cb_dismiss.clone();
                    view.update(cx, |v, cx| {
                        cb(v, ProxiesAction::ClosePopovers, window, cx);
                    });
                }
            };
            this.child(render_popover_dismiss_backdrop("proxies-context-backdrop", dismiss.clone()))
            .child(
                div()
                    .absolute()
                    .left(px((mx - 220.0).max(16.0)))
                    .top(px((my - 48.0).max(16.0)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(NcContextMenu::new("proxies-context-menu", entries, &ui).on_close(dismiss)),
            )
        })
        // Delete confirmation dialog (`ProxyProfilesManager.tsx:713-738`)
        .when_some(state.pending_delete.clone(), |this, pending| {
            let message = messages.format("proxyProfiles.delete.desc", &[
                ("name",&pending.name),("count",&pending.usage_count.to_string())
            ]);
            let weak_confirm = cx.entity().downgrade();
            let cb_confirm = on_action.clone();
            let weak_cancel = cx.entity().downgrade();
            let cb_cancel = on_action.clone();
            this.child(
                NcConfirmDialog::new("proxies-delete-confirm", messages.text("proxyProfiles.delete.title"), message, &ui)
                    .confirm_label(messages.text("action.delete"))
                    .cancel_label(messages.text("common.cancel"))
                    .destructive(true)
                    .on_confirm(move |_, window, cx| {
                        UiInputRegistry::remove_prefix(window.window_handle().window_id(), PROXIES_FORM_PREFIX, cx);
                        if let Some(view) = weak_confirm.upgrade() {
                            let cb = cb_confirm.clone();
                            view.update(cx, |v, cx| {
                                cb(v, ProxiesAction::ConfirmPendingDelete, window, cx);
                            });
                        }
                    })
                    .on_cancel(move |_, window, cx| {
                        if let Some(view) = weak_cancel.upgrade() {
                            let cb = cb_cancel.clone();
                            view.update(cx, |v, cx| {
                                cb(v, ProxiesAction::CancelDelete, window, cx);
                            });
                        }
                    }),
            )
        })
}


#[derive(Clone)]
struct ProxyDrag {
    id: String,
    label: String,
    after: Rc<std::cell::Cell<bool>>,
    ui: UiTokens,
}

impl Render for ProxyDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(10.)).py(px(5.)).rounded(px(RADIUS_SM))
            .bg(self.ui.background).text_color(self.ui.foreground).text_sm().child(self.label.clone())
    }
}

fn profile_row<V:'static>(
    profile:&ProxyRowSnapshot, grid:bool, can_reorder:bool, ui:&UiTokens, weak:&WeakEntity<V>,
    action:impl Fn(&mut V,ProxiesAction,&mut Window,&mut Context<V>) + 'static,
) -> Stateful<Div> {
    let target = profile.id.clone();
    let weak = weak.clone();
    let highlight = ui.primary;
    let selector = format!("proxy-row-{target}");
    div().id(SharedString::from(selector.clone())).debug_selector(move ||selector)
        .role(Role::Button).aria_label(format!("{}, {}, {}",profile.name, profile.summary,profile.usage))
        .when(can_reorder,|row|row
            .on_drag(ProxyDrag{
                id:target.clone(),label:profile.name.clone(),
                after:Rc::new(std::cell::Cell::new(false)),ui:*ui,
            },|drag,_,_,cx|cx.new(|_|drag.clone()))
            .on_drag_move::<ProxyDrag>(move|event,_,cx|{
                let pos=event.event.position;
                if event.bounds.contains(&pos) {
                    let center=event.bounds.center();
                    event.drag(cx).after.set(if grid { pos.x>=center.x } else { pos.y>=center.y });
                }
            })
            .drag_over::<ProxyDrag>(move|el,drag,_,_|{
                let side=drag.after.get();
                let edge=match (grid,side) {
                    (true,true)=>el.border_r_2(),
                    (true,false)=>el.border_l_2(),
                    (false,true)=>el.border_b_2(),
                    (false,false)=>el.border_t_2(),
                };
                edge.border_color(highlight)
            })
            .on_drop(move|drag:&ProxyDrag,window,cx|{
                cx.stop_propagation();
                if let Some(view)=weak.upgrade(){
                    view.update(cx,|v,cx|action(v,ProxiesAction::Move{
                        source:drag.id.clone(),target:target.clone(),after:drag.after.get()
                    },window,cx));
                }
            }))
}
