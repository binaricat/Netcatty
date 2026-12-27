//! Refresh the descendants of an expanded tree along with the pane root.
use super::*;
use crate::chrome::sftp::state::SftpViewMode;
use futures::stream::{self, StreamExt};

impl NetcattyShell {
    pub(super) fn refresh_expanded_tree(&mut self, side: SftpPaneSide, cx: &mut Context<Self>) {
        let Some(tab) = self.sftp_state.pane_mut(side).active_tab_mut() else {
            return;
        };
        tab.tree_cache.clear();
        tab.tree_requests.clear();
        tab.loading_tree_paths.clear();
        if tab.view_mode != SftpViewMode::Tree || tab.expanded_tree_paths.is_empty() {
            return;
        }
        let paths = tab.expanded_tree_paths.iter().cloned().collect();
        self.load_tree_paths(side, paths, cx);
    }

    pub(super) fn toggle_tree_directory(
        &mut self,
        side: SftpPaneSide,
        dir_path: &str,
        cx: &mut Context<Self>,
    ) {
        let path = crate::chrome::sftp::state::absolute_sftp_path(dir_path);
        self.sftp_state.active_popover = None;
        self.sftp_state.focused_side = side;
        let Some(tab) = self.sftp_state.pane(side).active_tab() else {
            return;
        };
        if tab.view_mode != SftpViewMode::Tree {
            return;
        }
        let expanded = tab.expanded_tree_paths.contains(&path);
        let cached = !expanded && tab.tree_cache.contains_key(&path)
            && self.sftp_controller.session(&tab.fs_key).is_ok_and(|session| {
                self.sftp_state.can_reopen_tree_branch(tab, &path, &session)
            });
        if expanded || cached {
            // The reducer also trims invisible selections when collapsing.
            self.sftp_state.apply(SftpAction::ToggleTreeDir { side, dir_path: path });
        } else if !tab.loading_tree_paths.contains(&path) {
            // Keep first loads collapsed until they succeed. Repeated Enter
            // shares the pending request and a failed load takes one retry.
            self.load_tree_paths(side, vec![path], cx);
        }
    }

    fn load_tree_paths(
        &mut self,
        side: SftpPaneSide,
        paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        // Dismiss only the previous child-listing error being retried.
        // Other paths and root refresh errors have their own lifetimes.
        if let Some(tab) = self.sftp_state.pane(side).active_tab() {
            if self
                .sftp_state
                .status_banner
                .as_deref()
                .is_some_and(|message| {
                    paths.iter().any(|path| {
                        tab.error_tree_paths.contains(path)
                            && message
                                .strip_prefix(path)
                                .is_some_and(|tail| tail.starts_with(": "))
                    })
                })
            {
                self.sftp_state.status_banner = None;
            }
        }
        let Some(tab) = self.sftp_state.pane_mut(side).active_tab_mut() else {
            return;
        };
        let tab_id = tab.id.clone();
        let key = tab.fs_key.clone();
        let root = tab.current_path.clone();
        let generation = uuid::Uuid::new_v4();
        for path in &paths {
            tab.tree_cache.remove(path);
            tab.tree_requests.insert(path.clone(), generation);
            tab.loading_tree_paths.insert(path.clone());
            tab.error_tree_paths.remove(path);
        }
        // Loading rows replace their children, including the last match under a
        // filtered ancestor. A successful reload must not reselect those rows.
        self.sftp_state.retain_visible_tree_selection(side);
        let session = self.sftp_controller.session(&key).ok();
        let tokio = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            // Do not create an unbounded number of SFTP requests on a large tree.
            let mut jobs = stream::iter(paths)
                .map(|path| {
                    let task_path = path.clone();
                    let connection = session.clone();
                    let job = tokio.spawn(async move {
                        let session =
                            connection.ok_or(netcatty_transport::TransportError::Cancelled)?;
                        LiveSftpController::read_listing(&task_path, session).await
                    });
                    async move { (path, job.await) }
                })
                .buffer_unordered(4);
            while let Some((path, result)) = jobs.next().await {
                if !this
                    .update(cx, |shell, cx| {
                        let Some(tab) = shell.sftp_state.request_tab_mut(side, &tab_id) else {
                            return false;
                        };
                        if tab.fs_key != key || tab.view_mode != SftpViewMode::Tree {
                            return false;
                        }
                        if tab.tree_requests.get(&path) != Some(&generation) {
                            return true;
                        }
                        tab.tree_requests.remove(&path);
                        tab.loading_tree_paths.remove(&path);
                        cx.notify();
                        if tab.current_path != root {
                            return true;
                        }
                        let Some(current) = session.as_ref().filter(|old| {
                            shell
                                .sftp_controller
                                .session(&key)
                                .is_ok_and(|new| Arc::ptr_eq(old, &new))
                        }) else {
                            tab.error_tree_paths.insert(path);
                            return true;
                        };
                        let entries = result
                            .map_err(|e| e.to_string())
                            .and_then(|result| result.map_err(|e| e.to_string()));
                        match entries {
                            Ok(entries) => {
                                if shell
                                    .sftp_controller
                                    .publish_listing(&key, &path, current, &entries)
                                    .is_ok()
                                {
                                    tab.tree_cache.insert(path.clone(), (
                                        Arc::downgrade(current), Arc::downgrade(&entries),
                                    ));
                                    tab.expanded_tree_paths.insert(path.clone());
                                    shell.sftp_state.set_directory_entries(&key, &path, entries);
                                } else {
                                    tab.error_tree_paths.insert(path);
                                }
                            }
                            Err(error) => {
                                tab.error_tree_paths.insert(path.clone());
                                if !shell.report_sftp_browse_error(side, &tab_id, &key, &error, cx) {
                                    shell.sftp_state.status_banner = Some(format!("{path}: {error}"));
                                }
                            }
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
}
