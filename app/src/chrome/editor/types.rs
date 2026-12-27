use super::*;

pub const EDITOR_TAB_BAR_HEIGHT: f32 = 32.0;
pub const EDITOR_TOOLBAR_HEIGHT: f32 = 36.0;
pub const EDITOR_FOOTER_HEIGHT: f32 = 33.0;
/// Official default font size (`TextEditorPane.tsx:628`: `fontSize: 14`).
pub const EDITOR_DEFAULT_FONT_SIZE: u16 = 14;
pub const EDITOR_MIN_FONT_SIZE: u16 = 10;
pub const EDITOR_MAX_FONT_SIZE: u16 = 24;

pub(crate) const SUPPORTED_ENCODINGS: &[&str] = &["UTF-8", "GB18030", "Shift-JIS", "ISO-8859-1"];
pub(super) const EDITOR_LANG_FILTER_KEY: &str = "editor.lang_filter";

/// Keep format state separately from the widget's raw UTF-8 byte offsets.
/// Mixing CRLF and LF in the original is deliberate until an explicit conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SavedFormat {
    pub(super) encoding: String,
    pub(super) bom: bool,
    pub(super) ending: LineEnding,
    preserve_input: bool,
}

impl SavedFormat {
    pub(super) fn loaded(encoding: &str, bom: bool, text: &str) -> Self {
        let mixed = text.contains("\r\n") && text.as_bytes().iter().enumerate()
            .any(|(i, &b)| b == b'\n' && (i == 0 || text.as_bytes()[i-1] != b'\r'));
        Self {
            encoding: encoding.into(),
            bom,
            ending: LineEnding::detect(text),
            preserve_input: mixed || !text.contains('\n'),
        }
    }

    pub(super) fn changed(&self, encoding: &str, bom: bool, ending: LineEnding, text: &str) -> bool {
        self.bom != bom || !self.encoding.eq_ignore_ascii_case(encoding)
            || (self.ending != ending && text.contains('\n'))
    }

    pub(super) fn commit(&mut self, encoding: &str, bom: bool, ending: LineEnding) {
        self.encoding = encoding.into();
        self.bom = bom;
        if self.ending != ending {
            self.preserve_input = false;
            self.ending = ending;
        }
    }

    pub(super) fn serialize(&self, text: &str, ending: LineEnding, bom: bool) -> String {
        let mut output = if self.preserve_input && self.ending == ending {
            text.to_owned()
        } else {
            LineEnding::convert(text, ending)
        };
        if bom {
            output.insert(0, '\u{feff}');
        }
        output
    }
}

/// Chrome mode matching `TextEditorPane.tsx:101`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorChromeMode {
    /// Modal dialog shell (`TextEditorModal`): close + maximize/promote + popOut.
    Modal,
    /// Top-level in-app tab (`TextEditorTabView`): popOut only, NO inner tab bar.
    #[default]
    Tab,
    /// Detached editor window (`EditorWindowPage`): dockToMain only.
    Window,
}

/// Where an `EditorTab` is currently hosted (`application/state/editorWindowTypes.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorTabPlacement {
    #[default]
    Tab,
    Window,
}

/// Toast notification queued by editor save/dock/quit guards for shell display
/// (`TextEditorModal.tsx:124,131`, `TextEditorTabView.tsx:93,96`, `EditorWindowPage.tsx:287`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorToast {
    Saved,
    Error { title: String, message: String },
    Warning { title: String, message: String },
}

/// Async save payload returned when `TextEditorSaveCoordinator` dispatches a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveTicket {
    pub is_modal: bool,
    pub tab_id: String,
    pub generation: u64,
    pub session_id: String,
    pub sftp_tab_id: String,
    pub host_id: String,
    pub host_label: String,
    pub path: String,
    pub encoding: String,
    pub content: String,
}

/// Outcome of requesting a tab or modal close (`sftp-019`, `sftp-117`, `sftp-125`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseRequestOutcome {
    /// Tab/modal was clean and closed immediately.
    Closed,
    /// Tab/modal had unsaved changes; `UnsavedChangesDialog` is now open.
    PromptOpened { file_name: String },
    /// Target did not exist or close prompt was already in flight.
    NoOp,
}

/// Outcome of resolving `UnsavedChangesDialog` (`sftp-124`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsavedPromptResolution {
    Reloading,
    Cancelled,
    Discarded { closed_ids: Vec<String> },
    SavingBeforeClose { ticket: SaveTicket },
    NoOp,
}

/// Outcome of completing an in-flight save (`sftp-017`, `sftp-108`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveCompletionOutcome {
    StaleDropped,
    SavedIdle { closed_after_save: bool },
    DispatchFollowUp { ticket: SaveTicket },
    Failed { error: String },
}

/// Detached-editor window snapshot used for pop-out and dock transfers
/// (`application/state/editorWindowClient.ts:12-30`).
#[derive(Debug, Clone, PartialEq)]
pub struct EditorWindowTabSnapshot {
    pub editor_id: String,
    pub session_id: String,
    pub sftp_tab_id: String,
    pub host_id: String,
    pub host_label: String,
    pub remote_path: String,
    pub file_name: String,
    pub language_id: String,
    pub content: String,
    pub baseline_content: String,
    pub word_wrap: bool,
    pub view_state: Option<EditorViewState>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct EditorCopyStatus {
    pub pending: Option<uuid::Uuid>,
    pub result: Option<EditorCopyReceipt>,
    pub show_path: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EditorCopyReceipt {
    pub path: String,
    pub error: Option<String>,
}

pub(super) fn copy_file_label(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let count = name.chars().count();
    if count <= 38 {
        return name.to_owned();
    }
    // Keep the extension and a recognisable part of the unique copy suffix.
    let (base, suffix) = name.rsplit_once(".copy-")
        .filter(|(_, id)| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or((name, String::new()), |(base, id)| (base, format!(".copy-{}…", &id[..8])));
    let label = if base.chars().count() > 22 {
        format!("{}…{}", base.chars().take(10).collect::<String>(),
            base.chars().skip(base.chars().count() - 11).collect::<String>())
    } else {
        base.to_owned()
    };
    format!("{label}{suffix}")
}

/// State for the modal `TextEditorModal` (`components/TextEditorModal.tsx:80-283`).
#[derive(Debug, Clone)]
pub struct TextEditorModalState {
    pub instance_id: uuid::Uuid,
    /// Runtime-only authenticated account, host and port captured on open.
    pub(crate) editor_endpoint: Option<String>,
    pub session_id: String,
    pub sftp_tab_id: String,
    pub host_id: String,
    pub host_label: String,
    pub file_name: String,
    pub file_path: String,
    pub(super) find_edit_revision: u64,
    pub(crate) find: search_matches::DocumentFind,
    pub(super) find_scope: Option<Vec<std::ops::Range<usize>>>,
    pub content: String,
    pub baseline_content: String,
    pub language_id: String,
    pub word_wrap: bool,
    pub encoding: String,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub(super) saved_format: SavedFormat,
    pub loading: bool,
    pub saving_state: EditorSavingState,
    pub save_error: Option<String>,
    pub can_copy_remote: bool,
    pub(crate) copy_status: EditorCopyStatus,
    pub view_state: Option<EditorViewState>,
    pub save_coordinator: TextEditorSaveCoordinator,
    pub close_prompt_in_flight: bool,
    pub pending_close_after_save: bool,
}

impl TextEditorModalState {
    pub fn open(
        session_id: impl Into<String>,
        sftp_tab_id: impl Into<String>,
        host_id: impl Into<String>,
        host_label: impl Into<String>,
        file_name: impl Into<String>,
        file_path: impl Into<String>,
        initial_content: impl Into<String>,
        word_wrap: bool,
    ) -> Self {
        let file_name = file_name.into();
        let file_path = file_path.into();
        let raw_content = initial_content.into();
        let (has_bom, content) = split_utf8_bom(&raw_content);
        let line_ending = LineEnding::detect(&content);
        let detect_target = if file_path.is_empty() {
            file_name.as_str()
        } else {
            file_path.as_str()
        };
        let language_id = get_language_id(detect_target).to_string();

        Self {
            instance_id: uuid::Uuid::new_v4(),
            editor_endpoint: None,
            session_id: session_id.into(),
            sftp_tab_id: sftp_tab_id.into(),
            host_id: host_id.into(),
            host_label: host_label.into(),
            file_name,
            file_path,
            find_edit_revision: 0,
            find: Default::default(),
            find_scope: None,
            saved_format: SavedFormat::loaded("UTF-8", has_bom, &content),
            baseline_content: content.clone(),
            content,
            language_id,
            word_wrap,
            encoding: "UTF-8".to_string(),
            line_ending,
            has_bom,
            loading: false,
            saving_state: EditorSavingState::Idle,
            save_error: None,
            can_copy_remote: false,
            copy_status: EditorCopyStatus::default(),
            view_state: None,
            save_coordinator: TextEditorSaveCoordinator::new(),
            close_prompt_in_flight: false,
            pending_close_after_save: false,
        }
    }

    pub fn open_loading(
        session_id: impl Into<String>,
        sftp_tab_id: impl Into<String>,
        host_id: impl Into<String>,
        host_label: impl Into<String>,
        file_name: impl Into<String>,
        file_path: impl Into<String>,
        word_wrap: bool,
    ) -> Self {
        let mut st = Self::open(
            session_id,
            sftp_tab_id,
            host_id,
            host_label,
            file_name,
            file_path,
            "",
            word_wrap,
        );
        st.loading = true;
        st
    }

    pub fn is_dirty(&self) -> bool {
        self.content != self.baseline_content || self.saved_format.changed(&self.encoding, self.has_bom, self.line_ending, &self.content)
    }

    pub fn content_for_save(&self) -> String {
        self.saved_format.serialize(&self.content, self.line_ending, self.has_bom)
    }

    pub fn is_saving(&self) -> bool {
        self.saving_state == EditorSavingState::Saving || self.save_coordinator.is_saving()
    }

    pub fn is_read_only(&self) -> bool {
        self.loading || is_text_editor_read_only(self.is_saving())
    }

    pub fn snapshot(&self) -> Option<TextEditorModalSnapshot> {
        create_text_editor_modal_snapshot(TextEditorModalSnapshotSource {
            file_name: &self.file_name,
            baseline_content: &self.baseline_content,
            content: &self.content,
            language_id: &self.language_id,
            word_wrap: self.word_wrap,
            view_state: self.view_state.clone(),
            saving: self.is_saving() || self.loading || self.copy_status.pending.is_some(),
        })
    }

    /// Convert to a transient `EditorTab` projection for reusing `render_editor_pane_for_tab`.
    pub(super) fn as_tab_projection(&self) -> EditorTab {
        let lang_name = get_language_name(&self.language_id);
        let badge = language_badge_for_id(&self.language_id).to_string();
        let cursor_line = self.view_state.as_ref().map_or(1, |v| v.cursor_line);
        let cursor_col = self.view_state.as_ref().map_or(1, |v| v.cursor_col);
        EditorTab {
            find_edit_revision: self.find_edit_revision,
            find: self.find.clone(),
            find_scope: self.find_scope.clone(),
            id: "__modal__".to_string(),
            title: self.file_name.clone(),
            path: self.file_path.clone(),
            host_id: self.host_id.clone(),
            host_label: self.host_label.clone(),
            editor_endpoint: self.editor_endpoint.clone(),
            session_id: self.session_id.clone(),
            sftp_tab_id: self.sftp_tab_id.clone(),
            content: self.content.clone(),
            saved_content: self.baseline_content.clone(),
            dirty: self.is_dirty(),
            language_id: self.language_id.clone(),
            language: lang_name,
            language_badge: badge,
            encoding: self.encoding.clone(),
            line_ending: self.line_ending,
            has_bom: self.has_bom,
            saved_format: self.saved_format.clone(),
            word_wrap: self.word_wrap,
            loading: self.loading,
            saving_state: self.saving_state,
            save_error: self.save_error.clone(),
            can_copy_remote: self.can_copy_remote,
            copy_status: self.copy_status.clone(),
            placement: EditorTabPlacement::Tab,
            window_dirty: false,
            view_state: self.view_state.clone(),
            cursor_line,
            cursor_col,
        }
    }
}

/// Single open document tab inside `CodeEditorState` (`application/state/editorTabStore.ts:18-39`).
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub struct EditorTab {
    pub id: String,
    pub title: String,
    pub path: String,
    pub host_id: String,
    pub host_label: String,
    /// Runtime-only authenticated account, host and port captured on open.
    pub(crate) editor_endpoint: Option<String>,
    pub session_id: String,
    pub sftp_tab_id: String,
    pub(super) find_edit_revision: u64,
    pub(crate) find: search_matches::DocumentFind,
    pub(super) find_scope: Option<Vec<std::ops::Range<usize>>>,
    pub content: String,
    pub saved_content: String,
    pub dirty: bool,
    pub language_id: String,
    pub language: String,
    pub language_badge: String,
    pub encoding: String,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub(super) saved_format: SavedFormat,
    pub word_wrap: bool,
    pub loading: bool,
    pub saving_state: EditorSavingState,
    pub save_error: Option<String>,
    pub can_copy_remote: bool,
    pub(crate) copy_status: EditorCopyStatus,
    pub placement: EditorTabPlacement,
    pub window_dirty: bool,
    pub view_state: Option<EditorViewState>,
    pub cursor_line: usize,
    pub cursor_col: usize,
}

impl EditorTab {
    pub(super) fn offers_copy(&self) -> bool {
        self.save_error.is_some() && self.session_id != crate::chrome::sftp::state::LOCAL_FS_KEY
    }

    /// Official line count (`getTextEditorContentStats`, `sftp-068`):
    /// `""` -> 1, `"one\ntwo\n"` -> 3.
    pub fn line_count(&self) -> usize {
        get_text_editor_content_stats(&self.content).line_count
    }

    /// Official character count (`getTextEditorContentStats`, `sftp-068`).
    pub fn char_count(&self) -> usize {
        get_text_editor_content_stats(&self.content).char_count
    }

    /// Official code-file detection (`EditorWindowTabBar.tsx:7`, `sftp-053`).
    pub fn is_code_file(&self) -> bool {
        is_code_file_name(&self.title)
    }

    /// Official `tabIsDirty` (`editorTabStore.ts:45-46`).
    pub fn is_dirty(&self) -> bool {
        (self.placement == EditorTabPlacement::Window && self.window_dirty) || self.local_changes()
    }

    pub(super) fn local_changes(&self) -> bool {
        self.content != self.saved_content || self.saved_format.changed(&self.encoding, self.has_bom, self.line_ending, &self.content)
    }

    pub(super) fn refresh_dirty(&mut self) {
        self.dirty = self.local_changes();
        self.window_dirty = self.dirty;
    }

    pub fn is_saving(&self) -> bool {
        self.saving_state == EditorSavingState::Saving
    }

    pub fn is_read_only(&self) -> bool {
        self.loading || is_text_editor_read_only(self.is_saving())
    }

    /// Host label fallback (`tab.hostLabel || tab.hostId`, `sftp-051`, `sftp-111`).
    pub fn display_host_label(&self) -> &str {
        if !self.host_label.is_empty() {
            self.host_label.as_str()
        } else {
            self.host_id.as_str()
        }
    }

    /// Official subtitle `hostLabel:remotePath` (`sftp-051`, `sftp-111`).
    pub fn subtitle(&self) -> String {
        format!("{}:{}", self.display_host_label(), self.path)
    }

    /// Payload bytes to write to disk/SFTP preserving BOM & exact line endings (`sftp-745`).
    pub fn content_for_save(&self) -> String {
        self.saved_format.serialize(&self.content, self.line_ending, self.has_bom)
    }

    pub(crate) fn reload_encoding(&self) -> &str {
        &self.saved_format.encoding
    }

    pub fn to_window_snapshot(&self) -> EditorWindowTabSnapshot {
        EditorWindowTabSnapshot {
            editor_id: self.id.clone(),
            session_id: self.session_id.clone(),
            sftp_tab_id: self.sftp_tab_id.clone(),
            host_id: self.host_id.clone(),
            host_label: self.display_host_label().to_string(),
            remote_path: self.path.clone(),
            file_name: self.title.clone(),
            language_id: self.language_id.clone(),
            content: self.content.clone(),
            baseline_content: self.saved_content.clone(),
            word_wrap: self.word_wrap,
            view_state: self.view_state.clone(),
        }
    }
}

/// User and programmatic actions accepted by `CodeEditorState::apply`.
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub enum EditorAction {
    SelectTab(String),
    CloseTab(String),
    RequestCloseTab(String),
    CloseAllTabs,
    RequestCloseAllTabs,
    UpdateContent { tab_id: String, content: String },
    UpdateViewState { tab_id: String, view_state: EditorViewState },
    SaveContent { tab_id: String, content: String },
    SetCursor { line: usize, col: usize },
    AppendLine(String),
    SaveActive,
    SaveCopy { modal: bool, local: bool },
    ToggleCopyPath { modal: bool },
    CompleteSaveSuccess {
        tab_id: String,
        generation: u64,
        saved_content: String,
        session_remap: Option<(String, String)>,
    },
    CompleteSaveError {
        tab_id: String,
        generation: u64,
        error: String,
    },
    RevertActive,
    ReloadActive,
    ToggleWordWrap,
    ToggleLineNumbers,
    ToggleShowWhitespace,
    FindWithSelection { seed: Option<String>, start: usize },
    OpenFind {seed: Option<String>, start: usize, caret: usize},
    OpenReplace { seed: Option<String>, focus_replace: bool, start: usize },
    ResumeFind {
        seed: Option<String>,
        selection: std::ops::Range<usize>,
        backwards: bool,
        prefer_selection: bool,
    },
    ToggleFind,
    ToggleReplace,
    SetFindQuery(String),
    SetReplaceQuery(String),
    ToggleFindCaseSensitive,
    ToggleFindRegex,
    ToggleFindWholeWord,
    ToggleReplacePreserveCase,
    ResizeFind(f32),
    SetFindScope(Option<Vec<std::ops::Range<usize>>>),
    FindNext,
    FindPrev,
    ReplaceCurrent,
    ReplaceAll,
    IncreaseFontSize,
    DecreaseFontSize,
    ResetFontSize,
    SetEncoding(String),
    CycleEncoding,
    SetLineEnding(LineEnding),
    ToggleBom,
    SetLanguage { language: String, badge: String },
    SetLanguageId(String),
    CycleLanguage,
    ToggleLanguagePicker,
    ToggleEncodingPicker,
    ClosePickers,
    SelectLine(usize),
    // Modal editor (`TextEditorModal`)
    UpdateModalContent {
        content: String,
        view_state: Option<EditorViewState>,
    },
    SetModalLanguageId(String),
    SetModalEncoding(String),
    SetModalLineEnding(LineEnding),
    ToggleModalWordWrap,
    SaveModal,
    CompleteModalSaveSuccess {
        generation: u64,
        saved_content: String,
    },
    CompleteModalSaveError {
        generation: u64,
        error: String,
    },
    RequestCloseModal,
    PromoteModalToTab,
    PopOutModal,
    // Detached window (`EditorWindowPage`)
    PopOutTab(String),
    PopOutTabFromMenu(String),
    DockDetachedTab(String),
    SelectDetachedTab(String),
    RequestCloseDetachedTab(String),
    // Dialogs & Session Lifecycle
    ResolveUnsavedPrompt(UnsavedChoice),
    ResolveDetachedUnsavedPrompt(UnsavedChoice),
    FileOpener(FileOpenerAction),
    RemapSessionId {
        from_session_id: String,
        to_session_id: String,
    },
}

