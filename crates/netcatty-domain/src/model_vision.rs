//! Matches the original Catty model-family fallback used by the composer and file warnings.
use regex::{Regex, RegexSet};
use std::sync::LazyLock;

pub fn supports_vision(model: &str) -> Option<bool> {
    static TEXT_ONLY: LazyLock<RegexSet> = LazyLock::new(|| {
        RegexSet::new([
            r"^deepseek-(chat|reasoner|coder)\b",
            r"^deepseek-r1(\b|-|$)",
            r"^deepseek-v[23](\b|-|\.)",
            r"^o1-(mini|preview)(\b|-|$)",
            r"^o3-mini(\b|-|$)",
            r"^gpt-3\.5\b",
            r"^gpt-4(-0314|-0613|-32k\b)?$",
            r"^qwen[0-9.]*-coder(\b|-|$)",
            r"^qwq(\b|-|$)",
            r"^codestral(\b|-|$)",
            r"^devstral(\b|-|$)",
            r"^llama-?3\.1(\b|-|$)",
            r"^llama-?3\.3(\b|-|$)",
            r"^mistral-large(\b|-|$)",
            r"^claude-(2(\.\d)?|instant)(\b|-|$)",
            r"^gemini-embedding(\b|-|$)",
            r"^text-embedding\b",
        ])
        .expect("original model-family patterns")
    });
    static VISION: LazyLock<RegexSet> = LazyLock::new(|| {
        RegexSet::new([
            r"^gpt-4o(\b|-|$)",
            r"^chatgpt-4o(\b|-|$)",
            r"^gpt-4\.[15](\b|-|$)",
            r"^gpt-4-turbo(\b|-|$)",
            r"^gpt-4-vision(\b|-|$)",
            r"^gpt-5(\b|-|\.)",
            r"^o1(\b|-pro|-202\d|$)",
            r"^o3(\b|-pro|-202\d|$)",
            r"^o4-mini(\b|-|$)",
            r"^claude-(3|4|5)(\b|-|\.)",
            r"^claude-(sonnet|opus|haiku)(\b|-|$)",
            r"^gemini-",
            r"^qwen[0-9.]*-vl(\b|-|$)",
            r"^qwen3\.[567](\b|-|$)",
            r"^qvq(\b|-|$)",
            r"^glm-4(\.\d+)?v(\b|-|$)",
            r"^kimi-k2\.5(\b|-|$)",
            r"^kimi-vl(\b|-|$)",
            r"^moonshot-v1-.*vision",
            r"^doubao-seed(\b|-|$)",
            r"^doubao-[0-9.]*-?vision(\b|-|$)",
            r"^deepseek-vl(\d|\b|-|$)",
            r"^llava(\b|-|$)",
            r"^bakllava(\b|-|$)",
            r"^llama-?3\.2-.*vision",
            r"^llama-?4(\b|-|$)",
            r"^pixtral(\b|-|$)",
            r"^internvl(\b|-|$)",
            r"^minicpm-v(\b|-|$)",
            r"^gemma-?3(\b|-|$)",
            r"^grok-(2-vision|3|4)(\b|-|$)",
            r"^nova-(lite|pro|premier)(\b|-|$)",
            r"^phi-(3\.5-vision|4-multimodal)(\b|-|$)",
            r"^mimo-vl(\b|-|$)",
            r"^step-1v(\b|-|$)",
        ])
        .expect("original model-family patterns")
    });
    static EXPLICIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|-)vl(\d|\b|-|$)|vision|multimodal").unwrap());
    let normalized = model.trim().to_lowercase();
    let no_thinking = normalized
        .rsplit_once('/')
        .filter(|(_, level)| matches!(*level, "off" | "low" | "medium" | "high" | "xhigh" | "max"))
        .map_or(normalized.as_str(), |(head, _)| head);
    let bare = no_thinking.split(':').next()?.rsplit('/').next()?;
    if EXPLICIT.is_match(bare) {
        Some(true)
    } else if TEXT_ONLY.is_match(bare) {
        Some(false)
    } else if VISION.is_match(bare) {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_families_match_the_electron_composer() {
        for (id, expected) in [
            ("", None),
            ("api/free-model", None),
            ("gpt-4o-mini", Some(true)),
            ("gpt-4", Some(false)),
            ("gpt-4.5-preview", Some(true)),
            ("gpt-5.1", Some(true)),
            ("o1-preview", Some(false)),
            ("o1", Some(true)),
            ("o3-mini", Some(false)),
            ("o3-pro", Some(true)),
            ("o4-mini", Some(true)),
            ("deepseek-chat", Some(false)),
            ("deepseek-r1:8b", Some(false)),
            ("models/deepseek-vl2/medium", Some(true)),
            ("qwen3-vl", Some(true)),
            ("qwen3.6:32b", Some(true)),
            ("qwen3.7", Some(true)),
            ("qwen-coder", Some(false)),
            ("llama-3.2-vision", Some(true)),
            ("llama-3.1", Some(false)),
            ("llama4", Some(true)),
            ("deepseek/r1", None),
            ("litellm/gemini-embedding:large/high", Some(false)),
            ("GEMINI-PRO", Some(true)),
            ("claude-2", Some(false)),
            ("claude-sonnet-4-6", Some(true)),
            ("claude-5.1", Some(true)),
            ("openai/o1-mini", Some(false)),
            ("zhipu/glm-4.6v", Some(true)),
            ("mimo-vl", Some(true)),
            ("nvidia/phi-4-multimodal", Some(true)),
            ("unknowncorp/custom-vision", Some(true)),
            ("grok-2-vision", Some(true)),
            ("grok-2", None),
            ("pixtral-large", Some(true)),
            ("nova-lite", Some(true)),
            ("private/violet", None),
            ("  OpenAI/gpt-5.1/xhigh  ", Some(true)),
        ] {
            assert_eq!(supports_vision(id), expected, "{id}");
        }
    }
}
