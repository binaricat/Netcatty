//! Import Electron's app-wide host preferences separately from window-local list state.
#[cfg(test)]
use super::Db;
use super::{seed::Reader, DomainError, Value};
use crate::models::SettingsDiskEnvelope;

const PANEL_TABS: &str = "netcatty_terminal_side_panel_tab_layout_v1";
const PANEL_ORDER: &str = "netcatty_terminal_side_panel_tab_order_v1";
const SYSTEM_TABS: &str = "netcatty_system_manager_tab_layout_v1";
pub(super) const PROXY: &str = "netcatty_global_default_proxy_profile_v1";
const AUTO_IMPORT: &str = "netcatty_auto_import_system_known_hosts_v1";
const VIEW: &str = "netcatty_vault_hosts_view_mode_v1";
const SORT: &str = "netcatty_vault_hosts_sort_mode_v1";
const EXPANDED: &str = "netcatty_vault_hosts_tree_expanded_v1";
const WIDTH: &str = "netcatty_vault_sidebar_width_v1";
const COLLAPSED: &str = "netcatty_vault_sidebar_collapsed_v1";

pub(super) fn seed(db: &dyn Reader, initial: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    let settings = &mut initial.settings;
    if let Some(raw) = db.read(PROXY)? {
        let id = raw.trim();
        settings.default_proxy_profile_id = (!id.is_empty()).then(|| id.to_owned());
        // Electron distinguishes a saved direct connection ("") from a missing
        // preference when preparing the next sync. Keep the native exporter aware.
        if let Some(fields) = initial
            .local_ui
            .entry("explicitCloudPreferences".into())
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
        {
            if !fields.iter().any(|field| field == "defaultProxyProfileId") {
                fields.push("defaultProxyProfileId".into());
            }
        }
    }
    if let Some(enabled) = db.flag(AUTO_IMPORT)? {
        let prefs = settings
            .extras
            .entry("appearancePrefs".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !prefs.is_object() {
            *prefs = Value::Object(Default::default());
        }
        prefs["autoImportKnownHosts"] = enabled.into();
    }
    for (key, field) in [
        (
            "netcatty_show_recent_hosts_v1",
            &mut settings.show_recent_hosts,
        ),
        (
            "netcatty_show_only_ungrouped_hosts_in_root_v1",
            &mut settings.show_only_ungrouped_hosts_in_root,
        ),
        ("netcatty_show_sftp_tab_v1", &mut settings.show_sftp_tab),
        (
            "netcatty_show_host_tree_sidebar_v1",
            &mut settings.show_host_tree_sidebar,
        ),
    ] {
        if let Some(value) = db.flag(key)? {
            *field = value;
        }
    }
    if let Some(value) = db
        .read("netcatty_host_click_behavior_v1")?
        .filter(|s| matches!(s.as_str(), "connect" | "select"))
    {
        settings.host_click_behavior = value;
    }
    for (electron, native) in [
        (
            "netcatty_vault_keys_view_mode_v1",
            "netcatty_keychain_view_mode_v1",
        ),
        (
            "netcatty_vault_proxy_profiles_view_mode_v1",
            "netcatty_proxies_view_mode_v1",
        ),
        (
            "netcatty_vault_known_hosts_view_mode_v1",
            "netcatty_known_hosts_view_mode_v1",
        ),
        (
            "netcatty_vault_snippets_view_mode_v1",
            "netcatty_vault_snippets_view_mode_v1",
        ),
    ] {
        if let Some(value) = db
            .read(electron)?
            .filter(|s| matches!(s.as_str(), "grid" | "list"))
        {
            settings.extras.insert(native.into(), value.into());
        }
    }
    let local = &mut initial.local_ui;
    for key in [SYSTEM_TABS, PANEL_TABS, PANEL_ORDER] {
        // Electron only consults the order-only key when the current key is absent.
        if key == PANEL_ORDER && local.contains_key(PANEL_TABS) {
            continue;
        }
        if let Some(layout) = db
            .read(key)?
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(|v| v.is_array() || v["order"].is_array())
        {
            local.insert(key.into(), layout);
        }
    }
    for (key, choices) in [
        (VIEW, &["grid", "tree", "list"][..]),
        (
            SORT,
            &["manual", "az", "za", "newest", "oldest", "ip", "group"][..],
        ),
    ] {
        if let Some(value) = db.read(key)?.filter(|s| choices.contains(&s.as_str())) {
            local.insert(key.into(), value.into());
        }
    }
    if let Some(mut paths) = db.json::<Vec<Value>>(EXPANDED)? {
        let count = paths.len();
        paths.retain(Value::is_string);
        if paths.len() != count { db.malformed(); }
        if db.recovering() || paths.len() == count {
            local.insert(EXPANDED.into(), Value::Array(paths));
        }
    }
    if let Some(width) = db
        .read(WIDTH)?
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite())
    {
        local.insert(WIDTH.into(), width.into());
    }
    if let Some(collapsed) = db.flag(COLLAPSED)? {
        local.insert(COLLAPSED.into(), collapsed.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn import(values: &[(&str, &str)]) -> SettingsDiskEnvelope {
        let root = std::env::temp_dir().join(format!("netcatty-hosts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        super::super::db::install_fixture(&root, values);
        let mut initial = SettingsDiskEnvelope::default();
        seed(&Db::open(&root).unwrap(), &mut initial).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        initial
    }

    #[test]
    fn side_panel_toolbar_imports_electron_layout_in_preference_to_order() {
        let legacy = (PANEL_ORDER,r#"["history","sftp"]"#);
        let modern = (PANEL_TABS,r#"{"order":["ai","theme"],"placement":{"theme":"collapse"}}"#);
        let ui = import(&[legacy, modern]).local_ui;
        assert_eq!(ui[PANEL_TABS]["order"][0], "ai");
        assert_eq!(ui[PANEL_TABS]["placement"]["theme"], "collapse");
        assert!(!ui.contains_key(PANEL_ORDER));
        assert_eq!(import(&[legacy]).local_ui[PANEL_ORDER], json!(["history","sftp"]));
    }

    #[test]
    fn system_tab_layout_imports_local_preferences() {
        for raw in [
            r#"["ports"]"#,
            r#"{"order":["ports"],"placement":{"docker":"collapse"}}"#,
        ] {
            let prefs = import(&[(SYSTEM_TABS, raw)]);
            assert_eq!(
                prefs.local_ui[SYSTEM_TABS],
                serde_json::from_str::<Value>(raw).unwrap()
            );
        }
        for raw in ["{", "null", r#"{"placement":{"ports":"hide"}}"#] {
            assert!(!import(&[(SYSTEM_TABS, raw)])
                .local_ui
                .contains_key(SYSTEM_TABS));
        }
    }

    #[test]
    fn imports_settings_and_window_state() {
        let result = import(&[
            ("netcatty_show_recent_hosts_v1", "false"),
            ("netcatty_show_only_ungrouped_hosts_in_root_v1", "true"),
            ("netcatty_show_sftp_tab_v1", "false"),
            ("netcatty_show_host_tree_sidebar_v1", "false"),
            ("netcatty_host_click_behavior_v1", "select"),
            (VIEW, "tree"),
            (SORT, "za"),
            (EXPANDED, r#"["Dev","Dev/QA"]"#),
            (WIDTH, "208"),
            (COLLAPSED, "false"),
        ]);
        assert!(!result.settings.show_recent_hosts);
        assert!(result.settings.show_only_ungrouped_hosts_in_root);
        assert!(!result.settings.show_sftp_tab);
        assert!(!result.settings.show_host_tree_sidebar);
        assert_eq!(result.settings.host_click_behavior, "select");
        assert_eq!(result.local_ui[VIEW], "tree");
        assert_eq!(result.local_ui[SORT], "za");
        assert_eq!(result.local_ui[EXPANDED], json!(["Dev", "Dev/QA"]));
        assert_eq!(result.local_ui[WIDTH], 208.0);
        assert_eq!(result.local_ui[COLLAPSED], false);
    }

    #[test]
    fn translates_vault_subpage_views() {
        let result = import(&[
            ("netcatty_vault_keys_view_mode_v1", "list"),
            ("netcatty_vault_proxy_profiles_view_mode_v1", "grid"),
            ("netcatty_vault_known_hosts_view_mode_v1", "list"),
            ("netcatty_vault_snippets_view_mode_v1", "list"),
        ]);
        let extras = result.settings.extras;
        assert_eq!(extras["netcatty_keychain_view_mode_v1"], "list");
        assert_eq!(extras["netcatty_proxies_view_mode_v1"], "grid");
        assert_eq!(extras["netcatty_known_hosts_view_mode_v1"], "list");
        assert_eq!(extras["netcatty_vault_snippets_view_mode_v1"], "list");
    }

    #[test]
    fn imports_trimmed_proxy_id_and_local_auto_import_switch() {
        let result = import(&[(PROXY, "  route-id  "), (AUTO_IMPORT, "false")]);
        assert_eq!(
            result.settings.default_proxy_profile_id.as_deref(),
            Some("route-id")
        );
        assert_eq!(
            result.settings.extras["appearancePrefs"]["autoImportKnownHosts"],
            false
        );
        assert_eq!(
            result.local_ui["explicitCloudPreferences"],
            json!(["defaultProxyProfileId"])
        );
        let absent = import(&[(AUTO_IMPORT, "true")]);
        assert_eq!(
            absent.settings.extras["appearancePrefs"]["autoImportKnownHosts"],
            true
        );
        assert!(!absent.local_ui.contains_key("explicitCloudPreferences"));
    }

    #[test]
    fn explicitly_clearing_the_proxy_preserves_other_preferences() {
        let root = std::env::temp_dir().join(format!("netcatty-hosts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        super::super::db::install_fixture(&root, &[(PROXY, "  "), (AUTO_IMPORT, "false")]);
        let mut initial = SettingsDiskEnvelope::default();
        initial.settings.default_proxy_profile_id = Some("previous".into());
        initial.settings.extras.insert(
            "appearancePrefs".into(),
            json!({"appIconVariant":"dark","removeTopTabsDragArea":true}),
        );
        initial
            .local_ui
            .insert("explicitCloudPreferences".into(), json!(["theme"]));
        let db = Db::open(&root).unwrap();
        for _ in 0..2 {
            seed(&db, &mut initial).unwrap();
        }
        assert_eq!(initial.settings.default_proxy_profile_id, None);
        assert_eq!(
            initial.settings.extras["appearancePrefs"],
            json!({"appIconVariant":"dark","removeTopTabsDragArea":true,"autoImportKnownHosts":false})
        );
        assert_eq!(
            initial.local_ui["explicitCloudPreferences"],
            json!(["theme", "defaultProxyProfileId"])
        );
        assert_eq!(db.read(PROXY).unwrap().as_deref(), Some("  "));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_preferences_preserve_defaults() {
        let result = import(&[
            (AUTO_IMPORT, "1"),
            ("netcatty_show_recent_hosts_v1", "0"),
            ("netcatty_host_click_behavior_v1", "double"),
            (VIEW, "tiles"),
            (SORT, "A-Z"),
            (EXPANDED, "[0]"),
            (WIDTH, "NaN"),
            (COLLAPSED, "yes"),
        ]);
        assert_eq!(result, SettingsDiskEnvelope::default());
    }
}
