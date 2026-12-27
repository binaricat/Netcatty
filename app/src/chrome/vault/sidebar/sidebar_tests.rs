use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    const DB_PLUGIN: &str = "plugin-vault:com.binaricat.netcatty-database.main";
    const MONITOR_PLUGIN: &str = "plugin-vault:com.binaricat.netcatty-monitor.workbench";

    #[test]
    fn hosts_section_is_always_visible() {
        let mut prefs = VaultNavSidebarPrefs::default();
        prefs.config = set_vault_nav_item_visibility(&prefs.config, "hosts", false, &[]);
        assert!(prefs.is_visible(VaultNavSection::Hosts));
        prefs.config = set_vault_nav_item_visibility(&prefs.config, "logs", false, &[]);
        assert!(!prefs.is_visible(VaultNavSection::Logs));
        assert!(prefs.is_visible(VaultNavSection::Keychain));
    }

    /// Port of `VaultNavSidebar.test.tsx:214-345`:
    /// initial order (no retired built-in monitor), drag-reorder before/after,
    /// hide active section fallback, plugin uninstall pruning preserving custom order,
    /// and reset to default.
    #[test]
    fn vault_nav_sidebar_reorder_hide_fallback_prune_and_reset_match_official() {
        let plugins = vec![DB_PLUGIN.to_string(), MONITOR_PLUGIN.to_string()];
        let mut cfg = create_default_vault_nav_config(&plugins);

        // 1. Initial order has 8 built-ins (no "monitor") + 2 plugin pages
        assert_eq!(
            get_visible_vault_nav_ids(&cfg, &plugins),
            vec![
                "hosts",
                "keys",
                "proxies",
                "port",
                "snippets",
                "notes",
                "knownhosts",
                "logs",
                DB_PLUGIN,
                MONITOR_PLUGIN,
            ]
        );
        assert!(!is_custom_vault_nav_config(&cfg, &plugins));
        assert!(!can_hide_vault_nav_item(&cfg, "hosts", &plugins));

        // 2. Drag Monitor plugin before Keychain ('before')
        cfg = reorder_vault_nav_items(&cfg, MONITOR_PLUGIN, "keys", VaultNavDropPosition::Before);
        assert_eq!(get_visible_vault_nav_ids(&cfg, &plugins)[1], MONITOR_PLUGIN);
        assert!(is_custom_vault_nav_config(&cfg, &plugins));

        // 3. Drag Logs after Hosts ('after')
        cfg = reorder_vault_nav_items(&cfg, "logs", "hosts", VaultNavDropPosition::After);
        assert_eq!(get_visible_vault_nav_ids(&cfg, &plugins)[1], "logs");

        // 4. Hiding active section ("logs") falls back to first visible section ("hosts")
        cfg = toggle_vault_nav_item_visibility(&cfg, "logs", &plugins);
        let vis = get_visible_vault_nav_ids(&cfg, &plugins);
        assert!(!vis.contains(&"logs".to_string()));
        assert_eq!(resolve_fallback_vault_section("logs", &vis), "hosts");

        // 5. Move scope distinction (02a-168): visible_ids skips hidden "logs", manageable_ids includes it
        let moved_vis = move_vault_nav_item(&cfg, MONITOR_PLUGIN, VaultNavMoveDirection::Up, Some(&vis));
        assert_eq!(get_visible_vault_nav_ids(&moved_vis, &plugins)[0], MONITOR_PLUGIN);
        let manageable = get_manageable_vault_nav_ids(&cfg, &plugins);
        let moved_all = move_vault_nav_item(&cfg, MONITOR_PLUGIN, VaultNavMoveDirection::Up, Some(&manageable));
        // In manageable order, "logs" (hidden) sits between "hosts" and MONITOR_PLUGIN,
        // so moving MONITOR_PLUGIN up swaps it with hidden "logs" rather than jumping above "hosts".
        assert_eq!(get_visible_vault_nav_ids(&moved_all, &plugins)[0], "hosts");

        // 6. Uninstalling DB_PLUGIN prunes it cleanly while preserving Monitor's custom slot
        let remaining_plugins = vec![MONITOR_PLUGIN.to_string()];
        cfg = reconcile_vault_nav_config(&cfg, &remaining_plugins, &ReconcileVaultNavOptions::default());
        let vis_after_prune = get_visible_vault_nav_ids(&cfg, &remaining_plugins);
        assert!(!vis_after_prune.contains(&DB_PLUGIN.to_string()));
        assert_eq!(vis_after_prune[1], MONITOR_PLUGIN);

        // 7. Reset to default restores Logs visibility and canonical order
        cfg = reset_vault_nav_config(&remaining_plugins);
        assert!(!is_custom_vault_nav_config(&cfg, &remaining_plugins));
        assert_eq!(
            get_visible_vault_nav_ids(&cfg, &remaining_plugins),
            vec![
                "hosts",
                "keys",
                "proxies",
                "port",
                "snippets",
                "notes",
                "knownhosts",
                "logs",
                MONITOR_PLUGIN,
            ]
        );
    }

    /// Port of `VaultNavSidebar.test.tsx:399-562`: plugin view badge formatting & aria text.
    #[test]
    fn plugin_view_badges_format_counts_overflow_text_and_dot() {
        let count_3 = PluginViewBadgeDisplay {
            view_id: "com.binaricat.netcatty-monitor.workbench".into(),
            plugin_id: "com.binaricat.netcatty-monitor".into(),
            count: Some(3),
            text: None,
            dot: false,
            tone: PluginViewBadgeTone::Danger,
            tooltip: Some("3 critical alerts".into()),
        };
        assert!(is_plugin_view_badge_visible(Some(&count_3)));
        assert_eq!(format_plugin_view_badge_label(Some(&count_3)).as_deref(), Some("3"));
        assert_eq!(
            format_plugin_view_badge_aria_text(Some(&count_3)).as_deref(),
            Some("3 critical alerts")
        );

        let overflow = PluginViewBadgeDisplay {
            view_id: "db".into(),
            plugin_id: "p".into(),
            count: Some(145),
            text: None,
            dot: false,
            tone: PluginViewBadgeTone::Warning,
            tooltip: None,
        };
        assert_eq!(format_plugin_view_badge_label(Some(&overflow)).as_deref(), Some("99+"));
        assert_eq!(format_plugin_view_badge_aria_text(Some(&overflow)).as_deref(), Some("99+"));

        let dot_only = PluginViewBadgeDisplay {
            view_id: "sync".into(),
            plugin_id: "p".into(),
            count: None,
            text: None,
            dot: true,
            tone: PluginViewBadgeTone::Info,
            tooltip: None,
        };
        assert!(is_plugin_view_badge_visible(Some(&dot_only)));
        assert_eq!(format_plugin_view_badge_label(Some(&dot_only)), None);
        assert_eq!(
            format_plugin_view_badge_aria_text(Some(&dot_only)).as_deref(),
            Some("notification")
        );

        let long_text = PluginViewBadgeDisplay {
            view_id: "txt".into(),
            plugin_id: "p".into(),
            count: Some(0),
            text: Some("  BETA123  ".into()),
            dot: false,
            tone: PluginViewBadgeTone::Default,
            tooltip: None,
        };
        assert_eq!(format_plugin_view_badge_label(Some(&long_text)).as_deref(), Some("BETA"));
    }

    #[test]
    fn sidebar_source_has_no_standalone_customize_trigger_button() {
        let src = concat!(include_str!("../sidebar.rs"), include_str!("render.rs"), include_str!("popovers.rs"));
        assert!(
            !src.contains("vault-sidebar-customize-trigger"),
            "VaultNavSidebar.test.tsx:279-283 forbids a standalone Customize trigger button in the footer"
        );
    }
}
