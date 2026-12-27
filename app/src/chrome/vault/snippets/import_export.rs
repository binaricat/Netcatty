use super::*;

/// Extract unique `(var_name, default_value)` pairs from `{{name}}` and `{{name:default}}`
/// placeholders in snippet/script code, preserving order of first appearance.
pub fn extract_template_vars(code: &str) -> Vec<(String, String)> {
    netcatty_domain::snippet_parameters::Template::parse(code).parameters.into_iter()
        .map(|param|(param.name,param.default.unwrap_or_default())).collect()
}

/// Interpolate `{{name}}` and `{{name:default}}` placeholders with provided variable values.
pub fn substitute_template_vars(code: &str, values: &BTreeMap<String, String>) -> String {
    netcatty_domain::snippet_parameters::Template::parse(code).preview(values).0
}

pub const SNIPPET_EXPORT_KIND: &str = "netcatty.snippets";
pub const SNIPPET_EXPORT_VERSION: u32 = 3;
pub const SNIPPET_EXPORT_VERSION_PREVIOUS: u32 = 2;
pub const SNIPPET_EXPORT_VERSION_LEGACY: u32 = 1;

pub const SNIPPET_IMPORT_EXAMPLE_JSON: &str = r#"{
  "kind": "netcatty.snippets",
  "version": 1,
  "snippets": [
    {
      "label": "Check Disk Space",
      "command": "df -h",
      "package": "ops"
    }
  ]
}"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetImportSampleFile {
    pub name: &'static str,
    pub content: String,
}

pub fn snippet_import_sample_files() -> Vec<SnippetImportSampleFile> {
    let pretty = |v: serde_json::Value| serde_json::to_string_pretty(&v).unwrap_or_default();
    vec![
        SnippetImportSampleFile {
            name: "01-standard-netcatty-object.json",
            content: pretty(serde_json::json!({
                "kind": "netcatty.snippets",
                "version": 1,
                "exportedAt": "2026-06-23T00:00:00.000Z",
                "snippetPackages": ["ops", "ops/linux"],
                "snippets": [
                    {
                        "label": "Show Kernel",
                        "command": "uname -a",
                        "package": "ops/linux",
                        "tags": ["linux", "system"],
                    },
                    {
                        "label": "Memory Usage",
                        "command": "free -h",
                        "package": "ops/linux",
                        "tags": ["linux"],
                    },
                ],
            })),
        },
        SnippetImportSampleFile {
            name: "02-plain-snippet-array.json",
            content: pretty(serde_json::json!([
                {
                    "label": "List Listening Ports",
                    "command": "ss -lntp",
                    "package": "network",
                    "tags": ["network"],
                },
                {
                    "label": "Current Directory",
                    "command": "pwd",
                },
            ])),
        },
        SnippetImportSampleFile {
            name: "03-more-snippets-for-multi-select.json",
            content: pretty(serde_json::json!({
                "kind": "netcatty.snippets",
                "version": 1,
                "exportedAt": "2026-06-23T00:00:00.000Z",
                "snippetPackages": ["containers", "logs"],
                "snippets": [
                    {
                        "label": "Docker Containers",
                        "command": "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'",
                        "package": "containers",
                        "tags": ["docker"],
                    },
                    {
                        "label": "Journal Errors",
                        "command": "journalctl -p err -n 50 --no-pager",
                        "package": "logs",
                        "tags": ["logs"],
                    },
                ],
            })),
        },
        SnippetImportSampleFile {
            name: "04-duplicate-command-conflict.json",
            content: pretty(serde_json::json!({
                "kind": "netcatty.snippets",
                "version": 1,
                "exportedAt": "2026-06-23T00:00:00.000Z",
                "snippetPackages": ["conflicts"],
                "snippets": [
                    {
                        "label": "Duplicate Check Disk Space",
                        "command": "df -h",
                        "package": "conflicts",
                        "tags": ["duplicate"],
                    },
                ],
            })),
        },
        SnippetImportSampleFile {
            name: "05-host-bindings-ignored.json",
            content: pretty(serde_json::json!({
                "kind": "netcatty.snippets",
                "version": 1,
                "exportedAt": "2026-06-23T00:00:00.000Z",
                "snippetPackages": ["security"],
                "snippets": [
                    {
                        "label": "Who Is Logged In",
                        "command": "who",
                        "package": "security",
                        "tags": ["audit"],
                        "targets": ["host-that-should-not-import"],
                    },
                ],
            })),
        },
    ]
}

pub fn build_snippet_import_samples_zip() -> Result<Vec<u8>, String> {
    let files = snippet_import_sample_files();
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut archive = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for file in &files {
            archive
                .start_file(file.name, options)
                .map_err(|e| e.to_string())?;
            archive
                .write_all(format!("{}\n", file.content).as_bytes())
                .map_err(|e| e.to_string())?;
        }
        archive.finish().map_err(|e| e.to_string())?;
    }
    Ok(cursor.into_inner())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetImportConflictAction {
    Skip,
    Overwrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnippetExportItem {
    pub label: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_groups: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub targets_all_hosts: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortkey: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_auto_run: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi_line_run_mode: Option<netcatty_domain::models::MultiLineRunMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<netcatty_domain::models::SnippetKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<netcatty_domain::models::ScriptLanguage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<netcatty_domain::models::ScriptTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_pattern: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnippetExportPayload {
    pub kind: String,
    pub version: u32,
    pub exported_at: String,
    pub snippet_packages: Vec<String>,
    pub snippets: Vec<SnippetExportItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSnippetImport {
    pub file_name: String,
    pub file_count: usize,
    pub payload: SnippetExportPayload,
    pub conflicts: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetImportStats {
    pub imported: usize,
    pub overwritten: usize,
    pub skipped: usize,
    pub conflicts: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetImportMergeResult {
    pub snippets: Vec<netcatty_domain::models::Snippet>,
    pub snippet_packages: Vec<String>,
    pub stats: SnippetImportStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenamePackageError {
    Empty,
    InvalidChars,
    Duplicate,
}

impl RenamePackageError {
    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Empty => "snippets.renameDialog.error.empty",
            Self::InvalidChars => "snippets.renameDialog.error.invalidChars",
            Self::Duplicate => "snippets.renameDialog.error.duplicate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetsContextTarget {
    Package(String),
    Snippet(String),
}

#[derive(Debug, Clone)]
pub struct SnippetsContextMenuState {
    pub target: SnippetsContextTarget,
    pub position: Point<Pixels>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetDeleteTarget {
    Snippet { id: String, name: String },
    Package { path: String },
    Selection { ids: Vec<String> },
}

pub fn sanitize_transfer_file_name_part(value: &str) -> String {
    let mut normalized = String::new();
    let mut prev_dash = false;
    for ch in value.trim().chars() {
        let mapped = if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_whitespace() {
            '-'
        } else {
            ch
        };
        if mapped == '-' {
            if !prev_dash && !normalized.is_empty() {
                normalized.push('-');
                prev_dash = true;
            }
        } else {
            for lc in mapped.to_lowercase() {
                normalized.push(lc);
            }
            prev_dash = false;
        }
    }
    while normalized.ends_with('-') {
        normalized.pop();
    }
    let truncated: String = normalized.chars().take(80).collect();
    if truncated.is_empty() {
        "snippets".to_owned()
    } else {
        truncated
    }
}

pub fn is_snippet_package_at_or_below(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{root}/"))
}

pub fn get_snippet_package_ancestors(path: &str) -> Vec<String> {
    let normalized = path.trim().trim_end_matches('/');
    if normalized.is_empty() {
        return Vec::new();
    }
    let is_absolute = normalized.starts_with('/');
    let parts: Vec<&str> = normalized.split('/').filter(|p| !p.is_empty()).collect();
    let mut result = Vec::with_capacity(parts.len());
    for idx in 0..parts.len() {
        let joined = parts[..=idx].join("/");
        result.push(if is_absolute {
            format!("/{joined}")
        } else {
            joined
        });
    }
    result
}

pub fn collect_snippet_package_tree_paths(
    packages: &[String],
    snippet_packages: &[&str],
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in packages.iter().map(String::as_str).chain(snippet_packages.iter().copied()) {
        for ancestor in get_snippet_package_ancestors(raw) {
            if seen.insert(ancestor.clone()) {
                out.push(ancestor);
            }
        }
    }
    out
}

pub fn rewrite_snippet_package_path(value: &str, from: &str, to: &str) -> String {
    if value == from {
        to.to_owned()
    } else if let Some(rest) = value.strip_prefix(from).filter(|r| r.starts_with('/')) {
        format!("{to}{rest}")
    } else {
        value.to_owned()
    }
}

pub fn delete_snippet_package(
    packages: &[String],
    items: &[SnippetItem],
    path: &str,
) -> (Vec<String>, Vec<SnippetItem>) {
    let next_packages = packages
        .iter()
        .filter(|item| !is_snippet_package_at_or_below(item, path))
        .cloned()
        .collect();
    let next_items = items
        .iter()
        .cloned()
        .map(|mut item| {
            if !item.package_path.is_empty() && is_snippet_package_at_or_below(&item.package_path, path) {
                item.package_path.clear();
            }
            item
        })
        .collect();
    (next_packages, next_items)
}

pub fn rename_snippet_package(
    packages: &[String],
    items: &[SnippetItem],
    path: &str,
    new_name: &str,
) -> Result<(String, Vec<String>, Vec<SnippetItem>), RenamePackageError> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(RenamePackageError::Empty);
    }
    if !trimmed
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err(RenamePackageError::InvalidChars);
    }

    let mut parts: Vec<&str> = path.split('/').collect();
    if let Some(last) = parts.last_mut() {
        *last = trimmed;
    }
    let new_path = parts.join("/");
    if new_path == path {
        return Ok((new_path, packages.to_vec(), items.to_vec()));
    }

    let snip_pkgs: Vec<&str> = items.iter().map(|s| s.package_path.as_str()).collect();
    let occupied = collect_snippet_package_tree_paths(packages, &snip_pkgs);
    let new_lower = new_path.to_lowercase();
    if occupied
        .iter()
        .any(|existing| existing != path && existing.to_lowercase() == new_lower)
    {
        return Err(RenamePackageError::Duplicate);
    }

    let mut seen = HashSet::new();
    let mut next_packages = Vec::with_capacity(packages.len());
    for pkg in packages {
        let rewritten = rewrite_snippet_package_path(pkg, path, &new_path);
        if seen.insert(rewritten.clone()) {
            next_packages.push(rewritten);
        }
    }
    let next_items = items
        .iter()
        .cloned()
        .map(|mut item| {
            if !item.package_path.is_empty() {
                item.package_path = rewrite_snippet_package_path(&item.package_path, path, &new_path);
            }
            item
        })
        .collect();
    Ok((new_path, next_packages, next_items))
}

pub(super) fn unique_trimmed_strings(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in values {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

pub fn collect_snippet_package_paths_for_export(
    items: &[SnippetExportItem],
    snippet_packages: &[String],
) -> Vec<String> {
    let mut referenced = HashSet::new();
    let mut inferred = Vec::new();
    for item in items {
        let pkg = item.package.trim();
        if !pkg.is_empty() {
            for ancestor in get_snippet_package_ancestors(pkg) {
                if referenced.insert(ancestor.clone()) {
                    inferred.push(ancestor);
                }
            }
        }
    }
    let mut ordered = Vec::new();
    let mut seen = HashSet::new();
    for path in snippet_packages {
        let trimmed = path.trim();
        if !trimmed.is_empty() && referenced.contains(trimmed) && seen.insert(trimmed.to_owned()) {
            ordered.push(trimmed.to_owned());
        }
    }
    for path in inferred {
        let trimmed = path.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            ordered.push(trimmed.to_owned());
        }
    }
    ordered
}

pub fn build_snippet_export_payload(
    snippets: &[netcatty_domain::models::Snippet],
    snippet_packages: &[String],
    exported_at: &str,
) -> SnippetExportPayload {
    let export_items: Vec<SnippetExportItem> = snippets
        .iter()
        .map(|s| {
            let targets_all_hosts = s.targets_all_hosts.filter(|&v| v);
            let target_groups = if targets_all_hosts == Some(true) {
                None
            } else {
                s.target_groups.clone()
            };
            SnippetExportItem {
                label: s.label.clone(),
                command: s.command.clone(),
                tags: s.tags.clone().unwrap_or_default(),
                package: s.package.clone().unwrap_or_default(),
                target_groups,
                targets_all_hosts,
                shortkey: s.shortkey.clone().filter(|v| !v.is_empty()),
                no_auto_run: s.no_auto_run.filter(|&v| v),
                multi_line_run_mode: s.multi_line_run_mode,
                kind: s.kind,
                language: s.language,
                description: s.description.clone().filter(|v| !v.is_empty()),
                trigger: s.trigger,
                trigger_pattern: s.trigger_pattern.clone().filter(|v| !v.is_empty()),
            }
        })
        .collect();
    let packages = collect_snippet_package_paths_for_export(&export_items, snippet_packages);
    SnippetExportPayload {
        kind: SNIPPET_EXPORT_KIND.to_owned(),
        version: SNIPPET_EXPORT_VERSION,
        exported_at: exported_at.to_owned(),
        snippet_packages: packages,
        snippets: export_items,
    }
}

pub(super) fn fallback_snippet_label(command: &str) -> String {
    command
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().chars().take(80).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported snippet".to_owned())
}

pub(super) fn sanitize_import_item(value: &serde_json::Value) -> Option<SnippetExportItem> {
    let obj = value.as_object()?;
    let command = obj.get("command")?.as_str()?;
    if command.trim().is_empty() {
        return None;
    }
    let label = obj
        .get("label")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| fallback_snippet_label(command));
    let targets_all_hosts = obj.get("targetsAllHosts").and_then(|v| v.as_bool()) == Some(true);
    let target_groups = if targets_all_hosts {
        None
    } else {
        obj.get("targetGroups").and_then(|v| v.as_array()).map(|arr| {
            unique_trimmed_strings(arr.iter().filter_map(|v| {
                v.as_str().map(netcatty_domain::host_tree::normalize_group_target_path)
            }))
        })
    };
    let tags = obj
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            unique_trimmed_strings(
                arr.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)),
            )
        })
        .unwrap_or_default();
    let package = obj
        .get("package")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_owned();
    let shortkey = obj
        .get("shortkey")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let no_auto_run = (obj.get("noAutoRun").and_then(|v| v.as_bool()) == Some(true)).then_some(true);
    let multi_line_run_mode = match obj.get("multiLineRunMode").and_then(|v| v.as_str()) {
        Some("lineDelay") => Some(netcatty_domain::models::MultiLineRunMode::LineDelay),
        Some("paste") => Some(netcatty_domain::models::MultiLineRunMode::Paste),
        _ => None,
    };
    let kind = match obj.get("kind").and_then(|v| v.as_str()) {
        Some("script") => Some(netcatty_domain::models::SnippetKind::Script),
        _ => None,
    };
    let language = match obj.get("language").and_then(|v| v.as_str()) {
        Some("javascript") => Some(netcatty_domain::models::ScriptLanguage::Javascript),
        Some("python") => Some(netcatty_domain::models::ScriptLanguage::Python),
        _ => None,
    };
    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let trigger = match obj.get("trigger").and_then(|v| v.as_str()) {
        Some("onConnect") => Some(netcatty_domain::models::ScriptTrigger::OnConnect),
        Some("onOutput") => Some(netcatty_domain::models::ScriptTrigger::OnOutput),
        _ => None,
    };
    let trigger_pattern = obj
        .get("triggerPattern")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    Some(SnippetExportItem {
        label,
        command: command.to_owned(),
        tags,
        package,
        target_groups,
        targets_all_hosts: targets_all_hosts.then_some(true),
        shortkey,
        no_auto_run,
        multi_line_run_mode,
        kind,
        language,
        description,
        trigger,
        trigger_pattern,
    })
}

pub(super) fn parse_snippet_import_object(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Result<SnippetExportPayload, String> {
    if obj.get("kind").and_then(|v| v.as_str()) != Some(SNIPPET_EXPORT_KIND) {
        return Err("Unsupported snippet import file.".into());
    }
    let version = obj
        .get("version")
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| {
            v == SNIPPET_EXPORT_VERSION
                || v == SNIPPET_EXPORT_VERSION_PREVIOUS
                || v == SNIPPET_EXPORT_VERSION_LEGACY
        })
        .ok_or_else(|| "Unsupported snippet import file.".to_owned())?;
    let raw_snippets = obj
        .get("snippets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Snippet import file has no snippets.".to_owned())?;
    let snippets: Vec<SnippetExportItem> = raw_snippets
        .iter()
        .filter_map(sanitize_import_item)
        .collect();
    let raw_pkgs = obj
        .get("snippetPackages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            unique_trimmed_strings(
                arr.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)),
            )
        })
        .unwrap_or_default();
    let snippet_packages = collect_snippet_package_paths_for_export(&snippets, &raw_pkgs);
    Ok(SnippetExportPayload {
        kind: SNIPPET_EXPORT_KIND.to_owned(),
        version,
        exported_at: obj
            .get("exportedAt")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
        snippet_packages,
        snippets,
    })
}

pub fn combine_snippet_import_payloads(payloads: Vec<SnippetExportPayload>) -> SnippetExportPayload {
    let mut snippets = Vec::new();
    let mut raw_pkgs = Vec::new();
    for p in payloads {
        snippets.extend(p.snippets);
        raw_pkgs.extend(p.snippet_packages);
    }
    let snippet_packages = collect_snippet_package_paths_for_export(&snippets, &raw_pkgs);
    SnippetExportPayload {
        kind: SNIPPET_EXPORT_KIND.to_owned(),
        version: SNIPPET_EXPORT_VERSION,
        exported_at: chrono::Utc::now().to_rfc3339(),
        snippet_packages,
        snippets,
    }
}

pub fn parse_snippet_import_payload(json_str: &str) -> Result<SnippetExportPayload, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(json_str).map_err(|_| "Invalid snippet import file.".to_owned())?;
    if let Some(arr) = parsed.as_array() {
        let object_with_snippets: Vec<_> = arr
            .iter()
            .filter_map(|item| item.as_object())
            .filter(|obj| obj.get("snippets").is_some_and(|v| v.is_array()))
            .collect();
        if !object_with_snippets.is_empty() && object_with_snippets.len() == arr.len() {
            let mut nested = Vec::with_capacity(object_with_snippets.len());
            for obj in object_with_snippets {
                nested.push(parse_snippet_import_object(obj)?);
            }
            return Ok(combine_snippet_import_payloads(nested));
        }
        let snippets: Vec<SnippetExportItem> = arr.iter().filter_map(sanitize_import_item).collect();
        let snippet_packages = collect_snippet_package_paths_for_export(&snippets, &[]);
        return Ok(SnippetExportPayload {
            kind: SNIPPET_EXPORT_KIND.to_owned(),
            version: SNIPPET_EXPORT_VERSION,
            exported_at: String::new(),
            snippet_packages,
            snippets,
        });
    }
    let obj = parsed
        .as_object()
        .ok_or_else(|| "Invalid snippet import file.".to_owned())?;
    parse_snippet_import_object(obj)
}

pub(super) fn to_imported_domain_snippet(
    item: &SnippetExportItem,
    id: String,
    order: Option<i64>,
) -> netcatty_domain::models::Snippet {
    netcatty_domain::models::Snippet {
        id,
        label: item.label.clone(),
        command: item.command.clone(),
        tags: Some(item.tags.clone()),
        package: Some(item.package.clone()),
        targets: Some(Vec::new()),
        target_groups: if item.targets_all_hosts == Some(true) {
            None
        } else {
            item.target_groups.clone()
        },
        targets_all_hosts: item.targets_all_hosts.filter(|&v| v),
        shortkey: item.shortkey.clone(),
        no_auto_run: item.no_auto_run.filter(|&v| v),
        multi_line_run_mode: item.multi_line_run_mode,
        order,
        kind: item.kind,
        language: item.language,
        description: item.description.clone(),
        trigger: item.trigger,
        trigger_pattern: item.trigger_pattern.clone(),
        extras: Default::default(),
    }
}

pub fn merge_snippet_import_payload(
    existing_snippets: &[netcatty_domain::models::Snippet],
    existing_packages: &[String],
    payload: &SnippetExportPayload,
    conflict_action: SnippetImportConflictAction,
    mut create_id: impl FnMut() -> String,
) -> SnippetImportMergeResult {
    let mut next = existing_snippets.to_vec();
    let mut command_to_index: HashMap<String, usize> = HashMap::new();
    for (idx, snippet) in next.iter().enumerate() {
        command_to_index
            .entry(snippet.command.clone())
            .or_insert(idx);
    }

    let mut stats = SnippetImportStats {
        imported: 0,
        overwritten: 0,
        skipped: 0,
        conflicts: 0,
    };

    for item in &payload.snippets {
        if let Some(&existing_idx) = command_to_index.get(&item.command) {
            stats.conflicts += 1;
            if conflict_action == SnippetImportConflictAction::Skip {
                stats.skipped += 1;
                continue;
            }
            let existing = &next[existing_idx];
            next[existing_idx] =
                to_imported_domain_snippet(item, existing.id.clone(), existing.order);
            stats.overwritten += 1;
            continue;
        }
        let max_order = next
            .iter()
            .enumerate()
            .map(|(i, s)| s.order.unwrap_or(((i as i64) + 1) * 1000))
            .max()
            .unwrap_or(0);
        let imported = to_imported_domain_snippet(item, create_id(), Some(max_order + 1000));
        command_to_index.insert(imported.command.clone(), next.len());
        next.push(imported);
        stats.imported += 1;
    }

    // Normalize missing orders (`normalizeVaultOrder` parity)
    let mut used_orders: HashSet<i64> = next.iter().filter_map(|s| s.order).collect();
    for (idx, item) in next.iter_mut().enumerate() {
        if item.order.is_none() {
            let mut candidate = ((idx as i64) + 1) * 1000;
            while used_orders.contains(&candidate) {
                candidate += 1000;
            }
            used_orders.insert(candidate);
            item.order = Some(candidate);
        }
    }

    let mut pkg_seen = HashSet::new();
    let mut merged_packages = Vec::new();
    for raw in existing_packages
        .iter()
        .map(String::as_str)
        .chain(payload.snippet_packages.iter().map(String::as_str))
        .chain(next.iter().filter_map(|s| s.package.as_deref()))
    {
        for ancestor in get_snippet_package_ancestors(raw) {
            if pkg_seen.insert(ancestor.clone()) {
                merged_packages.push(ancestor);
            }
        }
    }

    SnippetImportMergeResult {
        snippets: next,
        snippet_packages: merged_packages,
        stats,
    }
}

