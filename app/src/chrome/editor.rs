//! Built-in multi-tab code editor view & dialogs (`TextEditorModal.tsx`,
//! `FileOpenerDialog.tsx`, `EditorWindowPage.tsx`, `EditorWindowTabBar.tsx`,
//! `TextEditorPane.tsx`, `TextEditorTabView.tsx`, `UnsavedChangesDialog.tsx` parity).
//!
//! Submodules:
//! - [`file_utils`] — 10 MB pre-read limit, 95+ binary extensions, 44-language table,
//!   path-contextual Nginx detection, POSIX path normalization, hotkeys,
//!   scoped action registry, multicursor paste, and file associations.
//! - [`save_coordinator`] — Serialized `TextEditorSaveCoordinator`, per-tab registry,
//!   snapshot/read-only guards (`createTextEditorModalSnapshot`).
//! - [`syntax`] — Custom Nginx (Monarch parity) & INI `InputHighlighter` + unified factory
//!   delegating Tree-sitter grammars in-place without recreating `EditorState`.
//! - [`dialogs`] — `UnsavedChangesDialog`, `FileOpenerDialog`, and `TextEditorModal` shell.
//! - [`window`] — Detached `EditorWindowPage`, `EditorWindowTabBar`, and `EditorWindowControls`.

pub(crate) mod application_picker;
pub mod dialogs;
pub mod file_utils;
pub use netcatty_editor_core::save_coordinator;
pub mod syntax;
mod search_matches;
mod transfer_view;
mod line_comments;
mod line_operations;
mod word_completion;
#[cfg(all(test, feature="ui-tests"))]
pub(crate) fn document_folds(key: &str, cx: &App) -> Vec<(usize,usize)> {
    cx.global::<CodeEditorRuntimeGlobal>().tabs[key].entity.read(cx).fold_candidates()
        .iter().map(|f| (f.start_line,f.end_line)).collect()
}
#[cfg(all(test, feature="ui-tests"))]
pub(crate) fn document_errors(key:&str,cx:&App)->usize {
    cx.global::<CodeEditorRuntimeGlobal>().tabs[key].entity.read(cx).diagnostics().unwrap().len()
}
pub(crate) mod javascript;
mod block_comments;
mod comment_selections;
#[cfg(target_os = "macos")]
pub(crate) use search_matches::focus_document;
mod find_layout;
mod brackets;
mod whitespace;
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) use brackets::mounted as mounted_brackets;
mod minimap;
pub(crate) mod script_surface;
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) use minimap::{mounted as mounted_minimap, mounted_image as mounted_minimap_image};
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn selected_find_query(key: &str, cx: &App) -> Option<String> {
    search_matches::selected_query(key, cx)
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) use search_matches::mounted as mounted_find_ranges;
pub mod window;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::RopeExt as _;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{EditorState, InputEvent, InputState, Position, TabSize};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::overlay::Z_DIALOG_POPOVER;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant, NcCodeEditor, NcPopover,
    RADIUS_MD, RADIUS_SM, UiTokens, Z_POPOVER,
};

pub use dialogs::{
    FileOpenerAction, FileOpenerDialogState, FileOpenerSelection, PendingCloseTarget,
    PendingUnsavedPrompt, UnsavedChangesPromptState, UnsavedChoice, render_file_opener_dialog,
    render_text_editor_modal_shell, render_unsaved_changes_dialog,
};
use netcatty_editor_core::{LineEnding, get_text_editor_content_stats, split_utf8_bom};
#[cfg(test)]
use netcatty_editor_core::TextEditorContentStats;
pub use file_utils::{
    BINARY_EXTENSIONS, EditorHotkeyScheme, EditorKeyBinding, EditorPasteEdit, EditorPasteRange,
    FileAssociation, FileAssociationStore, FileOpenerType, KeyChord,
    MAX_BUILTIN_SFTP_EDITOR_BYTES, SUPPORTED_LANGUAGE_TABLE, SupportedLanguage, SystemAppInfo,
    TextEditorActionConfig, TextEditorActionRegistry,
    TextEditorTabShellStyle, assert_sftp_file_fits_builtin_editor,
    build_monaco_paste_edits, get_file_extension, get_language_id, get_language_name,
    get_supported_languages, get_text_editor_tab_shell_style,
    has_file_extension, is_code_file_name, is_known_binary_file, is_primary_modifier_w_binding,
    is_text_editor_command_w_enabled, language_badge_for_id, language_id_to_gpui_slug,
    language_id_to_monaco, matches_editor_key_binding,
    normalize_posix_path, resolve_language_id,
};
pub use save_coordinator::{
    EditorSavingState, EditorTabSaveRegistry, EditorViewState, SaveFinishDecision,
    SaveRequestDecision, TextEditorModalSnapshot, TextEditorModalSnapshotSource,
    TextEditorSaveCoordinator, can_promote_text_editor, create_text_editor_modal_snapshot,
    is_text_editor_read_only,
};
pub use syntax::{
    IniToken, IniTokenKind, NginxToken, NginxTokenKind, compute_nginx_fold_ranges,
    editor_highlighter_factory, tokenize_ini, tokenize_nginx,
};
pub use window::{
    DETACHED_DIRTY_REPORT_DEBOUNCE_MS, EDITOR_WINDOW_HEADER_HEIGHT,
    EDITOR_WINDOW_MAC_TRAFFIC_LIGHT_SPACER_W, EDITOR_WINDOW_TAB_BAR_HEIGHT,
    EditorWindowControlAction, compute_editor_window_title, format_editor_window_tab_label,
    is_mac_platform, render_editor_window_controls, render_editor_window_page,
    render_editor_window_tab_bar,
};

use crate::chrome::protocol_visuals::{
    AMBER_400, BLUE_400, EMERALD_400, SKY_400, TEAL_400, VIOLET_400,
};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};


mod types;
mod state_tabs;
mod state_save;
mod state_actions;
mod surface_widgets;
mod render_pane;
mod render_toolbar;
mod render_find_footer;

pub use types::*;
pub use surface_widgets::{detect_language, gpui_language_slug, release_closed_editor_surfaces};
pub use render_pane::{
    render_editor_overlays, render_editor_tab_shell, render_editor_view,
    render_editor_view_with_chrome,
};
pub(crate) use render_pane::{editor_close_shortcut, render_editor_pane_for_tab};
#[allow(unused_imports)]
use self::{
    render_find_footer::*, render_pane::*, render_toolbar::*, surface_widgets::*, types::*,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorPicker {
    Language,
    Encoding,
}

/// Multi-tab built-in code editor state + modal/opener/unsaved-changes/detached-window stores.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct CodeEditorState {
    pub tabs: Vec<EditorTab>,
    pub active_tab_id: Option<String>,
    pub active_detached_tab_id: Option<String>,
    pub(crate) dispatch_to_detached: bool,
    /// Default word-wrap preference for newly opened tabs/modals.
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub show_whitespace: bool,
    pub font_size: u16,
    picker: Option<(String, EditorPicker)>,
    detached_picker: Option<(String, EditorPicker)>,
    pub status_notice: Option<String>,
    /// Active `TextEditorModal` dialog (`sftp-015..sftp-030`).
    pub modal: Option<TextEditorModalState>,
    /// Active `FileOpenerDialog` (`sftp-001..sftp-014`).
    pub file_opener: Option<FileOpenerDialogState>,
    /// Last completed selection from `FileOpenerDialog` for shell dispatch.
    pub last_file_opener_selection: Option<FileOpenerSelection>,
    /// Per-extension default opener associations (`sftp-011`).
    pub file_associations: FileAssociationStore,
    /// Re-entrance-safe `UnsavedChangesDialog` prompt (`sftp-117..sftp-125`).
    pub unsaved_prompt: UnsavedChangesPromptState,
    pub detached_unsaved_prompt: UnsavedChangesPromptState,
    /// Per-tab `TextEditorSaveCoordinator` registry (`sftp-017`, `sftp-108`, `sftp-115`).
    pub save_registry: EditorTabSaveRegistry,
    /// Queued async write tickets produced by `SaveActive` / `SaveModal` / `Save & Close`.
    pub pending_save_tickets: Vec<SaveTicket>,
    /// Tabs awaiting close after an in-flight `Save & Close` completes cleanly.
    pub pending_close_after_save: Vec<String>,
    /// Queued toast notifications (`sftp-028`, `sftp-034`, `sftp-044`, `sftp-108`).
    pub pending_toasts: Vec<EditorToast>,
    /// Tracks whether a tab is currently mid-dock transfer (saved prior state for rollback, `sftp-041`).
    dock_restore_states: HashMap<String, (EditorSavingState, Option<String>)>,
}

impl Default for CodeEditorState {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab_id: None,
            active_detached_tab_id: None,
            dispatch_to_detached: false,
            word_wrap: false,
            show_line_numbers: true,
            show_whitespace: false,
            font_size: EDITOR_DEFAULT_FONT_SIZE,
            picker: None,
            detached_picker: None,
            status_notice: None,
            modal: None,
            file_opener: None,
            last_file_opener_selection: None,
            file_associations: FileAssociationStore::default(),
            unsaved_prompt: UnsavedChangesPromptState::default(),
            detached_unsaved_prompt: UnsavedChangesPromptState::default(),
            save_registry: EditorTabSaveRegistry::default(),
            pending_save_tickets: Vec::new(),
            pending_close_after_save: Vec::new(),
            pending_toasts: Vec::new(),
            dock_restore_states: HashMap::new(),
        }
    }
}


#[cfg(test)]
#[path = "editor/editor_tests.rs"]
mod editor_tests;

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn surface_count_for_window(id: WindowId, cx: &App) -> usize {
    cx.try_global::<surface_widgets::CodeEditorRuntimeGlobal>().map_or(0, |global| {
        global.tabs.values().filter(|binding| binding.window_id == id).count()
    })
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn shows_unfocused_selection(key: &str, window: &Window, cx: &App) -> bool {
    let state = cx.global::<CodeEditorRuntimeGlobal>().tabs[key].entity.read(cx);
    !state.focus_handle(cx).is_focused(window) && state.has_selection_focus(window, cx)
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn cursor_point(key: &str, offset: usize, cx: &App) -> Point<Pixels> {
    cx.global::<CodeEditorRuntimeGlobal>().tabs[key].entity.read(cx)
        .range_to_bounds(&(offset..offset)).unwrap().center()
}
