//! Hand off only embedded JumpServer RDP sessions. Never open a path supplied by a link.
use super::*;
use netcatty_domain::deep_link::JmsDeepLinkTarget;

impl SystemDesktopClients {
    pub(in crate::shell) fn should_open_jms(
        &self,
        mode: Option<&str>,
        target: &JmsDeepLinkTarget,
    ) -> bool {
        mode == Some("system")
            && target.protocol == "rdp"
            && target
                .raw_rdp_file_content
                .as_deref()
                .is_some_and(|raw| !raw.trim().is_empty())
    }
}

// A deep link is untrusted even when the user has enabled the handler. Build one
// canonical destination with display, audio/clipboard, load-balancing, and
// RemoteApp launch properties, excluding raw password properties, gateways,
// local device redirection, alternate shell commands, and certificate/security
// overrides.
fn handoff(
    target: JmsDeepLinkTarget,
    root: &Path,
    opener: &Opener,
    stop: CancellationToken,
) -> anyhow::Result<tempfile::TempDir> {
    let host = &target.hostname;
    let valid_host = host.parse::<std::net::IpAddr>().is_ok()
        || (!host.is_empty()
            && host.len() <= 253
            && !host.starts_with(['-', '.'])
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)));
    let config = target.rdp_config.unwrap_or_default();
    anyhow::ensure!(
        valid_host
            && target.port != 0
            && !stop.is_cancelled()
            && !target.password.contains('\0')
            && [
                Some(target.username.as_str()),
                target.domain.as_deref(),
                config.load_balance_info.as_deref(),
                config.remote_application_program.as_deref(),
                config.remote_application_cmdline.as_deref(),
                config.remote_application_name.as_deref(),
                config.remote_application_file.as_deref(),
                config.remote_application_icon.as_deref(),
                Some(host)
            ]
            .into_iter()
            .flatten()
            .all(|s| !s.chars().any(char::is_control)
                && (target.password.is_empty() || !s.contains(&target.password))),
        "Invalid JumpServer RDP parameters"
    );
    let endpoint = DesktopEndpoint {
        host: target.hostname,
        port: target.port,
        username: target.username,
        domain: target.domain,
        // Tests use only the injected opener, including on Windows.
        password: (!cfg!(test) && !target.password.is_empty()).then_some(target.password),
        tunnel: false,
    };
    let settings = RdpConfig {
        width: config.width,
        height: config.height,
        color_depth: config.color_depth,
        resolution_mode: config.resolution_mode,
        clipboard_sync: config.clipboard_sync,
        audio_enabled: config.audio_enabled,
        load_balance_info: config.load_balance_info,
        remote_application_mode: config.remote_application_mode,
        remote_application_program: config.remote_application_program,
        remote_application_cmdline: config.remote_application_cmdline,
        remote_application_name: config.remote_application_name,
        remote_application_file: config.remote_application_file,
        remote_application_icon: config.remote_application_icon,
        remote_application_expand_cmdline: config.remote_application_expand_cmdline,
        remote_application_expand_working_dir: config.remote_application_expand_working_dir,
        disable_remote_app_caps_check: config.disable_remote_app_caps_check,
        ..Default::default()
    };
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let dir = builder.prefix("jms-").tempdir_in(root)?;
    launch(
        &endpoint,
        Some(&settings),
        "jumpserver",
        dir.path(),
        opener,
        stop,
    )?;
    Ok(dir)
}

impl NetcattyShell {
    pub(in crate::shell) fn launch_jms_system_rdp(
        &self,
        target: JmsDeepLinkTarget,
        cx: &mut Context<Self>,
    ) {
        let opener = self.system_desktop.opener.clone();
        let stop = self.system_desktop.closing.child_token();
        #[cfg(test)]
        let root = self.system_desktop.temp_dir.clone();
        let task = TokioRuntime::handle(cx).spawn_blocking(move || {
            #[cfg(not(test))]
            let root = netcatty_transport::local_pty::safe_netcatty_temp_dir()?;
            let cleanup = stop.clone().drop_guard();
            let dir = handoff(target, &root, &opener, stop.clone())?;
            cleanup.disarm();
            // OS file associations may return before the client reads the file.
            tokio::spawn(async move {
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(120)) => {},
                    _ = stop.cancelled() => {},
                }
                drop(dir);
            });
            Ok::<(), anyhow::Error>(())
        });
        cx.spawn(async move |_, cx| {
            if !matches!(task.await, Ok(Ok(()))) {
                // Opener errors can include paths or link data.
                let _ = cx.update(|_| {
                    toast_error("Failed to launch system RDP client".to_string(), None)
                });
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
