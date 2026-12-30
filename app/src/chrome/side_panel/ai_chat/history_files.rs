use super::*;
use std::{collections::HashSet, path::Path};

#[derive(Clone)]
pub(super) struct MenuFocus {
    pub(super) trigger: FocusHandle,
    pub(super) items: [FocusHandle; 4],
}
pub(super) fn focus_handles(key: &str, w: &mut Window, cx: &mut App) -> MenuFocus {
    w.use_keyed_state(
        SharedString::from(format!("{key}.history-files-focus")),
        cx,
        |_, cx| MenuFocus {
            trigger: cx.focus_handle().tab_stop(true).tab_index(0),
            items: std::array::from_fn(|_| cx.focus_handle()),
        },
    )
    .read(cx)
    .clone()
}
pub(super) fn menu(
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    labels: netcatty_ui::i18n::Messages,
    ui: &UiTokens,
    dispatch: SidePanelDispatcher,
    focus: MenuFocus,
    global: bool,
    window: &Window,
) -> AnyElement {
    let t = *ui;
    let (trigger, selection) = {
        let state = runtime.lock();
        (state.menu_trigger_bounds, state.manager.selection)
    };
    let below = (window.viewport_size().height - trigger.bottom() - px(12.)).max(px(0.));
    let above = (trigger.top() - px(12.)).max(px(0.));
    let allow_replace = runtime.lock().plugin.is_none();
    let height = px(if global { 109. } else { 70. }) + px(if allow_replace { 30. } else { 0. });
    let open_below = below >= height || below >= above;
    let available = if open_below { below } else { above };
    let mut menu = div()
        .id("ai-history-file-list")
        .w_full()
        .p(px(4.))
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .when(available > px(2.), |list| list.max_h(available - px(2.)));
    let mut options = vec![];
    if global {
        options.push((
            "ai-history-select",
            None,
            "ai.chat.managerToggleSelection",
            IconName::SquareCheck,
        ));
    }
    options.extend([
        (
            "ai-history-import",
            Some(true),
            "ai.chat.importSessions",
            IconName::Upload,
        ),
        (
            "ai-history-export",
            Some(false),
            "ai.chat.exportSessions",
            IconName::Download,
        ),
    ]);
    if allow_replace {
        options.insert(
            options.len() - 1,
            (
                "ai-history-replace",
                Some(true),
                "ai.chat.replaceFromBackup",
                IconName::Upload,
            ),
        );
    }
    let count = options.len();
    for (i, (id, import, key, icon)) in options.into_iter().enumerate() {
        let trigger = focus.trigger.clone();
        let items = focus.items.clone();
        let panel = runtime.clone();
        let choose = dispatch.clone();
        let activate = Rc::new(move |w: &mut Window, cx: &mut App| {
            trigger.focus(w, cx);
            panel.lock().close_popovers();
            if id == "ai-history-replace" {
                panel.lock().manager.replace_backup = true;
            } else if let Some(import) = import {
                choose(SidePanelAction::AiHistoryFile { import }, w, cx);
            } else {
                panel.lock().manager.toggle_selection();
            }
            cx.refresh_windows();
        });
        let click = activate.clone();
        let close = runtime.clone();
        let trigger = focus.trigger.clone();
        if global && i == 1 {
            menu = menu.child(
                div()
                    .my(px(4.))
                    .h(px(1.))
                    .flex_shrink_0()
                    .bg(t.border.alpha(0.5)),
            );
        }
        let icon_color = if import.is_none() && selection {
            t.primary
        } else {
            t.muted_foreground
        };
        menu = menu.child(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .track_focus(&focus.items[i])
                .tab_index(0)
                .w_full()
                .px(px(8.))
                .h(px(30.))
                .flex_shrink_0()
                .rounded(px(4.))
                .role(Role::Button)
                .aria_label(labels.text(key))
                .cursor_pointer()
                .hover(move |s| s.bg(t.muted))
                .focus_visible(move |s| s.bg(t.muted))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(t.foreground.alpha(0.85))
                .child(
                    Icon::new(icon)
                        .size(px(12.))
                        .flex_shrink_0()
                        .text_color(icon_color),
                )
                .child(labels.text(key))
                .on_click(move |_, w, cx| click(w, cx))
                .on_key_down(move |e, w, cx| {
                    match e.keystroke.key.as_str() {
                        "down" => items[(i + 1) % count].focus(w, cx),
                        "up" => items[(i + count - 1) % count].focus(w, cx),
                        "home" => items[0].focus(w, cx),
                        "end" => items[count - 1].focus(w, cx),
                        "escape" | "tab" => {
                            close.lock().close_popovers();
                            trigger.focus(w, cx);
                            cx.refresh_windows();
                            if e.keystroke.key == "tab" {
                                return;
                            }
                        }
                        "enter" | "space" => activate(w, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
        );
    }
    let menu = div()
        .id("ai-history-file-menu")
        .debug_selector(|| "ai-history-file-menu".into())
        .role(Role::Menu)
        .w(px(152.))
        .border_1()
        .border_color(t.border.alpha(0.6))
        .rounded(px(RADIUS_MD))
        .bg(t.popover)
        .text_color(t.popover_foreground)
        .shadow_md()
        .overflow_hidden()
        .child(menu);
    let (anchor, y) = if open_below {
        (Anchor::TopRight, trigger.bottom() + px(4.))
    } else {
        (Anchor::BottomRight, trigger.top() - px(4.))
    };
    let placement = anchored()
        .anchor(anchor)
        .position(point(trigger.right(), y));
    anchored_menu_surface(menu, placement, runtime, true, trigger)
}
pub(super) fn replacement_dialog(
    panel: &Arc<Mutex<LiveAiPanelRuntime>>,
    labels: netcatty_ui::i18n::Messages,
    ui: &UiTokens,
    dispatch: SidePanelDispatcher,
) -> Option<AnyElement> {
    if !panel.lock().manager.replace_backup {
        return None;
    }
    let accept = panel.clone();
    let cancel = panel.clone();
    Some(
        netcatty_ui::overlay::NcConfirmDialog::new(
            "ai-history-replace-dialog",
            labels.text("ai.chat.replaceFromBackup"),
            labels.text("ai.chat.replaceFromBackupMessage"),
            ui,
        )
        .destructive(true)
        .confirm_label(labels.text("ai.chat.replaceFromBackup"))
        .cancel_label(labels.text("common.cancel"))
        .on_confirm(move |_, w, cx| {
            let confirmed = std::mem::take(&mut accept.lock().manager.replace_backup);
            if confirmed {
                dispatch(
                    SidePanelAction::AiManageChat(global_manager::Action::ReplaceBackup),
                    w,
                    cx,
                );
            }
            cx.refresh_windows();
        })
        .on_dismiss(move |_, cx| {
            cancel.lock().manager.replace_backup = false;
            cx.refresh_windows();
        })
        .into_any_element(),
    )
}

/// Ordinary imports leave live turns untouched. An explicit replacement stops
/// only matching sessions, after a recoverable local backup has been written.
pub(crate) fn streaming_chats(
    settings_dir: &Path,
    stop: Option<&HashSet<String>>,
    cx: &App,
) -> HashSet<String> {
    let mut busy = HashSet::new();
    let Some(global) = cx.try_global::<AiPanelRuntimeGlobal>() else {
        return busy;
    };
    for ((_, dir, _), panel) in &global.by_terminal {
        if dir.as_deref() != Some(settings_dir) {
            continue;
        }
        let mut panel = panel.lock();
        if let Some(ids) = stop {
            for id in ids {
                if panel.background_replies.contains_key(id)
                    || (panel.active_session_id.as_ref() == Some(id) && panel.is_streaming())
                {
                    panel.stop_saved_reply(id);
                }
            }
        }
        busy.extend(panel.background_replies.keys().cloned());
        if panel.is_streaming() {
            busy.extend(panel.active_session_id.clone());
        }
    }
    busy
}

pub(crate) fn current_chats(
    settings_dir: &Path,
    live: &HashSet<String>,
    cx: &App,
) -> HashSet<String> {
    let Some(g) = cx.try_global::<AiPanelRuntimeGlobal>() else {
        return HashSet::new();
    };
    g.by_terminal
        .iter()
        .filter(|((_, dir, scope), _)| {
            dir.as_deref() == Some(settings_dir)
                && (scope == "vault"
                    || scope.starts_with("plugin-sidebar:")
                    || live.contains(scope))
        })
        .filter_map(|(_, panel)| panel.lock().active_session_id.clone())
        .collect()
}

pub(crate) fn reload(settings_dir: &Path, cx: &mut App) {
    if let Some(g) = cx.try_global::<AiPanelRuntimeGlobal>() {
        g.service.clear_successful_summary();
        for ((_, dir, _), panel) in &g.by_terminal {
            if dir.as_deref() == Some(settings_dir) {
                panel.lock().hydrate();
            }
        }
    }
    cx.refresh_windows();
}
