//! SFTP sidebar actions. The path row is reserved for directory navigation.
use super::state::{
    SftpAction, SftpPaneSide, SftpPopover, SftpSortField, SftpSortOrder, SftpTabState,
    SftpViewMode, SftpWorkspaceState,
};
use crate::chrome::toolbar_customization::{self, Change, Placement};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{to_ui_tokens, WindowState};
use gpui_kit::{assets::IconName, component::Icon, prelude::FluentBuilder as _, *};
use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry as Entry};
use serde_json::{json, Value};

pub(crate) const KEY: &str = "netcatty_sftp_toolbar_layout_v1";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Bookmark,
    Encoding,
    Upload,
    Download,
    Folder,
    File,
    Filter,
    View,
    Hidden,
    Refresh,
    Go,
    Locate,
    Follow,
    CopyPath,
    Density,
    Name,
    Size,
}

use Tool::*;

const ITEMS: [(Tool, &str, &str, &str, IconName); 17] = [
    (
        Bookmark,
        "bookmark",
        "sp-sftp-bookmarks",
        "sftp.bookmark.list",
        IconName::Bookmark,
    ),
    (
        Encoding,
        "encoding",
        "sp-sftp-encoding",
        "sftp.encoding.label",
        IconName::Languages,
    ),
    (
        Upload,
        "upload",
        "sp-sftp-upload",
        "sftp.uploadFiles",
        IconName::Upload,
    ),
    (
        Download,
        "download",
        "sp-sftp-download-sel",
        "sftp.context.download",
        IconName::Download,
    ),
    (
        Folder,
        "newFolder",
        "sp-sftp-folder",
        "sftp.newFolder",
        IconName::FolderPlus,
    ),
    (
        File,
        "newFile",
        "sp-sftp-file",
        "sftp.newFile",
        IconName::FilePlus,
    ),
    (
        Filter,
        "filter",
        "sp-sftp-filter",
        "sftp.filter",
        IconName::Search,
    ),
    (
        View,
        "viewMode",
        "sp-sftp-view",
        "sftp.viewMode.switchToTree",
        IconName::ListTree,
    ),
    (
        Hidden,
        "showHidden",
        "sp-sftp-hidden",
        "settings.sftp.showHiddenFiles",
        IconName::Eye,
    ),
    (
        Refresh,
        "refresh",
        "sp-sftp-refresh",
        "common.refresh",
        IconName::RefreshCw,
    ),
    (
        Go,
        "goToTerminalCwd",
        "sp-sftp-go-terminal",
        "sftp.goToTerminalCwd",
        IconName::SquareTerminal,
    ),
    (
        Locate,
        "locatePathInTerminal",
        "sp-sftp-locate-terminal",
        "sftp.locatePathInTerminal",
        IconName::Terminal,
    ),
    (
        Follow,
        "followTerminalCwd",
        "sp-sftp-follow-terminal",
        "sftp.followTerminalCwd",
        IconName::FolderSync,
    ),
    (
        CopyPath,
        "copyPath",
        "sp-sftp-copy-path",
        "sftp.copyCurrentPath",
        IconName::ClipboardCopy,
    ),
    (
        Density,
        "listDensity",
        "sp-sftp-density",
        "sftp.listDensity.switchToCompact",
        IconName::Rows3,
    ),
    (
        Name,
        "sortName",
        "sp-sftp-sort-name",
        "sftp.sort.byName",
        IconName::ArrowDown,
    ),
    (
        Size,
        "sortSize",
        "sp-sftp-sort-size",
        "sftp.sort.bySize",
        IconName::HardDrive,
    ),
];

#[derive(Clone, Copy)]
pub(crate) struct Available {
    pub remote: bool,
    pub go: bool,
    pub locate: bool,
    pub follow: Option<bool>,
}

impl Available {
    fn includes(self, tool: Tool) -> bool {
        match tool {
            Encoding => self.remote,
            Go => self.go,
            Locate => self.locate,
            Follow => self.follow.is_some(),
            _ => true,
        }
    }
}

pub(crate) enum Action {
    Run(Tool),
    Browser(SftpAction),
    Customize(Change),
}

pub(crate) struct Layout {
    order: Vec<usize>,
    placement: [Placement; ITEMS.len()],
}

impl Layout {
    pub fn load(raw: &Value) -> Self {
        let mut order = Vec::with_capacity(ITEMS.len());
        for id in super::state::toolbar_layout::order(raw) {
            if let Some(i) = ITEMS.iter().position(|item| item.1 == id) {
                order.push(i);
            }
        }
        let placement = std::array::from_fn(|i| {
            if !order.contains(&i) {
                order.push(i);
            }
            let (tool, key, ..) = ITEMS[i];
            match raw["placement"][key].as_str() {
                Some("show") => Placement::Show,
                Some("collapse") => Placement::Collapse,
                Some("hide") if tool != Refresh => Placement::Hide,
                _ if matches!(tool, Upload | Download | Name | Size | Encoding) => {
                    Placement::Collapse
                }
                _ => Placement::Show,
            }
        });
        Self { order, placement }
    }

    pub fn change(&mut self, change: Change, available: Available) {
        match change {
            Change::Set(key, p) => {
                if let Some(i) = ITEMS.iter().position(|item| item.1 == key) {
                    if ITEMS[i].0 != Refresh || p != Placement::Hide {
                        self.placement[i] = p;
                    }
                }
            }
            Change::Move(key, later) => {
                let Some(i) = self.order.iter().position(|&i| ITEMS[i].1 == key) else {
                    return;
                };
                let visible = |&n: &usize| available.includes(ITEMS[self.order[n]].0);
                let next = if later {
                    (i + 1..self.order.len()).find(visible)
                } else {
                    (0..i).rev().find(visible)
                };
                if let Some(j) = next {
                    self.order.swap(i, j);
                }
            }
            Change::Reset => *self = Self::load(&Value::Null),
        }
    }

    // Preserve unknown items in their existing slots.
    pub fn update(raw: &mut Value, change: Change, available: Available) {
        let mut layout = Self::load(raw);
        layout.change(change, available);
        let mut ids = layout.order.iter().map(|&i| ITEMS[i].1);
        let mut order = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for id in raw
            .as_array()
            .or_else(|| raw["order"].as_array())
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !seen.insert(id) {
                continue;
            }
            if ITEMS.iter().any(|item| item.1 == id) {
                order.extend(ids.next());
            } else {
                order.push(id);
            }
        }
        order.extend(ids);
        let mut placement = raw["placement"].as_object().cloned().unwrap_or_default();
        for (i, &(_, key, ..)) in ITEMS.iter().enumerate() {
            placement.insert(key.into(), json!(layout.placement[i].id()));
        }
        *raw = json!({"order": order, "placement": placement});
    }
}

#[derive(Default, Clone, Copy)]
struct Menu {
    target: Option<Bounds<Pixels>>,
    customize: bool,
    selected: Option<usize>,
}

fn open(at: Bounds<Pixels>, customize: bool, w: &mut Window, cx: &mut App) {
    *WindowState::<Menu>::get_mut(w.window_handle().window_id(), cx) = Menu {
        target: Some(at),
        customize,
        selected: None,
    };
    w.refresh();
}

fn close(w: &mut Window, cx: &mut App) {
    *WindowState::<Menu>::get_mut(w.window_handle().window_id(), cx) = Menu::default();
    w.refresh();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render<V: 'static>(
    owner: WindowId,
    tokens: &NetcattyTokens,
    layout: &Layout,
    tab: &SftpTabState,
    state: &SftpWorkspaceState,
    available: Available,
    width: f32,
    on_action: impl Fn(&mut V, Action, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let menu = WindowState::<Menu>::get(owner, cx)
        .copied()
        .unwrap_or_default();
    let m = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let tree = tab.view_mode == SftpViewMode::Tree;
    let bookmarked = state.sidebar.is_path_bookmarked(&tab.current_path);
    let first = state.sidebar.bookmarks.is_empty();
    let bookmark_focus = tab
        .bookmark_focus
        .get_or_init(|| cx.focus_handle().tab_stop(true))
        .clone();
    let mut bookmark_inline = false;
    let popup = match state.active_popover {
        Some(SftpPopover::Bookmarks(SftpPaneSide::Sidebar)) => Some(Bookmark),
        Some(SftpPopover::Encoding(SftpPaneSide::Sidebar)) => Some(Encoding),
        _ => None,
    };
    let mut nested = false;
    let button = |id: &'static str, icon, label: &'static str, active: bool, disabled: bool| {
        let hover = tokens.host_tree_row_hover;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui))
            .size(px(24.))
            .flex_shrink_0()
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(tokens.muted_foreground)
            .when(active, |el| {
                el.bg(tokens.primary.alpha(0.14)).text_color(tokens.primary)
            })
            .when(disabled, |el| el.opacity(0.35))
            .when(!disabled, |el| {
                el.cursor_pointer().hover(move |s| s.bg(hover))
            })
            .when(id == "sp-sftp-bookmarks", |el| {
                el.size(px(20.))
                    .when(!first, |el| el.text_color(tokens.primary))
            })
            .map(|el| {
                if id == "sp-sftp-bookmarks" && bookmarked {
                    el.child(super::pane::selected_icon())
                } else {
                    el.child(Icon::new(icon).size(px(if id == "sp-sftp-bookmarks" {
                        12.
                    } else {
                        14.
                    })))
                }
            })
    };
    let focus_bg = tokens.secondary;
    let trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
    let pressed = trigger.clone();
    let inline_trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
    let active_inline = inline_trigger.clone();
    let keyboard_trigger = |el: Stateful<Div>, tool: Option<Tool>, cx: &mut Context<V>| {
        let focus = bookmark_focus.clone();
        let bounds = pressed.clone();
        let dispatch = on_action.clone();
        el.track_focus(&focus)
            .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                let key = &ev.keystroke;
                if focus.is_focused(w)
                    && key.modifiers == Default::default()
                    && matches!(key.key.as_str(), "enter" | "space")
                {
                    w.prevent_default();
                    cx.stop_propagation();
                    if let Some(tool) = tool {
                        dispatch(v, Action::Run(tool), w, cx);
                    } else if menu.target.is_some() {
                        close(w, cx);
                    } else if let Some(b) = bounds.bounds() {
                        open(b, false, w, cx);
                    }
                }
            }))
    };
    let mut bar = div()
        .id("sp-sftp-action-bar")
        .debug_selector(|| "sp-sftp-action-bar".into())
        .h(px(28.))
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .px(px(6.))
        .gap(px(2.))
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .on_mouse_down(MouseButton::Right, |e, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
            open(Bounds::new(e.position, Default::default()), true, w, cx);
        });
    // Reserve a permanent More button, including when every optional item is hidden.
    let mut slots = ((width - 14.) / 26.).floor().max(1.) as usize - 1;
    let mut entries = Vec::new();
    let mut options = Vec::new();
    // Electron temporarily spills non-pinned items before permanently collapsed ones.
    let narrow = width < 400.;
    let pinned = |tool| {
        matches!(
            tool,
            Bookmark | Go | Locate | Follow | CopyPath | View | Density | Filter | Refresh
        )
    };
    let visible =
        |i: usize| available.includes(ITEMS[i].0) && layout.placement[i] == Placement::Show;
    let fallback = (!layout
        .order
        .iter()
        .any(|&i| visible(i) && pinned(ITEMS[i].0)))
    .then(|| layout.order.iter().copied().find(|&i| visible(i)))
    .flatten();
    let mut order = layout.order.clone();
    if !menu.customize {
        order.sort_by_key(|&i| layout.placement[i] == Placement::Collapse);
    }
    for i in order {
        let (tool, key, id, mut label, mut icon) = ITEMS[i];
        if !available.includes(tool) {
            continue;
        }
        let placement = layout.placement[i];
        let active = match tool {
            Bookmark => bookmarked,
            Filter => tab.filter_focus.is_some() || !tab.filter_query.is_empty(),
            View => tree,
            Density => tab.density == super::state::SftpListDensity::Compact,
            Hidden => tab.show_hidden,
            Follow => available.follow == Some(true),
            Name => tab.sort_field == SftpSortField::Name,
            Size => tab.sort_field == SftpSortField::Size,
            _ => false,
        };
        match tool {
            Bookmark if first => label = "sftp.bookmark.add",
            View if tree => label = "sftp.viewMode.switchToList",
            View => icon = IconName::List,
            Hidden if active => icon = IconName::EyeOff,
            Density if active => label = "sftp.listDensity.switchToComfortable",
            _ => {}
        }
        if tool == Name && active && tab.sort_order == SftpSortOrder::Asc {
            icon = IconName::ArrowUp;
        }
        if menu.customize {
            options.push((key, m.text(label).into(), icon, placement, tool == Refresh));
        }
        if placement == Placement::Hide {
            continue;
        }
        let disabled = (tool == CopyPath && tab.toolbar_display_path().is_empty())
            || tool == Download
                && if tree {
                    tab.selected_tree_paths.is_empty()
                } else {
                    tab.selected_names.is_empty()
                };
        let label = m.text(match tool {
            Follow if active => "sftp.followTerminalCwd.disable",
            Follow => "sftp.followTerminalCwd.enable",
            _ => label,
        });
        let run = on_action.clone();
        let inline = placement == Placement::Show
            && slots > 0
            && (!narrow || pinned(tool) || fallback == Some(i));
        bookmark_inline |= inline && tool == Bookmark;
        nested |= !inline && popup == Some(tool);
        if inline {
            slots -= 1;
            bar = bar.child(
                button(id, icon, label, active && tool != Bookmark, disabled)
                    .when(popup == Some(tool), |el| {
                        el.relative().child(active_inline.marker())
                    })
                    .when(tool == Bookmark, |el| keyboard_trigger(el, Some(tool), cx))
                    .when(
                        matches!(tool, Follow | View | Density | Hidden | Filter),
                        |el| el.aria_toggled(active.into()),
                    )
                    .when(!disabled, |el| {
                        el.tab_index(0)
                            .focus_visible(move |s| s.bg(focus_bg))
                            .on_click(
                                cx.listener(move |v, _, w, cx| run(v, Action::Run(tool), w, cx)),
                            )
                    }),
            );
        } else if menu.target.is_some() && !menu.customize {
            entries.push(
                Entry::item(id, label)
                    .with_icon(if active { IconName::Check } else { icon })
                    .disabled(disabled)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if !(tool == Encoding || tool == Bookmark && !first) {
                            close(w, cx);
                        }
                        run(v, Action::Run(tool), w, cx)
                    })),
            );
        }
    }
    bar = bar.child(div().flex_1()).child(
        button(
            "sp-sftp-more",
            IconName::EllipsisVertical,
            m.text("common.more"),
            menu.target.is_some(),
            false,
        )
        .relative()
        .tab_index(0)
        .focus_visible(move |s| s.bg(focus_bg))
        .when(!bookmark_inline, |el| keyboard_trigger(el, None, cx))
        .child(trigger.marker())
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            if menu.target.is_some() {
                close(w, cx);
            } else if let Some(b) = pressed.bounds() {
                open(b, false, w, cx);
            }
        }),
    );
    if let Some(tool) = popup {
        let dispatch = on_action.clone();
        let child = super::pane::sidebar_popup(
            tokens,
            state,
            tool == Bookmark,
            nested,
            inline_trigger,
            move |v, a, w, cx| {
                if matches!(a, SftpAction::TogglePopover(SftpPopover::More(_))) {
                    dispatch(v, Action::Browser(SftpAction::ClosePopover), w, cx);
                    return;
                }
                if !matches!(
                    a,
                    SftpAction::BookmarkMenu(_)
                        | SftpAction::SetBookmarkDraft { .. }
                        | SftpAction::RenameBookmark { .. }
                        | SftpAction::ReorderBookmark { .. }
                ) {
                    close(w, cx);
                }
                dispatch(v, Action::Browser(a), w, cx);
            },
            cx,
        );
        let anchor = if let Some(target) = menu.target.filter(|_| nested) {
            anchored()
                .anchor(Anchor::TopRight)
                .attach(target, Anchor::BottomRight)
                .offset(point(px(-190.), px(4.)))
        } else {
            anchored().anchor(Anchor::TopLeft)
        };
        bar = bar.relative().child(
            div().absolute().left(px(4.)).top(px(30.)).child(
                deferred(anchor.snap_to_window_with_margin(px(4.)).child(child))
                    .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU + 1),
            ),
        );
    }
    if let Some(target) = menu.target {
        if menu.customize {
            entries = toolbar_customization::entries(
                &options,
                menu.selected,
                move |item, _, cx| {
                    let state = WindowState::<Menu>::get_mut(owner, cx);
                    if state.selected != item {
                        state.selected = item;
                        cx.refresh_windows();
                    }
                },
                |_, w, cx| close(w, cx),
                move |v, change, w, cx| {
                    if matches!(change, Change::Move(..)) {
                        close(w, cx);
                    }
                    on_action(v, Action::Customize(change), w, cx)
                },
                cx,
            );
        } else {
            if !entries.is_empty() {
                entries.push(Entry::Separator);
            }
            entries.push(
                Entry::item("sp-sftp-customize", m.text("toolbar.layout.customize"))
                    .with_icon(IconName::Settings)
                    .on_click(move |_, w, cx| open(target, true, w, cx)),
            );
        }
        let panel = NcContextMenu::new(
            if menu.customize {
                "sp-sftp-toolbar-customize"
            } else {
                "sp-sftp-toolbar-menu"
            },
            entries,
            &ui,
        )
        .trigger(&trigger)
        .when(!nested, |panel| panel.on_close(close));
        bar = if menu.customize {
            bar.child(toolbar_customization::popup(target.bottom_right(), panel))
        } else {
            bar.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .attach(target, Anchor::BottomRight)
                        .offset(point(px(0.), px(4.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                )
                .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU),
            )
        };
    }
    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn layout_retains_other_tools_and_moves_past_unavailable_terminal_controls() {
        let mut raw = json!({
            "order": ["upload", "unknown", "goToTerminalCwd", "download", "download", "encoding"],
            "placement": {"bookmark":"hide", "encoding":"collapse", "refresh":"hide"}
        });
        let local = Available {
            remote: false,
            go: false,
            locate: false,
            follow: None,
        };
        Layout::update(&mut raw, Change::Move("upload", true), local);
        assert_eq!(raw["order"][0], "download");
        assert_eq!(raw["order"][1], "unknown");
        assert_eq!(raw["order"][2], "goToTerminalCwd");
        assert_eq!(raw["order"][3], "upload");
        assert_eq!(raw["order"].as_array().unwrap().len(), ITEMS.len() + 1);
        assert_eq!(raw["placement"]["refresh"], "show");
        Layout::update(&mut raw, Change::Reset, local);
        assert_eq!(raw["placement"]["encoding"], "collapse");
        assert_eq!(raw["placement"]["bookmark"], "show");
        assert_eq!(raw["order"][0], "bookmark");
    }
}
