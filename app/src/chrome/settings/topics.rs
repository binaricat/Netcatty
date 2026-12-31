//! Window-local filters. All retains the continuous list; no setting is changed.
use super::*;
use search_catalog::SettingsSearchEntry;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Topic {
    #[default]
    All,
    Display,
    Input,
    Connection,
    Performance,
    General,
    Security,
    Storage,
}

impl Topic {
    pub(super) fn shows(self, section: Self) -> bool {
        self == Self::All || self == section
    }

    fn choices(tab: SettingsTab) -> &'static [Self] {
        use Topic::*;
        match tab {
            SettingsTab::Terminal => &[All, Display, Input, Connection, Performance],
            SettingsTab::System => &[All, General, Security, Storage],
            _ => &[],
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Display => "display",
            Self::Input => "input",
            Self::Connection => "connection",
            Self::Performance => "performance",
            Self::General => "general",
            Self::Security => "security",
            Self::Storage => "storage",
        }
    }

    pub(super) fn label(self, m: crate::chrome::i18n::Messages) -> &'static str {
        m.text(match self {
            Self::All => "settings.topics.all",
            Self::Display => "settings.topics.display",
            Self::Input => "settings.topics.input",
            Self::Connection => "settings.topics.connection",
            Self::Performance => "settings.topics.performance",
            Self::General => "settings.topics.general",
            Self::Security => "settings.topics.security",
            Self::Storage => "settings.topics.storage",
        })
    }

    // Route by stable section keys, never by translated text. Mixed sections
    // have explicit row exceptions. Unclassified future rows stay reachable in All.
    pub(super) fn for_entry(entry: &SettingsSearchEntry) -> Self {
        use Topic::*;
        match entry.tab {
            SettingsTab::Terminal => match entry.section_key.strip_prefix("settings.terminal.section.") {
                Some("theme" | "font" | "cursor" | "accessibility" | "keywordHighlight" | "workspaceFocus") => Display,
                Some("keyboard" | "autocomplete" | "passwordPromptAssist") => Input,
                Some("sidePanel" | "localShellSidePanel" | "localShell" | "startupCommand" | "connection") => Connection,
                Some("scrollback" | "serverStats" | "systemManager" | "rendering" | "inlineImages") => Performance,
                Some("behavior") => match entry.id {
                    "terminal-tab-double-click" | "terminal-dynamic-tab-title" => Display,
                    "terminal-auto-close-on-exit" | "terminal-disconnected-notice"
                    | "terminal-link-browser" | "terminal-link-modifier" | "terminal-osc-notifications" => Connection,
                    "terminal-clear-wipes-scrollback" | "terminal-smooth-scrolling" => Performance,
                    id if id.starts_with("terminal-scroll-on-") => Performance,
                    _ => Input,
                },
                _ => All,
            },
            SettingsTab::System => match entry.section_key {
                "settings.update.title" | "settings.autoLaunch.title" | "settings.sessionRestore.title"
                | "settings.globalHotkey.title" => General,
                "settings.system.networkProxy.title" | "settings.appLock.title" | "settings.sshDeepLink.title"
                | "settings.jmsDeepLink.title" | "settings.explorerContextMenu.title" => Security,
                "settings.sessionLogs.title" | "settings.remoteDesktopRecordings.title"
                | "settings.sshDebugLogs.title" => Storage,
                _ => match entry.id {
                    "system-update" => General,
                    "system-app-lock" | "system-credentials" => Security,
                    "system-temp-directory" | "system-crash-logs" => Storage,
                    _ => All,
                },
            },
            _ => All,
        }
    }
}

impl SettingsWindowView {
    pub(super) fn select_topic(&mut self, topic: Topic, cx: &mut Context<Self>) {
        let current = match self.active_tab {
            SettingsTab::Terminal => &mut self.terminal_topic,
            SettingsTab::System => &mut self.system_topic,
            _ => return,
        };
        if *current == topic {
            return;
        }
        *current = topic;
        self.open_select_id = None;
        self.highlighted_anchor_id = None;
        self.settings_focus.cancel();
        self.settings_focus.scroll.set_offset(point(px(0.), px(0.)));
        self.cancel_shortcut_recording();
        cx.notify();
    }

    pub(super) fn topic_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let selected = match self.active_tab {
            SettingsTab::Terminal => self.terminal_topic,
            SettingsTab::System => self.system_topic,
            _ => return None,
        };
        let choices = Topic::choices(self.active_tab);
        let m = crate::chrome::i18n::Messages::current(cx);
        let items = choices.iter().map(|topic| NcSegmentItem::new(topic.id(), topic.label(m))).collect();
        let ui = to_ui_tokens(&self.tokens(cx));
        Some(div().w_full().flex().flex_shrink_0().px(px(24.)).pt(px(16.)).child(
            NcSegmentedControl::new("settings-topics", items, selected.id(), &ui)
                .tabs_layout().full_width(false).track(ui.muted)
                .on_select(sections::view_value_cb(cx, move |view, id: SharedString, _, cx| {
                    if let Some(topic) = choices.iter().find(|item| item.id() == id.as_ref()) {
                        view.select_topic(*topic, cx);
                    }
                })),
        ).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn every_terminal_and_system_anchor_has_a_topic_including_fallbacks() {
        for entry in search_catalog::SETTINGS_SEARCH_CATALOG {
            let topics = Topic::choices(entry.tab);
            if topics.is_empty() {
                continue;
            }
            let topic = Topic::for_entry(entry);
            assert_ne!(topic, Topic::All, "missing topic for {}", entry.id);
            assert!(topics.contains(&topic));
            if let Some(id) = entry.fallback {
                let fallback = search_catalog::SETTINGS_SEARCH_CATALOG.iter()
                    .find(|row| row.id == id).unwrap();
                assert_eq!(topic, Topic::for_entry(fallback), "{id}");
            }
        }
    }
}
