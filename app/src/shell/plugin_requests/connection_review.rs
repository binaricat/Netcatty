//! Show only the connection details the user is approving. Keep the saved
//! commands, snippets and credentials in the vault.
use super::*;
use crate::runtime::vault_runtime::domain_host_to_ui;
use netcatty_domain::models::{Host, Snippet, SnippetKind};

#[derive(PartialEq, Eq)]
pub(super) struct ConnectionReview {
    pub host_id: String,
    pub label: String,
    pub destination: String,
    pub mode_key: &'static str,
    pub scripts: bool,
    pub tunnel: Option<String>,
}

impl ConnectionReview {
    // Include inherited SSH settings as well as the normalized database URL.
    // The vault binding separately validates the saved host record.
    pub(super) fn tunnel_scope(&self) -> Option<String> {
        Some(json!([self.destination, self.tunnel.as_ref()?]).to_string())
    }
}

fn has_scripts(host: &Host, snippets: &[Snippet]) -> bool {
    host.startup_command
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || netcatty_domain::host_connect_scripts::has_host_connect_automation(host, snippets)
        || host
            .output_triggers
            .as_ref()
            .is_some_and(|rules| !rules.is_empty())
        || snippets.iter().any(|s| {
            s.kind == Some(SnippetKind::Script)
                && netcatty_domain::snippet_targets::snippet_applies_to_output_trigger(
                    s,
                    Some((&host.id, host.group.as_deref())),
                )
        })
}

impl NetcattyShell {
    pub(super) fn connection_review(&self, request: &PluginRequest) -> Option<ConnectionReview> {
        let opts = &request.args[0];
        let tunnel = if request.method == "network.stream.connectViaHost" {
            let destination = netcatty_transport::plugin_host::byte_streams::endpoint::canonicalize_stream_endpoint(
                opts["endpoint"].as_str()?,
            ).ok()?;
            Some(destination.endpoint)
        } else {
            None
        };
        let row = self.connection_host(request)?;
        let vault = self.vault_runtime.as_ref()?;
        let saved = vault.find_domain_host(&row.id)?;
        if vault::endpoint(&domain_host_to_ui(saved)) != vault::endpoint(row) {
            return None;
        }
        let payload = vault.payload();
        let host =
            netcatty_domain::host_tree::resolve_effective_host(saved, &payload.group_configs, None)
                .host;
        let h = domain_host_to_ui(&host);
        let mode_key = if tunnel.is_some() {
            if h.protocol != HostProtocol::Ssh {
                return None;
            }
            "plugins.hostActions.tunnel"
        } else {
            match opts.get("mode").map_or(Some("terminal"), Json::as_str)? {
                "terminal" if h.protocol == HostProtocol::Ssh => "common.terminal",
                "sftp" if h.protocol == HostProtocol::Ssh && self.show_sftp_tab => {
                    "terminal.layer.sftp"
                }
                "remoteDesktop" if h.protocol.is_remote_desktop() => "logs.filter.remoteDesktop",
                _ => return None,
            }
        };
        let mut address = if h.hostname.contains(':') && !h.hostname.starts_with('[') {
            format!("[{}]", h.hostname)
        } else {
            h.hostname
        };
        if !h.username.is_empty() {
            address = format!("{}@{address}", h.username);
        }
        let review = ConnectionReview {
            host_id: h.id,
            label: h.label,
            destination: format!("{address}:{} ({})", h.port, h.protocol.as_str()),
            mode_key,
            scripts: tunnel.is_none() && has_scripts(&host, &payload.snippets),
            tunnel,
        };
        if let (Some(scope), Some(token)) =
            (review.tunnel_scope(), opts["hostBindingToken"].as_str())
        {
            if request.bindings.resolve_tunnel(token, &scope)? != review.host_id {
                return None;
            }
        }
        Some(review)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn inherited_commands_and_scoped_output_scripts_are_disclosed() {
        use netcatty_domain::models::{GroupConfig, ScriptTrigger};
        let mut host = Host {
            id: "selected".into(),
            group: Some("Ops/Web".into()),
            ..Default::default()
        };
        assert!(!has_scripts(&host, &[]));
        let group = GroupConfig {
            path: "Ops".into(),
            startup_command: Some("echo test".into()),
            ..Default::default()
        };
        let inherited = netcatty_domain::host_tree::resolve_effective_host(&host, &[group], None);
        assert!(has_scripts(&inherited.host, &[]));
        let mut script: Snippet = serde_json::from_value(json!({
            "id":"trigger","label":"test","command":"",
            "kind":SnippetKind::Script,"trigger":ScriptTrigger::OnOutput,
            "targets":["different"]
        }))
        .unwrap();
        assert!(!has_scripts(&host, std::slice::from_ref(&script)));
        script.targets = Some(vec![host.id.clone()]);
        assert!(has_scripts(&host, &[script]));
        host.connect_script_ids = Some(vec!["unresolved".into()]);
        assert!(has_scripts(&host, &[]));
    }
}
