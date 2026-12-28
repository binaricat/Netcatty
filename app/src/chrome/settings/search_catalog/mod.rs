//! Granular searchable Settings catalog & filtering (`domain/settingsSearchCatalog.ts`,
//! `domain/settingsSearch.ts`, `components/settings/SettingsSearchControl.tsx`).

use crate::chrome::settings::{AiSubTab, SettingsTab, SyncSubTab};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPlatform {
    Mac,
    Win,
    Linux,
}

impl SettingsPlatform {
    pub const fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Mac
        }
        #[cfg(target_os = "windows")]
        {
            Self::Win
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SettingsSearchEntry {
    pub id: &'static str,
    pub tab: SettingsTab,
    pub ai_sub_tab: Option<AiSubTab>,
    pub sync_sub_tab: Option<SyncSubTab>,
    pub fallback: Option<&'static str>,
    pub label_key: &'static str,
    pub section_key: &'static str,
    pub description_key: &'static str,
    pub keywords: &'static [&'static str],
    pub platforms: &'static [SettingsPlatform],
}

impl SettingsSearchEntry {
    pub fn is_available_on(&self, platform: SettingsPlatform) -> bool {
        self.platforms.is_empty() || self.platforms.contains(&platform)
    }
}

#[derive(Debug, Clone)]
pub struct SettingsSearchHit {
    pub entry: &'static SettingsSearchEntry,
    pub label: &'static str,
    pub section: Option<&'static str>,
    pub tab_label: &'static str,
}

pub(super) const ALL_PLATFORMS: &[SettingsPlatform] = &[];
pub(super) const MAC_ONLY: &[SettingsPlatform] = &[SettingsPlatform::Mac];

mod entries_p1;
mod entries_p2;

mod entries_p3;
mod entries_p4;

pub const SETTINGS_SEARCH_CATALOG: &[SettingsSearchEntry] = include!("index.rs");

use crate::chrome::i18n::Messages;

/// Preserve native terminology for settings whose Electron names differ.
fn aliases(id: &str) -> &'static str {
    match id {
        "sync-local-backups" => {
            "restore backup snapshot 本地备份历史 设备备份 恢复备份 恢复本地备份"
        }
        "ai-web-search-enable" => "AI 代理",
        "ai-safety-grants" => "permission memory allow rules grants 授权规则 权限记忆 放行规则",
        "appearance-window-background-blur" => "frosted glass vibrancy 毛玻璃 模糊",
        "terminal-normalize-text-on-copy" => "normalize terminal text on copy",
        "terminal-shift-enter-newline-text" => "shift+enter text",
        "terminal-clear-wipes-scrollback" => "clear wipes scrollback",
        "system-app-lock" => "biometric unlock touch id windows hello",
        "system-remote-desktop-recordings-auto" => "recording format webm rdp vnc",
        "terminal-scrollback-rows" => "scrollback buffer",
        "terminal-alt-as-meta" => "option emacs alt meta",
        "terminal-local-shell" => "shell arguments args",
        "plugins-root" => "installed plugins local logs",
        _ => "",
    }
}

#[cfg(test)]
pub fn filter_settings_search_catalog(
    query: &str,
    platform: SettingsPlatform,
    limit: usize,
) -> Vec<SettingsSearchHit> {
    localized_hits(query, platform, limit, Messages::for_locale("en"), true)
}

pub(super) fn localized_hits(
    query: &str,
    platform: SettingsPlatform,
    limit: usize,
    m: Messages,
    include_plugins: bool,
) -> Vec<SettingsSearchHit> {
    let query = query.trim_matches(netcatty_domain::collation::js_whitespace);
    let english = Messages::for_locale("en");
    let mut hits = Vec::new();
    for entry in SETTINGS_SEARCH_CATALOG {
        if !entry.is_available_on(platform) || (!include_plugins && entry.tab == SettingsTab::Plugins) {
            continue;
        }
        let label = m.text(entry.label_key);
        let section = m.lookup(entry.section_key);
        let tab_label = m.text(entry.tab.label_key());
        if !query.is_empty() {
            let mut fields = vec![
                label,
                m.lookup(entry.description_key).unwrap_or_default(),
                section.unwrap_or_default(),
                tab_label,
                entry.label_key,
                aliases(entry.id),
            ];
            fields.extend_from_slice(entry.keywords);
            // Keep English settings names usable from translated windows.
            if m.locale() != "en" {
                fields.push(english.text(entry.label_key));
            }
            if !netcatty_domain::host_search::matches_search_query(query, &fields) {
                continue;
            }
        }
        hits.push(SettingsSearchHit {
            entry,
            tab_label,
            label,
            section,
        });
    }
    if !query.is_empty() {
        let normalized = query.to_lowercase();
        // Calculate each lowercase label once. Electron compares the labels
        // within a match class using localeCompare, before taking the first 12.
        let chinese = m.locale().starts_with("zh");
        let mut ranked: Vec<_> = hits.into_iter().map(|hit| {
            let label = hit.label.to_lowercase();
            let rank = (
                !label.starts_with(&normalized),
                !label.contains(&normalized),
                chinese && label.starts_with(|c: char| c.is_ascii_alphabetic()),
            );
            let order = if chinese {
                netcatty_domain::pinyin::search_variants(&label).map(|v| v.0).unwrap_or(label)
            } else {
                label
            };
            (rank, order, hit)
        }).collect();
        ranked.sort_by(|a, b| a.0.cmp(&b.0)
            .then_with(|| netcatty_domain::collation::compare(&a.1, &b.1)));
        return ranked.into_iter().take(limit).map(|(_, _, hit)| hit).collect();
    }
    hits.truncate(limit);
    hits
}

#[cfg(test)]
#[path = "search_catalog_tests.rs"]
mod search_catalog_tests;
