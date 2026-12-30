use super::*;

// SftpSidePanel derives eligibility from the displayed connection. A picker
// target can differ from the terminal, including a synthetic local/serial ID.
pub(super) fn sidebar_follow_host_allowed(
    id: &str,
    host: Option<&netcatty_domain::models::Host>,
    wsl: bool,
) -> bool {
    wsl || (!id.starts_with("local-")
        && !id.starts_with("serial-")
        && !matches!(host.and_then(|h| h.protocol.as_ref()).map(|p| p.as_str()), Some("local" | "serial")))
}

impl NetcattyShell {
    /// Refresh only the preference. A live connection can have a different
    /// address or login from the saved host. A saved None resets to global.
    pub(super) fn sidebar_follow_enabled(
        &self,
        owner: &str,
        host_id: &str,
        pinned: Option<bool>,
    ) -> bool {
        let latest = self.vault_runtime.as_ref().and_then(|v| v.find_domain_host(host_id))
            .or_else(|| self.transient_hosts.get(owner).filter(|h| h.id == host_id));
        let preference = latest.map_or(pinned, |h| h.sftp_follow_terminal_cwd);
        let global = self.settings_runtime.as_ref()
            .is_some_and(|rt| rt.settings().sftp_follow_terminal_cwd);
        crate::chrome::sftp::follow_cwd::resolve_host_follow_terminal_cwd(preference, global)
    }

    pub(super) fn sidebar_terminal_controls(&self, cx: &App) -> (bool, Option<bool>) {
        let Some(id) = self.sidebar_files.active.as_deref() else {
            return (false, None);
        };
        let Some(tab) = self
            .sidebar_files
            .tabs
            .get(id)
            .filter(|tab| tab.attached)
        else {
            return (false, None);
        };
        let sessions = &self.workspace_controller.sessions;
        let Some((owner_tab, source)) = self.sidebar_terminal_source(cx) else {
            return (false, None);
        };
        let active = source == id
            && sessions.get_session(id).is_some_and(|session| {
                session.read(cx).display_status() == netcatty_terminal::SessionStatus::Connected
            });
        if !tab.accepts_terminal_cwd {
            return (active, None);
        }
        if tab.key == LOCAL_FS_KEY && tab.wsl.is_none() {
            return (active && sessions.local_shell_pid(id).is_some(), None);
        }
        let host = self.session_host(owner_tab, &tab.host_id);
        if !sidebar_follow_host_allowed(&tab.host_id, host.as_deref(), tab.wsl.is_some()) {
            return (active, None);
        }
        let enabled = self.sidebar_follow_enabled(owner_tab, &tab.host_id, tab.pinned_follow);
        (active, active.then_some(enabled))
    }

    pub(in crate::shell) fn ssh_accepts_directory_probe(&self, id: &str) -> bool {
        let sessions = &self.workspace_controller.sessions;
        sessions
            .session_launch_spec(id)
            .is_some_and(|spec| matches!(spec, TerminalLaunchSpec::Ssh(cfg) if !cfg.single_channel_ssh))
            && sessions
                .get_ssh_connection(id)
                .is_some_and(|connection| !connection.is_single_channel() && connection.allows_directory_probe())
    }

    pub(super) fn sidebar_follow_busy(&self, id: &str) -> bool {
        let Some(listing) = self.sidebar_files.tabs.get(id) else {
            return false;
        };
        self.editor_state
            .modal
            .as_ref()
            .is_some_and(|modal| modal.sftp_tab_id == id && modal.session_id == listing.key)
            || (self.editor_state.file_opener.is_some()
                && self
                    .editor_open_request
                    .as_ref()
                    .is_some_and(|req| req.owner_tab_id == id && req.fs_key == listing.key))
            || matches!(self.sftp_state.visible_modal(), Some(SftpModalState::Chmod { side: SftpPaneSide::Sidebar, tab_id, .. }) if tab_id == id)
            || self
                .sftp_controller
                .has_external_edit_for_session(&listing.key)
    }

    pub(super) fn toggle_sidebar_follow(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.sidebar_files.active.as_deref() != Some(id) {
            return;
        }
        let (_, Some(enabled)) = self.sidebar_terminal_controls(cx) else {
            return;
        };
        let host_id = self.sidebar_files.tabs.get(id).unwrap().host_id.clone();
        let saved = self
            .vault_runtime
            .as_ref()
            .is_some_and(|vault| vault.find_domain_host(&host_id).is_some());
        let result = if saved {
            self.vault_runtime
                .as_mut()
                .unwrap()
                .set_host_sftp_follow(&host_id, !enabled)
        } else if let Some(settings) = self.settings_runtime.as_mut() {
            settings
                .update_settings(|values| values.sftp_follow_terminal_cwd = !enabled)
                .map(|_| ())
        } else {
            return;
        };
        let tab = self.sidebar_files.tabs.get_mut(id).unwrap();
        if let Err(error) = result {
            tab.state.status_notice = Some(error.to_string());
            self.display_sidebar_file_state();
        } else {
            tab.follow_sync_generation = tab.follow_sync_generation.wrapping_add(1);
            tab.initial_follow_requested = false;
            tab.initial_follow_ready = false;
            tab.pending_follow_probe = None;
            tab.handled_follow = None;
            tab.blocked_follow = None;
            self.sync_sidebar_files(cx);
        }
        cx.notify();
    }

    // A file channel can outlive the shell that selected it. Check both
    // identity and observations, including commands that leave no live cwd.
    pub(super) fn sidebar_cwd_observation(
        &self,
        id: &str,
        cx: &App,
    ) -> Option<(gpui_kit::EntityId, u64)> {
        let session = self.workspace_controller.sessions.get_session(id)?;
        Some((session.entity_id(), session.read(cx).cwd_observation_revision()))
    }

    pub(super) fn probe_sidebar_terminal_directory(&mut self, id: &str, auto: bool, cx: &mut Context<Self>) {
        let (can_go, enabled) = self.sidebar_terminal_controls(cx);
        if self.sidebar_files.active.as_deref() != Some(id)
            || !can_go || (auto && enabled != Some(true)) {
            return;
        }
        let sessions = &self.workspace_controller.sessions;
        let Some(observation) = self.sidebar_cwd_observation(id, cx) else { return };
        let reported = sessions.get_session(id).and_then(|session| {
            session.read(cx).renderer_cwd_for_files().map(str::to_owned)
        });
        let allow_backend = self.sidebar_files.tabs.get(id).is_some_and(|tab| tab.accepts_terminal_cwd);
        let connection = if allow_backend && self.ssh_accepts_directory_probe(id) {
            sessions.get_ssh_connection(id)
        } else {
            None
        };
        let local_pid = if allow_backend { sessions.local_shell_pid(id) } else { None };
        let Some(tab) = self.sidebar_files.tabs.get_mut(id) else {
            return;
        };
        tab.initial_follow_requested = true;
        tab.follow_sync_generation = tab.follow_sync_generation.wrapping_add(1);
        let generation = tab.follow_sync_generation;
        let probe = uuid::Uuid::new_v4();
        tab.pending_follow_probe = Some(probe);
        let key = tab.key.clone();
        let id = id.to_owned();
        let runtime = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            for attempt in 1..=if auto { 3 } else { 1 } {
                let ssh = connection.clone();
                let origin = id.clone();
                let path = if reported.is_some() {
                    reported.clone()
                } else {
                    runtime
                    .spawn(async move {
                        if let Some(ssh) = ssh {
                            ssh.terminal_cwd_for_session(&origin).await
                        } else if let Some(pid) = local_pid {
                            netcatty_transport::local_pty::probe_local_cwd(pid).await
                        } else {
                            None
                        }
                    })
                    .await
                    .ok()
                    .flatten()
                };
                let retry = this
                    .update(cx, |shell, cx| {
                        let (can_go, follow) = shell.sidebar_terminal_controls(cx);
                        let eligible = can_go
                            && shell.sidebar_cwd_observation(&id, cx) == Some(observation)
                            && shell.sidebar_files.active.as_deref() == Some(&id)
                            && (!auto || (follow == Some(true) && !shell.sidebar_follow_busy(&id)));
                        let Some(tab) = shell.sidebar_files.tabs.get_mut(&id) else {
                            return false;
                        };
                        if tab.pending_follow_probe != Some(probe) {
                            return false;
                        }
                        if !eligible || tab.key != key || tab.follow_sync_generation != generation {
                            tab.pending_follow_probe = None;
                            cx.notify();
                            return false;
                        }
                        let Some(raw) = path.filter(|p| !p.trim().is_empty()) else {
                            if auto && attempt < 3 {
                                return true;
                            }
                            tab.pending_follow_probe = None;
                            return false;
                        };
                        tab.pending_follow_probe = None;
                        tab.initial_follow_ready = true;
                        use crate::chrome::sftp::follow_cwd::is_sftp_follow_target_path;
                        let path = tab.resolve_follow_path(&raw);
                        if !is_sftp_follow_target_path(&path) {
                            // A prompt shortcut without a known home is not a
                            // filesystem path. Do not retry it as a failed pwd.
                            if auto {
                                tab.handled_follow = Some(
                                    crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock {
                                        connection_id: key.clone(),
                                        terminal_cwd: raw,
                                    },
                                );
                            }
                            return false;
                        }
                        let remembered = if auto {
                            tab.follow_last_cwd.as_deref().map(|cwd| {
                                tab.resolve_follow_path(cwd)
                            }).unwrap_or_else(|| path.clone())
                        } else {
                            path.clone()
                        };
                        // Remember the old report before listing. If the user
                        // navigates or hides the pane during the read, that
                        // same report must not immediately reclaim the folder.
                        if auto {
                            tab.handled_follow = Some(
                                crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock {
                                    connection_id: key.clone(),
                                    terminal_cwd: remembered.clone(),
                                },
                            );
                        }
                        // Explicit Go also refreshes the current directory.
                        if !auto || path != tab.folder {
                            use super::transfers::FollowSource;
                            let source = if !auto {
                                FollowSource::Manual
                            } else if reported.is_some() {
                                FollowSource::Live
                            } else {
                                FollowSource::InitialProbe
                            };
                            shell.list_sidebar_directory_inner(
                                &id,
                                path,
                                Some((generation, key.clone(), remembered, source)),
                                cx,
                            );
                        }
                        cx.notify();
                        false
                    })
                    .unwrap_or(false);
                if !retry {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                // A click or pane change during the retry delay must not start another SSH request.
                let current = this
                    .update(cx, |s, cx| {
                        s.sidebar_cwd_observation(&id, cx) == Some(observation)
                            && s.sidebar_terminal_controls(cx).1 == Some(true)
                            && !s.sidebar_follow_busy(&id)
                            && s.sidebar_files.active.as_deref() == Some(&id)
                            && s.sidebar_files.tabs.get(&id).is_some_and(|tab| {
                                tab.pending_follow_probe == Some(probe)
                                    && tab.follow_sync_generation == generation
                            })
                    })
                    .unwrap_or(false);
                if !current {
                    let _ = this.update(cx, |shell, cx| {
                        if let Some(tab) = shell
                            .sidebar_files
                            .tabs
                            .get_mut(&id)
                            .filter(|t| t.pending_follow_probe == Some(probe))
                        {
                            tab.pending_follow_probe = None;
                            cx.notify();
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }
}
