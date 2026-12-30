//! Explicitly typed, trusted local settings only. Never construct this from an
//! imported externalAgents row. Do not derive Debug (credentials in env).
use serde_json::Value;
use std::path::Path;

#[derive(Default)]
pub struct ClaudeOptions {
    pub(super) env: Vec<(String, String)>,
    pub(super) settings: Option<String>,
}

impl ClaudeOptions {
    pub fn local(
        config_dir: Option<&Path>,
        settings: Option<&str>,
        env: &str,
    ) -> Result<Self, &'static str> {
        let mut options = Self::default();
        if let Some(dir) = config_dir {
            let value = dir
                .to_str()
                .filter(|v| dir.is_absolute() && !v.chars().any(char::is_control))
                .ok_or("ai.claude.invalid")?;
            options.env.push(("CLAUDE_CONFIG_DIR".into(), value.into()));
        }
        for line in env.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                ""
                | "CLAUDE_CODE_EXECUTABLE"
                | "CLAUDE_CONFIG_DIR"
                | "NETCATTY_CLAUDE_SETTINGS" => continue,
                "ANTHROPIC_API_KEY"
                | "ANTHROPIC_AUTH_TOKEN"
                | "CLAUDE_CODE_OAUTH_TOKEN"
                | "ANTHROPIC_MODEL"
                | "ANTHROPIC_DEFAULT_HAIKU_MODEL"
                | "ANTHROPIC_DEFAULT_SONNET_MODEL"
                | "ANTHROPIC_DEFAULT_OPUS_MODEL"
                | "CLAUDE_CODE_SUBAGENT_MODEL"
                | "MAX_THINKING_TOKENS"
                | "CLAUDE_CODE_MAX_OUTPUT_TOKENS"
                | "API_TIMEOUT_MS" => (),
                "ANTHROPIC_BASE_URL"
                    if url::Url::parse(value).is_ok_and(|url| {
                        matches!(url.scheme(), "http" | "https")
                            && url.host().is_some()
                            && url.username().is_empty()
                            && url.password().is_none()
                    }) =>
                {
                    ()
                }
                _ => return Err("ai.claude.invalid"),
            }
            if value.chars().any(char::is_control) || value.len() > 16384 {
                return Err("ai.claude.invalid");
            }
            options.env.retain(|(name, _)| name != key);
            options.env.push((key.into(), value.into()));
        }
        // Pass only the validated snapshot, never a path that can be swapped
        // after validation. No hooks, permissions, env or executable helpers.
        if let Some(raw) = settings {
            let data: Value = serde_json::from_str(raw).map_err(|_| "ai.claude.invalid")?;
            for (key, value) in data.as_object().ok_or("ai.claude.invalid")? {
                let valid = match key.as_str() {
                    "model" | "language" | "outputStyle" => value
                        .as_str()
                        .is_some_and(|s| s.len() <= 256 && !s.chars().any(char::is_control)),
                    "effortLevel" => matches!(
                        value.as_str(),
                        Some("low" | "medium" | "high" | "max" | "xhigh")
                    ),
                    "alwaysThinkingEnabled" | "showTurnDuration" | "respectGitignore" => {
                        value.is_boolean()
                    }
                    _ => false,
                };
                if !valid {
                    return Err("ai.claude.invalid");
                }
            }
            options.settings = Some(data.to_string());
        }
        Ok(options)
    }
}
