use super::*;

use crate::model::{VAULT_NAV_WIDTH_KEY as NAV_WIDTH, VAULT_NAV_COLLAPSED_KEY as NAV_COLLAPSED};

pub(super) fn saved_nav_width(settings: Option<&SettingsRuntime>) -> f32 {
    let value = |key| settings.and_then(|s| s.local_ui::<serde_json::Value>(key));
    value(NAV_WIDTH)
        .and_then(|v| v.as_f64().map(|n| n as f32).or_else(|| v.as_str()?.parse::<f32>().ok()))
        .filter(|width| width.is_finite())
        .unwrap_or_else(|| {
            if value(NAV_COLLAPSED).is_some_and(|v| v == true || v == "true") {
                crate::model::VAULT_SIDEBAR_COLLAPSED_WIDTH
            } else {
                crate::model::VAULT_SIDEBAR_DEFAULT_WIDTH
            }
        })
}

pub(super) const VIEW: &str = "netcatty_vault_hosts_view_mode_v1";
pub(super) const SORT: &str = "netcatty_vault_hosts_sort_mode_v1";
pub(super) const EXPANDED: &str = "netcatty_vault_hosts_tree_expanded_v1";

pub(super) struct TreeFilter {
    query: String,
    tags: HashSet<String>,
    pub visible: HashSet<String>,
    pub expanded: HashSet<String>,
}

impl NetcattyShell {
    pub(super) fn save_nav_width(&mut self, width: f32) {
        if let Some(settings) = &mut self.settings_runtime {
            let collapsed = width < crate::model::VAULT_SIDEBAR_LABEL_THRESHOLD;
            if let Err(error) = settings.update_local_ui_and_settings(NAV_WIDTH, |saved, envelope| {
                *saved = width;
                envelope.local_ui.insert(NAV_COLLAPSED.into(), collapsed.into());
            }) {
                toast_error(error.to_string(), None);
            }
        }
    }

    pub(super) fn connect_selected_vault_hosts(&mut self, cx: &mut Context<Self>) {
        if self.vault_selected_hosts.is_empty() {
            return;
        }
        let ordered_ids: Vec<_> = if let Some(vault) = &self.vault_runtime {
            vault.payload().hosts.iter().map(|host| host.id.clone()).collect()
        } else {
            self.all_hosts_flat().into_iter().map(|host| host.id).collect()
        };
        let mut blocked = HashSet::new();
        let targets: Vec<_> = ordered_ids.into_iter()
            .filter(|id| self.vault_selected_hosts.contains(id))
            .filter_map(|id| {
                if let Some(reason) = self.host_execution_error("", &id) {
                    blocked.insert(reason);
                    return None;
                }
                let protocol = self.resolved_session_host("", &id)
                    .map(|host| super::host_protocol::default_protocol(&host))
                    .or_else(|| self.find_host_with_group(&id).map(|(host, _)| host.protocol))?;
                Some((id, protocol))
            }).collect();
        let count = targets.len();
        for (index, (id, protocol)) in targets.into_iter().enumerate() {
            if index == 0 {
                self.activate_vault_host_protocol(id, protocol, cx);
            } else {
                let delay = cx.background_executor().timer(std::time::Duration::from_millis(90 * index as u64));
                cx.spawn(async move |shell, cx| {
                    delay.await;
                    let _ = shell.update(cx, |shell, cx| shell.activate_vault_host_protocol(id, protocol, cx));
                }).detach();
            }
        }
        self.vault_selected_hosts.clear();
        self.vault_multi_select = false;
        crate::chrome::vault::VaultUiOverlayState::clear_group_selection(self.input_owner, cx);
        if count > 0 {
            let notice = crate::chrome::i18n::Messages::current(cx)
                .format("vault.hosts.connectMultiple.success", &[("count", &count.to_string())]);
            toast_success(notice, None);
        }
        for reason in blocked {
            toast_error(reason, None);
        }
        cx.notify();
    }

    pub(super) fn apply_host_list_drop(
        &mut self,
        drop: crate::chrome::vault::host_drag::DropRequest,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        use crate::chrome::vault::{
            VaultListItem,
            host_drag::{DropIntent, DropTarget},
        };
        let sidebar=self.active_tab_id!=VAULT_TAB_ID;
        let multi=!sidebar&&self.vault_multi_select;
        let after = drop.intent == DropIntent::After;
        match (drop.source, drop.target) {
            (VaultListItem::Host(id), target) => {
                let single = HashSet::from([id.clone()]);
                let ids = drop.selection.as_deref().unwrap_or(&single);
                if !ids.contains(&id) {
                    return Ok(());
                }
                match target {
                    DropTarget::Item(VaultListItem::Host(other)) if ids.len() == 1 => {
                        self.reorder_vault_items(&id, &other, after, false, cx)?
                    }
                    DropTarget::Item(VaultListItem::Host(_)) => {}
                    DropTarget::Root => {
                        self.move_vault_hosts(ids, "", cx)?;
                    }
                    DropTarget::Item(VaultListItem::Group(group)) => {
                        self.move_vault_hosts(ids, &group, cx)?;
                    }
                }
            }
            (VaultListItem::Group(source), target) if !multi => {
                let parent = match target {
                    DropTarget::Root => String::new(),
                    DropTarget::Item(VaultListItem::Group(path))
                        if drop.intent == DropIntent::Inside || (sidebar && source.rsplit_once('/').map(|(p,_)|p) != path.rsplit_once('/').map(|(p,_)|p)) =>
                    {
                        path
                    }
                    DropTarget::Item(VaultListItem::Group(path)) => {
                        return self.reorder_vault_items(&source, &path, after, true, cx);
                    }
                    DropTarget::Item(VaultListItem::Host(id)) if sidebar=>self.find_host_with_group(&id).and_then(|(_,p)|p).unwrap_or("").to_owned(),
                    DropTarget::Item(VaultListItem::Host(_)) => return Ok(()),
                };
                let Some(name) = source.rsplit('/').find(|part| !part.is_empty()) else {
                    return Ok(());
                };
                let path = if parent.is_empty() {
                    name.to_owned()
                } else {
                    format!("{parent}/{name}")
                };
                if path != source && !path.starts_with(&format!("{source}/")) {
                    if self.vault_runtime.as_ref().is_some_and(|vault| {
                        vault.payload().custom_groups.contains(&path)
                    }) {
                        return Err(crate::chrome::i18n::Messages::current(cx)
                            .text("vault.groups.errors.duplicatePath")
                            .to_owned());
                    }
                    // finish_group_form also remaps a selected descendant.
                    self.commit_group_form(&source, &path, None, cx)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn move_vault_hosts(
        &mut self,
        ids: &HashSet<String>,
        target: &str,
        cx: &mut Context<Self>,
    ) -> Result<usize, String> {
        let vault = self.vault_runtime.as_mut().ok_or("Vault storage unavailable")?;
        let changed = vault.move_hosts_to_group(ids, target).map_err(|e| e.to_string())?;
        if changed != 0 {
            vault.flush_managed_changes();
            let m = crate::chrome::i18n::Messages::current(cx);
            let group = if target.is_empty() { m.text("vault.hosts.allHosts") } else { target };
            toast_success(m.format("vault.hosts.moveMultiple.success", &[("count", &changed.to_string()), ("group", group)]), None);

            let pulse = uuid::Uuid::new_v4();
            self.vault_host_viewport.moved_to = Some((target.to_owned(), pulse));
            let delay = cx.background_executor().timer(std::time::Duration::from_millis(900));
            cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |s, cx| {
                    if s.vault_host_viewport.moved_to.as_ref().is_some_and(|(_, key)| *key == pulse) {
                        s.vault_host_viewport.moved_to = None;
                        cx.notify();
                    }
                });
            }).detach();
        }
        self.groups = vault.to_ui_host_groups();
        self.ungrouped_hosts = self.groups.iter().find(|g| g.path.is_empty()).map(|g| g.hosts.clone()).unwrap_or_default();
        self.groups.retain(|g| !g.path.is_empty());
        Ok(changed)
    }

    fn reorder_vault_items(
        &mut self,
        source: &str,
        target: &str,
        after: bool,
        groups: bool,
        cx: &App,
    ) -> Result<(), String> {
        let vault = self
            .vault_runtime
            .as_mut()
            .ok_or("Vault storage unavailable")?;
        if vault
            .reorder_host_list(source, target, after, groups)
            .map_err(|e| e.to_string())?
        {
            if self.active_tab_id == VAULT_TAB_ID && self.vault_view_mode == VaultViewMode::Grid {
                self.vault_host_viewport.prepare_reorder(cx);
            }
            self.groups = vault.to_ui_host_groups();
            self.ungrouped_hosts = self
                .groups
                .iter()
                .find(|g| g.path.is_empty())
                .map(|g| g.hosts.clone())
                .unwrap_or_default();
            self.groups.retain(|g| !g.path.is_empty());
            self.vault_sort_mode = VaultSortMode::Manual;
            self.save_vault_list_value(SORT, VaultSortMode::Manual);
        }
        Ok(())
    }

    pub(super) fn sync_vault_tree_filter(
        &mut self,
        query: &str,
        matching: Option<&HashSet<String>>,
    ) {
        if self.vault_view_mode != VaultViewMode::Tree
            || (query.is_empty() && self.vault_selected_tags.is_empty())
        {
            self.vault_tree_filter = None;
            return;
        }
        let visible: HashSet<_> = self
            .groups
            .iter()
            .filter(|g| {
                g.hosts.iter().any(|h| {
                    matching.map_or_else(
                        || h.matches_search(query, Some(&g.path)),
                        |ids| ids.contains(&h.id),
                    ) && (self.vault_selected_tags.is_empty()
                        || h.tags.iter().any(|t| self.vault_selected_tags.contains(t)))
                })
            })
            .flat_map(|g| netcatty_domain::host_tree::ancestor_group_paths(&g.path))
            .collect();
        match &mut self.vault_tree_filter {
            Some(filter) if filter.query == query && filter.tags == self.vault_selected_tags => {
                filter
                    .expanded
                    .extend(visible.difference(&filter.visible).cloned());
                filter.visible = visible;
            }
            _ => {
                self.vault_tree_filter = Some(TreeFilter {
                    query: query.to_owned(),
                    tags: self.vault_selected_tags.clone(),
                    expanded: visible.clone(),
                    visible,
                })
            }
        }
    }

    pub(super) fn update_vault_tree(&mut self, change: impl FnOnce(&mut HashSet<String>)) {
        if let Some(filter) = &mut self.vault_tree_filter {
            change(&mut filter.expanded);
        } else {
            self.update_saved_tree_expansion(change);
        }
    }

    pub(super) fn update_saved_tree_expansion(&mut self,change:impl FnOnce(&mut HashSet<String>)) {
        if let Some(settings) = &mut self.settings_runtime {
            match settings.update_local_ui(EXPANDED, change) {
                Ok(paths) => self.vault_tree_expanded_paths = paths,
                Err(e) => {
                    toast_error(e.to_string(), None);
                }
            }
        } else {
            change(&mut self.vault_tree_expanded_paths);
        }
    }

    pub(super) fn save_vault_list_value<
        T: serde::Serialize + serde::de::DeserializeOwned + Default,
    >(
        &mut self,
        key: &str,
        value: T,
    ) {
        if let Some(store) = &mut self.settings_runtime {
            if let Err(e) = store.update_local_ui(key, |disk| *disk = value) {
                toast_error(e.to_string(), None);
            }
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod telnet_render;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "vault_tree_tests.rs"]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "vault_move_tests.rs"]
mod vault_move_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "vault_marquee_tests.rs"]
mod vault_marquee_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod filter_tests;
