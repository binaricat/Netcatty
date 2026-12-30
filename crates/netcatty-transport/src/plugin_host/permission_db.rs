//! Host preferences in the profile's plugins/plugins.sqlite. Package IDs alone
//! do not identify an owner: the host's installation source is part of the key.
use super::*;
use netcatty_domain::plugin_market::InstalledPluginSource;
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn prefix(id: &str, source: &InstalledPluginSource) -> Result<String, String> {
    let source_id = match (source.kind.as_str(), source.origin.as_deref()) {
        ("local", None) if source.id == "local" => source.id.clone(),
        ("official", _) if source.catalog_id().is_some() => source.id.clone(),
        (kind @ ("github" | "third-party"), Some(origin))
            if source.id == format!("{kind}:{origin}") =>
        {
            format!("{kind}:{:x}", Sha256::digest(origin))
        }
        _ => return Err("Invalid plugin installation source".into()),
    };
    Ok(format!(
        "permission:source:{:x}:{id}:",
        Sha256::digest(source_id)
    ))
}

fn error(e: impl std::fmt::Display) -> String {
    format!("Plugin permission database: {e}")
}

pub(super) fn read(
    root: &Path,
    id: &str,
    source: &InstalledPluginSource,
) -> Result<BTreeMap<String, String>, String> {
    let mut modes = BTreeMap::new();
    let path = root.join("plugins.sqlite");
    let owner = prefix(id, source)?;
    if !path.try_exists().map_err(error)? {
        return Ok(modes);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(error)?;
    let mut query = db
        .prepare("SELECT key, value_json FROM plugin_host_preferences WHERE key GLOB ?1")
        .map_err(error)?;
    let mut rows = query.query([format!("{owner}*")]).map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        let key: String = row.get(0).map_err(error)?;
        let json: String = row.get(1).map_err(error)?;
        let mode: String = serde_json::from_str(&json).map_err(error)?;
        if !matches!(mode.as_str(), "allow" | "ask" | "deny") {
            return Err(error("invalid permission mode"));
        }
        modes.insert(format!("{id}:{}", &key[owner.len()..]), mode);
    }
    Ok(modes)
}

pub(super) fn save(
    root: &Path,
    id: &str,
    source: &InstalledPluginSource,
    permission: &str,
    mode: &str,
) -> Result<(), String> {
    let key = format!("{}{permission}", prefix(id, source)?);
    let mut db = Connection::open(root.join("plugins.sqlite")).map_err(error)?;
    db.busy_timeout(Duration::ZERO).map_err(error)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    // An empty profile needs the complete desktop schema. Never modify the
    // schema of an existing database or initialize a preferences-only file.
    if !tx
        .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |row| {
            row.get::<_, bool>(0)
        })
        .map_err(error)?
    {
        tx.execute_batch(include_str!("plugin_schema.sql"))
            .map_err(error)?;
    }
    tx.execute("INSERT INTO plugin_host_preferences(key,value_json,updated_at) VALUES (?1,?2,?3)
        ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at=excluded.updated_at",
        params![key, json!(mode).to_string(), audit_log::unix_millis_now()]).map_err(error)?;
    tx.commit().map_err(error)
}

pub(super) fn clear(root: &Path, id: &str, source: &InstalledPluginSource) -> Result<(), String> {
    let path = root.join("plugins.sqlite");
    if path.try_exists().map_err(error)? {
        let db =
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(error)?;
        db.execute(
            "DELETE FROM plugin_host_preferences WHERE key GLOB ?1",
            [format!("{}*", prefix(id, source)?)],
        )
        .map_err(error)?;
    }
    Ok(())
}
