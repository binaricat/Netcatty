//! A completed folder changes more than its parent listing. Reload directories
//! still visible in this window, even when their tab has since lost focus.
use super::*;
use crate::chrome::sftp::state::{SftpTabState, SftpViewMode};
use crate::runtime::sftp_runtime::LiveTransferUpdate;
use futures::stream::{self, StreamExt};
use netcatty_transport::sftp::transfer_paths::{is_descendant, normalize_for_compare};
use netcatty_transport::types::TransferState;
use std::collections::HashSet;

fn watched<'a>(
    state: &'a SftpWorkspaceState,
    key: &'a str,
) -> impl Iterator<Item = &'a SftpTabState> {
    state
        .left
        .tabs
        .iter()
        .chain(&state.right.tabs)
        .chain(&state.sidebar.tabs)
        .filter(move |tab| tab.fs_key == key)
}

fn paths(tab: &SftpTabState) -> impl Iterator<Item = &String> {
    std::iter::once(&tab.current_path).chain(
        tab.expanded_tree_paths
            .iter()
            .filter(|_| tab.view_mode == SftpViewMode::Tree),
    )
}

impl NetcattyShell {
    pub(in crate::shell) fn refresh_transfer_destination(
        &mut self,
        update: &LiveTransferUpdate,
        cx: &mut Context<Self>,
    ) {
        if update.progress.state != TransferState::Completed
            || update.details.parent_id.is_some()
            || update.details.unpublished
            || update.details.dismiss_packed
        {
            return;
        }
        let Some(key) = update.details.target_connection_id.as_deref() else {
            return;
        };
        let targets = update
            .details
            .packed_target_paths
            .as_deref()
            .unwrap_or(std::slice::from_ref(&update.progress.dest_path));
        let parents: HashSet<_> = targets
            .iter()
            .map(|path| normalize_for_compare(&parent_posix_path(path)))
            .collect();
        let affected = |path: &str| {
            let dir = normalize_for_compare(path);
            parents.contains(&dir)
                || update.details.is_directory && targets.iter().any(|target| {
                    normalize_for_compare(target) == dir || is_descendant(path, target)
                })
        };
        // Electron's transferMutationToken refreshes the destination tree as a
        // whole. Local tabs can share a connection, so scope this to a tree
        // containing the destination or inside a merged destination directory.
        let state = &mut self.sftp_state;
        let mut changed = HashSet::new();
        for pane in [&mut state.left, &mut state.right, &mut state.sidebar] {
            for tab in pane.tabs.iter_mut().filter(|tab| tab.fs_key == key) {
                if tab.view_mode == SftpViewMode::Tree
                    && (affected(&tab.current_path)
                        || targets.iter().any(|target| is_descendant(target, &tab.current_path)))
                {
                    // Collapsed branches will be read only when reopened.
                    tab.tree_cache.clear();
                    changed.extend(paths(tab).cloned());
                } else {
                    tab.tree_cache.retain(|path, _| !affected(path));
                    if affected(&tab.current_path) {
                        changed.insert(tab.current_path.clone());
                    }
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        let Ok(session) = self.sftp_controller.session(key) else {
            return;
        };
        let key = key.to_string();
        let pending = &mut self.sftp_state.transfer_refreshes;
        if let Some((owner, dirs)) = pending.get_mut(&key) {
            if owner.ptr_eq(&Arc::downgrade(&session)) {
                dirs.extend(changed);
                return;
            }
        }
        pending.insert(key.clone(), (Arc::downgrade(&session), changed));
        let tokio = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            loop {
                // Batch a burst of sibling files. A second burst arriving during
                // a read is drained afterwards, never racing the previous batch.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                let Some(dirs) = this
                    .update(cx, |shell, _| {
                        let pending = &mut shell.sftp_state.transfer_refreshes;
                        let (owner, dirs) = pending.get_mut(&key)?;
                        if !owner.ptr_eq(&Arc::downgrade(&session)) {
                            return None;
                        }
                        if dirs.is_empty()
                            || shell.is_quitting
                            || !shell
                                .sftp_controller
                                .session(&key)
                                .is_ok_and(|now| Arc::ptr_eq(&now, &session))
                        {
                            pending.remove(&key);
                            return None;
                        }
                        let dirs = std::mem::take(dirs);
                        Some(
                            dirs.into_iter()
                                .filter(|dir| {
                                    watched(&shell.sftp_state, &key)
                                        .flat_map(paths)
                                        .any(|path| path == dir)
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .ok()
                    .flatten()
                else {
                    break;
                };
                let mut jobs = stream::iter(dirs)
                    .map(|path| {
                        let worker = session.clone();
                        let work_path = path.clone();
                        let job = tokio.spawn(async move {
                            LiveSftpController::read_listing(&work_path, worker).await
                        });
                        async move { (path, job.await) }
                    })
                    .buffer_unordered(4);
                while let Some((dir, result)) = jobs.next().await {
                    let Ok(Ok(entries)) = result else { continue };
                    if this
                        .update(cx, |shell, cx| {
                            if shell.is_quitting
                                || !watched(&shell.sftp_state, &key)
                                    .flat_map(paths)
                                    .any(|path| path == &dir)
                            {
                                return;
                            }
                            if shell
                                .sftp_controller
                                .publish_listing(&key, &dir, &session, &entries)
                                .is_err()
                            {
                                return;
                            }
                            shell.sidebar_listing_changed(&key, &dir, &entries);
                            let state = &mut shell.sftp_state;
                            for pane in [&mut state.left, &mut state.right, &mut state.sidebar] {
                                for tab in pane.tabs.iter_mut().filter(|tab| {
                                    tab.fs_key == key && tab.expanded_tree_paths.contains(&dir)
                                }) {
                                    tab.error_tree_paths.remove(&dir);
                                    tab.loading_tree_paths.remove(&dir);
                                    tab.tree_requests.remove(&dir);
                                    tab.tree_cache.insert(dir.clone(), (
                                        Arc::downgrade(&session), Arc::downgrade(&entries),
                                    ));
                                }
                            }
                            state.set_directory_entries(&key, &dir, entries);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        })
        .detach();
    }
}
