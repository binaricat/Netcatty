use super::*;
use super::super::manager_titles::feedback;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Open(String),
    Focus(String, String),
    Move(String, Target),
    Remove(Vec<String>),
    RemoveScoped(String),
    Export(String),
    ReplaceBackup,
    Titles(Vec<String>),
}
#[derive(Clone, PartialEq)]
pub(in crate::chrome::side_panel::ai_chat) enum Menu {
    Agents,
    Row(String),
    Target(String),
}
#[derive(Clone)]
pub(in crate::chrome::side_panel::ai_chat) enum PendingDelete {
    Single { id: String, title: String },
    Selected,
}

#[derive(Default)]
pub(in crate::chrome::side_panel::ai_chat) struct Manager {
    pub(in crate::chrome::side_panel::ai_chat) replace_backup: bool,
    pub(in crate::chrome::side_panel::ai_chat) menu: Option<Menu>,
    pub(in crate::chrome::side_panel::ai_chat) moving: Option<String>,
    pub(in crate::chrome::side_panel::ai_chat) deleting: Option<PendingDelete>,
    pub(in crate::chrome::side_panel::ai_chat) selection: bool,
    pub(in crate::chrome::side_panel::ai_chat) selected: Vec<String>,
    pub(in crate::chrome::side_panel::ai_chat) local_batch: std::sync::OnceLock<feedback::SharedBatch>,
    pub(in crate::chrome::side_panel::ai_chat) title_confirmation: Option<feedback::Confirmation>,
    pub(in crate::chrome::side_panel::ai_chat) saved_active: HashMap<String, String>,
    pub(super) menu_trigger: Option<FocusHandle>,
    pub(super) menu_items: Vec<FocusHandle>,
    pub(super) filter: String,
    pub(super) query: String,
    pub(super) limit: usize,
}
impl Manager {
    pub(in crate::chrome::side_panel::ai_chat) fn leave(&mut self) {
        let local_batch = std::mem::take(&mut self.local_batch);
        *self = Self {
            local_batch,
            ..Default::default()
        };
    }
    pub(in crate::chrome::side_panel::ai_chat) fn toggle_selection(&mut self) {
        self.selection = !self.selection;
        self.selected.clear();
        self.menu = None;
        self.deleting = None;
        self.moving = None;
    }
}
pub(super) type Panel = Arc<Mutex<LiveAiPanelRuntime>>;
pub(super) type Labels = netcatty_ui::i18n::Messages;
pub(super) fn update(panel: &Panel, cx: &mut App, f: impl FnOnce(&mut Manager)) {
    f(&mut panel.lock().manager);
    cx.refresh_windows();
}
pub(super) fn choose_row(panel: &Panel, id: &str, cx: &mut App) {
    update(panel, cx, |m| {
        if let Some(i) = m.selected.iter().position(|selected| selected == id) {
            m.selected.remove(i);
        } else {
            m.selected.push(id.to_owned());
        }
    })
}
pub(super) fn button(
    id: impl Into<SharedString>,
    text: String,
    icon: Option<IconName>,
    ui: &UiTokens,
    enabled: bool,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let debug = id.clone();
    let t = *ui;
    let on = Rc::new(on);
    let key = on.clone();
    div()
        .id(id)
        .debug_selector(move || debug.to_string())
        .flex()
        .items_center()
        .gap(px(5.))
        .min_w_0()
        .px(px(5.))
        .py(px(4.))
        .rounded(px(4.))
        .text_size(px(12.))
        .text_color(t.muted_foreground)
        .when(!enabled, |s| s.opacity(0.4))
        .when(enabled, |s| {
            s.cursor_pointer()
                .focusable()
                .tab_index(0)
                .hover(move |s| s.bg(t.muted).text_color(t.foreground))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on(w, cx)
                })
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        cx.stop_propagation();
                        key(w, cx)
                    }
                })
        })
        .when_some(icon, |s, icon| s.child(Icon::new(icon).size(px(12.))))
        .when(!text.is_empty(), |s| {
            s.child(div().min_w_0().truncate().child(text))
        })
}
fn menu_button(
    id: String,
    label: String,
    icon: IconName,
    target: Menu,
    panel: &Panel,
    t: &UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let trigger = w
        .use_keyed_state(SharedString::from(format!("{id}-trigger")), cx, |_, cx| {
            cx.focus_handle()
        })
        .read(cx)
        .clone();
    let trigger_key = trigger.clone();
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measured = bounds.clone();
    let panel = panel.clone();
    button(id, label, Some(icon), t, true, move |w, cx| {
        let mut p = panel.lock();
        trigger_key.focus(w, cx);
        p.manager.menu_trigger = Some(trigger_key.clone());
        p.manager.menu_items.clear();
        p.menu_trigger_bounds = bounds.get();
        if p.active_popover == Some(ActivePopover::Manager)
            && p.manager.menu.as_ref() == Some(&target)
        {
            p.close_popovers();
            p.manager.menu = None;
        } else {
            p.active_popover = Some(ActivePopover::Manager);
            p.manager.menu = Some(target.clone());
            let first = cx.focus_handle();
            first.focus(w, cx);
            p.manager.menu_items.push(first);
        }
        cx.refresh_windows();
    })
    .track_focus(&trigger)
    .relative()
    .child(
        canvas(move |b, _, _| measured.set(b), |_, _, _, _| {})
            .absolute()
            .inset_0(),
    )
}
struct ManagerListViewport {
    list: ListState,
    ids: Vec<String>,
    has_load_more: bool,
    moving: Option<String>,
    renaming: Option<String>,
}

pub(super) fn fire(d: &SidePanelDispatcher, action: Action, w: &mut Window, cx: &mut App) {
    d(SidePanelAction::AiManageChat(action), w, cx);
}
pub(in crate::chrome::side_panel::ai_chat) fn render(
    panel: Panel,
    state: &AiChatPanelState,
    key: &str,
    sessions: &[LiveChatSession],
    dispatch: SidePanelDispatcher,
    ui: &UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
        let input_owner = w.window_handle().window_id();
    let labels = Labels::current(cx);
    let t = *ui;
    let all = Rc::new(global_rows::rows(sessions, state, &panel, labels, cx));
    let mut agents = Vec::new();
    for row in all.iter() {
        if !agents.iter().any(|(id, _)| id == &row.agent) {
            agents.push((row.agent.clone(), row.agent_label.clone()));
        }
    }
    let search_key = format!("{key}.manager-search");
    let input = UiInputRegistry::ensure(
        &search_key,
        "",
        labels.text("ai.chat.managerSearchPlaceholder"),
        w,
        cx,
    );
    limit_input_length(&input, 200, w, cx);
    let value = UiInputRegistry::value(input_owner, &search_key, cx);
    let (filter, limit, selection, selected, moving, deleting, title_confirmation, renaming) = {
        let mut p = panel.lock();
        let renaming = p.renaming.clone();
        let m = &mut p.manager;
        if !agents.iter().any(|(id, _)| id == &m.filter) {
            m.filter.clear();
        }
        if value != m.query {
            m.query = value.clone();
            m.limit = 80;
        }
        let selected = if m.selected.is_empty() {
            Vec::new()
        } else {
            let available: HashSet<&str> = all.iter().map(|row| row.id.as_str()).collect();
            m.selected.iter()
                .filter(|id| available.contains(id.as_str()))
                .cloned()
                .collect()
        };
        (
            m.filter.clone(),
            m.limit.max(80),
            m.selection,
            selected,
            m.moving.clone(),
            m.deleting.clone(),
            m.title_confirmation.clone(),
            renaming,
        )
    };
    let selected_ids: Rc<HashSet<String>> = Rc::new(selected.iter().cloned().collect());
    let shared = feedback::batch(state, &panel.lock(), cx);
    let batch = Rc::new(shared.lock().clone());
    let needle = value.trim().to_lowercase();
    let matched_indices: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            (filter.is_empty() || r.agent == filter) && r.title.to_lowercase().contains(&needle)
        })
        .map(|(i, _)| i)
        .collect();
    let displayed_len = limit.min(matched_indices.len());
    let hidden = matched_indices.len() - displayed_len;
    let displayed_indices = Rc::new(matched_indices[..displayed_len].to_vec());
    let mut toolbar = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(t.border.alpha(0.3))
        .flex_shrink_0()
        .child(div().flex_1().min_w_0().child(netcatty_chat_ui::ai::ai_history_search_field(
            AiHistoryScopeTab::Global, &input, (!value.is_empty()).then(|| {
                Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                    UiInputRegistry::set_value(&search_key, "", w, cx);
                    w.blur(cx);
                }) as netcatty_chat_ui::ai::ClickHandler
            }), labels, &t,
        )));
    if agents.len() > 1 {
        let label = agents
            .iter()
            .find(|(id, _)| id == &filter)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| labels.text("ai.chat.managerFilterAllAgents").into());
        toolbar = toolbar.child(
            menu_button(
                "ai-manager-agents".into(),
                label,
                IconName::ChevronDown,
                Menu::Agents,
                &panel,
                &t,
                w,
                cx,
            )
            .max_w(px(120.))
            .h(px(32.)),
        );
    }
    let mut view = div()
        .id("ai-manager")
        .debug_selector(|| "ai-manager".into())
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(toolbar);
    if !batch.rows.is_empty() {
        view = view.child(title_progress::summary(&batch, &dispatch, labels, &t));
    }
    if selection {
        let ids: Vec<_> = displayed_indices.iter().map(|&i| all[i].id.clone()).collect();
        let count = selected.len();
        let all_selected = !ids.is_empty() && ids.iter().all(|id| selected_ids.contains(id.as_str()));
        let p = panel.clone();
        let p2 = panel.clone();
        let p3 = panel.clone();
        let d = dispatch.clone();
        let for_titles = selected.clone();
        let enabled = count > 0 && !batch.busy();
        view =
            view.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(4.))
                    .bg(t.muted.alpha(0.3))
                    .border_b_1()
                    .border_color(t.border.alpha(0.3))
                    .child(button(
                        "ai-manager-all",
                        labels.text("ai.chat.managerSelectAll").into(),
                        Some(if all_selected {
                            IconName::SquareCheck
                        } else {
                            IconName::Square
                        }),
                        &t,
                        true,
                        move |_, cx| {
                            update(&p, cx, |m| {
                                m.selected = if all_selected {
                                    Default::default()
                                } else {
                                    ids.clone()
                                };
                            })
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted_foreground)
                            .child(labels.format(
                                "ai.chat.managerSelectedCount",
                                &[("n", &count.to_string())],
                            )),
                    )
                    .child(button(
                        "ai-manager-bulk-title",
                        labels.text("ai.chat.managerRegenerateTitle").into(),
                        Some(IconName::RefreshCw),
                        &t,
                        enabled,
                        move |w, cx| fire(&d, Action::Titles(for_titles.clone()), w, cx),
                    ))
                    .child(button(
                        "ai-manager-bulk-delete",
                        labels.text("common.delete").into(),
                        Some(IconName::Trash),
                        &t,
                        count > 0,
                        move |_, cx| {
                            update(&p2, cx, |m| {
                                m.deleting = Some(PendingDelete::Selected)
                            })
                        },
                    ))
                    .child(button(
                        "ai-manager-cancel",
                        labels.text("common.cancel").into(),
                        None,
                        &t,
                        true,
                        move |_, cx| update(&p3, cx, Manager::toggle_selection),
                    )),
            );
    }
    let has_load_more = hidden > 0;
    let total_items = usize::from(has_load_more) + displayed_indices.len();
    let list_viewport = w.use_keyed_state(
        SharedString::from(format!("{key}.manager-list-viewport")),
        cx,
        |_, _| ManagerListViewport {
            list: ListState::new(0, ListAlignment::Top, px(280.)),
            ids: Vec::new(),
            has_load_more: false,
            moving: None,
            renaming: None,
        },
    );
    let list_state = list_viewport.update(cx, |state, _| {
        let ids_changed = state.ids.len() != displayed_indices.len()
            || state
                .ids
                .iter()
                .zip(displayed_indices.iter())
                .any(|(a, &b)| a != &all[b].id);
        let load_more_changed = state.has_load_more != has_load_more;
        if ids_changed || load_more_changed {
            state.ids = displayed_indices.iter().map(|&i| all[i].id.clone()).collect();
            state.has_load_more = has_load_more;
            state.list.reset_with_uniform_height(total_items, px(58.));
        }
        let offset = usize::from(has_load_more);
        if state.moving != moving {
            if !ids_changed && !load_more_changed {
                if let Some(old_id) = &state.moving {
                    if let Some(ix) = displayed_indices.iter().position(|&i| &all[i].id == old_id) {
                        state.list.remeasure_items(offset + ix..offset + ix + 1);
                    }
                }
                if let Some(new_id) = &moving {
                    if let Some(ix) = displayed_indices.iter().position(|&i| &all[i].id == new_id) {
                        state.list.remeasure_items(offset + ix..offset + ix + 1);
                    }
                }
            }
            if let Some(new_id) = &moving {
                if let Some(ix) = displayed_indices.iter().position(|&i| &all[i].id == new_id) {
                    state.list.scroll_to_reveal_item(offset + ix);
                }
            }
            state.moving = moving.clone();
        }
        if state.renaming != renaming {
            if !ids_changed && !load_more_changed {
                if let Some(old_id) = &state.renaming {
                    if let Some(ix) = displayed_indices.iter().position(|&i| &all[i].id == old_id) {
                        state.list.remeasure_items(offset + ix..offset + ix + 1);
                    }
                }
                if let Some(new_id) = &renaming {
                    if let Some(ix) = displayed_indices.iter().position(|&i| &all[i].id == new_id) {
                        state.list.remeasure_items(offset + ix..offset + ix + 1);
                    }
                }
            }
            if let Some(new_id) = &renaming {
                if let Some(ix) = displayed_indices.iter().position(|&i| &all[i].id == new_id) {
                    state.list.scroll_to_reveal_item(offset + ix);
                }
            }
            state.renaming = renaming.clone();
        }
        state.list.clone()
    });
    let mut list = div()
        .id("ai-manager-list")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .px(px(12.));
    if matched_indices.is_empty() {
        list = list.child(
            div()
                .id("ai-manager-empty")
                .debug_selector(|| "ai-manager-empty".into())
                .py(px(48.))
                .flex()
                .justify_center()
                .text_size(px(13.))
                .text_color(t.muted_foreground.alpha(0.4))
                .child(labels.text(if all.is_empty() {
                    "ai.chat.noSessions"
                } else {
                    "ai.chat.noMatchingSessions"
                })),
        );
    } else {
        let list_all = all.clone();
        let list_displayed = displayed_indices.clone();
        let list_panel = panel.clone();
        let list_dispatch = dispatch.clone();
        let list_selected_ids = selected_ids.clone();
        let progress = batch.clone();
        let list_moving = moving.clone();
        let list_renaming = renaming.clone();
        let rename_key = key.to_owned();
        let has_scope_target = state.history_scope().target.is_some();
        list = list.child(
            gpui_kit::list(list_state, move |item_idx, w, cx| {
                if has_load_more && item_idx == 0 {
                    let p = list_panel.clone();
                    return button(
                        "ai-manager-more",
                        labels.format("ai.chat.loadMoreSessions", &[("n", &hidden.to_string())]),
                        None,
                        &t,
                        true,
                        move |_, cx| update(&p, cx, |m| m.limit = m.limit.max(80) + 60),
                    )
                    .w_full()
                    .justify_center()
                    .into_any_element();
                }
                let ix = item_idx - usize::from(has_load_more);
                let row = &list_all[list_displayed[ix]];
                let group = SharedString::from(format!("ai-manager-group-{ix}"));
                let id = row.id.clone();
                let d = list_dispatch.clone();
                let p = list_panel.clone();
                let action = row
                    .elsewhere
                    .clone()
                    .map(|tab| Action::Focus(id.clone(), tab))
                    .unwrap_or_else(|| Action::Open(id.clone()));
                let edit = if list_renaming.as_deref() == Some(id.as_str()) {
                    history_rename::editor(list_panel.clone(), &rename_key, input.focus_handle(cx), &t, w, cx)
                        .and_then(|(row_id, e)| (row_id.as_ref() == id).then_some(e))
                } else {
                    None
                };
                let can_activate =
                    edit.is_none() && (selection || has_scope_target || row.elsewhere.is_some());
                let act = Rc::new(move |w: &mut Window, cx: &mut App| {
                    if selection {
                        choose_row(&p, &id, cx);
                    } else {
                        fire(&d, action.clone(), w, cx);
                    }
                });
                let mouse = act.clone();
                let keypress = act.clone();
                let mut title = div().min_w_0().flex_1().flex().flex_col().child(
                    div()
                        .min_w_0()
                        .flex()
                        .gap(px(6.))
                        .items_center()
                        .when(row.active, |s| {
                            s.child(div().size(px(6.)).rounded_full().bg(t.primary))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .when(edit.is_some(), |s| s.flex_1())
                                .truncate()
                                .text_size(px(13.))
                                .child(edit.unwrap_or_else(|| {
                                    div().truncate().child(row.title.clone()).into_any_element()
                                })),
                        )
                        .when(row.elsewhere.is_some(), |s| {
                            s.child(
                                div()
                                    .px(px(4.))
                                    .rounded(px(3.))
                                    .bg(t.muted)
                                    .text_size(px(10.))
                                    .child(labels.text("ai.chat.managerBadgeActive")),
                            )
                        }),
                );
                let mut meta = div()
                    .mt(px(2.))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .text_color(t.muted_foreground.alpha(0.7));
                if !row.scope_label.is_empty() {
                    meta = meta
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(row.scope_label.clone()),
                        )
                        .child("·");
                }
                meta = meta.child(
                    div()
                        .flex_shrink_0()
                        .font_weight(FontWeight::MEDIUM)
                        .child(row.agent_label.clone()),
                );
                if row.message_count > 0 {
                    meta = meta
                        .child("·")
                        .child(div().flex_shrink_0().child(labels.format(
                            "ai.chat.managerMessagesCount",
                            &[("n", &row.message_count.to_string())],
                        )));
                }
                title = title.child(meta);
                if let Some(status) = progress.rows.get(&row.id) {
                    title = title.child(title_progress::row(ix, *status, labels, &t));
                }
                let r = div()
                    .id(SharedString::from(format!("manager-row-{}", row.id)))
                    .group(group.clone())
                    .debug_selector(move || format!("ai-manager-row-{ix}"))
                    .w_full()
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(t.border.alpha(0.2))
                    .when(can_activate, |s| {
                        s.focusable()
                            .tab_index(0)
                            .cursor_pointer()
                            .on_click(move |_, w, cx| mouse(w, cx))
                            .on_key_down(move |e, w, cx| {
                                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                    cx.stop_propagation();
                                    keypress(w, cx);
                                }
                            })
                    })
                    .when(selection, |s| {
                        s.child(
                            Icon::new(if list_selected_ids.contains(row.id.as_str()) {
                                IconName::SquareCheck
                            } else {
                                IconName::Square
                            })
                            .size(px(14.)),
                        )
                    })
                    .child(title)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_shrink_0()
                            .when(progress.rows.get(&row.id).is_some_and(|s| s.pending()), |s| {
                                s.child(Icon::new(IconName::RefreshCw).size(px(11.)))
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("ai-manager-time-{ix}")))
                                    .debug_selector(move || format!("ai-manager-time-{ix}"))
                                    .flex_shrink_0()
                                    .text_size(px(12.))
                                    .text_color(t.muted_foreground.alpha(0.5))
                                    .child(row.time.clone()),
                            )
                            .when(!selection, |s| {
                                s.child(
                                    menu_button(
                                        format!("ai-manager-menu-{ix}"),
                                        String::new(),
                                        IconName::Ellipsis,
                                        Menu::Row(row.id.clone()),
                                        &list_panel,
                                        &t,
                                        w,
                                        cx,
                                    )
                                    .size(px(17.))
                                    .p_0()
                                    .justify_center()
                                    .opacity(0.)
                                    .group_hover(group, |s| s.opacity(1.))
                                    .focus_visible(|s| s.opacity(1.)),
                                )
                            }),
                    );
                if list_moving.as_deref() == Some(row.id.as_str()) {
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(r)
                        .child(
                            menu_button(
                                "ai-manager-move-target".into(),
                                labels.text("ai.chat.managerRebindPick").into(),
                                IconName::ChevronDown,
                                Menu::Target(row.id.clone()),
                                &list_panel,
                                &t,
                                w,
                                cx,
                            )
                            .w_full()
                            .h(px(28.)),
                        )
                        .into_any_element()
                } else {
                    r.into_any_element()
                }
            })
            .flex_1()
            .min_h_0()
            .w_full(),
        );
    }
    view = view.child(list);
    if let Some(request) = title_confirmation {
        view = view.child(title_progress::confirm(&panel, state, request, labels, &t));
    }
    let confirmation = match deleting {
        Some(PendingDelete::Single { id, title }) => Some((
            labels.text("ai.chat.managerDeleteTitle").into(),
            labels.format("ai.chat.managerDeleteMessage", &[("title", &title)]),
            vec![id],
        )),
        Some(PendingDelete::Selected) if !selected.is_empty() => {
            let n = selected.len().to_string();
            Some((
                labels.format("ai.chat.managerBulkDeleteTitle", &[("n", &n)]),
                labels.format("ai.chat.managerBulkDeleteMessage", &[("n", &n)]),
                selected,
            ))
        }
        _ => None,
    };
    if let Some((title, msg, confirm)) = confirmation {
        let p = panel.clone();
        let d = dispatch.clone();
        let p2 = panel.clone();
        view = view.child(
            NcConfirmDialog::new("ai-manager-delete-dialog", title, msg, &t)
                .destructive(true)
                .confirm_label(labels.text("common.delete"))
                .cancel_label(labels.text("common.cancel"))
                .on_confirm(move |_, w, cx| {
                    update(&p, cx, |m| {
                        m.deleting = None;
                        m.selected.clear();
                        m.selection = false;
                    });
                    fire(&d, Action::Remove(confirm.clone()), w, cx)
                })
                .on_dismiss(move |_, cx| update(&p2, cx, |m| m.deleting = None)),
        );
    }
    if panel.lock().active_popover == Some(ActivePopover::Manager) {
        if let Some(menu) = render_menu(
            &panel, all.as_slice(), &agents, state, key, &dispatch, labels, &t,cx,
        ) {
            view = view.child(menu);
        }
    }
    view.into_any_element()
}

