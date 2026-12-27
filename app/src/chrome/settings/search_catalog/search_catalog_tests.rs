use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_grants_search_targets_the_safety_section() {
        for query in ["allow rules", "Permission memory", "放行规则"] {
            let hits = filter_settings_search_catalog(query, SettingsPlatform::Linux, 12);
            assert_eq!(hits[0].entry.id, "ai-safety-grants");
            assert_eq!(hits[0].entry.tab, SettingsTab::Ai);
            assert_eq!(hits[0].entry.ai_sub_tab, Some(AiSubTab::Safety));
        }
    }

    #[test]
    fn settings_search_catalog_ranks_prefix_matches_and_filters_by_platform() {
        let mac_blur = filter_settings_search_catalog("frosted glass", SettingsPlatform::Mac, 12);
        assert!(
            mac_blur
                .iter()
                .any(|h| h.entry.id == "appearance-window-background-blur")
        );

        let linux_blur =
            filter_settings_search_catalog("frosted glass", SettingsPlatform::Linux, 12);
        assert!(
            !linux_blur
                .iter()
                .any(|h| h.entry.id == "appearance-window-background-blur")
        );

        // Sub-tab targeting works for AI and Sync entries
        let safety_hits = filter_settings_search_catalog("blocklist", SettingsPlatform::Mac, 12);
        assert_eq!(safety_hits[0].entry.tab, SettingsTab::Ai);
        assert_eq!(safety_hits[0].entry.ai_sub_tab, Some(AiSubTab::Safety));

        for query in ["local backup history", "restore backup", "本地备份历史", "恢复本地备份", "备份"] {
            let hits = filter_settings_search_catalog(query, SettingsPlatform::Mac, 12);
            assert_eq!(hits[0].entry.id, "sync-local-backups", "{query}");
            assert_eq!(hits[0].entry.tab, SettingsTab::SyncCloud);
            assert_eq!(hits[0].entry.sync_sub_tab, Some(SyncSubTab::Status));
        }
        for query in ["ncvault", ".ncvault.json", "export encrypted backup", "加密文件恢复"] {
            let hits = filter_settings_search_catalog(query, SettingsPlatform::Mac, 12);
            assert!(!hits.iter().any(|hit| hit.entry.id == "sync-local-backups"), "{query}");
        }

        // Chinese alias search works
        let zh_hits = filter_settings_search_catalog("代理", SettingsPlatform::Mac, 12);
        assert!(
            zh_hits
                .iter()
                .any(|h| h.entry.id == "system-network-proxy-mode")
        );
    }
}

#[test]
fn canonical_catalog_has_unique_localized_targets_and_valid_fallbacks() {
    let all = SETTINGS_SEARCH_CATALOG;
    let ids: std::collections::HashSet<_> = all.iter().map(|e| e.id).collect();
    assert_eq!(ids.len(), 214);
    assert!(!ids.contains("appearance-custom-css"));
    assert_eq!(ids.len(), all.len());
    assert_eq!(all.iter().filter(|e| e.fallback.is_some()).count(), 18);
    for entry in all {
        if let Some(id) = entry.fallback {
            assert!(all.iter().any(|e| e.id == id && e.tab == entry.tab));
        }
        for locale in ["en", "zh-CN"] {
            let m = Messages::for_locale(locale);
            assert!(m.lookup(entry.label_key).is_some(), "{locale} {}", entry.label_key);
        }
    }
}

#[test]
fn settings_search_chinese_uses_electron_order_and_pinyin() {
    let search = |q| localized_hits(q, SettingsPlatform::Mac, 12, Messages::for_locale("zh-CN"), true);
    let labels = |q| search(q).into_iter().map(|h| h.label).collect::<Vec<_>>();
    assert_eq!(labels("代理"), ["代理地址", "代理模式", "默认代理", "启用网络搜索", "绕过列表", "API 地址"]);
    assert_eq!(labels("yingyongsuo"), ["无操作超时", "应用锁定"]);
    assert_eq!(search("  ").len(), 12);
    assert_eq!(search("")[0].entry.id, "application-check-updates");
    assert!(search("zz__nosuchsetting__zz").is_empty());
}

#[::core::prelude::v1::test]
fn settings_search_matches_plugin_runtime_availability_before_ranking() {
    for (locale, query) in [("en", "plugin"), ("zh-CN", "插件")] {
        let find = |enabled| localized_hits(query, SettingsPlatform::Mac, 12, Messages::for_locale(locale), enabled)
            .iter().any(|hit| hit.entry.id == "plugins-root");
        assert!(find(true));
        assert!(!find(false));
    }
}

#[test]
fn settings_search_orders_accented_prefixes_before_limiting_and_trims_like_js() {
    let hits = localized_hits("actualiza", SettingsPlatform::Mac, 3, Messages::for_locale("es"), true);
    assert_eq!(hits.iter().map(|h| h.entry.id).collect::<Vec<_>>(), [
        "terminal-system-manager-docker-stats-refresh-interval",
        "terminal-system-manager-docker-list-refresh-interval",
        "terminal-system-manager-process-refresh-interval",
    ]);
    let find = |query| filter_settings_search_catalog(query, SettingsPlatform::Mac, 12)
        .into_iter().map(|hit| hit.entry.id).collect::<Vec<_>>();
    assert_eq!(find("\u{feff}font\u{feff}"), find("font"));
    assert!(find("\u{85}").is_empty());
    assert_eq!(find("explorer context menu"), ["system-explorer-context-menu"]);
}
