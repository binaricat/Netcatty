//! Autocomplete input buffer tracker, synchronous popup reconciliation,
//! ghost-text cell-anchor alignment, pre-echo validation wait state, and
//! deterministic popup placement/clamping geometry.
//!
//! 1:1 Rust port of:
//! - `components/terminal/autocomplete/terminalAutocompleteInput.ts` (`04e-055`, `04e-056`, `04e-057`, `04e-060`, `04e-062`, `04e-063`)
//! - `components/terminal/autocomplete/useTerminalAutocomplete.ts` (`04e-143`, `04e-148`)
//! - `components/terminal/autocomplete/GhostTextAddon.ts` (`04e-047`)
//! - `components/terminal/autocomplete/terminalAutocompleteLayout.ts` (`04e-079`)

use crate::autocomplete::{shell_words_public, unquote_arg, Suggestion};
use crate::autocomplete_prompt::{
    get_command_to_record_on_enter, is_program_input_prompt_text, string_cell_width,
    AlignedPromptResult,
};
use regex::Regex;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Maximum duration to keep polling for shell echo validation before giving up
/// on silent prompts (`useTerminalAutocomplete.ts:90`, `04e-148`).
pub const ECHO_VALIDATION_MAX_WAIT_MS: u64 = 3_000;

static CTRL_W_ERASE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\S+\s*$").unwrap());

/// Viewport bounds used to clamp popup geometry (`terminalAutocompleteLayout.ts`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupClampViewport {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupPlacementInput {
    pub anchor_top: f32,
    pub anchor_bottom: f32,
    pub anchor_left: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub desired_height: f32,
    pub total_width: f32,
    pub max_height: f32,
    pub anchor_gap: f32,
    pub viewport_padding: f32,
    pub expand_upward_hint: bool,
    pub force_expand_upward: bool,
    pub clamp_viewport: Option<PopupClampViewport>,
    pub clamp_width: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupPlacement {
    pub render_upward: bool,
    pub top: f32,
    pub left: f32,
    pub max_height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupGeometry {
    pub left: f32,
    pub top: f32,
}

fn clamp_coord(value: f32, min: f32, max: f32) -> f32 {
    if !value.is_finite() {
        return min;
    }
    value.clamp(min, max.max(min))
}

/// Final post-render guardrail clamping measured popup bounds strictly inside
/// `clamp_viewport` (`terminalAutocompleteLayout.ts:250-265`).
pub fn clamp_autocomplete_popup_geometry(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    clamp_viewport: PopupClampViewport,
    viewport_padding: f32,
) -> PopupGeometry {
    let safe_w = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let safe_h = if height.is_finite() { height.max(0.0) } else { 0.0 };
    let min_left = clamp_viewport.left + viewport_padding;
    let min_top = clamp_viewport.top + viewport_padding;
    let max_left = clamp_viewport.left + clamp_viewport.width - viewport_padding - safe_w;
    let max_top = clamp_viewport.top + clamp_viewport.height - viewport_padding - safe_h;
    PopupGeometry {
        left: clamp_coord(left, min_left, max_left.max(min_left)),
        top: clamp_coord(top, min_top, max_top.max(min_top)),
    }
}

/// Deterministic popup placement matching `computeAutocompletePopupPlacement`
/// (`terminalAutocompleteLayout.ts:283-352`, `04e-079`).
pub fn compute_autocomplete_popup_placement(input: PopupPlacementInput) -> PopupPlacement {
    let bounds = input.clamp_viewport.unwrap_or(PopupClampViewport {
        left: 0.0,
        top: 0.0,
        width: input.viewport_width,
        height: input.viewport_height,
    });
    let bounds_right = bounds.left + bounds.width;
    let bounds_bottom = bounds.top + bounds.height;
    let horizontal_clamp_width = input.clamp_width.unwrap_or(input.total_width);

    let capped_desired_height = input.max_height.min(input.desired_height.max(0.0));
    let space_above =
        (input.anchor_top - bounds.top - input.viewport_padding - input.anchor_gap).max(0.0);
    let space_below =
        (bounds_bottom - input.anchor_bottom - input.viewport_padding - input.anchor_gap).max(0.0);
    let can_fully_render_above = space_above >= capped_desired_height;
    let can_fully_render_below = space_below >= capped_desired_height;

    let render_upward = if input.force_expand_upward && space_above > 0.0 {
        true
    } else if can_fully_render_below {
        false
    } else if can_fully_render_above {
        true
    } else if input.expand_upward_hint {
        space_above >= space_below.min(80.0)
    } else {
        space_above > space_below
    };

    let available_vertical = if render_upward {
        space_above
    } else {
        space_below
    };
    let available_viewport_height = (bounds.height - input.viewport_padding * 2.0).max(0.0);
    let effective_max_height = input
        .max_height
        .min(available_vertical)
        .min(available_viewport_height)
        .max(0.0);
    let content_height = effective_max_height.min(capped_desired_height);
    let unclamped_top = if render_upward {
        (bounds.top + input.viewport_padding)
            .max(input.anchor_top - input.anchor_gap - content_height)
    } else {
        (input.anchor_bottom + input.anchor_gap)
            .min(bounds_bottom - input.viewport_padding - content_height)
    };
    let min_top = bounds.top + input.viewport_padding;
    let max_top = (bounds_bottom - input.viewport_padding - content_height).max(min_top);
    let top = unclamped_top.clamp(min_top, max_top);

    let max_left = bounds_right - input.viewport_padding - horizontal_clamp_width.max(0.0);
    let left = (bounds.left + input.viewport_padding).max(input.anchor_left.min(max_left));

    PopupPlacement {
        render_upward,
        top,
        left,
        max_height: effective_max_height,
    }
}

fn is_subsequence(query: &str, target: &str) -> bool {
    let mut q_chars = query.chars();
    let Some(mut needle) = q_chars.next() else {
        return true;
    };
    for t in target.chars() {
        if t == needle {
            match q_chars.next() {
                Some(next) => needle = next,
                None => return true,
            }
        }
    }
    false
}

/// Synchronously filter visible popup suggestions on keystroke edits while
/// debounced refresh is pending (`reconcileAutocompletePopupState`, `04e-143`, `04e-062`).
///
/// - Removes all snippet rows pending refresh so stale snippets cannot be clicked.
/// - Discards incompatible history rows (prefix, single-token fuzzy subsequence
///   for `input.len() >= 2`, and `path-argument` command/arg prefix).
pub fn reconcile_autocomplete_suggestions(
    suggestions: &[Suggestion],
    input: Option<&str>,
) -> Vec<Suggestion> {
    let Some(input) = input else {
        return Vec::new();
    };
    if suggestions.is_empty() {
        return Vec::new();
    }
    let normalized_input = input.to_lowercase();
    let input_words = shell_words_public(input);
    let word_index = input_words.len().saturating_sub(1);
    let input_cmd = input_words.first().copied().unwrap_or("").to_lowercase();
    let input_cur = unquote_arg(input_words.last().copied().unwrap_or(""));
    let allow_fuzzy = input.encode_utf16().count() >= 2 && word_index == 0;

    suggestions
        .iter()
        .filter(|s| {
            if s.kind == "snippet" || s.snippet.is_some() {
                return false;
            }
            if s.kind != "history" {
                return true;
            }
            let text_lower = s.text.to_lowercase();
            if s.history_match == Some("path-argument") || s.detail == "path-argument" {
                let s_words = shell_words_public(&s.text);
                let s_cmd = s_words.first().copied().unwrap_or("").to_lowercase();
                let s_cur = unquote_arg(s_words.last().copied().unwrap_or(""));
                return s_cmd == input_cmd && s_cur.starts_with(&input_cur);
            }
            if text_lower.len() <= normalized_input.len() {
                return false;
            }
            text_lower.starts_with(&normalized_input)
                || (allow_fuzzy && is_subsequence(&normalized_input, &text_lower))
        })
        .cloned()
        .collect()
}

/// Whether an Enter keydown confirms the active autocomplete selection
/// (`terminalAutocompleteKeyEvent.ts:46-55`, `04e-074`).
/// Respects `shift_enter_newline_enabled`: `Shift+Enter` passes through unless disabled.
pub fn is_autocomplete_confirm_enter(
    key: &str,
    ctrl: bool,
    meta: bool,
    alt: bool,
    shift: bool,
    shift_enter_newline_enabled: bool,
) -> bool {
    (key == "enter" || key == "Enter")
        && !ctrl
        && !meta
        && !alt
        && (!shift || !shift_enter_newline_enabled)
}

/// Whether an in-flight completion query still matches the live prompt input
/// (`terminalAutocompletePrompt.ts:97-106`, `04e-150`). Keeps late path listings
/// alive while live-preview has temporarily rewritten the command line.
pub fn is_same_autocomplete_query(
    query_input: &str,
    current_input: Option<&str>,
    preview_active: bool,
    preview_baseline: &str,
) -> bool {
    let Some(current) = current_input else {
        return false;
    };
    if current == query_input {
        return true;
    }
    preview_active && preview_baseline == query_input
}

/// Ghost text update policy (`ghostSuggestionPolicy.ts:1-24`, `04e-152`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GhostSuggestionDecision {
    Keep,
    Show(String),
    Hide,
}

/// Prefer the active ghost suggestion while typed input remains a prefix of it
/// to prevent flicker across async refreshes (`ghostSuggestionPolicy.ts:12-24`, `04e-152`).
pub fn decide_ghost_suggestion(
    active_suggestion: Option<&str>,
    input: &str,
    next_suggestion: Option<&str>,
) -> GhostSuggestionDecision {
    if let Some(active) = active_suggestion {
        if active.starts_with(input) && active.len() > input.len() {
            return GhostSuggestionDecision::Keep;
        }
    }
    if let Some(next) = next_suggestion {
        if next.starts_with(input) && next.len() > input.len() {
            return GhostSuggestionDecision::Show(next.to_owned());
        }
    }
    GhostSuggestionDecision::Hide
}

/// Program read-prompts (`Email:`, `Username:`) offer snippets only; shell prompts
/// keep every suggestion source (`terminalAutocompletePrompt.ts:354-360`, `04e-152`).
pub fn limit_suggestions_for_prompt(
    prompt_text: &str,
    suggestions: Vec<Suggestion>,
) -> Vec<Suggestion> {
    if !is_program_input_prompt_text(prompt_text) {
        return suggestions;
    }
    suggestions
        .into_iter()
        .filter(|s| s.kind == "snippet" || s.snippet.is_some())
        .collect()
}

/// Synchronous ghost-text anchor tracker matching `GhostTextAddon.adjustToInput`
/// and `GhostTextAddon.applyKeystroke` (`04e-047`, `04e-063`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GhostTextTracker {
    pub full_suggestion: Option<String>,
    pub current_input: String,
    pub anchor_col: usize,
    pub anchor_row: usize,
    pub visible: bool,
}

impl GhostTextTracker {
    pub fn show(&mut self, current_input: &str, full_suggestion: &str, col: usize, row: usize) {
        if full_suggestion.starts_with(current_input) && full_suggestion.len() > current_input.len()
        {
            self.full_suggestion = Some(full_suggestion.to_owned());
            self.current_input = current_input.to_owned();
            self.anchor_col = col;
            self.anchor_row = row;
            self.visible = true;
        } else {
            self.hide();
        }
    }

    pub fn hide(&mut self) {
        self.full_suggestion = None;
        self.current_input.clear();
        self.visible = false;
    }

    pub fn ghost_tail(&self) -> Option<&str> {
        let full = self.full_suggestion.as_deref()?;
        full.strip_prefix(&self.current_input)
            .filter(|tail| !tail.is_empty())
    }

    /// Shift anchor column by cell-width delta across `cols` forward and backward,
    /// clamping top to row 0 and hiding on divergence or exhaustion (`04e-047`).
    pub fn adjust_to_input(&mut self, new_input: &str, cols: usize) {
        let Some(full) = self.full_suggestion.as_deref() else {
            return;
        };
        if !full.starts_with(new_input) || new_input.len() >= full.len() || new_input.is_empty() {
            self.hide();
            return;
        }
        let cols = cols.max(1);
        let old_w = string_cell_width(&self.current_input) as isize;
        let new_w = string_cell_width(new_input) as isize;
        let delta = new_w - old_w;
        let mut linear = self.anchor_row as isize * cols as isize + self.anchor_col as isize + delta;
        if linear < 0 {
            linear = 0;
        }
        self.anchor_row = (linear as usize) / cols;
        self.anchor_col = (linear as usize) % cols;
        self.current_input = new_input.to_owned();
    }

    /// Update ghost text when the outer typed buffer is unreliable (`#906`, `04e-063`).
    pub fn apply_keystroke(&mut self, data: &str, cols: usize) {
        if self.full_suggestion.is_none() {
            return;
        }
        if data.starts_with('\x1b') {
            return;
        }
        let mut next = self.current_input.clone();
        if data == "\x7f" || data == "\x08" {
            next.pop();
        } else if data == "\x17" {
            next = CTRL_W_ERASE_RE.replace(&next, "").into_owned();
        } else if data.chars().all(|c| (c as u32) >= 32) {
            next.push_str(data);
        } else {
            return;
        }
        self.adjust_to_input(&next, cols);
    }
}

/// Result of handling a terminal input chunk in `AutocompleteInputTracker`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutocompleteInputOutcome {
    pub recorded_command: Option<String>,
    pub clear_state: bool,
    pub sync_popup_input: Option<Option<String>>,
    pub schedule_fetch: bool,
}

/// Stateful per-terminal autocomplete input & pre-echo validation controller
/// (`04e-055`, `04e-056`, `04e-057`, `04e-060`, `04e-062`, `04e-063`, `04e-148`).
#[derive(Debug)]
pub struct AutocompleteInputTracker {
    pub typed_input_buffer: String,
    pub typed_buffer_reliable: bool,
    pub last_accepted_command: Option<String>,
    pub suppress_next_enter_record: bool,
    pub preview_baseline: String,
    pub preview_active: bool,
    pub ghost: GhostTextTracker,
    echo_validation_typed: Option<String>,
    echo_validation_started_at: Option<Instant>,
}

impl Default for AutocompleteInputTracker {
    fn default() -> Self {
        Self {
            typed_input_buffer: String::new(),
            typed_buffer_reliable: true,
            last_accepted_command: None,
            suppress_next_enter_record: false,
            preview_baseline: String::new(),
            preview_active: false,
            ghost: GhostTextTracker::default(),
            echo_validation_typed: None,
            echo_validation_started_at: None,
        }
    }
}

impl AutocompleteInputTracker {
    pub fn reset_echo_wait(&mut self) {
        self.echo_validation_typed = None;
        self.echo_validation_started_at = None;
    }

    /// Pre-echo validation wait check (`useTerminalAutocomplete.ts:907-931`, `04e-148`).
    /// Returns `true` if the caller should re-poll after `debounce_ms` within the
    /// `ECHO_VALIDATION_MAX_WAIT_MS` (3000ms) window.
    pub fn should_repoll_for_echo_validation(&mut self, now: Instant) -> bool {
        if self.typed_input_buffer.is_empty() {
            self.reset_echo_wait();
            return false;
        }
        let started_at = if self.echo_validation_typed.as_deref()
            == Some(self.typed_input_buffer.as_str())
        {
            self.echo_validation_started_at.unwrap_or(now)
        } else {
            now
        };
        let within_wait = now.saturating_duration_since(started_at)
            < Duration::from_millis(ECHO_VALIDATION_MAX_WAIT_MS);
        if within_wait {
            self.echo_validation_typed = Some(self.typed_input_buffer.clone());
            self.echo_validation_started_at = Some(started_at);
            true
        } else {
            self.reset_echo_wait();
            false
        }
    }

    /// Process a terminal keystroke/paste chunk per `handleTerminalAutocompleteInput`
    /// (`terminalAutocompleteInput.ts:28-278`).
    pub fn handle_input<F>(
        &mut self,
        data: &str,
        enabled: bool,
        show_popup: bool,
        show_ghost: bool,
        min_chars: usize,
        cols: usize,
        get_aligned_prompt: F,
    ) -> AutocompleteInputOutcome
    where
        F: FnOnce(&str, bool) -> AlignedPromptResult,
    {
        if !enabled {
            return AutocompleteInputOutcome::default();
        }

        // Enter (`04e-055`)
        if data == "\r" || data == "\n" {
            let mut recorded_command = None;
            if self.suppress_next_enter_record {
                self.suppress_next_enter_record = false;
            } else {
                if let Some(accepted) = self.last_accepted_command.take() {
                    recorded_command = Some(accepted);
                } else {
                    let aligned =
                        get_aligned_prompt(&self.typed_input_buffer, self.typed_buffer_reliable);
                    recorded_command = get_command_to_record_on_enter(
                        &aligned.prompt,
                        aligned.aligned_typed.as_deref(),
                        &self.typed_input_buffer,
                        self.typed_buffer_reliable,
                    );
                }
            }
            self.typed_input_buffer.clear();
            self.typed_buffer_reliable = true;
            self.preview_active = false;
            self.ghost.hide();
            self.reset_echo_wait();
            return AutocompleteInputOutcome {
                recorded_command,
                clear_state: true,
                sync_popup_input: Some(None),
                schedule_fetch: false,
            };
        }

        // Ctrl+C / Ctrl+U (`04e-056`)
        if data == "\x03" || data == "\x15" {
            self.typed_input_buffer.clear();
            self.typed_buffer_reliable = true;
            self.last_accepted_command = None;
            self.preview_active = false;
            self.ghost.hide();
            self.reset_echo_wait();
            return AutocompleteInputOutcome {
                recorded_command: None,
                clear_state: true,
                sync_popup_input: Some(None),
                schedule_fetch: false,
            };
        }

        // Backspace / DEL / Ctrl+W / Bracketed Paste / Esc / Normal chars (`04e-057`, `04e-060`)
        if data == "\x7f" || data == "\x08" {
            self.typed_input_buffer.pop();
        } else if data == "\x17" {
            self.typed_input_buffer = CTRL_W_ERASE_RE
                .replace(&self.typed_input_buffer, "")
                .into_owned();
        } else if let Some(after_open) = data.strip_prefix("\x1b[200~") {
            let content = after_open
                .split("\x1b[201~")
                .next()
                .unwrap_or(after_open);
            self.typed_input_buffer.push_str(content);
            self.last_accepted_command = None;
            self.ghost.hide();
            return AutocompleteInputOutcome {
                recorded_command: None,
                clear_state: true,
                sync_popup_input: Some(None),
                schedule_fetch: false,
            };
        } else if data.starts_with('\x1b') && data != "\x1b" {
            self.typed_input_buffer.clear();
            self.typed_buffer_reliable = false;
            self.last_accepted_command = None;
            self.ghost.hide();
            return AutocompleteInputOutcome {
                recorded_command: None,
                clear_state: true,
                sync_popup_input: Some(None),
                schedule_fetch: false,
            };
        } else if data.chars().count() == 1 && data.chars().next().is_some_and(|c| (c as u32) < 32)
        {
            self.typed_input_buffer.clear();
            self.typed_buffer_reliable = false;
            self.last_accepted_command = None;
            self.ghost.hide();
            return AutocompleteInputOutcome {
                recorded_command: None,
                clear_state: true,
                sync_popup_input: Some(None),
                schedule_fetch: false,
            };
        } else if data.chars().count() == 1 {
            self.typed_input_buffer.push_str(data);
        } else if !data.starts_with('\x1b') {
            if let Some(nl_idx) = data.rfind(['\r', '\n']) {
                self.typed_input_buffer = data[nl_idx + 1..].to_owned();
                self.typed_buffer_reliable = true;
                self.last_accepted_command = None;
                self.ghost.hide();
                return AutocompleteInputOutcome {
                    recorded_command: None,
                    clear_state: true,
                    sync_popup_input: Some(None),
                    schedule_fetch: false,
                };
            }
            self.typed_input_buffer.push_str(data);
        }

        self.last_accepted_command = None;
        self.preview_active = false;
        if self.typed_buffer_reliable {
            self.preview_baseline.clone_from(&self.typed_input_buffer);
        }

        // Synchronous popup reconciliation (`04e-062`)
        let sync_popup_input = if show_popup {
            if self.typed_buffer_reliable && self.typed_input_buffer.encode_utf16().count() >= min_chars {
                Some(Some(self.typed_input_buffer.clone()))
            } else {
                Some(None)
            }
        } else {
            None
        };

        // Synchronous ghost alignment (`04e-063`)
        if show_ghost {
            if self.typed_buffer_reliable {
                let buf = self.typed_input_buffer.clone();
                self.ghost.adjust_to_input(&buf, cols);
            } else {
                self.ghost.apply_keystroke(data, cols);
            }
        }

        AutocompleteInputOutcome {
            recorded_command: None,
            clear_state: false,
            sync_popup_input,
            schedule_fetch: true,
        }
    }
}

/// Official popup width constants (`AutocompletePopup.tsx` `04e-026`).
pub const AUTOCOMPLETE_MAIN_LIST_MAX_WIDTH: f32 = 400.0;
pub const AUTOCOMPLETE_SUBDIR_PANEL_MAX_WIDTH: f32 = 240.0;
pub const AUTOCOMPLETE_SUBDIR_PANEL_MIN_WIDTH: f32 = 150.0;
pub const AUTOCOMPLETE_DETAIL_PANEL_MAX_WIDTH: f32 = 280.0;
pub const AUTOCOMPLETE_FLEX_GAP: f32 = 4.0;
pub const AUTOCOMPLETE_VIEWPORT_PADDING: f32 = 8.0;
pub const AUTOCOMPLETE_ANCHOR_GAP: f32 = 8.0;
pub const AUTOCOMPLETE_MAX_HEIGHT: f32 = 240.0;
pub const AUTOCOMPLETE_DETAIL_PANEL_HEIGHT: f32 = 96.0;

#[derive(Debug, Clone, PartialEq)]
pub struct AutocompletePopupBudget {
    pub available_width: f32,
    pub main_min: f32,
    pub main_width: f32,
    pub folder_widths: Vec<f32>,
    pub detail_width: f32,
    pub detail_height: f32,
    /// Unshrunk assembly width used to clamp the anchor (`totalWidth`).
    pub reserved_width: f32,
    /// Clamp width excludes the detail reserve (`clampWidth`).
    pub clamp_width: f32,
}

/// Responsive width and detail-height budget for the completion assembly.
/// Narrow panes shrink the main list and detail panel together, with the
/// detail panel allowed to reach zero while the main list keeps its minimum.
pub fn autocomplete_popup_budget(
    viewport_width: f32,
    subdir_count: usize,
    may_show_detail: bool,
    effective_max_height: f32,
) -> AutocompletePopupBudget {
    let available_width =
        (viewport_width - AUTOCOMPLETE_VIEWPORT_PADDING * 2.0).max(0.0);
    let main_min = 180.0_f32
        .min(if may_show_detail {
            available_width / 2.0
        } else {
            available_width
        })
        .max(0.0);
    let folder_count = subdir_count;
    let gap_count = folder_count + usize::from(may_show_detail);
    let gaps = gap_count as f32 * AUTOCOMPLETE_FLEX_GAP;
    let mut panels = Vec::with_capacity(1 + folder_count + usize::from(may_show_detail));
    panels.push((AUTOCOMPLETE_MAIN_LIST_MAX_WIDTH, main_min));
    for _ in 0..folder_count {
        panels.push((
            AUTOCOMPLETE_SUBDIR_PANEL_MAX_WIDTH,
            AUTOCOMPLETE_SUBDIR_PANEL_MIN_WIDTH.min(available_width),
        ));
    }
    if may_show_detail {
        panels.push((AUTOCOMPLETE_DETAIL_PANEL_MAX_WIDTH, 0.0));
    }
    let content_budget = (available_width - gaps).max(0.0);
    shrink_popup_panels(&mut panels, content_budget);
    let main_width = panels.first().map(|panel| panel.0).unwrap_or(0.0);
    let folder_widths = panels
        .iter()
        .skip(1)
        .take(folder_count)
        .map(|panel| panel.0)
        .collect();
    let detail_width = if may_show_detail {
        panels.last().map(|panel| panel.0).unwrap_or(0.0)
    } else {
        0.0
    };
    let reserved_width = AUTOCOMPLETE_MAIN_LIST_MAX_WIDTH
        + folder_count as f32 * (AUTOCOMPLETE_FLEX_GAP + AUTOCOMPLETE_SUBDIR_PANEL_MAX_WIDTH)
        + if may_show_detail {
            AUTOCOMPLETE_FLEX_GAP + AUTOCOMPLETE_DETAIL_PANEL_MAX_WIDTH
        } else {
            0.0
        };
    AutocompletePopupBudget {
        available_width,
        main_min,
        main_width,
        folder_widths,
        detail_width,
        detail_height: AUTOCOMPLETE_DETAIL_PANEL_HEIGHT
            .min(effective_max_height.max(0.0))
            .max(0.0),
        reserved_width,
        clamp_width: AUTOCOMPLETE_MAIN_LIST_MAX_WIDTH
            + folder_count as f32 * (AUTOCOMPLETE_FLEX_GAP + AUTOCOMPLETE_SUBDIR_PANEL_MAX_WIDTH),
    }
}

fn shrink_popup_panels(panels: &mut [(f32, f32)], available: f32) {
    for _ in 0..8 {
        let total: f32 = panels.iter().map(|panel| panel.0).sum();
        if total <= available + 0.05 {
            return;
        }
        let overflow = total - available;
        let flexible: f32 = panels
            .iter()
            .filter(|panel| panel.0 > panel.1 + 0.05)
            .map(|panel| panel.0)
            .sum();
        if flexible <= 0.05 {
            return;
        }
        let mut consumed = 0.0;
        for panel in panels.iter_mut() {
            if panel.0 <= panel.1 + 0.05 {
                continue;
            }
            let next = (panel.0 - overflow * (panel.0 / flexible)).max(panel.1);
            consumed += panel.0 - next;
            panel.0 = next;
        }
        if consumed < 0.05 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autocomplete_prompt::PromptDetectionResult;

    fn suggestion(text: &str, kind: &'static str, detail: &str) -> Suggestion {
        Suggestion {
            text: text.into(),
            label: text.into(),
            detail: detail.into(),
            kind,
            score: 1000.0,
            snippet: (kind == "snippet").then(|| "snip-1".into()),
            frequency: 1,
            history_match: (detail == "path-argument").then_some("path-argument"),
        }
    }

    #[test]
    fn popup_placement_handles_downward_upward_force_and_viewport_clamping() {
        // Fits below
        let below = compute_autocomplete_popup_placement(PopupPlacementInput {
            anchor_top: 100.0,
            anchor_bottom: 118.0,
            anchor_left: 50.0,
            viewport_width: 800.0,
            viewport_height: 600.0,
            desired_height: 200.0,
            total_width: 300.0,
            max_height: 240.0,
            anchor_gap: 8.0,
            viewport_padding: 8.0,
            expand_upward_hint: false,
            force_expand_upward: false,
            clamp_viewport: None,
            clamp_width: None,
        });
        assert!(!below.render_upward);
        assert_eq!(below.top, 126.0);
        assert_eq!(below.left, 50.0);

        // Overflows below -> flips upward
        let above = compute_autocomplete_popup_placement(PopupPlacementInput {
            anchor_top: 520.0,
            anchor_bottom: 538.0,
            anchor_left: 650.0,
            viewport_width: 800.0,
            viewport_height: 600.0,
            desired_height: 200.0,
            total_width: 300.0,
            max_height: 240.0,
            anchor_gap: 8.0,
            viewport_padding: 8.0,
            expand_upward_hint: false,
            force_expand_upward: false,
            clamp_viewport: None,
            clamp_width: None,
        });
        assert!(above.render_upward);
        assert_eq!(above.top, 312.0);
        assert_eq!(above.left, 492.0);

        // Force expand upward (#3061)
        let forced = compute_autocomplete_popup_placement(PopupPlacementInput {
            anchor_top: 200.0,
            anchor_bottom: 218.0,
            anchor_left: 40.0,
            viewport_width: 800.0,
            viewport_height: 600.0,
            desired_height: 150.0,
            total_width: 280.0,
            max_height: 240.0,
            anchor_gap: 8.0,
            viewport_padding: 8.0,
            expand_upward_hint: false,
            force_expand_upward: true,
            clamp_viewport: None,
            clamp_width: None,
        });
        assert!(forced.render_upward);
    }

    #[test]
    fn reconcile_suggestions_discards_stale_history_and_snippets_synchronously() {
        let rows = vec![
            suggestion("git status", "history", ""),
            suggestion("docker ps", "history", ""),
            suggestion("deploy prod", "snippet", ""),
            suggestion("cd /usr/local", "history", "path-argument"),
            suggestion("git commit", "subcommand", ""),
        ];
        let kept = reconcile_autocomplete_suggestions(&rows, Some("git "));
        assert!(kept.iter().any(|s| s.text == "git status"));
        assert!(kept.iter().any(|s| s.text == "git commit"));
        assert!(!kept.iter().any(|s| s.text == "docker ps"));
        assert!(!kept.iter().any(|s| s.kind == "snippet"));

        // Fuzzy single-token subsequence >= 2 chars
        let fuzzy = reconcile_autocomplete_suggestions(&rows, Some("gst"));
        assert!(fuzzy.iter().any(|s| s.text == "git status"));

        // Path-argument history match
        let path_kept = reconcile_autocomplete_suggestions(&rows, Some("cd /usr/"));
        assert!(path_kept.iter().any(|s| s.text == "cd /usr/local"));

        // None clears all
        assert!(reconcile_autocomplete_suggestions(&rows, None).is_empty());
    }

    #[test]
    fn non_fetch_inputs_clear_completions_and_edits_schedule_fetch_again() {
        for data in [
            "\x1b[A",
            "\x1b[B",
            "\x1bOA",
            "\x1bOB",
            "\x10",
            "\x0e",
            "\x12",
            "\r",
            "\n",
            "\x03",
            "\x15",
            "\x1b[200~git status\x1b[201~",
            "echo one\nnext",
        ] {
            for edit in [" -s", "\x7f", "\x08", "\x17"] {
                let mut tracker = AutocompleteInputTracker::default();
                let prompt = |_: &str, _: bool| AlignedPromptResult {
                    prompt: PromptDetectionResult {
                        is_at_prompt: true,
                        prompt_text: "$ ".into(),
                        user_input: String::new(),
                        cursor_offset: 0,
                    },
                    aligned_typed: None,
                    allow_external_providers: true,
                };
                let outcome = tracker.handle_input(data, true, true, true, 1, 80, prompt);
                assert!(outcome.clear_state, "{data:?}");
                assert!(!outcome.schedule_fetch, "{data:?}");
                assert_eq!(outcome.sync_popup_input, Some(None));
                let outcome = tracker.handle_input(edit, true, true, true, 1, 80, prompt);
                assert!(outcome.schedule_fetch, "{data:?} followed by {edit:?}");
            }
        }
    }

    #[test]
    fn input_tracker_handles_enter_ctrl_editing_ghost_and_pre_echo_wait() {
        let mut tracker = AutocompleteInputTracker::default();
        let prompt_ok = |buf: &str, _rel: bool| AlignedPromptResult {
            prompt: PromptDetectionResult {
                is_at_prompt: true,
                prompt_text: "$ ".into(),
                user_input: buf.to_owned(),
                cursor_offset: buf.chars().count(),
            },
            aligned_typed: Some(buf.to_owned()),
            allow_external_providers: true,
        };

        // Typing & Backspace & Ctrl+W (04e-057, 04e-062, 04e-063)
        tracker.ghost.show("g", "git status", 3, 0);
        for ch in ["g", "i", "t", " ", "s"] {
            tracker.handle_input(ch, true, true, true, 1, 80, prompt_ok);
        }
        assert_eq!(tracker.typed_input_buffer, "git s");
        assert_eq!(tracker.ghost.ghost_tail(), Some("tatus"));
        assert_eq!(tracker.ghost.anchor_col, 7);

        // Backspace walks anchor back (04e-047)
        tracker.handle_input("\x7f", true, true, true, 1, 80, prompt_ok);
        assert_eq!(tracker.typed_input_buffer, "git ");
        assert_eq!(tracker.ghost.anchor_col, 6);

        // Ctrl+W erases word
        tracker.handle_input("\x17", true, true, true, 1, 80, prompt_ok);
        assert_eq!(tracker.typed_input_buffer, "");

        // Escape sequence marks buffer unreliable (04e-060)
        tracker.handle_input("\x1b[A", true, true, true, 1, 80, prompt_ok);
        assert!(!tracker.typed_buffer_reliable);

        // Ctrl+C restores reliable empty buffer (04e-056)
        tracker.handle_input("\x03", true, true, true, 1, 80, prompt_ok);
        assert!(tracker.typed_buffer_reliable);
        assert!(tracker.typed_input_buffer.is_empty());

        // Enter records aligned command (04e-055)
        for ch in ["l", "s"] {
            tracker.handle_input(ch, true, true, false, 1, 80, prompt_ok);
        }
        let enter = tracker.handle_input("\r", true, true, false, 1, 80, prompt_ok);
        assert_eq!(enter.recorded_command.as_deref(), Some("ls"));
        assert!(enter.clear_state);

        // Pre-echo validation wait window up to 3000ms (04e-148)
        tracker.typed_input_buffer = "git".into();
        let t0 = Instant::now();
        assert!(tracker.should_repoll_for_echo_validation(t0));
        assert!(tracker.should_repoll_for_echo_validation(t0 + Duration::from_millis(1500)));
        assert!(!tracker.should_repoll_for_echo_validation(t0 + Duration::from_millis(3001)));
    }

    #[test]
    fn confirm_enter_same_query_ghost_policy_and_prompt_limiting_match_spec() {
        // 04e-074: is_autocomplete_confirm_enter respects shift_enter_newline_enabled
        assert!(is_autocomplete_confirm_enter("enter", false, false, false, false, true));
        assert!(!is_autocomplete_confirm_enter("enter", false, false, false, true, true));
        assert!(is_autocomplete_confirm_enter("enter", false, false, false, true, false));
        assert!(!is_autocomplete_confirm_enter("enter", true, false, false, false, false));

        // 04e-150: is_same_autocomplete_query handles normal & live-preview active cases
        assert!(is_same_autocomplete_query("git st", Some("git st"), false, "git st"));
        assert!(!is_same_autocomplete_query("git st", Some("git sta"), false, "git st"));
        assert!(is_same_autocomplete_query("git st", Some("git status"), true, "git st"));
        assert!(!is_same_autocomplete_query("git st", None, true, "git st"));

        // 04e-152: decide_ghost_suggestion + limit_suggestions_for_prompt
        assert_eq!(
            decide_ghost_suggestion(Some("git status"), "git s", Some("git stash")),
            GhostSuggestionDecision::Keep
        );
        assert_eq!(
            decide_ghost_suggestion(Some("git status"), "git c", Some("git commit")),
            GhostSuggestionDecision::Show("git commit".into())
        );
        assert_eq!(
            decide_ghost_suggestion(Some("git status"), "git z", Some("git commit")),
            GhostSuggestionDecision::Hide
        );

        let mixed = vec![
            suggestion("alice@example.com", "snippet", "email"),
            suggestion("alias", "command", ""),
            suggestion("awk", "history", ""),
        ];
        let on_shell = limit_suggestions_for_prompt("alice@host:~$ ", mixed.clone());
        assert_eq!(on_shell.len(), 3);
        let on_email = limit_suggestions_for_prompt("Email: ", mixed);
        assert_eq!(on_email.len(), 1);
        assert_eq!(on_email[0].kind, "snippet");
    }

    #[test]
    fn popup_budget_reserves_detail_space_and_shrinks_narrow_panes() {
        let wide = autocomplete_popup_budget(1200.0, 1, true, 240.0);
        assert_eq!(wide.available_width, 1184.0);
        assert_eq!(wide.main_width, 400.0);
        assert_eq!(wide.folder_widths, vec![240.0]);
        assert_eq!(wide.detail_width, 280.0);
        assert_eq!(wide.detail_height, 96.0);
        assert_eq!(wide.reserved_width, 400.0 + 244.0 + 284.0);
        assert_eq!(wide.clamp_width, 400.0 + 244.0);
        assert_eq!(wide.main_min, 180.0);

        let narrow = autocomplete_popup_budget(200.0, 0, true, 80.0);
        assert_eq!(narrow.available_width, 184.0);
        assert!((narrow.main_min - 92.0).abs() < 0.1);
        assert!(narrow.main_width + AUTOCOMPLETE_FLEX_GAP + narrow.detail_width <= narrow.available_width + 0.2);
        assert!(narrow.main_width + 0.05 >= narrow.main_min);
        assert!(narrow.detail_width < AUTOCOMPLETE_DETAIL_PANEL_MAX_WIDTH);
        assert_eq!(narrow.detail_height, 80.0);
        assert_eq!(narrow.reserved_width, 400.0 + 284.0);

        let list_only = autocomplete_popup_budget(300.0, 0, false, 240.0);
        assert_eq!(list_only.detail_width, 0.0);
        assert_eq!(list_only.detail_height, 96.0_f32.min(240.0));
        assert!(list_only.main_width <= AUTOCOMPLETE_MAIN_LIST_MAX_WIDTH);
        assert!(list_only.main_width <= list_only.available_width + 0.1);
    }
}
