//! SFTP host picker: the centered `Select Host` dialog of Electron
//! `components/sftp/SftpHostPicker.tsx` (`max-w-lg`, search row, Local/Hosts sections,
//! 44px rows, 360px list cap).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::collation;
use netcatty_ui::overlay::window_dialog_overlay;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::RADIUS_LG;

use crate::chrome::distro_avatar::{AvatarSize, render_host_distro_badge_with_override};
use crate::chrome::protocol_visuals::EMERALD_400;
use crate::chrome::sftp::connected_hosts::{sftp_host_endpoints_equal, SftpConnectedHostEntry};
use crate::chrome::sftp::state::{
    HostPickerEntry, SftpAction, SftpPaneSide, SftpPaneState, SftpSwitchTarget, SftpWorkspaceState,
};
use crate::chrome::sftp::SftpBoundInput;
use crate::model::{HostEntry, HostProtocol};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::to_ui_tokens;

const DIALOG_WIDTH: f32 = 512.0;
const SEARCH_ROW_HEIGHT: f32 = 57.0;
const BORDER_WIDTH: f32 = 1.0;
const LIST_MAX_HEIGHT: f32 = 360.0;
const HEADER_ROW_HEIGHT: f32 = 32.0;
const ITEM_ROW_HEIGHT: f32 = 44.0;
const EMPTY_ROW_HEIGHT: f32 = 56.0;
const ITEM_CONTENT_HEIGHT: f32 = 40.0;
const LOCAL_CONTENT_HEIGHT: f32 = 44.0;

type ActionDispatch = Rc<dyn Fn(SftpAction, &mut Window, &mut App)>;

enum HostPickerRow {
    Header(String),
    Local {
        id: SharedString,
        active: bool,
        action: SftpAction,
        title: String,
        desc: String,
    },
    Connected {
        id: SharedString,
        host: HostEntry,
        active: bool,
        action: SftpAction,
        meta: String,
    },
    Saved {
        id: SharedString,
        host: HostEntry,
        active: bool,
        action: SftpAction,
        meta: String,
    },
    Empty(String),
}

struct HostPickerListState {
    list: ListState,
    keys: Vec<(u8, String)>,
    query: String,
}

#[derive(IntoElement)]
struct VirtualHostPickerList {
    id: SharedString,
    query: String,
    rows: Rc<Vec<HostPickerRow>>,
    row_keys: Vec<(u8, String)>,
    selected_visual: Option<usize>,
    is_first_item_selected: bool,
    list_height: f32,
    total_height: f32,
    row_hover: Hsla,
    row_selected: Hsla,
    muted: Hsla,
    keyboard_nav: bool,
    dispatch: ActionDispatch,
}

impl RenderOnce for VirtualHostPickerList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state_entity = window.use_keyed_state(
            SharedString::from(format!("{}-list-state", self.id)),
            cx,
            |_, _| HostPickerListState {
                list: ListState::new(0, ListAlignment::Top, px(ITEM_ROW_HEIGHT * 4.0))
                    .with_uniform_item_height(px(ITEM_ROW_HEIGHT)),
                keys: Vec::new(),
                query: String::new(),
            },
        );
        let list_state = state_entity.update(cx, |s, _| {
            let query_changed = s.query != self.query;
            if query_changed || (s.keys.is_empty() && !self.row_keys.is_empty()) {
                s.list
                    .reset_with_uniform_height(self.row_keys.len(), px(ITEM_ROW_HEIGHT));
                s.keys = self.row_keys;
                s.query = self.query;
            } else if s.keys != self.row_keys {
                let prefix = s
                    .keys
                    .iter()
                    .zip(&self.row_keys)
                    .take_while(|(a, b)| a == b)
                    .count();
                let suffix = s.keys[prefix..]
                    .iter()
                    .rev()
                    .zip(self.row_keys[prefix..].iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                s.list.splice(
                    prefix..s.keys.len() - suffix,
                    self.row_keys.len() - prefix - suffix,
                );
                s.keys = self.row_keys;
            }
            if let Some(visual) = self.selected_visual {
                if self.is_first_item_selected {
                    s.list.scroll_to(ListOffset {
                        item_ix: 0,
                        offset_in_item: px(0.0),
                    });
                } else if s.list.viewport_bounds().size.height > px(0.0) {
                    s.list.scroll_to_reveal_item(visual);
                } else {
                    s.list.scroll_to(ListOffset {
                        item_ix: visual,
                        offset_in_item: px(0.0),
                    });
                }
            }
            s.list.clone()
        });

        let rows = self.rows;
        let row_hover = self.row_hover;
        let row_selected = self.row_selected;
        let muted = self.muted;
        let keyboard_nav = self.keyboard_nav;
        let dispatch = self.dispatch;
        let thumb_bg = muted.alpha(0.28);
        let thumb_hover = muted.alpha(0.55);
        let show_scrollbar = self.total_height > LIST_MAX_HEIGHT;

        div()
            .id(self.id)
            .relative()
            .w_full()
            .h(px(self.list_height))
            .overflow_hidden()
            .child(
                gpui_kit::list(list_state.clone(), move |ix, _window, _cx| {
                    render_picker_row(
                        &rows[ix],
                        row_hover,
                        row_selected,
                        muted,
                        keyboard_nav,
                        &dispatch,
                    )
                })
                .size_full()
                .pr(px(10.0)),
            )
            .when(show_scrollbar, |el| {
                el.child(
                    Scrollbar::vertical(&list_state)
                        .mode(ScrollbarMode::Always)
                        .styles(move |styles| {
                            styles
                                .track(|s| s.bg(Hsla::transparent_black()))
                                .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                                .thumb_hover(move |s| s.bg(thumb_hover))
                                .thumb_active(move |s| s.bg(thumb_hover))
                        }),
                )
            })
    }
}

#[derive(IntoElement)]
pub(super) struct HostPickerOverlay {
    backdrop: AnyElement,
}

impl RenderOnce for HostPickerOverlay {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        window_dialog_overlay(self.backdrop, window)
    }
}

fn picker_meta(host: &HostEntry) -> String {
    let endpoint = if host.username.is_empty() {
        host.hostname.clone()
    } else {
        format!("{}@{}", host.username, host.hostname)
    };
    match host
        .group
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        Some(group) => format!("{endpoint} · {group}"),
        None => endpoint,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_host_picker<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    entry: HostPickerEntry,
    available_hosts: &[HostEntry],
    connected_hosts: &[SftpConnectedHostEntry],
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let ui_tokens = to_ui_tokens(tokens);
    let side = pane.side;
    let p = side.id_prefix();
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let query = state.host_picker_query(side, entry);
    let needle = super::state::search_term(query);
    let switch_tab_id = (entry == HostPickerEntry::SwitchTab)
        .then(|| pane.active_tab_id.clone())
        .filter(|id| !id.is_empty());

    let matches_query = |h: &HostEntry, with_username: bool| -> bool {
        needle.is_empty()
            || h.label.to_lowercase().contains(&needle)
            || h.hostname.to_lowercase().contains(&needle)
            || (with_username && h.username.to_lowercase().contains(&needle))
    };

    let connected_matches: Vec<SftpConnectedHostEntry> = connected_hosts
        .iter()
        .filter(|item| matches_query(&item.host, true))
        .cloned()
        .collect();
    let connected_by_host_id: std::collections::HashMap<&str, &HostEntry> = connected_matches
        .iter()
        .map(|item| (item.host.id.as_str(), &item.host))
        .collect();

    let mut sftp_hosts: Vec<HostEntry> = available_hosts
        .iter()
        .filter(|h| {
            matches!(
                h.protocol,
                HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et | HostProtocol::Telnet
            )
        })
        .filter(|h| {
            connected_by_host_id
                .get(h.id.as_str())
                .is_none_or(|live| !sftp_host_endpoints_equal(h, live))
        })
        .filter(|h| matches_query(h, false))
        .cloned()
        .collect();
    sftp_hosts.sort_by(|a, b| collation::compare(&a.label, &b.label));

    let count = 1 + connected_matches.len() + sftp_hosts.len();
    let selected = netcatty_ui::virtual_list::clamp_list_index(
        state.host_picker_selected_index.get() as isize,
        count,
    );
    state.host_picker_selected_index.set(selected);

    enum PickerSelection {
        Local,
        Connected(SftpConnectedHostEntry),
        Saved(HostEntry),
    }
    let selected_item = if selected == 0 {
        PickerSelection::Local
    } else if selected <= connected_matches.len() {
        PickerSelection::Connected(connected_matches[selected - 1].clone())
    } else {
        PickerSelection::Saved(sftp_hosts[selected - 1 - connected_matches.len()].clone())
    };
    let make_select_action = move |selection: PickerSelection| -> SftpAction {
        match (switch_tab_id.clone(), selection) {
            (Some(tab_id), PickerSelection::Local) => SftpAction::SwitchTabTarget {
                side,
                tab_id,
                target: SftpSwitchTarget::Local,
            },
            (Some(tab_id), PickerSelection::Connected(item)) => SftpAction::SwitchTabTarget {
                side,
                tab_id,
                target: SftpSwitchTarget::Host {
                    host: item.host,
                    source_session_id: Some(item.session_id),
                },
            },
            (Some(tab_id), PickerSelection::Saved(host)) => SftpAction::SwitchTabTarget {
                side,
                tab_id,
                target: SftpSwitchTarget::Host {
                    host,
                    source_session_id: None,
                },
            },
            (None, PickerSelection::Local) => SftpAction::OpenLocalTab(side),
            (None, PickerSelection::Connected(item)) => SftpAction::OpenConnectedHostTab {
                side,
                host: item.host,
                source_session_id: Some(item.session_id),
            },
            (None, PickerSelection::Saved(host)) => SftpAction::OpenHostTab { side, host },
        }
    };
    let local_action = make_select_action(PickerSelection::Local);
    let enter_action = make_select_action(selected_item);
    let switch_id_for_connected = (entry == HostPickerEntry::SwitchTab)
        .then(|| pane.active_tab_id.clone())
        .filter(|id| !id.is_empty());
    let switch_id_for_saved = switch_id_for_connected.clone();
    let on_enter = on_action.clone();
    let on_step = on_action.clone();
    let on_local = on_action.clone();
    let on_search = on_action.clone();
    let on_close = on_action.clone();
    let on_backdrop = on_action.clone();
    let on_escape = on_action.clone();

    let row_hover = tokens.muted.alpha(0.5);
    let row_selected = tokens.primary.alpha(0.15);
    let keyboard_nav = state.host_picker_keyboard_nav.get();
    let mut rows: Vec<HostPickerRow> = Vec::with_capacity(count + 4);
    let mut row_keys: Vec<(u8, String)> = Vec::with_capacity(count + 4);
    let mut total_height = 0.0_f32;
    let mut item_visual_index: Vec<usize> = Vec::with_capacity(count);

    let local_header = messages.text("sftp.picker.local.badge").to_string();
    row_keys.push((0, local_header.clone()));
    rows.push(HostPickerRow::Header(local_header));
    total_height += HEADER_ROW_HEIGHT;

    item_visual_index.push(rows.len());
    let local_id = SharedString::from(format!("sftp-pick-local-{p}"));
    row_keys.push((1, local_id.to_string()));
    rows.push(HostPickerRow::Local {
        id: local_id,
        active: selected == 0,
        action: local_action.clone(),
        title: messages.text("sftp.picker.local.title").to_string(),
        desc: messages.text("sftp.picker.local.desc").to_string(),
    });
    total_height += ITEM_ROW_HEIGHT;

    let no_connected_matches = connected_matches.is_empty();
    if !no_connected_matches {
        let connected_header = messages.text("sftp.picker.connected.section").to_string();
        row_keys.push((0, connected_header.clone()));
        rows.push(HostPickerRow::Header(connected_header));
        total_height += HEADER_ROW_HEIGHT;
    }
    for (index, item) in connected_matches.into_iter().enumerate() {
        let item_index = index + 1;
        item_visual_index.push(rows.len());
        let id = item.host.id.clone();
        let action = match &switch_id_for_connected {
            Some(tab_id) => SftpAction::SwitchTabTarget {
                side,
                tab_id: tab_id.clone(),
                target: SftpSwitchTarget::Host {
                    host: item.host.clone(),
                    source_session_id: Some(item.session_id.clone()),
                },
            },
            None => SftpAction::OpenConnectedHostTab {
                side,
                host: item.host.clone(),
                source_session_id: Some(item.session_id.clone()),
            },
        };
        let meta = picker_meta(&item.host);
        row_keys.push((2, format!("{id}:{}", item.session_id)));
        rows.push(HostPickerRow::Connected {
            id: SharedString::from(format!("sftp-pick-connected-{p}-{id}")),
            host: item.host,
            active: selected == item_index,
            action,
            meta,
        });
        total_height += ITEM_ROW_HEIGHT;
    }

    if !sftp_hosts.is_empty() {
        let hosts_header = messages.text("vault.nav.hosts").to_string();
        row_keys.push((0, hosts_header.clone()));
        rows.push(HostPickerRow::Header(hosts_header));
        total_height += HEADER_ROW_HEIGHT;
        let first_host_index = count - sftp_hosts.len();
        for (index, host) in sftp_hosts.into_iter().enumerate() {
            let item_index = first_host_index + index;
            item_visual_index.push(rows.len());
            let id = host.id.clone();
            let action = match &switch_id_for_saved {
                Some(tab_id) => SftpAction::SwitchTabTarget {
                    side,
                    tab_id: tab_id.clone(),
                    target: SftpSwitchTarget::Host {
                        host: host.clone(),
                        source_session_id: None,
                    },
                },
                None => SftpAction::OpenHostTab {
                    side,
                    host: host.clone(),
                },
            };
            let meta = picker_meta(&host);
            row_keys.push((3, id.clone()));
            rows.push(HostPickerRow::Saved {
                id: SharedString::from(format!("sftp-pick-host-{p}-{id}")),
                host,
                active: selected == item_index,
                action,
                meta,
            });
            total_height += ITEM_ROW_HEIGHT;
        }
    } else if no_connected_matches {
        let hosts_header = messages.text("vault.nav.hosts").to_string();
        row_keys.push((0, hosts_header.clone()));
        rows.push(HostPickerRow::Header(hosts_header));
        total_height += HEADER_ROW_HEIGHT;
        row_keys.push((4, String::new()));
        rows.push(HostPickerRow::Empty(
            messages.text("sftp.picker.noMatch").to_string(),
        ));
        total_height += EMPTY_ROW_HEIGHT;
    }

    let list_height = total_height.clamp(1.0, LIST_MAX_HEIGHT);
    let card_height = SEARCH_ROW_HEIGHT + list_height + BORDER_WIDTH * 2.0;

    let selected_visual = if state.host_picker_scrolled_to.get() != selected {
        state.host_picker_scrolled_to.set(selected);
        item_visual_index.get(selected).copied()
    } else {
        None
    };

    let dispatch: ActionDispatch = {
        let weak = cx.weak_entity();
        let on_row_action = on_action.clone();
        Rc::new(move |action, window, cx| {
            let _ = weak.update(cx, |view, cx| on_row_action(view, action, window, cx));
        })
    };

    let search = SftpBoundInput::new(
        format!("sftp.host_picker.{p}"),
        query,
        messages.text("sftp.picker.searchPlaceholder"),
        &ui_tokens,
        cx,
        move |view, q, window, cx| {
            on_search(
                view,
                SftpAction::SetHostPickerQuery(side, entry, q),
                window,
                cx,
            );
        },
    )
    .size(NcInputSize::Compact)
    .borderless(true)
    .auto_focus(true)
    .on_enter(cx, move |view, _, window, cx| {
        on_enter(view, enter_action.clone(), window, cx);
    });

    let side_label = if side == SftpPaneSide::Left {
        messages.text("common.left")
    } else {
        messages.text("common.right")
    };

    let search_row = div()
        .w_full()
        .h(px(SEARCH_ROW_HEIGHT))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .pl(px(16.0))
        .pr(px(48.0))
        .border_b_1()
        .border_color(tokens.border)
        .child(Icon::new(IconName::Search).size(px(16.0)).text_color(muted))
        .child(div().flex_1().min_w_0().h(px(32.0)).child(search))
        .child(
            div()
                .ml_auto()
                .mr(px(4.0))
                .flex_shrink_0()
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(tokens.muted)
                .text_size(px(11.0))
                .text_color(muted)
                .whitespace_nowrap()
                .child(side_label.to_string()),
        );

    let close_button = div()
        .id(SharedString::from(format!("sftp-pick-close-{p}")))
        .absolute()
        .top(px(16.0))
        .right(px(16.0))
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(muted)
        .hover(move |s| s.text_color(fg))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_close(view, SftpAction::ClosePopover, window, cx);
        }))
        .child(Icon::new(IconName::X).size(px(16.0)));

    let list = div().w_full().h(px(list_height)).flex_shrink_0().child(
        VirtualHostPickerList {
            id: SharedString::from(format!("sftp-pick-list-{p}")),
            query: query.to_string(),
            rows: Rc::new(rows),
            row_keys,
            selected_visual,
            is_first_item_selected: selected == 0,
            list_height,
            total_height,
            row_hover,
            row_selected,
            muted,
            keyboard_nav,
            dispatch,
        },
    );

    let card = div()
        .id(SharedString::from(format!("sftp-host-picker-{p}")))
        .relative()
        .w(px(DIALOG_WIDTH))
        .max_w_full()
        .h(px(card_height))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.background)
        .shadow(ui_tokens.dialog_shadow())
        .capture_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            let delta = match event.keystroke.key.as_str() {
                "down" => 1,
                "up" => -1,
                _ => return,
            };
            cx.stop_propagation();
            window.prevent_default();
            on_step(
                view,
                SftpAction::HostPickerStep {
                    delta,
                    item_count: count,
                },
                window,
                cx,
            );
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(search_row)
        .child(close_button)
        .child(list);

    let backdrop = div()
        .id(SharedString::from(format!("sftp-popover-backdrop-{p}")))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .key_context("SftpDismissible")
        .on_action(cx.listener(
            move |view, _: &super::DismissSftpInputOverlay, window, cx| {
                cx.stop_propagation();
                on_escape(view, SftpAction::ClosePopover, window, cx);
            },
        ))
        .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "escape" {
                cx.stop_propagation();
                on_backdrop(view, SftpAction::ClosePopover, window, cx);
            }
        }))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_local(view, SftpAction::ClosePopover, window, cx);
        }))
        .child(card);

    HostPickerOverlay {
        backdrop: backdrop.into_any_element(),
    }
    .into_any_element()
}

fn render_picker_row(
    row: &HostPickerRow,
    row_hover: Hsla,
    row_selected: Hsla,
    muted: Hsla,
    keyboard_nav: bool,
    dispatch: &ActionDispatch,
) -> AnyElement {
    match row {
        HostPickerRow::Header(label) => div()
            .h(px(HEADER_ROW_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_end()
            .px(px(16.0))
            .pb(px(6.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(label.clone()),
            )
            .into_any_element(),
        HostPickerRow::Local {
            id,
            active,
            action,
            title,
            desc,
        } => {
            let local_left = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .min_w_0()
                .child(
                    div()
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .child(Icon::new(IconName::Monitor).size(px(16.0))),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(title.clone()),
                )
                .into_any_element();
            picker_row(
                dispatch,
                id.clone(),
                *active,
                action.clone(),
                local_left,
                Some(desc.clone()),
                row_hover,
                row_selected,
                muted,
                keyboard_nav,
                LOCAL_CONTENT_HEIGHT,
            )
        }
        HostPickerRow::Connected {
            id,
            host,
            active,
            action,
            meta,
        } => picker_row(
            dispatch,
            id.clone(),
            *active,
            action.clone(),
            host_left(host, true),
            Some(meta.clone()),
            row_hover,
            row_selected,
            muted,
            keyboard_nav,
            ITEM_CONTENT_HEIGHT,
        ),
        HostPickerRow::Saved {
            id,
            host,
            active,
            action,
            meta,
        } => picker_row(
            dispatch,
            id.clone(),
            *active,
            action.clone(),
            host_left(host, false),
            Some(meta.clone()),
            row_hover,
            row_selected,
            muted,
            keyboard_nav,
            ITEM_CONTENT_HEIGHT,
        ),
        HostPickerRow::Empty(label) => div()
            .h(px(EMPTY_ROW_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .px(px(16.0))
            .pt(px(24.0))
            .text_size(px(12.0))
            .text_color(muted)
            .text_center()
            .child(label.clone())
            .into_any_element(),
    }
}

#[allow(clippy::too_many_arguments)]
fn picker_row(
    dispatch: &ActionDispatch,
    id: SharedString,
    active: bool,
    action: SftpAction,
    left: AnyElement,
    right: Option<String>,
    row_hover: Hsla,
    row_selected: Hsla,
    muted: Hsla,
    keyboard_nav: bool,
    content_height: f32,
) -> AnyElement {
    let on_host = dispatch.clone();
    let on_pointer = dispatch.clone();
    let row = div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .w_full()
        .h(px(content_height))
        .px(px(16.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .when(active, |el| el.bg(row_selected))
        .when(!active && !keyboard_nav, |el| {
            el.hover(move |s| s.bg(row_hover))
        })
        .when(keyboard_nav, |el| {
            el.on_mouse_move(move |_, window, cx| {
                on_pointer(SftpAction::HostPickerPointerMoved, window, cx);
            })
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_host(action.clone(), window, cx);
        })
        .child(left)
        .when_some(right, |el, text| {
            el.child(
                div()
                    .ml(px(12.0))
                    .max_w(px(192.0))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(muted)
                    .child(text),
            )
        });
    div()
        .h(px(ITEM_ROW_HEIGHT))
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .child(row)
        .into_any_element()
}

fn host_left(host: &HostEntry, live: bool) -> AnyElement {
    let mut name = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .min_w_0();
    if live {
        name = name.child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded(px(9999.0))
                .flex_shrink_0()
                .bg(rgb(EMERALD_400)),
        );
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .min_w_0()
        .child(render_host_distro_badge_with_override(
            Some(host.distro.as_str()),
            Some(host.protocol.as_str()),
            host.avatar,
            AvatarSize::Sm,
        ))
        .child(
            name.child(
                div()
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(host.label.clone()),
            ),
        )
        .into_any_element()
}
