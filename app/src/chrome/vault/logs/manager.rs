use super::*;
use crate::chrome::distro_avatar::{render_host_distro_badge_with_override, AvatarSize};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use netcatty_ui::i18n::Messages;
use std::rc::Rc;

type LogsDispatch = Rc<dyn Fn(ConnectionLogsAction, &mut Window, &mut App)>;

fn log_button(
    key: impl Into<ElementId>,
    label: impl Into<SharedString>,
    action: ConnectionLogsAction,
    dispatch: LogsDispatch,
    ring: Hsla,
) -> Stateful<Div> {
    let keyboard = dispatch.clone();
    let key_action = action.clone();
    div()
        .id(key)
        .role(Role::Button)
        .aria_label(label.into())
        .focusable()
        .tab_index(0)
        .focus_visible(move |s| s.opacity(1.).shadow(vec![
            gpui_kit::BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(2.))
        ]))
        .on_key_down(move |event: &KeyDownEvent, w, cx| {
            if event.keystroke.modifiers == Modifiers::default()
                && matches!(event.keystroke.key.as_str(), "enter" | "space")
            {
                w.prevent_default();
                cx.stop_propagation();
                if !event.is_held {
                    keyboard(key_action.clone(), w, cx);
                }
            }
        })
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            dispatch(action.clone(), w, cx);
        })
}

struct LogsListState {
    list: ListState,
    filter: ConnectionLogFilter,
    row_count: usize,
    had_more: bool,
}

#[derive(IntoElement)]
struct LogsVirtualList {
    ui: UiTokens,
    dark: bool,
    labels: Messages,
    selected: ConnectionLogFilter,
    logs: Rc<Vec<ConnectionLogItem>>,
    more: usize,
    dispatch: LogsDispatch,
}

impl RenderOnce for LogsVirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.logs.len();
        let has_more = self.more > 0;
        let total_rows = count + usize::from(has_more);
        let state = window.use_keyed_state("vault-logs-list-state", cx, |_, _| LogsListState {
            list: ListState::new(0, ListAlignment::Top, px(360.0)),
            filter: ConnectionLogFilter::All,
            row_count: 0,
            had_more: false,
        });
        let list_state = state.update(cx, |s, _| {
            let old_total = s.row_count + usize::from(s.had_more);
            if s.list.item_count() != old_total || s.filter != self.selected || (s.row_count == 0 && count > 0) {
                s.list.reset_with_uniform_height(total_rows, px(62.0));
            } else if s.row_count != count || s.had_more != has_more {
                // Rows have the same height. Trim the tail on deletion so the
                // scroll anchor stays put, and replace any old pagination row.
                let retained = s.row_count.min(count);
                s.list.splice(retained..old_total, total_rows - retained);
            }
            s.filter = self.selected;
            s.row_count = count;
            s.had_more = has_more;
            s.list.clone()
        });

        let ui = self.ui;
        let dark = self.dark;
        let labels = self.labels;
        let logs = self.logs;
        let more = self.more;
        let dispatch = self.dispatch;
        let muted = ui.muted_foreground;

        div()
            .id("logs-scroll")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                gpui_kit::list(list_state.clone(), move |ix, _, _| {
                    if ix < logs.len() {
                        row(&ui, &logs[ix], dark, labels, dispatch.clone()).into_any_element()
                    } else {
                        let label = labels.format(
                            "logs.loadMore",
                            &[("count", &more.min(PAGE_SIZE).to_string())],
                        );
                        log_button("logs-load-more", label.clone(), ConnectionLogsAction::LoadMore, dispatch.clone(), ui.ring)
                            .debug_selector(|| "logs-load-more".into())
                            .w_full()
                            .py(px(12.))
                            .cursor_pointer()
                            .text_center()
                            .text_color(ui.primary)
                            .text_size(px(14.))
                            .hover(|s| s.bg(ui.secondary.alpha(0.5)))
                            .child(label)
                            .into_any_element()
                    }
                })
                .size_full(),
            )
            .child(
                Scrollbar::vertical(&list_state)
                    .id("logs-list-scrollbar")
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

fn host_badge(log: &ConnectionLogItem, ui: &UiTokens, dark: bool) -> AnyElement {
    let local = log.is_local();
    if !local
        && !matches!(
            log.protocol,
            HostProtocol::Serial | HostProtocol::Rdp | HostProtocol::Vnc | HostProtocol::Plugin
        )
    {
        if let Some((distro, custom)) = &log.avatar {
            let id = format!("log-host-avatar-{}", log.id);
            return div()
                .debug_selector(move || id.clone())
                .child(render_host_distro_badge_with_override(
                    distro.as_deref(),
                    Some(log.protocol_lower()),
                    *custom,
                    AvatarSize::Log,
                ))
                .into_any_element();
        }
    }
    let (bg, fg, glyph): (Hsla, Hsla, IconName) = match log.protocol {
        HostProtocol::Rdp => (
            Hsla::from(rgb(BLUE_500)).alpha(0.15),
            rgb(if dark { BLUE_400 } else { 0x2563eb }).into(),
            IconName::Monitor,
        ),
        HostProtocol::Vnc => (
            Hsla::from(rgb(TEAL_500)).alpha(0.15),
            rgb(if dark { TEAL_400 } else { 0x0d9488 }).into(),
            IconName::Monitor,
        ),
        HostProtocol::Plugin => (ui.primary, ui.primary_foreground, IconName::Puzzle),
        HostProtocol::Serial => (
            rgb(if dark { 0xfbbf24 } else { 0xd97706 }).into(),
            if dark { rgb(0x020617).into() } else { white() },
            IconName::Usb,
        ),
        _ if local => (
            rgb(if dark { 0xcbd5e1 } else { 0x475569 }).into(),
            if dark { rgb(0x020617).into() } else { white() },
            IconName::Terminal,
        ),
        _ => (ui.primary, ui.primary_foreground, IconName::Server),
    };
    let icon = if log.is_remote_desktop() {
        render_protocol_icon(log.protocol, 17., fg)
    } else {
        Icon::new(glyph)
            .size(px(17.))
            .text_color(fg)
            .into_any_element()
    };
    div()
        .size(px(36.))
        .flex_shrink_0()
        .rounded(px(12.))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
        .into_any_element()
}

fn line(text: impl Into<SharedString>, fg: Hsla, small: bool) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(if small { 12. } else { 14. }))
        .font_weight(if small {
            FontWeight::NORMAL
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .child(text.into())
}

fn row(
    ui: &UiTokens,
    log: &ConnectionLogItem,
    dark: bool,
    labels: Messages,
    dispatch: LogsDispatch,
) -> impl IntoElement {
    let local = log.is_local();
    let (date, start) =
        netcatty_domain::session_log::date_and_clock(log.start_time, labels.locale());
    let end = log
        .end_time
        .map(|n| netcatty_domain::session_log::date_and_clock(n, labels.locale()).1)
        .unwrap_or_else(|| labels.text("logs.ongoing").into());
    let mut subtitle = if local {
        "local".into()
    } else if log.protocol == HostProtocol::Serial || log.username.is_empty() {
        format!("{}, {}", log.protocol_lower(), log.hostname)
    } else {
        format!("{}, {}", log.protocol_lower(), log.username)
    };
    if let Some(meta) = log.desktop.as_ref().filter(|_| log.is_remote_desktop()) {
        if let Some(res) = &meta.resolution {
            subtitle.push_str(&format!(" · {}×{}", res.width, res.height));
        }
        if let Some(security) = &meta.security_label {
            subtitle.push_str(&format!(" · {security}"));
        }
    }
    let group = SharedString::from(format!("log-row-{}", log.id));
    let selector = group.to_string();
    let callback = dispatch.clone();
    let id = log.id.clone();
    let action = |star: bool| {
        let id = log.id.clone();
        let key = format!("log-{}-{id}", if star { "star" } else { "del" });
        let selector = key.clone();
        let cb = dispatch.clone();
        let hint = if star {
            if log.starred {
                "logs.action.unsave"
            } else {
                "logs.action.save"
            }
        } else {
            "logs.action.delete"
        };
        let color = if star { ui.primary } else { ui.destructive };
        let action = if star {
            ConnectionLogsAction::ToggleStar(id)
        } else {
            ConnectionLogsAction::DeleteLog(id)
        };
        log_button(SharedString::from(key), labels.text(hint), action, cb, ui.ring)
            .debug_selector(move || selector.clone())
            .size(px(28.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(if star && log.starred {
                color
            } else {
                ui.muted_foreground
            })
            .when(star && log.starred, |e| e.bg(color.alpha(0.1)))
            .when(!star, |e| {
                e.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .hover(move |s| s.text_color(color).bg(color.alpha(0.1)))
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(labels.text(hint)).build(w, cx)
            })
            .child(
                match (star, log.starred) {
                    (true, true) => Icon::empty().path("icons/bookmark-filled.svg"),
                    (true, false) => Icon::new(IconName::Bookmark),
                    (false, _) => Icon::new(IconName::Trash),
                }
                .size(px(16.)),
            )
    };
    let recorded = (!log.clips.is_empty()).then(|| {
        let (time, bytes) = log.clips.iter().fold((0u64, 0u64), |(t, b), c| {
            (t.saturating_add(c.duration_ms), b.saturating_add(c.bytes))
        });
        let mut parts = vec![];
        if log.clips.len() > 1 {
            parts.push(labels.format(
                "logs.recording.clipsCount",
                &[("count", &log.clips.len().to_string())],
            ));
        }
        parts.push(format_recording_duration(time));
        if bytes > 0 {
            parts.push(format_recording_bytes(bytes));
        }
        div()
            .flex_shrink_0()
            .rounded(px(6.))
            .border_1()
            .border_color(ui.primary.alpha(0.25))
            .bg(ui.primary.alpha(0.1))
            .px(px(6.))
            .py(px(2.))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_color(ui.primary)
            .text_size(px(11.))
            .child(Icon::new(IconName::Video).size(px(12.)))
            .child(parts.join(" · "))
    });
    div()
        .id(group.clone())
        .debug_selector(move || selector.clone())
        .group(group.clone())
        .w_full()
        .flex_shrink_0()
        .px(px(16.))
        .py(px(12.))
        .border_b_1()
        .border_color(ui.border.alpha(0.3))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(16.))
        .hover(|s| s.bg(ui.secondary.alpha(0.6)))
        .on_click(move |_, w, cx| {
            callback(ConnectionLogsAction::OpenReplay(id.clone()), w, cx)
        })
        .child(
            div()
                .w(px(128.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(line(date, ui.foreground, false))
                .child(line(format!("{start} - {end}"), ui.muted_foreground, true)),
        )
        .child(
            div()
                .w(px(224.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(36.))
                        .flex_shrink_0()
                        .rounded(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgb(if dark { 0x34d399 } else { 0x059669 }))
                        .child(
                            Icon::new(IconName::CircleUserRound)
                                .size(px(18.))
                                .text_color(if dark { rgb(0x020617).into() } else { white() }),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(line(log.local_username.clone(), ui.foreground, false))
                        .child(line(log.local_hostname.clone(), ui.muted_foreground, true)),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(host_badge(log, ui, dark))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(line(
                                    if local {
                                        labels.text("logs.localTerminal").to_owned()
                                    } else {
                                        log.host_label.clone()
                                    },
                                    ui.foreground,
                                    false,
                                ))
                                .children(recorded),
                        )
                        .child(line(subtitle, ui.muted_foreground, true)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(action(true))
                .child(action(false)),
        )
}

pub(super) fn render<V: 'static>(
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    state: &ConnectionLogsState,
    dispatch: impl Fn(&mut V, ConnectionLogsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let labels = Messages::current(cx);
    let all = state.logs.len();
    let desktop = state.logs.iter().filter(|l| l.is_remote_desktop()).count();
    let recorded = state.logs.iter().filter(|l| !l.clips.is_empty()).count();
    let filters = desktop > 0 || recorded > 0;
    let selected = if filters {
        state.filter
    } else {
        ConnectionLogFilter::All
    };
    let mut visible: Vec<_> = state
        .logs
        .iter()
        .filter(|l| match selected {
            ConnectionLogFilter::All => true,
            ConnectionLogFilter::RemoteDesktop => l.is_remote_desktop(),
            ConnectionLogFilter::Terminal => !l.is_remote_desktop(),
            ConnectionLogFilter::Recorded => !l.clips.is_empty(),
        })
        .collect();
    visible.sort_by_key(|l| std::cmp::Reverse(l.start_time));
    let more = visible.len().saturating_sub(state.render_limit);
    let page_logs: Rc<Vec<ConnectionLogItem>> = Rc::new(
        visible
            .iter()
            .take(state.render_limit)
            .map(|l| (*l).clone())
            .collect(),
    );
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let weak = cx.entity().downgrade();
    let dispatch_fn = dispatch.clone();
    let logs_dispatch: LogsDispatch = Rc::new(move |action, w, cx| {
        if let Some(view) = weak.upgrade() {
            let cb = dispatch_fn.clone();
            view.update(cx, |v, cx| cb(v, action, w, cx));
        }
    });
    let filters_el = div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .px(px(16.))
        .py(px(8.))
        .border_b_1()
        .border_color(ui.border.alpha(0.3))
        .id("logs-filter-bar")
        .debug_selector(|| "logs-filter-bar".into())
        .children(
            [
                (
                    ConnectionLogFilter::All,
                    "all",
                    "logs.filter.all",
                    all,
                    None,
                ),
                (
                    ConnectionLogFilter::Terminal,
                    "terminal",
                    "logs.filter.terminal",
                    all - desktop,
                    Some(IconName::Terminal),
                ),
                (
                    ConnectionLogFilter::RemoteDesktop,
                    "desktop",
                    "logs.filter.remoteDesktop",
                    desktop,
                    Some(IconName::Monitor),
                ),
                (
                    ConnectionLogFilter::Recorded,
                    "recorded",
                    "logs.filter.recorded",
                    recorded,
                    Some(IconName::Video),
                ),
            ]
            .map(|(filter, id, key, n, icon)| {
                let name = format!("logs-filter-{id}");
                let sel = name.clone();
                let label = labels.text(key);
                let active = selected == filter;
                log_button(
                    SharedString::from(name),
                    format!("{label} {n}"),
                    ConnectionLogsAction::SetFilter(filter),
                    logs_dispatch.clone(),
                    ui.ring,
                )
                .debug_selector(move || sel.clone())
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .px(px(10.))
                .h(px(24.))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { ui.primary } else { muted })
                .when(active, |e| e.bg(ui.primary.alpha(0.12)))
                .when(!active, |e| e.hover(move |s| s.text_color(fg).bg(ui.secondary.alpha(0.6))))
                .when_some(icon, |e, icon| e.child(Icon::new(icon).size(px(12.))))
                .child(label)
                .child(div().font_family(crate::theme::MONO_FONT_FAMILY)
                    .text_size(px(10.)).opacity(0.75).child(n.to_string()))
            }),
        );
    let empty = div()
        .w_full()
        .py(px(64.))
        .flex()
        .flex_col()
        .items_center()
        .text_color(muted)
        .child(
            div()
                .size(px(64.))
                .rounded(px(16.))
                .mb(px(16.))
                .bg(ui.secondary.alpha(0.8))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(match selected {
                        ConnectionLogFilter::Recorded => IconName::Video,
                        ConnectionLogFilter::RemoteDesktop => IconName::Monitor,
                        _ => IconName::Terminal,
                    })
                    .size(px(32.))
                    .opacity(0.6),
                ),
        )
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .mb(px(8.))
                .text_color(fg)
                .child(labels.text(if selected == ConnectionLogFilter::All {
                    "logs.empty.title"
                } else {
                    "logs.filter.emptyTitle"
                })),
        )
        .child(
            div()
                .max_w(px(384.))
                .text_size(px(14.))
                .text_center()
                .child(labels.text(if selected == ConnectionLogFilter::All {
                    "logs.empty.desc"
                } else {
                    "logs.filter.emptyDesc"
                })),
        );
    div()
        .id("vault-logs-view")
        .w_full()
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(filters, |e| e.child(filters_el))
        .when(!visible.is_empty(), |e| {
            e.child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .px(px(16.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(ui.border.alpha(0.3))
                    .bg(ui.secondary.alpha(0.3))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .text_color(muted)
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        div()
                            .w(px(128.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(labels.text("logs.table.date"))
                            .child(Icon::new(IconName::ChevronDown).size(px(12.))),
                    )
                    .child(
                        div()
                            .w(px(224.))
                            .flex_shrink_0()
                            .child(labels.text("logs.table.user")),
                    )
                    .child(div().flex_1().child(labels.text("logs.table.host")))
                    .child(
                        div()
                            .w(px(80.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(labels.text("logs.table.saved"))
                            .child(Icon::new(IconName::Bookmark).size(px(12.))),
                    ),
            )
        })
        .child(if visible.is_empty() {
            div()
                .id("logs-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(empty)
                .into_any_element()
        } else {
            LogsVirtualList {
                ui: *ui,
                dark: tokens.resolved_mode == ResolvedThemeMode::Dark,
                labels,
                selected,
                logs: page_logs,
                more,
                dispatch: logs_dispatch,
            }
            .into_any_element()
        })
}
