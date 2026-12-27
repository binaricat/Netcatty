//! Toolbar location uses the confirmed breadcrumb, never the editable draft
//! or a pending request. Availability is separate from silent CWD probing.
use super::*;

fn eligible_path(path: &str) -> bool {
    let trimmed = path.trim();
    (trimmed.starts_with('/') || trimmed == "~" || trimmed.starts_with("~/"))
        && !crate::chrome::sftp::transfer_center::has_unsafe_terminal_control_chars(path)
}

impl NetcattyShell {
    pub(super) fn sidebar_location(&self, cx: &App) -> Option<(&str, &str)> {
        let id = self.sidebar_terminal_path_owner(cx)?;
        let path = self.sftp_state.sidebar.active_tab()?.toolbar_display_path();
        let terminal = self.workspace_controller.sessions.get_session(id)?;
        if terminal.read(cx).local_shell_uses_windows_commands() {
            return None;
        }
        eligible_path(path).then_some((id, path))
    }

    /// Recheck the live terminal when a deferred path write runs. A pane can
    /// be retargeted before its cached sidebar endpoint has been refreshed.
    pub(super) fn sidebar_terminal_path_owner(&self, cx: &App) -> Option<&str> {
        let id = self.sidebar_files.active.as_deref()?;
        let listing = self.sidebar_files.tabs.get(id)?;
        let tab = self.sftp_state.sidebar.active_tab()?;
        if self.app_locked
            || tab.id != id
            || listing.key != tab.fs_key
            || !listing.attached
            || !listing.has_current_channel(&self.sftp_controller)
            || !listing.same_terminal_host
            || !listing.allow_terminal_paths
            || self.sidebar_terminal_id(cx).as_deref() != Some(id)
        {
            return None;
        }
        let sessions = &self.workspace_controller.sessions;
        let terminal = sessions.get_session(id)?;
        let session = terminal.read(cx);
        if session.display_status() != netcatty_terminal::SessionStatus::Connected
            || session.is_network_device
            || !Weak::ptr_eq(
                &listing.attempt,
                &Arc::downgrade(&sessions.get_script_output_buffer(id)?),
            )
        {
            return None;
        }
        let spec = sessions.session_launch_spec(id)?;
        match spec {
            TerminalLaunchSpec::Local(_) => {
                if !tab.is_local {
                    return None;
                }
            }
            TerminalLaunchSpec::Ssh(_)
            | TerminalLaunchSpec::Mosh(_)
            | TerminalLaunchSpec::EternalTerminal(_) => {
                if tab.is_local
                    || listing.host_id.is_empty()
                    || session.host_id.as_deref() != Some(listing.host_id.as_str())
                    || tab.host_id.as_deref() != Some(listing.host_id.as_str())
                {
                    return None;
                }
                let target = &listing.selected_endpoint.target;
                let (host, user, port) = if let Some(ssh) = spec.ssh_config() {
                    (&ssh.hostname, &ssh.username, ssh.port)
                } else {
                    match spec {
                        TerminalLaunchSpec::Mosh(cfg) => (&cfg.hostname, &cfg.username, cfg.port),
                        TerminalLaunchSpec::EternalTerminal(cfg) => {
                            (&cfg.hostname, &cfg.username, cfg.ssh_port.unwrap_or(22))
                        }
                        _ => return None,
                    }
                };
                fn username(name: &str) -> &str {
                    if name.is_empty() {
                        "root"
                    } else {
                        name
                    }
                }
                if !target.hostname.is_empty()
                    && (host != &target.hostname
                        || username(user) != username(&target.username)
                        || port != target.port.unwrap_or(22))
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn sidebar_location_disallows_relative_paths_and_control_bytes() {
        for path in ["/", "~/a b", "~", "/tmp/目录 ' $HOME "] {
            assert!(eligible_path(path));
        }
        for path in [
            "", "  ", "relative", "C:/work", "/a\rb", "/a\tb", "/a\nb", "/a\x1bb",
        ] {
            assert!(!eligible_path(path));
        }
        for byte in (0u8..=31).chain([127]) {
            assert!(!eligible_path(&format!("/home/a{}b", char::from(byte))));
        }
    }
}
