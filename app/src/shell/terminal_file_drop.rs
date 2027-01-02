//! User-initiated external file drops into a terminal pane.
mod serial_picker;
use super::*;
use crate::chrome::i18n::Messages;
use crate::runtime::terminal_runtime::{LiveTerminalAdapter, upload};
use gpui_kit::PlatformInput;
use netcatty_domain::protocol::TerminalDropMode;
use netcatty_terminal::TerminalSessionEntity;
use netcatty_transport::{scp_protocol::FileProtocolPreference, sftp::SftpOpenOptions};
use std::path::PathBuf;
use std::rc::Rc;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

fn show_terminal_transfer(
    terminal: &Entity<TerminalSessionEntity>,
    mut progress: watch::Receiver<upload::Progress>,
    token: CancellationToken,
    downloading: bool,
    cx: &mut Context<NetcattyShell>,
) -> Rc<dyn Fn()> {
    let cancel: Rc<dyn Fn()> = Rc::new(move || token.cancel());
    terminal.update(cx, |session, cx| {
        session.file_upload = Some(netcatty_terminal::engine::FileUpload {
            downloading, name: String::new(), sent: 0, total: 0, position: 0, count: 0,
            bytes_per_second: 0, finalizing: false, cancel: cancel.clone(),
        });
        cx.notify();
    });
    let pane = terminal.downgrade();
    let active = cancel.clone();
    cx.spawn(async move |_, cx| {
        while progress.changed().await.is_ok() {
            let progress = progress.borrow_and_update().clone();
            if pane.update(cx, |session, cx| {
                if let Some(visible) = session.file_upload.as_mut()
                    .filter(|visible| Rc::ptr_eq(&visible.cancel, &active))
                {
                    visible.name = progress.name;
                    visible.sent = progress.done;
                    visible.total = progress.total;
                    visible.position = progress.position;
                    visible.count = progress.count;
                    visible.bytes_per_second = progress.bytes_per_second;
                    visible.finalizing = progress.finalizing;
                    cx.notify();
                }
            }).is_err() { break; }
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
        }
    }).detach();
    cancel
}

fn clear_terminal_transfer(
    terminal: &Entity<TerminalSessionEntity>,
    cancel: &Rc<dyn Fn()>,
    cx: &mut App,
) {
    terminal.update(cx, |session, cx| {
        if session.file_upload.as_ref().is_some_and(|visible| Rc::ptr_eq(&visible.cancel, cancel)) {
            session.file_upload = None;
            cx.notify();
        }
    });
}

fn clear_zmodem_overwrite(
    terminal: &Entity<TerminalSessionEntity>,
    active: Option<&std::rc::Weak<dyn Fn(netcatty_terminal::engine::ZmodemOverwriteAction, bool)>>,
    cx: &mut App,
) {
    terminal.update(cx, |session, cx| {
        let matches = match (session.zmodem_overwrite.as_ref(), active) {
            (Some(current), Some(expected)) => expected
                .upgrade()
                .is_some_and(|rc| Rc::ptr_eq(&current.respond, &rc)),
            _ => false,
        };
        if matches {
            session.zmodem_overwrite = None;
            cx.notify();
        }
    });
}

pub(super) fn track_external_drag_as_pointer_input(window: &mut Window) {
    window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
        if phase.capture() && event.dragging() {
            track_drag_pointer(event.clone(), window, cx);
        }
    });
    window.on_mouse_event(|event: &MouseUpEvent, phase, window, cx| {
        if phase.capture() && event.button == MouseButton::Left {
            track_drag_pointer(MouseMoveEvent {
                position: event.position,
                pressed_button: None,
                modifiers: event.modifiers,
            }, window, cx);
        }
    });
}

fn track_drag_pointer(event: MouseMoveEvent, window: &mut Window, cx: &mut App) {
    if cx.has_active_drag() && window.last_input_was_keyboard() {
        // GPUI translates file drops after updating input modality. Replay the pointer
        // position while the outer dispatch holds the mouse listeners.
        window.dispatch_event(PlatformInput::MouseMove(event), cx);
    }
}

fn report(key: &'static str, cx: &App) {
    let m = Messages::current(cx);
    toast_error(
        m.text(key),
        Some(m.text("terminal.dragDrop.errorTitle").into()),
    );
}

fn drop_error(message: &str, cx: &App) {
    let key = match message {
        "No files to upload" => "terminal.dragDrop.noFiles",
        "terminal.dragDrop.destinationUnknown" => "terminal.dragDrop.destinationUnknown",
        "terminal.dragDrop.needsSudoElevation" => "terminal.dragDrop.needsSudoElevation",
        "terminal.dragDrop.uploadCancelled" => "terminal.dragDrop.uploadCancelled",
        _ => "terminal.dragDrop.errorMessage",
    };
    report(key, cx);
}

fn is_protected_drop(path: &str, username: &str) -> bool {
    let username = username.trim();
    !username.is_empty()
        && username != "root"
        && path.starts_with('/')
        && path.split('/').find(|part| !part.is_empty()) == Some("root")
}

impl NetcattyShell {
    pub(super) fn terminal_picker_owner(&self, id: Option<&str>, cx: &App) -> Option<AnyWindowHandle> {
        id.and_then(|id| self.workspace_controller.workspace_for_session(id, cx))
            .and_then(|tab| self.terminal_popups.moved_tab_handle(tab))
            .or_else(|| cx.windows().into_iter().find(|window| window.window_id() == self.input_owner))
    }

    pub(super) fn select_zmodem_directory(
        &mut self,
        id: &str,
        attempt: std::sync::Weak<LiveTerminalAdapter>,
        job: upload::download::Download,
        cx: &mut Context<Self>,
    ) {
        let sessions = &self.workspace_controller.sessions;
        if !sessions.is_current_attempt(id, &attempt) {
            job.cancel.cancel();
            return;
        }
        let Some(terminal) = sessions.get_session(id) else {
            job.cancel.cancel();
            return;
        };
        let picker = serial_picker::choose(
            true, None, "Select download directory (ZMODEM)", self.terminal_picker_owner(Some(id), cx), cx,
        );
        let stop = job.cancel.clone();
        let cancel = show_terminal_transfer(&terminal, job.progress, job.cancel, true, cx);
        let id = id.to_owned();
        cx.spawn(async move |shell, cx| {
            let mut result = job.result;
            let result = tokio::select! {
                completed = &mut result => completed,
                picked = picker => {
                    let current = shell.update(cx, |shell, _| {
                        shell.workspace_controller.sessions.is_current_attempt(&id, &attempt)
                    }).unwrap_or(false);
                    let selected = if current { picked.ok().flatten() } else { None };
                    if selected.is_none() { stop.cancel(); }
                    let _ = job.selection.send(selected);
                    result.await
                }
            };
            let _ = shell.update(cx, |shell, cx| {
                clear_terminal_transfer(&terminal, &cancel, cx);
                if !shell.workspace_controller.sessions.is_current_attempt(&id, &attempt) {
                    return;
                }
                let title = Some("ZMODEM".into());
                match result {
                    Ok(Ok(files)) => {
                        let text = files.last().map_or_else(|| "Downloaded".to_owned(), |name| format!("Downloaded: {name}"));
                        toast_success(text, title)
                    }
                    Ok(Err(error)) => toast_error(error.to_string(), title),
                    Err(error) => toast_error(error.to_string(), title),
                };
            });
        }).detach();
    }

    pub(super) fn select_zmodem_upload_files(
        &mut self,
        id: &str,
        attempt: std::sync::Weak<LiveTerminalAdapter>,
        job: upload::RemoteUpload,
        cx: &mut Context<Self>,
    ) {
        let sessions = &self.workspace_controller.sessions;
        if !sessions.is_current_attempt(id, &attempt) {
            job.cancel.cancel();
            return;
        }
        let Some(terminal) = sessions.get_session(id) else {
            job.cancel.cancel();
            return;
        };
        let picker = serial_picker::choose_files(
            "Select files to upload (ZMODEM)",
            self.terminal_picker_owner(Some(id), cx),
            cx,
        );
        let stop = job.cancel.clone();
        let cancel = show_terminal_transfer(&terminal, job.progress, job.cancel, false, cx);

        let active_overwrite: Rc<
            std::cell::RefCell<
                Option<
                    std::rc::Weak<
                        dyn Fn(netcatty_terminal::engine::ZmodemOverwriteAction, bool),
                    >,
                >,
            >,
        > = Default::default();
        let overwrite_ref = Rc::clone(&active_overwrite);
        let mut overwrite_requests = job.overwrite_requests;
        let overwrite_terminal = terminal.clone();
        let overwrite_id = id.to_owned();
        let overwrite_attempt = attempt.clone();
        let overwrite_task = cx.spawn(async move |shell, cx| {
            while let Some(request) = overwrite_requests.recv().await {
                let filename = request.filename;
                let mut backend_tx = request.respond;
                let (ui_tx, ui_rx) =
                    tokio::sync::oneshot::channel::<upload::OverwriteDecision>();
                let responder = Rc::new(std::cell::RefCell::new(Some(ui_tx)));
                let respond: Rc<dyn Fn(netcatty_terminal::engine::ZmodemOverwriteAction, bool)> =
                    Rc::new(move |action, apply_to_rest| {
                        if let Some(tx) = responder.borrow_mut().take() {
                            let mapped = match action {
                                netcatty_terminal::engine::ZmodemOverwriteAction::Overwrite => {
                                    upload::OverwriteAction::Overwrite
                                }
                                netcatty_terminal::engine::ZmodemOverwriteAction::Skip => {
                                    upload::OverwriteAction::Skip
                                }
                                netcatty_terminal::engine::ZmodemOverwriteAction::Cancel => {
                                    upload::OverwriteAction::Cancel
                                }
                            };
                            let _ = tx.send(upload::OverwriteDecision {
                                action: mapped,
                                apply_to_rest,
                            });
                        }
                    });
                let updated = shell
                    .update(cx, |shell, cx| {
                        if !shell
                            .workspace_controller
                            .sessions
                            .is_current_attempt(&overwrite_id, &overwrite_attempt)
                        {
                            return false;
                        }
                        *overwrite_ref.borrow_mut() = Some(Rc::downgrade(&respond));
                        overwrite_terminal.update(cx, |session, cx| {
                            session.zmodem_overwrite =
                                Some(netcatty_terminal::engine::ZmodemOverwritePrompt {
                                    filename,
                                    respond: respond.clone(),
                                });
                            cx.notify();
                        });
                        true
                    })
                    .unwrap_or(false);
                if !updated {
                    break;
                }
                let respond_weak = Rc::downgrade(&respond);
                drop(respond);
                tokio::select! {
                    decision = ui_rx => {
                        if let Ok(decision) = decision {
                            let _ = backend_tx.send(decision);
                        }
                    }
                    _ = backend_tx.closed() => {
                        let _ = shell.update(cx, |_, cx| {
                            clear_zmodem_overwrite(&overwrite_terminal, Some(&respond_weak), cx);
                        });
                    }
                }
                *overwrite_ref.borrow_mut() = None;
            }
        });

        let id = id.to_owned();
        cx.spawn(async move |shell, cx| {
            let _overwrite = overwrite_task;
            let mut result = job.result;
            let mut picker_error: Option<anyhow::Error> = None;
            let result = tokio::select! {
                completed = &mut result => completed,
                picked = picker => {
                    let current = shell.update(cx, |shell, _| {
                        shell.workspace_controller.sessions.is_current_attempt(&id, &attempt)
                    }).unwrap_or(false);
                    let selected = if current {
                        match picked {
                            Ok(paths) => paths.filter(|paths| !paths.is_empty()),
                            Err(err) => {
                                picker_error = Some(err);
                                None
                            }
                        }
                    } else {
                        None
                    };
                    let cancelled = selected.is_none();
                    let _ = job.selection.send(selected);
                    if cancelled {
                        stop.cancel();
                    }
                    result.await
                }
            };
            let _ = shell.update(cx, |shell, cx| {
                clear_terminal_transfer(&terminal, &cancel, cx);
                clear_zmodem_overwrite(&terminal, active_overwrite.borrow().as_ref(), cx);
                if !shell.workspace_controller.sessions.is_current_attempt(&id, &attempt) {
                    return;
                }
                let title = Some("ZMODEM".into());
                if let Some(error) = picker_error {
                    toast_error(error.to_string(), title);
                    return;
                }
                match result {
                    Ok(Ok(upload::UploadOutcome::Complete(files))) => {
                        let text = files
                            .last()
                            .map_or_else(|| "Uploaded".to_owned(), |name| format!("Uploaded: {name}"));
                        toast_success(text, title);
                    }
                    Ok(Ok(upload::UploadOutcome::Cancelled)) => {
                        toast_error("Transfer cancelled", title);
                    }
                    Ok(Err(error)) => {
                        toast_error(error.to_string(), title);
                    }
                    Err(error) => {
                        toast_error(error.to_string(), title);
                    }
                }
            });
        })
        .detach();
    }

    #[cfg(all(target_os = "macos", feature = "ui-tests"))]
    pub(super) fn probe_serial_picker(&self, root: PathBuf, cx: &mut Context<Self>) {
        let picker = self.serial_picker(false, None, cx);
        cx.spawn(async move |_, _| {
            let result = match picker.await {
                Ok(Some(path)) => path.to_string_lossy().into_owned(),
                Ok(None) => "cancelled".into(),
                Err(error) => error.to_string(),
            };
            let _ = std::fs::write(root.join("serial-picker-receipt"), result);
        })
        .detach();
    }

    fn serial_picker(
        &self,
        receiving: bool,
        id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> futures::future::LocalBoxFuture<'static, anyhow::Result<Option<PathBuf>>> {
        let label = if receiving {
            "terminal.ymodem.selectReceiveDirectory"
        } else {
            "terminal.ymodem.selectFile"
        };
        let remembered = self
            .settings_runtime
            .as_ref()
            .and_then(|settings| settings.local_ui::<PathBuf>(serial_picker::SEND_DIRECTORY));
        serial_picker::choose(receiving, remembered, Messages::current(cx).text(label), self.terminal_picker_owner(id, cx), cx)
    }

    pub(super) fn select_serial_file(&mut self, id: &str, receiving: bool, cx: &mut Context<Self>) {
        use crate::runtime::terminal_runtime::upload::ymodem::Selection;
        let sessions = &self.workspace_controller.sessions;
        let Some(terminal) = sessions.get_session(id) else {
            return;
        };
        let state = terminal.read(cx);
        if state.protocol != "serial" || state.status != netcatty_terminal::SessionStatus::Connected
        {
            return;
        }
        let Some(origin) = sessions.get_script_output_buffer(id) else {
            return;
        };
        let id = id.to_owned();
        let messages = Messages::current(cx);
        let selected = self.serial_picker(receiving, Some(&id), cx);
        cx.spawn(async move |shell, cx| {
            let path = match selected.await {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(e) => {
                    toast_error(e.to_string(), None);
                    return;
                }
            };
            let file_name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let job = shell.update(cx, |s, cx| {
                if !receiving {
                    if let (Some(settings), Some(parent)) =
                        (s.settings_runtime.as_mut(), path.parent())
                    {
                        if parent.is_absolute() {
                            if let Err(error) = settings.update_local_ui::<PathBuf>(
                                serial_picker::SEND_DIRECTORY,
                                |value| *value = parent.to_path_buf(),
                            ) {
                                toast_error(error.to_string(), None);
                            }
                        }
                    }
                }
                let sessions = &s.workspace_controller.sessions;
                if !sessions
                    .get_script_output_buffer(&id)
                    .is_some_and(|live| Arc::ptr_eq(&live, &origin))
                    || !sessions.get_session(&id).is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
                {
                    return None;
                }
                let selection = if receiving {
                    Selection::Receive(path)
                } else {
                    Selection::Send(path)
                };
                match sessions.manual_serial_transfer(&id, selection) {
                    Ok(job) => {
                        let info = if receiving {
                            messages.text("terminal.ymodem.receiveStarted").to_owned()
                        } else {
                            messages.format("terminal.ymodem.started", &[("fileName", &file_name)])
                        };
                        toast_info(info, None);
                        Some(job)
                    }
                    Err(e) => {
                        toast_error(e.to_string(), None);
                        None
                    }
                }
            });
            let Ok(Some(job)) = job else {
                return;
            };
            match job.await {
                Ok(Ok(names)) => {
                    let text = if names.is_empty() {
                        messages.text("terminal.ymodem.receiveEmpty").to_owned()
                    } else if receiving && names.len() > 1 {
                        messages.format(
                            "terminal.ymodem.receiveCompleteMultiple",
                            &[("count", &names.len().to_string())],
                        )
                    } else {
                        messages.format(
                            if receiving {
                                "terminal.ymodem.receiveComplete"
                            } else {
                                "terminal.ymodem.complete"
                            },
                            &[("fileName", &names[0])],
                        )
                    };
                    toast_success(text, None);
                }
                Ok(Err(e)) => {
                    let detail = if receiving {
                        messages.text("terminal.ymodem.receiveFailed").to_owned()
                    } else {
                        e.to_string()
                    };
                    toast_error(detail, None);
                }
                Err(e) => {
                    toast_error(e.to_string(), None);
                }
            }
        })
        .detach();
    }

    pub(super) fn receive_terminal_files(
        &mut self,
        id: &str,
        paths: &[PathBuf],
        error: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.route_terminal_files(id, paths, error, false, window, cx);
    }

    fn route_terminal_files(
        &mut self,
        id: &str,
        paths: &[PathBuf],
        error: Option<&'static str>,
        force_sftp: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = error {
            return report(key, cx);
        }
        let Some(terminal) = self.workspace_controller.sessions.get_session(id) else {
            return report("terminal.dragDrop.notConnected", cx);
        };
        let Some(attempt) = self
            .workspace_controller
            .sessions
            .get_script_output_buffer(id)
        else {
            return report("terminal.dragDrop.uploadCancelled", cx);
        };
        let session = terminal.read(cx);
        let policy = session.file_drop_policy;
        let sftp_fallback = policy.zmodem_sftp_fallback;
        if !force_sftp
            && policy.mode == TerminalDropMode::Zmodem
            && !(sftp_fallback && paths.iter().any(|p| p.is_dir()))
        {
            if session.file_upload.is_some()
                || session.active_prompt.is_some()
                || session.is_awaiting_user_input
                || session.compose.pending_shell_input != 0
            {
                return report("terminal.dragDrop.errorMessage", cx);
            }
            let raw = self.workspace_controller.sessions.start_file_upload(
                id,
                paths.to_vec(),
                sftp_fallback,
            );
            let raw = match raw {
                Ok(started) => started,
                Err(e) => {
                    drop_error(&e.to_string(), cx);
                    return;
                }
            };
            // A drop need not be preceded by a click. Bind focus once, at the
            // gesture, never when a delayed fallback or its answer arrives.
            if sftp_fallback {
                if let Some(workspace) = self.workspace_controller.get_workspace(&self.active_tab_id)
                    .filter(|ws| ws.read(cx).panes.contains_key(id))
                {
                    workspace.update(cx, |ws, cx| ws.set_focused(id.to_owned(), cx));
                }
            }
            let cancel = show_terminal_transfer(&terminal, raw.progress, raw.cancel, false, cx);
            let id = id.to_owned();
            let paths = paths.to_vec();
            cx.spawn_in(window, async move |weak, cx| {
                let result = raw.result.await;
                let _ = weak.update_in(cx, |s, w, cx| {
                    clear_terminal_transfer(&terminal, &cancel, cx);
                    if !s
                        .workspace_controller
                        .sessions
                        .get_script_output_buffer(&id)
                        .is_some_and(|active| Arc::ptr_eq(&active, &attempt))
                    {
                        return;
                    }
                    use crate::runtime::terminal_runtime::upload::Outcome;
                    match result {
                        Ok(Ok(Outcome::Missing)) if sftp_fallback => {
                            s.route_terminal_files(&id, &paths, None, true, w, cx)
                        }
                        Ok(Err(e)) => drop_error(&e.to_string(), cx),
                        Err(e) => drop_error(&e.to_string(), cx),
                        _ => {}
                    }
                });
            })
            .detach();
            return;
        }
        let Some(owner_tab) = self.workspace_controller.workspace_for_session(id, cx).map(str::to_owned) else {
            return report("terminal.dragDrop.uploadCancelled", cx);
        };
        let Some(host) = session
            .host_id
            .as_deref()
            .and_then(|hid| self.resolved_session_host(&owner_tab, hid))
        else {
            return report("terminal.dragDrop.uploadCancelled", cx);
        };
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let ssh = self.workspace_controller.sessions.get_ssh_connection(id);
        if policy.uses_source_ssh && ssh.is_none() {
            return report("terminal.dragDrop.uploadCancelled", cx);
        }
        if !matches!(session.protocol.as_str(), "ssh" | "mosh" | "et") {
            return report("terminal.dragDrop.errorMessage", cx);
        }
        let Some(roots) = paths
            .iter()
            .map(|p| p.to_str().filter(|_| p.is_absolute()).map(str::to_owned))
            .collect::<Option<Vec<_>>>()
        else {
            return report("terminal.dragDrop.noFiles", cx);
        };
        let mut seen = std::collections::HashSet::new();
        let paths = roots
            .into_iter()
            .filter(|p| seen.insert(p.clone()))
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return;
        }
        let valid_cwd = |path: &&str| path.starts_with('/') && !path.chars().any(char::is_control);
        // A roaming session's bootstrap connection does not own its interactive shell.
        let probe_directory = session.protocol == "ssh" && !session.is_network_device;
        let reported_cwd = session.renderer_cwd_for_files().filter(valid_cwd).map(str::to_owned);
        let user = ssh
            .as_ref()
            .map(|conn| conn.peer_endpoint().2.to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                if session.auth_username.is_empty() {
                    host.username.clone()
                } else {
                    session.auth_username.clone()
                }
            });
        let elevated_default = host.sftp_sudo.unwrap_or(false);
        let protocol = Self::sftp_file_protocol(Some(&host));
        let scp = protocol == FileProtocolPreference::Scp;
        let single_channel_ssh = self.workspace_controller.sessions.session_launch_spec(id)
            .and_then(TerminalLaunchSpec::ssh_config)
            .is_some_and(|config| config.single_channel_ssh);
        // Resolve the saved credential on the UI thread only when the destination requires sudo.
        let (need_secret, requested) = tokio::sync::oneshot::channel::<()>();
        let (secret_ready, secret) = tokio::sync::oneshot::channel();
        let credentials_tab = owner_tab;
        let credentials_host = host.id.clone();
        cx.spawn(async move |weak, cx| {
            if requested.await.is_ok() {
                let value = weak
                    .update(cx, |shell, _| {
                        shell.quick_session_password(&credentials_tab, &credentials_host)
                    })
                    .ok()
                    .flatten()
                    .filter(|value| !value.is_empty())
                    .map(zeroize::Zeroizing::new);
                let _ = secret_ready.send(value);
            }
        })
        .detach();
        let sid = id.to_owned();
        let probe_id = sid.clone();
        let connection = ssh.as_ref().map(Arc::downgrade);
        let endpoint = ssh.as_ref().map(|conn| {
            let (host, port, user) = conn.peer_endpoint();
            (host.to_owned(), port, user.to_owned())
        }).or_else(|| {
            let spec = self.workspace_controller.sessions.session_launch_spec(id)?;
            if let Some(config) = spec.ssh_config() {
                return Some((config.hostname.clone(), config.port, config.username.clone()));
            }
            let target = spec.network_target()?;
            Some((target.hostname, target.port?, target.username))
        });
        let job = TokioRuntime::handle(cx).spawn(async move {
            // OSC 7 can be forwarded by a nested SSH client. Only a fresh foreground
            // shell lookup on this connection can establish a direct destination.
            let from_pty = if let Some(conn) = ssh.as_ref().filter(|conn| {
                probe_directory && conn.allows_directory_probe() && !conn.is_single_channel()
                    && (force_sftp || reported_cwd.is_none())
            }) {
                conn.terminal_drop_target(&probe_id).await
            } else {
                None
            };
            let confirm = force_sftp && !from_pty.as_ref().is_some_and(|(cwd, direct)| {
                *direct && reported_cwd.as_ref().is_none_or(|reported| reported == cwd)
            });
            // Compose and previous probes can describe a different foreground
            // shell. A drop needs a live shell report or this request's probe.
            let path = reported_cwd
                .or_else(|| from_pty.map(|(cwd, _)| cwd).filter(|path| valid_cwd(&path.as_str())))
                .ok_or_else(|| anyhow::anyhow!("terminal.dragDrop.destinationUnknown"))?;
            let protected = is_protected_drop(&path, &user);
            let sudo_password = if elevated_default || (protected && !scp) {
                let _ = need_secret.send(());
                secret.await.ok().flatten()
            } else {
                None
            };
            if protected && !elevated_default && (scp || sudo_password.is_none()) {
                anyhow::bail!("terminal.dragDrop.needsSudoElevation");
            }
            let options = SftpOpenOptions {
                protocol,
                sudo: elevated_default || protected,
                sudo_password,
                single_channel_ssh,
                ..SftpOpenOptions::default()
            };
            Ok::<_, anyhow::Error>((path, options, confirm))
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let (dir, options, confirm) = match result {
                Ok(value) => value,
                Err(e) => {
                    let _ = weak.update_in(cx, |_, _, cx| drop_error(&e.to_string(), cx));
                    return;
                }
            };
            if confirm {
                use gpui_kit::{PromptButton, PromptLevel};
                let Ok(Some(answer)) = weak.update_in(cx, |s, window, cx| {
                    let (host, port, user) = endpoint?;
                    if s.app_locked || s.sidebar_terminal_id(cx).as_deref() != Some(&sid)
                        || !s.workspace_controller.sessions.get_script_output_buffer(&sid)
                            .is_some_and(|live| Arc::ptr_eq(&live, &attempt))
                    {
                        return None;
                    }
                    let protocol = match options.protocol {
                        FileProtocolPreference::Auto => "SFTP/SCP",
                        FileProtocolPreference::Sftp => "SFTP",
                        FileProtocolPreference::Scp => "SCP",
                    };
                    let host = if host.contains(':') { format!("[{host}]") } else { host };
                    let detail = format!("{protocol}: {user}@{host}:{port}\n{dir}");
                    let labels = Messages::current(cx);
                    Some(window.prompt(PromptLevel::Warning,
                        labels.text("terminal.dragDrop.confirmFallback"), Some(&detail), &[
                            PromptButton::cancel(labels.text("common.cancel")),
                            PromptButton::ok(labels.text("sftp.upload")),
                        ], cx))
                }) else { return };
                if !matches!(answer.await, Ok(1)) { return; }
            }
            let _ = weak.update_in(cx, |s, _, cx| {
                let live = s
                    .workspace_controller
                    .sessions
                    .get_script_output_buffer(&sid);
                if !live.is_some_and(|live| Arc::ptr_eq(&live, &attempt))
                    || terminal.read(cx).status != netcatty_terminal::SessionStatus::Connected
                    || (confirm && (s.app_locked || s.sidebar_terminal_id(cx).as_deref() != Some(&sid)))
                {
                    return report("terminal.dragDrop.uploadCancelled", cx);
                }
                if !s.queue_terminal_drop(&sid, &entry, &attempt, connection, dir, paths, options, confirm, cx) {
                    report("terminal.dragDrop.uploadCancelled", cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
#[path = "terminal_file_drop_tests.rs"]
mod zmodem_upload_tests;
