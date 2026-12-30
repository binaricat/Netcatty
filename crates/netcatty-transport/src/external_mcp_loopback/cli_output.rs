//! Command-line presentation only. The stdio MCP relay forwards its own
//! protocol messages unchanged, without these CLI-specific aliases.
use serde_json::Value;

#[derive(Debug)]
pub(super) enum Output {
    Json,
    Text,
    Confirmation(String),
}

pub(super) fn commands(rows: &[&Value]) -> String {
    rows.iter()
        .filter_map(|row| row["command"].as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn first<'a>(row: &'a Value, keys: &[&str], fallback: &'a str) -> &'a str {
    keys.iter()
        .map(|k| text(row, k))
        .find(|s| !s.is_empty())
        .unwrap_or(fallback)
}

fn field(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}

fn alias(row: &mut Value, from: &str, to: &str) {
    if row.get(to).is_none() && row.get(from).is_some() {
        row[to] = row[from].clone();
    }
}

fn stat(v: &Value) -> Value {
    let mut row = serde_json::json!({});
    for key in [
        "name",
        "type",
        "size",
        "sizeKnown",
        "lastModified",
        "permissions",
    ] {
        let field = if key == "type" && v.get(key).is_none() {
            "kind"
        } else {
            key
        };
        if let Some(value) = v.get(field) {
            row[key] = value.clone();
        }
    }
    row
}

impl Output {
    /// Capture only the small confirmation string, before local paths become
    /// absolute for the server. Never copy note or file contents for this.
    pub(super) fn new(name: &str, args: &Value, json: bool) -> Self {
        if json {
            return Self::Json;
        }
        let path = text(args, "path");
        let remote = text(args, "remotePath");
        let local = text(args, "localPath");
        Self::Confirmation(match name {
            "cancel" | "resume" => {
                // Only the launcher assigns the chat. Never send this label
                // back as a scope or accept a scope override in CLI flags.
                let chat = std::env::var("NETCATTY_CLI_CHAT_SESSION_ID").unwrap_or_default();
                let action = if name == "cancel" {
                    "cancelled"
                } else {
                    "resumed"
                };
                if chat.is_empty() || chat.chars().any(char::is_control) {
                    format!("Chat session {action}.")
                } else {
                    format!("Chat session {chat} {action}.")
                }
            }
            "sftp_upload" => format!("Uploaded {local} -> {remote}."),
            "sftp_download" => format!("Downloaded {remote} -> {local}."),
            "sftp_write_file" => format!("Wrote {path}."),
            "sftp_delete" => format!("Deleted {path}."),
            "sftp_mkdir" => format!("Created {path}."),
            "sftp_chmod" => format!("Changed mode of {path} to {}.", field(&args["mode"])),
            "sftp_rename" => format!(
                "Renamed {} -> {}.",
                text(args, "oldPath"),
                text(args, "newPath")
            ),
            _ => return Self::Text,
        })
    }

    pub(super) fn render(self, name: &str, mut value: Value) -> String {
        if let Self::Confirmation(message) = self {
            return format!("{message}\n");
        }
        // Keep existing GPUI keys for current API clients alongside the
        // Electron aliases used by shell scripts and the shipped skill.
        if value.is_object() {
            match name {
                "session" if value.get("host").is_none() => {
                    value["host"] = value.clone();
                    value["ok"] = true.into();
                }
                "get_environment" | "terminal_execute" if value.get("ok").is_none() => {
                    value["ok"] = true.into()
                }
                "sftp_home" => alias(&mut value, "path", "homeDir"),
                "sftp_stat" if value.get("stat").is_none() => value["stat"] = stat(&value),
                "sftp_list" => {
                    if let Some(entries) = value["entries"].as_array_mut() {
                        for row in entries {
                            alias(row, "kind", "type");
                            alias(row, "mode", "permissions");
                            alias(row, "modified", "lastModified");
                        }
                    }
                }
                _ => {}
            }
        }
        if matches!(self, Self::Json) {
            return format!("{value}\n");
        }
        match name {
            "sftp_home" => format!("{}\n", text(&value, "homeDir")),
            "sftp_stat" => format!(
                "{}\n",
                serde_json::to_string_pretty(&value["stat"]).unwrap()
            ),
            "sftp_read_file" => {
                let content = text(&value, "content");
                if content.ends_with('\n') {
                    content.to_owned()
                } else {
                    format!("{content}\n")
                }
            }
            "sftp_list" => list(&value),
            "terminal_execute" => execution(&value),
            "terminal_start" | "terminal_poll" | "terminal_stop" => job(&value),
            "status" => status(&value),
            "session" => session(&value["host"]),
            "get_environment" => environment(&value),
            _ => format!("{value}\n"),
        }
    }
}

fn list(value: &Value) -> String {
    let Some(entries) = value["entries"].as_array().filter(|e| !e.is_empty()) else {
        return "No entries.\n".into();
    };
    let mut out = "Type\tName\tSize\tPermissions\tModified\n".to_owned();
    for row in entries {
        // The bridge formats list sizes as strings. The MCP backend keeps
        // byte counts numeric for JSON consumers, including zero-byte files.
        let size = if row["size"].is_u64() && row.get("kind").is_some() {
            format!("{} bytes", row["size"])
        } else if row["size"] == 0 {
            String::new()
        } else {
            field(&row["size"])
        };
        out.push_str(&format!(
            "{}\t{}\t{size}\t{}\t{}\n",
            first(row, &["type"], "file"),
            text(row, "name"),
            field(&row["permissions"]),
            field(&row["lastModified"])
        ));
    }
    out
}

fn execution(value: &Value) -> String {
    let mut parts = Vec::new();
    for (key, prefix) in [("stdout", ""), ("stderr", "[stderr] ")] {
        let s = text(value, key);
        if !s.is_empty() {
            parts.push(format!("{prefix}{}", s.strip_suffix('\n').unwrap_or(s)));
        }
    }
    if !value["exitCode"].is_null() {
        parts.push(format!("[exit code: {}]", field(&value["exitCode"])));
    }
    if parts.is_empty() {
        return "[no output]\n".into();
    }
    format!("{}\n", parts.join("\n"))
}

fn session(host: &Value) -> String {
    let mut out = String::new();
    for (label, key, default) in [
        ("Session", "sessionId", ""),
        ("Label", "label", "(unnamed)"),
        ("Hostname", "hostname", ""),
        ("Protocol", "protocol", "unknown"),
        ("OS", "os", ""),
        ("Username", "username", ""),
        ("Shell Type", "shellType", ""),
        ("Device Type", "deviceType", ""),
    ] {
        out.push_str(&format!("{label}: {}\n", first(host, &[key], default)));
    }
    out.push_str(&format!("Connected: {}\n", host["connected"] != false));
    out
}

fn environment(value: &Value) -> String {
    let hosts = value["hosts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let count = value["hostCount"].as_u64().unwrap_or(hosts.len() as u64);
    let mut out = format!(
        "Environment: {}\nHosts: {count}\n\n",
        first(value, &["environment"], "netcatty-terminal")
    );
    if hosts.is_empty() {
        out.push_str("No hosts are available in the current scope.\n");
    }
    for host in hosts {
        let state = if host["connected"] == false {
            "disconnected"
        } else {
            "connected"
        };
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{state}\n",
            text(host, "sessionId"),
            first(host, &["label", "hostname"], "(unnamed)"),
            first(host, &["protocol"], "unknown"),
            first(host, &["os", "deviceType", "shellType"], "unknown")
        ));
    }
    out
}

fn job(v: &Value) -> String {
    let mut lines = vec![
        format!("Job: {}", text(v, "jobId")),
        format!("Session: {}", text(v, "sessionId")),
        format!("Status: {}", first(v, &["status"], "unknown")),
    ];
    for (key, label) in [("startedAt", "Started"), ("updatedAt", "Updated")] {
        let date = v[key]
            .as_i64()
            .filter(|ms| *ms != 0)
            .and_then(chrono::DateTime::from_timestamp_millis)
            .or_else(|| text(v, key).parse::<chrono::DateTime<chrono::Utc>>().ok());
        if let Some(date) = date {
            lines.push(format!(
                "{label}: {}",
                date.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            ));
        }
    }
    if v["exitCode"].is_number() {
        lines.push(format!("Exit Code: {}", v["exitCode"]));
    }
    if !text(v, "error").is_empty() {
        lines.push(format!("Error: {}", text(v, "error")));
    }
    let output = text(v, "output");
    if !output.is_empty() {
        lines.push(String::new());
        lines.push(output.strip_suffix('\n').unwrap_or(output).to_owned());
    }
    lines.push(String::new());
    lines.join("\n")
}

fn status(v: &Value) -> String {
    // A plain MCP handshake can omit the desktop RPC's optional counters.
    let mut s = format!(
        "Netcatty Tool Status\nPermission Mode: {}\n",
        first(v, &["permissionMode"], "unknown")
    );
    for (label, key) in [
        ("Command Timeout (ms)", "commandTimeoutMs"),
        ("Max Iterations", "maxIterations"),
        ("Sessions", "sessionCount"),
        ("Scoped Contexts", "scopedContextCount"),
        ("Active Executions", "activeExecutionCount"),
        ("Active Chat Execution Locks", "activeChatExecutionCount"),
        ("Pending Approvals", "pendingApprovalCount"),
    ] {
        let value = if v[key].is_null() {
            "unknown".to_owned()
        } else {
            field(&v[key])
        };
        s.push_str(&format!("{label}: {value}\n"));
    }
    s.push_str(&format!(
        "Discovery File: {}\n",
        first(v, &["discoveryFilePath"], "(none)")
    ));
    s
}
