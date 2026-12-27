//! Per-CLI settings cards (`components/settings/tabs/SettingsAITab.tsx`).
//!
//! Codex owns ChatGPT login and the SDK / app-server switch. Claude keeps its
//! config directory beside user environment lines. Cursor keeps a stored API
//! key when the auth mode changes. OpenCode questions appear only for a found
//! 1.x CLI. Grok chooses ACP or streaming JSON.

pub mod paths;

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexLogin {
    Idle,
    Running,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexIntegration {
    Unknown,
    NotLoggedIn,
    ChatGpt,
    ApiKey,
    CustomConfig { incomplete: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexRuntime {
    Sdk,
    AppServer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexAction {
    Connect { enabled: bool },
    OpenLogin { enabled: bool },
    Cancel,
    Logout { enabled: bool },
    Refresh { enabled: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodexCard {
    pub found: bool,
    pub resolving: bool,
    pub login: CodexLogin,
    pub login_url: Option<String>,
    pub integration: CodexIntegration,
    pub connected: bool,
    pub pending_custom_path: bool,
    pub loading: bool,
    pub runtime: CodexRuntime,
    pub app_server_checking: bool,
    pub app_server_available: bool,
}

impl CodexCard {
    pub fn status(&self) -> &'static str {
        if self.resolving {
            return "Detecting Codex CLI";
        }
        if !self.found {
            return "Codex CLI was not found";
        }
        if self.login == CodexLogin::Running {
            return "Waiting for ChatGPT login";
        }
        match self.integration {
            CodexIntegration::ChatGpt => "Connected with ChatGPT",
            CodexIntegration::ApiKey => "Connected with an API key",
            CodexIntegration::CustomConfig { incomplete: true } => "Custom config is incomplete",
            CodexIntegration::CustomConfig { incomplete: false } => "Connected with custom config",
            CodexIntegration::NotLoggedIn => "Not connected",
            CodexIntegration::Unknown => "Codex status is unknown",
        }
    }

    pub fn actions(&self) -> Vec<CodexAction> {
        if !self.found {
            return Vec::new();
        }
        let mut actions = Vec::new();
        if self.login == CodexLogin::Running {
            actions.push(CodexAction::OpenLogin {
                enabled: self.login_url.as_deref().is_some_and(|url| url.starts_with("https://")),
            });
            actions.push(CodexAction::Cancel);
        } else if matches!(self.integration, CodexIntegration::CustomConfig { .. }) {
            // config.toml belongs to the user; there is nothing to log out of.
        } else if self.connected {
            actions.push(CodexAction::Logout {
                enabled: !self.pending_custom_path,
            });
        } else {
            actions.push(CodexAction::Connect {
                enabled: !self.pending_custom_path,
            });
        }
        actions.push(CodexAction::Refresh {
            enabled: !self.loading && !self.pending_custom_path,
        });
        actions
    }

    pub fn runtime_switch_enabled(&self) -> bool {
        self.found
            && !self.app_server_checking
            && (self.runtime == CodexRuntime::AppServer || self.app_server_available)
    }

    pub fn show_native_questions(&self) -> bool {
        self.runtime == CodexRuntime::AppServer
    }

    pub fn set_runtime(&mut self, runtime: CodexRuntime) -> bool {
        if !self.runtime_switch_enabled() && runtime != self.runtime {
            return false;
        }
        self.runtime = runtime;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorAuthMode {
    ApiKey,
    CliLogin,
}

pub fn cursor_mode_keeps_api_key(previous: &str, mode: CursorAuthMode) -> String {
    let _ = mode;
    previous.to_owned()
}

pub fn opencode_questions_visible(found: bool, version: Option<&str>) -> bool {
    found && version.is_some_and(opencode_v1)
}

fn opencode_v1(version: &str) -> bool {
    version.split_whitespace().any(|word| {
        let word = word.trim_start_matches('v').trim_start_matches('V');
        let mut parts = word.split('.');
        matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some("1"), Some(minor), Some(patch))
                if minor.chars().all(|ch| ch.is_ascii_digit())
                    && !minor.is_empty()
                    && patch.chars().next().is_some_and(|ch| ch.is_ascii_digit())
        )
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrokRuntime {
    Acp,
    StreamingJson,
}

impl GrokRuntime {
    pub fn parse(value: &str) -> Self {
        if value == "streaming-json" {
            Self::StreamingJson
        } else {
            Self::Acp
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Acp => "acp",
            Self::StreamingJson => "streaming-json",
        }
    }

    pub fn from_switch(checked: bool) -> Self {
        if checked {
            Self::Acp
        } else {
            Self::StreamingJson
        }
    }
}

const CLAUDE_CONFIG: &str = "CLAUDE_CONFIG_DIR";
const CLAUDE_SETTINGS: &str = "NETCATTY_CLAUDE_SETTINGS";
const CLAUDE_EXECUTABLE: &str = "CLAUDE_CODE_EXECUTABLE";

pub fn split_claude_env(env: &BTreeMap<String, String>) -> (String, String, String) {
    let config = env.get(CLAUDE_CONFIG).cloned().unwrap_or_default();
    let settings = env.get(CLAUDE_SETTINGS).cloned().unwrap_or_default();
    let text = env
        .iter()
        .filter(|(key, _)| key.as_str() != CLAUDE_CONFIG && key.as_str() != CLAUDE_SETTINGS && key.as_str() != CLAUDE_EXECUTABLE)
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\n");
    (config, settings, text)
}

pub fn build_claude_env(
    previous: &BTreeMap<String, String>,
    config_dir: &str,
    settings_path: &str,
    env_text: &str,
) -> BTreeMap<String, String> {
    let mut next = BTreeMap::new();
    if let Some(exe) = previous.get(CLAUDE_EXECUTABLE) {
        next.insert(CLAUDE_EXECUTABLE.to_owned(), exe.clone());
    }
    let config_dir = config_dir.trim();
    if !config_dir.is_empty() {
        next.insert(CLAUDE_CONFIG.to_owned(), config_dir.to_owned());
    }
    let settings_path = settings_path.trim();
    if !settings_path.is_empty() {
        next.insert(CLAUDE_SETTINGS.to_owned(), settings_path.to_owned());
    }
    for (key, value) in parse_env_lines(env_text) {
        if key != CLAUDE_CONFIG && key != CLAUDE_SETTINGS && key != CLAUDE_EXECUTABLE {
            next.insert(key, value);
        }
    }
    next
}

pub fn parse_env_lines(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.is_empty() {
            out.insert(key.to_owned(), value.trim().to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> CodexCard {
        CodexCard {
            found: true,
            resolving: false,
            login: CodexLogin::Idle,
            login_url: None,
            integration: CodexIntegration::NotLoggedIn,
            connected: false,
            pending_custom_path: false,
            loading: false,
            runtime: CodexRuntime::Sdk,
            app_server_checking: false,
            app_server_available: true,
        }
    }

    #[test]
    fn codex_card_hides_logout_for_custom_config_and_gates_the_runtime_switch() {
        let mut codex = card();
        assert!(matches!(codex.actions()[0], CodexAction::Connect { enabled: true }));
        codex.pending_custom_path = true;
        assert!(matches!(codex.actions()[0], CodexAction::Connect { enabled: false }));
        codex.pending_custom_path = false;
        codex.login = CodexLogin::Running;
        codex.login_url = Some("http://example.test".into());
        assert!(matches!(codex.actions()[0], CodexAction::OpenLogin { enabled: false }));
        codex.login_url = Some("https://auth.openai.com/device".into());
        assert!(matches!(codex.actions()[0], CodexAction::OpenLogin { enabled: true }));
        assert!(matches!(codex.actions()[1], CodexAction::Cancel));
        codex.login = CodexLogin::Idle;
        codex.integration = CodexIntegration::CustomConfig { incomplete: false };
        codex.connected = true;
        assert!(codex.actions().iter().all(|action| !matches!(action, CodexAction::Logout { .. })));
        codex.integration = CodexIntegration::ChatGpt;
        assert!(matches!(codex.actions()[0], CodexAction::Logout { enabled: true }));
        assert!(!codex.show_native_questions());
        assert!(codex.set_runtime(CodexRuntime::AppServer));
        assert!(codex.show_native_questions());
        codex.app_server_available = false;
        codex.app_server_checking = true;
        assert!(!codex.runtime_switch_enabled());
    }

    #[test]
    fn claude_cursor_opencode_and_grok_cards_keep_their_own_rules() {
        let mut env = BTreeMap::from([
            ("CLAUDE_CODE_EXECUTABLE".into(), "/usr/bin/claude".into()),
            ("CLAUDE_CONFIG_DIR".into(), "/tmp/claude".into()),
            ("ANTHROPIC_MODEL".into(), "claude".into()),
        ]);
        let (dir, settings, text) = split_claude_env(&env);
        assert_eq!(dir, "/tmp/claude");
        assert!(settings.is_empty());
        assert_eq!(text, "ANTHROPIC_MODEL=claude");
        env = build_claude_env(&env, " /cfg ", " /settings.json ", "FOO=bar\n# comment\nCLAUDE_CONFIG_DIR=hidden");
        assert_eq!(env.get("CLAUDE_CODE_EXECUTABLE").map(String::as_str), Some("/usr/bin/claude"));
        assert_eq!(env.get("CLAUDE_CONFIG_DIR").map(String::as_str), Some("/cfg"));
        assert_eq!(env.get("NETCATTY_CLAUDE_SETTINGS").map(String::as_str), Some("/settings.json"));
        assert_eq!(env.get("FOO").map(String::as_str), Some("bar"));
        assert!(!env.contains_key("hidden"));
        assert_eq!(cursor_mode_keeps_api_key("sealed-key", CursorAuthMode::CliLogin), "sealed-key");
        assert!(!opencode_questions_visible(true, Some("v0.9.1")));
        assert!(opencode_questions_visible(true, Some("OpenCode v1.2.3")));
        assert!(!opencode_questions_visible(false, Some("1.2.3")));
        assert_eq!(GrokRuntime::from_switch(true), GrokRuntime::Acp);
        assert_eq!(GrokRuntime::parse("streaming-json").as_str(), "streaming-json");
    }
}
