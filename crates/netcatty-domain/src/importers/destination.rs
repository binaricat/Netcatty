//! Group selection and same-destination merging for host imports.
use super::{Host, HostProtocol, ImportFormat, VaultImportResult};
use std::collections::{HashMap, HashSet};

fn normalized_group(value: &str) -> String {
    crate::host_tree::normalize_group_path(&value.replace('\\', "/"))
}

pub fn import_group_name(value: &str) -> Option<String> {
    let group = normalized_group(value);
    (!group.is_empty()).then_some(group)
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct MergeKey {
    protocol: String,
    address: String,
    group: String,
    port: Option<u16>,
    username: String,
    shell: Option<(
        String,
        Option<String>,
        Option<String>,
        Option<Vec<String>>,
        Option<String>,
    )>,
}

pub(super) fn key(host: &Host) -> MergeKey {
    let protocol = host
        .protocol
        .as_ref()
        .map(HostProtocol::as_str)
        .unwrap_or("ssh")
        .to_lowercase();
    let local = protocol == "local";
    MergeKey {
        protocol,
        address: host.hostname.to_lowercase(),
        group: normalized_group(host.group.as_deref().unwrap_or("")),
        username: host.username.to_lowercase(),
        port: if local {
            Some(host.port.unwrap_or(22))
        } else {
            host.port
        },
        shell: local.then(|| {
            (
                host.os.clone(),
                host.local_shell.clone(),
                host.local_shell_name.clone(),
                host.local_shell_args.clone(),
                host.local_start_dir.clone(),
            )
        }),
    }
}

pub(super) fn normalize_key_path_key(key_path: &str) -> String {
    let bytes = key_path.as_bytes();
    let is_windows = (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\'))
        || matches!(bytes, [b'/' | b'\\', b'/' | b'\\', ..]);
    if is_windows {
        key_path.replace('\\', "/").to_lowercase()
    } else {
        key_path.to_owned()
    }
}

fn has_key_path(host: &Host) -> bool {
    host.identity_file_paths
        .iter()
        .flatten()
        .any(|path| !path.trim().is_empty())
}

pub(super) fn merge_host(host: &mut Host, other: Host) {
    for tag in other.tags {
        if !host.tags.contains(&tag) {
            host.tags.push(tag);
        }
    }
    if host.password.as_deref().unwrap_or("").is_empty()
        && other.password.as_deref().is_some_and(|p| !p.is_empty())
    {
        host.password = other.password;
    }
    if !has_key_path(host)
        && other
            .identity_file_paths
            .as_ref()
            .is_some_and(|v| !v.is_empty())
    {
        host.identity_file_paths = other.identity_file_paths;
        host.auth_method = other.auth_method;
        host.auth_policy_version = other.auth_policy_version;
        host.use_ssh_agent = other.use_ssh_agent;
    }
    if host.identity_id.is_none()
        && host.telnet_identity_id.is_none()
        && host.identity_file_id.is_none()
        && !has_key_path(host)
        && host.password.as_deref().unwrap_or("").is_empty()
    {
        host.identity_id = other.identity_id;
        host.telnet_identity_id = other.telnet_identity_id;
        host.identity_file_id = other.identity_file_id;
    }
    if host.label == host.hostname && !other.label.is_empty() && other.label != other.hostname {
        host.label = other.label;
    }
    if host.group.is_none() && other.group.is_some() {
        host.group = other.group;
    }
}

impl VaultImportResult {
    pub fn apply_group(&mut self, format: ImportFormat, destination: &str) {
        let Some(group) = import_group_name(destination) else {
            return;
        };
        self.groups = vec![group.clone()];
        for host in &mut self.hosts {
            host.group = Some(group.clone());
        }
        if matches!(format, ImportFormat::SecureCrt | ImportFormat::FinalShell) {
            return;
        }
        self.stats.duplicates += self.dedupe_source_hosts();
    }

    /// Merge hosts that share the official merge key; returns how many were merged.
    pub fn dedupe_source_hosts(&mut self) -> usize {
        let before = self.hosts.len();
        let mut positions: HashMap<MergeKey, usize> = HashMap::new();
        let mut remap = HashMap::new();
        let mut retained: Vec<Host> = Vec::new();
        for host in self.hosts.drain(..) {
            let endpoint = key(&host);
            if let Some(&index) = positions.get(&endpoint) {
                remap.insert(host.id.clone(), retained[index].id.clone());
                merge_host(&mut retained[index], host);
            } else {
                positions.insert(endpoint, retained.len());
                retained.push(host);
            }
        }
        self.hosts = retained;
        self.remap_retained(&remap);
        before - self.hosts.len()
    }

    /// Fill `stats` the way Electron's importers do: `parsed` counts every source entry
    /// that carried a hostname (kept hosts plus merged duplicates plus skipped entries)
    /// and `imported` the hosts left after in-source duplicates were merged.
    pub fn finalize_stats(&mut self) {
        self.stats.duplicates += self.dedupe_source_hosts();
        self.finish_stats();
    }

    /// Recompute `parsed` and `imported` from hosts that are already deduplicated.
    pub fn finish_stats(&mut self) {
        self.stats.parsed = self.hosts.len() + self.stats.duplicates + self.stats.skipped;
        self.stats.imported = self.hosts.len();
    }

    /// Preserve separate profiles when the source format gives each profile its own identity.
    pub fn skip_existing(&mut self, format: ImportFormat, existing: &[Host]) -> usize {
        if matches!(
            format,
            ImportFormat::SecureCrt | ImportFormat::FinalShell | ImportFormat::NetcattyJson
        ) {
            return 0;
        }
        let existing: HashMap<_, _> = existing
            .iter()
            .map(|host| (key(host), host.id.as_str()))
            .collect();
        let mut skipped = 0;
        let mut remap = HashMap::new();
        self.hosts.retain(|host| {
            if let Some(id) = existing.get(&key(host)) {
                skipped += 1;
                if *id != host.id {
                    remap.insert(host.id.clone(), (*id).to_owned());
                }
                false
            } else {
                true
            }
        });
        if skipped > 0 {
            self.remap_retained(&remap);
        }
        skipped
    }

    fn remap_retained(&mut self, remap: &HashMap<String, String>) {
        for host in &mut self.hosts {
            if let Some(chain) = &mut host.host_chain {
                if chain.host_ids.is_empty() {
                    continue;
                }
                let mut seen = HashSet::new();
                let ids: Vec<_> = chain
                    .host_ids
                    .iter()
                    .map(|id| remap.get(id).unwrap_or(id))
                    .filter(|id| !id.is_empty() && **id != host.id && seen.insert((*id).clone()))
                    .cloned()
                    .collect();
                if ids.is_empty() {
                    host.host_chain = None;
                } else if ids != chain.host_ids {
                    chain.host_ids = ids;
                    chain.extras.clear();
                }
            }
        }
        if self.csv_passphrases.is_empty() {
            return;
        }
        // Compare selected identity files with the same Windows/UNC rules as
        // CSV parsing. Keep original paths for the host and passphrase store.
        let selected_paths: HashSet<_> = self
            .hosts
            .iter()
            .filter_map(|host| {
                host.identity_file_paths
                    .as_ref()?
                    .iter()
                    .map(|p| p.trim())
                    .find(|p| !p.is_empty())
                    .map(normalize_key_path_key)
            })
            .collect();
        self.csv_passphrases
            .retain(|(path, _)| selected_paths.contains(&normalize_key_path_key(path)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BuiltInHostProtocol, HostChainConfig};

    #[test]
    fn csv_destination_keeps_only_passphrases_for_the_retained_key_path() {
        use crate::importers::{CsvImporter, VaultImporter};

        for (first, second, keep) in [
            (r"C:\Keys\Work", "c:/keys/work", true),
            (r"\\Srv\Team\K", "//srv/team/k", true),
            ("/home/key", "/home/KEY", false),
            ("/home/k1", "/home/k2", false),
            (r"C:\Keys\Work", "c:/keys/not-work", false),
        ] {
            let csv = format!(
                "Groups,Hostname,KeyPath,Passphrase\nA,x,{first},\nB,x,{second},fixture\n"
            );
            let mut result = CsvImporter.import_str(&csv).unwrap();
            assert_eq!(result.hosts.len(), 2);
            result.apply_group(ImportFormat::Csv, "New");
            assert_eq!(result.hosts.len(), 1);
            assert_eq!(result.hosts[0].identity_file_paths.as_ref().unwrap()[0], first);
            let expected = if keep {
                vec![(second.to_owned(), "fixture".to_owned())]
            } else {
                vec![]
            };
            assert_eq!(result.csv_passphrases, expected, "{first} vs {second}");
        }
    }

    #[test]
    fn csv_destination_repeated_dedupe_preserves_alias_but_rejects_conflicts() {
        use crate::importers::{CsvImporter, VaultImporter};

        let source = "Hostname,KeyPath,Passphrase\nx,C:\\Keys\\Work,\nx,c:/keys/work,fixture\n";
        let mut parsed = CsvImporter.import_str(source).unwrap();
        assert_eq!(parsed.hosts.len(), 1);
        parsed.dedupe_source_hosts();
        assert_eq!(
            parsed.csv_passphrases,
            [("c:/keys/work".to_owned(), "fixture".to_owned())]
        );

        let conflicting = format!("{source}x,C:/KEYS/WORK,other\n");
        let mut parsed = CsvImporter.import_str(&conflicting).unwrap();
        parsed.apply_group(ImportFormat::Csv, "New");
        assert!(parsed.csv_passphrases.is_empty());
        assert!(parsed.warnings.iter().any(|warning| warning.contains("Conflicting")));
    }

    #[test]
    fn relocated_sessions_merge_tags_and_fix_jumps_but_keep_different_local_programs() {
        let relay = Host {
            id: "r1".into(),
            hostname: "relay.invalid".into(),
            label: "relay.invalid".into(),
            tags: vec!["old".into()],
            ..Default::default()
        };
        let second = Host {
            id: "r2".into(),
            label: "Relay".into(),
            tags: vec!["new".into()],
            group: Some("elsewhere".into()),
            ..relay.clone()
        };
        let target = Host {
            id: "target".into(),
            hostname: "dest.invalid".into(),
            host_chain: Some(HostChainConfig {
                host_ids: vec!["r2".into(), "r1".into(), "external".into(), "target".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        let shell = Host {
            id: "sh".into(),
            hostname: "localhost".into(),
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
            local_shell: Some("/bin/sh".into()),
            ..Default::default()
        };
        let bash = Host {
            id: "bash".into(),
            local_shell: Some("/bin/bash".into()),
            ..shell.clone()
        };
        let mut result = VaultImportResult {
            hosts: vec![relay, second, target, shell, bash],
            ..Default::default()
        };
        let mut securecrt = result.clone();
        securecrt.apply_group(ImportFormat::SecureCrt, "operations");
        assert_eq!(securecrt.hosts.len(), 5);
        result.apply_group(ImportFormat::Csv, " /Ops \\ Day/ ");
        assert_eq!(result.groups, ["Ops/Day"]);
        assert_eq!(result.hosts.len(), 4);
        assert!(
            result
                .hosts
                .iter()
                .all(|h| h.group.as_deref() == Some("Ops/Day"))
        );
        assert_eq!(result.hosts[0].tags, ["old", "new"]);
        assert_eq!(result.hosts[0].label, "Relay");
        assert_eq!(
            result.hosts[1].host_chain.as_ref().unwrap().host_ids,
            ["r1", "external"]
        );
    }
}
