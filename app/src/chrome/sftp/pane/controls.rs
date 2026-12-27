//! Both panes render the same ordered set. The narrow spill never edits the saved layout.
use super::*;
use crate::chrome::toolbar_customization::{self as customize, Placement};
use netcatty_ui::prelude::NcContextMenu;
use crate::chrome::sftp::state::toolbar_layout::{order, DEFAULTS};

pub(super) struct Item {
    pub key: &'static str,
    pub id: &'static str,
    pub label: &'static str,
    pub icon: IconName,
    pub action: SftpAction,
    pub active: bool,
}

pub(super) struct Controls {
    pub inline: Vec<Item>,
    pub overflow: Vec<Item>,
    options: Vec<(&'static str, &'static str, IconName, Placement, bool)>,
}

pub(super) fn controls(
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    tab: &SftpTabState,
    narrow: bool,
) -> Controls {
    let side = pane.side;
    let tree = tab.view_mode == SftpViewMode::Tree;
    let compact = tab.density == SftpListDensity::Compact;
    let bookmarked = pane.is_path_bookmarked(&tab.current_path);
    let raw = &state.display.toolbar;
    let mut inline = Vec::new();
    let mut spilled = Vec::new();
    let mut overflow = Vec::new();
    let mut options = Vec::new();
    for id in order(raw) {
        let Some(key) = DEFAULTS.into_iter().find(|key| *key == id) else {
            continue;
        };
        let (id, icon, label, action, active) = match key {
            "goToTerminalCwd" | "locatePathInTerminal" | "followTerminalCwd" => continue,
            "bookmark" => {
                let first = pane.bookmarks.is_empty() && !bookmarked;
                (
                    "bookmarks",
                    IconName::Bookmark,
                    if first {
                        "sftp.bookmark.add"
                    } else {
                        "sftp.bookmark.list"
                    },
                    if first {
                        SftpAction::ToggleCurrentBookmark(side)
                    } else {
                        SftpAction::TogglePopover(SftpPopover::Bookmarks(side))
                    },
                    bookmarked,
                )
            }
            "copyPath" => (
                "copy-path",
                IconName::ClipboardCopy,
                "sftp.copyCurrentPath",
                SftpAction::CopyCurrentPath(side),
                false,
            ),
            "viewMode" => (
                "view-mode",
                if tree {
                    IconName::ListTree
                } else {
                    IconName::List
                },
                if tree {
                    "sftp.viewMode.switchToList"
                } else {
                    "sftp.viewMode.switchToTree"
                },
                SftpAction::ToggleViewMode(side),
                tree,
            ),
            "listDensity" => (
                "density",
                IconName::Rows3,
                if compact {
                    "sftp.listDensity.switchToComfortable"
                } else {
                    "sftp.listDensity.switchToCompact"
                },
                SftpAction::ToggleDensity(side),
                compact,
            ),
            "filter" => (
                "filter",
                IconName::Search,
                "sftp.filter",
                SftpAction::ToggleFilter(side),
                tab.filter_focus.is_some() || !tab.filter_query.is_empty(),
            ),
            "encoding" if !tab.is_local => (
                "encoding",
                IconName::Languages,
                "sftp.encoding.label",
                SftpAction::TogglePopover(SftpPopover::Encoding(side)),
                false,
            ),
            "encoding" => continue,
            _ => {
                let index = match key {
                    "newFolder" => 0,
                    "newFile" => 1,
                    "showHidden" => 2,
                    _ => 3,
                };
                let (id, icon, label, action) = collapsible_actions(side, tab.show_hidden)
                    .into_iter()
                    .nth(index)
                    .unwrap();
                (id, icon, label, action, index == 2 && tab.show_hidden)
            }
        };
        let placement = match raw["placement"][key].as_str() {
            Some("hide") if key != "refresh" => Placement::Hide,
            Some("collapse") => Placement::Collapse,
            Some("show") => Placement::Show,
            _ if key == "encoding" => Placement::Collapse,
            _ => Placement::Show,
        };
        options.push((key, label, icon, placement, key == "refresh"));
        let item = Item {
            key,
            id,
            label,
            icon,
            action,
            active,
        };
        match placement {
            Placement::Hide => {}
            Placement::Collapse => overflow.push(item),
            Placement::Show
                if narrow
                    && !matches!(
                        key,
                        "refresh" | "bookmark" | "copyPath" | "viewMode" | "listDensity" | "filter"
                    ) =>
            {
                spilled.push(item)
            }
            Placement::Show => inline.push(item),
        }
    }
    if inline.is_empty() && !spilled.is_empty() {
        inline.push(spilled.remove(0));
    }
    spilled.extend(overflow);
    Controls {
        inline,
        overflow: spilled,
        options,
    }
}

pub(super) fn attach<V: 'static>(
    row: Stateful<Div>,
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    side: SftpPaneSide,
    controls: &Controls,
    dispatch: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let menu = state.display.toolbar_popup.clone();
    let open = menu.clone();
    let row = row.on_mouse_down(MouseButton::Right, move |event, w, cx| {
        cx.stop_propagation();
        w.prevent_default();
        open.set(Some((side, event.position, None)));
        w.refresh();
    });
    let Some((owner, pos, selected)) = menu.get() else {
        return row;
    };
    if side != owner {
        return row;
    }
    let m = netcatty_ui::i18n::Messages::current(cx);
    let options: Vec<_> = controls
        .options
        .iter()
        .map(|&(key, label, icon, placement, locked)| {
            (key, m.text(label).into(), icon, placement, locked)
        })
        .collect();
    let available: Vec<_> = controls.options.iter().map(|item| item.0).collect();
    let select = menu.clone();
    let close = menu.clone();
    let change_menu = menu.clone();
    let entries = customize::entries(
        &options,
        selected,
        move |n, w, _| {
            if select.get().is_some() && n != selected {
                select.set(Some((side, pos, n)));
                w.refresh();
            }
        },
        move |_, w, _| {
            close.set(None);
            w.refresh();
        },
        move |v, change, w, cx| {
            change_menu.set(None);
            dispatch(
                v,
                SftpAction::EditToolbarLayout(change, available.clone()),
                w,
                cx,
            );
        },
        cx,
    );
    let popup = NcContextMenu::new(
        "sftp-pane-toolbar-customize",
        entries,
        &to_ui_tokens(tokens),
    )
    .on_close(move |w, _| {
        menu.set(None);
        w.refresh();
    });
    row.child(customize::popup(pos, popup))
}
