//! Third-party importer output is data, not authority to access the user's vault.
//! Resolve links within this file first. Only the host may deduplicate those new
//! records against the live vault, and only after user confirmation may it save.
use crate::{
    models::{Host, Identity, Snippet, SshKey, SyncPayload},
    DomainError,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
mod merge;
mod normalize;
#[cfg(test)]
mod tests;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginImportCounts {
    pub hosts: usize,
    pub identities: usize,
    pub keys: usize,
    pub snippets: usize,
    pub groups: usize,
    pub added: usize,
    pub duplicates: usize,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct PluginImportPreview {
    pub counts: PluginImportCounts,
    pub items: Vec<(&'static str, String, String)>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub omitted_items: usize,
    pub omitted_diagnostics: usize,
    pub validation_errors: usize,
}

#[derive(Default)]
pub struct PluginImport {
    pub preview: PluginImportPreview,
    hosts: Vec<Host>,
    pub identities: Vec<Identity>,
    pub keys: Vec<SshKey>,
    snippets: Vec<Snippet>,
    groups: Vec<String>,
}

fn visible(value: &str, max: usize) -> String {
    value
        .split(|c: char| c.is_whitespace() || c.is_ascii_control())
        .filter(|s| !s.is_empty())
        .enumerate()
        .flat_map(|(i, s)| (i > 0).then_some(' ').into_iter().chain(s.chars()))
        .take(max)
        .collect()
}

impl PluginImportPreview {
    fn diagnostic(&mut self, message: &str, error: bool) {
        self.validation_errors += usize::from(error);
        // Electron places warnings before errors in its bounded preview.
        // All errors, including those outside the preview, prevent commit.
        if self.warnings.len() + self.errors.len() >= 20 {
            self.omitted_diagnostics += 1;
            if error || self.errors.pop().is_none() {
                return;
            }
        }
        let list = if error {
            &mut self.errors
        } else {
            &mut self.warnings
        };
        list.push(visible(message, 2048));
    }
    fn item(&mut self, kind: &'static str, name: &str, detail: &str) {
        if self.items.len() < 50 {
            self.items.push((
                kind,
                visible(name, 512),
                visible(detail, if kind == "host" { 1024 } else { 512 }),
            ));
        } else {
            self.omitted_items += 1;
        }
    }
}

type Index = HashMap<String, String>;
type SourceIndex = HashMap<String, Option<String>>;
fn register(index: &mut SourceIndex, value: &Value, id: &str, preview: &mut PluginImportPreview) {
    if let Some(source) = normalize::text(&value["id"], 256) {
        if let Some(entry) = index.get_mut(source) {
            if entry.take().is_some() {
                preview.diagnostic("Importer returned a duplicate credential source ID.", true);
            }
        } else {
            index.insert(source.to_owned(), Some(id.to_owned()));
        }
    }
}

fn resolve(
    reference: &mut Option<String>,
    index: &SourceIndex,
    alternate: Option<&SourceIndex>,
    preview: &mut PluginImportPreview,
) {
    let Some(id) = reference.take() else { return };
    match (index.get(&id), alternate.and_then(|a| a.get(&id))) {
        (Some(Some(target)), None) | (None, Some(Some(target))) => {
            *reference = Some(target.clone())
        }
        (Some(_), Some(_)) | (Some(None), None) | (None, Some(None)) => {
            preview.diagnostic("Importer returned an ambiguous credential reference.", true)
        }
        _ => preview.diagnostic(
            "Importer returned an unresolved credential reference.",
            true,
        ),
    }
}

pub fn prepare_plugin_import(
    records: &[Value],
    existing: &SyncPayload,
    group: Option<&str>,
    password: impl FnMut(&Identity) -> Result<Option<String>, DomainError>,
) -> Result<PluginImport, DomainError> {
    let now = chrono::Utc::now().timestamp_millis();
    let mut plan = PluginImport::default();
    let mut key_ids = SourceIndex::new();
    let mut identity_ids = SourceIndex::new();
    let mut groups = HashSet::new();
    let preview = &mut plan.preview;
    for record in records {
        match record["type"].as_str() {
            Some("warning" | "error") => {
                preview.diagnostic(
                    record["message"].as_str().unwrap_or("Importer diagnostic"),
                    record["type"] == "error",
                );
                continue;
            }
            Some("progress") => continue,
            Some("draft") => {}
            _ => {
                preview.diagnostic("Invalid importer record.", true);
                continue;
            }
        }
        let draft = &record["draft"];
        let v = &draft["value"];
        let kind = draft["kind"].as_str().unwrap_or_default();
        let ok = match kind {
            "key" => normalize::key(v, now).map(|key| {
                register(&mut key_ids, v, &key.id, preview);
                plan.keys.push(key)
            }),
            "identity" => normalize::identity(v, now).map(|row| {
                register(&mut identity_ids, v, &row.id, preview);
                plan.identities.push(row)
            }),
            "host" => normalize::host(v, now).map(|host| plan.hosts.push(host)),
            "snippet" => normalize::snippet(v).map(|snippet| plan.snippets.push(snippet)),
            "group" => {
                let path = if v.is_string() {
                    v
                } else if v["path"].is_null() {
                    &v["label"]
                } else {
                    &v["path"]
                };
                normalize::text(path, 512).map(|s| {
                    if groups.insert(s) {
                        plan.groups.push(s.to_owned())
                    }
                })
            }
            _ => None,
        };
        if ok.is_none() {
            preview.diagnostic(&format!("Importer returned an invalid {kind} draft."), true)
        }
    }
    for host in &mut plan.hosts {
        resolve(&mut host.identity_id, &identity_ids, None, preview);
        resolve(&mut host.telnet_identity_id, &identity_ids, None, preview);
        resolve(&mut host.identity_file_id, &key_ids, None, preview);
        if let Some(config) = &mut host.plugin_connection {
            resolve(
                &mut config.credential_id,
                &identity_ids,
                Some(&key_ids),
                preview,
            );
        }
        preview.item(
            "host",
            &host.label,
            host.plugin_connection
                .as_ref()
                .map_or(&host.hostname, |c| &c.provider_id),
        );
    }
    for row in &mut plan.identities {
        resolve(&mut row.key_id, &key_ids, None, preview);
        let method = match row.auth_method {
            crate::models::IdentityAuthMethod::Password => "password",
            crate::models::IdentityAuthMethod::Key => "key",
            crate::models::IdentityAuthMethod::Certificate => "certificate",
        };
        preview.item(
            "identity",
            &row.label,
            &format!("{} · {method}", row.username),
        );
    }
    for row in &plan.keys {
        let source = if row.private_key.is_empty() {
            "reference"
        } else {
            "imported"
        };
        preview.item(
            "key",
            &row.label,
            &format!("{} · {source}", row.key_type.as_str()),
        );
    }
    for row in &plan.snippets {
        preview.item(
            "snippet",
            &row.label,
            if row.kind == Some(crate::models::SnippetKind::Script) {
                "script"
            } else {
                "snippet"
            },
        );
    }
    for name in &plan.groups {
        preview.item("group", name, "");
    }
    preview.counts = PluginImportCounts {
        hosts: plan.hosts.len(),
        keys: plan.keys.len(),
        identities: plan.identities.len(),
        snippets: plan.snippets.len(),
        groups: plan.groups.len(),
        ..Default::default()
    };
    if preview.validation_errors == 0 {
        plan.merge(existing, group, password)?;
    }
    Ok(plan)
}
