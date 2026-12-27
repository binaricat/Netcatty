use super::*;
mod workspace_host;
pub(crate) use workspace_host::SftpWorkspaceHost;

pub(crate) const BROWSER_BM_TITLE_KEY: &str = "sp.browser.bm_title";
pub(crate) const BROWSER_BM_GLYPH_KEY: &str = "sp.browser.bm_glyph";
pub(crate) const BROWSER_BM_URL_KEY: &str = "sp.browser.bm_url";
pub(super) const SCRIPTS_SEARCH_KEY: &str = "sp.scripts.search";
pub(super) const SCRIPTS_NEW_NAME_KEY: &str = "sp.scripts.new_name";
pub(super) const SCRIPTS_NEW_PKG_KEY: &str = "sp.scripts.new_pkg";
pub(super) const SCRIPTS_NEW_CMD_KEY: &str = "sp.scripts.new_cmd";

pub(super) fn mini_icon_btn_dispatch(
    id: impl Into<ElementId>,
    icon: IconName,
    active: bool,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SidePanelAction,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    mini_icon_btn_dispatch_sized(id, icon, 13.0, active, disabled, tokens, action, dispatch)
}

pub(super) fn mini_icon_btn_dispatch_sized(
    id: impl Into<ElementId>,
    icon: IconName,
    icon_px: f32,
    active: bool,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SidePanelAction,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;

    let id=id.into();
    let selector=id.to_string();
    div()
        .id(id).debug_selector(move||selector)
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .when(active, |el| {
            el.bg(tokens.primary.alpha(0.16)).text_color(tokens.primary)
        })
        .when(!active && !disabled, |el| {
            el.cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .when(disabled, |el| el.text_color(muted.alpha(0.35)))
        .when(!disabled, |el| {
            el.on_click(move |_, window, cx| {
                dispatch(action.clone(), window, cx);
            })
        })
        .child(Icon::new(icon).size(px(icon_px)))
}

pub(super) fn toolbar_icon_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    active: bool,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SidePanelAction,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let id = id.into();
    let selector = id.to_string();
    div()
        .id(id).debug_selector(move || selector)
        .w(px(28.0))
        .h(px(28.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .text_color(muted)
        .when(active, |el| el.bg(tokens.muted.alpha(0.7)).text_color(fg))
        .when(!active && !disabled, |el| {
            el.cursor_pointer().hover(move |s| s.bg(tokens.muted.alpha(0.6)).text_color(fg))
        })
        .when(disabled, |el| el.opacity(0.4))
        .when(!disabled, |el| {
            el.on_click(move |_, window, cx| {
                dispatch(action.clone(), window, cx);
            })
        })
        .child(Icon::new(icon).size(px(14.0)))
}

pub(super) fn render_status_strip(_tokens: &NetcattyTokens, _notice: Option<&str>) -> Option<AnyElement> {
    // Electron side panels use transient toasts instead of a persistent blue status banner
    // (`sidepanel-270` / `sidepanel-372`).
    None
}

pub(super) fn mini_icon_btn<V: 'static>(
    id: &'static str,
    icon: IconName,
    active: bool,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SidePanelAction,
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;

    let label = match action {
        SidePanelAction::SftpNavigateParent => Some("sftp.up"),
        SidePanelAction::SftpRefresh => Some("common.refresh"),
        SidePanelAction::SftpToggleHostPicker => Some("selectHost.title"),
        _ => None,
    };
    div()
        .id(id)
        .when_some(label, |el, label| {
            let messages = crate::chrome::i18n::Messages::current(cx);
            let hint = messages.text(label);
            el.role(Role::Button)
                .aria_label(messages.text(label))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint).build(window, cx)
                })
        })
        .debug_selector(move||id.into())
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .when(active, |el| {
            el.bg(tokens.primary.alpha(0.16)).text_color(tokens.primary)
        })
        .when(!active && !disabled, |el| {
            el.cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        .when(disabled, |el| el.text_color(muted.alpha(0.35)))
        .when(!disabled, |el| {
            el.on_click(cx.listener(move |view, _, window, cx| {
                on_action(view, action.clone(), window, cx);
            }))
        })
        .child(Icon::new(icon).size(px(13.)))
}

pub(super) fn panel_empty_state(
    tokens: &NetcattyTokens,
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    div()
        .flex_1()
        .min_h(px(132.0))
        .w_full()
        .px(px(16.0))
        .py(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .child(
            div()
                .w(px(32.0))
                .h(px(32.0))
                .rounded_full()
                .bg(tokens.secondary.alpha(0.55))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).size(px(15.0)).text_color(muted)),
        )
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(muted)
                .text_center()
                .child(subtitle.into()),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 1. SFTP Quick Panel
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq)]
enum SftpSwitcherRow {
    Follow,
    Section(String),
    Connected { id: String, label: String },
    Saved { id: String, label: String },
}

struct SftpSwitcherListState {
    layout: ListState,
    rows: std::rc::Rc<Vec<SftpSwitcherRow>>,
}

impl SftpSwitcherListState {
    fn new() -> Self {
        Self {
            layout: ListState::new(0, ListAlignment::Top, px(280.0)),
            rows: std::rc::Rc::new(Vec::new()),
        }
    }

    fn update(&mut self, next: Vec<SftpSwitcherRow>) {
        let prev = self.rows.as_slice();
        let prefix = prev
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = prev[prefix..]
            .iter()
            .rev()
            .zip(next[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix + suffix != prev.len() || prefix + suffix != next.len() {
            let new_len = next.len();
            self.layout
                .splice(prefix..prev.len() - suffix, new_len - prefix - suffix);
            self.rows = std::rc::Rc::new(next);
        }
    }
}

#[derive(Default)]
struct SftpSwitcherLists(std::collections::HashMap<EntityId, SftpSwitcherListState>);

impl Global for SftpSwitcherLists {}

/// The shared file list handles errors after attachment. A first login
/// has no file list yet, so give it the same empty-pane retry treatment.
pub(crate) fn render_sftp_open_state(
    tokens: &NetcattyTokens,
    error: Option<&str>,
    retry: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let body = div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .text_color(tokens.muted_foreground);
    let Some(error) = error else {
        return body
            .debug_selector(|| "sp-sftp-opening".into())
            .child(netcatty_ui::controls::NcSpinner::new().size(24.).color(tokens.muted_foreground))
            .into_any_element();
    };
    let messages = crate::chrome::i18n::Messages::current(cx);
    body.debug_selector(|| "sp-sftp-open-error".into())
        .child(
            Icon::new(IconName::Unplug)
                .size(px(28.))
                .text_color(tokens.destructive.alpha(0.7)),
        )
        .child(
            div()
                .id("sp-sftp-open-error-text")
                .min_h_0()
                .w_full()
                .max_w(px(320.))
                .overflow_y_scroll()
                .px(px(24.))
                .line_height(px(19.5))
                .text_size(px(12.))
                .text_center()
                .child(messages.lookup(error).unwrap_or(error).to_owned()),
        )
        .child(
            NcButton::new("sp-sftp-open-retry", &to_ui_tokens(tokens))
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::DialogSm)
                .font_size(px(12.))
                .label(messages.text("sftp.retry"))
                .accessibility_label(messages.text("sftp.retry"))
                .on_click(move |_, window, cx| retry(window, cx)),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_sftp_panel<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpPanelState,
    actions: Option<AnyElement>,
    path_editor: Option<AnyElement>,
    content: Option<AnyElement>,
    transfer_queue: Option<AnyElement>,
    workspace_host: Option<SftpWorkspaceHost>,
    connected_hosts: &[crate::chrome::sftp::connected_hosts::SftpConnectedHostEntry],
    available_hosts: &[crate::model::HostEntry],
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;
    let primary = tokens.primary;
    let at_root = state.cwd.is_empty() || state.cwd == "/";
    let show_switcher = workspace_host.is_some();
    let view_id = cx.entity_id();
    let switcher_list = if show_switcher && state.host_picker_open {
        let query = state.host_picker_query.trim().to_ascii_lowercase();
        let matches_host = |label: &str, hostname: &str, username: &str| {
            query.is_empty()
                || label.to_ascii_lowercase().contains(&query)
                || hostname.to_ascii_lowercase().contains(&query)
                || username.to_ascii_lowercase().contains(&query)
        };
        let connected_ids: std::collections::HashSet<&str> = connected_hosts
            .iter()
            .map(|entry| entry.host.id.as_str())
            .collect();
        let filtered_connected: Vec<_> = connected_hosts
            .iter()
            .filter(|item| {
                matches_host(
                    &item.host.label,
                    &item.host.hostname,
                    &item.host.username,
                )
            })
            .collect();
        let mut saved_hosts: Vec<&crate::model::HostEntry> = available_hosts
            .iter()
            .filter(|h| {
                matches!(
                    h.protocol,
                    crate::model::HostProtocol::Ssh
                        | crate::model::HostProtocol::Mosh
                        | crate::model::HostProtocol::Et
                        | crate::model::HostProtocol::Telnet
                ) && !connected_ids.contains(h.id.as_str())
                    && matches_host(&h.label, &h.hostname, &h.username)
            })
            .collect();
        saved_hosts.sort_by_cached_key(|h| h.label.to_lowercase());
        let mut rows = Vec::with_capacity(
            1 + usize::from(!filtered_connected.is_empty())
                + filtered_connected.len()
                + usize::from(!saved_hosts.is_empty())
                + saved_hosts.len(),
        );
        rows.push(SftpSwitcherRow::Follow);
        if !filtered_connected.is_empty() {
            rows.push(SftpSwitcherRow::Section(format!(
                "Connected ({})",
                filtered_connected.len()
            )));
            rows.extend(filtered_connected.into_iter().map(|item| SftpSwitcherRow::Connected {
                id: item.host.id.clone(),
                label: item.host.label.clone(),
            }));
        }
        if !saved_hosts.is_empty() {
            rows.push(SftpSwitcherRow::Section(format!(
                "Saved Hosts ({})",
                saved_hosts.len()
            )));
            rows.extend(saved_hosts.into_iter().map(|host| SftpSwitcherRow::Saved {
                id: host.id.clone(),
                label: host.label.clone(),
            }));
        }
        if !cx.has_global::<SftpSwitcherLists>() {
            cx.set_global(SftpSwitcherLists::default());
        }
        let (layout, rows) = {
            let entry = cx
                .global_mut::<SftpSwitcherLists>()
                .0
                .entry(view_id)
                .or_insert_with(SftpSwitcherListState::new);
            entry.update(rows);
            (entry.layout.clone(), entry.rows.clone())
        };
        Some((layout, rows, cx.weak_entity()))
    } else {
        if cx.has_global::<SftpSwitcherLists>() {
            cx.global_mut::<SftpSwitcherLists>().0.remove(&view_id);
        }
        None
    };

    div()
        .id("sp-sftp-root")
        .debug_selector(|| "sp-sftp-root".into())
        .bg(tokens.background)
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        // Compact host header + connected hosts switcher (`SftpSidePanel.tsx` / `sidepanel-141, 158`)
        .when_some(workspace_host, |root, host| root.child(
            div()
                .id("sp-sftp-host-header")
                .debug_selector(|| "sp-sftp-host-header".into())
                .w_full()
                .h(px(32.0))
                .px(px(12.0))
                .flex_shrink_0()
                .bg(tokens.muted.alpha(0.20))
                .border_b_1()
                .border_color(tokens.border.alpha(0.5))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(host.render(tokens))
                .child(mini_icon_btn(
                    "sp-sftp-host-switcher",
                    IconName::ArrowLeftRight,
                    state.host_picker_open,
                    false,
                    tokens,
                    SidePanelAction::SftpToggleHostPicker,
                    on_action.clone(),
                    cx,
                )),
        ))
        // Row 1: Path & navigation toolbar (`sftp-183`)
        .child(
            div()
                .id("sp-sftp-path-bar")
                .debug_selector(|| "sp-sftp-path-bar".into())
                .w_full()
                .flex_shrink_0()
                .border_b_1()
                .border_color(tokens.border.alpha(0.40))
                .bg(tokens.secondary.alpha(0.20))
                .child(path_editor.unwrap_or_else(|| {
                    // Until the file browser attaches, keep retry available.
                    div()
                        .w_full()
                        .px(px(8.0))
                        .py(px(5.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(mini_icon_btn(
                            "sp-sftp-parent", IconName::ArrowUp, false, at_root, tokens,
                            SidePanelAction::SftpNavigateParent, on_action.clone(), cx,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(px(4.0))
                                .bg(tokens.secondary)
                                .border_1()
                                .border_color(tokens.border.alpha(0.55))
                                .flex()
                                .items_center()
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(11.0))
                                .text_color(fg)
                                .truncate()
                                .child(if state.cwd.is_empty() {
                                    "--".to_string()
                                } else {
                                    state.cwd.clone()
                                })
                        )
                        .child(mini_icon_btn(
                            "sp-sftp-refresh", IconName::RefreshCw, false, false, tokens,
                            SidePanelAction::SftpRefresh, on_action.clone(), cx,
                        ))
                        .into_any_element()
                })),
        )
        .when_some(actions, |row, actions| row.child(actions))
        .when_some(
            render_status_strip(tokens, state.status_notice.as_deref()),
            |el, strip| el.child(strip),
        )
        .when_some(content, |root, files| root.child(files))
        .when_some(transfer_queue, |root, queue| root.child(queue))
        // Floating connected hosts / saved hosts switcher menu
        .when_some(switcher_list, |root, (layout, rows, owner)| {
            let on_dismiss = on_action.clone();
            let on_pick_base = on_action.clone();
            let ui_tokens = to_ui_tokens(tokens);
            root.child(
                div()
                    .id("sp-sftp-host-picker-backdrop")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        on_dismiss(view, SidePanelAction::SftpToggleHostPicker, window, cx);
                    }))
                    .child(
                        div()
                            .id("sp-sftp-host-picker-menu")
                            .debug_selector(|| "sp-sftp-host-picker-menu".into())
                            .absolute()
                            .top(px(32.0))
                            .right(px(8.0))
                            .w(px(236.0))
                            .max_h(px(280.0))
                            .p(px(6.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(tokens.border.alpha(0.65))
                            .bg(tokens.popover)
                            .text_color(tokens.popover_foreground)
                            .shadow(ui_tokens.popover_shadow())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .flex()
                            .flex_col()
                            .child(
                                gpui_kit::list(layout, move |ix, _, _| {
                                    let row: AnyElement = match &rows[ix] {
                                        SftpSwitcherRow::Follow => {
                                            let owner = owner.clone();
                                            let on_follow = on_pick_base.clone();
                                            div()
                                                .id("sp-sftp-host-follow")
                                                .debug_selector(|| "sp-sftp-host-follow".into())
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .rounded(px(4.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(fg)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(move |_, window, cx| {
                                                    let _ = owner.update(cx, |view, cx| {
                                                        on_follow(
                                                            view,
                                                            SidePanelAction::SftpSwitchHost(None),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    Icon::new(IconName::SquareTerminal)
                                                        .size(px(13.0))
                                                        .text_color(primary),
                                                )
                                                .child("Follow Focused Terminal")
                                                .into_any_element()
                                        }
                                        SftpSwitcherRow::Section(title) => div()
                                            .px(px(8.0))
                                            .pt(px(4.0))
                                            .pb(px(2.0))
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(muted)
                                            .child(title.clone())
                                            .into_any_element(),
                                        SftpSwitcherRow::Connected { id, label } => {
                                            let owner = owner.clone();
                                            let on_pick = on_pick_base.clone();
                                            let host_id = id.clone();
                                            div()
                                                .id(SharedString::from(format!(
                                                    "sp-sftp-host-conn-{host_id}"
                                                )))
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .rounded(px(4.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(fg)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(move |_, window, cx| {
                                                    let _ = owner.update(cx, |view, cx| {
                                                        on_pick(
                                                            view,
                                                            SidePanelAction::SftpSwitchHost(Some(
                                                                host_id.clone(),
                                                            )),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    Icon::new(IconName::Server)
                                                        .size(px(12.0))
                                                        .text_color(rgb(EMERALD_500)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(label.clone()),
                                                )
                                                .into_any_element()
                                        }
                                        SftpSwitcherRow::Saved { id, label } => {
                                            let owner = owner.clone();
                                            let on_pick = on_pick_base.clone();
                                            let host_id = id.clone();
                                            div()
                                                .id(SharedString::from(format!(
                                                    "sp-sftp-host-saved-{host_id}"
                                                )))
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .rounded(px(4.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .text_size(px(11.5))
                                                .text_color(fg)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(move |_, window, cx| {
                                                    let _ = owner.update(cx, |view, cx| {
                                                        on_pick(
                                                            view,
                                                            SidePanelAction::SftpSwitchHost(Some(
                                                                host_id.clone(),
                                                            )),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    Icon::new(IconName::Server)
                                                        .size(px(12.0))
                                                        .text_color(rgb(SKY_500)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(label.clone()),
                                                )
                                                .into_any_element()
                                        }
                                    };
                                    div()
                                        .w_full()
                                        .when(ix > 0, |el| el.pt(px(2.0)))
                                        .child(row)
                                        .into_any_element()
                                })
                                .with_sizing_behavior(ListSizingBehavior::Infer)
                                .max_h(px(268.0))
                                .w_full(),
                            ),
                    ),
            )
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 2. Host Browser (1:1 `components/HostBrowserSidePanel.tsx` + live WKWebView viewport)
// ---------------------------------------------------------------------------

