use super::*;
use crate::chrome::editor::{
    EditorCopyReceipt, EditorToast, FileOpenerAction, FileOpenerType, SaveTicket, SystemAppInfo, UnsavedChoice,
};
use crate::chrome::sftp::state::{OpenEditorRequest, SftpBrowseSource, SftpEncoding};

#[cfg(test)]
mod application_picker;
mod external_sync;
mod failed_write;

struct ReconnectedEditorFiles {
    source: std::sync::Weak<SftpBrowseSource>,
    files: Arc<dyn netcatty_transport::traits::SftpSession>,
    fingerprint: String,
    protocol: netcatty_transport::sftp::ActiveFileProtocol,
}

impl NetcattyShell {
    pub(super) fn open_sftp_editor(
        &mut self,
        req: OpenEditorRequest,
        choose: bool,
        cx: &mut Context<Self>,
    ) {
        if choose {
            // A rule can change in Settings before the shell receives activation.
            if self.settings_window(cx).is_some() {
                self.sync_settings_from_disk(cx);
            }
            let saved = self.settings_runtime.as_ref().and_then(|runtime| {
                crate::chrome::editor::file_utils::saved_file_opener(
                    &req.title, &runtime.settings().extras,
                ).map(str::to_owned)
            });
            if let Some(app) = saved {
                if app.eq_ignore_ascii_case("built-in editor") || app == "builtin-editor" {
                    self.open_builtin_editor(req, cx);
                    return;
                }
                if std::path::Path::new(&app).is_absolute() {
                    self.launch_editor_app(req, app, cx);
                    return;
                }
            }
            self.editor_state.open_file_opener_dialog(
                req.title.clone(),
                req.path.clone(),
                req.fs_key.clone(),
                req.host_label.clone(),
            );
            self.editor_open_request = Some(req);
        } else {
            self.open_builtin_editor(req, cx);
        }
    }

    fn open_builtin_editor(&mut self, req: OpenEditorRequest, cx: &mut Context<Self>) {
        let path = crate::chrome::editor::normalize_posix_path(&req.path);
        if let Some(tab) = self
            .editor_state
            .tabs
            .iter()
            .find(|t| t.session_id == req.fs_key && crate::chrome::editor::normalize_posix_path(&t.path) == path)
        {
            let id = tab.id.clone();
            if tab.placement == crate::chrome::editor::EditorTabPlacement::Window {
                self.editor_state.apply(EditorAction::SelectDetachedTab(id));
                self.show_editor_window(cx);
            } else {
                self.editor_state.apply(EditorAction::SelectTab(id.clone()));
                self.set_active_tab_id(format!("{EDITOR_TAB_ID_PREFIX}{id}"));
            }
            return;
        }
        if self.editor_state.modal.is_some() {
            return;
        }
        if let Err(err) = self.editor_state.begin_open_modal_loading(
            req.fs_key.clone(),
            req.owner_tab_id,
            req.host_id,
            req.host_label,
            req.title,
            req.path.clone(),
            Some(req.size),
        ) {
            toast_error(err, Some("Editor".into()));
            return;
        }
        let modal = self.editor_state.modal.as_mut().unwrap();
        modal.encoding = req.encoding.clone();
        let instance = modal.instance_id;
        let browse_hold = self.sidebar_files.hold_for_operation(&req.fs_key);
        let source = self.sftp_controller.editor_session(&req.fs_key, None);
        modal.editor_endpoint = source.as_ref().ok().map(|(_, endpoint)| endpoint.clone());
        let ctrl = self.sftp_controller.clone();
        let task = TokioRuntime::handle(cx).spawn(async move {
            ctrl.read_editor_session(&req.fs_key, source?.0, &req.path, &req.encoding)
                .await
        });
        cx.spawn(async move |this, cx| {
            let read = task
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            drop(browse_hold);
            let _ = this.update(cx, |shell, cx| {
                if !shell
                    .editor_state
                    .modal
                    .as_ref()
                    .is_some_and(|m| m.instance_id == instance && m.loading)
                {
                    return;
                }
                match read {
                    Ok(text) => shell.editor_state.finish_open_modal_loaded(text),
                    Err(err) => shell.editor_state.finish_open_modal_error(err),
                }
                shell.flush_editor_actions(cx);
            });
        })
        .detach();
    }

    pub(super) fn sftp_owner_has_editors(&self, tab_id: &str) -> bool {
        !self.editor_state.tabs_by_owner(None, Some(tab_id)).is_empty()
            || self
                .editor_state
                .modal
                .as_ref()
                .is_some_and(|modal| modal.sftp_tab_id == tab_id)
    }

    pub(super) fn continue_editor_owner_close(&mut self, cx: &mut Context<Self>) {
        self.advance_editor_owner_close(cx);
        // Clean documents can close entirely in SFTP dispatch, without an
        // editor action to retire the window and release its document surfaces.
        self.finish_empty_editor_window(cx);
        crate::chrome::editor::release_closed_editor_surfaces(&self.editor_state, cx.entity_id(), cx);
    }

    fn advance_editor_owner_close(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.editor_close_owner.clone() else {
            return;
        };
        let owner = pending.owner_tab_id().to_owned();
        if self.prompt_closes_owner(true) || self.prompt_closes_owner(false) {
            return;
        }
        if let Some(modal) = self.editor_state.modal.as_ref().filter(|m| m.sftp_tab_id == owner) {
            // A busy or conflicted modal still owns its filesystem. Replaying the
            // owner action while it is mounted would recursively request close.
            if self.editor_state.unsaved_prompt.is_open() || modal.is_saving()
                || modal.loading || modal.copy_status.pending.is_some()
            {
                self.editor_close_owner = None;
                return;
            }
        }
        // Electron confirms the detached documents before touching *any* main
        // document. A cancellation must also preserve an inline modal as-is.
        use crate::chrome::editor::{CloseRequestOutcome, EditorTabPlacement};
        let detached = self.editor_state.tabs.iter()
            .filter(|tab| tab.sftp_tab_id == owner && tab.placement == EditorTabPlacement::Window)
            .map(|tab| tab.id.clone()).collect::<Vec<_>>();
        for id in detached {
            if self.editor_state.detached_unsaved_prompt.is_open()
                || self.editor_state.pending_close_after_save.contains(&id)
            {
                return;
            }
            let previous = self.editor_state.active_detached_tab_id.clone();
            let outcome = self.editor_state.request_close_tab(&id);
            self.restore_detached_owner_focus(previous);
            if matches!(outcome, CloseRequestOutcome::PromptOpened { .. }) {
                self.show_editor_window(cx);
                cx.notify();
                return;
            }
        }
        if let Some(modal) = self.editor_state.modal.as_ref().filter(|m| m.sftp_tab_id == owner) {
            if modal.is_dirty() {
                match self.editor_state.promote_modal_to_tab() {
                    Ok(Some(_)) => {}
                    result => {
                        self.editor_close_owner = None;
                        if let Err(message) = result {
                            toast_error(message, Some("SFTP".into()));
                        }
                        return;
                    }
                }
            } else {
                self.editor_state.modal = None;
            }
        }
        for id in self.editor_state.tabs_by_owner(None, Some(&owner)) {
            if self.editor_state.pending_close_after_save.contains(&id)
                || self.editor_state.unsaved_prompt.is_open()
            {
                return;
            }
            if matches!(self.editor_state.request_close_tab(&id), CloseRequestOutcome::PromptOpened { .. }) {
                self.editor_state.active_tab_id = Some(id.clone());
                self.set_active_tab_id(format!("{EDITOR_TAB_ID_PREFIX}{id}"));
                cx.notify();
                return;
            }
        }
        self.editor_close_owner = None;
        let action = match pending {
            super::PendingSftpOwnerAction::CloseTab { side, tab_id } => {
                SftpAction::CloseTab { side, tab_id }
            }
            super::PendingSftpOwnerAction::DisconnectTab { side, tab_id } => {
                SftpAction::DisconnectTab { side, tab_id }
            }
            super::PendingSftpOwnerAction::SwitchTabTarget { side, tab_id, target } => {
                SftpAction::SwitchTabTarget { side, tab_id, target }
            }
        };
        self.handle_sftp_action(action, cx);
        self.set_active_tab_id(SFTP_TAB_ID.into());
        cx.notify();
    }

    pub(super) fn handle_editor_overlay_action(&mut self, action: EditorAction, window: &mut Window, cx: &mut Context<Self>) {
        let selecting = matches!(action, EditorAction::FileOpener(FileOpenerAction::RequestSelectSystemApp));
        if selecting && !self.editor_state.file_opener.as_ref().is_some_and(|d| d.can_dismiss()) {
            return;
        }
        self.handle_editor_action(action, cx);
        if !selecting {
            return;
        }
        let Some(ticket) = self.editor_state.file_opener.as_ref().and_then(|d| d.pending_picker) else {
            return;
        };
        let picker = crate::chrome::editor::application_picker::choose(window, cx);
        cx.spawn(async move |this, cx| {
            let app = match picker.await {
                Ok(path) => path.map(|p| {
                    let path = p.to_string_lossy().into_owned();
                    let name = crate::chrome::editor::application_picker::application_name(&path).to_owned();
                    SystemAppInfo { path, name }
                }),
                Err(err) => {
                    toast_error(err.to_string(), Some("SFTP".into()));
                    None
                }
            };
            let _ = this.update(cx, |shell, cx| {
                shell.handle_editor_action(
                    EditorAction::FileOpener(FileOpenerAction::CompleteSystemAppSelection(ticket, app)),
                    cx,
                );
            });
        })
        .detach();
    }

    fn launch_editor_app(&self, req: OpenEditorRequest, app: String, cx: &mut Context<Self>) {
        self.launch_file_application(req,Some(app),cx);
    }
    pub(super) fn launch_file_application(&self, req:OpenEditorRequest, app:Option<String>,cx:&mut Context<Self>) {
        let ctrl = self.sftp_controller.clone();
        let auto_sync = self
            .settings_runtime
            .as_ref()
            .is_some_and(|rt| rt.settings().sftp_auto_sync);
        let toasts = ToastHub::global();
        let remote_path = req.path.clone();
        let browse_hold = self.sidebar_files.hold_for_operation(&req.fs_key);
        let local = req.fs_key == crate::chrome::sftp::state::LOCAL_FS_KEY;
        let source = ctrl.session(&req.fs_key);
        let (notify, notifications) = async_channel::bounded::<external_sync::Feedback>(8);
        cx.spawn(async move |owner, cx| {
            while let Ok(event) = notifications.recv().await {
                if owner.update(cx, |shell, cx| {
                    // A watch can outlive the language preference used to open the file.
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    let body = event.report(&toasts, messages, &remote_path);
                    if let Some(body) = body.filter(|_| !shell.app_locked) {
                        cx.show_system_notification(gpui_kit::SystemNotification {
                            tag: uuid::Uuid::new_v4().to_string().into(),
                            title: "Netcatty".into(),
                            body: body.into(),
                            actions: Vec::new(),
                        });
                    }
                }).is_err() { break; }
            }
        }).detach();
        let work = TokioRuntime::handle(cx).spawn(async move {
            let (path, opened) = if local {
                (std::path::PathBuf::from(&req.path), None)
            } else {
                match ctrl.prepare_external_edit_from(
                    &req.fs_key, source.map_err(|error| error.to_string())?, &req.path,
                    &netcatty_transport::local_pty::netcatty_temp_dir(),
                ).await {
                    Ok((path, file)) => (path, Some(file)),
                    Err(netcatty_transport::TransportError::Cancelled) => return Ok(()),
                    Err(error) => return Err(error.to_string()),
                }
            };
            let mut stamp = opened.as_ref().and_then(|f| f.metadata().ok()).map(external_sync::Stamp::from);
            let spawned = if let Some(app)=app.as_ref() {
            #[cfg(target_os = "macos")]
            let spawned = tokio::process::Command::new("/usr/bin/open")
                .arg("-a")
                .arg(app)
                .arg(&path)
                .status()
                .await
                .and_then(|status| {
                    if status.success() {
                        Ok(())
                    } else {
                        Err(std::io::Error::other(format!(
                            "Application exited with {status}"
                        )))
                    }
                });
            #[cfg(not(target_os = "macos"))]
            let spawned = tokio::process::Command::new(app)
                .arg(&path)
                .spawn()
                .map(|_| ());
                spawned
            } else {open::that_detached(&path)};
            if let Err(err) = spawned {
                if let Some(opened) = opened.as_deref() {
                    ctrl.external_launch_failed(&path, opened, &err.to_string()).await;
                }
                return Err(err.to_string());
            }
            drop(opened);
            let changes = if !local && auto_sync {
                match ctrl.watch_external_edit(&path) {
                    Ok(changes) => changes,
                    Err(error) => {
                        // The app is already using this draft. Keep it available even if watching fails.
                        let _ = notify.send(external_sync::Feedback::WatchFailed(error.to_string())).await;
                        None
                    }
                }
            } else { None };
            if let Some(rx) = changes {
                let ctrl = std::sync::Arc::downgrade(&ctrl);
                tokio::spawn(async move {
                    loop {
                        let change = external_sync::next(&path, &rx, &mut stamp).await;
                        let Some(ctrl) = ctrl.upgrade() else { break };
                        match change {
                            external_sync::Change::Closed => break,
                            external_sync::Change::Deleted => {
                                ctrl.retire_missing_external_edit(&path);
                                break;
                            }
                            external_sync::Change::Saved => {}
                        }
                        let event = match ctrl.sync_external_edit_result(&path).await {
                            Ok(Some((_, warning))) => external_sync::Feedback::Synced(warning),
                            Ok(None) => break,
                            Err(error) => {
                                if !rx.is_empty() && external_sync::superseded(&path, stamp.as_ref()).await {
                                    continue;
                                }
                                external_sync::Feedback::Failed(error.to_string())
                            }
                        };
                        if rx.is_closed() || notify.send(event).await.is_err() { break; }
                    }
                });
            }
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            if let Err(err) = work.await.map_err(|e| e.to_string()).and_then(|r| r) {
                toast_error(err, Some("SFTP".into()));
            }
            drop(browse_hold);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn read_editor_tab(&mut self, id: String, reload: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.editor_state.tabs.iter().find(|t| t.id == id) else {
            return;
        };
        let key = tab.session_id.clone();
        let browse_hold = self.sidebar_files.hold_for_operation(&key);
        let source = if self.sidebar_files.retained_editor_channel_matches(&tab.sftp_tab_id, &key, &self.sftp_controller) {
            self.sftp_controller.editor_session(&key, tab.editor_endpoint.as_deref())
        } else {
            Err(netcatty_transport::TransportError::Io("SFTP connection changed while editing".into()))
        };
        let path = tab.path.clone();
        let encoding = if reload { tab.reload_encoding().to_owned() } else { tab.encoding.clone() };
        let loaded_encoding = encoding.clone();
        let token = uuid::Uuid::new_v4();
        self.editor_reads.insert(id.clone(), token);
        let ctrl = self.sftp_controller.clone();
        let task = TokioRuntime::handle(cx)
            .spawn(async move { ctrl.read_editor_session(&key, source?.0, &path, &encoding).await });
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            drop(browse_hold);
            let _ = this.update(cx, |shell, cx| {
                if shell.editor_reads.get(&id) != Some(&token) {
                    return;
                }
                shell.editor_reads.remove(&id);
                if !shell.editor_state.tabs.iter().any(|t| t.id == id) {
                    return;
                }
                match result {
                    Ok(content) => {
                        if let Some(tab) = shell.editor_state.tabs.iter_mut().find(|t| t.id == id && t.loading) {
                            tab.encoding = loaded_encoding;
                        }
                        shell.editor_state.finish_open_tab_loaded(&id, content);
                    }
                    Err(err) if reload => {
                        if let Some(tab) = shell.editor_state.tabs.iter_mut().find(|t| t.id == id) {
                            tab.loading = false;
                            tab.save_error = Some(err.clone());
                        }
                        toast_error(err, Some("Could not reload file".into()));
                    }
                    Err(err) => shell.editor_state.finish_open_tab_error(&id, err),
                }
                shell.flush_editor_actions(cx);
            });
        })
        .detach();
    }

    fn finish_editor_copy(
        &mut self,
        request: uuid::Uuid,
        result: anyhow::Result<Option<EditorCopyReceipt>>,
        cx: &mut Context<Self>,
    ) {
        // The active window, tab and even the editor for this path may have changed.
        let state = &mut self.editor_state;
        let Some(status) = state.modal.iter_mut().map(|m| &mut m.copy_status)
            .chain(state.tabs.iter_mut().map(|t| &mut t.copy_status))
            .find(|status| status.pending == Some(request)) else { return };
        status.pending = None;
        status.result = result.unwrap_or_else(|error| Some(EditorCopyReceipt {
            path: String::new(),
            error: Some(error.to_string()),
        }));
        cx.notify();
    }

    fn prompt_closes_owner(&self, detached: bool) -> bool {
        let Some(owner) = self.editor_close_owner.as_ref() else { return false };
        let state = &self.editor_state;
        let prompts = if detached { &state.detached_unsaved_prompt } else { &state.unsaved_prompt };
        prompts.pending.as_ref().and_then(|p| p.target.current_tab_id()).is_some_and(|id| {
            state.tabs.iter().any(|t| t.id == id && t.sftp_tab_id == owner.owner_tab_id())
        })
    }

    pub(super) fn handle_editor_action(&mut self, action: EditorAction, cx: &mut Context<Self>) {
        // Detached tab closes share a single in-flight confirmation, including
        // the time between choosing Save and receiving its write result.
        if let EditorAction::RequestCloseDetachedTab(id) | EditorAction::RequestCloseTab(id)
            | EditorAction::CloseTab(id) = &action
        {
            use crate::chrome::editor::EditorTabPlacement;
            let state = &self.editor_state;
            let detached = |id: &str| state.tabs.iter().any(|t|
                t.id == id && t.placement == EditorTabPlacement::Window);
            if detached(id) && (self.closing_editor_window || state.detached_unsaved_prompt.is_open()
                || state.pending_close_after_save.iter().any(|pending| detached(pending)))
            {
                return;
            }
        }
        if let EditorAction::SaveCopy { modal, local } = action {
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let status = if modal {
                self.editor_state.modal.as_mut().map(|m| &mut m.copy_status)
            } else {
                self.editor_state.active_tab_mut().map(|t| &mut t.copy_status)
            };
            let Some(status) = status else { return };
            if status.pending.is_some() { return }
            let request = uuid::Uuid::new_v4();
            status.pending = Some(request);
            status.result = None;
            status.show_path = false;
            cx.notify();
            let (content, encoding, path, owner, host, session, endpoint) = if modal {
                let Some(m) = &self.editor_state.modal else { return };
                (m.content_for_save(), m.encoding.clone(),
                    &m.file_path, &m.sftp_tab_id, &m.host_id, &m.session_id, m.editor_endpoint.as_deref())
            } else {
                let Some(tab) = self.editor_state.active_tab() else { return };
                (tab.content_for_save(), tab.encoding.clone(), &tab.path, &tab.sftp_tab_id, &tab.host_id, &tab.session_id, tab.editor_endpoint.as_deref())
            };
            // A copy is a snapshot, never an acknowledgement of the remote save.
            if !local {
                let files = self.editor_owner_key(owner, host, session)
                    .and_then(|key| Ok(self.sftp_controller.editor_session(&key, endpoint)?.0));
                let mut target = format!("{path}.copy");
                let task = TokioRuntime::handle(cx).spawn(async move {
                    let files = files?;
                    let writer = files.pipelined_writer().ok_or_else(|| anyhow::anyhow!(messages.text("sftp.editor.localOnly")))?;
                    let bytes = crate::runtime::sftp_runtime::encode_editor_contents(&content, &encoding)?;
                    // LSTAT only selects a name. Exclusive OPEN protects both names
                    // if another client creates the same path after the lookup.
                    match files.lstat(&target).await {
                        Ok(_) => target.push_str(&format!("-{}", uuid::Uuid::new_v4().simple())),
                        Err(netcatty_transport::TransportError::NotFound(_)) => {}
                        Err(err) => return Err(err.into()),
                    }
                    use netcatty_transport::sftp::EditorCopyError;
                    let error = writer.create_editor_copy(&target, &bytes).await.err().map(|error| {
                        let check = messages.text("sftp.editor.checkCopy").trim_end_matches([':', '：']);
                        match error {
                            EditorCopyError::Rejected(err) => format!("{}: {err}", messages.text("sftp.editor.saveFailed")),
                            EditorCopyError::WriteFailed(err) => format!("{} {check}. {err}", messages.text("sftp.editor.copyWriteFailed")),
                            EditorCopyError::Unconfirmed(err) => format!("{}: {check}. {err}", messages.text("sftp.editor.copyFailed")),
                        }
                    });
                    Ok::<_, anyhow::Error>(EditorCopyReceipt { path: target, error })
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await.map_err(anyhow::Error::from).and_then(|r| r).map(Some);
                    let _ = this.update(cx, |s, cx| s.finish_editor_copy(request, result, cx));
                }).detach();
                return;
            }
            let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
            let picker = cx.prompt_for_new_path(&dir, Some("draft.txt"));
            let background = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let result = async {
                    let Some(path) = picker.await?? else { return Ok(None) };
                    background.spawn(async move {
                        let error = crate::runtime::sftp_runtime::save_editor_copy(&path, &content, &encoding)
                            .err().map(|err| format!("{}: {err}", messages.text("sftp.editor.chooseNew")));
                        Ok::<_, anyhow::Error>(Some(EditorCopyReceipt { path: path.display().to_string(), error }))
                    }).await
                }.await;
                let _ = this.update(cx, |s, cx| s.finish_editor_copy(request, result, cx));
            }).detach();
            return;
        }
        self.last_visible_tab_order = self.ordered_work_tab_ids();
        match action {
            EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Cancel)
                if self.editor_state.detached_unsaved_prompt.is_open() => {
                if self.prompt_closes_owner(true) {
                    self.editor_close_owner = None;
                }
                self.closing_editor_window = false;
                self.source_waiting_for_editor_close = None;
            }
            EditorAction::ResolveUnsavedPrompt(UnsavedChoice::Cancel) if self.prompt_closes_owner(false) => {
                self.editor_close_owner = None;
            }
            _ => {}
        }
        // An already detached document keeps its window placement. Route a
        // clean promotion back to that window instead of selecting a phantom tab.
        let action = if matches!(action, EditorAction::PromoteModalToTab | EditorAction::PopOutModal) {
            let Some(modal) = self.editor_state.modal.as_ref() else { return };
            use crate::chrome::editor::{EditorTabPlacement, normalize_posix_path};
            if matches!(action, EditorAction::PromoteModalToTab) && self.editor_state.tabs.iter().any(|tab| {
                tab.placement == EditorTabPlacement::Window && tab.session_id == modal.session_id
                    && normalize_posix_path(&tab.path) == normalize_posix_path(&modal.file_path)
            }) {
                EditorAction::PopOutModal
            } else {
                action
            }
        } else {
            action
        };
        self.editor_state.capture_transfer_view(&action, cx);
        let modal_popout = matches!(action, EditorAction::PopOutModal);
        let promoting = matches!(action, EditorAction::PromoteModalToTab);
        let popping = matches!(
            action,
            EditorAction::PopOutModal | EditorAction::PopOutTab(_) | EditorAction::PopOutTabFromMenu(_)
        );
        // The receiving window rejects transfers while its close request is unresolved.
        if popping && self.closing_editor_window {
            return;
        }
        if matches!(action, EditorAction::ReloadActive) {
            if let Some(tab) = self.editor_state.active_tab() {
                if tab.loading || tab.is_saving() {
                    return;
                }
                if tab.is_dirty() {
                    if self.prompt_closes_owner(false) {
                        self.editor_close_owner = None;
                    }
                    self.editor_state.request_reload_active();
                    cx.notify();
                    return;
                }
            }
        }
        let toggled_default_wrap = matches!(action, EditorAction::ToggleModalWordWrap)
            && self.editor_state.modal.is_some();
        let close_detached = match &action {
            EditorAction::RequestCloseTab(id) if self.editor_state.tabs.iter().any(|t|t.id == *id && t.placement == crate::chrome::editor::EditorTabPlacement::Window && t.is_dirty()) => Some(id.clone()),
            _ => None,
        };
        if matches!(action, EditorAction::FindNext | EditorAction::FindPrev)
            && self.editor_state.navigate_mounted_find(matches!(action, EditorAction::FindPrev), cx)
        {
            cx.notify();
            return;
        }
        if matches!(action, EditorAction::ReplaceCurrent) && !self.editor_state.prepare_single_replace(cx) {
            cx.notify();
            return;
        }
        let previous = if self.prompt_closes_owner(true)
            && matches!(action, EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Discard)) {
            self.editor_state.active_detached_tab_id.clone()
        } else { None };
        let owner_prompt = self.prompt_closes_owner(false);
        let cancelled = self.editor_state.unsaved_prompt.cancelled_prior_ids.len();
        let docked = match action {
            EditorAction::DockDetachedTab(id) => self.editor_state.dock_detached_tab(&id),
            action => {
                self.editor_state.apply_mounted(action, cx);
                false
            }
        };
        self.restore_detached_owner_focus(previous);
        // A replacement prompt must not resume the previous window or SFTP close.
        if owner_prompt && self.editor_state.unsaved_prompt.cancelled_prior_ids.len() != cancelled {
            self.editor_close_owner = None;
        }
        if toggled_default_wrap {
            let next_wrap = self.editor_state.word_wrap;
            if let Some(sr) = self.settings_runtime.as_mut() {
                let _ = sr.update_settings(|s| s.editor_word_wrap = next_wrap);
            }
        }
        if let Some(id)=close_detached {
            self.editor_state.active_detached_tab_id=Some(id);
            self.show_editor_window(cx);
        }
        // A blocked or rejected snapshot leaves the modal in place. Do not
        // raise an unrelated editor window just because it contains other tabs.
        if popping && (!modal_popout || self.editor_state.modal.is_none()) && self.editor_state.has_detached_tabs() {
            self.show_editor_window(cx);
        }
        if (promoting || docked) && self.editor_state.modal.is_none() {
            if let Some(id) = self.editor_state.active_tab_id.clone() {
                self.set_active_tab_id(format!("{EDITOR_TAB_ID_PREFIX}{id}"));
            }
        }
        if let Some(selection) = self.editor_state.last_file_opener_selection.take() {
            if let Some(req) = self.editor_open_request.take() {
                let app = selection.system_app.map(|app| app.path);
                if selection.remember_choice {
                    if let Some(rt) = self.settings_runtime.as_mut() {
                        let opener = app.as_deref().unwrap_or("builtin-editor");
                        if let Err(err) = rt.remember_file_opener(&selection.extension, opener) {
                            toast_error(err.to_string(), Some("SFTP".into()));
                        } else {
                            crate::chrome::settings::SettingsWindowView::refresh_file_associations(rt, cx);
                        }
                    }
                }
                if selection.opener_type == FileOpenerType::BuiltinEditor {
                    self.open_builtin_editor(req, cx);
                } else if let Some(app) = app {
                    self.launch_editor_app(req, app, cx);
                }
            }
        } else if self.editor_state.file_opener.is_none() {
            self.editor_open_request = None;
        }
        if self
            .editor_state
            .active_tab()
            .is_some_and(|t| t.loading && !self.editor_reads.contains_key(&t.id))
        {
            if let Some(id) = self.editor_state.active_tab_id.clone() {
                self.read_editor_tab(id, true, cx);
            }
        }
        self.flush_editor_actions(cx);
    }

    pub(super) fn flush_editor_actions(&mut self, cx: &mut Context<Self>) {
        self.editor_reads
            .retain(|id, _| self.editor_state.tabs.iter().any(|t| &t.id == id));
        for toast in self.editor_state.drain_toasts() {
            match toast {
                EditorToast::Saved => {
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    toast_success(messages.text("sftp.editor.saved"), Some("SFTP".into()));
                }
                EditorToast::Error { title, message } => {
                    toast_error(message, Some(title));
                }
                EditorToast::Warning { title, message } => {
                    crate::chrome::overlays::toast_warning(message, Some(title));
                }
            }
        }
        self.recover_closed_editor_focus();
        for ticket in self.editor_state.drain_save_tickets() {
            self.write_editor_ticket(ticket, cx);
        }
        if self.editor_close_owner.is_some() {
            self.advance_editor_owner_close(cx);
        }
        if self.closing_editor_window && !self.editor_state.detached_unsaved_prompt.is_open() {
            self.request_close_editor_window(cx);
        }
        self.advance_tab_close_batch(cx);
        self.finish_empty_editor_window(cx);
        crate::chrome::editor::release_closed_editor_surfaces(&self.editor_state, cx.entity_id(), cx);
        cx.notify();
    }

    fn finish_empty_editor_window(&mut self, cx: &mut Context<Self>) {
        if !self.editor_state.has_detached_tabs() {
            if let Some(handle) = self.editor_window.take() {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                });
            }
            if let Some(source) = self.source_waiting_for_editor_close.take() {
                cx.defer(move |cx| {
                    let _ = source.update(cx, |_, window, cx| {
                        if super::tray::should_close_shell(window, cx) {
                            window.remove_window();
                        }
                    });
                });
            }
        }
    }

    fn editor_owner_key(&self, owner_id: &str, expected_host: &str, original_key: &str) -> anyhow::Result<String> {
        let owner = [&self.sftp_state.left, &self.sftp_state.right]
            .into_iter()
            .flat_map(|pane| &pane.tabs)
            .find(|tab| tab.id == owner_id)
            .map(|tab| {
                (
                    tab.host_id.as_deref().unwrap_or(&tab.fs_key),
                    tab.fs_key.as_str(),
                )
            })
            .or_else(|| self.sidebar_files.editor_owner(owner_id, original_key));
        let Some((host_id, key)) = owner else {
            anyhow::bail!("SFTP connection is no longer available");
        };
        let suffix = format!("#sidebar={}", owner_id);
        let current_endpoint = key.strip_suffix(&suffix).unwrap_or(key);
        let original_endpoint = original_key.strip_suffix(&suffix).unwrap_or(original_key);
        if host_id != expected_host || current_endpoint != original_endpoint
            || !self.sidebar_files.retained_editor_channel_matches(owner_id, original_key, &self.sftp_controller)
        {
            anyhow::bail!("SFTP connection changed while editing — file not saved to prevent writing to wrong host");
        }
        Ok(key.to_owned())
    }

    fn editor_browse_source(&self, id: &str, key: &str) -> Option<(&Arc<SftpBrowseSource>, SftpEncoding)> {
        // A replacement sidebar listing can reuse the terminal ID with another
        // endpoint and filename encoding. Resolve both from the same owner.
        self.sidebar_files.retained_editor_source(id, key).or_else(|| {
            [&self.sftp_state.left, &self.sftp_state.right, &self.sftp_state.sidebar]
                .into_iter().flat_map(|pane| &pane.tabs)
                .find(|tab| tab.id == id && tab.fs_key == key)
                .and_then(|tab| tab.browse_source.as_ref().map(|source| (source, tab.encoding)))
        }).filter(|(source, _)| source.key == key && !source.lifetime.is_cancelled())
    }

    fn reconnect_editor_source(
        &self, ticket: &SaveTicket, key: &str, cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<tokio::task::JoinHandle<anyhow::Result<ReconnectedEditorFiles>>>> {
        if self.sftp_controller.session(key).is_ok() {
            return Ok(None);
        }
        let (source, encoding) = self.editor_browse_source(&ticket.sftp_tab_id, key)
            .ok_or_else(|| anyhow::anyhow!("Original SFTP connection settings are no longer available"))?;
        let owner_lifetime = source.lifetime.clone();
        let mut options = source.options.clone();
        options.encoding = crate::runtime::sftp_runtime::map_ui_encoding(encoding);
        let mut config = source.config.clone();
        let source = Arc::downgrade(source);
        self.apply_sftp_reconnect_verification(&mut config);
        let sessions = &self.workspace_controller.sessions;
        let reuse = if options.sudo || options.single_channel_ssh {
            None
        } else {
            sessions.reusable_sftp_connection(&ticket.host_id, &config, cx)
        };
        let route = self.connect_file_route(ticket.host_id.clone(),
            Ok(Some((config, reuse))), None, None, cx);
        let open = async move {
            let netcatty_transport::remote_desktop::DesktopRoute::Ssh(connection) = route.await? else {
                anyhow::bail!("No SSH connection available");
            };
            let fingerprint = connection.endpoint_fingerprint().to_owned();
            let (files, protocol) = netcatty_transport::sftp::open_sftp_or_scp(connection, options).await?;
            Ok(ReconnectedEditorFiles { source, files, fingerprint, protocol })
        };
        Ok(Some(TokioRuntime::handle(cx).spawn(async move {
            tokio::select! {
                biased;
                _ = owner_lifetime.cancelled() => anyhow::bail!("SFTP connection is no longer available"),
                files = open => files,
            }
        })))
    }

    fn write_editor_ticket(&mut self, ticket: SaveTicket, cx: &mut Context<Self>) {
        let reconnect = self
            .editor_owner_key(&ticket.sftp_tab_id, &ticket.host_id, &ticket.session_id)
            .and_then(|key| self.reconnect_editor_source(&ticket, &key, cx));
        let generation = ticket.generation;
        let tab_id = ticket.tab_id.clone();
        let original_key = ticket.session_id.clone();
        let endpoint = if ticket.is_modal {
            self.editor_state.modal.as_ref().and_then(|m| m.editor_endpoint.clone())
        } else {
            self.editor_state.tabs.iter().find(|tab| tab.id == tab_id)
                .and_then(|tab| tab.editor_endpoint.clone())
        };
        let is_modal = ticket.is_modal;
        let modal_instance = self.editor_state.modal.as_ref().map(|m| m.instance_id);
        let runtime = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let mut can_copy_remote = false;
            let written = async {
                let mut opened = match reconnect? {
                    Some(reconnect) => Some(reconnect.await??),
                    None => None,
                };
                // The user can change or close the owning tab while a reconnect asks for credentials.
                let checked = this.update(cx, |shell, cx| -> anyhow::Result<_> {
                    let key = shell.editor_owner_key(&ticket.sftp_tab_id, &ticket.host_id, &ticket.session_id)?;
                    let ctrl = shell.sftp_controller.clone();
                    let files = match ctrl.editor_session(&key, endpoint.as_deref()) {
                        Ok((files, _)) => files,
                        Err(error) => {
                            if ctrl.session(&key).is_ok() {
                                return Err(error.into());
                            }
                            if let Some(new) = &opened {
                                let original = shell.editor_browse_source(&ticket.sftp_tab_id, &key)
                                    .is_some_and(|(live, _)| new.source.ptr_eq(&Arc::downgrade(live)));
                                if !original || endpoint.as_ref().is_some_and(|fp| fp != &new.fingerprint) {
                                    anyhow::bail!("SFTP connection changed while editing");
                                }
                            }
                            let Some(new) = opened.take() else { return Err(error.into()) };
                            ctrl.register_ssh_filesystem(&key, new.fingerprint, new.files.clone(), new.protocol);
                            shell.sidebar_files.editor_reconnected(&ticket.sftp_tab_id, &key, &new.files);
                            new.files
                        }
                    };
                    can_copy_remote = key != crate::chrome::sftp::state::LOCAL_FS_KEY
                        && files.pipelined_writer().is_some();
                    let target = key.clone();
                    let write = TokioRuntime::handle(cx).spawn(async move {
                        failed_write::write_once(
                            &ctrl, &target, files,
                            &ticket.path,
                            &ticket.content,
                            &ticket.encoding,
                        ).await
                    });
                    Ok((key, write))
                });
                // The owner may close or reconnect itself while an authentication challenge is open.
                if let Some(unused) = opened {
                    let _ = runtime.spawn(async move { unused.files.close().await }).await;
                }
                let (key, write) = checked??;
                write.await??;
                // A successful write belongs only to the same still-mounted owner.
                this.update(cx, |shell, _| shell.editor_owner_key(
                    &ticket.sftp_tab_id, &ticket.host_id, &key,
                ))?
            }
            .await
            .map_err(|e| e.to_string());
            let _ = this.update(cx, |shell, cx| {
                if is_modal
                    && shell.editor_state.modal.as_ref().map(|m| m.instance_id) != modal_instance
                {
                    return;
                }
                if !is_modal && !shell.editor_state.tabs.iter().any(|t| t.id == tab_id) {
                    return;
                }
                if written.is_err() && !is_modal && shell.editor_state.pending_close_after_save.contains(&tab_id) {
                    if let Some(tab) = shell.editor_state.tabs.iter().find(|tab| tab.id == tab_id) {
                        if shell.editor_close_owner.as_ref().is_some_and(|pending| pending.owner_tab_id() == tab.sftp_tab_id) {
                            shell.editor_close_owner = None;
                        }
                        if tab.placement == crate::chrome::editor::EditorTabPlacement::Window {
                            shell.closing_editor_window = false;
                            shell.source_waiting_for_editor_close = None;
                        }
                    }
                }
                match (is_modal, written) {
                    (true, Ok(live_key)) => {
                        shell
                            .editor_state
                            .remap_editor_sessions(&original_key, &live_key, Some(&ticket.sftp_tab_id));
                        shell.editor_state.complete_modal_save_success(generation);
                    }
                    (true, Err(e)) => {
                        if let Some(modal) = shell.editor_state.modal.as_mut() {
                            modal.can_copy_remote = can_copy_remote;
                        }
                        shell.editor_state.complete_modal_save_error(generation, e);
                    }
                    (false, Ok(live_key)) => {
                        let previous = shell.editor_close_owner.as_ref()
                            .filter(|owner| owner.owner_tab_id() == ticket.sftp_tab_id)
                            .and_then(|_| shell.editor_state.active_detached_tab_id.clone());
                        shell.editor_state.complete_save_success(
                            &tab_id,
                            generation,
                            Some((original_key, live_key)),
                        );
                        shell.restore_detached_owner_focus(previous);
                    }
                    (false, Err(e)) => {
                        if let Some(tab) = shell.editor_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                            tab.can_copy_remote = can_copy_remote;
                        }
                        shell
                            .editor_state
                            .complete_save_error(&tab_id, generation, e);
                    }
                }
                shell.flush_editor_actions(cx);
            });
        })
        .detach();
    }


}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "editor_actions_tests.rs"]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "editor_find_resume_tests.rs"]
mod find_resume_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "editor_line_operations_tests.rs"]
mod line_operations_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "editor_format_tests.rs"]
mod format_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "editor_completion_tests.rs"]
mod completion_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod remote_origin_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod reconnect_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod shortcut_tests;
