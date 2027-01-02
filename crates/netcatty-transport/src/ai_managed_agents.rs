//! Managed external agent registry (9 agents) and command matching helpers
//! ported 1:1 from `infrastructure/ai/managedAgents.ts` and
//! `infrastructure/ai/shared/pathLikeCommand.ts`.

use serde::{Deserialize, Serialize};

/// Use the same executable and argv boundary for discovery, sign-in and turns.
/// npm's JS entry points are not Windows executables. Never pass the prompt
/// or ACP arguments through a shell, or search the project directory for Node.
pub fn agent_command(program: impl AsRef<std::path::Path>) -> std::io::Result<tokio::process::Command> {
    // Own the native Codex process, not the Node wrapper. Interrupt and
    // kill-on-drop must not depend on the launcher's child cleanup policy.
    let program = netcatty_domain::cli_runtime::paths::agent_program(program.as_ref())?;
    let mut command = tokio::process::Command::new(program.executable);
    if let Some(path) = program.script {
        command.arg(path).env_remove("NODE_OPTIONS").env_remove("NODE_PATH");
    }
    Ok(command)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ManagedAgentKey {
    Codex,
    Claude,
    Copilot,
    Agy,
    Cursor,
    Opencode,
    Grok,
    Codebuddy,
    Mimo,
}

impl ManagedAgentKey {
    pub const ALL: &'static [ManagedAgentKey] = &[
        Self::Codex,
        Self::Claude,
        Self::Copilot,
        Self::Agy,
        Self::Cursor,
        Self::Opencode,
        Self::Grok,
        Self::Codebuddy,
        Self::Mimo,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Copilot => "copilot",
            Self::Agy => "agy",
            Self::Cursor => "cursor",
            Self::Opencode => "opencode",
            Self::Grok => "grok",
            Self::Codebuddy => "codebuddy",
            Self::Mimo => "mimo",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "copilot" => Some(Self::Copilot),
            "agy" => Some(Self::Agy),
            "cursor" => Some(Self::Cursor),
            "opencode" => Some(Self::Opencode),
            "grok" => Some(Self::Grok),
            "codebuddy" => Some(Self::Codebuddy),
            "mimo" => Some(Self::Mimo),
            _ => None,
        }
    }
}

/// Returns true if `command` looks like a path (`/`, `\`, or Windows drive `C:`).
pub fn is_path_like_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.contains('/') || trimmed.contains('\\') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Lowercased basename split on `/` or `\`.
pub fn get_command_basename(command: &str) -> String {
    command
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Official `isSettingsManagedDiscoveredAgent` (`managedAgents.ts:20-32`).
pub fn is_settings_managed_discovered_agent(command: &str) -> Option<ManagedAgentKey> {
    ManagedAgentKey::parse(command)
}

pub fn get_external_agent_sdk_backend<'a>(
    sdk_backend: Option<&'a str>,
    acp_command: Option<&'a str>,
) -> Option<&'a str> {
    sdk_backend
        .filter(|s| !s.is_empty())
        .or_else(|| acp_command.filter(|s| !s.is_empty()))
}

pub fn get_manual_agent_command<'a>(
    command: Option<&'a str>,
    command_source: Option<&'a str>,
) -> Option<&'a str> {
    let trimmed = command?.trim();
    (command_source == Some("manual") && !trimmed.is_empty()).then_some(trimmed)
}

/// Official `matchesManagedAgentConfig` (`managedAgents.ts:34-52`).
pub fn matches_managed_agent_config(
    id: &str,
    command: &str,
    sdk_backend: Option<&str>,
    acp_command: Option<&str>,
    agent_key: ManagedAgentKey,
) -> bool {
    let key_str = agent_key.as_str();
    let basename = get_command_basename(command);
    if agent_key == ManagedAgentKey::Claude {
        return id == "discovered_claude" || basename == "claude" || basename.starts_with("claude.");
    }
    id == format!("discovered_{key_str}")
        || get_external_agent_sdk_backend(sdk_backend, acp_command) == Some(key_str)
        || basename == key_str
        || basename.starts_with(&format!("{key_str}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn npm_codex_manages_the_native_child_even_when_node_is_available() {
        let dir = tempfile::tempdir().unwrap();
        let scope = dir.path().join("npm prefix/node_modules/@openai");
        let entry = scope.join("codex/bin/codex.js");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, []).unwrap();
        assert!(agent_command(&entry).is_err());
        let vendor = if cfg!(target_arch = "aarch64") {
            "codex-win32-arm64/vendor/aarch64-pc-windows-msvc"
        } else {
            "codex-win32-x64/vendor/x86_64-pc-windows-msvc"
        };
        let nested = scope.join("codex/node_modules/@openai").join(vendor);
        for binary in [
            scope.join(vendor).join("codex/codex.exe"),
            nested.join("codex/codex.exe"),
            nested.join("bin/codex.exe"),
        ] {
            std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
            std::fs::write(&binary, []).unwrap();
            let cmd = agent_command(&entry).unwrap();
            assert_eq!(std::path::Path::new(cmd.as_std().get_program()), binary);
        }
    }

    #[test]
    fn recognizes_all_nine_managed_agents_and_matches_configs() {
        assert_eq!(ManagedAgentKey::ALL.len(), 9);
        for key in [
            "codex",
            "claude",
            "copilot",
            "agy",
            "cursor",
            "opencode",
            "grok",
            "codebuddy",
            "mimo",
        ] {
            assert!(
                is_settings_managed_discovered_agent(key).is_some(),
                "missing managed agent {key}"
            );
        }
        assert!(is_settings_managed_discovered_agent("unknown").is_none());

        assert!(matches_managed_agent_config(
            "custom-id",
            "/usr/local/bin/codex.cmd",
            None,
            None,
            ManagedAgentKey::Codex
        ));
        assert!(matches_managed_agent_config(
            "discovered_mimo",
            "",
            None,
            None,
            ManagedAgentKey::Mimo
        ));
        assert!(matches_managed_agent_config(
            "c1",
            "custom",
            Some("codebuddy"),
            None,
            ManagedAgentKey::Codebuddy
        ));
        assert!(!matches_managed_agent_config(
            "c1",
            "custom",
            Some("claude"),
            None,
            ManagedAgentKey::Claude
        ));
        assert!(is_path_like_command("C:\\Program Files\\codex.exe"));
        assert!(!is_path_like_command("codex"));
    }
}
