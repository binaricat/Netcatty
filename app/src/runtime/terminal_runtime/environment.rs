use super::TerminalLaunchSpec;
use crate::runtime::settings_runtime::SettingsRuntime;
use netcatty_transport::types::{HostKeyPolicy, SshConnectConfig};
use std::path::Path;

pub(crate) const TERMINAL_TYPES: &[&str] = &["xterm-256color", "xterm-16color", "xterm"];

pub(crate) fn terminal_type(value: &str) -> &'static str {
    TERMINAL_TYPES
        .iter()
        .copied()
        .find(|&name| name == value)
        .unwrap_or(TERMINAL_TYPES[0])
}

/// Apply `terminal_settings.verify_host_keys` recursively across the target SSH
/// config and every jump-host hop (`11b2-079`).
pub(crate) fn apply_verify_host_keys(config: &mut SshConnectConfig, verify_host_keys: bool) {
    if !verify_host_keys {
        config.host_key_policy = HostKeyPolicy::AcceptAll;
    }
    for hop in &mut config.jump_chain {
        apply_verify_host_keys(hop, verify_host_keys);
    }
}

/// Prepare a fresh connection attempt from the original host specification so a
/// reconnect sees the current profile's setting, while live sessions retain theirs.
pub(super) fn launch(spec: &TerminalLaunchSpec, profile: Option<&Path>) -> TerminalLaunchSpec {
    let mut spec = spec.clone();
    if let TerminalLaunchSpec::Local(config) = &mut spec {
        // terminalBridge fixes local PTY capabilities after merging the session environment.
        config.term = "xterm-256color".into();
        return spec;
    }
    if !matches!(
        spec,
        TerminalLaunchSpec::Ssh(_)
            | TerminalLaunchSpec::Mosh(_)
            | TerminalLaunchSpec::EternalTerminal(_)
    ) {
        return spec;
    }
    let Some(settings) = profile.and_then(|p| SettingsRuntime::open_in_dir(p.to_owned()).ok())
    else {
        return spec;
    };
    let terminal_settings = &settings.settings().terminal_settings;
    let verify_host_keys = terminal_settings.verify_host_keys;
    let term = terminal_type(&terminal_settings.terminal_emulation_type);
    match &mut spec {
        TerminalLaunchSpec::Ssh(config) => {
            apply_verify_host_keys(config, verify_host_keys);
            // sshBridge uses a fixed PTY type and sends TERM in a separate env request.
            config.term = "xterm-256color".into();
            if config.single_channel_ssh {
                config.env.clear();
                return spec;
            }
            let mut environment = vec![
                ("COLORTERM".to_string(), "truecolor".to_string()),
                ("TERM".to_string(), term.to_string()),
            ];
            for (k, v) in config.env.drain(..).filter(|(k, _)| !k.is_empty()) {
                if let Some((_, old)) = environment.iter_mut().find(|(key, _)| *key == k) {
                    *old = v;
                } else {
                    environment.push((k, v));
                }
            }
            config.env = environment;
        }
        TerminalLaunchSpec::Mosh(config) => {
            if let Some(ssh) = config.ssh.as_deref_mut() {
                apply_verify_host_keys(ssh, verify_host_keys);
            }
        }
        TerminalLaunchSpec::EternalTerminal(config) => {
            if let Some(ssh) = config.ssh.as_deref_mut() {
                apply_verify_host_keys(ssh, verify_host_keys);
            }
        }
        _ => {}
    }
    spec
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::SshConnectConfig;

    #[test]
    fn ssh_channel_environment_preserves_host_precedence_and_fixed_pty_type() {
        let root = tempfile::tempdir().unwrap();
        let mut store = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
        store
            .update_settings(|s| s.terminal_settings.terminal_emulation_type = "xterm".into())
            .unwrap();
        let mut raw = SshConnectConfig::default();
        let configured = |raw: SshConnectConfig| {
            let TerminalLaunchSpec::Ssh(config) =
                launch(&TerminalLaunchSpec::Ssh(raw), Some(root.path()))
            else {
                unreachable!()
            };
            assert_eq!(config.term, "xterm-256color");
            config.env
        };
        assert_eq!(
            configured(raw.clone()),
            vec![
                ("COLORTERM".into(), "truecolor".into()),
                ("TERM".into(), "xterm".into())
            ]
        );
        raw.env = [
            ("TERM", "old"),
            ("COLORTERM", "custom-color"),
            ("", "discarded"),
            ("TERM", "host-term"),
            ("EMPTY", ""),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .to_vec();
        assert_eq!(
            configured(raw.clone()),
            vec![
                ("COLORTERM".into(), "custom-color".into()),
                ("TERM".into(), "host-term".into()),
                ("EMPTY".into(), String::new())
            ]
        );
        raw.single_channel_ssh = true;
        assert!(configured(raw).is_empty());
    }

    #[test]
    fn verify_host_keys_disabled_sets_accept_all_across_hops_and_roaming_transports() {
        let root = tempfile::tempdir().unwrap();
        let mut store = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
        store
            .update_settings(|s| s.terminal_settings.verify_host_keys = false)
            .unwrap();

        let mut cfg = SshConnectConfig::default();
        cfg.jump_chain.push(SshConnectConfig::default());
        let TerminalLaunchSpec::Ssh(launched) =
            launch(&TerminalLaunchSpec::Ssh(cfg.clone()), Some(root.path()))
        else {
            unreachable!()
        };
        assert_eq!(launched.host_key_policy, HostKeyPolicy::AcceptAll);
        assert_eq!(
            launched.jump_chain[0].host_key_policy,
            HostKeyPolicy::AcceptAll
        );

        let mosh_spec = TerminalLaunchSpec::Mosh(netcatty_transport::MoshConfig {
            ssh: Some(Box::new(cfg.clone())),
            session_id: "mosh-1".into(),
            hostname: "example.invalid".into(),
            port: 22,
            username: "tester".into(),
            mosh_binary: None,
            mosh_server_path: None,
            ssh_identity_file: None,
            extra_args: Vec::new(),
            cols: 80,
            rows: 24,
        });
        let TerminalLaunchSpec::Mosh(mosh_launched) = launch(&mosh_spec, Some(root.path())) else {
            unreachable!()
        };
        assert_eq!(
            mosh_launched.ssh.as_ref().unwrap().host_key_policy,
            HostKeyPolicy::AcceptAll
        );

        store
            .update_settings(|s| s.terminal_settings.verify_host_keys = true)
            .unwrap();
        let TerminalLaunchSpec::Ssh(strict) =
            launch(&TerminalLaunchSpec::Ssh(cfg), Some(root.path()))
        else {
            unreachable!()
        };
        assert_eq!(strict.host_key_policy, HostKeyPolicy::Prompt);
        assert_eq!(strict.jump_chain[0].host_key_policy, HostKeyPolicy::Prompt);
    }
}
