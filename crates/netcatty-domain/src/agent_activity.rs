//! Activities embedded in assistant messages by the Electron chat runtime.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentActivity {
    pub id: String,
    #[serde(flatten)]
    pub detail: ActivityDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActivityDetail {
    FileChange {
        status: ActivityStatus,
        changes: Vec<FileChange>,
    },
    PlanUpdate {
        status: ActivityStatus,
        items: Vec<PlanItem>,
    },
    WebSearch {
        status: ActivityStatus,
        query: String,
    },
    Warning {
        status: ActivityStatus,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivityStatus {
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub kind: FileChangeKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChangeKind {
    Add,
    Update,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanItem {
    pub text: String,
    pub completed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated: Option<bool>,
}
impl AgentUsage {
    /// Only report a rate for a measured, internally consistent denominator.
    pub fn cache_hit_percent(self) -> Option<f64> {
        let hits = self.cached_input_tokens?;
        (self.input_tokens > 0 && hits <= self.input_tokens && self.estimated != Some(true))
            .then(|| hits as f64 * 100.0 / self.input_tokens as f64)
    }

    pub fn total(self) -> u64 {
        self.total_tokens
            .unwrap_or_else(|| self.input_tokens.saturating_add(self.output_tokens))
    }
}

/// Mirrors the host locale selected by JavaScript's Intl.NumberFormat().
pub fn format_token_count(count: u64) -> String {
    thread_local! {
        static FORMATTER: icu_decimal::DecimalFormatter = {
            let locale=sys_locale::get_locale().and_then(|s|s.parse::<icu_locale_core::Locale>().ok()).unwrap_or(icu_locale_core::locale!("en"));
            icu_decimal::DecimalFormatter::try_new(locale.into(),Default::default()).expect("bundled decimal locale data")
        };
    }
    FORMATTER.with(|f| {
        f.format(&icu_decimal::input::Decimal::from(count))
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::AgentUsage;

    #[test]
    fn cache_rate_excludes_output_and_unknown_or_inconsistent_counts() {
        let mut usage = AgentUsage { input_tokens: 80, output_tokens: 20, ..Default::default() };
        assert_eq!(usage.cache_hit_percent(), None);
        for (cached, expected) in [(0, Some(0.)), (10, Some(12.5)), (80, Some(100.)), (81, None)] {
            usage.cached_input_tokens = Some(cached);
            assert_eq!(usage.cache_hit_percent(), expected);
        }
        usage.cached_input_tokens = Some(0);
        usage.estimated = Some(true);
        assert_eq!(usage.cache_hit_percent(), None);
        usage.estimated = Some(false);
        usage.input_tokens = 0;
        assert_eq!(usage.cache_hit_percent(), None);
    }
}
