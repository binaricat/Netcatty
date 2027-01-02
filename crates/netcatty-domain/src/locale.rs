/// Official UI locale catalog (`infrastructure/config/i18n.ts:9-15`).
pub const SUPPORTED_UI_LOCALES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Español"),
    ("ru", "Русский"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("ar", "العربية"),
    ("ko", "한국어"),
];

/// Port of `infrastructure/config/i18n.ts:19-58` (`matchSupportedLocale`), also accepting
/// legacy display labels (`简体中文`, `繁體中文`, `Español`, `Русский`, `English`).
pub fn match_supported_locale(locale: &str) -> Option<&'static str> {
    let trimmed = locale.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed {
        "العربية" => return Some("ar"),
        "English" => return Some("en"),
        "Español" => return Some("es"),
        "Русский" => return Some("ru"),
        "简体中文" => return Some("zh-CN"),
        "繁體中文" => return Some("zh-TW"),
        "한국어" => return Some("ko"),
        _ => {}
    }
    let normalized = trimmed.replace('_', "-");
    let raw_parts: Vec<&str> = normalized.split('-').filter(|p| !p.is_empty()).collect();
    if raw_parts.is_empty() {
        return None;
    }
    let lower_parts: Vec<String> = raw_parts.iter().map(|p| p.to_ascii_lowercase()).collect();
    let primary = lower_parts[0].as_str();
    if primary == "zh" {
        let mut core_subtags = Vec::new();
        for part in &lower_parts[1..] {
            if part.len() == 1 {
                break;
            }
            core_subtags.push(part.as_str());
        }
        if core_subtags.contains(&"hant") {
            return Some("zh-TW");
        }
        if core_subtags.contains(&"hans") {
            return Some("zh-CN");
        }
        if core_subtags
            .iter()
            .any(|p| matches!(*p, "tw" | "hk" | "mo"))
        {
            return Some("zh-TW");
        }
        return Some("zh-CN");
    }
    let normalized_lower = lower_parts.join("-");
    if let Some(&(id, _)) = SUPPORTED_UI_LOCALES
        .iter()
        .find(|&&(id, _)| id.eq_ignore_ascii_case(&normalized_lower))
    {
        return Some(id);
    }
    if let Some(&(id, _)) = SUPPORTED_UI_LOCALES
        .iter()
        .find(|&&(id, _)| id.eq_ignore_ascii_case(primary))
    {
        return Some(id);
    }
    let prefix = format!("{primary}-");
    SUPPORTED_UI_LOCALES
        .iter()
        .find(|&&(id, _)| id.to_ascii_lowercase().starts_with(&prefix))
        .map(|&(id, _)| id)
}

pub fn resolve_supported_locale(locale: &str) -> &'static str {
    match_supported_locale(locale).unwrap_or("en")
}

/// First supported language from the operating system's preference list.
pub fn preferred_system_language() -> &'static str {
    sys_locale::get_locales()
        .find_map(|tag| match_supported_locale(&tag))
        .unwrap_or("en")
}
