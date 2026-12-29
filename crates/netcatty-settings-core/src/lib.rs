use netcatty_domain::models::{KeywordHighlightRule, default_keyword_highlight_rules};

pub mod backup_retention;
pub mod cloud_preferences;

pub mod keyword_patterns {
    pub const URL_PATTERN: &str = r#"(?:\bhttps?:\/\/\[[0-9A-Fa-f:.]+\](?::\d+)?(?:[/?#][^\s<>"'`]*)?(?<![.,;:!?\)}])|\b(?:https?:\/\/|www\.)[^\s<>"'`]+(?<![.,;:!?\])}]))"#;
    pub const IPV4_PATTERN: &str = r"(?<![\w.])(?<!\bver\s)(?<!\bversion\s)(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(?![\w.])";
    pub const IPV6_PATTERN: &str = r"(?<![\w:.])(?:(?:[0-9A-Fa-f]{1,4}:){7}[0-9A-Fa-f]{1,4}|(?:[0-9A-Fa-f]{1,4}:){1,7}:|(?:[0-9A-Fa-f]{1,4}:){1,6}:[0-9A-Fa-f]{1,4}|(?:[0-9A-Fa-f]{1,4}:){1,5}(?::[0-9A-Fa-f]{1,4}){1,2}|(?:[0-9A-Fa-f]{1,4}:){1,4}(?::[0-9A-Fa-f]{1,4}){1,3}|(?:[0-9A-Fa-f]{1,4}:){1,3}(?::[0-9A-Fa-f]{1,4}){1,4}|(?:[0-9A-Fa-f]{1,4}:){1,2}(?::[0-9A-Fa-f]{1,4}){1,5}|[0-9A-Fa-f]{1,4}:(?::[0-9A-Fa-f]{1,4}){1,6}|::(?:[0-9A-Fa-f]{1,4}:){0,6}[0-9A-Fa-f]{1,4})(?![\w:.])";
    pub const UNIX_PATH_PATTERN: &str = "(?<=\")(?:/|~/)[^\"\\r\\n]+(?=\")|(?<=')(?:/|~/)[^'\\r\\n]+(?=')|(?<![\\w.:/\"'\\u0080-\\uFFFF])(?:/|~/)[^\\s\"']+";
}

/// Official 7 built-in keyword highlight rules (`domain/models/terminal.ts:282-317`).
pub fn official_default_keyword_highlight_rules() -> Vec<KeywordHighlightRule> {
    use keyword_patterns::*;
    const MAC_PATTERN: &str = r"\b([0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b";

    let mut rules = default_keyword_highlight_rules();
    rules.extend([
        KeywordHighlightRule {
            id: "ip-mac".into(),
            label: "URL, IP & MAC".into(),
            patterns: vec![
                URL_PATTERN.into(),
                IPV4_PATTERN.into(),
                IPV6_PATTERN.into(),
                MAC_PATTERN.into(),
            ],
            color: "#EC4899".into(),
            enabled: true,
            customized: None,
        },
        KeywordHighlightRule {
            id: "unix-path".into(),
            label: "Unix paths".into(),
            patterns: vec![UNIX_PATH_PATTERN.into()],
            color: "#A78BFA".into(),
            enabled: true,
            customized: None,
        },
    ]);
    rules
}

/// Port of `domain/models/terminal.ts:324-365` (`normalizeKeywordHighlightRules`):
/// re-syncs non-customized built-in rules, appends newly shipped built-ins (such as `ip-mac`
/// and `unix-path`), and preserves every user's `enabled` state and custom rules.
pub fn normalize_keyword_highlight_rules(stored: &[KeywordHighlightRule]) -> Vec<KeywordHighlightRule> {
    let defaults = official_default_keyword_highlight_rules();
    if stored.is_empty() {
        return defaults;
    }
    let mut normalized: Vec<KeywordHighlightRule> = stored
        .iter()
        .map(|rule| {
            if let Some(def) = defaults.iter().find(|d| d.id == rule.id) {
                if rule.customized.unwrap_or(false) {
                    rule.clone()
                } else {
                    KeywordHighlightRule {
                        id: def.id.clone(),
                        label: def.label.clone(),
                        patterns: def.patterns.clone(),
                        color: rule.color.clone(),
                        enabled: rule.enabled,
                        customized: Some(false),
                    }
                }
            } else {
                rule.clone()
            }
        })
        .collect();
    for def in defaults {
        if !normalized.iter().any(|r| r.id == def.id) {
            normalized.push(def);
        }
    }
    normalized
}

/// Port of `components/settings/tabs/SettingsTerminalTabControls.tsx:231-240`:
/// restores every built-in rule's shipped label/patterns/color with `customized: false`
/// while preserving each built-in rule's `enabled` toggle AND keeping user custom rules untouched.
pub fn reset_builtin_keyword_highlight_rules(
    current: &[KeywordHighlightRule],
) -> Vec<KeywordHighlightRule> {
    let defaults = official_default_keyword_highlight_rules();
    let mut result: Vec<KeywordHighlightRule> = current
        .iter()
        .map(|rule| {
            if let Some(def) = defaults.iter().find(|d| d.id == rule.id) {
                KeywordHighlightRule {
                    id: def.id.clone(),
                    label: def.label.clone(),
                    patterns: def.patterns.clone(),
                    color: def.color.clone(),
                    enabled: rule.enabled,
                    customized: Some(false),
                }
            } else {
                rule.clone()
            }
        })
        .collect();
    for def in defaults {
        if !result.iter().any(|r| r.id == def.id) {
            result.push(def);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_highlights_refresh_stale_patterns_but_keep_user_color_until_reset() {
        let defaults = official_default_keyword_highlight_rules();
        assert_eq!(normalize_keyword_highlight_rules(&[]), defaults);
        let mut stored = defaults.clone();
        let ip = stored.iter_mut().find(|r| r.id == "ip-mac").unwrap();
        ip.patterns = vec!["old".into()];
        ip.color = "#123456".into();
        ip.enabled = false;
        let normalized = normalize_keyword_highlight_rules(&stored);
        let ip = normalized.iter().find(|r| r.id == "ip-mac").unwrap();
        assert_eq!(ip.patterns.len(), 4);
        assert_eq!(ip.color, "#123456");
        assert!(!ip.enabled);
        assert_eq!(normalize_keyword_highlight_rules(&normalized), normalized);
        let reset = reset_builtin_keyword_highlight_rules(&normalized);
        let ip = reset.iter().find(|r| r.id == "ip-mac").unwrap();
        assert_eq!(ip.color, "#EC4899");
        assert!(!ip.enabled);
    }

    #[test]
    fn keyword_highlights_include_all_seven_builtins_and_reset_preserves_custom_and_enabled() {
        // Port of `domain/models/terminal.ts:309-365` & `SettingsTerminalTabControls.tsx:227-244`
        let defaults = official_default_keyword_highlight_rules();
        let ids: Vec<&str> = defaults.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["error", "warning", "ok", "info", "debug", "ip-mac", "unix-path"]
        );

        // Hydrating a legacy 5-rule list appends `ip-mac` & `unix-path` while keeping user custom rules
        let mut legacy = defaults[..5].to_vec();
        legacy[0].enabled = false;
        legacy[0].label = "Edited Error".to_string();
        legacy[0].color = "#111111".to_string();
        legacy[0].customized = Some(true);
        legacy.push(netcatty_domain::models::KeywordHighlightRule {
            id: "custom-deploy".into(),
            label: "Deploy".into(),
            patterns: vec![r"\bdeploy\b".into()],
            color: "#22D3EE".into(),
            enabled: true,
            customized: Some(true),
        });
        let normalized = normalize_keyword_highlight_rules(&legacy);
        assert_eq!(normalized.len(), 8);
        assert!(normalized.iter().any(|r| r.id == "ip-mac"));
        assert!(normalized.iter().any(|r| r.id == "unix-path"));
        assert!(normalized.iter().any(|r| r.id == "custom-deploy"));
        assert_eq!(normalized[0].label, "Edited Error");

        // Reset Defaults restores built-in label/patterns/color, sets customized=false,
        // PRESERVES enabled=false on `error`, and KEEPS `custom-deploy` untouched!
        let reset = reset_builtin_keyword_highlight_rules(&normalized);
        assert_eq!(reset.len(), 8);
        let err_rule = reset.iter().find(|r| r.id == "error").expect("error rule");
        assert_eq!(err_rule.label, "Error");
        assert_eq!(err_rule.color, "#F87171");
        assert!(!err_rule.enabled);
        assert_eq!(err_rule.customized, Some(false));
        let custom_rule = reset
            .iter()
            .find(|r| r.id == "custom-deploy")
            .expect("custom rule preserved");
        assert_eq!(custom_rule.label, "Deploy");
    }
}
