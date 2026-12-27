//! Process the ordinary SSH exec response from osc7_setup/install.sh.
//! Foreground and other-user setup must never use the ordinary reload path.
const SHELL: &str = "__NETCATTY_OSC7_SETUP_SHELL__=";
const CONFIG: &str = "__NETCATTY_OSC7_SETUP_CONFIG__=";
const OTHER: &str = "__NETCATTY_OSC7_SETUP_OTHER_USER_SHELL__=";
const NO_METADATA: &str = "Directory tracking setup did not return reload metadata";
const SETUP_FAILED: &str = "Directory tracking setup failed";
const IDLE_ERROR: &str = "Configure directory tracking needs an idle bash/zsh prompt with empty input. Clear pending input and try again, or configure OSC 7 manually.";

// Bash can ignore the command (HISTCONTROL), or source can redefine history.
// Remove only a line bearing our own marker, using the real builtin.
pub(super) const BASH_CLEANUP: &str = r##"if test -n "${BASH_VERSION-}"; then __netcatty_osc7_history_cleanup_marker__=1; __netcatty_osc7_history_line=$(HISTTIMEFORMAT= builtin history 1 2>/dev/null) || __netcatty_osc7_history_line=""; case "$__netcatty_osc7_history_line" in *__netcatty_osc7_history_cleanup_marker__=1*) __netcatty_osc7_history_number=$(printf "%s\n" "$__netcatty_osc7_history_line" | sed "s/^ *\([0-9][0-9]*\).*/\1/"); case "$__netcatty_osc7_history_number" in ""|*[!0-9]*) ;; *) builtin history -d "$__netcatty_osc7_history_number" 2>/dev/null || true;; esac;; esac; unset __netcatty_osc7_history_cleanup_marker__ __netcatty_osc7_history_line __netcatty_osc7_history_number 2>/dev/null || true; fi"##;

#[derive(Debug)]
pub(super) struct Reload {
    pub(super) command: String,
    pub(super) terminal_data: String,
}

fn marker<'a>(stdout: &'a str, prefix: &str) -> Option<&'a str> {
    let mut values = stdout.lines().filter_map(|line| line.strip_prefix(prefix));
    let value = values.next()?;
    if value.chars().any(char::is_control) || values.next().is_some() {
        return None;
    }
    Some(value)
}

pub(super) fn other_user_shell(stdout: &str) -> Option<&str> {
    marker(stdout, OTHER)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) fn identity_failure(stderr: &str, code: Option<i32>) -> bool {
    code == Some(4)
        || matches!(
            stderr.trim(),
            "Netcatty OSC 7 setup: could not identify the active terminal shell"
                | "Netcatty OSC 7 setup: active terminal shell did not match the current tab"
        )
}

pub(super) fn parse(stdout: &str, stderr: &str, code: Option<i32>) -> Result<Reload, String> {
    if stdout.lines().any(|line| line.starts_with(OTHER)) {
        if let Some(shell) = other_user_shell(stdout) {
            if !matches!(shell, "bash" | "zsh" | "fish") {
                return Err(format!(
                    "Directory tracking does not support the current shell ({shell})"
                ));
            }
        }
        return Err(SETUP_FAILED.into());
    }
    if identity_failure(stderr, code) {
        return Err(IDLE_ERROR.into());
    }
    if code.is_some_and(|code| code != 0) {
        let error = stderr.trim();
        return Err(if error.is_empty() {
            SETUP_FAILED
        } else {
            error
        }
        .into());
    }
    let shell = marker(stdout, SHELL).ok_or(NO_METADATA)?.trim();
    let path = marker(stdout, CONFIG).ok_or(NO_METADATA)?;
    Ok(Reload {
        command: reload_command(shell, path).ok_or(NO_METADATA)?,
        terminal_data: terminal_data(stdout),
    })
}

fn reload_command(shell: &str, path: &str) -> Option<String> {
    let suffix = match shell {
        "bash" => "/.bashrc",
        "zsh" => "/.zshrc",
        "fish" => "/fish/config.fish",
        _ => return None,
    };
    if !path.starts_with('/')
        || !path.ends_with(suffix)
        || path.split('/').any(|part| matches!(part, "." | ".."))
        || path.chars().any(char::is_control)
    {
        return None;
    }
    // Fish also interprets doubled backslashes within single quotes.
    let fish_path;
    let literal = if shell == "fish" {
        fish_path = path.replace('\\', "\\\\");
        &fish_path
    } else {
        path
    };
    let quoted = netcatty_transport::scp_protocol::shell_quote_posix(literal).ok()?;
    let source = format!("source {quoted} >/dev/null 2>&1");
    let command = match shell {
        "bash" => format!("{source}; osc7_cwd 2>/dev/null; true; {BASH_CLEANUP}\r"),
        "zsh" => format!(" {source}; osc7_cwd 2>/dev/null; true\r"),
        _ => format!(" {source}; __netcatty_osc7_cwd 2>/dev/null; true\r"),
    };
    // Never send a truncated source command to a canonical input buffer.
    (command.len() <= 4095).then_some(command)
}

fn terminal_data(stdout: &str) -> String {
    // Never replay shell banners, nested escape codes or partial control
    // sequences into the visible terminal. Preserve both BEL and ST framing.
    let mut result = String::new();
    let mut rest = stdout;
    const PREFIX: &str = "\x1b]7;";
    while let Some((_, body)) = rest.split_once(PREFIX) {
        let Some(end) = body.find(char::is_control) else {
            break;
        };
        let (uri, tail) = body.split_at(end);
        let terminator = if tail.starts_with('\x07') {
            1
        } else if tail.starts_with("\x1b\\") {
            2
        } else {
            rest = tail;
            continue;
        };
        rest = &tail[terminator..];
        if uri.strip_prefix("file://").is_some_and(|s| s.contains('/')) {
            result.push_str(PREFIX);
            result.push_str(&body[..end + terminator]);
        }
    }
    result
}

#[cfg(test)]
mod tests;
