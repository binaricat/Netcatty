use super::*;

/// Tailwind `violet-300`, used by Electron's script artifact icons.
pub(super) const VIOLET_300: u32 = 0xC4B5FD;
pub(super) const SKY_400: u32 = 0x38BDF8;
pub(super) const SKY_300: u32 = 0x7DD3FC;

pub(super) const MCP_TOOL_NAME_PREFIX: &str = "mcp__";

pub const KNOWN_ARTIFACT_TOOL_NAMES: &[&str] = &[
    "terminal_read_context",
    "remote_desktop_read_screen",
    "remote_desktop_act",
    "vault_notes_create",
    "vault_notes_update",
    "vault_notes_get",
    "vault_notes_list",
    "vault_notes_delete",
    "vault_notes_import",
    "vault_hosts_create",
    "vault_hosts_import",
    "vault_hosts_list",
    "host_get",
    "snippets_list",
    "snippets_get",
    "snippets_create",
    "snippets_update",
    "snippets_delete",
    "snippets_run",
    "scripts_list",
    "scripts_get",
    "scripts_create",
    "scripts_update",
    "scripts_delete",
    "scripts_run",
    "scripts_reference",
    "scripts_runs_list",
    "scripts_run_stop",
    "scripts_run_pause",
    "scripts_run_resume",
    "scripts_targets_set",
];

pub(super) static CLI_ARTIFACT_TOOL_NAMES: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| {
        HashMap::from([
            ("vault host get", "host_get"),
            ("notes list", "vault_notes_list"),
            ("notes get", "vault_notes_get"),
            ("notes create", "vault_notes_create"),
            ("notes update", "vault_notes_update"),
            ("notes delete", "vault_notes_delete"),
            ("notes import", "vault_notes_import"),
        ])
    });

pub(super) static CLI_FLAGS_WITHOUT_VALUES: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| HashSet::from(["--json", "--content-stdin", "--documents-stdin"]));

pub(super) static VALID_BI_CHART_TYPES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "bar",
        "horizontal-bar",
        "stacked-bar",
        "line",
        "area",
        "pie",
        "donut",
        "scatter",
        "funnel",
        "combo",
    ])
});

pub(super) static VAULT_ARTIFACT_TOOL_NAMES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "vault_notes_create",
        "vault_notes_update",
        "vault_notes_get",
        "vault_notes_list",
        "vault_notes_import",
        "vault_hosts_create",
        "vault_hosts_import",
        "vault_hosts_list",
        "host_get",
        "snippets_list",
        "snippets_get",
        "snippets_create",
        "snippets_update",
        "snippets_delete",
        "snippets_run",
        "scripts_list",
        "scripts_get",
        "scripts_create",
        "scripts_update",
        "scripts_delete",
        "scripts_run",
        "scripts_reference",
        "scripts_runs_list",
        "scripts_run_stop",
        "scripts_run_pause",
        "scripts_run_resume",
        "scripts_targets_set",
    ])
});

// ---------------------------------------------------------------------------
// 1. Tool artifact name normalization & CLI inference (`toolArtifactNames.ts`)
// ---------------------------------------------------------------------------

pub fn normalize_artifact_tool_name(tool_name: Option<&str>) -> Option<String> {
    let trimmed = tool_name?.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.starts_with(MCP_TOOL_NAME_PREFIX) {
        let last = trimmed.split("__").filter(|s| !s.is_empty()).last();
        return Some(last.unwrap_or(trimmed).to_string());
    }

    for &candidate in KNOWN_ARTIFACT_TOOL_NAMES {
        if trimmed.ends_with(&format!("_{candidate}"))
            || trimmed.ends_with(&format!("-{candidate}"))
        {
            return Some(candidate.to_string());
        }
    }

    Some(trimmed.to_string())
}

pub(super) fn read_command_string(args: Option<&Value>) -> Option<String> {
    let raw = args?.get("command")?;
    if let Some(s) = raw.as_str() {
        return (!s.is_empty()).then(|| s.to_string());
    }
    let arr = raw.as_array()?;
    if arr.is_empty() {
        return None;
    }
    let parts: Vec<String> = arr
        .iter()
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .collect();
    let is_shell_wrap = parts.len() >= 3
        && matches!(
            parts[0].rsplit('/').next(),
            Some("sh" | "bash" | "zsh" | "fish" | "ash" | "dash")
        )
        && matches!(parts[1].as_str(), "-c" | "-lc");
    if is_shell_wrap {
        let last = parts.last()?.clone();
        (!last.is_empty()).then_some(last)
    } else {
        Some(parts.join(" "))
    }
}

pub(super) fn unwrap_shell_command(command: &str) -> String {
    static SHELL_PREFIX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:\S*/)?(?:sh|bash|zsh|fish|ash|dash)\s+-l?c\s+").unwrap());
    if let Some(m) = SHELL_PREFIX.find(command) {
        let rest = command[m.end()..].trim_end();
        if rest.len() >= 2 {
            let bytes = rest.as_bytes();
            let first = bytes[0];
            let last = bytes[bytes.len() - 1];
            if (first == b'\'' || first == b'"') && first == last {
                return rest[1..rest.len() - 1].to_string();
            }
        }
    }
    command.to_string()
}

pub(super) fn strip_wrapping_quote(value: &str) -> &str {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if first == last && (first == b'"' || first == b'\'') {
            return &trimmed[1..trimmed.len() - 1];
        }
    }
    trimmed
}

pub(super) fn collect_cli_command_words(after_cli: &str) -> Vec<String> {
    static PARTS_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?:[^\s"'\\]|\\.|"(?:\\.|[^"\\])*"|'[^']*')+"#).unwrap());
    let parts: Vec<&str> = PARTS_RE.find_iter(after_cli).map(|m| m.as_str()).collect();
    let mut words = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i];
        if part.starts_with('-') {
            if !CLI_FLAGS_WITHOUT_VALUES.contains(part) {
                if let Some(next) = parts.get(i + 1) {
                    if !next.starts_with('-') {
                        i += 1;
                    }
                }
            }
            i += 1;
            continue;
        }
        words.push(part.to_string());
        let joined = words.join(" ");
        if CLI_ARTIFACT_TOOL_NAMES.contains_key(joined.as_str()) || words.len() == 3 {
            break;
        }
        i += 1;
    }
    words
}

pub fn infer_artifact_tool_name_from_cli_args(args: Option<&Value>) -> Option<String> {
    static CLI_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:^|\s|["'])(?:\S*[\\/])?netcatty-tool-cli(?:\.(?:cjs|cmd))?(?:["'\s]|$)"#)
            .unwrap()
    });
    let command = read_command_string(args)?;
    let unwrapped = unwrap_shell_command(&command);
    let m = CLI_RE.find(&unwrapped)?;
    let after_raw = &unwrapped[m.end()..];
    let after_cli = strip_wrapping_quote(after_raw)
        .trim_start_matches(|c| c == '"' || c == '\'')
        .trim_start();
    let key = collect_cli_command_words(after_cli).join(" ");
    CLI_ARTIFACT_TOOL_NAMES
        .get(key.as_str())
        .map(|s| (*s).to_string())
}

/// Official `ChatMessageList.tsx:605-608` precedence for resolving `artifactToolName`.
pub fn resolve_artifact_tool_name(
    args: Option<&Value>,
    result_tool_name: Option<&str>,
    paired_tool_name: Option<&str>,
) -> Option<String> {
    infer_artifact_tool_name_from_cli_args(args)
        .or_else(|| normalize_artifact_tool_name(result_tool_name))
        .or_else(|| normalize_artifact_tool_name(paired_tool_name))
}

// ---------------------------------------------------------------------------
// 2. MCP text envelope unwrapping (`toolArtifactResultPayload.ts`)
// ---------------------------------------------------------------------------

pub(super) fn looks_like_json(value: &str) -> bool {
    let t = value.trim();
    t.starts_with('{') || t.starts_with('[')
}

pub(super) fn unwrap_mcp_text_envelope(value: &Value) -> Value {
    if let Some(arr) = value.as_array() {
        if let Some(text) = arr.iter().find_map(|entry| {
            let obj = entry.as_object()?;
            (obj.get("type").and_then(Value::as_str) == Some("text"))
                .then(|| obj.get("text").and_then(Value::as_str))
                .flatten()
        }) {
            return Value::String(text.to_string());
        }
        return value.clone();
    }

    if let Some(obj) = value.as_object() {
        if obj.get("type").and_then(Value::as_str) == Some("text") {
            if let Some(text) = obj.get("text").and_then(Value::as_str) {
                return Value::String(text.to_string());
            }
        }
        if let Some(content) = obj.get("content") {
            if content.is_array() {
                return unwrap_mcp_text_envelope(content);
            }
            if let Some(s) = content.as_str().filter(|s| looks_like_json(s)) {
                return Value::String(s.to_string());
            }
        }
        if let Some(s) = obj
            .get("detailedContent")
            .and_then(Value::as_str)
            .filter(|s| looks_like_json(s))
        {
            return Value::String(s.to_string());
        }
        if let Some(contents) = obj.get("contents").filter(|v| v.is_array()) {
            return unwrap_mcp_text_envelope(contents);
        }
    }

    value.clone()
}

pub fn parse_result_payload(result: &Value) -> Option<serde_json::Map<String, Value>> {
    if result.is_null() {
        return None;
    }
    let unwrapped = unwrap_mcp_text_envelope(result);
    if let Some(s) = unwrapped.as_str() {
        let parsed = serde_json::from_str::<Value>(s).ok()?;
        return parse_result_payload(&parsed);
    }
    unwrapped.as_object().cloned()
}

pub fn parse_result_payload_str(result: &str) -> Option<serde_json::Map<String, Value>> {
    parse_result_payload(&Value::String(result.to_string()))
}

// ---------------------------------------------------------------------------
// 3. Artifact Parsers (Plugin -> RemoteDesktop -> Terminal -> Vault)
// ---------------------------------------------------------------------------

pub(super) fn read_non_empty(value: Option<&Value>, max_len: usize) -> Option<String> {
    let s = value?.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    Some(s.chars().take(max_len).collect())
}

pub(super) fn read_str(value: Option<&Value>) -> Option<String> {
    let s = value?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

pub(super) fn read_num(value: Option<&Value>) -> Option<i64> {
    value?
        .as_i64()
        .or_else(|| value?.as_f64().map(|f| f as i64))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginKpi {
    pub label: String,
    pub value: String,
    pub delta: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginToolArtifact {
    BiChart {
        plugin_id: String,
        title: String,
        subtitle: Option<String>,
        chart_type: String,
        kpis: Vec<PluginKpi>,
        sql: Option<String>,
    },
    SqlResult {
        plugin_id: String,
        title: Option<String>,
        sql: String,
        columns: Vec<String>,
        row_count: usize,
        total_rows: Option<usize>,
        duration_ms: Option<u64>,
    },
}

pub fn parse_plugin_tool_artifact(
    tool_name: &str,
    result: &str,
    is_error: bool,
) -> Option<PluginToolArtifact> {
    static QUALIFIED_PLUGIN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^plugin_[0-9a-f]{6}_([a-z][a-z0-9_]{0,47})$").unwrap());
    if is_error {
        return None;
    }
    let caps = QUALIFIED_PLUGIN_RE.captures(tool_name.trim())?;
    let expected_suffix = caps.get(1)?.as_str();

    let payload = parse_result_payload_str(result)?;
    let artifact = payload.get("_netcattyArtifact")?.as_object()?;
    let plugin_id = read_non_empty(artifact.get("_netcattyPluginId"), 160)?;
    let source_tool = read_non_empty(artifact.get("_netcattyToolName"), 64)?;
    if source_tool != expected_suffix {
        return None;
    }

    match artifact.get("kind").and_then(Value::as_str)? {
        "bi-chart" => {
            let chart_spec = artifact.get("chartSpec")?.as_object()?;
            let chart_type = chart_spec.get("type")?.as_str()?;
            if !VALID_BI_CHART_TYPES.contains(chart_type) {
                return None;
            }
            let has_series = chart_spec
                .get("series")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let has_points = chart_spec
                .get("points")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !has_series && !has_points {
                return None;
            }
            let title = read_non_empty(artifact.get("title"), 140)
                .or_else(|| read_non_empty(chart_spec.get("title"), 140))
                .unwrap_or_else(|| "BI Chart".to_string());
            let subtitle = read_non_empty(artifact.get("subtitle"), 180)
                .or_else(|| read_non_empty(chart_spec.get("subtitle"), 180));
            let mut kpis = Vec::new();
            if let Some(arr) = artifact.get("kpis").and_then(Value::as_array) {
                for item in arr.iter().take(4) {
                    if let Some(obj) = item.as_object() {
                        if let (Some(label), Some(value)) = (
                            read_non_empty(obj.get("label"), 64),
                            read_non_empty(obj.get("value"), 64),
                        ) {
                            kpis.push(PluginKpi {
                                label,
                                value,
                                delta: read_non_empty(obj.get("delta"), 32),
                            });
                        }
                    }
                }
            }
            Some(PluginToolArtifact::BiChart {
                plugin_id,
                title,
                subtitle,
                chart_type: chart_type.to_string(),
                kpis,
                sql: read_non_empty(artifact.get("sql"), 8000),
            })
        }
        "sql-result" => {
            let sql = read_non_empty(artifact.get("sql"), 8000)?;
            let columns: Vec<String> = artifact
                .get("columns")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .take(32)
                        .map(|c| {
                            c.as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| c.to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            let rows_len = artifact
                .get("rows")
                .and_then(Value::as_array)
                .map_or(0, |a| a.len().min(50));
            let row_count = read_num(artifact.get("rowCount"))
                .map(|n| n.max(0) as usize)
                .unwrap_or(rows_len);
            let total_rows =
                read_num(artifact.get("totalRows")).map(|n| (n.max(0) as usize).max(row_count));
            let duration_ms = read_num(artifact.get("durationMs")).map(|n| n.max(0) as u64);
            Some(PluginToolArtifact::SqlResult {
                plugin_id,
                title: read_non_empty(artifact.get("title"), 140),
                sql,
                columns,
                row_count,
                total_rows,
                duration_ms,
            })
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteDesktopToolArtifact {
    Screen {
        session_id: String,
        host_label: Option<String>,
        width: i64,
        height: i64,
        protocol: Option<String>,
    },
    Act {
        session_id: String,
        host_label: Option<String>,
        summary: String,
        completed_actions: i64,
        total_actions: i64,
    },
    Error {
        message: String,
    },
}

pub fn parse_remote_desktop_tool_artifact(
    tool_name: &str,
    result: &str,
    args: Option<&Value>,
    is_error: bool,
) -> Option<RemoteDesktopToolArtifact> {
    let normalized = normalize_artifact_tool_name(Some(tool_name))?;
    if normalized != "remote_desktop_read_screen" && normalized != "remote_desktop_act" {
        return None;
    }
    let is_screen = normalized == "remote_desktop_read_screen";
    let Some(payload) = parse_result_payload_str(result) else {
        if is_error {
            let msg = if result.trim().is_empty() {
                if is_screen {
                    "Remote desktop screen capture failed."
                } else {
                    "Remote desktop action failed."
                }
            } else {
                result.trim()
            };
            return Some(RemoteDesktopToolArtifact::Error {
                message: msg.to_string(),
            });
        }
        return None;
    };
    if payload.get("ok") == Some(&Value::Bool(false))
        || payload.get("isError") == Some(&Value::Bool(true))
        || payload.get("error").and_then(Value::as_str).is_some()
    {
        return Some(RemoteDesktopToolArtifact::Error {
            message: read_str(payload.get("error")).unwrap_or_else(|| {
                if is_screen {
                    "Remote desktop screen capture failed.".into()
                } else {
                    "Remote desktop action failed.".into()
                }
            }),
        });
    }
    let session_id = read_str(payload.get("sessionId"))
        .or_else(|| read_str(args.and_then(|a| a.get("sessionId"))))?;
    let host_label =
        read_str(payload.get("hostLabel")).or_else(|| read_str(payload.get("hostname")));
    if is_screen {
        let width = read_num(payload.get("width"))?;
        let height = read_num(payload.get("height"))?;
        return Some(RemoteDesktopToolArtifact::Screen {
            session_id,
            host_label,
            width,
            height,
            protocol: read_str(payload.get("protocol")),
        });
    }
    let summary =
        read_str(payload.get("summary")).unwrap_or_else(|| "Remote desktop actions".into());
    let completed = read_num(payload.get("completedActions")).unwrap_or(0);
    let total = read_num(payload.get("totalActions")).unwrap_or(completed);
    Some(RemoteDesktopToolArtifact::Act {
        session_id,
        host_label,
        summary,
        completed_actions: completed,
        total_actions: total,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalToolArtifact {
    Context {
        session_id: String,
        label: Option<String>,
        range: String,
        start_line: i64,
        end_line: i64,
        total_lines: i64,
        returned_lines: i64,
    },
    Error {
        message: String,
    },
}

pub fn parse_terminal_tool_artifact(tool_name: &str, result: &str) -> Option<TerminalToolArtifact> {
    let normalized = normalize_artifact_tool_name(Some(tool_name))?;
    if normalized != "terminal_read_context" {
        return None;
    }
    let payload = parse_result_payload_str(result)?;
    if payload.get("ok") == Some(&Value::Bool(false))
        || payload.get("isError") == Some(&Value::Bool(true))
        || payload.get("error").and_then(Value::as_str).is_some()
    {
        return Some(TerminalToolArtifact::Error {
            message: read_str(payload.get("error"))
                .unwrap_or_else(|| "Terminal context read failed.".into()),
        });
    }
    let session_id = read_str(payload.get("sessionId"))?;
    let total_lines = read_num(payload.get("totalLines"))?;
    let start_line = read_num(payload.get("startLine"))?;
    let end_line = read_num(payload.get("endLine"))?;
    let returned_lines = read_num(payload.get("returnedLines"))?;
    Some(TerminalToolArtifact::Context {
        session_id,
        label: read_str(payload.get("label")),
        range: read_str(payload.get("range")).unwrap_or_else(|| "viewport".into()),
        start_line,
        end_line,
        total_lines,
        returned_lines,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultToolArtifact {
    Note {
        note_id: String,
        title: String,
        group: Option<String>,
        tool_name: String,
    },
    Host {
        host_id: String,
        label: String,
        hostname: String,
        port: Option<u32>,
    },
    HostsBatch {
        added_count: usize,
        dry_run: bool,
        preview: Vec<String>,
        tool_name: String,
    },
    Summary {
        section: &'static str,
        count: usize,
        tool_name: String,
    },
    Snippet {
        snippet_id: String,
        label: String,
        package: Option<String>,
        tool_name: String,
    },
    Script {
        script_id: String,
        label: String,
        package: Option<String>,
        language: Option<String>,
        tool_name: String,
    },
    Deleted {
        kind: &'static str,
        id: String,
    },
    ScriptRun {
        script_id: String,
        run_id: String,
        status: Option<String>,
    },
    ScriptRuns {
        count: usize,
    },
    ScriptAction {
        action: &'static str,
        run_id: String,
    },
    SnippetRun {
        snippet_id: String,
        command: Option<String>,
    },
    ScriptReference,
    Error {
        message: String,
    },
}

pub fn parse_vault_tool_artifact(tool_name: &str, result: &str) -> Option<VaultToolArtifact> {
    let normalized = normalize_artifact_tool_name(Some(tool_name))?;
    if !VAULT_ARTIFACT_TOOL_NAMES.contains(normalized.as_str()) {
        return None;
    }
    let payload = parse_result_payload_str(result)?;
    if payload.get("ok") == Some(&Value::Bool(false))
        || payload.get("isError") == Some(&Value::Bool(true))
    {
        return Some(VaultToolArtifact::Error {
            message: read_str(payload.get("error")).unwrap_or_else(|| "Operation failed.".into()),
        });
    }

    let tool_name = normalized.clone();
    match normalized.as_str() {
        "vault_notes_create" | "vault_notes_update" | "vault_notes_get" => {
            let note = payload.get("note")?.as_object()?;
            Some(VaultToolArtifact::Note {
                note_id: read_str(note.get("id"))?,
                title: read_str(note.get("title"))?,
                group: read_str(note.get("group")),
                tool_name,
            })
        }
        "vault_notes_list" => {
            let count = payload
                .get("notes")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Some(VaultToolArtifact::Summary {
                section: "notes",
                count,
                tool_name,
            })
        }
        "vault_notes_import" => {
            let notes = payload.get("notes").and_then(Value::as_array);
            if let Some(arr) = notes.filter(|a| a.len() == 1) {
                if let Some(note) = arr[0].as_object() {
                    if let (Some(note_id), Some(title)) =
                        (read_str(note.get("id")), read_str(note.get("title")))
                    {
                        return Some(VaultToolArtifact::Note {
                            note_id,
                            title,
                            group: read_str(note.get("group")),
                            tool_name,
                        });
                    }
                }
            }
            let count = read_num(payload.get("importedCount"))
                .map(|n| n.max(0) as usize)
                .unwrap_or_else(|| notes.map_or(0, Vec::len));
            (count > 0).then_some(VaultToolArtifact::Summary {
                section: "notes",
                count,
                tool_name,
            })
        }
        "vault_hosts_list" => {
            let count = payload
                .get("hosts")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Some(VaultToolArtifact::Summary {
                section: "hosts",
                count,
                tool_name,
            })
        }
        "host_get" => {
            let host = payload.get("host")?.as_object()?;
            let hostname = read_str(host.get("hostname"))?;
            Some(VaultToolArtifact::Host {
                host_id: read_str(host.get("id"))?,
                label: read_str(host.get("label")).unwrap_or_else(|| hostname.clone()),
                hostname,
                port: read_num(host.get("port"))
                    .filter(|port| *port > 0)
                    .map(|port| port as u32),
            })
        }
        "vault_hosts_create" | "vault_hosts_import" => {
            let preview_len = payload
                .get("previewHosts")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let dry_run = payload.get("dryRun") == Some(&Value::Bool(true));
            let added = read_num(payload.get("addedCount"))
                .or_else(|| {
                    dry_run
                        .then(|| read_num(payload.get("validCount")))
                        .flatten()
                })
                .map(|n| n.max(0) as usize)
                .unwrap_or(preview_len);
            if added == 0 && preview_len == 0 {
                return None;
            }
            let preview = payload
                .get("previewHosts")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |hosts| {
                    hosts
                        .iter()
                        .filter_map(|host| {
                            let host = host.as_object()?;
                            read_str(host.get("label")).or_else(|| read_str(host.get("hostname")))
                        })
                        .collect()
                });
            Some(VaultToolArtifact::HostsBatch {
                added_count: added,
                dry_run,
                preview,
                tool_name,
            })
        }
        "snippets_list" => {
            let count = payload
                .get("snippets")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Some(VaultToolArtifact::Summary {
                section: "snippets",
                count,
                tool_name,
            })
        }
        "snippets_get" | "snippets_create" | "snippets_update" => {
            let snip = payload.get("snippet")?.as_object()?;
            Some(VaultToolArtifact::Snippet {
                snippet_id: read_str(snip.get("id"))?,
                label: read_str(snip.get("label"))?,
                package: read_str(snip.get("package")),
                tool_name,
            })
        }
        "snippets_delete" => Some(VaultToolArtifact::Deleted {
            kind: "snippet",
            id: read_str(payload.get("snippetId"))?,
        }),
        "scripts_list" => {
            let count = payload
                .get("scripts")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Some(VaultToolArtifact::Summary {
                section: "scripts",
                count,
                tool_name,
            })
        }
        "scripts_get" | "scripts_create" | "scripts_update" | "scripts_targets_set" => {
            let script = payload.get("script")?.as_object()?;
            Some(VaultToolArtifact::Script {
                script_id: read_str(script.get("id"))?,
                label: read_str(script.get("label"))?,
                package: read_str(script.get("package")),
                language: read_str(script.get("language")),
                tool_name,
            })
        }
        "scripts_delete" => Some(VaultToolArtifact::Deleted {
            kind: "script",
            id: read_str(payload.get("scriptId"))?,
        }),
        "scripts_run" => Some(VaultToolArtifact::ScriptRun {
            script_id: read_str(payload.get("snippetId"))
                .or_else(|| read_str(payload.get("scriptId")))?,
            run_id: read_str(payload.get("runId"))?,
            status: read_str(payload.get("status")),
        }),
        "scripts_runs_list" => {
            let count = payload
                .get("runs")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Some(VaultToolArtifact::ScriptRuns { count })
        }
        "snippets_run" => Some(VaultToolArtifact::SnippetRun {
            snippet_id: read_str(payload.get("snippetId"))?,
            command: read_str(payload.get("command")),
        }),
        "scripts_reference" => Some(VaultToolArtifact::ScriptReference),
        "scripts_run_stop" => script_run_action(&payload, "stop"),
        "scripts_run_pause" => script_run_action(&payload, "pause"),
        "scripts_run_resume" => script_run_action(&payload, "resume"),
        _ => None,
    }
}

