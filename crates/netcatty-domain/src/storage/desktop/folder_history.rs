//! Electron retained paths but no directory identity or peer binding. These
//! records are display hints only, never input to the RDPDR grant store.
use super::*;
use crate::host_tree::{ancestor_group_paths, normalize_group_path, resolve_connection_host};
use crate::models::{Host, Identity};

impl FileVaultStore {
    pub fn desktop_folder_history(
        local: &Path,
        id: &str,
    ) -> Option<(Host, Vec<Identity>, Vec<Value>)> {
        if crate::profile_directory::profile_directory().as_deref() != Some(local) {
            return None;
        }
        #[cfg(target_os = "macos")]
        return history(&active(local)?.db, id);
        #[cfg(any(windows, target_os = "linux"))]
        {
            let root = first_run::electron_root()?;
            if !browser::unlocked(&root).ok()? {
                return None;
            }
            let db = Db::open(&root).ok()?;
            let rows = history(&db, id)?;
            browser::unlocked(&root).ok()?.then_some(rows)
        }
    }
}

fn history(db: &Db, id: &str) -> Option<(Host, Vec<Identity>, Vec<Value>)> {
    check_vault_apply(db.read(APPLY_IN_PROGRESS).ok()?).ok()?;
    let raw = db
        .read("netcatty_remote_desktop_shared_folders_v1")
        .ok()??;
    let mut folders: Value = serde_json::from_str(&raw).ok()?;
    let Value::Array(rows) = folders.as_object_mut()?.remove(id)? else {
        return None;
    };
    let hosts: Vec<Value> = serde_json::from_str(&db.read("netcatty_hosts_v1").ok()??).ok()?;
    let mut matching = hosts.into_iter().filter(|row| row["id"] == id);
    let mut row = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    crate::models::sync::legacy_rows::host(&mut row);
    // An explicit host password prevents inheriting the group's identity.
    if row
        .as_object_mut()?
        .remove("password")
        .is_some_and(|v| !v.is_null())
    {
        row["gpuiHostPassword"] = json!(true);
    }
    let host: Host = serde_json::from_value(row).ok()?;
    let mut groups = Vec::new();
    if let Some(group) = host.group.as_deref() {
        let ancestors = ancestor_group_paths(group);
        let mut seen = std::collections::HashSet::new();
        if let Some(raw) = db.read("netcatty_group_configs_v1").ok()? {
            for mut config in serde_json::from_str::<Vec<Value>>(&raw).ok()? {
                let path = normalize_group_path(config["path"].as_str().unwrap_or_default());
                if !ancestors.contains(&path) {
                    continue;
                }
                if !seen.insert(path) {
                    return None;
                }
                crate::models::sync::legacy_rows::numeric_port(&mut config, "port");
                config.as_object_mut()?.remove("password");
                groups.push(serde_json::from_value(config).ok()?);
            }
        }
    }
    let host = resolve_connection_host(&host, &groups, None, &[]);
    let mut identities = Vec::new();
    for key in [
        host.identity_id.as_deref(),
        host.rdp_config
            .as_ref()
            .and_then(|c| c.identity_id.as_deref()),
    ]
    .into_iter()
    .flatten()
    .filter(|key| !key.is_empty())
    {
        if identities.iter().any(|i: &Identity| i.id == key) {
            continue;
        }
        let entries: Vec<Value> =
            serde_json::from_str(&db.read("netcatty_identities_v1").ok()??).ok()?;
        let mut matching = entries.into_iter().filter(|row| row["id"] == key);
        let mut row = matching.next()?;
        if matching.next().is_some() {
            return None;
        }
        row.as_object_mut()?.remove("password");
        identities.push(serde_json::from_value(row).ok()?);
    }
    Some((host, identities, rows))
}

#[cfg(all(test, any(windows, target_os = "linux")))]
#[test]
fn history_resolves_an_ancestor_login_and_legacy_port() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    db::install_fixture(
        &root,
        &[
            (
                "netcatty_hosts_v1",
                r#"[{"id":"lab","hostname":"lab.invalid","username":"","port":"3395","label":"Lab","group":"A/B","protocol":"rdp"}]"#,
            ),
            (
                "netcatty_group_configs_v1",
                r#"[{"path":"A","rdpConfig":{"username":"tester"}}]"#,
            ),
            ("netcatty_remote_desktop_shared_folders_v1", r#"{"lab":[]}"#),
        ],
    );
    let db = Db::open(&root).unwrap();
    let (host, _, _) = history(&db, "lab").unwrap();
    assert_eq!(host.port, Some(3395));
    assert_eq!(host.rdp_config.unwrap().username.as_deref(), Some("tester"));
    assert!(history(&db, "other").is_none());
    drop(db);
    fs::remove_dir_all(root).unwrap();
}
