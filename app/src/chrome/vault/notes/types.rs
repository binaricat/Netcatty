use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteEditorMode {
    #[default]
    LivePreview,
    Source,
    Reading,
}

impl NoteEditorMode {
    pub(crate) const STORAGE_KEY: &'static str = "netcatty_vault_notes_editor_mode_v1";

    pub(crate) fn from_storage(value: &str) -> Self {
        match value {
            "preview" => Self::Reading,
            "source" => Self::Source,
            _ => Self::LivePreview,
        }
    }

    pub(crate) fn storage_value(self) -> &'static str {
        match self {
            Self::Reading => "preview",
            Self::Source => "source",
            Self::LivePreview => "edit",
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::LivePreview => IconName::PencilLine,
            Self::Source => IconName::SquareCode,
            Self::Reading => IconName::Eye,
        }
    }

    pub(super) fn localized_label(self, messages: netcatty_ui::i18n::Messages) -> &'static str {
        messages.text(match self {
            Self::LivePreview => "notes.toolbar.modeLive",
            Self::Source => "notes.toolbar.modeSource",
            Self::Reading => "notes.toolbar.modePreview",
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::LivePreview => "Live Preview",
            Self::Source => "Source Mode",
            Self::Reading => "Reading Mode",
        }
    }

    pub const fn is_preview_rendered(self) -> bool {
        matches!(self, Self::LivePreview | Self::Reading)
    }

    pub const fn show_format_toolbar(self) -> bool {
        matches!(self, Self::LivePreview | Self::Source)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteHostCandidate {
    pub id: String,
    pub label: String,
    pub hostname: String,
    pub username: String,
    pub port: u16,
    pub protocol: String,
    pub tags: Vec<String>,
}

pub(super) type NoteHosts = std::rc::Rc<[NoteHostCandidate]>;

/// Borrow the current window's hosts until a Markdown canvas needs an owned list.
#[derive(Default)]
pub struct NoteHostSource<'a>(pub &'a [HostGroup], pub &'a [HostEntry]);

impl NoteHostSource<'_> {
    pub(super) fn resolve(&self, state: &NotesState, previous: Option<&NoteHosts>) -> NoteHosts {
        if !state.hosts.is_empty() {
            return state.hosts.as_slice().into();
        }
        let hosts = self.0.iter().flat_map(|g| &g.hosts).chain(self.1);
        if let Some(previous) = previous {
            let mut candidates = previous.iter();
            let unchanged = hosts.clone().all(|h| candidates.next().is_some_and(|c| {
                c.id == h.id && c.label == h.label && c.hostname == h.hostname
                    && c.username == h.username && c.port == h.port
                    && c.protocol == h.protocol.as_str() && c.tags == h.tags
            }));
            if unchanged && candidates.next().is_none() {
                return previous.clone();
            }
        }
        hosts.map(|h| NoteHostCandidate {
            id: h.id.clone(),
            label: h.label.clone(),
            hostname: h.hostname.clone(),
            username: h.username.clone(),
            port: h.port,
            protocol: h.protocol.as_str().to_owned(),
            tags: h.tags.clone(),
        }).collect()
    }
}

pub fn get_note_group_parent_path(path: &str) -> Option<String> {
    let clean = netcatty_domain::models::clean_note_group_path(path);
    clean
        .rsplit_once('/')
        .map(|(parent, _)| parent.to_string())
        .filter(|parent| !parent.is_empty())
}

pub fn join_note_group_path(parent: Option<&str>, name: &str) -> String {
    let clean_name = netcatty_domain::models::clean_note_group_path(name);
    if clean_name.is_empty() {
        return String::new();
    }
    let clean_parent = parent
        .map(netcatty_domain::models::clean_note_group_path)
        .unwrap_or_default();
    if clean_parent.is_empty() {
        clean_name
    } else {
        format!("{clean_parent}/{clean_name}")
    }
}

pub fn replace_note_group_prefix(path: Option<&str>, from: &str, to: &str) -> Option<String> {
    let raw = path?;
    let clean_path = netcatty_domain::models::clean_note_group_path(raw);
    if clean_path.is_empty() {
        return None;
    }
    let clean_from = netcatty_domain::models::clean_note_group_path(from);
    let clean_to = netcatty_domain::models::clean_note_group_path(to);
    if clean_from.is_empty() {
        return Some(clean_path);
    }
    if clean_path == clean_from {
        return (!clean_to.is_empty()).then_some(clean_to);
    }
    if let Some(rest) = clean_path.strip_prefix(&format!("{clean_from}/")) {
        return (!clean_to.is_empty()).then(|| format!("{clean_to}/{rest}"));
    }
    Some(clean_path)
}

pub fn normalize_note_groups(groups: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in groups {
        let clean = netcatty_domain::models::clean_note_group_path(&raw);
        if !clean.is_empty() && seen.insert(clean.clone()) {
            out.push(clean);
        }
    }
    out
}

pub fn remap_expanded_note_group_paths(
    expanded: &BTreeSet<String>,
    from: &str,
    to: &str,
) -> BTreeSet<String> {
    let mut next = BTreeSet::new();
    for item in expanded {
        if let Some(replaced) = replace_note_group_prefix(Some(item), from, to) {
            next.insert(replaced);
        }
    }
    for ancestor in netcatty_domain::models::ancestor_note_group_paths(to) {
        next.insert(ancestor);
    }
    next
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct VaultNoteItem {
    pub id: String,
    pub title: String,
    pub group: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub linked_host_ids: Vec<(String, String)>, // (host_id, host_label)
    pub markdown: String,
    pub updated_label: String,
    /// A drop onto another note edits the source even within the same folder.
    pub(crate) reordered_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NotesLayout {
    pub tree_hidden: bool,
    pub centered: bool,
}

impl NotesLayout {
    pub(crate) const STORAGE_KEY: &'static str = "netcatty_vault_notes_layout_v1";
}

#[derive(Debug, Clone)]
pub struct NotesState {
    pub notes: Vec<VaultNoteItem>,
    pub selected_note_id: String,
    pub selected_group: Option<String>,
    pub pinned_only: bool,
    pub preview_mode: bool,
    pub status_notice: Option<String>,
    pub groups: Vec<String>,
    /// Folder operations change paths without editing the notes themselves.
    pub(crate) folder_remap: Option<(String, String)>,
    pub expanded_groups: BTreeSet<String>,
    pub editor_mode: NoteEditorMode,
    pub search_open: bool,
    pub search_query: String,
    pub layout: NotesLayout,
    pub show_outline: bool,
    pub active_heading_id: Option<String>,
    pub mode_menu_open: bool,
    pub export_menu_open: bool,
    pub importing_markdown: bool,
    pub export_focus: std::sync::Arc<std::sync::OnceLock<[FocusHandle; 4]>>,
    pub row_menu_position: Point<Pixels>,
    pub editing_note_id: Option<String>,
    pub title_rev: u64,
    pub row_menu_note_id: Option<String>,
    pub group_menu: Option<(String, Point<Pixels>)>,
    pub delete_target: Option<NoteDeleteTarget>,
    pub delete_focus: Option<([FocusHandle; 3], Option<FocusHandle>)>,
    pub new_folder_open: bool,
    pub creating_group_parent: Option<Option<String>>,
    pub editing_group_path: Option<String>,
    pub add_tag_open: bool,
    pub search_rev: u64,
    pub folder_rev: u64,
    pub editor_rev: u64,
    pub tag_rev: u64,
    pub insert_dialog: Option<insert_dialog::InsertDialog>,
    pub format_menu_open: bool,
    pub heading_menu_open: bool,
    pub typography_menu_open: bool,
    pub editor_font_size_px: f32,
    pub code_font_size_px: f32,
    pub code_font_family: Option<String>,
    pub undo_stacks: BTreeMap<String, netcatty_notes_core::NoteHistory>,
    pub redo_stacks: BTreeMap<String, netcatty_notes_core::NoteHistory>,
    pub hosts: Vec<NoteHostCandidate>,
}

/// Official `clampNotesTreeWidth` (`NotesManager.tsx`, `NotesManager.test.tsx:157-161`).
#[allow(dead_code)]
pub fn clamp_notes_tree_width(width: f32) -> f32 {
    width.clamp(160.0, 520.0)
}

impl Default for NotesState {
    fn default() -> Self {
        Self {
            notes: Vec::new(),
            selected_note_id: String::new(),
            selected_group: None,
            pinned_only: false,
            preview_mode: true,
            status_notice: None,
            groups: Vec::new(),
            folder_remap: None,
            expanded_groups: BTreeSet::new(),
            editor_mode: NoteEditorMode::LivePreview,
            search_open: false,
            search_query: String::new(),
            layout: NotesLayout::default(),
            show_outline: false,
            active_heading_id: None,
            mode_menu_open: false,
            export_menu_open: false,
            importing_markdown: false,
            export_focus: Default::default(),
            row_menu_position: Default::default(),
            editing_note_id: None,
            title_rev: 0,
            row_menu_note_id: None,
            group_menu: None,
            delete_target: None,
            delete_focus: None,
            new_folder_open: false,
            creating_group_parent: None,
            editing_group_path: None,
            add_tag_open: false,
            search_rev: 0,
            folder_rev: 0,
            editor_rev: 0,
            tag_rev: 0,
            insert_dialog: None,
            format_menu_open: false,
            heading_menu_open: false,
            typography_menu_open: false,
            editor_font_size_px: 14.0,
            code_font_size_px: VaultLiveCodeEditor::DEFAULT_FONT_SIZE_PX,
            code_font_family: None,
            undo_stacks: BTreeMap::new(),
            redo_stacks: BTreeMap::new(),
            hosts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum NoteDeleteTarget {
    Note(String),
    Group(String),
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum NotesAction {
    MoveTreeItem(TreeItem,TreeItem,DropAt),
    SidebarBack,
    SelectNote(String),
    SelectGroup(String),
    TogglePinnedOnly,
    TogglePin(String),
    #[allow(dead_code)]
    TogglePreviewMode,
    CreateNote,
    CreateNoteInGroup(String),
    ExportNotes,
    ExportGroup(String),
    OpenGroupMenu(String, Point<Pixels>),
    ConnectLinkedHost(String),
    ConnectSshLink {
        label: String,
        hostname: String,
        username: String,
        port: u16,
    },
    OpenExternalLink(String),
    SetEditorMode(NoteEditorMode),
    ToggleModeMenu,
    ToggleExportMenu,
    ToggleTree,
    ToggleWidth,
    ToggleOutline,
    SelectOutlineHeading {
        id: String,
        level: u8,
        text: String,
        line: usize,
        occurrence: usize,
    },
    ToggleSearchPanel,
    SetSearchQuery(String),
    ClearSearch,
    ToggleGroupExpanded(String),
    ExpandAllGroups,
    CollapseAllGroups,
    ToggleNewFolderInput,
    BeginNewSubfolder(Option<String>),
    CreateGroup,
    CreateGroupWithName(String),
    CreateGroupWithNameIn {
        parent: Option<String>,
        name: String,
    },
    BeginRenameGroup(String),
    CancelRenameGroup,
    RenameGroup {
        old_path: String,
        new_name: String,
    },
    ImportMarkdown,
    ImportMarkdownInGroup(String),
    CopyMarkdown(String),
    ExportSingleNote(String),
    DuplicateNote(String, &'static str),
    RequestDelete(NoteDeleteTarget),
    CancelDelete,
    ConfirmDelete,
    ToggleRowMenu(String, Point<Pixels>),
    BeginRenameNote(String),
    CancelRenameNote,
    RenameNote { id: String, title: String, revision: u64 },
    UpdateNoteTitle(String, String),
    UpdateNoteMarkdown(String, String),
    ToggleAddTagInput,
    AddTag(String, String),
    AddQuickTag(String),
    RemoveTag(String, String),
    InsertMarkdownSnippet(String, &'static str),
    ApplyMarkdownAction {
        note_id: String,
        action: MarkdownAction,
        selection: Option<(usize, usize)>,
    },
    OpenInsertDialog(insert_dialog::InsertDialog),
    ToggleFormatMenu,
    ToggleHeadingMenu,
    ToggleTypographyMenu,
    SetEditorFontSize(f32),
    SetCodeFontSize(f32),
    SetCodeFontFamily(Option<String>),
    ClosePopovers,
    DismissNotice,
}

