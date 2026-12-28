//! Device-local terminal layout. Never restore commands or broadcast authorization.
use super::{json, Reader, DomainError, SettingsDiskEnvelope, Value};

pub(super) fn seed(db: &dyn Reader, initial: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    for (key, min, max) in [
        ("netcatty_port_forwarding_panel_width_v1", 320., 720.),
        ("netcatty_vault_host_panel_width_v1", 320., 720.),
        ("netcatty_side_panel_width", 280., 1200.),
        ("netcatty_side_panel_height", 200., 1200.),
        ("netcatty_terminal_host_tree_width_v1", 176., 360.),
    ] {
        if let Some(n) = number(db, key)? {
            initial
                .local_ui
                .insert(key.into(), n.clamp(min, max).into());
        }
    }
    for key in [
        "netcatty_terminal_host_tree_collapsed_v1",
        "netcatty_terminal_compose_bar_open_v1",
        "netcatty_terminal_search_open_v1",
    ] {
        if let Some(value) = db.read(key)?.and_then(|s| s.parse::<bool>().ok()) {
            initial.local_ui.insert(key.into(), value.into());
        }
    }
    let toolbar = "netcatty_terminal_host_tree_toolbar_layout_v1";
    if let Some(layout) = db
        .read(toolbar)?
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    {
        if layout.is_array() {
            initial.local_ui.insert(toolbar.into(), layout);
        } else if layout["order"].is_array() || layout["placement"].is_object() {
            initial.local_ui.insert(
                toolbar.into(),
                json!({
                    "order": layout["order"], "placement": layout["placement"]
                }),
            );
        }
    }

    // The compose service reads these two options from settings extras.
    let height = "netcatty_compose_bar_height_v1";
    if let Some(n) = number(db, height)? {
        initial
            .settings
            .extras
            .insert(height.into(), n.clamp(72., 360.).into());
    }
    let pins = "netcatty_compose_bar_pinned_snippets_v1";
    if let Some(ids) = db
        .read(pins)?
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
    {
        let mut seen = std::collections::HashSet::new();
        let unique = ids
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| !id.is_empty() && seen.insert(*id))
            .collect::<Vec<_>>();
        initial.settings.extras.insert(pins.into(), json!(unique));
    }
    Ok(())
}

fn number(db: &dyn Reader, key: &str) -> Result<Option<f32>, DomainError> {
    Ok(db
        .read(key)?
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|n| n.is_finite()))
}
