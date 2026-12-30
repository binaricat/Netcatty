//! Shared placement rules for discovery, mount and calls initiated by a plugin.
use super::super::context_keys::Evaluator;
use serde_json::{json, Value};

pub(in crate::plugin_host) const MAX_PARAMS_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy)]
pub(in crate::plugin_host) enum Placement {
    Vault,
    Terminal,
    Overlay,
}

impl Placement {
    pub(in crate::plugin_host) fn resolve(location: &str) -> Option<Self> {
        match location {
            "vault-page" => Some(Self::Vault),
            "terminal-sidebar" => Some(Self::Terminal),
            "aside" | "panel" | "modal" | "tab" => Some(Self::Overlay),
            _ => None,
        }
    }
    pub(in crate::plugin_host) fn feature(self) -> &'static str {
        match self {
            Self::Vault => "views.vault-pages",
            Self::Terminal => "views.terminal-sidebar",
            Self::Overlay => "views.host-drawn",
        }
    }
    pub(in crate::plugin_host) fn visible(self, evaluator: &mut Evaluator, when: &Value) -> bool {
        let surface = match self {
            Self::Vault => "vault-page",
            Self::Terminal => "terminal-sidebar",
            Self::Overlay => "view",
        };
        evaluator.evaluate(when, &json!({"netcatty.surface":surface}))
    }
    pub(in crate::plugin_host) fn accepts_badge(self) -> bool {
        matches!(self, Self::Vault | Self::Terminal)
    }
}

pub(in crate::plugin_host) fn in_palette(evaluator: &mut Evaluator, when: &Value) -> bool {
    evaluator.evaluate(when, &json!({"netcatty.surface":"commandPalette"}))
}
pub(in crate::plugin_host) fn has_feature(features: &Value, name: &str) -> bool {
    ["required", "optional"].iter().any(|k| {
        features[*k]
            .as_array()
            .is_some_and(|items| items.iter().any(|s| s == name))
    })
}
pub(in crate::plugin_host) fn owned(plugin: &str, view: &str) -> bool {
    view.len() <= 192
        && view
            .strip_prefix(plugin)
            .is_some_and(|v| v.starts_with('.') && v.len() > 1)
}

/// Discovery, direct launch and the runtime must agree on one placement per
/// view. JSON schema alone does not enforce uniqueness of ids across records.
pub(in crate::plugin_host) fn valid_view_ids(plugin: &str, views: &[Value]) -> bool {
    let mut used = std::collections::HashSet::new();
    views.iter().all(|v| {
        v["id"]
            .as_str()
            .is_some_and(|id| owned(plugin, id) && used.insert(id))
    })
}
