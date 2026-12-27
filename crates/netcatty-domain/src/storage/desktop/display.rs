//! First launch only. Keep screen layout local to the device.
mod snippets;
mod panels;
use super::{json, Db, DomainError, Value};
use crate::models::SettingsDiskEnvelope;

pub(super) fn seed(db: &Db, initial: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    snippets::seed(db, initial)?;
    panels::seed(db, initial)?;
    let settings = &mut initial.settings;
    let flag = |key| db.read(key).map(|raw| raw?.parse::<bool>().ok());
    let number = |key| {
        db.read(key)
            .map(|raw| raw?.parse::<f32>().ok().filter(|n| n.is_finite()))
    };
    let text = |key| db.read(key).map(|raw| raw.filter(|s| !s.trim().is_empty()));
    if let Some(raw) = db.read("netcatty_window_opacity_v1")? {
        crate::appearance::window_opacity::import(&raw, settings);
    }
    for (key, field) in [
        (
            "netcatty_window_background_blur_v1",
            &mut settings.window_background_blur,
        ),
        (
            "netcatty_editor_word_wrap_v1",
            &mut settings.editor_word_wrap,
        ),
        ("netcatty_show_sftp_tab_v1", &mut settings.show_sftp_tab),
        (
            "netcatty_shell_only_tab_number_shortcuts_v1",
            &mut settings.shell_only_tab_number_shortcuts,
        ),
        (
            "netcatty_show_tab_number_badges_v1",
            &mut settings.show_tab_number_badges,
        ),
        (
            "netcatty_disable_terminal_font_zoom_v1",
            &mut settings.disable_terminal_font_zoom,
        ),
    ] {
        if let Some(value) = flag(key)? {
            *field = value;
        }
    }
    if let Some(style) = db
        .read("netcatty_workspace_focus_style_v1")?
        .filter(|v| matches!(v.as_str(), "border" | "dim"))
    {
        settings.workspace_focus_style = style;
    }
    if let Some(css) = text("netcatty_custom_css_v1")? {
        settings.custom_css = Some(css);
    }
    if let Some(themes) = db
        .read("netcatty_custom_themes_v1")?
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
    {
        settings.custom_terminal_themes = themes
            .into_iter()
            .filter(|theme| {
                serde_json::from_value::<crate::appearance::TerminalTheme>(theme.clone()).is_ok()
            })
            .collect();
    }
    for (field, value) in [
        (
            "appIconVariant",
            text("netcatty_app_icon_variant_v1")?.map(Value::String),
        ),
        (
            "removeTopTabsDragArea",
            flag("netcatty_remove_top_tabs_drag_area_v1")?.map(Value::Bool),
        ),
    ] {
        if let Some(value) = value {
            if let Some(prefs) = settings
                .extras
                .entry("appearancePrefs".to_owned())
                .or_insert_with(|| json!({}))
                .as_object_mut()
            {
                prefs.insert(field.into(), value);
            }
        }
    }
    let form = "netcatty_pf_prefer_form_mode_v1";
    let view = "netcatty_pf_view_mode_v1";
    if let Some(value) = flag(form)? {
        settings.extras.insert(form.into(), value.into());
    }
    if let Some(value) = db
        .read(view)?
        .filter(|s| matches!(s.as_str(), "grid" | "list"))
    {
        settings.extras.insert(view.into(), value.into());
    }
    if let Some(family) = text("netcatty_vault_notes_font_family_v1")? {
        settings.note_font_family = Some(family);
    }
    for (key, field) in [
        (
            "netcatty_vault_notes_font_size_v1",
            &mut settings.note_font_size,
        ),
        (
            "netcatty_vault_notes_code_font_size_v1",
            &mut settings.note_code_font_size,
        ),
    ] {
        if let Some(size) = number(key)? {
            *field = Some(size.clamp(10., 32.));
        }
    }
    let nav = "netcatty_vault_nav_config_v1";
    if let Some(value) = db
        .read(nav)?
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    {
        if value["order"].is_array() || value["hidden"].is_array() {
            initial.local_ui.insert(
                nav.into(),
                json!({"order":value["order"],"hidden":value["hidden"]}),
            );
        }
    }
    let width = "netcatty_vault_notes_tree_width_v1";
    let mode = "netcatty_vault_notes_editor_mode_v1";
    if let Some(value) = number(width)? {
        initial
            .local_ui
            .insert(width.into(), value.clamp(160., 520.).into());
    }
    if let Some(value) = db
        .read(mode)?
        .filter(|s| matches!(s.as_str(), "edit" | "preview" | "source"))
    {
        initial.local_ui.insert(mode.into(), value.into());
    }
    Ok(())
}
