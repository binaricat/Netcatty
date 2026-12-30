use super::*;

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
/// Pass the trigger's measured window coordinates into floating menus.
pub type MenuTrigger = Box<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>;

pub(super) fn bind_menu_trigger(button: Stateful<Div>, callback: MenuTrigger) -> Stateful<Div> {
    bind_measured_menu_trigger(button, callback, Rc::new(Cell::new(Bounds::default())))
}

pub(super) fn bind_measured_menu_trigger(
    button: Stateful<Div>,
    callback: MenuTrigger,
    bounds: Rc<Cell<Bounds<Pixels>>>,
) -> Stateful<Div> {
    let measured = bounds.clone();
    button
        .focusable()
        .tab_index(0)
        .role(Role::Button)
        .relative()
        .child(
            canvas(move |rect, _, _| measured.set(rect), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .on_click(move |_, window, cx| callback(bounds.get(), window, cx))
}

pub(super) type SyncCodeHandler = Arc<dyn Fn(SharedString, &mut Window, &mut App) + Send + Sync + 'static>;

/// Official `.thinking-shimmer` sweep duration (`1.5s`).
pub const AI_SHIMMER_DURATION_MS: u64 = 1500;
/// Official `.thinking-shimmer` highlight half-width fraction (`0.28` ~ 40%..60% peak band).
pub const AI_SHIMMER_SPREAD: f32 = 0.28;
/// Official 3-dot bounce cycle duration (`1000ms` with `0ms` / `150ms` / `300ms` phase offsets).
pub const AI_STREAMING_DOT_DURATION_MS: u64 = 1000;
/// Official collapsed thinking preview max characters (`ThinkingBlock.tsx:75`).
pub const AI_THINKING_PREVIEW_CHARS: usize = 60;
/// Official max tooltip length for long tool commands (`tool-call.tsx` `MAX_TOOL_COMMAND_TOOLTIP_CHARS`).
pub const MAX_TOOL_COMMAND_TOOLTIP_CHARS: usize = 180;
/// Official Catty reasoning effort levels (`infrastructure/ai/composerPicker.ts:4`).
pub const CATTY_REASONING_LEVELS: &[&str] = &["off", "low", "medium", "high"];
/// Official built-in system slash commands (`infrastructure/ai/quickMessages.ts:124-130`).
pub const SYSTEM_SLASH_COMMANDS: &[(&str, &str)] = &[
    ("compact", "Summarize earlier conversation context"),
    (
        "stop",
        "Stop the current AI turn and cancel in-flight tools",
    ),
    ("rename", "Rename the current chat (/rename <title>)"),
    ("chats", "List the chats visible to this panel"),
    (
        "rebind",
        "Rebind a disconnected chat to this panel (/rebind <n>)",
    ),
];

/// Port of `prompt-input.tsx:38-39` `shouldSubmitPromptInput`.
pub fn should_submit_prompt_input(text: &str, allow_empty_submit: bool) -> bool {
    !text.trim().is_empty() || allow_empty_submit
}

/// Port of `ThinkingBlock.tsx:20-26` `formatDuration`.
pub fn format_thinking_duration(elapsed_secs: u64) -> String {
    if elapsed_secs < 60 {
        format!("{elapsed_secs}s")
    } else {
        format!("{}m {}s", elapsed_secs / 60, elapsed_secs % 60)
    }
}

/// Port of `infrastructure/ai/composerPicker.ts:236-239` `formatComposerThinkingLabel`.
pub fn format_composer_thinking_label(level: &str) -> String {
    let trimmed = level.trim();
    if trimmed.is_empty() {
        return "Thinking".to_string();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "off" => "Off".to_string(),
        "minimal" => "Minimal".to_string(),
        "low" => "Low".to_string(),
        "medium" => "Medium".to_string(),
        "high" => "High".to_string(),
        "xhigh" => "XHigh".to_string(),
        "max" => "Max".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Thinking".to_string(),
            }
        }
    }
}

/// Port of `infrastructure/ai/quickMessages.ts:199-207` `getSystemSlashCommand`.
pub fn parse_system_slash_command(input: &str) -> Option<&'static str> {
    let trimmed = input.trim().to_ascii_lowercase();
    match trimmed.split_whitespace().next()? {
        "/stop" => Some("stop"),
        "/rename" => Some("rename"),
        "/rebind" => Some("rebind"),
        "/compact" if trimmed == "/compact" => Some("compact"),
        "/chats" if trimmed == "/chats" => Some("chats"),
        _ => None,
    }
}

/// Port of `infrastructure/ai/quickMessages.ts:132-141` `filterSystemSlashCommands`.
pub fn filter_system_slash_commands(query: &str) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().trim_start_matches('/').to_ascii_lowercase();
    if q.is_empty() {
        return SYSTEM_SLASH_COMMANDS.to_vec();
    }
    SYSTEM_SLASH_COMMANDS
        .iter()
        .copied()
        .filter(|(slug, desc)| slug.starts_with(&q) || desc.to_ascii_lowercase().contains(&q))
        .collect()
}

/// Port of `infrastructure/ai/composerPicker.ts:132-143` `filterComposerModels`.
pub fn filter_composer_models(models: &[String], query: &str) -> Vec<String> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return models.to_vec();
    }
    models
        .iter()
        .filter(|m| m.to_ascii_lowercase().contains(&q))
        .cloned()
        .collect()
}

/// Port of `infrastructure/ai/composerPicker.ts:110-130` `resolveComposerEnterModelId`.
pub fn resolve_composer_enter_model_id(query: &str, models: &[String], allow_custom: bool) -> Option<String> {
    let filtered = filter_composer_models(models, query);
    resolve_composer_enter_selection(query, models, allow_custom, filtered.first().map(String::as_str))
}

pub fn resolve_composer_enter_selection(
    query: &str,
    models: &[String],
    allow_custom: bool,
    first_visible: Option<&str>,
) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(exact) = models.iter().find(|m| m.eq_ignore_ascii_case(trimmed)) {
        return Some(exact.clone());
    }
    if allow_custom {
        return Some(trimmed.to_string());
    }
    first_visible.map(str::to_owned)
}

/// Port of `components/ai-elements/hasMarkdownCodeFence.ts`.
pub fn has_markdown_code_fence(source: &str) -> bool {
    source.split('\n').any(|line| {
        let mut chars = line.chars();
        let mut spaces = 0;
        while spaces < 3 && chars.clone().next().is_some_and(|c| c.is_whitespace() || c == '\u{feff}') {
            chars.next();
            spaces += 1;
        }
        chars.as_str().starts_with("```") || chars.as_str().starts_with("~~~")
    })
}

/// Port of `components/ai-elements/tool-call.tsx` `extractDisplayCommand`.
///
/// Unwraps shell wrappers (`/bin/zsh -lc '...'`, `/bin/bash -lc '...'`) and
/// `netcatty-tool-cli` wrappers (`exec --session X -- "uptime"` -> `"uptime"`,
/// `session ...` -> `"netcatty: inspect session"`, `env` -> `"netcatty: list sessions"`).
pub fn extract_display_command(raw_command: &str) -> Option<String> {
    let trimmed = raw_command.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Unwrap `<shell> -lc '...'` or `<shell> -c "..."` wrapper (Codex SDK shape).
    let mut current = trimmed.to_string();
    for flag in [" -lc ", " -c "] {
        if let Some(idx) = current.find(flag) {
            let prefix = current[..idx].trim();
            let shell_name = prefix.rsplit(['/', '\\']).next().unwrap_or(prefix);
            if matches!(shell_name, "sh" | "bash" | "zsh" | "fish" | "dash") {
                let inner = current[idx + flag.len()..].trim();
                let unwrapped = strip_matching_quotes(inner);
                if !unwrapped.is_empty() {
                    current = unwrapped.to_string();
                }
            }
            break;
        }
    }

    // 2. Unwrap `netcatty-tool-cli` / `.cjs` / `.cmd` wrappers.
    let lower = current.to_ascii_lowercase();
    if let Some(cli_idx) = lower.find("netcatty-tool-cli") {
        let after_cli = &current[cli_idx..];
        let rest = after_cli
            .split_once(char::is_whitespace)
            .map(|(_, tail)| tail.trim())
            .unwrap_or("");
        let mut parts = rest.split_whitespace();
        if let Some(subcmd) = parts.next() {
            match subcmd {
                "exec" => {
                    if let Some((_, remote_cmd)) = rest.split_once(" -- ") {
                        let clean = strip_matching_quotes(remote_cmd.trim());
                        if !clean.is_empty() {
                            return Some(clean.to_string());
                        }
                    }
                }
                "session" => return Some("netcatty: inspect session".to_string()),
                "env" => return Some("netcatty: list sessions".to_string()),
                _ => {}
            }
        }
    }

    Some(current)
}

pub(super) fn strip_matching_quotes(s: &str) -> &str {
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'')
            || (bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"'))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

pub(super) fn tool_command_header(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Port of `components/ai-elements/tool-call.tsx` `truncateToolCommandTooltip`.
pub fn truncate_tool_command_tooltip(command: &str) -> String {
    let collapsed = tool_command_header(command);
    let count = collapsed.chars().count();
    if count <= MAX_TOOL_COMMAND_TOOLTIP_CHARS {
        collapsed
    } else {
        let prefix: String = collapsed
            .chars()
            .take(MAX_TOOL_COMMAND_TOOLTIP_CHARS.saturating_sub(1))
            .collect();
        format!("{prefix}\u{2026}")
    }
}

// ---------------------------------------------------------------------------
// 1. Shimmer Text (`index.css .thinking-shimmer`)
// ---------------------------------------------------------------------------

/// Build the official Netcatty shimmer style (`1500ms` sweep, `0.28` band spread, theme-aware highlight).
pub fn ai_shimmer_style(tokens: &UiTokens) -> ShimmerStyle {
    let highlight = if tokens.is_dark {
        Hsla::white()
    } else {
        tokens.foreground
    };
    ShimmerStyle::new()
        .duration(Duration::from_millis(AI_SHIMMER_DURATION_MS))
        .spread(AI_SHIMMER_SPREAD)
        .highlight_color(highlight)
}

/// Official `.thinking-shimmer` text element built on `gpui_kit::component::shimmer::ShimmerText`.
///
/// Used in 3 official Netcatty sites:
/// 1. `ThinkingBlock` `"Thinking"` label while streaming
/// 2. `message.statusText` while streaming
/// 3. Transient compaction status (`"Compacting context..."`)
pub fn ai_shimmer_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    tokens: &UiTokens,
) -> ShimmerText {
    ShimmerText::new(text)
        .id(id)
        .with_shimmer_style(ai_shimmer_style(tokens))
        .text_color(tokens.muted_foreground.alpha(0.75))
}

// ---------------------------------------------------------------------------
// 2. Streaming 3-Dot Bounce (`ChatMessageList.tsx:1056-1062`)
// ---------------------------------------------------------------------------

/// Compute vertical bounce offset (px, negative = up) for dot `dot_index` (`0..3`)
/// at normalized cycle `phase` (`0.0..=1.0`), matching `0ms / 150ms / 300ms` CSS delays.
pub fn streaming_dot_offset_px(phase: f32, dot_index: usize) -> f32 {
    if !phase.is_finite() {
        return 0.0;
    }
    let delay = (dot_index as f32) * 0.15;
    let local = (phase - delay).rem_euclid(1.0);
    // Active bounce occupies the first 50% of the cycle; rest at baseline for the remainder.
    if local <= 0.5 {
        -4.0 * (local * 2.0 * PI).sin().max(0.0)
    } else {
        0.0
    }
}

/// Official 3-dot staggered bounce shown ONLY when `isStreaming && content.is_empty() && thinking.is_empty()`.
pub fn ai_streaming_dots(id: impl Into<ElementId>, tokens: &UiTokens) -> AnyElement {
    let base_id: ElementId = id.into();
    let dot_color = tokens.muted_foreground.alpha(0.35);

    div()
        .id(base_id.clone())
        .h(px(16.0))
        .px(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .children((0..3).map(|dot_ix| {
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded(px(RADIUS_FULL))
                .bg(dot_color)
                .with_animation(
                    (base_id.clone(), SharedString::from(format!("dot-{dot_ix}"))),
                    Animation::new(Duration::from_millis(AI_STREAMING_DOT_DURATION_MS))
                        .repeat_synced(),
                    move |dot, phase| {
                        let dy = streaming_dot_offset_px(phase, dot_ix);
                        dot.mt(px(dy))
                    },
                )
        }))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 3. Strict 32px Single-Row Panel Header (`AIChatPanelContent.tsx:288-374`)
// ---------------------------------------------------------------------------

