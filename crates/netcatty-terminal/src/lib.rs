//! GPU-accelerated GPUI terminal emulator, 198 official themes, IME/keyboard encoder,
//! pane chrome, and recursive split workspace for Netcatty GPUI.

pub mod connection_clock;
pub use netcatty_domain::terminal_encoding;
pub mod autocomplete;
pub mod autocomplete_prompt;
pub mod autocomplete_runtime;
pub mod broadcast_policy;
pub mod command_injection;
pub mod compose_context;
pub mod compose_height;
pub mod compose_snippets;
pub mod backend;
pub mod chrome;
pub mod element;
pub mod distro_avatar;
pub mod engine;
mod file_path;
pub mod inline_rename;
pub mod input;
pub mod interrupt_parsing;
pub mod keyboard_focus;
pub mod plugin_providers;
pub mod prompt_security;
pub mod session_title;
pub mod themes;
pub mod view;
pub mod workspace;

pub use inline_rename::{
    SessionInlineRenameInput, SessionInlineRenameOutcome, SessionInlineRenameState,
    SessionInlineRenameTokens,
};

pub use backend::{
    BroadcastBus, BroadcastScope, ChainProgress, ChannelTerminalSink, FidoPromptKind,
    FidoRecoveryReason, HostKeyDecision, RecordingByteSink, ServerStats, SessionStatus,
    TerminalAuthIdentityOption, TerminalAuthKeyOption, TerminalAuthMethod, TerminalByteEvent,
    TerminalByteSink, TerminalByteStream, TerminalConnectionProgress, TerminalConnectionStage,
    TerminalOutboundCommand, TerminalPrompt,
};
pub use chrome::{
    connection_stepper_segment_widths, connection_stepper_segment_widths_from_progress,
    format_connection_address_line, format_git_changes_chip_label, lookup_terminal_distro,
    render_compose_bar, render_compose_popover, render_connection_dialog,
    render_keyword_highlight_popover, render_osc52_read_prompt_modal, render_osc7_setup_modal,
    render_osc7337_confirm_modal, render_osc8_link_confirm_modal, render_script_recording_indicator,
    render_selection_ai_overlay, render_ssh_companion_desktop_actions,
    render_terminal_context_menu, render_terminal_distro_avatar, render_toolbar_overflow_popover,
    render_topbar_context_menu, resolve_chain_progress_address_line, resolve_host_info_bar_labels,
    resolve_toolbar_encoding_label, should_show_inline_server_stats, toolbar_encoding_options,
    toolbar_is_item_available, toolbar_is_item_disabled, toolbar_item_available_for_host,
    toolbar_item_icon, toolbar_item_label, toolbar_supports_encoding,
    visible_companion_desktop_protocols, AuthDialogUiProps, CompanionDesktopActionsProps,
    CompanionDesktopProtocol, ComposePopoverKind, OverflowSubmenuKind, ScriptRecordingBarAction,
    ScriptRecordingBarState, ServerStatsHoverCard, SubmittedLineRecorder, TerminalChromeAction,
    TerminalDistroSpec, TerminalToolbarItem, TerminalToolbarLayout, DISCONNECTED_NOTICE_HEIGHT,
    HIGHLIGHT_COLOR_SWATCHES, OSC7_SETUP_TARGETS, SERVER_STATS_HIDE_WIDTH,
    TERMINAL_COMPACT_PILL_HEIGHT, TERMINAL_DISTRO_SPECS, TERMINAL_TOOLBAR_ENCODING_CHOICES,
    TERMINAL_TOPBAR_HEIGHT,
};
pub use element::{TerminalElement, TerminalLayoutMetrics, MAX_SHAPED_RUN_CELLS};
pub use engine::{
    Osc7337Decision, Osc7337ExternalEditorRequest,
    advance_indeterminate_connection_progress, advance_monotonic_connection_progress,
    append_compose_bar_history, build_snippet_id_key, builtin_compose_bar_snippets,
    can_navigate_compose_bar_history, cap_connection_progress_logs, clamp_compose_bar_height,
    compile_highlight_rules, default_keyword_highlight_rules, directory_display_name,
    fido_can_submit, fido_has_pin_and_touch, fido_is_error_prompt, filter_compose_bar_snippets,
    filter_directories, first_password_prompt_index, format_directory_chip_label,
    get_connection_timeout_ms, has_connection_passed_tcp_dial, is_a_password_prompt,
    is_terminal_scrollback_saturated, keyboard_interactive_field_label,
    keyboard_interactive_guidance, match_keyword_highlights_on_row,
    navigate_compose_bar_history, notify_terminal_search_term_change, parse_osc7_cwd,
    resolve_auth_prompt_dismiss, resolve_auth_prompt_submit,
    resolve_compose_bar_default_seed_ids, resolve_hop_connection_progress,
    resolve_host_ssh_connection_timeouts, resolve_osc_notification_presentation,
    sanitize_osc_notification_text, should_collect_terminal_server_stats,
    should_reset_on_shared_search_close,
    should_run_connection_timeout, should_show_connection_dialog,
    should_show_osc_desktop_notification, totp_fill_placement, validate_and_build_keyword_rule,
    visible_totp_fill_placements, ClipboardLoadRequest, CompiledHighlightRule,
    ComposeBarHistoryDirection, ComposeBarHistoryNavResult, ComposeDirectoryEntry, ComposeSnippet,
    ComposeState, ConnectionLogBuffer, CursorShape, DetectedUrl, HighlightSpan,
    HostInfoBarTitleMode, KeywordHighlightRule, LinkModifier, MultiLineRunMode, Osc52Policy,
    Osc52ReadPrompt, OscNotification, OscNotificationLimiter, OscNotificationMode, SearchMatch,
    SearchState, TermDimensions, TerminalConfig, TerminalEngine, TerminalOutputPressureMode,
    TerminalOutputPressureSnapshot, TerminalOutputPressureState, TerminalRenderSnapshot,
    TerminalSessionEntity, TerminalSideEvent, TotpFillPlacement, COMPOSE_BAR_DEFAULT_HEIGHT,
    COMPOSE_BAR_DEFAULT_SEED_COUNT, COMPOSE_BAR_HISTORY_MAX, COMPOSE_BAR_MAX_HEIGHT,
    COMPOSE_BAR_MIN_HEIGHT, CONNECTION_PROGRESS_CAP, CONNECTION_PROGRESS_START,
    DEFAULT_SSH_AUTH_READY_TIMEOUT_SECONDS, DEFAULT_SSH_TCP_CONNECT_TIMEOUT_SECONDS,
    LARGE_OUTPUT_QUIET_MS, LARGE_OUTPUT_RATE_BYTES, LARGE_OUTPUT_RATE_WINDOW_MS,
    MAX_CONNECTION_PROGRESS_LOGS, MAX_SSH_CONNECTION_TIMEOUT_SECONDS,
    SATURATED_SCROLLBACK_BULK_MIN_BYTES, SSH_AUTH_READY_TIMEOUT_MS, SSH_TCP_CONNECT_TIMEOUT_MS,
    TERMINAL_LONG_LINE_PRESSURE_BYTES, TIMESTAMP_SKIP_RATE_BYTES,
};
pub use autocomplete::{
    clamp_path_listing_limit, merge_plugin_completions, normalize_path_token_for_lookup,
    normalize_posix_like_path, resolve_path_components, PluginCompletionProvider,
    ResolvedPathComponents, Suggestion,
};
pub use autocomplete_prompt::{
    compute_autocomplete_accept_write, compute_live_preview_write, detect_prompt_from_lines,
    find_prompt_boundary, find_windows_path_prompt_boundary, get_aligned_prompt_from_lines,
    get_command_to_record_on_enter, is_non_prompt_line, is_program_input_prompt_text,
    is_windows_shell_line_input, reconcile_prompt_with_external_command,
    reconcile_prompt_with_typed_input, resolve_autocomplete_query_input,
    slice_string_by_cell_columns, string_cell_width, AlignedPromptResult, PromptBufferLine,
    PromptDetectionResult, COMMON_SHELL_COMMANDS, PROMPT_CHARS,
};
pub use autocomplete_runtime::{
    clamp_autocomplete_popup_geometry, compute_autocomplete_popup_placement,
    decide_ghost_suggestion, is_autocomplete_confirm_enter, is_same_autocomplete_query,
    limit_suggestions_for_prompt, reconcile_autocomplete_suggestions, AutocompleteInputOutcome,
    AutocompleteInputTracker, GhostSuggestionDecision, GhostTextTracker, PopupClampViewport,
    PopupGeometry, PopupPlacement, PopupPlacementInput, ECHO_VALIDATION_MAX_WAIT_MS,
};
pub use broadcast_policy::{
    build_terminal_command_payload, can_broadcast_terminal_keystroke,
    compose_send_target_after_toolbar_toggle, flip_compose_send_target,
    is_kitty_broadcast_sensitive_suppressed, is_terminal_sensitive_input_active,
    register_terminal_sensitive_input_reader, resolve_terminal_broadcast_target_ids,
    should_broadcast_during_sensitive_prompt, should_delay_auto_run_snippet_input,
    BroadcastSensitivePromptInput, BroadcastSessionMeta, CommandPayloadOptions, ComposeSendTarget,
    KeystrokeBroadcastGateInput, PreparedCommandPayload, SensitiveInputReaderGuard,
    AUTO_RUN_SNIPPET_LINE_DELAY_MS,
};
pub use command_injection::{
    is_idle_shell_ready_for_command_injection, is_shell_prompt_ready_for_insertion,
    ShellPromptReadiness,
};
pub use input::{
    encode_keystroke, encode_mouse_event, get_multiline_paste_info,
    is_mac_command_period_interrupt_chord, normalize_multiline_paste_confirm_min_lines,
    normalize_multiline_paste_text, prepare_paste, should_confirm_multiline_paste,
    strip_zero_width, EncodedKeyAction, ImeState, KeyEncodingMode, MultilinePasteInfo,
    PasteOutcome, TermMouseButton, MULTILINE_PASTE_CONFIRM_MIN_LINES_DEFAULT,
    MULTILINE_PASTE_CONFIRM_MIN_LINES_MAX, MULTILINE_PASTE_CONFIRM_MIN_LINES_MIN,
};
pub use interrupt_parsing::{
    consume_trailing_csi_completion, extract_drain_hold, extract_terminal_state_restore_controls,
    finalize_accepted_text_after_pending_display_control, get_last_visible_line,
    get_prompt_candidate_suffix, get_trailing_display_control_prefix,
    get_trailing_password_prompt_prefix, has_trailing_password_keyword_prefix,
    is_complete_password_prompt, is_password_prefix_pending, is_probable_password_prompt_prefix,
    is_standalone_holdable_control_prefix, resolve_held_password_prefix,
    should_arm_terminal_interrupt_display_gate_for_protocol, strip_ansi,
    strip_leading_preserved_overlap, ConsumedCsiCompletion, ExtractedRestoreControls,
    FinalizedAcceptedText, InterruptDisplayGate, ResolvedHeldPasswordPrefix,
};
pub use keyboard_focus::{should_claim_terminal_keyboard_focus, TerminalFocusRegion};
pub use prompt_security::{
    append_terminal_prompt_security_tail, append_terminal_prompt_security_tail_with_limit,
    extract_terminal_prompt_hostname, fold_terminal_prompt_security_output,
    is_bash_ps2_continuation_line, is_confirmed_terminal_shell_prompt, is_jump_server_menu_line,
    is_jump_server_menu_prompt, is_sensitive_terminal_challenge,
    is_untrusted_terminal_input_prompt, should_block_autocomplete_for_sensitive_prompt,
    should_use_plugin_completion_provider_for_session,
    should_use_plugin_terminal_completion_provider, split_terminal_logical_lines,
    strip_terminal_control_sequences, ConfirmedPromptOptions, PromptSecurityFoldState,
    SensitiveLatchSource, UntrustedPromptOptions, MAX_PROMPT_SECURITY_TAIL_CHARS,
};
pub use themes::{
    all_themes, default_dark_theme, default_light_theme, follow_app_terminal_theme,
    get_terminal_theme_for_ui_theme, is_follow_app_terminal_theme_id,
    is_ui_match_terminal_theme_id, parse_hex_hsla, resolve_ansi_color, resolve_terminal_theme,
    theme_by_id, user_visible_themes, GlobalTerminalAppearance, ResolvedTerminalVisual,
    TerminalChromeColors, TerminalPalette, TerminalSurfaceColors, TerminalTheme,
    TerminalThemeSpec, OFFICIAL_TERMINAL_THEMES,
};
pub use view::{SelectionAiAction,TerminalContextMenuKind, TerminalView, TerminalViewCallbacks};
pub use workspace::{
    compute_split_drag_ratio_pair, drop_zone_for_normalized_point, is_pane_magnification_shortcut,
    next_focus_session_id, FocusDirection,
    PaneRect, SplitDirection, SplitDividerHandle, SplitDropHint, SplitDropPosition,
    SplitWorkspaceNode, SplitWorkspaceView, WorkspaceCornerContext, WorkspaceCornerRadii,
    WorkspaceDockEdge, WorkspaceFocusStyle, WorkspacePaneEdges, WorkspaceViewMode,
    workspace_pane_edges,
    FOCUS_SIDEBAR_DEFAULT_WIDTH, FOCUS_SIDEBAR_HEADER_HEIGHT, FOCUS_SIDEBAR_MAX_WIDTH,
    FOCUS_SIDEBAR_MIN_WIDTH, SPLIT_MAX_RATIO, SPLIT_MIN_RATIO,
};

/// Workspace crate version marker.
pub const CRATE_NAME: &str = "netcatty-terminal";

#[cfg(test)]
mod tests;
