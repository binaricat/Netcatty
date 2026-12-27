use super::*;

// Like useSftpHostViewMode, changing a host preference affects its next
// connection. Existing panes keep their view, but share the list density.
#[derive(Clone, Debug, Default)]
pub(crate) struct PaneDisplay {
    pub default_tree: bool,
    pub host_modes: BTreeMap<String, String>,
    pub compact: bool,
    pub toolbar: serde_json::Value,
    pub toolbar_popup: std::rc::Rc<Cell<Option<(SftpPaneSide, gpui_kit::Point<gpui_kit::Pixels>, Option<usize>)>>>,
}

impl PaneDisplay {
    pub(super) fn mode(&self, host: Option<&str>) -> SftpViewMode {
        match host
            .and_then(|id| self.host_modes.get(id))
            .map(String::as_str)
        {
            Some("tree") => SftpViewMode::Tree,
            Some("list") => SftpViewMode::List,
            _ if self.default_tree => SftpViewMode::Tree,
            _ => SftpViewMode::List,
        }
    }

    pub(crate) fn initialize(&self, mut tab: SftpTabState) -> SftpTabState {
        tab.view_mode = self.mode(tab.display_key());
        tab.density = self.density();
        tab
    }

    fn density(&self) -> SftpListDensity {
        if self.compact {
            SftpListDensity::Compact
        } else {
            SftpListDensity::Comfortable
        }
    }
}

impl SftpTabState {
    pub(crate) fn display_key(&self) -> Option<&str> {
        if self.is_local {
            Some("local")
        } else {
            self.host_id.as_deref()
        }
    }
}

impl SftpWorkspaceState {
    pub(crate) fn set_list_compact(&mut self, compact: bool) {
        self.display.compact = compact;
        let density = self.display.density();
        for tab in self.left.tabs.iter_mut().chain(&mut self.right.tabs).chain(&mut self.sidebar.tabs) {
            tab.density = density;
        }
    }
}

impl SftpWorkspaceState {
    // useSftpPaneSorting resets a hidden sort key, including when another
    // window changes the visible columns. GPUI keeps a sort per open tab.
    pub(crate) fn set_visible_columns(&mut self, visible: super::super::column_layout::SftpColumnVisibility) {
        self.column_visibility = visible;
        for side in [SftpPaneSide::Left, SftpPaneSide::Right] {
            let pane = self.pane_mut(side);
            let mut reveal = false;
            for tab in &mut pane.tabs {
                let hidden = match tab.sort_field {
                    SftpSortField::Modified => !visible.modified,
                    SftpSortField::Size => !visible.size,
                    SftpSortField::Kind => !visible.file_type,
                    SftpSortField::Owner => !visible.owner,
                    SftpSortField::Name | SftpSortField::Permissions => false,
                };
                if hidden {
                    tab.sort_field = SftpSortField::Name;
                    tab.sort_order = SftpSortOrder::Asc;
                    reveal |= pane.active_tab_id == tab.id;
                }
            }
            if reveal {
                self.reveal_single_selection(side);
            }
        }
    }
}

impl SftpWorkspaceState {
    // List Ctrl+A uses the filtered directory order for subsequent file
    // operations. Tree Ctrl+A follows the displayed, expanded hierarchy.
    pub(super) fn select_all_visible(&mut self, side: SftpPaneSide) {
        let Some(tab) = self.pane(side).active_tab() else { return };
        let tree = tab.view_mode == SftpViewMode::Tree;
        let selection: indexmap::IndexSet<String> = if tree {
            self.visible_rows(tab).into_iter()
                .filter(|(entry, _, _)| entry.name != "..")
                .map(|(entry, _, parent)| join_posix_path(&parent, &entry.name))
                .collect()
        } else {
            self.filtered_entries(tab, &tab.current_path)
                .map(|entry| entry.name.clone())
                .collect()
        };
        if tree && selection.is_empty() {
            return;
        }
        self.keep_active_selection(side);
        self.focused_side = side;
        let tab = self.pane_mut(side).active_tab_mut().unwrap();
        if tree {
            tab.selected_tree_paths = selection;
        } else {
            tab.selected_names = selection;
        }
    }

    /// selectionScope.ts scopes both list and tree selections to a single
    /// active tab. The terminal sidebar owns a separate set of tabs.
    pub(super) fn keep_active_selection(&mut self, side: SftpPaneSide) {
        for pane in [&mut self.left, &mut self.right, &mut self.sidebar] {
            if (side == SftpPaneSide::Sidebar) != (pane.side == SftpPaneSide::Sidebar) {
                continue;
            }
            for tab in &mut pane.tabs {
                if pane.side != side || pane.active_tab_id != tab.id {
                    tab.dismiss_selection();
                }
            }
        }
    }
}
