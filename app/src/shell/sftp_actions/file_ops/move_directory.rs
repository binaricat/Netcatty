use super::*;

/// Match moveEntriesToPath after the selection has been reduced to roots.
/// These are lexical no-ops only. The runtime still checks real paths and
/// symlink aliases before touching any file.
pub(super) fn movable(mut roots: Vec<String>, destination: &str) -> Vec<String> {
    use netcatty_transport::sftp::transfer_paths::{is_descendant, normalize_for_compare};
    let target = normalize_for_compare(destination);
    roots.retain(|path| {
        normalize_for_compare(path) != target
            && normalize_for_compare(&parent_posix_path(path)) != target
            && !is_descendant(&target, path)
    });
    roots
}

pub(super) fn relative(input: &str) -> bool {
    !input.starts_with('/') && !netcatty_sftp_core::path::windows_path(input)
}

async fn endpoint_directory(
    session: &dyn netcatty_transport::traits::SftpSession,
    local: bool,
    input: &str,
) -> Option<String> {
    // Use the OS working directory locally, without canonicalize introducing
    // a verbatim Windows prefix. Remote sessions supply their own base.
    let path = if local {
        std::path::absolute(input).ok()?.into_os_string().into_string().ok()?
    } else {
        session.realpath(input).await.ok()?
    };
    (!relative(&path)).then(|| netcatty_sftp_core::path::absolute_sftp_path(&path))
}

pub(super) fn resolve(source: &str, input: &str) -> String {
    // Lookup uses the literal prefix. Only submission trims the typed target.
    if input.starts_with('/') || netcatty_sftp_core::path::windows_path(input) {
        netcatty_sftp_core::path::pane_path(input, source, source)
    } else {
        join_posix_path(source, input)
    }
}

impl NetcattyShell {
    // Electron forwards a relative Move To address to the endpoint verbatim.
    // Resolve there before using the absolute-path cache or transfer queue.
    pub(super) fn move_to_relative_directory(
        &mut self, key: String, input: String, paths: Vec<String>, request: uuid::Uuid,
        cx: &mut Context<Self>,
    ) {
        let session = self.sftp_controller.session(&key).ok();
        let local = key == LOCAL_FS_KEY;
        let rt = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let result = rt.spawn(async move {
                let session = session?;
                let path = endpoint_directory(session.as_ref(), local, &input).await?;
                Some((session, path))
            }).await.ok().flatten();
            let _ = this.update(cx, |shell, cx| {
                let current = matches!(&shell.sftp_state.active_modal,
                    Some(SftpModalState::MoveCopy { mutation, .. }) if mutation.id == request);
                let Some((_, target)) = result.filter(|(original, _)| {
                    shell.sftp_controller.session(&key).is_ok_and(|live| std::sync::Arc::ptr_eq(original, &live))
                }) else {
                    if current {
                        if let Some(SftpModalState::MoveCopy { mutation, error, .. }) =
                            &mut shell.sftp_state.active_modal
                        {
                            mutation.busy = false;
                            *error = Some(netcatty_ui::i18n::Messages::current(cx)
                                .text("sftp.moveTo.pathNotFound").into());
                            cx.notify();
                        }
                    }
                    return;
                };
                let paths = movable(paths, &target);
                if paths.is_empty() {
                    if current {
                        shell.sftp_state.active_modal = None;
                        cx.notify();
                    }
                    return;
                }
                let origin = FileTransferOrigin::MoveCopyDialog { request, is_copy: false };
                shell.transfer_sftp_paths(key.clone(), key, target, paths, origin, cx);
            });
        }).detach();
    }

    pub(super) fn suggest_move_directories(&self, cx: &mut Context<Self>) {
        let Some(SftpModalState::MoveCopy {
            mutation,
            side,
            source_dir,
            is_copy,
            target_dir,
            lookup: Some(lookup),
            ..
        }) = self.sftp_state.active_modal.as_ref()
        else {
            return;
        };
        // The tree callback filters the source pane's hidden entries before
        // limiting suggestions. The opposite pane can have a different setting.
        let show_hidden = self.sftp_state.pane(*side).active_tab().is_some_and(|tab| tab.show_hidden);
        let lookup = *lookup;
        let key = mutation.fs_key.clone();
        let Ok(session) = self.sftp_controller.session(&key) else {
            return;
        };
        let path = resolve(source_dir, target_dir);
        let trailing = target_dir.ends_with('/') || target_dir.ends_with(netcatty_sftp_core::path::path_separator(&path));
        let relative_parent = (!*is_copy && trailing && relative(target_dir)).then(|| target_dir.clone());
        let (parent, prefix) = if trailing {
            (path, String::new())
        } else {
            // Tree Move To calls getParentPath on the typed prefix, so
            // "tmp/arc" lists "/tmp", even when the source is elsewhere.
            // Alt-copy retains its source-relative shorthand.
            let prefix_path = if *is_copy || netcatty_sftp_core::path::windows_path(&path) {
                path.as_str()
            } else {
                target_dir.as_str()
            };
            (
                parent_posix_path(prefix_path),
                netcatty_sftp_core::path::path_leaf(prefix_path).unwrap_or_default().to_lowercase(),
            )
        };
        let ctrl = self.sftp_controller.clone();
        let runtime = TokioRuntime::handle(cx);
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(200));
        cx.spawn(async move |this, cx| {
            timer.await;
            // The dialog can close, be submitted, or receive the same text twice.
            // Never route a delayed lookup to a replacement connection.
            if !this
                .read_with(cx, |shell, _| pending(shell, lookup))
                .unwrap_or(false)
            {
                return;
            }
            let listing = runtime
                .spawn(async move {
                    if !ctrl
                        .session(&key)
                        .is_ok_and(|current| std::sync::Arc::ptr_eq(&current, &session))
                    {
                        return None;
                    }
                    let parent = if let Some(raw) = &relative_parent {
                        endpoint_directory(session.as_ref(), key == LOCAL_FS_KEY, raw).await?
                    } else {
                        parent
                    };
                    let entries = ctrl
                        .list_dir_for_session(&key, &parent, session)
                        .await
                        .ok()?;
                    Some(
                        entries
                            .iter()
                            .filter(|item| {
                                item.is_navigable_dir()
                                    && (show_hidden || !item.is_hidden())
                                    && !matches!(item.name.as_str(), "" | "." | "..")
                                    && !item.name.contains('/')
                                    && item.name.to_lowercase().starts_with(&prefix)
                            })
                            .take(8)
                            .map(|item| match &relative_parent {
                                Some(raw) => format!("{}{}{}", raw.trim_end_matches(['/', '\\']),
                                    netcatty_sftp_core::path::path_separator(&parent), item.name),
                                None => join_posix_path(&parent, &item.name),
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                if !pending(shell, lookup) {
                    return;
                }
                if let Some(SftpModalState::MoveCopy {
                    suggestions,
                    selected,
                    lookup,
                    ..
                }) = &mut shell.sftp_state.active_modal
                {
                    let entries = listing.ok().flatten().unwrap_or_default();
                    // A Tab completion narrows the listing. Track the path, not its old index.
                    *selected = selected.and_then(|i| suggestions.get(i))
                        .and_then(|path| entries.iter().position(|entry| entry == path));
                    *suggestions = entries;
                    *lookup = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

fn pending(shell: &NetcattyShell, id: uuid::Uuid) -> bool {
    matches!(&shell.sftp_state.active_modal,
        Some(SftpModalState::MoveCopy{lookup:Some(current), mutation,..})
            if id == *current && !mutation.busy)
}
