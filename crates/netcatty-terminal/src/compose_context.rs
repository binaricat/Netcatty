//! Shell context displayed in the Compose Bar. Paths and names are supplied by the active session.
use crate::engine::ComposeDirectoryEntry;

pub type CurrentPrompt = std::sync::Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default, Clone)]
pub struct ComposeContext {
    pub win32_current: Option<CurrentPrompt>,
    pub cwd: Option<String>,
    pub home: Option<String>,
    pub directories: Option<Vec<ComposeDirectoryEntry>>,
    pub directory_error: Option<DirectoryReadError>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub detached: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryReadError { Denied, Failed }

impl DirectoryReadError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Denied => "terminal.directory.accessDenied",
            Self::Failed => "terminal.directory.readFailed",
        }
    }
}

impl ComposeContext {
    pub fn checked(self) -> Self {
        if self.win32_current.as_ref().is_some_and(|current| !current()) {
            Self::default()
        } else {
            self
        }
    }

    pub fn set_listing(&mut self, result: Result<Vec<ComposeDirectoryEntry>, DirectoryReadError>) {
        match result {
            Ok(rows) => self.directories = Some(rows),
            Err(error) => self.directory_error = Some(error),
        }
    }
}

pub fn valid_posix_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= 8192 && !path.chars().any(char::is_control)
}

/// Remote POSIX paths use '/' even when the client runs on Windows.
pub(crate) fn parent_posix_path(path: &str) -> Option<&str> {
    if !valid_posix_path(path) { return None; }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() { return None; }
    let (parent, _) = trimmed.rsplit_once('/')?;
    Some(if parent.is_empty() { "/" } else { parent })
}

pub(crate) fn quote(value: &str) -> String {
    let mut quoted = String::from("'");
    for c in value.chars() {
        if matches!(c, '\'' | '\\') {
            quoted.push_str("'\\");
            quoted.push(c);
            quoted.push('\'');
        } else {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

fn branch_arg(name: &str) -> Option<String> {
    (!name.is_empty()
        && !name.starts_with('-')
        && !name.contains('\\')
        && !name.chars().any(|c| c.is_ascii_control() || c == ' '))
    .then(|| quote(name))
}

pub fn change_directory(path: &str) -> Option<String> {
    valid_posix_path(path).then(|| format!("cd -- {}", quote(path)))
}

/// Normalize a saved POSIX shell directory before injecting it into an interactive PTY.
pub fn restore_cwd(path: &str) -> Option<&str> {
    let path = path.trim_matches(netcatty_domain::collation::js_whitespace);
    let eligible = path.starts_with('/') || path == "~" || path.starts_with("~/");
    (eligible && path.len() <= 8192 && !path.chars().any(char::is_control)).then_some(path)
}

pub(crate) fn initial_directory_command(path: &str) -> Option<String> {
    let path = restore_cwd(path)?;
    let argument = match path.strip_prefix("~/") {
        Some("") => "~".to_owned(),
        Some(suffix) => format!("~/{}", quote(suffix)),
        None if path == "~" => "~".to_owned(),
        None => quote(path),
    };
    Some(format!("cd -- {argument}"))
}

pub fn switch_branch(root: &str, name: &str) -> Option<String> {
    if !valid_posix_path(root) {
        return None;
    }
    Some(format!("/bin/sh -c 'vars=$(git rev-parse --local-env-vars) && unset $vars && exec git -C \"$1\" --git-dir=.git --work-tree=. switch --no-guess -- \"$2\"' sh {} {}",quote(root),branch_arg(name)?))
}

pub fn delete_draft(name: &str) -> Option<String> {
    Some(format!("git branch -d -- {}", branch_arg(name)?))
}

pub fn scope_draft(root: &str, text: &str) -> Option<String> {
    if !valid_posix_path(root) || text.trim().is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    Some(format!("/bin/sh -c 'vars=$(git rev-parse --local-env-vars) && unset $vars && export GIT_DIR=\"$1/.git\" GIT_WORK_TREE=\"$1\" && exec /bin/sh -c \"$2\"' sh {} {}",quote(root),quote(text)))
}

pub fn shell_prompt_marker(line: &str) -> bool {
    let t = line.trim_end();
    t.ends_with(['$', '#', '%', '❯', '➜', '❱', 'λ', '❮'])
        || (t.ends_with(['>', '›', '»']) && (t.contains('~') || t.contains('/') || t.contains('@')))
}

pub(crate) fn sensitive_challenge(line: &str) -> bool {
    use regex::Regex;
    use std::sync::LazyLock;
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)pass(?:word|phrase|code)|one[\s-]?time(?:\s+(?:password|passcode|code|token))?|\botp\b|verification(?:\s+(?:code|token|passcode))?|authentication\s+(?:code|token|passcode)|security\s+(?:code|token|passcode|pin)|\bpin\b|\btoken\b|2fa|two[\s-]?factor|multi[\s-]?factor|\bmfa\b|second\s+factor|secondary(?:\s+\w+){0,3}\s+passw(?:ord)?|second(?:\s+\w+){0,3}\s+passw(?:ord)?|additional(?:\s+\w+){0,3}\s+passw(?:ord)?|re[-\s]?enter\s+passw(?:ord)?|confirm\s+passw(?:ord)?|\bedr\b|\bduo\b|密码|口令|动态|一次性|验证码|验证信息|令牌|双因素|多因素|短信验证|手机验证|二次|安全密码|挑战码").unwrap()
    });
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|\s)(?:enter|input|provide|type|scan|please|your|current|new|old)\s*$|(?:输入|请输入|请)\s*$").unwrap()
    });
    static TAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^\s+(?:for|of)\s+[^\r\n]{1,96}$|^[^\r\n:：>›»]{0,96}[:：>›»]\s*[^\r\n]{0,1024}$",
        )
        .unwrap()
    });
    let line = line.trim();
    let Some(label) = LABEL.find(line) else {
        return false;
    };
    let prefix = &line[..label.start()];
    let suffix = &line[label.end()..];
    if suffix.trim().is_empty() {
        prefix.trim().is_empty() || REQUEST.is_match(prefix)
    } else {
        TAIL.is_match(suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_prompts_and_unconfirmed_terminal_input_stay_private() {
        use crate::{BroadcastBus, BroadcastScope, RecordingByteSink, TerminalEngine};
        use std::sync::atomic::Ordering;
        let engine = TerminalEngine::new(80, 24, 100);
        engine.feed_bytes(b"dev@host:~$ ");
        assert!(engine.idle_prompt_visible());
        for prompt in [
            "Password:",
            "请输入验证码：",
            "PIN:",
            "Enter passphrase for key:",
            "Token >",
        ] {
            engine.feed_bytes(format!("\r\x1b[2K{prompt} ").as_bytes());
            assert!(!engine.idle_prompt_visible(), "{prompt}");
            assert!(engine.sensitive_input.load(Ordering::Acquire), "{prompt}");
        }
        let bus = BroadcastBus::new();
        bus.set_scope(BroadcastScope::Workspace);
        bus.register("origin", RecordingByteSink::new());
        bus.register_guarded(
            "protected".to_owned(),
            RecordingByteSink::new(),
            engine.sensitive_input.clone(),
        );
        assert_eq!(bus.fan_out_bytes("origin", &"secret".into()), 0);
        assert_eq!(bus.fan_out_protected("origin", &"explicit".into(), true), 1);
        engine.feed_bytes(b"\r\nbackground message");
        assert!(engine.sensitive_input.load(Ordering::Acquire));
        engine.feed_bytes(b"\r\nuser@host:~$ ");
        assert!(engine.idle_prompt_visible());
        assert_eq!(bus.fan_out_bytes("origin", &"ok".into()), 1);
        engine.feed_bytes(b"work\x1b[4D");
        assert!(!engine.idle_prompt_visible());
        engine.feed_bytes(b"\x1b[?1049h# ");
        assert!(!engine.idle_prompt_visible());
    }

    #[test]
    fn restored_shell_directory_expands_only_the_home_prefix() {
        for (path, command) in [
            (" ~ ", "cd -- ~"),
            ("\u{feff} ~/project\u{feff}", "cd -- ~/'project'"),
            ("\u{feff}/tmp/alias\u{feff}", "cd -- '/tmp/alias'"),
            ("~/", "cd -- ~"),
            (" ~/space's directory ", "cd -- ~/'space'\\''s directory'"),
            ("/literal $HOME/", "cd -- '/literal $HOME/'"),
        ] {
            assert_eq!(initial_directory_command(path).as_deref(), Some(command));
        }
        for path in ["relative", "~another", "\u{85}/tmp/alias", r"C:\test", "~/line\nbreak", "~/tab\tinside"] {
            assert_eq!(initial_directory_command(path), None);
        }
    }

    #[test]
    fn quote_and_draft_are_single_command_scoped() {
        assert_eq!(
            change_directory("/a'b").as_deref(),
            Some("cd -- '/a'\\''b'")
        );
        assert!(change_directory("/a\nb").is_none());
        assert!(delete_draft("-x").is_none());
        assert!(scope_draft("/base", "cmd\nother").is_none());
        assert!(switch_branch("relative", "foo").is_none());
        assert!(scope_draft("/x", "git status")
            .unwrap()
            .contains("export GIT_DIR"));
    }
}
