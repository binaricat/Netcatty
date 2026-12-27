use gpui_kit::*;
/// Plain variants are alpha masks and inherit foreground color in both themes.
pub fn asset(key: &str) -> &'static str {
    match key {
        "catty" => "ai/agents/catty.svg",
        "copilot" => "ai/agents/copilot.svg",
        "cursor" => "ai/agents/cursor.svg",
        "openai" => "ai/providers/openai.svg",
        "codex" => "ai/agents/codex.svg",
        "claude" => "ai/agents/claude.svg",
        "anthropic" => "ai/providers/anthropic.svg",
        "agy" => "ai/agents/agy.svg",
        "gemini" => "ai/agents/gemini.svg",
        "google" => "ai/providers/google.svg",
        "ollama" => "ai/providers/ollama.svg",
        "openrouter" => "ai/providers/openrouter.svg",
        "zed" => "ai/agents/zed.svg",
        "atom" => "ai/agents/atom.svg",
        "droid" => "ai/agents/droid.svg",
        "opencode" => "ai/agents/opencode.svg",
        "kimi" => "ai/providers/kimi.svg",
        "codebuddy" => "ai/agents/codebuddy.svg",
        "grok" => "ai/providers/grok.svg",
        "qoder" => "ai/agents/qoder.svg",
        "mimo" => "ai/agents/mimo.svg",
        "plus" => "ai/agents/plus.svg",
        _ => "ai/agents/terminal.svg",
    }
}
pub fn plain(key: &str, size: f32, color: Hsla) -> AnyElement {
    let path = asset(key);
    div()
        .id(SharedString::from(format!("agent-logo-{key}")))
        .debug_selector(move || format!("ai-agent-asset-{path}"))
        .size(px(size))
        .flex_shrink_0()
        .child(
            svg()
                .path(path)
                .size_full()
                .text_color(color)
                .debug_selector(move || format!("ai-agent-ink-{path}-{color:?}")),
        )
        .into_any_element()
}
