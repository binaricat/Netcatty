//! Icon-source resolution used by the Chat agent menu and saved external agents.
use regex::Regex;
use std::sync::LazyLock;

struct Cli {
    key: &'static str,
    commands: &'static [&'static str],
    hints: &'static [&'static str],
}
const PROVIDERS: &[Cli] = &[
    Cli {
        key: "claude",
        commands: &["claude"],
        hints: &["claude code", "claude"],
    },
    Cli {
        key: "codex",
        commands: &["codex"],
        hints: &["codex", "chatgpt", "codex cli"],
    },
    Cli {
        key: "opencode",
        commands: &["opencode"],
        hints: &["opencode"],
    },
    Cli {
        key: "agy",
        commands: &["agy"],
        hints: &["antigravity", "antigravity cli", "agy"],
    },
    Cli {
        key: "gemini",
        commands: &["gemini"],
        hints: &["gemini", "gemini cli"],
    },
    Cli {
        key: "kimi",
        commands: &["kimi", "moonshot"],
        hints: &["kimi", "moonshot", "kimi cli"],
    },
    Cli {
        key: "droid",
        commands: &["droid", "factory"],
        hints: &["droid", "factory droid", "factory ai", "factory"],
    },
    Cli {
        key: "copilot",
        commands: &["copilot"],
        hints: &["copilot", "github copilot", "github copilot cli"],
    },
    Cli {
        key: "cursor",
        commands: &["cursor"],
        hints: &["cursor", "cursor agent"],
    },
    Cli {
        key: "codebuddy",
        commands: &["codebuddy"],
        hints: &["codebuddy"],
    },
    Cli {
        key: "grok",
        commands: &["grok"],
        hints: &["grok build", "grok"],
    },
    Cli {
        key: "mimo",
        commands: &["mimo"],
        hints: &["mimo code", "mimocode", "mimo"],
    },
    Cli {
        key: "qoder",
        commands: &["qoder", "qodercli", "qodercn", "qoderclicn"],
        hints: &["qoder cli", "qoder", "qodercli", "qodercn", "qoderclicn"],
    },
];
fn command(value: &str) -> Option<&'static str> {
    let token = value
        .split_whitespace()
        .next()?
        .rsplit(['/', '\\'])
        .next()?
        .to_ascii_lowercase();
    let name = [".exe", ".cmd", ".bat", ".ps1"]
        .iter()
        .find_map(|ext| token.strip_suffix(ext))
        .unwrap_or(&token);
    PROVIDERS
        .iter()
        .find(|p| p.commands.contains(&name))
        .map(|p| p.key)
}
fn phrase(title: &str, needle: &str) -> bool {
    title.match_indices(needle).any(|(i, _)| {
        let left = title[..i].chars().next_back();
        let right = title[i + needle.len()..].chars().next();
        !left.is_some_and(|c| c.is_ascii_alphanumeric())
            && !right.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}
fn title(value: &str) -> Option<&'static str> {
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:🚀 initializing|😴 idle|🤔 thinking|🏃 working|🛠️? tool_use)\s*\|")
            .unwrap()
    });
    static AGY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:antigravity(?: cli)?|agy)(?:$|\s*[·|:]\s|\s+[-–—]\s)").unwrap()
    });
    static SHELL_PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:[^@\s:]+@)?[^:\s]+:[ \t]*)?(?:~(?:/|$)|/|[a-z]:[\\/])").unwrap()
    });
    let lower = value.trim().to_lowercase();
    let l = lower.as_str();
    if SCRIPT.is_match(value.trim()) || (AGY.is_match(l) && !SHELL_PATH.is_match(l)) {
        return Some("agy");
    }
    if l.contains('✳') || phrase(l, "claude") {
        return Some("claude");
    }
    for (key, hints) in [
        ("opencode", &["opencode"][..]),
        ("codex", &["codex", "chatgpt"]),
        ("copilot", &["copilot"]),
        ("codebuddy", &["codebuddy"]),
        ("qoder", &["qoder"]),
        ("gemini", &["gemini"]),
        ("kimi", &["moonshot", "kimi"]),
        ("droid", &["factory ai", "droid"]),
        ("cursor", &["cursor"]),
    ] {
        if hints.iter().any(|hint| phrase(l, hint)) {
            return Some(key);
        }
    }
    if l.contains(['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'])
        && !phrase(l, "anthropic")
        && ["working", "thinking", "ready", "waiting"]
            .iter()
            .any(|h| phrase(l, h))
    {
        return Some("codex");
    }
    PROVIDERS
        .iter()
        .enumerate()
        .filter(|(_, p)| p.key != "agy" && p.hints.iter().any(|h| phrase(l, h)))
        .max_by_key(|(i, p)| (p.hints.iter().map(|h| h.len()).max(), std::cmp::Reverse(*i)))
        .map(|(_, p)| p.key)
}
pub fn resolve(id: &str, name: &str, executable: &str, icon: &str, builtin: bool) -> &'static str {
    if builtin {
        return "catty";
    }
    if let Some(key) = [executable, name, id]
        .into_iter()
        .find_map(command)
        .or_else(|| [name, id, icon].into_iter().find_map(title))
    {
        return key;
    }
    let tokens = [icon, executable, name, id].map(|s| {
        s.to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
    });
    for (key, aliases) in [
        ("anthropic", &["anthropic"][..]),
        ("openai", &["openai", "chatgpt"]),
        ("google", &["google"]),
        ("ollama", &["ollama"]),
        ("openrouter", &["openrouter"]),
        ("zed", &["zed"]),
        ("atom", &["factory"]),
        ("grok", &["grok", "xai"]),
    ] {
        if aliases.iter().any(|a| tokens.iter().any(|t| t.contains(a))) {
            return key;
        }
    }
    "terminal"
}

#[cfg(test)]
mod tests {
    use super::resolve;
    #[test]
    fn resolves_the_original_agent_names_commands_and_title_signals() {
        for (id, name, command, icon, builtin, expected) in [
            (
                "custom",
                "Claude Code",
                "C:\\Tools\\qoderclicn.exe -i",
                "",
                false,
                "qoder",
            ),
            ("codex", "Claude Code", "other", "", false, "claude"),
            ("custom", "agent", "npx -- Claude", "", false, "terminal"),
            ("", "", "hey", "Anthropic", false, "anthropic"),
            ("", "", "", "unknown", true, "catty"),
            ("custom", "🚀 initializing | codex", "", "", false, "agy"),
            ("custom", "🚀 INITIALIZING | codex", "", "", false, "codex"),
            ("custom", "AGY · repo", "", "", false, "agy"),
            ("custom", "~/antigravity", "", "", false, "terminal"),
            ("custom", "aCodexApp", "", "", false, "terminal"),
            ("custom", "⠋ working", "", "", false, "codex"),
            ("custom", "⠋ working anthropic", "", "", false, "anthropic"),
            ("custom", "✳ busy", "", "", false, "claude"),
            ("custom", "GitHub Copilot CLI", "", "", false, "copilot"),
            ("custom", "grok build", "", "", false, "grok"),
            ("custom", "MIMOCODE", "", "", false, "mimo"),
            ("custom", "qodercli", "", "", false, "qoder"),
            ("custom", "factory", "", "", false, "droid"),
            ("custom", "myfactory", "", "", false, "atom"),
            ("custom", "zed", "", "", false, "zed"),
            ("custom", "private server", "", "", false, "terminal"),
            ("custom", "open-router", "", "", false, "openrouter"),
            ("custom", "Open AI", "", "", false, "openai"),
            ("custom", "Google Gemini", "", "", false, "gemini"),
            ("custom", "Ollama", "", "", false, "ollama"),
            ("custom", "x.ai", "", "", false, "grok"),
            ("custom", "chatgpt", "", "", false, "codex"),
            ("custom", "Claude Code | codex", "", "", false, "claude"),
            ("custom", "kimi-gemini", "", "", false, "gemini"),
            ("custom", "/usr/bin/opencode", "", "", false, "opencode"),
            ("custom", "cursor agent", "", "", false, "cursor"),
        ] {
            assert_eq!(
                resolve(id, name, command, icon, builtin),
                expected,
                "{id} / {name} / {command} / {icon}"
            );
        }
    }
}
