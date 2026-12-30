use super::*;

/// Detect whether the cursor is at a shell prompt across unwrapped or soft-wrapped lines (`04e-099`, `04e-100`).
pub fn detect_prompt_from_lines(
    lines: &[PromptBufferLine],
    cursor_row: usize,
    cursor_col: usize,
    mac_shell_cwd: Option<&str>,
) -> PromptDetectionResult {
    let Some(line) = lines.get(cursor_row) else {
        return PromptDetectionResult::default();
    };
    let line_text = &line.text;
    if is_sensitive_terminal_challenge(line_text) || is_non_prompt_line(line_text) {
        return PromptDetectionResult::default();
    }
    if line.is_wrapped {
        if let Some(wrapped_prefix) = wrapped_cursor_prefix(lines, cursor_row, cursor_col) {
            if is_sensitive_terminal_challenge(&wrapped_prefix)
                || is_non_prompt_line(&wrapped_prefix)
            {
                return PromptDetectionResult::default();
            }
            if let Some(win_b) = find_windows_path_prompt_boundary(&wrapped_prefix) {
                let user_input = wrapped_prefix[win_b..].to_owned();
                let cursor_offset = user_input.chars().count();
                return PromptDetectionResult {
                    is_at_prompt: true,
                    prompt_text: wrapped_prefix[..win_b].to_owned(),
                    user_input,
                    cursor_offset,
                };
            }
        }
    }

    if line_text.trim().is_empty() {
        return PromptDetectionResult::default();
    }

    let cursor_line_prefix = slice_string_by_cell_columns(line_text, 0, Some(cursor_col));
    let after_cursor = slice_string_by_cell_columns(line_text, cursor_col, None);
    let prompt_scan_text = if !after_cursor.trim().is_empty() {
        line_text.as_str()
    } else {
        cursor_line_prefix.as_str()
    };

    if let Some(prompt_end) = find_prompt_boundary(prompt_scan_text, mac_shell_cwd, None) {
        if prompt_end <= line_text.len()
            && !is_program_input_prompt_text(&line_text[..prompt_end])
        {
            let prompt_text = line_text[..prompt_end].to_owned();
            let user_input = if cursor_line_prefix.len() >= prompt_end {
                cursor_line_prefix[prompt_end..].to_owned()
            } else {
                String::new()
            };
            let cursor_offset = user_input.chars().count();
            return PromptDetectionResult {
                is_at_prompt: true,
                prompt_text,
                user_input,
                cursor_offset,
            };
        }
    }

    if line.is_wrapped && cursor_row > 0 {
        let mut prompt_row = cursor_row - 1;
        while prompt_row > 0 && lines[prompt_row].is_wrapped {
            prompt_row -= 1;
        }
        let prompt_line_text = &lines[prompt_row].text;
        if is_sensitive_terminal_challenge(prompt_line_text)
            || is_non_prompt_line(prompt_line_text)
        {
            return PromptDetectionResult::default();
        }
        if let Some(p_end) = find_prompt_boundary(prompt_line_text, mac_shell_cwd, None) {
            if p_end <= prompt_line_text.len()
                && !is_program_input_prompt_text(&prompt_line_text[..p_end])
            {
                let prompt_text = prompt_line_text[..p_end].to_owned();
                let mut user_input = prompt_line_text[p_end..].to_owned();
                for row in (prompt_row + 1)..cursor_row {
                    user_input.push_str(&lines[row].text);
                }
                user_input.push_str(&cursor_line_prefix);
                let combined = format!("{prompt_text}{user_input}");
                if is_sensitive_terminal_challenge(&combined) || is_non_prompt_line(&combined) {
                    return PromptDetectionResult::default();
                }
                let cursor_offset = user_input.chars().count();
                return PromptDetectionResult {
                    is_at_prompt: true,
                    prompt_text,
                    user_input,
                    cursor_offset,
                };
            }
        }
    }

    PromptDetectionResult::default()
}

pub(super) fn is_complete_specific_prompt(prompt_text: &str) -> bool {
    get_final_prompt_boundary(prompt_text).is_some_and(|b| {
        prompt_text[b..].trim().is_empty()
            && is_specific_shell_prompt_candidate(prompt_text, false)
            && !is_embedded_prompt_marker(prompt_text, b)
    })
}

pub(super) fn looks_like_command_after_complete_prompt(prompt_text: &str, extra: &str) -> bool {
    is_complete_specific_prompt(prompt_text) && !extra.trim().is_empty()
}

pub(super) fn has_shell_command_after_optional_decoration(text: &str) -> bool {
    let trimmed_start = text.trim_start();
    if starts_with_common_shell_command(trimmed_start) {
        return true;
    }
    let mut parts = trimmed_start.splitn(2, char::is_whitespace);
    let _first = parts.next();
    parts
        .next()
        .is_some_and(|after| starts_with_common_shell_command(after.trim_start()))
}

pub(super) fn is_single_bare_directory_extra(extra: &str) -> bool {
    let trimmed = extra.trim();
    extra.chars().last().is_some_and(char::is_whitespace)
        && trimmed.split_whitespace().count() == 1
        && is_prompt_bare_directory_text(trimmed)
}

pub(super) fn has_explicit_themed_directory_spacing(extra: &str) -> bool {
    extra.chars().next().is_some_and(char::is_whitespace)
        && extra.chars().last().is_some_and(char::is_whitespace)
        && extra.trim().split_whitespace().count() == 1
}

pub(super) fn can_treat_common_command_name_as_themed_directory(
    extra: &str,
    typed_input: &str,
    allow_single_word_command_directory: bool,
) -> bool {
    let trimmed_input = typed_input.trim();
    is_single_bare_directory_extra(extra)
        && (trimmed_input.chars().any(char::is_whitespace)
            || matches!(trimmed_input, "ls" | "cd" | "pwd")
            || (allow_single_word_command_directory && has_explicit_themed_directory_spacing(extra)))
}

pub(super) fn can_reconcile_prompt_decoration(
    prompt: &PromptDetectionResult,
    typed_input: &str,
    allow_single_word_command_directory: bool,
) -> bool {
    if !prompt.is_at_prompt
        || typed_input.is_empty()
        || prompt.user_input.len() <= typed_input.len()
        || !prompt.user_input.ends_with(typed_input)
    {
        return false;
    }
    let extra = &prompt.user_input[..prompt.user_input.len() - typed_input.len()];
    if looks_like_command_after_complete_prompt(&prompt.prompt_text, extra) {
        return false;
    }
    if is_themed_prompt_text(&prompt.prompt_text)
        && can_treat_common_command_name_as_themed_directory(
            extra,
            typed_input,
            allow_single_word_command_directory,
        )
    {
        return true;
    }
    if is_themed_prompt_text(&prompt.prompt_text)
        && has_shell_command_after_optional_decoration(extra)
    {
        return false;
    }
    let candidate_prompt = format!("{}{}", prompt.prompt_text, extra);
    let ends_at_boundary = ends_at_final_prompt_boundary(&candidate_prompt)
        && is_specific_shell_prompt_candidate(&candidate_prompt, false);
    ends_at_boundary || is_prompt_decoration_extra(extra, &prompt.prompt_text)
}

/// Strip over-captured themed prompt decorations back into `prompt_text` (`04e-102`, `#806`).
pub fn reconcile_prompt_with_typed_input(
    prompt: &PromptDetectionResult,
    typed_input: &str,
) -> PromptDetectionResult {
    if !prompt.is_at_prompt || typed_input.is_empty() || prompt.user_input == typed_input {
        return prompt.clone();
    }
    if prompt.user_input.len() > typed_input.len()
        && prompt.user_input.ends_with(typed_input)
        && can_reconcile_prompt_decoration(prompt, typed_input, true)
    {
        let extra = &prompt.user_input[..prompt.user_input.len() - typed_input.len()];
        return PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: format!("{}{}", prompt.prompt_text, extra),
            user_input: typed_input.to_owned(),
            cursor_offset: typed_input.chars().count(),
        };
    }
    prompt.clone()
}

pub fn reconcile_prompt_with_external_command(
    prompt: &PromptDetectionResult,
    command: &str,
) -> Option<PromptDetectionResult> {
    let typed_input = command.trim();
    if !prompt.is_at_prompt || typed_input.is_empty() {
        return None;
    }
    let synthetic = PromptDetectionResult {
        is_at_prompt: true,
        prompt_text: prompt.prompt_text.clone(),
        user_input: format!("{}{}", prompt.user_input, typed_input),
        cursor_offset: prompt.user_input.chars().count() + typed_input.chars().count(),
    };
    if !can_reconcile_prompt_decoration(&synthetic, typed_input, true) {
        return None;
    }
    let extra = &synthetic.user_input[..synthetic.user_input.len() - typed_input.len()];
    Some(PromptDetectionResult {
        is_at_prompt: true,
        prompt_text: format!("{}{}", prompt.prompt_text, extra),
        user_input: typed_input.to_owned(),
        cursor_offset: typed_input.chars().count(),
    })
}

pub(super) fn ends_with_host_style_gt(prompt_text: &str) -> bool {
    let trimmed = prompt_text.trim_end();
    let Some(before) = trimmed.strip_suffix('>') else {
        return false;
    };
    let name = before.trim();
    BARE_DIR_RE.is_match(name) && !BARE_MONGO_NAME_RE.is_match(name)
}

pub(super) fn ends_with_windows_path_gt(prompt_text: &str) -> bool {
    let trimmed = prompt_text.trim_end();
    let Some(before) = trimmed.strip_suffix('>') else {
        return false;
    };
    let before = before.trim_end();
    WINDOWS_DRIVE_PREFIX_RE.is_match(before) || WINDOWS_PS_DRIVE_PREFIX_RE.is_match(before)
}

pub(super) fn ends_with_standard_shell_prompt(prompt_text: &str) -> bool {
    matches!(prompt_text.trim_end().chars().last(), Some('$' | '#' | '%'))
}

pub(super) fn allows_short_prompt_echo(prompt_text: &str) -> bool {
    ends_with_standard_shell_prompt(prompt_text)
        || ends_with_host_style_gt(prompt_text)
        || ends_with_windows_path_gt(prompt_text)
}

pub(super) fn is_reliable_typed_prefix(echoed: &str, typed: &str, allow_short_echo: bool) -> bool {
    if !typed.starts_with(echoed) {
        return false;
    }
    let echoed_len = echoed.chars().count();
    let typed_len = typed.chars().count();
    if allow_short_echo && typed.trim().chars().count() <= 2 && !echoed.trim().is_empty() {
        return true;
    }
    echoed_len >= typed_len.saturating_sub(2).max(4)
        || (echoed.ends_with(' ') && echoed.trim().chars().count() >= 2)
        || (echoed.contains(' ') && echoed_len >= 4)
}

pub(super) fn can_use_reliable_prompt_prefix(raw: &PromptDetectionResult, typed: &str) -> bool {
    if !raw.is_at_prompt || typed.is_empty() || raw.user_input.is_empty() {
        return false;
    }
    if typed.len() <= raw.user_input.len() {
        return false;
    }
    is_reliable_typed_prefix(&raw.user_input, typed, allows_short_prompt_echo(&raw.prompt_text))
}

pub(super) fn align_themed_decoration_with_partial_echo(
    raw: &PromptDetectionResult,
    typed: &str,
) -> Option<AlignedPromptResult> {
    if !raw.is_at_prompt || !is_themed_prompt_text(&raw.prompt_text) {
        return None;
    }
    let typed_chars: Vec<(usize, char)> = typed.char_indices().collect();
    let max_echo_chars = raw.user_input.chars().count().min(typed_chars.len());
    for echo_chars in (1..=max_echo_chars).rev() {
        let byte_end = if echo_chars == typed_chars.len() {
            typed.len()
        } else {
            typed_chars[echo_chars].0
        };
        let echoed = &typed[..byte_end];
        if !raw.user_input.ends_with(echoed) {
            continue;
        }
        let extra = &raw.user_input[..raw.user_input.len() - echoed.len()];
        if extra.is_empty() {
            continue;
        }
        let reliable_dir_prefix = is_single_bare_directory_extra(extra)
            && has_explicit_themed_directory_spacing(extra)
            && typed.trim().chars().count() <= 3
            && !echoed.trim().is_empty();
        if !reliable_dir_prefix && !is_reliable_typed_prefix(echoed, typed, false) {
            continue;
        }
        let synthetic = PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: raw.prompt_text.clone(),
            user_input: format!("{extra}{typed}"),
            cursor_offset: extra.chars().count() + typed.chars().count(),
        };
        if !can_reconcile_prompt_decoration(&synthetic, typed, true) {
            continue;
        }
        return Some(AlignedPromptResult {
            prompt: PromptDetectionResult {
                is_at_prompt: true,
                prompt_text: format!("{}{}", raw.prompt_text, extra),
                user_input: typed.to_owned(),
                cursor_offset: typed.chars().count(),
            },
            aligned_typed: Some(typed.to_owned()),
            allow_external_providers: true,
        });
    }
    None
}

pub(super) fn infer_prompt_text_before_typed_input<'a>(
    cursor_prefix: &'a str,
    typed: &str,
    allow_partial_echo: bool,
) -> Option<&'a str> {
    if let Some(prompt) = cursor_prefix.strip_suffix(typed) {
        return (!prompt.is_empty()).then_some(prompt);
    }
    if !allow_partial_echo {
        return None;
    }
    let typed_chars: Vec<(usize, char)> = typed.char_indices().collect();
    let max_echo = cursor_prefix.chars().count().min(typed_chars.len());
    let min_partial = typed_chars.len().saturating_sub(2).max(6);
    if max_echo > min_partial {
        for echo_chars in (min_partial..max_echo).rev() {
            let echoed = &typed[..typed_chars[echo_chars].0];
            if let Some(prompt) = cursor_prefix.strip_suffix(echoed) {
                if !prompt.is_empty() {
                    return Some(prompt);
                }
            }
        }
    }
    let no_space_min = if typed.trim().chars().count() <= 2 { 1 } else { 3 };
    let upper = max_echo.saturating_sub(1).min(min_partial.saturating_sub(1));
    for echo_chars in (no_space_min..=upper).rev() {
        if echo_chars == 0 || echo_chars > typed_chars.len() {
            continue;
        }
        let byte_end = if echo_chars == typed_chars.len() {
            typed.len()
        } else {
            typed_chars[echo_chars].0
        };
        let echoed = &typed[..byte_end];
        if let Some(prompt) = cursor_prefix.strip_suffix(echoed) {
            let reliable = typed.trim().chars().count() <= 2
                || echoed.ends_with(' ')
                || (echoed.contains(' ') && echoed.chars().count() >= 4);
            if reliable && is_likely_no_space_shell_prompt_text(prompt) {
                return Some(prompt);
            }
        }
    }
    if is_program_input_prompt_text(cursor_prefix) {
        return Some(cursor_prefix);
    }
    None
}

pub(super) fn can_use_inferred_prompt_text(prompt_text: &str, raw_is_at_prompt: bool) -> bool {
    if prompt_text.is_empty() {
        return false;
    }
    if raw_is_at_prompt {
        return true;
    }
    let Some(boundary) = find_prompt_boundary(prompt_text, None, None) else {
        return false;
    };
    prompt_text[boundary..].trim().is_empty()
        && !has_swallowed_command_after_prompt(prompt_text, boundary)
        && is_specific_shell_prompt_candidate(prompt_text, false)
}

pub(super) fn align_typed_input_from_cursor_prefix(
    raw: &PromptDetectionResult,
    cursor_prefix: &str,
    typed: &str,
) -> Option<AlignedPromptResult> {
    if cursor_prefix.is_empty() {
        return None;
    }
    if !raw.is_at_prompt && is_non_prompt_line(cursor_prefix) {
        return None;
    }
    let prompt_text = infer_prompt_text_before_typed_input(cursor_prefix, typed, !raw.is_at_prompt)?;
    if !can_use_inferred_prompt_text(prompt_text, raw.is_at_prompt) {
        return None;
    }
    let program_input = is_program_input_prompt_text(prompt_text);
    if program_input && raw.is_at_prompt {
        return None;
    }
    Some(AlignedPromptResult {
        prompt: PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: prompt_text.to_owned(),
            user_input: typed.to_owned(),
            cursor_offset: typed.chars().count(),
        },
        aligned_typed: (!program_input).then(|| typed.to_owned()),
        allow_external_providers: true,
    })
}

/// Unified prompt alignment entry point (`04e-105`, `#2813`/`#2814`).
pub fn get_aligned_prompt_from_lines(
    lines: &[PromptBufferLine],
    cursor_row: usize,
    cursor_col: usize,
    typed_buffer: &str,
    typed_reliable: bool,
    mac_shell_cwd: Option<&str>,
) -> AlignedPromptResult {
    let raw = detect_prompt_from_lines(lines, cursor_row, cursor_col, mac_shell_cwd);
    if !typed_reliable || typed_buffer.is_empty() {
        return AlignedPromptResult {
            prompt: raw,
            aligned_typed: None,
            allow_external_providers: true,
        };
    }

    if raw.is_at_prompt {
        if raw.user_input == typed_buffer {
            return AlignedPromptResult {
                prompt: raw,
                aligned_typed: Some(typed_buffer.to_owned()),
                allow_external_providers: true,
            };
        }
        if raw.user_input.len() > typed_buffer.len() && raw.user_input.ends_with(typed_buffer) {
            let reconciled = reconcile_prompt_with_typed_input(&raw, typed_buffer);
            if reconciled == raw {
                return AlignedPromptResult {
                    prompt: raw,
                    aligned_typed: None,
                    allow_external_providers: true,
                };
            }
            return AlignedPromptResult {
                prompt: reconciled,
                aligned_typed: Some(typed_buffer.to_owned()),
                allow_external_providers: true,
            };
        }
        if let Some(themed) = align_themed_decoration_with_partial_echo(&raw, typed_buffer) {
            return themed;
        }
        if can_use_reliable_prompt_prefix(&raw, typed_buffer) {
            return AlignedPromptResult {
                prompt: PromptDetectionResult {
                    user_input: typed_buffer.to_owned(),
                    cursor_offset: typed_buffer.chars().count(),
                    ..raw
                },
                aligned_typed: Some(typed_buffer.to_owned()),
                allow_external_providers: true,
            };
        }
        // Pre-echo: surface typed buffer on recognized prompts, but keep
        // aligned_typed = None and allow_external_providers = false (#2813/#2814).
        if raw.user_input.trim().is_empty()
            && (allows_short_prompt_echo(&raw.prompt_text) || is_themed_prompt_text(&raw.prompt_text))
        {
            return AlignedPromptResult {
                prompt: PromptDetectionResult {
                    user_input: typed_buffer.to_owned(),
                    cursor_offset: typed_buffer.chars().count(),
                    ..raw
                },
                aligned_typed: None,
                allow_external_providers: false,
            };
        }
    }

    if let Some(wrapped) = wrapped_cursor_prefix(lines, cursor_row, cursor_col) {
        if let Some(aligned) = align_typed_input_from_cursor_prefix(&raw, &wrapped, typed_buffer) {
            return aligned;
        }
    }
    if let Some(line) = lines.get(cursor_row) {
        let prefix = slice_string_by_cell_columns(&line.text, 0, Some(cursor_col));
        if let Some(aligned) = align_typed_input_from_cursor_prefix(&raw, &prefix, typed_buffer) {
            return aligned;
        }
    }

    AlignedPromptResult {
        prompt: raw,
        aligned_typed: None,
        allow_external_providers: true,
    }
}

/// Echo-lag-aware query input resolution (`04e-086`, `#2830`).
pub fn resolve_autocomplete_query_input(
    prompt: &PromptDetectionResult,
    typed_buffer: &str,
    typed_buffer_reliable: bool,
) -> Option<String> {
    if !prompt.is_at_prompt {
        return None;
    }
    if typed_buffer_reliable
        && (typed_buffer.starts_with(&prompt.user_input)
            || prompt.user_input.starts_with(typed_buffer))
    {
        return Some(typed_buffer.to_owned());
    }
    Some(prompt.user_input.clone())
}

pub fn is_windows_shell_line_input(os: &str, prompt_text: &str) -> bool {
    os.eq_ignore_ascii_case("windows") || WINDOWS_SHELL_PROMPT_LINE_RE.is_match(prompt_text)
}

pub fn compute_live_preview_write(
    current_line: &str,
    candidate: &str,
    os: &str,
    prompt_text: &str,
) -> String {
    if candidate == current_line {
        return String::new();
    }
    if let Some(delta) = candidate.strip_prefix(current_line) {
        return delta.to_owned();
    }
    if is_windows_shell_line_input(os, prompt_text) {
        // Electron sizes full-line rewrites by JS string length (UTF-16 units).
        // Snippet word erasure separately counts Unicode scalar values.
        let backspaces = "\x08".repeat(current_line.encode_utf16().count());
        format!("{backspaces}{candidate}")
    } else {
        format!("\x15{candidate}")
    }
}

/// Compute PTY rewrite payload when accepting a completion (`04e-089`).
pub fn compute_autocomplete_accept_write(
    prompt: &PromptDetectionResult,
    typed_buffer: &str,
    typed_buffer_reliable: bool,
    candidate: &str,
    os: &str,
    execute: bool,
    allow_line_replacement: bool,
) -> Option<String> {
    let current_line = resolve_autocomplete_query_input(prompt, typed_buffer, typed_buffer_reliable)?;
    if !candidate.starts_with(&current_line) && !allow_line_replacement {
        return None;
    }
    let body = compute_live_preview_write(&current_line, candidate, os, &prompt.prompt_text);
    if !execute {
        return Some(body);
    }
    Some(if body.is_empty() {
        "\r".to_owned()
    } else {
        format!("{body}\r")
    })
}

fn has_standard_shell_prompt_terminator(prompt_text: &str) -> bool {
    matches!(prompt_text.trim_end().chars().last(), Some('$' | '#' | '%' | '>'))
}

fn is_single_themed_prompt_terminator(prompt_text: &str) -> bool {
    let trimmed = prompt_text.trim();
    let mut chars = trimmed.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    if chars.next().is_some() {
        return false;
    }
    is_pua_char(ch) || matches!(ch, '❯' | '❮' | '→' | '➜' | '➤' | '⟩' | '»' | '›')
}

fn has_themed_prompt_decoration_in_input(prompt: &PromptDetectionResult) -> bool {
    let has_themed = is_themed_prompt_text(&prompt.prompt_text);
    if !has_themed {
        return false;
    }
    if has_standard_shell_prompt_terminator(&prompt.prompt_text) {
        return false;
    }
    let has_two_tokens = prompt.user_input.split_whitespace().count() >= 2;
    if is_single_themed_prompt_terminator(&prompt.prompt_text) {
        let first_token = prompt.user_input.split_whitespace().next().unwrap_or("");
        return (prompt.user_input.starts_with(' ') || is_prompt_path_decoration(first_token))
            && has_two_tokens;
    }
    has_two_tokens
}

/// Guard Enter history recording (`04e-090`).
pub fn get_command_to_record_on_enter(
    live_prompt: &PromptDetectionResult,
    aligned_typed: Option<&str>,
    typed_buffer: &str,
    typed_buffer_reliable: bool,
) -> Option<String> {
    if !live_prompt.is_at_prompt || is_program_input_prompt_text(&live_prompt.prompt_text) {
        return None;
    }
    if let Some(aligned) = aligned_typed.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(aligned.to_owned());
    }

    let reliable_typed = if typed_buffer_reliable {
        typed_buffer.trim()
    } else {
        ""
    };
    if !reliable_typed.is_empty()
        && reconcile_prompt_with_external_command(live_prompt, reliable_typed).is_some()
    {
        return Some(reliable_typed.to_owned());
    }

    let live_command = live_prompt.user_input.trim();
    if live_command.is_empty() && !reliable_typed.is_empty() {
        let full = format!("{}{}", live_prompt.prompt_text, reliable_typed);
        return (!is_non_prompt_line(&full)).then(|| reliable_typed.to_owned());
    }
    if live_command.is_empty() {
        return None;
    }
    if !typed_buffer_reliable && has_themed_prompt_decoration_in_input(live_prompt) {
        return None;
    }

    let may_include_decoration = typed_buffer_reliable
        && !reliable_typed.is_empty()
        && live_command != reliable_typed
        && live_command.ends_with(reliable_typed);
    if may_include_decoration {
        return None;
    }

    let may_be_lagging = typed_buffer_reliable
        && !reliable_typed.is_empty()
        && typed_buffer.len() > live_prompt.user_input.len()
        && typed_buffer.starts_with(&live_prompt.user_input);
    if may_be_lagging {
        return None;
    }

    if typed_buffer_reliable && has_themed_prompt_decoration_in_input(live_prompt) {
        return None;
    }

    Some(live_command.to_owned())
}

