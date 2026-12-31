//! Offline preset branch of infrastructure/ai/types.ts and ComposerModelPicker.
//! Runtime model discovery has its own lifecycle. No agent process is launched here.
use super::model_prefs::Prefs;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub thinking_levels: Vec<String>,
    default_thinking_level: Option<String>,
    encode_default_thinking: Option<bool>,
    // Retain effort metadata for saved and CLI-advertised models, not offline suggestions.
    catalog_only: bool,
    min_cli_version: Option<String>,
}
static PRESETS: LazyLock<BTreeMap<String, Vec<Preset>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("external_model_presets.json"))
        .expect("original assistant presets")
});

fn version(text: &str) -> Option<[u64; 3]> {
    static SEMVER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"([0-9]+)\.([0-9]+)\.([0-9]+)").unwrap());
    let digits = SEMVER.captures(text)?;
    Some([
        digits[1].parse().ok()?,
        digits[2].parse().ok()?,
        digits[3].parse().ok()?,
    ])
}

pub(super) fn canonical(id: &str) -> String {
    let Some((base, query)) = id.split_once('?') else {
        return id.into();
    };
    let mut pairs = url::form_urlencoded::parse(query.as_bytes());
    match (pairs.next(), pairs.next()) {
        (Some((k, v)), None) if k == "effort" && !v.is_empty() => format!("{base}/{v}"),
        _ => id.into(),
    }
}

impl Preset {
    pub(super) fn custom(id: &str) -> Self {
        Self {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        }
    }
    pub fn matches(&self, value: &str) -> bool {
        value == self.id || self.level(value).is_some()
    }
    pub fn level<'a>(&self, value: &'a str) -> Option<&'a str> {
        let level = value.strip_prefix(&self.id)?.strip_prefix('/')?;
        self.thinking_levels
            .iter()
            .any(|s| s == level)
            .then_some(level)
    }
    pub fn select(&self, preferred: Option<&str>) -> String {
        let explicit = preferred.filter(|l| self.thinking_levels.iter().any(|s| s == l));
        let fallback = (self.encode_default_thinking != Some(false))
            .then(|| {
                self.default_thinking_level
                    .as_ref()
                    .filter(|l| self.thinking_levels.contains(l))
                    .or(self.thinking_levels.first())
            })
            .flatten()
            .map(String::as_str);
        explicit
            .or(fallback)
            .map_or_else(|| self.id.clone(), |level| format!("{}/{level}", self.id))
    }
}

pub(super) fn resolve(config: Option<&Value>, prefs: &Prefs, saved: &str, catalog: &[String]) -> (Vec<Preset>, String) {
    let Some(config) = config else {
        return (Vec::new(), String::new());
    };
    let declared = config["sdkBackend"]
        .as_str()
        .filter(|id| !id.is_empty())
        .or_else(|| config["acpCommand"].as_str())
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let command = config["command"]
        .as_str()
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let kind = if PRESETS.contains_key(&declared) {
        Some(&declared)
    } else {
        PRESETS.keys().find(|id| {
            if *id == "agy" {
                command == "agy" || command.starts_with("agy.")
            } else {
                command.starts_with(id.as_str())
            }
        })
    };
    let version = config["cliVersion"].as_str().and_then(version);
    let stored = canonical(saved);
    let mut rows: Vec<_> = kind
        .and_then(|k| PRESETS.get(k))
        .into_iter()
        .flatten()
        .filter(|p| {
            if p.catalog_only {
                return p.matches(&stored);
            }
            p.min_cli_version
                .as_ref()
                .is_none_or(|min| version.is_some() && version >= self::version(min))
        })
        .cloned()
        .collect();
    if !catalog.is_empty() {
        // Live discovery, not an offline version guess, decides availability.
        let known = kind.and_then(|k| PRESETS.get(k)).map(Vec::as_slice).unwrap_or_default();
        rows = catalog.iter().map(|id| {
            known.iter().find(|p| &p.id == id).cloned().unwrap_or_else(|| Preset::custom(id))
        }).collect();
        if !stored.is_empty() && !rows.iter().any(|p| p.matches(&stored)) {
            rows.push(known.iter().find(|p| p.matches(&stored)).cloned()
                .unwrap_or_else(|| Preset::custom(&stored)));
        }
    }
    for custom in prefs.custom_ids() {
        let id = canonical(custom);
        if !rows.iter().any(|row| row.matches(&id)) {
            rows.push(Preset::custom(&id));
        }
    }
    // A user selection from an earlier live catalog may not be bundled.
    // Keep it during cold start, except for deliberately version-gated presets.
    let keep = kind.is_some_and(|k| !PRESETS[k].iter().any(|p| p.matches(&stored)));
    if keep && !stored.is_empty() && !rows.iter().any(|p| p.matches(&stored)) {
        rows.push(Preset::custom(&stored));
    }
    let active = if let Some(p) = rows.iter().find(|p| p.matches(&stored)) {
        if p.id == stored {
            p.select(None)
        } else {
            stored
        }
    } else {
        (config["cursorAuthMode"] == "cli-login")
            .then(|| rows.iter().find(|p| p.id == "auto"))
            .flatten()
            .or(rows.first())
            .map(|p| p.select(None))
            .unwrap_or_default()
    };
    (rows, active)
}
