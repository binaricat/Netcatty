//! Catty's request and meter share Electron domain/aiContextWindow.ts defaults.
//! Never write family estimates back as provider-discovered metadata.
use regex::{Regex, RegexSet};
use std::sync::LazyLock;

const SERIES: &[(&str, &str, u64)] = &[
    (
        "openai",
        r"^gpt-3\.5-turbo-(?:0301|0613|instruct(?:-0914)?)$",
        4_096,
    ),
    (
        "openai",
        r"^gpt-3\.5-turbo(?:-0125|-1106|-16k(?:-0613)?)?$",
        16_385,
    ),
    ("openai", r"^gpt-4(?:-0314|-0613)?$", 8_192),
    ("openai", r"^gpt-4-32k(?:-0314|-0613)?$", 32_768),
    (
        "openai",
        r"^gpt-4-(?:turbo|0125|1106|vision|1106-vision)-preview$",
        128_000,
    ),
    (
        "openai",
        r"^(?:gpt-4o(?:-mini)?|chatgpt-4o-latest|gpt-4-turbo|gpt-4\.5-preview)$",
        128_000,
    ),
    ("openai", r"^gpt-4\.1(?:-mini|-nano)?$", 1_047_576),
    (
        "openai",
        r"^gpt-5(?:\.[123])?-(?:chat-latest|codex-spark)$",
        128_000,
    ),
    (
        "openai",
        r"^gpt-5(?:\.\d+)?-(?:mini|nano|codex(?:-mini|-max)?)$",
        400_000,
    ),
    ("openai", r"^gpt-5(?:\.[0-3])?(?:-pro)?$", 400_000),
    (
        "openai",
        r"^gpt-(?:5\.[4-9]|6(?:\.\d+)?)(?:-(?:astra|sol|luna|terra|pro))?$",
        1_050_000,
    ),
    ("openai", r"^gpt-oss-(?:20|120)b$", 131_072),
    ("openai", r"^o1-(?:mini|preview)$", 128_000),
    (
        "openai",
        r"^(?:o[13](?:-pro)?|o[34]-mini|codex-mini-latest)$",
        200_000,
    ),
    ("openai", r"^codex[ -]auto[ -]review$", 272_000),
    (
        "anthropic",
        r"^claude-(?:haiku|sonnet|opus)-(?:3(?:-\d+)?|4(?:-[15])?)$",
        200_000,
    ),
    ("anthropic", r"^claude-(?:sonnet|opus)-4-[678]$", 1_000_000),
    (
        "anthropic",
        r"^claude-(?:haiku|sonnet|opus|fable)-5(?:-\d+)?$",
        1_000_000,
    ),
    (
        "google",
        r"^gemini-(?:(?:2\.[05]|3(?:\.\d+)?)-(?:pro|flash|flash-lite)|4-argon)(?:-preview)?$",
        1_048_576,
    ),
    (
        "deepseek",
        r"^deepseek-(?:r1|v3)(?:\.\d+)?(?:-\d{4})?$",
        128_000,
    ),
    (
        "deepseek",
        r"^deepseek-(?:chat|reasoner|flash|v4(?:\.\d+)?-(?:flash|pro))$",
        1_048_576,
    ),
    ("qwen", r"^qwen-max(?:-latest)?$", 32_768),
    ("qwen", r"^qwen-coder-plus(?:-latest)?$", 131_072),
    (
        "qwen",
        r"^qwen3(?:\.6)?-(?:max(?:-preview)?|coder-next)$",
        262_144,
    ),
    (
        "qwen",
        r"^qwen(?:-plus|3-coder-(?:plus|flash))(?:-latest)?$",
        1_000_000,
    ),
    (
        "qwen",
        r"^qwen(?:3\.[5-8]-(?:plus|flash)|3\.[78]-max|4-max)(?:-latest)?$",
        1_000_000,
    ),
    ("z-ai", r"^glm-4\.5(?:-air)?$", 128_000),
    (
        "z-ai",
        r"^glm-(?:4\.[67]|5(?:\.1)?)(?:-flash|-turbo)?$",
        200_000,
    ),
    ("z-ai", r"^glm-5\.[23](?:-flash)?$", 1_000_000),
    (
        "moonshotai",
        r"^kimi-k2-(?:instruct|0711-preview)$",
        131_072,
    ),
    (
        "moonshotai",
        r"^kimi-k2(?:\.[5-9](?:-code)?|-(?:thinking|instruct-0905|0905-preview))$",
        262_144,
    ),
    ("moonshotai", r"^kimi-k3(?:\.\d+)?(?:-pro)?$", 1_048_576),
    (
        "bytedance",
        r"^doubao-seed-2-0-(?:pro|lite|mini|code-preview)-\d{6}$",
        256_000,
    ),
    (
        "bytedance",
        r"^doubao-seed-2-1-(?:pro|turbo)-260628$",
        256_000,
    ),
    ("xiaomi", r"^mimo-v2-flash$", 262_144),
    ("xiaomi", r"^mimo-v2\.5$", 1_000_000),
    (
        "xiaomi",
        r"^mimo-v2\.(?:[56]-pro(?:-ultraspeed)?|6-flash)$",
        1_048_576,
    ),
    ("minimax", r"^minimax-m2(?:\.[157])?$", 200_000),
    (
        "minimax",
        r"^minimax-m(?:3(?:\.1-flash)?|4(?:-highspeed)?)$",
        1_000_000,
    ),
    ("tencent", r"^hy3$", 256_000),
    ("tencent", r"^hy4(?:-flash|-preview)?(?:-free)?$", 1_048_576),
    (
        "meituan",
        r"^longcat-2\.[05](?:-preview)?(?:-free)?$",
        1_000_000,
    ),
    ("stepfun", r"^step-5(?:-preview)?(?:-free)?$", 1_000_000),
    (
        "opencode-go",
        r"^(?:beam|iceman-contributor)-free$",
        1_048_576,
    ),
    ("x-ai", r"^grok-4\.7(?:-fast)?$", 500_000),
    (
        "mistralai",
        r"^(?:codestral|mistral-medium-3\.1|mistral-nemo)(?:-latest)?$",
        128_000,
    ),
    (
        "mistralai",
        r"^(?:devstral(?:-small)?-2|mistral-(?:large-3|medium-3\.5|small-4))$",
        256_000,
    ),
    (
        "meta-llama",
        r"^llama-?3\.[123](?:-\d+b(?:-instruct)?)?$",
        131_072,
    ),
];
static PATTERNS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new(SERIES.iter().map(|row| row.1)).expect("context window reference patterns")
});

fn reference(model: &str) -> Option<u64> {
    let lower = model.to_ascii_lowercase();
    let raw = lower.strip_prefix("opencode-go/").unwrap_or(&lower);
    let (vendor, id) = raw.split_once('/').unwrap_or(("", raw));
    let vendor = match vendor {
        "models" => "google",
        "deepseek-ai" => "deepseek",
        "zhipuai" => "z-ai",
        "xai" => "x-ai",
        "alibaba" => "qwen",
        v => v,
    };
    static NORMALIZE: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (r"-20[0-9]{2}-?[0-9]{2}-?[0-9]{2}$", ""),
            (
                r"^gpt[ -](astra|sol|luna|terra)[ -]?(\d+(?:\.\d+)?)$",
                "gpt-$2-$1",
            ),
            (
                r"^gpt[ -](\d+(?:\.\d+)?) (astra|sol|luna|terra)$",
                "gpt-$1-$2",
            ),
            (r"^(claude-.+)-latest$", "$1"),
            (r"^claude-(\d(?:[.-]\d+)?)-(\w+)$", "claude-$2-$1"),
            (r"^(claude-\w+-\d)\.", "$1-"),
        ]
        .into_iter()
        .map(|(pat, to)| (Regex::new(pat).unwrap(), to))
        .collect()
    });
    let mut id = id.to_owned();
    for (pattern, to) in NORMALIZE.iter() {
        if let std::borrow::Cow::Owned(s) = pattern.replace(&id, *to) {
            id = s;
        }
    }
    if matches!(vendor, "" | "moonshotai") {
        match id.as_str() {
            "moonshot-v1-8k" => return Some(8192),
            "moonshot-v1-32k" => return Some(32768),
            "moonshot-v1-128k" => return Some(131072),
            _ => {}
        }
    }
    PATTERNS
        .matches(&id)
        .iter()
        .map(|index| SERIES[index])
        .find(|row| vendor.is_empty() || vendor == row.0)
        .map(|row| row.2)
}
pub fn resolve(model: &str, manual: Option<u64>, discovered: Option<u64>) -> u64 {
    [manual, discovered]
        .into_iter()
        .flatten()
        .find(|n| (1..=9_007_199_254_740_991).contains(n))
        .or_else(|| reference(model.trim()))
        .unwrap_or(128_000)
}
pub const MIN_MANUAL: u64 = 32_000;

/// Small existing overrides survive unrelated edits, as do discovered limits.
pub fn valid_override(value: u64, previous: Option<u64>) -> bool {
    (1..=9_007_199_254_740_991).contains(&value) && (value >= MIN_MANUAL || Some(value) == previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_precedence() {
        assert!(!valid_override(31_999, None));
        assert!(valid_override(32_000, None));
        assert!(valid_override(8192, Some(8192)));
        assert!(!valid_override(8191, Some(8192)));
        assert_eq!(resolve("gpt-4", Some(800), Some(1200)), 800);
        assert_eq!(resolve("gpt-4", Some(0), Some(1200)), 1200);
        assert_eq!(resolve("gpt-4", None, Some(u64::MAX)), 8192);
    }
    #[test]
    fn window_model_aliases() {
        for (id, n) in [
            ("OpenAI/GPT-4.1-2025-04-14", 1047576),
            ("gpt-4-0613", 8192),
            ("gpt-3.5-turbo-0301", 4096),
            ("opencode-go/zhipuai/glm-5.3", 1000000),
            ("claude-3.5-sonnet-latest", 200000),
            ("models/gemini-3-pro-preview", 1048576),
            ("GPT Sol 6.2", 1050000),
            ("moonshotai/moonshot-v1-32k", 32768),
            ("other/gpt-4", 128000),
            ("gpt-4-special", 128000),
            ("unknown", 128000),
        ] {
            assert_eq!(resolve(id, None, None), n, "{id}");
        }
    }
}
