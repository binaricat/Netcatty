//! Shell arguments for SFTP's Insert Path and Change Directory actions.
mod unix_draft;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dialect {
    Unix,
    Posix,
    Fish,
    PowerShell,
    Cmd,
}

static POWERSHELL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\([^)]+\)\s+)*PS\s+(?:[A-Za-z]:[\\/]|\\\\|/|~|\S+[^>]*)\s*>\s*$").unwrap()
});
static CMD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z]:\\[^>]*>\s*$").unwrap());
static CONTINUATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:(?:[a-z]*quote|heredoc|cmdsubst|pipe|for|if|while|until|case|select|then|else|elif|cursh|subsh|brace|math|array|param|function|repeat|foreach|eval|and|or)(?:\s+(?:[a-z]*quote|heredoc|cmdsubst|pipe|for|if|while|until|case|select|then|else|elif|cursh|subsh|brace|math|array|param|function|repeat|foreach|eval|and|or))*)?>|>>?|More\?)$").unwrap()
});

pub(crate) fn local_program(program: &str) -> Option<Dialect> {
    let basename = program
        .trim()
        .rsplit(['/', '\\'])
        .next()?
        .to_ascii_lowercase();
    // Follow localShell.cjs: an executable discovered at two Unix paths can
    // be saved under a disambiguated ID such as "opt-homebrew-bin-pwsh".
    local_shell_name(&basename).or_else(|| {
        let (_, suffix) = basename.rsplit_once('-')?;
        local_shell_name(suffix)
    })
}

fn local_shell_name(basename: &str) -> Option<Dialect> {
    match basename {
        "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe" => Some(Dialect::PowerShell),
        "cmd" | "cmd.exe" => Some(Dialect::Cmd),
        "fish" => Some(Dialect::Fish),
        "sh" | "bash" | "zsh" | "ksh" | "dash" | "ash" | "bash.exe" | "wsl" | "wsl.exe"
        | "git-bash" | "cygwin" => Some(Dialect::Posix),
        other if other.starts_with("wsl-") => Some(Dialect::Posix),
        _ => None,
    }
}

pub(crate) fn windows_prompt(prompt: &str) -> Option<Dialect> {
    let prompt = prompt.trim();
    if POWERSHELL.is_match(prompt) {
        Some(Dialect::PowerShell)
    } else if CMD.is_match(prompt) {
        Some(Dialect::Cmd)
    } else {
        None
    }
}
fn drive(path: &str) -> bool {
    let p = path.as_bytes();
    p.len() >= 3 && p[0].is_ascii_alphabetic() && p[1] == b':' && matches!(p[2], b'/' | b'\\')
}
fn unc(path: &str) -> bool {
    path.strip_prefix(r"\\")
        .and_then(|p| p.split_once('\\'))
        .is_some_and(|(server, share)| {
            !server.is_empty() && !share.is_empty() && !share.starts_with('\\')
        })
}
fn openssh_drive(path: &str) -> bool {
    path.strip_prefix('/').is_some_and(drive)
}
pub(crate) fn dialect_with_program(
    program: Option<Dialect>,
    prompt: &str,
    host_os: &str,
    path: &str,
) -> Option<Dialect> {
    if CONTINUATION.is_match(prompt.trim()) {
        return None;
    }
    program.or_else(|| windows_prompt(prompt)).or_else(|| {
        (!host_os.trim().eq_ignore_ascii_case("windows")
            && !drive(path.trim())
            && !openssh_drive(path.trim())
            && !unc(path.trim()))
        .then_some(Dialect::Unix)
    })
}
fn smart_single(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}')
}
fn ps_quote(path: &str) -> String {
    let mut out = String::from("'");
    for c in path.chars() {
        out.push(c);
        if smart_single(c) {
            out.push(c);
        }
    }
    out.push('\'');
    out
}
fn unix_quote(path: &str, shell: Dialect) -> String {
    if shell == Dialect::Posix {
        return format!("'{}'", path.replace('\'', "'\\''"));
    }
    if shell == Dialect::Fish {
        return format!("'{}'", path.replace('\\', "\\\\").replace('\'', "\\'"));
    }

    let mut out = String::new();
    let mut segment = false;
    for c in path.chars() {
        if matches!(c, '\'' | '\\') {
            if segment {
                out.push('\'');
                segment = false;
            }
            out.push('\\');
            out.push(c);
        } else {
            if !segment {
                out.push('\'');
                segment = true;
            }
            out.push(c);
        }
    }
    if segment {
        out.push('\'');
    }
    if out.is_empty() {
        out.push_str("''");
    }
    out
}
pub(crate) fn desktop_argument(path: &str, program: Option<Dialect>, host_os: &str) -> Option<String> {
    let shell = dialect_with_program(program, "", host_os, path)?;
    let windows = matches!(shell, Dialect::PowerShell | Dialect::Cmd);
    if path.chars().all(|c| {
        c.is_alphanumeric() || " ./_:-".contains(c) || (windows && c == '\\')
    }) {
        return Some(if path.contains(' ') {
            format!("\"{path}\"")
        } else {
            path.to_owned()
        });
    }
    payload(path, shell, false).map(|value| value.trim_end().to_owned())
}

pub(crate) fn payload(path: &str, shell: Dialect, cd: bool) -> Option<String> {
    if path.trim().is_empty()
        || path
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return None;
    }
    let windows = matches!(shell, Dialect::PowerShell | Dialect::Cmd);
    let normalized;
    let path = if windows && openssh_drive(path) {
        normalized = path[1..].replace('/', "\\");
        &normalized
    } else if shell == Dialect::Cmd && drive(path) {
        normalized = path.replace('/', "\\");
        &normalized
    } else {
        path
    };
    if shell == Dialect::Cmd && path.contains(['"', '%', '!']) {
        return None;
    }
    if cd {
        let cmd = match shell {
            Dialect::Unix | Dialect::Posix | Dialect::Fish if path == "~" || path == "~/" => {
                "cd -- ~".into()
            }
            Dialect::Unix | Dialect::Posix | Dialect::Fish if path.starts_with("~/") => {
                format!("cd -- ~/{}", unix_quote(&path[2..], shell))
            }
            Dialect::Unix | Dialect::Posix | Dialect::Fish
                if path.starts_with('/') && !openssh_drive(path) =>
            {
                format!("cd -- {}", unix_quote(path, shell))
            }
            Dialect::PowerShell if path == "~" => "cd ~".into(),
            Dialect::PowerShell
                if drive(path)
                    || unc(path)
                    || path.starts_with('/')
                    || path.starts_with("~/")
                    || path.starts_with("~\\") =>
            {
                format!("cd -LiteralPath {}", ps_quote(path))
            }
            Dialect::Cmd if drive(path) => format!("cd /d \"{path}\""),
            _ => return None,
        };
        return Some(format!("{cmd}\r"));
    }
    let plain = path.bytes().enumerate().all(|(i, c)| {
        c.is_ascii_alphanumeric()
            || b"._/:+".contains(&c)
            || (i > 0 && c == b'-')
            || (windows && c == b'\\')
            || (!windows && c == b'@')
    });
    let quoted = if plain {
        path.into()
    } else {
        match shell {
            Dialect::Unix | Dialect::Posix | Dialect::Fish => unix_quote(path, shell),
            Dialect::PowerShell => ps_quote(path),
            Dialect::Cmd => format!("\"{path}\""),
        }
    };
    Some(format!("{quoted} "))
}

/// Use the longer known prefix when the PTY has echoed only part of a
/// command. A recalled command may already include the typed suffix.
pub(crate) fn insertion_context_safe(echo: &str, pending: &str, shell: Dialect) -> bool {
    if echo.ends_with(pending) {
        draft_allows_insert(echo, shell)
    } else if pending.starts_with(echo) {
        draft_allows_insert(pending, shell)
    } else {
        draft_allows_insert(echo, shell) && draft_allows_insert(pending, shell)
    }
}

pub(crate) fn draft_allows_insert(draft: &str, shell: Dialect) -> bool {
    if draft.is_empty() {
        return true;
    }
    match shell {
        Dialect::Unix => unix_draft::portable_draft(draft),
        Dialect::Posix => unix_draft::posix_draft(draft),
        Dialect::Fish => unix_draft::fish_draft(draft),
        Dialect::Cmd => {
            let mut quoted = false;
            let mut chars = draft.chars();
            while let Some(c) = chars.next() {
                if !quoted && c == '^' {
                    if chars.next().is_none() {
                        return false;
                    }
                } else if c == '"' {
                    quoted = !quoted;
                }
            }
            !quoted
        }
        Dialect::PowerShell => {
            #[derive(Clone, Copy, PartialEq)]
            enum Frame {
                Single,
                Double,
                Substitution,
            }
            let mut stack = Vec::new();
            let mut chars = draft.chars().peekable();
            let smart_double = |c| matches!(c, '"' | '\u{201c}' | '\u{201d}' | '\u{201e}');
            while let Some(c) = chars.next() {
                let frame = stack.last().copied();
                if frame == Some(Frame::Single) {
                    if smart_single(c) {
                        if chars.peek().copied().is_some_and(smart_single) {
                            chars.next();
                        } else {
                            stack.pop();
                        }
                    }
                    continue;
                }
                if c == '`' {
                    if chars.next().is_none() {
                        return false;
                    }
                    continue;
                }
                if c == '$' && chars.peek() == Some(&'(') {
                    chars.next();
                    stack.push(Frame::Substitution);
                    continue;
                }
                if frame == Some(Frame::Double) {
                    if smart_double(c) {
                        if chars.peek().copied().is_some_and(smart_double) {
                            chars.next();
                        } else {
                            stack.pop();
                        }
                    }
                } else if c == '@' && chars.peek().is_none() {
                    return false;
                } else if smart_single(c) {
                    stack.push(Frame::Single);
                } else if smart_double(c) {
                    stack.push(Frame::Double);
                } else if c == ')' && frame == Some(Frame::Substitution) {
                    stack.pop();
                }
            }
            matches!(stack.last(), None | Some(Frame::Substitution))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dialect(prompt: &str, os: &str, path: &str) -> Option<Dialect> {
        dialect_with_program(None, prompt, os, path)
    }
    #[test]
    fn file_path_dialects_and_continuation_prompts() {
        assert_eq!(
            dialect(r"(venv) PS C:\work> ", "windows", "/C:/a"),
            Some(Dialect::PowerShell)
        );
        assert_eq!(
            dialect("PS /home/ops> ", "linux", "/a"),
            Some(Dialect::PowerShell)
        );
        assert_eq!(dialect(r"D:\work>", "windows", "/D:/a"), Some(Dialect::Cmd));
        assert_eq!(dialect("custom>", "windows", "/temp"), None);
        assert_eq!(dialect("custom>", " Windows ", "/temp"), None);
        for continuation in ["dquote cmdsubst>", "pipe dquote>", "More?", ">>"] {
            assert_eq!(dialect(continuation, "", "/temp"), None);
        }
        assert_eq!(dialect("name$", "", r"\\server\share\folder"), None);
        assert_eq!(dialect("name$", "", "/D:/a"), None);
        assert_eq!(dialect("dquote>", "", "/a"), None);
        assert_eq!(dialect("name$", "", "/a"), Some(Dialect::Unix));
    }
    #[test]
    fn file_path_commands_preserve_literals_and_submission() {
        assert_eq!(
            payload("/C:/my files/report.txt", Dialect::Cmd, true).as_deref(),
            Some("cd /d \"C:\\my files\\report.txt\"\r")
        );
        assert_eq!(
            payload("/D:/work/it's here", Dialect::PowerShell, true).as_deref(),
            Some("cd -LiteralPath 'D:\\work\\it''s here'\r")
        );
        assert_eq!(
            payload("C:/work/it’s here", Dialect::PowerShell, false).as_deref(),
            Some("'C:/work/it’’s here' ")
        );
        for val in ["C:/x%X%", "C:/x!X!", "C:/x\"X"] {
            assert_eq!(payload(val, Dialect::Cmd, false), None);
        }
        assert_eq!(
            payload("~/my docs", Dialect::Unix, true).as_deref(),
            Some("cd -- ~/'my docs'\r")
        );
        assert_eq!(
            payload("/one/two", Dialect::Unix, false).as_deref(),
            Some("/one/two ")
        );
        assert_eq!(payload("foo", Dialect::Unix, true), None);
        assert_eq!(payload("/one\u{2028}two", Dialect::Unix, false), None);
    }
    #[test]
    fn file_path_reconciles_partial_echo_and_recalled_history() {
        for shell in [Dialect::Posix, Dialect::Unix, Dialect::Fish] {
            assert!(insertion_context_safe("echo \"hi\" ", "\" ", shell));
            assert!(!insertion_context_safe("cat ", "cat \"", shell));
            assert!(!insertion_context_safe("cat '", "different ", shell));
            assert!(insertion_context_safe("ca", "cat ", shell));
        }
        for expression in ["echo $(( 1 + ", "echo ${name:-", "arr[", "let n=", "echo $"] {
            assert!(!insertion_context_safe("", expression, Dialect::Posix), "{expression}");
        }
    }
    #[test]
    fn file_path_drafts_respect_open_delimiters() {
        assert!(!draft_allows_insert("type \"unfinished", Dialect::Cmd));
        assert!(draft_allows_insert("type \"complete\" ", Dialect::Cmd));
        assert!(!draft_allows_insert(
            "Get-Item ‘unfinished",
            Dialect::PowerShell
        ));
        assert!(draft_allows_insert(
            "Get-Item ‘complete’ ",
            Dialect::PowerShell
        ));
        assert!(!draft_allows_insert("Get-Item @", Dialect::PowerShell));
        assert!(!draft_allows_insert("let value=", Dialect::Unix));
        assert!(draft_allows_insert("cat ", Dialect::Unix));
    }
}
