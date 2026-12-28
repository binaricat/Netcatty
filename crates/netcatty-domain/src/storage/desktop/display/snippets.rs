use super::{Reader, DomainError, SettingsDiskEnvelope};

pub(super) fn seed(db: &dyn Reader, initial: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    for (key, min, max) in [
        ("netcatty_snippets_panel_width_v1", 320., 720.),
        ("netcatty_script_editor_height_v1", 120., 480.),
        ("netcatty_snippet_script_editor_height_v1", 80., 520.),
    ] {
        if let Some(height) = db
            .read(key)?
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
        {
            initial
                .local_ui
                .insert(key.into(), height.clamp(min, max).into());
        }
    }
    // The two clients share a per-snippet map of the last confirmed strings.
    // One malformed row must not invalidate the other snippets' cached inputs.
    let key = "netcatty_snippet_var_values_v1";
    if let Some(mut rows) = db.read(key)?
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok())
    {
        rows.retain(|id, row| {
            let Some(fields) = row.as_object_mut() else { return false };
            fields.retain(|name, value| !name.is_empty() && value.is_string());
            !id.is_empty() && !fields.is_empty()
        });
        if !rows.is_empty() {
            initial.settings.extras.insert(key.into(), rows.into());
        }
    }
    Ok(())
}
