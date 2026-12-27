use super::*;

pub fn build_tmux_attach_command(session_name: &str, window_index: Option<u32>) -> String {
    let target = match window_index {
        Some(win) => format!("{}:{win}", sh_quote(session_name)),
        None => sh_quote(session_name),
    };
    format!("{CLEAR_STARTUP_OUTPUT} exec tmux attach -t {target}")
}

pub fn tmux_target(
    session_name: &str,
    window_index: Option<u32>,
    pane_index: Option<u32>,
) -> String {
    let sref = sh_quote(session_name);
    let Some(win) = window_index else {
        return sref;
    };
    match pane_index {
        Some(pane) => format!("{sref}:{win}.{pane}"),
        None => format!("{sref}:{win}"),
    }
}

pub fn wrap_login_shell(command: &str) -> String {
    let joined = command
        .replace("\r\n", "\n")
        .split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    format!("bash -lc {}", serde_json::to_string(&joined).unwrap())
}

pub fn wrap_sh_exec(command: &str) -> String {
    let joined = command
        .replace("\r\n", "\n")
        .split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    format!("exec sh -c {}", serde_json::to_string(&joined).unwrap())
}

pub fn strip_ansi(text: &str) -> String {
    let re = Regex::new(r"\x1B(?:[@-Z\\-_]|\[[0-?]*[ -/]*[@-~])").unwrap();
    re.replace_all(text, "").into_owned()
}

pub fn parse_tmux_version_string(text: &str) -> TmuxVersion {
    let clean = strip_ansi(text);
    let re = Regex::new(r"(?i)tmux\s+(\d+)\.(\d+)([a-z0-9]*)").unwrap();
    if let Some(c) = re.captures(&clean) {
        TmuxVersion {
            raw: c[0].to_string(),
            major: c[1].parse().unwrap_or(0),
            minor: c[2].parse().unwrap_or(0),
            patch: c[3].to_string(),
        }
    } else {
        TmuxVersion {
            raw: clean.trim().to_string(),
            major: 0,
            minor: 0,
            patch: String::new(),
        }
    }
}

pub fn get_list_sessions_format(version: &TmuxVersion) -> Option<String> {
    if version.major < 2 {
        return None;
    }
    let mut fields = vec!["#{session_name}", "#{session_windows}", "#{session_attached}"];
    if version.major >= 3 || (version.major == 2 && version.minor >= 1) {
        fields.push("#{session_created}");
        fields.push("#{session_activity}");
    }
    if version.major > 3 || (version.major == 3 && version.minor >= 2) {
        fields.push("#{session_group}");
    }
    Some(fields.join("\\t"))
}

pub fn parse_detect_script_output(stdout: &str) -> TmuxDetectInfo {
    let mut info = TmuxDetectInfo::default();
    let mut seen = HashSet::new();
    for line in strip_ansi(stdout).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(v) = trimmed.strip_prefix("__TMUX_VERSION__=") {
            info.version = parse_tmux_version_string(v);
        } else if let Some(b) = trimmed.strip_prefix("__TMUX_BIN__=") {
            info.binary = b.trim().to_string();
        } else if let Some(s) = trimmed.strip_prefix("__SOCKET__=") {
            let sock = s.trim();
            if !sock.is_empty() && seen.insert(sock.to_string()) {
                info.sockets.push(sock.to_string());
            }
        }
    }
    info
}

pub fn normalize_exec_result(result: &BridgeExecResult) -> BridgeExecResult {
    let stdout = strip_ansi(&result.stdout);
    let stderr = strip_ansi(&result.stderr);
    let combined = [stderr.as_str(), stdout.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    if !result.success && !combined.is_empty() {
        return BridgeExecResult {
            success: true,
            stdout: combined,
            stderr,
            code: Some(result.code.unwrap_or(1)),
            error: result.error.clone(),
            error_code: result.error_code.clone(),
            pending: result.pending,
        };
    }
    BridgeExecResult {
        stdout: if combined.is_empty() { stdout } else { combined },
        stderr,
        ..result.clone()
    }
}

pub fn build_tmux_invocation(binary: &str, socket_path: Option<&str>, args: &str) -> String {
    let bin = if binary.is_empty() { "tmux" } else { binary };
    let sock_flag = socket_path
        .filter(|s| !s.is_empty())
        .map(|s| format!("-S {} ", sh_quote(s)))
        .unwrap_or_default();
    format!("{bin} {sock_flag}{args}")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn is_tmux_diagnostic_line(line: &str) -> bool {
    let re = Regex::new(
        r"(?i)^(error connecting to|no server running|no current client|can't find|lost server|server exited|failed to connect|protocol version mismatch|open terminal failed|invalid option|usage:|unknown command)",
    )
    .unwrap();
    re.is_match(line.trim())
}

pub fn is_no_tmux_server_message(text: &str, code: Option<i32>) -> bool {
    if code != Some(1) {
        return false;
    }
    let msg = text.to_ascii_lowercase();
    if msg.contains("no server running") {
        return true;
    }
    msg.contains("error connecting to") && msg.contains("no such file or directory")
}

pub fn tmux_format_arg(format: &str) -> String {
    format!("\"$(printf '{format}')\"")
}

pub fn split_tmux_fields(line: &str) -> Vec<&str> {
    if line.contains('\t') {
        line.split('\t').collect()
    } else if line.contains("\\t") {
        line.split("\\t").collect()
    } else {
        vec![line]
    }
}

pub fn parse_list_output(stdout: &str) -> Vec<RichTmuxSessionInfo> {
    let re_plain = Regex::new(r"(?i)^([^:]+):\s*(\d+)\s+windows?\b").unwrap();
    let re_attached = Regex::new(r"(?i)\battached\b").unwrap();
    let clean = strip_ansi(stdout);
    let mut sessions = Vec::new();
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        if let Some(c) = re_plain.captures(trimmed) {
            sessions.push(RichTmuxSessionInfo {
                name: c[1].trim().to_string(),
                windows: c[2].parse().unwrap_or(0),
                attached: re_attached.is_match(trimmed),
                created: 0,
                activity: String::new(),
                group: String::new(),
            });
            continue;
        }
        let parts = if trimmed.contains('|') && !trimmed.contains('\t') && !trimmed.contains("\\t") {
            trimmed.split('|').collect()
        } else {
            split_tmux_fields(trimmed)
        };
        if parts.len() >= 4 {
            sessions.push(RichTmuxSessionInfo {
                name: parts[0].trim().to_string(),
                windows: parts[1].trim().parse().unwrap_or(0),
                attached: parts[2].trim().parse::<u32>().is_ok_and(|n|n>0),
                created: parts[3].trim().parse().unwrap_or(0),
                activity: parts.get(4).copied().unwrap_or("").trim().to_string(),
                group: parts.get(5).copied().unwrap_or("").trim().to_string(),
            });
            continue;
        }
        if parts.len() == 1 && !trimmed.contains(':') {
            sessions.push(RichTmuxSessionInfo {
                name: trimmed.to_string(),
                windows: 0,
                attached: false,
                created: 0,
                activity: String::new(),
                group: String::new(),
            });
        }
    }
    sessions
}

pub fn parse_tmux_sessions(raw: &str) -> Vec<TmuxSessionInfo> {
    parse_list_output(raw)
        .into_iter()
        .map(|s| s.to_legacy())
        .collect()
}

pub fn parse_tmux_windows_plain(stdout: &str) -> Vec<TmuxWindowInfo> {
    let re_with_panes = Regex::new(r"(?i)^(\d+):\s*(.+?)(\*)?\s+\((\d+)\s+panes?\)").unwrap();
    let re_simple = Regex::new(r"^(\d+):\s*(.*?)(\*)?(?:\s+\[[^\]]+\]|\s*$)").unwrap();
    let mut windows = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        if let Some(c) = re_with_panes.captures(trimmed) {
            windows.push(TmuxWindowInfo {
                index: c[1].parse().unwrap_or(0),
                name: c[2].trim().to_string(),
                panes: c[4].parse().unwrap_or(0),
                active: c.get(3).is_some(),
                layout: String::new(),
            });
            continue;
        }
        if let Some(c) = re_simple.captures(trimmed) {
            windows.push(TmuxWindowInfo {
                index: c[1].parse().unwrap_or(0),
                name: c[2].trim().to_string(),
                panes: 0,
                active: c.get(3).is_some(),
                layout: String::new(),
            });
        }
    }
    windows
}

pub fn parse_tmux_windows(stdout: &str) -> Vec<TmuxWindowInfo> {
    let mut windows = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        let parts = split_tmux_fields(trimmed);
        if parts.len() < 4 {
            continue;
        }
        let Ok(index) = parts[0].parse::<u32>() else {
            continue;
        };
        windows.push(TmuxWindowInfo {
            index,
            name: parts[1].to_string(),
            panes: parts[2].parse().unwrap_or(0),
            active: parts[3] == "1",
            layout: parts.get(4).copied().unwrap_or("").to_string(),
        });
    }
    if !windows.is_empty() {
        return windows;
    }
    parse_tmux_windows_plain(stdout)
}

pub fn parse_tmux_windows_all(stdout: &str) -> Vec<TmuxWindowAllRow> {
    let mut windows = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        let parts = split_tmux_fields(trimmed);
        if parts.len() < 5 {
            continue;
        }
        let Ok(index) = parts[1].parse::<u32>() else {
            continue;
        };
        windows.push(TmuxWindowAllRow {
            session: parts[0].trim().to_string(),
            window: TmuxWindowInfo {
                index,
                name: parts[2].to_string(),
                panes: parts[3].parse().unwrap_or(0),
                active: parts[4] == "1",
                layout: parts.get(5).copied().unwrap_or("").to_string(),
            },
        });
    }
    windows
}

pub fn parse_tmux_windows_all_plain(stdout: &str, session_name: &str) -> Vec<TmuxWindowInfo> {
    let name = session_name.trim();
    let re = Regex::new(r"^([^:]+):\s*(\d+):\s*(.+)$").unwrap();
    let mut windows = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        let Some(c) = re.captures(trimmed) else {
            continue;
        };
        if c[1].trim() != name {
            continue;
        }
        let parsed = parse_tmux_windows_plain(&format!("{}: {}", &c[2], &c[3]));
        if let Some(w) = parsed.into_iter().next() {
            windows.push(w);
        }
    }
    windows
}

pub fn filter_windows_for_session(
    rows: &[TmuxWindowAllRow],
    session_name: &str,
) -> Vec<TmuxWindowInfo> {
    let name = session_name.trim();
    rows.iter()
        .filter(|r| r.session == name)
        .map(|r| r.window.clone())
        .collect()
}

pub fn parse_tmux_pane_row(parts: &[&str]) -> Option<TmuxPaneInfo> {
    if parts.len() < 5 {
        return None;
    }
    let index = parts[0].parse::<u32>().ok()?;
    let active = parts[3] == "1" || (parts.len() >= 7 && parts[parts.len() - 4] == "1");
    let pid = parts[4]
        .parse::<u32>()
        .ok()
        .filter(|&p| p > 0)
        .or_else(|| {
            if parts.len() >= 7 {
                parts[parts.len() - 3].parse::<u32>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    let width = parts
        .get(if parts.len() >= 7 {
            parts.len() - 2
        } else {
            5
        })
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let height = parts
        .get(if parts.len() >= 7 {
            parts.len() - 1
        } else {
            6
        })
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some(TmuxPaneInfo {
        index,
        title: parts[1].to_string(),
        command: parts[2].to_string(),
        active,
        pid,
        width,
        height,
    })
}

pub fn parse_tmux_panes_plain(stdout: &str) -> Vec<TmuxPaneInfo> {
    let re = Regex::new(r"^(\d+):\s*\[(\d+)x(\d+)\]").unwrap();
    let re_active = Regex::new(r"(?i)\bactive\b").unwrap();
    let mut panes = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        let Some(c) = re.captures(trimmed) else {
            continue;
        };
        panes.push(TmuxPaneInfo {
            index: c[1].parse().unwrap_or(0),
            title: String::new(),
            command: String::new(),
            active: re_active.is_match(trimmed) || trimmed.contains('*'),
            pid: 0,
            width: c[2].parse().unwrap_or(0),
            height: c[3].parse().unwrap_or(0),
        });
    }
    panes
}

pub fn parse_tmux_panes(stdout: &str) -> Vec<TmuxPaneInfo> {
    let mut panes = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_tmux_diagnostic_line(trimmed) {
            continue;
        }
        if let Some(row) = parse_tmux_pane_row(&split_tmux_fields(trimmed)) {
            panes.push(row);
        }
    }
    if !panes.is_empty() {
        return panes;
    }
    parse_tmux_panes_plain(stdout)
}

pub fn parse_tmux_clients(stdout: &str, session_name: Option<&str>) -> Vec<TmuxClientInfo> {
    let mut clients = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts = split_tmux_fields(trimmed);
        if parts.len() < 4 {
            continue;
        }
        if let Some(filter) = session_name {
            if parts[3] != filter {
                continue;
            }
        }
        clients.push(TmuxClientInfo {
            name: parts[0].to_string(),
            tty: parts[1].to_string(),
            activity: parts[2].to_string(),
            session: parts[3].to_string(),
        });
    }
    clients
}

pub fn parse_kubectl_pods(raw: &str) -> Vec<KubectlPodInfo> {
    if let Ok(rich) = parse_kubectl_pod_list(raw, now_epoch_ms() as i64) {
        return rich.into_iter().map(|p| p.to_legacy()).collect();
    }
    // Legacy custom-columns fallback for backwards compatibility with existing tests
    raw.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 6 {
                return None;
            }
            Some(KubectlPodInfo {
                namespace: cols[0].to_string(),
                name: cols[1].to_string(),
                ready: "0/0".into(),
                status: cols[2].to_string(),
                restarts: cols[3].parse::<u32>().unwrap_or(0),
                node: if cols[4] == "<none>" {
                    None
                } else {
                    Some(cols[4].to_string())
                },
                age: cols[5].to_string(),
            })
        })
        .collect()
}

// ===========================================================================
// Comprehensive Unit Tests (Ported from ALL Official SystemManager *.test.cjs)
// ===========================================================================

