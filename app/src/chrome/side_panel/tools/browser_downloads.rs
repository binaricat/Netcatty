use super::*;
use netcatty_transport::host_browser::BrowserDownload;

fn running(item: &BrowserDownload) -> bool {
    matches!(item.status.as_str(), "waiting" | "progressing")
}

fn bytes(value: u64) -> String {
    if value < 1024 {
        return format!("{value} B");
    }
    // JS toFixed(1) rounds exact halves up. Rust floating-point formatting
    // uses nearest-even (1.25 MB would incorrectly appear as 1.2 MB).
    let (unit, divisor) = if value < (1 << 20) {
        ("KB", 1u128 << 10)
    } else if value < (1 << 30) {
        ("MB", 1u128 << 20)
    } else {
        ("GB", 1u128 << 30)
    };
    let tenths = (u128::from(value) * 10 + divisor / 2) / divisor;
    format!("{}.{} {unit}", tenths / 10, tenths % 10)
}

pub(super) fn action_button(
    el: Stateful<Div>,
    label: &'static str,
    action: SidePanelAction,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let key = dispatch.clone();
    let command = action.clone();
    el.role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .on_key_down(move |ev, w, cx| {
            if matches!(ev.keystroke.key.as_str(), "enter" | "space")
                && ev.keystroke.modifiers == Modifiers::default()
            {
                cx.stop_propagation();
                w.prevent_default();
                if !ev.is_held {
                    key(command.clone(), w, cx);
                }
            }
        })
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            dispatch(action.clone(), w, cx)
        })
}

#[derive(IntoElement)]
struct Toggle {
    active: bool,
    tokens: NetcattyTokens,
    dispatch: SidePanelDispatcher,
}

pub(super) fn toggle(
    state: &HostBrowserPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
) -> impl IntoElement {
    Toggle {
        active: state.downloads.iter().any(running),
        tokens: *tokens,
        dispatch,
    }
}

impl RenderOnce for Toggle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = self.tokens;
        let label = Messages::current(cx).text("terminal.browser.downloads");
        div()
            .relative()
            .size(px(28.))
            .flex_none()
            .child(action_button(
                div()
                    .id("hb-downloads-toggle")
                    .debug_selector(|| "hb-downloads-toggle".into())
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(tokens.muted_foreground)
                    .hover(|s| {
                        s.bg(tokens.secondary.alpha(0.7))
                            .text_color(tokens.foreground)
                    })
                    .focus_visible(|s| s.bg(tokens.accent))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)
                    })
                    .child(Icon::new(IconName::Download).size(px(14.))),
                label,
                SidePanelAction::BrowserToggleDownloads,
                self.dispatch,
            ))
            .when(self.active, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(tokens.primary),
                )
            })
    }
}

fn file_actions(
    item: &BrowserDownload,
    tokens: &NetcattyTokens,
    open: bool,
    dispatch: SidePanelDispatcher,
    cx: &App,
) -> AnyElement {
    let t = crate::chrome::i18n::Messages::current(cx);
    let id = item.id.clone();
    let trigger_id = format!("hb-dl-more-{id}");
    let mut choices = Vec::new();
    if item.status == "completed" && !item.missing {
        choices.extend([
            ("open", "terminal.browser.openFile"),
            ("save-as", "terminal.browser.saveAs"),
            ("reveal", "terminal.browser.reveal"),
        ]);
    }
    choices.push(if running(item) {
        ("cancel", "terminal.browser.cancelDownload")
    } else {
        ("remove", "terminal.browser.removeDownload")
    });
    let surface = tokens.popover;
    let fg = tokens.popover_foreground;
    let border = tokens.border.alpha(0.6);
    let hover = tokens.accent;
    let active = tokens.accent_foreground;
    let on_toggle = dispatch.clone();
    let selected = id.clone();
    gpui_kit::base::Popover::new(SharedString::from(format!("hb-dl-menu-{id}")))
        .open(open)
        .anchor(Anchor::TopRight)
        .offset(px(4.))
        .on_open_change(move |show, w, cx| {
            on_toggle(
                SidePanelAction::BrowserDownloadMenu(selected.clone(), *show),
                w,
                cx,
            )
        })
        .trigger_with(move |_, _, _| {
            let selector = trigger_id.clone();
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .size(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .rounded(px(RADIUS_MD))
                .role(Role::Button)
                .aria_label(t.text("terminal.browser.more"))
                .hover(move |s| s.bg(hover).text_color(active))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(t.text("terminal.browser.more"))
                        .build(w, cx)
                })
                .child(Icon::new(IconName::Ellipsis).size(px(13.)))
                .into_any_element()
        })
        .content(move |_, _, _| {
            let mut list = div()
                .debug_selector(|| "hb-download-file-actions".into())
                .occlude()
                .w(px(160.))
                .p(px(4.))
                .bg(surface)
                .text_color(fg)
                .border_1()
                .border_color(border)
                .rounded(px(6.))
                .shadow_md()
                .flex()
                .flex_col();
            for &(command, key) in &choices {
                let id = id.clone();
                let selector = format!("hb-dl-item-{command}-{id}");
                let action = dispatch.clone();
                list = list.child(action_button(
                    div()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector)
                        .role(Role::Button)
                        .w_full()
                        .h(px(36.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover).text_color(active))
                        .focus_visible(move |s| s.bg(hover).text_color(active))
                        .child(t.text(key)),
                    t.text(key),
                    SidePanelAction::BrowserDownloadCommand(command, id),
                    action,
                ));
            }
            list
        })
        .into_any_element()
}

struct DownloadListState {
    layout: ListState,
    hinted_width: Pixels,
    keys: Vec<(String, bool)>,
}

impl DownloadListState {
    fn new() -> Self {
        Self {
            layout: ListState::new(0, ListAlignment::Top, px(320.)),
            hinted_width: px(0.),
            keys: Vec::new(),
        }
    }

    fn update(&mut self, next: Vec<(String, bool)>) {
        let prefix = self
            .keys
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.keys[prefix..]
            .iter()
            .rev()
            .zip(next[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let changed = prefix + suffix != self.keys.len() || prefix + suffix != next.len();
        if changed {
            let new_len = next.len();
            self.layout
                .splice(prefix..self.keys.len() - suffix, new_len - prefix - suffix);
            self.keys = next;
        }
        // GPUI discards height estimates on a width change (including first
        // layout). Restore the minimum row height for unmeasured rows only,
        // or a large scroll stops at the end of the current overscan range.
        let width = self.layout.viewport_bounds().size.width;
        if changed || width != self.hinted_width {
            self.layout = self.layout.clone().with_uniform_item_height(px(50.5));
            self.hinted_width = width;
        }
    }
}

fn download_icon_button(
    cmd: &'static str,
    id: &str,
    icon: IconName,
    key: &'static str,
    t: Messages,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let label = t.text(key);
    let selector = format!("hb-download-{cmd}-{id}");
    action_button(
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .hover(|s| s.bg(tokens.accent).text_color(tokens.accent_foreground))
            .focus_visible(|s| s.bg(tokens.accent))
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .child(Icon::new(icon).size(px(if cmd == "open-folder" { 14. } else { 13. })))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)),
        label,
        SidePanelAction::BrowserDownloadCommand(cmd, id.to_owned()),
        dispatch,
    )
}

fn render_download_row(
    item: &BrowserDownload,
    tokens: &NetcattyTokens,
    menu_open: bool,
    dispatch: SidePanelDispatcher,
    t: Messages,
    cx: &App,
) -> AnyElement {
    let can_open = item.status == "completed" && !item.missing;
    let status = if item.missing {
        "missing"
    } else {
        &item.status
    };
    let mut detail = t
        .text(match status {
            "completed" => "terminal.browser.completed",
            "waiting" => "terminal.browser.waiting",
            "progressing" => "terminal.browser.progressing",
            "cancelled" => "terminal.browser.cancelled",
            "missing" => "terminal.browser.missing",
            _ => "terminal.browser.interrupted",
        })
        .to_string();
    if item.status == "progressing" {
        detail.push_str(&format!(" · {}", bytes(item.received)));
        if item.total > 0 {
            detail.push_str(&format!(" / {}", bytes(item.total)));
        }
    } else if item.status == "completed" {
        detail.push_str(&format!(
            " · {}",
            bytes(if item.total > 0 {
                item.total
            } else {
                item.received
            })
        ));
    }
    let width = if item.total == 0 {
        0.2
    } else {
        (item.received as f32 / item.total as f32).min(1.)
    };
    let filename = item.filename.clone();
    let row_id = format!("hb-download-row-{}", item.id);
    let bar_id = format!("hb-download-progress-{}", item.id);
    let info = div()
        .min_w_0()
        .flex_1()
        .child(
            div()
                .id("filename")
                .truncate()
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(filename.clone()).build(w, cx)
                })
                .text_size(px(12.))
                .line_height(px(16.))
                .child(item.filename.clone()),
        )
        .child(
            div()
                .mt(px(2.))
                .truncate()
                .text_size(px(11.))
                .line_height(px(16.5))
                .text_color(tokens.muted_foreground)
                .child(detail),
        )
        .when(item.status == "progressing", |s| {
            s.child(
                div()
                    .mt(px(4.))
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(tokens.secondary)
                    .child({
                        let bar = div()
                            .debug_selector(move || bar_id)
                            .h_full()
                            .w(relative(width))
                            .bg(tokens.primary);
                        if item.total == 0 && !cx.reduce_motion() {
                            bar.with_animation(
                                "indeterminate",
                                Animation::new(std::time::Duration::from_secs(2)).repeat(),
                                |el, phase| {
                                    el.opacity(0.75 + 0.25 * (phase * std::f32::consts::TAU).cos())
                                },
                            )
                            .into_any_element()
                        } else {
                            bar.into_any_element()
                        }
                    }),
            )
        });
    div()
        .id(SharedString::from(row_id.clone()))
        .debug_selector(move || row_id)
        .w_full()
        .hover(|s| s.bg(tokens.secondary.alpha(0.5)))
        .flex()
        .items_center()
        .gap(px(8.))
        .p(px(8.))
        .rounded(px(6.))
        .child(
            Icon::new(IconName::File)
                .size(px(16.))
                .text_color(tokens.muted_foreground),
        )
        .child(info)
        .when(running(item), |el| {
            el.child(download_icon_button(
                "cancel",
                &item.id,
                IconName::X,
                "terminal.browser.cancelDownload",
                t,
                tokens,
                dispatch.clone(),
            ))
        })
        .when(can_open, |el| {
            el.child(download_icon_button(
                "reveal",
                &item.id,
                IconName::FolderOpen,
                "terminal.browser.reveal",
                t,
                tokens,
                dispatch.clone(),
            ))
        })
        .child(file_actions(item, tokens, menu_open, dispatch, cx))
        .into_any_element()
}

// A download may open the panel programmatically while the terminal owns focus.
// Keep that focus and intercept only a plain Escape while this layer is mounted.
struct DownloadEscape {
    armed: Option<(SidePanelDispatcher, Option<String>)>,
    _subscription: Subscription,
}

fn bind_escape(
    state: &HostBrowserPanelState,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) {
    let owner = window.window_handle();
    let binding = window.use_keyed_state(
        "hb-downloads-escape",
        cx,
        |_, cx: &mut Context<DownloadEscape>| {
            let weak = cx.weak_entity();
            DownloadEscape {
                armed: None,
                _subscription: cx.intercept_keystrokes(move |event, w, cx| {
                    if w.window_handle() != owner
                        || event.keystroke.key != "escape"
                        || event.keystroke.modifiers != Modifiers::default()
                        || w.default_prevented()
                        || netcatty_ui::overlay::has_window_dialog(w, cx)
                    {
                        return;
                    }
                    // Consume once per frame so repeated events cannot toggle a closed panel back on.
                    let Ok(Some((dispatch, menu))) = weak.update(cx, |s, _| s.armed.take()) else {
                        return;
                    };
                    w.prevent_default();
                    cx.stop_propagation();
                    let action = match menu {
                        Some(id) => SidePanelAction::BrowserDownloadMenu(id, false),
                        None => SidePanelAction::BrowserToggleDownloads,
                    };
                    dispatch(action, w, cx);
                }),
            }
        },
    );
    binding.update(cx, |s, _| {
        s.armed = (state.site_icon_menu.is_none() && state.site_icon_editor.is_none())
            .then(|| (dispatch, state.download_menu.clone()));
    });
}

pub(super) fn panel(
    state: &HostBrowserPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = crate::chrome::i18n::Messages::current(cx);
    bind_escape(state, dispatch.clone(), window, cx);
    let list_entity = window.use_keyed_state(
        SharedString::from("hb-downloads-virtual-list"),
        cx,
        |_, _| DownloadListState::new(),
    );
    let keys: Vec<(String, bool)> = state
        .downloads
        .iter()
        .map(|item| (item.id.clone(), item.status == "progressing"))
        .collect();
    let layout = list_entity.update(cx, |s, _| {
        s.update(keys);
        s.layout.clone()
    });
    let list = if state.downloads.is_empty() {
        div()
            .id("hb-download-rows")
            .max_h(px(320.))
            .p(px(4.))
            .child(
                div()
                    .px(px(12.))
                    .py(px(32.))
                    .line_height(px(16.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(tokens.muted_foreground)
                    .child(t.text("terminal.browser.downloadEmpty")),
            )
    } else {
        let downloads = std::rc::Rc::new(state.downloads.clone());
        let download_menu = state.download_menu.clone();
        let palette = *tokens;
        let row_dispatch = dispatch.clone();
        div()
            .id("hb-download-rows")
            .debug_selector(|| "hb-download-rows".into())
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(px(320.))
            .p(px(4.))
            .child(
                gpui_kit::list(layout, move |ix, _, cx| {
                    let item = &downloads[ix];
                    render_download_row(
                        item,
                        &palette,
                        download_menu.as_deref() == Some(item.id.as_str()),
                        row_dispatch.clone(),
                        t,
                        cx,
                    )
                })
                .with_sizing_behavior(ListSizingBehavior::Infer)
                .min_h_0()
                .max_h(px(312.))
                .w_full(),
            )
    };
    let clear = dispatch.clone();
    let header = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .child(
            div()
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t.text("terminal.browser.downloads")),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(tokens.muted_foreground)
                        .child(t.text("terminal.browser.downloadLocation")),
                ),
        )
        .child(download_icon_button(
            "open-folder",
            "",
            IconName::FolderOpen,
            "terminal.browser.openFolder",
            t,
            tokens,
            dispatch.clone(),
        ));
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_end()
        .pt(px(68.))
        .pb(px(8.))
        .px(px(8.))
        // Clicks in the terminal are outside this side panel's own backdrop.
        // A child menu may extend past it and manages its own outside click.
        .when(state.download_menu.is_none(), |el| {
            let close = dispatch.clone();
            el.on_mouse_down_out(move |_, w, cx| {
                close(SidePanelAction::BrowserToggleDownloads, w, cx);
            })
        })
        .child(
            div()
                .id("hb-downloads-dismiss")
                .debug_selector(|| "hb-downloads-dismiss".into())
                .absolute()
                .inset_0()
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    dispatch(SidePanelAction::BrowserToggleDownloads, w, cx);
                }),
        )
        .child(
            div()
                .id("hb-downloads-panel")
                .debug_selector(|| "hb-downloads-panel".into())
                .occlude()
                // Measure against the side panel, which can be shorter than
                // the window. Only the virtual list shrinks under pressure.
                .flex()
                .flex_col()
                .min_h_0()
                .w(px(380.).min((window.viewport_size().width - px(24.)).max(px(1.))))
                .max_w_full()
                .rounded(px(8.))
                .overflow_hidden()
                .border_1()
                .border_color(tokens.border.alpha(0.6))
                .bg(tokens.popover)
                .text_color(tokens.popover_foreground)
                .shadow_md()
                .child(header)
                .child(list)
                .when(state.downloads.iter().any(|item| !running(item)), |el| {
                    el.child(
                        div()
                            .w_full()
                            .flex_none()
                            .p(px(4.))
                            .border_t_1()
                            .border_color(tokens.border.alpha(0.5))
                            .child(
                                NcButton::new("hb-dl-clear", &to_ui_tokens(tokens))
                                    .accessibility_label(t.text("terminal.browser.clearDownloads"))
                                    .full_width()
                                    .size(NcButtonSize::Sm)
                                    .font_size(px(12.))
                                    .variant(NcButtonVariant::Ghost)
                                    .label(t.text("terminal.browser.clearDownloads"))
                                    .on_click(move |_, w, cx| {
                                        clear(
                                            SidePanelAction::BrowserDownloadCommand(
                                                "clear",
                                                String::new(),
                                            ),
                                            w,
                                            cx,
                                        )
                                    }),
                            ),
                    )
                }),
        )
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
