use super::*;
use crate::importers::host_merge_identity_key;
fn draft(a: &Value) -> Result<Host, String> {
    if !a.is_object() {
        return Err("host must be an object.".into());
    }
    let first = |keys: &[&str]| keys.iter().find_map(|k| a.get(k).filter(|v| !v.is_null()));
    let string = |keys: &[&str]| -> Result<String, String> {
        first(keys)
            .map(|v| {
                v.as_str()
                    .map(|s| s.trim().to_owned())
                    .ok_or_else(|| format!("{} must be a string.", keys[0]))
            })
            .unwrap_or(Ok(String::new()))
    };
    let hostname = string(&["hostname", "host", "ip"]).unwrap_or_default();
    if hostname.is_empty() {
        return Err("hostname is required.".into());
    }
    safe(&hostname, "hostname")?;
    if hostname.contains(char::is_whitespace) {
        return Err("hostname must not contain whitespace.".into());
    }
    let supplied = |k: &str| {
        a.get(k)
            .filter(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
    };
    let proto = protocol(supplied("protocol").unwrap_or(&json!("ssh")), false)?;
    let mut h = Host {
        id: new_id(),
        hostname,
        created_at: Some(now_ms()),
        protocol: Some(proto),
        ssh_input_compatibility: Some(false),
        ..Host::default()
    };
    let os = if kind(&h) == "rdp" { "windows" } else { "auto" };
    set_os(&mut h, supplied("os").unwrap_or(&json!(os)))?;
    h.port = Some(match supplied("port") {
        Some(v) => port(v).ok_or(PORT_ERROR)?,
        None => default_port(kind(&h)),
    });
    h.label = string(&["label", "name"])?;
    if h.label.is_empty() {
        h.label.clone_from(&h.hostname)
    }
    h.username = string(&["username"])?;
    safe(&h.label, "label")?;
    safe(&h.username, "username")?;
    h.save_password = a
        .get("savePassword")
        .map(|v| flag(v).ok_or("savePassword must be true or false."))
        .transpose()?;
    if !a["password"].is_null() {
        let password = field(a, "password")?;
        if !password.is_empty() && h.save_password != Some(false) {
            h.password = Some(password.into())
        }
    }
    let path = string(&["keyPath", "keypath"])?;
    safe(&path, "keyPath")?;
    if !a["passphrase"].is_null() && !field(a, "passphrase")?.is_empty() && path.is_empty() {
        return Err("keyPath is required when passphrase is provided.".into());
    }
    h.tags = tags(&a["tags"])?;
    h.group = group(&string(&["group"])?);
    let notes = string(&["notes"])?;
    h.notes = (!notes.is_empty()).then_some(notes);
    if !path.is_empty() {
        h.identity_file_paths = Some(vec![path]);
        h.auth_method = Some(HostAuthMethod::Key);
        h.auth_policy_version = Some(1);
        h.use_ssh_agent = Some(false);
    } else if matches!(kind(&h), "rdp" | "vnc") && h.password.is_some() {
        h.auth_method = Some(HostAuthMethod::Password);
        h.auth_policy_version = Some(1);
    }
    serial::desktop(&mut h, a);
    Ok(h)
}

pub(super) fn batch(p: &mut SyncPayload, a: &Value) -> Result<HostChanges, String> {
    let parsed;
    let input = if let Some(s) = a["hosts"].as_str() {
        if s.trim().is_empty() {
            return Err("hosts is required.".into());
        }
        parsed =
            serde_json::from_str::<Value>(s).map_err(|_| "hosts must be a JSON array string.")?;
        &parsed
    } else {
        &a["hosts"]
    };
    let rows = input
        .as_array()
        .ok_or("hosts must be a JSON array of host objects.")?;
    if rows.is_empty() {
        return Err("hosts array is empty.".into());
    }
    let dry = flag(&a["dryRun"]).unwrap_or(false);
    let skip = !dry && flag(&a["skipDuplicates"]).unwrap_or(true);
    let existing: HashSet<_> = p.hosts.iter().map(host_merge_identity_key).collect();
    let mut issues = vec![];
    let mut duplicates = vec![];
    let mut preview = vec![];
    let mut result = HostChanges::default();
    for (index, row) in rows.iter().enumerate() {
        let host = match draft(row) {
            Ok(h) => h,
            Err(error) => {
                issues.push(json!({"index":index,"error":error}));
                continue;
            }
        };
        if skip && existing.contains(&host_merge_identity_key(&host)) {
            duplicates.push(host_metadata(host));
            continue;
        }
        preview.push(host_metadata(host.clone()));
        if !dry {
            if let Some(pass) = row["passphrase"].as_str().filter(|s| !s.is_empty()) {
                result.passphrases.push((
                    host.identity_file_paths.as_ref().unwrap()[0].clone(),
                    pass.to_owned(),
                ));
            }
            add_group(p, &host);
            p.hosts.push(host);
        }
    }
    let valid = preview.len() + duplicates.len();
    result.reply = if valid == 0 {
        json!({"ok":false,"error":issues[0]["error"],"issues":issues})
    } else if dry {
        json!({"ok":true,"dryRun":true,"parsedCount":rows.len(),"validCount":valid,"issues":issues,"previewHosts":preview})
    } else if preview.is_empty() {
        json!({"ok":false,"error":"No new hosts were added (all duplicates or invalid).","issues":issues,"skippedExistingCount":duplicates.len(),"previewHosts":duplicates})
    } else {
        result.changed = true;
        json!({"ok":true,"dryRun":false,"parsedCount":rows.len(),"validCount":valid,"addedCount":preview.len(),"skippedExistingCount":duplicates.len(),"issues":issues,"previewHosts":preview})
    };
    Ok(result)
}
