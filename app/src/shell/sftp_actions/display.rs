use super::*;
use crate::chrome::sftp::state::{SftpBookmark, SftpViewMode};

const COLUMNS: &str = "netcatty_sftp_visible_columns_v1";
const DIRECTORIES: &str = "netcatty_sftp_directories_first_v1";
const BOOKMARKS: &str = "netcatty_sftp_local_bookmarks_v1";
const DENSITY: &str = "netcatty_sftp_list_density_v1";
const MODES: &str = "netcatty_sftp_host_view_modes_v1";

pub(in crate::shell) fn load_display(state: &mut SftpWorkspaceState, settings: &SettingsRuntime) {
    state.transfer_queue_height = settings
        .local_ui::<f32>(crate::ui_bridge::SFTP_TRANSFER_PANEL_HEIGHT_KEY)
        .unwrap_or(crate::chrome::sftp::state::SFTP_TRANSFER_QUEUE_DEFAULT_HEIGHT)
        .clamp(
            crate::ui_bridge::SFTP_TRANSFER_MIN_H,
            crate::ui_bridge::SFTP_TRANSFER_MAX_H,
        );
    state.display.toolbar = settings
        .local_ui(crate::chrome::sftp::sidebar_toolbar::KEY)
        .unwrap_or_default();
    state.set_visible_columns(crate::chrome::sftp::column_layout::normalize_sftp_column_visibility(
        settings.local_ui::<serde_json::Value>(COLUMNS).as_ref(),
    ));
    state.directories_first = settings.local_ui(DIRECTORIES).unwrap_or(true);
    state.local_bookmarks = settings.local_ui(BOOKMARKS).unwrap_or_default();
    for bookmark in &mut state.local_bookmarks {
        bookmark.global = false;
    }
    state.refresh_bookmarks();
    state.display.default_tree = settings.settings().sftp_default_view_mode == "tree";
    state.display.host_modes = settings.local_ui(MODES).unwrap_or_default();
    state.set_list_compact(settings.local_ui::<String>(DENSITY).as_deref() == Some("compact"));
}

// The UI validated the edit against its own snapshot. Apply just that change
// to the latest list under the settings lock, preserving other windows' edits.
fn merge_bookmark_edit(
    action: &SftpAction,
    before: &[SftpBookmark],
    after: &[SftpBookmark],
    latest: &mut Vec<SftpBookmark>,
) {
    use crate::chrome::sftp::interactions::{move_sftp_bookmark, rename_sftp_bookmark};
    match action {
        SftpAction::ReorderBookmark { from_id, to_id, .. } => {
            move_sftp_bookmark(latest, from_id, to_id);
        }
        SftpAction::RenameBookmark {
            bookmark_id, label, ..
        } => {
            rename_sftp_bookmark(latest, bookmark_id, label);
        }
        _ if after.len() > before.len() => {
            if let Some(added) = after.last() {
                if !latest.iter().any(|b| b.path == added.path) {
                    latest.push(added.clone());
                }
            }
        }
        _ if after.len() < before.len() => {
            // A toggle is an explicit removal here. Never invert it if a peer
            // already removed the same bookmark or replaced its path.
            // A path toggle can remove multiple imported bookmarks. The
            // survivors stay in order, and a peer may have added a new ID.
            let mut survivors = after.iter().peekable();
            let mut removed = std::collections::HashSet::new();
            for b in before {
                if survivors.peek() == Some(&b) {
                    survivors.next();
                } else {
                    removed.insert((b.id.as_str(), b.path.as_str()));
                }
            }
            latest.retain(|b| !removed.contains(&(b.id.as_str(), b.path.as_str())));
        }
        _ => {}
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn apply_sftp_display_action(&mut self, action: SftpAction) {
        let bookmark_host = match &action {
            SftpAction::ToggleCurrentBookmark(side)
            | SftpAction::DeleteBookmark {
                side,
                global: false,
                ..
            }
            | SftpAction::RenameBookmark {
                side,
                global: false,
                ..
            }
            | SftpAction::ReorderBookmark {
                side,
                global: false,
                ..
            } => self
                .sftp_state
                .pane(*side)
                .active_tab()
                .filter(|t| !t.is_local)
                .and_then(|t| t.host_id.clone()),
            _ => None,
        }
        .map(|id| {
            let list = self
                .sftp_state
                .host_bookmarks
                .get(&id)
                .cloned()
                .unwrap_or_default();
            (id, list)
        });
        let before = self.sftp_state.local_bookmarks.clone();
        let global = self.sftp_state.global_bookmarks.clone();
        self.sftp_state.apply(action.clone());
        if let Some((id, prior)) = bookmark_host {
            let state = &mut self.sftp_state;
            let edited = state
                .host_bookmarks
                .get(&id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            if edited != prior.as_slice() {
                // A transient connection ID has no writable host in the vault.
                let Some(vault) = self.vault_runtime.as_mut().filter(|v| v.find_domain_host(&id).is_some()) else {
                    state.host_bookmarks.remove(&id);
                    state.refresh_bookmarks();
                    return;
                };
                let result = vault.edit_host_sftp_bookmarks(&id, |list| {
                    let mut latest = list
                        .iter()
                        .map(|b| SftpBookmark {
                            id: b.id.clone(),
                            path: b.path.clone(),
                            label: b.label.clone(),
                            global: false,
                        })
                        .collect();
                    merge_bookmark_edit(&action, &prior, edited, &mut latest);
                    *list = latest
                        .into_iter()
                        .map(|b| netcatty_domain::models::SftpBookmark {
                            id: b.id,
                            path: b.path,
                            label: b.label,
                            global: None,
                        })
                        .collect();
                });
                if let Err(err) = result {
                    state.status_banner = Some(err.to_string());
                }
                state.load_host_bookmarks(&vault.payload().hosts);
                return;
            }
        }
        let Some(settings) = self.settings_runtime.as_mut() else {
            return;
        };
        let state = &mut self.sftp_state;
        let result = match action {
            SftpAction::ToggleColumnVisibility(_) => settings
                .update_local_ui(COLUMNS, |v| *v = state.column_visibility)
                .map(drop),
            SftpAction::ToggleDirectoriesFirst(_) => settings
                .update_local_ui(DIRECTORIES, |v| *v = state.directories_first)
                .map(drop),
            _ if state.local_bookmarks != before => {
                let saved = settings.update_local_ui(BOOKMARKS, |latest| {
                    merge_bookmark_edit(&action, &before, &state.local_bookmarks, latest);
                });
                state.local_bookmarks = saved.as_ref().cloned().unwrap_or(before);
                state.refresh_bookmarks();
                saved.map(drop)
            }
            _ if state.global_bookmarks != global => {
                let edited = std::mem::take(&mut state.global_bookmarks);
                let saved = settings.update_settings(|s| {
                    state.sync_global_bookmarks_from_domain(&s.sftp_global_bookmarks);
                    merge_bookmark_edit(&action, &global, &edited, &mut state.global_bookmarks);
                    s.sftp_global_bookmarks = state.global_bookmarks_to_domain();
                });
                if saved.is_err() {
                    state.global_bookmarks = global;
                }
                state.refresh_bookmarks();
                saved.map(drop)
            }
            _ => return,
        };
        if let Err(e) = result {
            state.status_banner = Some(e.to_string());
        }
    }

    pub(in crate::shell) fn toggle_sftp_display(&mut self, side: SftpPaneSide, density: bool) {
        if self.sftp_state.pane(side).active_tab().is_none() {
            return;
        }
        if density {
            self.sftp_state.apply(SftpAction::ToggleDensity(side));
            let value = if self.sftp_state.display.compact {
                "compact"
            } else {
                "comfortable"
            };
            if let Some(settings) = self.settings_runtime.as_mut() {
                if let Err(err) =
                    settings.update_local_ui(DENSITY, |v: &mut String| *v = value.into())
                {
                    self.sftp_state.status_banner = Some(err.to_string());
                }
            }
            return;
        }
        self.sftp_state.apply(SftpAction::ToggleViewMode(side));
        let Some(tab) = self.sftp_state.pane(side).active_tab() else {
            return;
        };
        let Some(key) = tab.display_key().map(str::to_owned) else {
            return;
        };
        let value = if tab.view_mode == SftpViewMode::Tree {
            "tree"
        } else {
            "list"
        };
        self.sftp_state
            .display
            .host_modes
            .insert(key.clone(), value.into());
        if let Some(settings) = self.settings_runtime.as_mut() {
            match settings.update_local_ui(
                MODES,
                |m: &mut std::collections::BTreeMap<String, String>| {
                    m.insert(key, value.into());
                },
            ) {
                Ok(modes) => self.sftp_state.display.host_modes = modes,
                Err(err) => self.sftp_state.status_banner = Some(err.to_string()),
            }
        }
    }
}
