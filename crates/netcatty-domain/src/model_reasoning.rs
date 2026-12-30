//! Advertised Catty reasoning levels and provider wire settings from cattyReasoning.ts.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const OFF_LEVELS: &[&str] = &["off", "low", "medium", "high"];
const LEVELS: &[&str] = &["low", "medium", "high"];
const MINIMAL_LEVELS: &[&str] = &["minimal", "low", "medium", "high"];
const EXTRA: &[&str] = &["low", "medium", "high", "xhigh"];
const EXTRA_MAX: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const RANK: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Copy)]
pub enum Style {
    OpenAi,
    Anthropic,
    Google,
}
pub struct Profile {
    pub levels: &'static [&'static str],
    style: Style,
    adaptive_claude: bool,
    gemini_3: bool,
}

fn openai_levels(id: &str, custom_alias: bool) -> &'static [&'static str] {
    static UNSUPPORTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"gpt-5(?:\.\d+)?-chat|(^|/)(?:chat)?gpt-(?:4(?:o|[.-]|$)|3\.5(?:[.-]|$))")
            .unwrap()
    });
    static GRADED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"deepseek-(?:v?4|v4\.1)").unwrap());
    static EXTRA_HIGH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"gpt-5(?:\.\d+)?-codex-max|(?:^|/)gpt-5\.5(?:-\d{4}-\d{2}-\d{2})?$").unwrap()
    });
    static DISABLED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"gpt-5\.[1-9]\d*").unwrap());
    static KNOWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(^|[^a-z0-9])o[1-4]([^a-z0-9]|$)|gpt-oss|reasoner|reasoning|deepseek-r1|grok-4",
        )
        .unwrap()
    });
    if id.is_empty() || UNSUPPORTED.is_match(id) {
        return &[];
    }
    if GRADED.is_match(id) {
        return EXTRA_MAX;
    }
    if EXTRA_HIGH.is_match(id) {
        return if DISABLED.is_match(id) {
            &["off", "low", "medium", "high", "xhigh"]
        } else {
            EXTRA
        };
    }
    if DISABLED.is_match(id) {
        return OFF_LEVELS;
    }
    if id.contains("gpt-5") {
        return MINIMAL_LEVELS;
    }
    if KNOWN.is_match(id) {
        return LEVELS;
    }
    if custom_alias { EXTRA_MAX } else { &[] }
}

fn anthropic_profile(id: &str) -> (&'static [&'static str], bool) {
    static FAMILY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"claude-(opus|sonnet|haiku|fable|mythos)(?:-preview)?(?:[-.](\d+)(?:[-.](\d+))?)?",
        )
        .unwrap()
    });
    static BARE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"claude-(\d+)(?:[-.](\d+))?").unwrap());
    let version =
        |part: Option<regex::Match<'_>>| part.and_then(|v| v.as_str().parse::<u32>().ok());
    let (major, minor, always_on) = if let Some(m) = FAMILY.captures(id) {
        (
            version(m.get(2)).unwrap_or(5),
            version(m.get(3)).unwrap_or(0),
            matches!(&m[1], "fable" | "mythos"),
        )
    } else if let Some(m) = BARE.captures(id) {
        (
            version(m.get(1)).unwrap_or(0),
            version(m.get(2)).unwrap_or(0),
            false,
        )
    } else {
        return (&[], false);
    };
    let minor = if minor < 100 { minor } else { 0 };
    if major < 3 || (major == 3 && minor < 7) {
        return (&[], false);
    }
    let adaptive = major >= 5 || (major == 4 && minor >= 6);
    let extra_high = major >= 5 || (major == 4 && minor >= 7);
    let levels: &[&str] = match (adaptive, always_on, extra_high) {
        (false, true, _) => LEVELS,
        (false, false, _) => OFF_LEVELS,
        (true, true, true) => EXTRA_MAX,
        (true, true, false) => &["low", "medium", "high", "max"],
        (true, false, true) => &["off", "low", "medium", "high", "xhigh", "max"],
        (true, false, false) => &["off", "low", "medium", "high", "max"],
    };
    (levels, adaptive)
}
fn google_levels(id: &str) -> &'static [&'static str] {
    if id.contains("gemini-3") {
        if id.contains("flash-lite-image") {
            return &["minimal", "high"];
        }
        if id.contains("gemini-3.7") && id.contains("flash") {
            return LEVELS;
        }
        if id.contains("pro") && !id.contains("flash") {
            return if id.contains("gemini-3.1") {
                LEVELS
            } else {
                &["low", "high"]
            };
        }
        return if id.contains("flash") {
            MINIMAL_LEVELS
        } else {
            LEVELS
        };
    }
    if !id.contains("gemini-2.5") && !id.contains("thinking") {
        return &[];
    }
    if id.contains("flash") && !id.contains("pro") {
        OFF_LEVELS
    } else {
        LEVELS
    }
}

impl Profile {
    pub fn new(style: Style, model: &str, custom_alias: bool) -> Self {
        let id = model.trim().to_lowercase();
        let (levels, adaptive_claude) = match style {
            Style::OpenAi => (openai_levels(&id, custom_alias), false),
            Style::Anthropic => anthropic_profile(&id),
            Style::Google => (google_levels(&id), false),
        };
        Self {
            levels,
            adaptive_claude,
            style,
            gemini_3: id.contains("gemini-3"),
        }
    }
    pub fn visible(&self, selected: &str) -> Option<&'static str> {
        let first = *self.levels.first()?;
        let key = selected.trim().to_lowercase();
        if let Some(level) = self.levels.iter().copied().find(|l| *l == key) {
            return Some(level);
        }
        if key == "off" {
            return Some(if self.levels.contains(&"minimal") {
                "minimal"
            } else {
                first
            });
        }
        let Some(pos) = RANK.iter().position(|l| *l == key) else {
            return Some(first);
        };
        RANK[pos + 1..]
            .iter()
            .chain(RANK[..pos].iter().rev())
            .copied()
            .find(|l| self.levels.contains(l))
            .or(Some(first))
    }
    pub fn wire(&self, selected: &str, provider_default: &str) -> Option<Reasoning> {
        let requested = if selected.trim().is_empty() {
            provider_default.trim()
        } else {
            selected.trim()
        };
        if requested.is_empty() || requested.eq_ignore_ascii_case("default") {
            return None;
        }
        let level = self.visible(requested)?;
        match self.style {
            Style::OpenAi => Some(Reasoning::OpenAi(
                if level == "off" { "none" } else { level }.into(),
            )),
            Style::Anthropic if level == "off" => {
                self.adaptive_claude.then_some(Reasoning::AnthropicDisabled)
            }
            Style::Anthropic if self.adaptive_claude => {
                Some(Reasoning::AnthropicAdaptive(level.into()))
            }
            Style::Anthropic => Some(Reasoning::AnthropicBudget(match level {
                "low" => 4000,
                "medium" => 10000,
                "high" => 20000,
                _ => return None,
            })),
            Style::Google if self.gemini_3 => Some(Reasoning::GeminiLevel(level.into())),
            Style::Google => Some(Reasoning::GeminiBudget(match level {
                "off" => 0,
                "low" => 1024,
                "medium" => 8192,
                "high" => 16384,
                _ => return None,
            })),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Reasoning {
    OpenAi(String),
    AnthropicDisabled,
    AnthropicAdaptive(String),
    AnthropicBudget(u32),
    GeminiLevel(String),
    GeminiBudget(u32),
}

impl Reasoning {
    pub fn reserve(&self) -> u32 {
        match self {
            Self::AnthropicBudget(tokens) | Self::GeminiBudget(tokens) => *tokens,
            _ => 0,
        }
    }
    pub fn disabled(&self) -> bool {
        matches!(self, Self::AnthropicDisabled | Self::GeminiBudget(0))
            || matches!(self,Self::OpenAi(level) if level=="none")
    }
}
pub fn title_reasoning_active(model: &str, wire: Option<&Reasoning>) -> bool {
    static ALWAYS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(^|[^a-z0-9])(o[1-4]|r1|qwq|qwen-?3)(?:[^a-z0-9]|$)|reasoner|reasoning|thinking",
        )
        .unwrap()
    });
    wire.map_or_else(
        || ALWAYS.is_match(&model.trim().to_lowercase()),
        |v| !v.disabled(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_choices_and_downgrades_match_original_provider_catalog() {
        #[rustfmt::skip]
        let samples = [
            (Style::OpenAi, "gpt-5", false, "minimal,low,medium,high", "minimal,medium,high"),
            (Style::OpenAi, "gpt-5-chat-latest", false, "", ",,"),
            (Style::OpenAi, "gpt-4o-mini", false, "", ",,"),
            (Style::OpenAi, "gpt-4.1", false, "", ",,"),
            (Style::OpenAi, "o3-mini", false, "low,medium,high", "low,medium,high"),
            (Style::OpenAi, "o1-preview", false, "low,medium,high", "low,medium,high"),
            (Style::OpenAi, "gpt-5.1", false, "off,low,medium,high", "off,medium,high"),
            (Style::OpenAi, "gpt-5.5", false, "off,low,medium,high,xhigh", "off,medium,xhigh"),
            (Style::OpenAi, "gpt-5.5-2026-05-10", false, "off,low,medium,high,xhigh", "off,medium,xhigh"),
            (Style::OpenAi, "gpt-5.5-mini", false, "off,low,medium,high", "off,medium,high"),
            (Style::OpenAi, "gpt-5-codex-max", false, "low,medium,high,xhigh", "low,medium,xhigh"),
            (Style::OpenAi, "gpt-5.1-codex-max", false, "off,low,medium,high,xhigh", "off,medium,xhigh"),
            (Style::OpenAi, "org/deepseek-v4.1", false, "low,medium,high,xhigh,max", "low,medium,max"),
            (Style::OpenAi, "deepseek-reasoner", false, "low,medium,high", "low,medium,high"),
            (Style::OpenAi, "mystery", false, "", ",,"),
            (Style::OpenAi, "grok-4", false, "low,medium,high", "low,medium,high"),
            (Style::OpenAi, "gpt-oss", false, "low,medium,high", "low,medium,high"),
            (Style::OpenAi, "DeepSeek-R1", false, "low,medium,high", "low,medium,high"),
            (Style::Anthropic, "claude-opus-4-6", false, "off,low,medium,high,max", "off,medium,max"),
            (Style::Anthropic, "anthropic/claude-sonnet-4.7", false, "off,low,medium,high,xhigh,max", "off,medium,max"),
            (Style::Anthropic, "claude-4-5", false, "off,low,medium,high", "off,medium,high"),
            (Style::Anthropic, "claude-3-5-sonnet", false, "", ",,"),
            (Style::Anthropic, "claude-3.7-sonnet", false, "off,low,medium,high", "off,medium,high"),
            (Style::Anthropic, "claude-fable-5", false, "low,medium,high,xhigh,max", "low,medium,max"),
            (Style::Anthropic, "claude-mythos-preview", false, "low,medium,high,xhigh,max", "low,medium,max"),
            (Style::Anthropic, "claude-2", false, "", ",,"),
            (Style::Anthropic, "claude-opus-4-20250514", false, "off,low,medium,high", "off,medium,high"),
            (Style::Anthropic, "claude-haiku-4.5", false, "off,low,medium,high", "off,medium,high"),
            (Style::Anthropic, "claude-sonnet", false, "off,low,medium,high,xhigh,max", "off,medium,max"),
            (Style::Anthropic, "relay", false, "", ",,"),
            (Style::Google, "gemini-2.5-flash", false, "off,low,medium,high", "off,medium,high"),
            (Style::Google, "gemini-2.5-pro", false, "low,medium,high", "low,medium,high"),
            (Style::Google, "gemini-3-flash", false, "minimal,low,medium,high", "minimal,medium,high"),
            (Style::Google, "gemini-3.1-pro", false, "low,medium,high", "low,medium,high"),
            (Style::Google, "gemini-3-pro", false, "low,high", "low,high,high"),
            (Style::Google, "gemini-3.7-flash", false, "low,medium,high", "low,medium,high"),
            (Style::Google, "gemini-3-flash-lite-image", false, "minimal,high", "minimal,high,high"),
            (Style::Google, "gemini-2.0-flash-thinking", false, "off,low,medium,high", "off,medium,high"),
            (Style::Google, "gemini-2.0", false, "", ",,"),
            (Style::Google, "custom-thinking", false, "low,medium,high", "low,medium,high"),
            (Style::OpenAi, "relay_alias", true, "low,medium,high,xhigh,max", "low,medium,max"),
            (Style::OpenAi, "gpt-4o", true, "", ",,"),
        ];
        for (style, model, custom, allowed, visible) in samples {
            let profile = Profile::new(style, model, custom);
            assert_eq!(profile.levels.join(","), allowed, "{model}");
            assert_eq!(
                ["off", "medium", "max"]
                    .map(|v| profile.visible(v).unwrap_or_default())
                    .join(","),
                visible,
                "{model}"
            );
        }
    }
}
