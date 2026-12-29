//! Electron device preferences and the independent global bookmark collection.
use super::*;
use crate::models::SftpBookmark;

const LOCAL: &str = "netcatty_sftp_local_bookmarks_v1";
const GLOBAL: &str = "netcatty_sftp_global_bookmarks_v1";
const TOOLBAR: &str = "netcatty_sftp_toolbar_layout_v1";
const COLUMNS: &str = "netcatty_sftp_visible_columns_v1";
const DIRECTORIES: &str = "netcatty_sftp_directories_first_v1";

pub(super) fn seed(db: &dyn Reader, envelope: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    let read = |key: &str| db.json::<Value>(key);
    for (key, min) in [
        ("netcatty_sftp_transfer_panel_height_v1", 112.0),
        ("netcatty_sftp_transfer_child_name_width_v1", 160.0),
    ] {
        if let Some(value) = db
            .read(key)?
            .and_then(|raw| raw.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
        {
            envelope
                .local_ui
                .insert(key.into(), value.clamp(min, 480.0).into());
        }
    }
    if let Some(v @ Value::Bool(_)) = read(DIRECTORIES)? {
        envelope.local_ui.insert(DIRECTORIES.into(), v);
    }
    if let Some(mut v @ Value::Object(_)) = read(COLUMNS)? {
        v.as_object_mut().unwrap().retain(|k, v| {
            matches!(k.as_str(), "size" | "modified" | "type" | "owner") && v.is_boolean()
        });
        v["name"] = true.into();
        envelope.local_ui.insert(COLUMNS.into(), v);
    }
    if let Some(v @ (Value::Array(_) | Value::Object(_))) = read(TOOLBAR)? {
        envelope.local_ui.insert(TOOLBAR.into(), v);
    }
    for key in [LOCAL, GLOBAL] {
        let Some(Value::Array(values)) = read(key)? else {
            continue;
        };
        // Filtering invalid records down to zero is not a user clear.
        if key == GLOBAL && values.is_empty() {
            super::super::seed::mark_explicit(envelope, "sftpGlobalBookmarks");
        }
        let mut seen = std::collections::HashSet::new();
        let entries: Vec<_> = values
            .into_iter()
            .filter_map(|mut v| {
                // The enclosing key determines scope in Electron, not a
                // redundant flag on an individual bookmark.
                if db.recovering() && v.get("global").is_some_and(|g| !g.is_boolean() && !g.is_null()) {
                    db.malformed();
                    v["global"] = Value::Null;
                }
                let mut entry = serde_json::from_value::<SftpBookmark>(v).inspect_err(|_| db.malformed()).ok()?;
                if entry.id.is_empty()
                    || entry.path.is_empty()
                    || entry.path.contains('\0')
                    || !seen.insert(entry.id.clone())
                {
                    return None;
                }
                entry.global = (key == GLOBAL).then_some(true);
                Some(entry)
            })
            .collect();
        if key == GLOBAL {
            envelope.settings.sftp_global_bookmarks = entries;
        } else {
            envelope
                .local_ui
                .insert(key.into(), serde_json::json!(entries));
        }
    }
    Ok(())
}
