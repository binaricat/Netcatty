//! Electron useAIState boot, before the migrationCompleted marker. Never
//! replace a record already held in IDB. A valid empty primary vetoes full restore.
use super::*;
const LIVE: &str = "netcatty_ai_sessions_v1";
const CHUNKS: &str = "netcatty_ai_sessions_overflow_v1";
const DISK: &str = "netcatty_ai_sessions_disk_overflow_v1";

#[cfg(target_os="macos")]
pub(in super::super) fn has_legacy(
    reader: &db::Startup<'_>,
    root: &Path,
) -> std::result::Result<bool, DomainError> {
    Ok(reader.contains(LIVE)?
        || reader.contains(CHUNKS)?
        || reader.contains(DISK)?
        || generations(root).is_some_and(|files| !files.is_empty()))
}

fn valid(row: &Value) -> bool {
    netcatty_catty_core::valid_chat(row)
        && row["id"].as_str().is_some_and(|id| !id.is_empty())
        && row["updatedAt"].is_u64()
        && matches!(
            row["scope"]["type"].as_str(),
            Some("terminal" | "workspace" | "global")
        )
}

fn generations(root: &Path) -> Option<BTreeSet<PathBuf>> {
    let dir = root.join("ai-sessions-backup");
    check_directory(&dir).ok()?;
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        if name
            .to_str()
            .is_some_and(|s| s.starts_with("ai-sessions-") && s.ends_with(".json"))
        {
            files.insert(entry.path());
            if files.len() > 5 {
                files.pop_first();
            }
        }
    }
    Some(files)
}

fn latest(root: &Path) -> Option<Vec<Value>> {
    for path in generations(root)?.into_iter().rev() {
        let Ok(file) = open(&path) else { continue };
        let mut bytes = Vec::new();
        if file
            .take(MAX_TOTAL as u64 + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() > MAX_TOTAL
        {
            continue;
        }
        if let Ok(rows) = serde_json::from_slice::<Vec<Value>>(&bytes) {
            // An empty generation explicitly clears all previous generations.
            if rows.is_empty() || rows.iter().any(netcatty_catty_core::valid_chat) {
                return Some(rows);
            }
        }
    }
    None
}

#[cfg(test)]
#[cfg(target_os = "macos")]
pub(super) fn recover(
    data: &Desktop,
    items: &mut Imported,
    recovery: Option<&str>,
) -> std::result::Result<(), DomainError> {
    recover_from(data, &data.db, items, recovery)
}

pub(super) fn recover_from(
    data: &Desktop,
    db: &dyn seed::Reader,
    items: &mut Imported,
    recovery: Option<&str>,
) -> std::result::Result<(), DomainError> {
    let Ok(mut occupied) = blocked(recovery) else {
        return Ok(());
    };
    occupied.append(&mut items.unreadable_ids);
    for row in items.chats.iter().flatten() {
        if let Some(id) = row["id"].as_str() {
            occupied.insert(id.to_owned());
        }
    }
    let partial = !occupied.is_empty() || items.report.skipped_chats > 0;
    let mut missing = db
        .read(DISK)?
        .and_then(|s| serde_json::from_str::<BTreeSet<String>>(&s).ok())
        .unwrap_or_default();
    missing.retain(|id| !occupied.contains(id));
    if partial && missing.is_empty() {
        return Ok(());
    }
    let mut chunks = String::new();
    for i in 1..=1024 {
        let key = if i == 1 {
            CHUNKS.to_owned()
        } else {
            format!("{CHUNKS}_{i}")
        };
        let Some(chunk) = db.read(&key)? else {
            break;
        };
        if chunks.len() + chunk.len() > MAX_TOTAL {
            chunks.clear();
            break;
        }
        chunks.push_str(&chunk);
    }
    let live = db.read(LIVE)?;
    let no_primary = chunks.is_empty() && live.is_none() && missing.is_empty();
    let mut primary_is_array = false;
    let mut rows = Vec::<Value>::new();
    let mut positions = BTreeMap::<String, usize>::new();
    let mut invalid_rows = 0;
    let mut add = |mut row: Value, disk: bool| {
        let id = row["id"].as_str().unwrap_or_default();
        if (partial || disk) && !missing.contains(id) {
            return;
        }
        if !valid(&row) {
            if !disk {
                invalid_rows += 1;
            }
            return;
        }
        let index = *positions.entry(id.to_owned()).or_insert(rows.len());
        attachments::strip_oversized(&mut row);
        if index == rows.len() {
            rows.push(row)
        } else if row["updatedAt"].as_u64() >= rows[index]["updatedAt"].as_u64() {
            rows[index] = row;
        }
    };
    if !missing.is_empty() {
        for row in latest(&data.root).unwrap_or_default() {
            add(row, true)
        }
    }
    for (primary, raw) in [(false, Some(chunks.as_str())), (true, live.as_deref())] {
        let Some(raw) = raw.filter(|s| !s.is_empty()) else {
            continue;
        };
        if let Ok(slice) = serde_json::from_str::<Vec<Value>>(raw) {
            primary_is_array |= primary;
            for row in slice {
                add(row, false)
            }
        } else {
            items.report.skipped_chats += 1;
        }
    }
    // Only uninitialized profiles get full backup recovery. The source
    // preference affects retention here and never enables network access.
    if !partial && missing.is_empty() && rows.is_empty() && !primary_is_array {
        if let Some(backup) = restore_uninitialized(data, db)? {
            rows = backup;
        } else if no_primary {
            return Ok(());
        }
    }
    items.report.skipped_chats += invalid_rows;
    items.report.skipped_chats += missing
        .iter()
        .filter(|id| !positions.contains_key(*id))
        .count();
    let sessions = items.chats.get_or_insert_with(Vec::new);
    sessions.extend(rows);
    sessions.sort_by_key(|r| std::cmp::Reverse(r["updatedAt"].as_u64().unwrap_or_default()));
    Ok(())
}

fn restore_uninitialized(data: &Desktop, db: &dyn seed::Reader) -> std::result::Result<Option<Vec<Value>>, DomainError> {
    let Some(mut backup) = latest(&data.root) else {
        return Ok(None);
    };
    backup.retain(valid);
    backup.sort_by_key(|r| std::cmp::Reverse(r["updatedAt"].as_u64().unwrap_or_default()));
    let synced = db
        .read("netcatty_cloud_sync_ai_sessions_v1")?
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .is_some_and(|v| v["enabled"] == true);
    if !synced {
        let mut ai = crate::models::AiSettings::default();
        if let Some(cap) = db.read("netcatty_ai_session_message_cap_v1")? {
            ai.extras.insert("sessionMessageCap".into(), cap.into());
        }
        backup.truncate(1000);
        let cap = ai.session_message_cap();
        for row in &mut backup {
            netcatty_catty_core::retain_messages(row, cap);
        }
    }
    for row in &mut backup {
        attachments::strip_oversized(row);
    }
    Ok(Some(backup))
}
