//! `vault_hosts_import` (`vault.host.import`) and `vault_notes_import` (`vault.note.import`).
//!
//! Ported from `infrastructure/ai/vaultAgentBridgeClient.ts` (`host.import`, `note.import`)
//! and `domain/vaultImport.ts` (`resolveVaultImportFormat`, `detectVaultImportFormat`).

use netcatty_domain::importers::ImportFormat;
use netcatty_domain::models::MarkdownImportPayload;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

use crate::runtime::vault_runtime::VaultRuntime;

use netcatty_catty_read::{host_metadata, note_summary};

const MAX_NOTE_IMPORT_DOCUMENTS: usize = 20;
const MAX_NOTE_IMPORT_CHARS: usize = 512_000;

fn error(text: impl Into<String>) -> Value {
    json!({"ok": false, "error": text.into()})
}

/// Official `parseOptionalBoolean` (`capabilityTools.ts:283-292`).
fn optional_bool(value: Option<&Value>, default: bool) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => true,
            "false" | "0" | "no" => false,
            _ => default,
        },
        _ => default,
    }
}

/// Official `resolveVaultImportFormat` (`vaultAgentBridgeClient.ts:243-253`).
/// `Ok(None)` means `auto`.
fn resolve_format(raw: Option<&Value>) -> Result<Option<ImportFormat>, String> {
    let format = raw
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if format.is_empty() {
        return Err("format is required.".to_string());
    }
    Ok(match format.as_str() {
        "auto" => None,
        "csv" => Some(ImportFormat::Csv),
        "putty" => Some(ImportFormat::PuttyReg),
        "mobaxterm" => Some(ImportFormat::MobaxtermIni),
        "securecrt" => Some(ImportFormat::SecureCrt),
        "finalshell" => Some(ImportFormat::FinalShell),
        "ssh_config" => Some(ImportFormat::OpenSshConfig),
        "rdp" => Some(ImportFormat::RdpFile),
        other => {
            return Err(format!(
                "Unsupported format \"{other}\". Use csv, putty, mobaxterm, securecrt, ssh_config, or auto."
            ));
        }
    })
}

fn format_name(format: ImportFormat) -> &'static str {
    match format {
        ImportFormat::Csv => "csv",
        ImportFormat::PuttyReg => "putty",
        ImportFormat::MobaxtermIni => "mobaxterm",
        ImportFormat::SecureCrt => "securecrt",
        ImportFormat::FinalShell => "finalshell",
        ImportFormat::OpenSshConfig => "ssh_config",
        ImportFormat::RdpFile => "rdp",
        ImportFormat::NetcattyJson => "netcatty_json",
    }
}

static RDP_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^(?:full address|alternate full address):s:").expect("rdp header regex")
});
static PUTTY_REGISTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)Windows Registry Editor Version|\\Software\\SimonTatham\\PuTTY\\Sessions")
        .expect("putty regex")
});
static MOBA_SECTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^\[Bookmarks(?:_\d+)?\]\s*$").expect("moba section regex"));
static MOBA_SUBREP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^SubRep=.*$").expect("moba subrep regex"));
static MOBA_IMGNUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^ImgNum=\d+\s*$").expect("moba imgnum regex"));
static MOBA_SESSION_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^[^=\r\n]+=\s*(?:; logout)?\s*#\d+#\d+%[^%\r\n]+%\d+")
        .expect("moba session regex")
});
static MOBA_MISC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^\[Misc\]\s*$").expect("moba misc regex"));
static MOBA_FULL_CONFIG_PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^SessionP=|^\[Passwords\]\s*$|^\[Credentials\]\s*$")
        .expect("moba full config regex")
});
static MOBA_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[MobaXterm\]").expect("moba marker regex"));
static SSH_HOST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^Host\s+").expect("ssh host regex"));
static SSH_HOSTNAME_OR_USER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s+(?:HostName|User)\s+").expect("ssh keyword regex"));
static SECURECRT_HOSTNAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^S:"Hostname""#).expect("securecrt hostname regex"));
static SECURECRT_USERNAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^S:"Username""#).expect("securecrt username regex"));
static SECURECRT_SESSIONS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)D:"\[Sessions\]"#).expect("securecrt sessions regex"));
static CSV_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)hostname|host(name)?|server").expect("csv header regex"));

/// Official `detectVaultImportFormat` (`vaultImport.ts:1839-1905`).
pub(super) fn detect_format(text: &str) -> Option<ImportFormat> {
    let input = text.trim();
    if input.is_empty() {
        return None;
    }
    if RDP_HEADER.is_match(input) {
        return Some(ImportFormat::RdpFile);
    }
    if PUTTY_REGISTRY.is_match(input) {
        return Some(ImportFormat::PuttyReg);
    }
    let has_bookmark_section = MOBA_SECTION.is_match(input);
    let has_bookmark_metadata = MOBA_SUBREP.is_match(input) && MOBA_IMGNUM.is_match(input);
    let has_session_line = MOBA_SESSION_LINE.is_match(input);
    let has_full_config = MOBA_MISC.is_match(input) && MOBA_FULL_CONFIG_PART.is_match(input);
    if MOBA_MARKER.is_match(input)
        || (has_bookmark_section
            && (has_bookmark_metadata || has_session_line || has_full_config))
        || (has_full_config && has_bookmark_section)
    {
        return Some(ImportFormat::MobaxtermIni);
    }
    if SSH_HOST.is_match(input) && SSH_HOSTNAME_OR_USER.is_match(input) {
        return Some(ImportFormat::OpenSshConfig);
    }
    if SECURECRT_HOSTNAME.is_match(input)
        && (SECURECRT_USERNAME.is_match(input) || SECURECRT_SESSIONS.is_match(input))
    {
        return Some(ImportFormat::SecureCrt);
    }
    if let Ok(Value::Object(candidate)) = serde_json::from_str::<Value>(input) {
        if candidate.get("conection_type").is_some()
            && candidate.get("host").is_some_and(Value::is_string)
        {
            return Some(ImportFormat::FinalShell);
        }
    }
    let first_line = input.split('\n').next().unwrap_or_default();
    if !input.starts_with('{')
        && !input.starts_with('[')
        && CSV_HEADER.is_match(first_line)
        && (first_line.contains(',') || first_line.contains('\t'))
    {
        return Some(ImportFormat::Csv);
    }
    None
}

/// Official `mergeVaultImportIssues` (`vaultImport.ts:198-208`) over warning strings.
fn issues_from_warnings(warnings: &[String]) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut issues = Vec::new();
    for message in warnings {
        if seen.insert(message.clone()) {
            issues.push(json!({"level": "warning", "message": message}));
        }
    }
    Value::Array(issues)
}

/// Official `host.import` `stats` (`vaultAgentBridgeClient.ts:1102,1118,1157`): the importer's
/// own counters, never derived from what the vault ended up adding.
fn stats(stats: netcatty_domain::importers::VaultImportStats) -> Value {
    json!({
        "parsed": stats.parsed,
        "imported": stats.imported,
        "skipped": stats.skipped,
        "duplicates": stats.duplicates,
    })
}

pub(super) fn hosts_import(vault: &mut VaultRuntime, args: &Value) -> Value {
    let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
    if text.trim().is_empty() {
        return error("text is required.");
    }
    let format = match resolve_format(args.get("format")) {
        Ok(Some(format)) => format,
        Ok(None) => match detect_format(text) {
            Some(detected) => detected,
            None => {
                return error(
                    "Could not detect import format. Specify csv, putty, mobaxterm, securecrt, finalshell, or ssh_config.",
                );
            }
        },
        Err(message) => return error(message),
    };
    let dry_run = optional_bool(args.get("dryRun"), false);
    let skip_duplicates = optional_bool(args.get("skipDuplicates"), true);

    // Electron's AI bridge (`vaultAgentBridgeClient.ts`) never prefixes issues with `fileName`
    // — only the file import does — so the issues keep the bare importer text.
    let imported = match vault.agent_import_hosts(format, text, skip_duplicates, dry_run) {
        Ok(imported) => imported,
        Err(err) => return error(err.to_string()),
    };
    let parsed_count = imported.parsed.stats.parsed;
    let preview_hosts: Vec<Value> = imported
        .parsed
        .hosts
        .iter()
        .cloned()
        .map(host_metadata)
        .collect();
    let warnings: Vec<String> = imported.parsed.warnings.clone();
    let issues = issues_from_warnings(&warnings);

    if dry_run {
        return json!({
            "ok": true,
            "dryRun": true,
            "format": format_name(format),
            "stats": stats(imported.parsed.stats),
            "issues": issues,
            "groups": imported.parsed.groups,
            "previewHosts": preview_hosts,
        });
    }

    if imported.added_count == 0 && parsed_count == 0 {
        let message = warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "No hosts were imported.".to_string());
        return json!({
            "ok": false,
            "error": message,
            "format": format_name(format),
            "stats": stats(imported.parsed.stats),
            "issues": issues,
        });
    }

    json!({
        "ok": true,
        "dryRun": false,
        "format": format_name(format),
        "stats": stats(imported.parsed.stats),
        "issues": issues,
        "addedCount": imported.added_count,
        "skippedExistingCount": imported.skipped_existing_count,
        "previewHosts": preview_hosts.into_iter().take(20).collect::<Vec<_>>(),
    })
}

/// Official `parseNoteImportDocuments` (`vaultAgentBridgeClient.ts:383-441`).
fn parse_note_documents(args: &Value) -> Result<Vec<MarkdownImportPayload>, String> {
    let has_content = args.get("content").is_some_and(Value::is_string);
    let has_documents = args
        .get("documents")
        .is_some_and(|value| !value.is_null() && value != &Value::String(String::new()));
    if has_content && has_documents {
        return Err("Pass either content or documents, not both.".to_string());
    }

    let raw_documents: Vec<Value> = if has_documents {
        match args.get("documents") {
            Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
                Ok(Value::Array(entries)) => entries,
                Ok(_) => return Err("documents must be a JSON array.".to_string()),
                Err(_) => return Err("documents must be valid JSON.".to_string()),
            },
            Some(Value::Array(entries)) => entries.clone(),
            _ => return Err("documents must be a JSON array.".to_string()),
        }
    } else if has_content {
        vec![json!({
            "fileName": args.get("fileName").cloned().unwrap_or(Value::Null),
            "content": args.get("content").cloned().unwrap_or(Value::Null),
            "title": args.get("title").cloned().unwrap_or(Value::Null),
        })]
    } else {
        return Err("content or documents is required.".to_string());
    };

    if raw_documents.is_empty() {
        return Err("At least one markdown document is required.".to_string());
    }
    if raw_documents.len() > MAX_NOTE_IMPORT_DOCUMENTS {
        return Err(format!(
            "Import at most {MAX_NOTE_IMPORT_DOCUMENTS} documents at a time."
        ));
    }

    let mut payloads = Vec::with_capacity(raw_documents.len());
    for entry in raw_documents {
        let Some(record) = entry.as_object() else {
            return Err("Each document must be an object with content.".to_string());
        };
        let Some(content) = record.get("content").and_then(Value::as_str) else {
            return Err("Each document needs a string content field.".to_string());
        };
        if content.encode_utf16().count() > MAX_NOTE_IMPORT_CHARS {
            return Err(format!(
                "Each document must be at most {MAX_NOTE_IMPORT_CHARS} characters."
            ));
        }
        let file_name = record
            .get("fileName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("imported.md")
            .to_string();
        let title = record
            .get("title")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        payloads.push(MarkdownImportPayload {
            file_name,
            content: content.to_string(),
            title,
        });
    }
    Ok(payloads)
}

pub(super) fn notes_import(payload: &mut netcatty_domain::models::SyncPayload, args: &Value) -> Value {
    let payloads = match parse_note_documents(args) {
        Ok(payloads) => payloads,
        Err(message) => return error(message),
    };
    let group = args
        .get("group")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|group| !group.is_empty())
        .map(ToOwned::to_owned);
    let start = payload.notes.len();
    let (notes, imported_count) = netcatty_domain::models::import_markdown_payloads_to_vault_notes(
        &payloads, &payload.notes, group.as_deref(), chrono::Utc::now().timestamp_millis(),
    );
    payload.notes = notes;
    json!({
        "ok": true,
        "importedCount": imported_count,
        "notes": payload.notes[start..].iter().map(note_summary).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_resolve_and_reject_like_the_official_helper() {
        assert!(matches!(resolve_format(None), Err(message) if message == "format is required."));
        assert!(matches!(resolve_format(Some(&json!("  CSV "))), Ok(Some(ImportFormat::Csv))));
        assert!(matches!(resolve_format(Some(&json!("ssh_config"))), Ok(Some(ImportFormat::OpenSshConfig))));
        assert!(matches!(resolve_format(Some(&json!("rdp"))), Ok(Some(ImportFormat::RdpFile))));
        assert!(matches!(resolve_format(Some(&json!("AUTO"))), Ok(None)));
        assert!(matches!(
            resolve_format(Some(&json!("json"))),
            Err(message) if message == "Unsupported format \"json\". Use csv, putty, mobaxterm, securecrt, ssh_config, or auto."
        ));
    }

    #[test]
    fn detection_matches_the_official_format_probes() {
        assert_eq!(detect_format(""), None);
        assert_eq!(
            detect_format("full address:s:10.0.0.1\r\nusername:s:admin"),
            Some(ImportFormat::RdpFile)
        );
        assert_eq!(
            detect_format("Windows Registry Editor Version 5.00\r\n"),
            Some(ImportFormat::PuttyReg)
        );
        assert_eq!(
            detect_format("[Bookmarks]\nSubRep=\nImgNum=42\n"),
            Some(ImportFormat::MobaxtermIni)
        );
        assert_eq!(
            detect_format("Host prod\n  HostName 10.0.0.1\n  User root\n"),
            Some(ImportFormat::OpenSshConfig)
        );
        assert_eq!(
            detect_format("S:\"Hostname\"=10.0.0.1\r\nS:\"Username\"=root\r\n"),
            Some(ImportFormat::SecureCrt)
        );
        assert_eq!(
            detect_format("{\"conection_type\":1,\"host\":\"10.0.0.1\"}"),
            Some(ImportFormat::FinalShell)
        );
        assert_eq!(
            detect_format("hostname,port,username\n10.0.0.1,22,root\n"),
            Some(ImportFormat::Csv)
        );
        assert_eq!(detect_format("just some prose"), None);
    }

    #[test]
    fn note_documents_parse_with_official_limits_and_errors() {
        let single = parse_note_documents(&json!({"content": "", "fileName": " runbook.md "}))
            .expect("empty content is valid");
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].file_name, "runbook.md");
        assert!(single[0].content.is_empty());

        let batch = parse_note_documents(&json!({
            "documents": "[{\"content\":\"a\",\"title\":\"T\"},{\"content\":\"b\"}]"
        }))
        .expect("batch parses");
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].title.as_deref(), Some("T"));
        assert_eq!(batch[1].file_name, "imported.md");

        assert_eq!(
            parse_note_documents(&json!({"content": "a", "documents": "[]"})).unwrap_err(),
            "Pass either content or documents, not both."
        );
        assert_eq!(
            parse_note_documents(&json!({})).unwrap_err(),
            "content or documents is required."
        );
        assert_eq!(
            parse_note_documents(&json!({"documents": "[]"})).unwrap_err(),
            "At least one markdown document is required."
        );
        assert_eq!(
            parse_note_documents(&json!({"documents": "{}"})).unwrap_err(),
            "documents must be a JSON array."
        );
        assert_eq!(
            parse_note_documents(&json!({"documents": "not json"})).unwrap_err(),
            "documents must be valid JSON."
        );
        assert_eq!(
            parse_note_documents(&json!({"documents": "[1]"})).unwrap_err(),
            "Each document must be an object with content."
        );
        assert_eq!(
            parse_note_documents(&json!({"documents": "[{\"fileName\":\"a.md\"}]"})).unwrap_err(),
            "Each document needs a string content field."
        );
        let too_many: Vec<Value> = (0..21).map(|_| json!({"content": "x"})).collect();
        assert_eq!(
            parse_note_documents(&json!({"documents": too_many})).unwrap_err(),
            "Import at most 20 documents at a time."
        );
        let too_long = "x".repeat(MAX_NOTE_IMPORT_CHARS + 1);
        assert_eq!(
            parse_note_documents(&json!({"content": too_long})).unwrap_err(),
            "Each document must be at most 512000 characters."
        );
    }

    #[test]
    fn optional_booleans_accept_the_official_spellings() {
        assert!(optional_bool(Some(&json!("TRUE")), false));
        assert!(optional_bool(Some(&json!("yes")), false));
        assert!(!optional_bool(Some(&json!("0")), true));
        assert!(!optional_bool(Some(&json!(false)), true));
        assert!(optional_bool(Some(&json!("maybe")), true));
        assert!(optional_bool(None, true));
    }
    #[test]
    fn named_batch_and_tool_agree_on_duplicates_and_bad_rows() {
        let header = "Groups,Label,Hostname,Username,Port\n";
        let first = "prod,Alpha,dup.invalid,root,22\n";
        let second = "prod,Again,dup.invalid,root,22\n,Broken,bad host name,root,22\n";
        let dir = tempfile::tempdir().unwrap();
        let mut batch = VaultRuntime::open_in_dir(dir.path().join("batch"), true).unwrap();
        let result = batch.import_named_texts_with(netcatty_domain::importers::ImportFormat::Csv, &[
            ("first.csv".into(), format!("{header}{first}")),
            ("second.csv".into(), format!("{header}{second}")),
        ], None, None).unwrap();
        assert_eq!(result.warnings[0], "second.csv: CSV row 3: invalid hostname value \"bad host name\".");
        assert_eq!(batch.cloud_payload().unwrap().hosts.len(), 1);
        let mut tool = VaultRuntime::open_in_dir(dir.path().join("tool"), true).unwrap();
        let reply = hosts_import(&mut tool, &json!({"format":"csv", "text":format!("{header}{first}{second}")}));
        assert_eq!(reply["addedCount"], 1);
        assert_eq!(reply["stats"]["duplicates"], 1);
        assert_eq!(reply["stats"]["skipped"], 1);
        assert_eq!(reply["stats"], stats(result.stats));
        assert_eq!(reply["issues"][0]["message"], "CSV row 4: invalid hostname value \"bad host name\".");
    }

    #[test]
    fn host_import_issues_keep_the_bare_importer_text_without_a_file_prefix() {
        // The AI bridge never prefixes issues with fileName (`vaultAgentBridgeClient.ts`
        // passes it to the parser only); only the Vault dialog's file import does.
        let text = "Groups,Label,Hostname,Username,Port,Tags\n\
Prod,Alpha,alpha.example.com,root,22,one\n\
,Broken,bad host name,root,22,\n";
        let dir = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let result = hosts_import(&mut vault, &json!({"format": "csv", "text": text, "fileName": "hosts.csv"}));
        let issues = result["issues"].as_array().unwrap();
        assert!(!issues.is_empty());
        assert_eq!(
            issues[0]["message"],
            "CSV row 3: invalid hostname value \"bad host name\"."
        );
        assert!(!result["issues"].to_string().contains("hosts.csv:"));
    }
}
