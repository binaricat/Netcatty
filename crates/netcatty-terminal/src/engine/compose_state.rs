use super::*;

/// Official constants & helpers from `domain/composeBarHistory.ts`.
pub const COMPOSE_BAR_HISTORY_MAX: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeBarHistoryDirection {
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeBarHistoryNavResult {
    pub index: usize,
    pub value: String,
    pub draft: String,
}

/// Official `appendComposeBarHistory` (`domain/composeBarHistory.ts:24-32`).
pub fn append_compose_bar_history(
    entries: &[String],
    command: &str,
    max: usize,
) -> Vec<String> {
    if command.trim().is_empty() {
        return entries.to_vec();
    }
    if entries.last().map(String::as_str) == Some(command) {
        return entries.to_vec();
    }
    let mut out = entries.to_vec();
    out.push(command.to_string());
    let limit = max.max(1);
    if out.len() > limit {
        let start = out.len() - limit;
        out = out[start..].to_vec();
    }
    out
}

/// Official `canNavigateComposeBarHistory` (`domain/composeBarHistory.ts:35-47`).
pub fn can_navigate_compose_bar_history(
    value: &str,
    selection_start: usize,
    direction: ComposeBarHistoryDirection,
    selection_end: usize,
) -> bool {
    if selection_start != selection_end {
        return false;
    }
    let char_count = value.chars().count();
    let cursor = selection_start.min(char_count);
    let byte_idx = value
        .char_indices()
        .nth(cursor)
        .map(|(i, _)| i)
        .unwrap_or(value.len());
    match direction {
        ComposeBarHistoryDirection::Up => !value[..byte_idx].contains('\n'),
        ComposeBarHistoryDirection::Down => !value[byte_idx..].contains('\n'),
    }
}

/// Official `navigateComposeBarHistory` (`domain/composeBarHistory.ts:53-78`).
pub fn navigate_compose_bar_history(
    entries: &[String],
    index: usize,
    draft: &str,
    current_value: &str,
    direction: ComposeBarHistoryDirection,
) -> Option<ComposeBarHistoryNavResult> {
    if entries.is_empty() {
        return None;
    }
    let live_index = entries.len();
    let clamped = index.min(live_index);
    match direction {
        ComposeBarHistoryDirection::Up => {
            if clamped == 0 {
                return None;
            }
            let saved_draft = if clamped == live_index {
                current_value.to_string()
            } else {
                draft.to_string()
            };
            let next_index = clamped - 1;
            Some(ComposeBarHistoryNavResult {
                index: next_index,
                value: entries.get(next_index).cloned().unwrap_or_default(),
                draft: saved_draft,
            })
        }
        ComposeBarHistoryDirection::Down => {
            if clamped >= live_index {
                return None;
            }
            let next_index = clamped + 1;
            if next_index >= live_index {
                Some(ComposeBarHistoryNavResult {
                    index: live_index,
                    value: draft.to_string(),
                    draft: draft.to_string(),
                })
            } else {
                Some(ComposeBarHistoryNavResult {
                    index: next_index,
                    value: entries.get(next_index).cloned().unwrap_or_default(),
                    draft: draft.to_string(),
                })
            }
        }
    }
}

pub(super) mod compose_defaults {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../shared/terminal-compose-defaults.rs"
    ));
}
pub use compose_defaults::{
    COMPOSE_BAR_DEFAULT_HEIGHT, COMPOSE_BAR_DEFAULT_SEED_COUNT, COMPOSE_BAR_MAX_HEIGHT,
    COMPOSE_BAR_MIN_HEIGHT,
};

/// Snippet item surfaced in the Compose Bar pinned strip and Manage Quick Snippets popover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeSnippet {
    pub id: String,
    pub label: String,
    pub command: String,
    #[serde(default)]
    pub package: Option<String>,
}

/// Built-in quick commands shown only until the user customizes the strip (`composeBarHelpers.ts:27-32`).
pub fn builtin_compose_bar_snippets() -> Vec<ComposeSnippet> {
    compose_defaults::BUILTIN_COMPOSE_SNIPPETS
        .iter()
        .map(|&(id, label, command)| ComposeSnippet {
            id: id.to_owned(),
            label: label.to_owned(),
            command: command.to_owned(),
            package: None,
        })
        .collect()
}

/// Official `clampComposeBarHeight` (`composeBarHelpers.ts:6-8`).
pub fn clamp_compose_bar_height(height: f32) -> f32 {
    if !height.is_finite() {
        return COMPOSE_BAR_DEFAULT_HEIGHT;
    }
    height.clamp(COMPOSE_BAR_MIN_HEIGHT, COMPOSE_BAR_MAX_HEIGHT)
}

/// Official `filterComposeBarSnippets` (`composeBarHelpers.ts:10-20`).
pub fn filter_compose_bar_snippets(snippets: &[ComposeSnippet], query: &str) -> Vec<ComposeSnippet> {
    let needle = query.trim().to_lowercase();
    let mut filtered: Vec<ComposeSnippet> = if needle.is_empty() {
        snippets.to_vec()
    } else {
        snippets
            .iter()
            .filter(|s| {
                s.label.to_lowercase().contains(&needle)
                    || s.command.to_lowercase().contains(&needle)
                    || s.package
                        .as_deref()
                        .is_some_and(|p| p.to_lowercase().contains(&needle))
            })
            .cloned()
            .collect()
    };
    filtered.sort_by(|a,b| netcatty_domain::collation::compare(&a.label,&b.label));
    filtered
}

/// Official `buildSnippetIdKey` (`composeBarHelpers.ts:22-24`).
pub fn build_snippet_id_key(ids: &[String]) -> String {
    ids.join("\0")
}

/// Official `resolveComposeBarDefaultSeedIds` (`composeBarHelpers.ts:38-45`).
pub fn resolve_compose_bar_default_seed_ids(snippets: &[ComposeSnippet]) -> Vec<String> {
    if !snippets.is_empty() {
        return filter_compose_bar_snippets(snippets, "")
            .into_iter()
            .take(COMPOSE_BAR_DEFAULT_SEED_COUNT)
            .map(|s| s.id)
            .collect();
    }
    builtin_compose_bar_snippets()
        .into_iter()
        .take(COMPOSE_BAR_DEFAULT_SEED_COUNT)
        .map(|s| s.id)
        .collect()
}

/// Directory entry for `ComposeDirectoryPicker` (`domain/directoryPicker.ts:5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeDirectoryEntry {
    pub name: String,
    pub path: String,
    pub hidden: bool,
}

/// Official `filterDirectories` (`domain/directoryPicker.ts:52-56`).
pub fn filter_directories(
    entries: &[ComposeDirectoryEntry],
    query: &str,
    show_hidden: bool,
) -> Vec<ComposeDirectoryEntry> {
    let needle = query.to_lowercase();
    let mut out: Vec<_> = entries.iter().filter(|e|show_hidden || !e.hidden).filter(|e|e.name.to_lowercase().contains(&needle)).cloned().collect();
    out.sort_by(|a,b| netcatty_domain::collation::compare_numeric(&a.name,&b.name).then_with(||netcatty_domain::collation::compare(&a.name,&b.name)));

    out
}

/// Official `directoryDisplayName` (`domain/directoryPicker.ts:59-62`):
/// escape ASCII control characters as `\xNN` so they cannot corrupt menu layout.
pub fn directory_display_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        let code = ch as u32;
        if code <= 31 || code == 127 {
            out.push_str(&format!("\\x{:02x}", code));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Format directory chip display text (`ComposeDirectoryPicker.tsx` + `ComposeDirectoryPicker.test.tsx`).
/// Replaces leading `home` prefix with `~`, or shows `"Unknown directory"` when unavailable.
pub fn format_directory_chip_label(cwd: Option<&str>, home: Option<&str>) -> String {
    let Some(path) = cwd.filter(|p| !p.is_empty()) else {
        return "Unknown directory".into();
    };
    if let Some(home) = home.filter(|h| crate::compose_context::valid_posix_path(h) && crate::compose_context::valid_posix_path(path))
    {
        let prefix = home.trim_end_matches('/');
        if path.trim_end_matches('/') == prefix { return "~".into(); }
        if let Some(suffix) = path.strip_prefix(prefix).and_then(|s| s.strip_prefix('/')) {
            return format!("~/{suffix}");
        }
    }
    path.to_owned()
}

#[derive(Debug, Clone)]
pub(super) enum ComposeSendOutcome {
    InFlight,
    Finished(Option<String>),
}

/// Compose bar state docked below a terminal pane (`TerminalComposeBar.tsx`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchDraftStatus { Ready, Sending, Busy, Unavailable, SingleLine }

impl BranchDraftStatus {
    pub(crate) fn message(self) -> Option<&'static str> {
        Some(match self {
            Self::Ready => "terminal.gitBranch.draftHint",
            Self::Busy => "terminal.directory.busy",
            Self::Unavailable => "terminal.gitBranch.draftUnavailable",
            Self::SingleLine => "terminal.gitBranch.draftSingleLine",
            Self::Sending => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ComposeState {
    pub open: bool,
    pub draft: String,
    pub saved_live_draft: String,
    pub height_px: f32,
    pub multiline_mode: MultiLineRunMode,
    pub history: Vec<String>,
    pub history_cursor: Option<usize>,
    pub(super) history_walk: Option<Vec<String>>,
    pub context_chips_enabled: bool,
    pub send_to_all: Option<bool>,
    pub can_toggle_target: bool,
    pub(super) pending_sends: VecDeque<(u64, ComposeSendOutcome)>,
    pub history_clear_version: u64,
    pub(crate) editor_generation: u64,
    pub(super) next_send: u64,
    pub allow_broadcast_during_password: bool,
    pub context_worktree: Option<String>,
    pub directories_cwd: Option<String>,
    pub changes_available: bool,
    pub staged_branch: Option<(String, String, String)>,
    pub branch_draft_status: Option<BranchDraftStatus>,
    pub(super) branch_draft_generation: u64,
    pub context_revision: u64,
    pub pending_shell_input: usize,
    pub wait_for_output: Option<u64>,
    pub context_notice: Option<String>,
    pub context_write_pending: bool,
    pub directory_change_pending: bool,
    pub cwd_home: Option<String>,
    pub last_confirmed_cwd: Option<String>,
    pub directory_entries: Vec<ComposeDirectoryEntry>,
    pub directory_list_generation:u64,
    pub directory_error:Option<&'static str>,
    pub directory_loading: bool,
    pub directory_show_hidden: bool,
    pub git_branch: Option<String>,
    pub git_detached: bool,
    pub git_branch_list_loading: bool,
    pub(super) branch_request: u64,
    pub git_branch_list_unavailable: bool,
    pub git_branches: Vec<String>,
    pub git_dirty_count: usize,
    pub git_additions: usize,
    pub git_deletions: usize,
    pub git_changes_loading: bool,
    pub available_snippets: Vec<ComposeSnippet>,
    pub pinned_snippet_ids: Vec<String>,
    pub pinned_customized: bool,
    pub(crate) quick_drag: Option<(String,Option<(String,bool)>)>,
}

impl Default for ComposeState {
    fn default() -> Self {
        Self {
            open: false,
            draft: String::new(),
            saved_live_draft: String::new(),
            height_px: COMPOSE_BAR_DEFAULT_HEIGHT,
            multiline_mode: MultiLineRunMode::default(),
            history: Vec::new(),
            history_cursor: None,
            history_walk: None,
            context_chips_enabled: true,
            send_to_all: None,
            can_toggle_target: false,
            pending_sends: VecDeque::new(),
            history_clear_version: 0,
            editor_generation: 0,
            next_send: 0,
            allow_broadcast_during_password: false,
            context_worktree: None,
            directories_cwd: None,
            changes_available: false,
            staged_branch: None,
            branch_draft_status: None,
            branch_draft_generation: 0,
            context_revision: 0,
            pending_shell_input: 0,
            wait_for_output: None,
            context_notice: None,
            context_write_pending: false,
            directory_change_pending: false,
            cwd_home: None,
            last_confirmed_cwd: None,
            directory_entries: Vec::new(),
            directory_list_generation:0,
            directory_error:None,
            directory_loading: false,
            directory_show_hidden: false,
            git_branch: None,
            git_detached: false,
            git_branch_list_loading:false,
            branch_request: 0,
            git_branch_list_unavailable:false,
            git_branches: Vec::new(),
            git_dirty_count: 0,
            git_additions: 0,
            git_deletions: 0,
            git_changes_loading: false,
            available_snippets: Vec::new(),
            pinned_snippet_ids: Vec::new(),
            pinned_customized: false,
            quick_drag: None,
        }
    }
}

/// Compose submits the complete block, with Enter outside the shell paste markers (`04d3-004`).
pub fn compose_payload(command: &str, bracketed_paste: bool) -> Bytes {
    let prepared = crate::broadcast_policy::build_terminal_command_payload(
        command,
        crate::broadcast_policy::CommandPayloadOptions {
            no_auto_run: false,
            multi_line_run_mode: MultiLineRunMode::Paste,
            prefer_bracketed_paste: true,
            term_bracketed_paste_mode: bracketed_paste,
            disable_bracketed_paste: false,
        },
    );
    Bytes::from(prepared.data)
}

impl ComposeState {
    pub fn sends_to_peers(&self, scope: crate::backend::BroadcastScope) -> bool {
        self.send_to_all.unwrap_or(scope != crate::backend::BroadcastScope::Off)
    }

    pub fn history_walk_entries(&self) -> &[String] {
        self.history_walk.as_deref().unwrap_or(&self.history)
    }

    pub fn edit_draft(&mut self, text: String) {
        if self.draft != text {
            self.draft = text;
            self.reset_history_walk();
        }
    }

    pub(super) fn reset_history_walk(&mut self) {
        self.history_cursor = None;
        self.history_walk = None;
        self.saved_live_draft.clear();
    }

    pub(super) fn start_send(&mut self) -> u64 {
        self.next_send = self.next_send.wrapping_add(1);
        self.pending_sends.push_back((self.next_send, ComposeSendOutcome::InFlight));
        self.reset_history_walk();
        self.next_send
    }

    pub(super) fn accepts_history_receipt(&self, id:u64)->bool {
        self.pending_sends.iter().any(|(pending, _)| *pending == id)
    }

    pub(super) fn finish_send(&mut self, id: u64, command: Option<String>) {
        if let Some((_, result)) = self.pending_sends.iter_mut().find(|(key, _)| *key == id) {
            *result = ComposeSendOutcome::Finished(command);
        }
        while matches!(self.pending_sends.front(), Some((_, ComposeSendOutcome::Finished(_)))) {
            if let Some((_, ComposeSendOutcome::Finished(Some(command)))) = self.pending_sends.pop_front() {
                self.history = append_compose_bar_history(&self.history, &command, COMPOSE_BAR_HISTORY_MAX);
            }
        }
    }

    pub(crate) fn leave_history_walk(&mut self) {
        if self.history_walk.is_some() {
            self.draft = std::mem::take(&mut self.saved_live_draft);
        }
        self.reset_history_walk();
    }

    pub fn clear_history(&mut self) {
        self.leave_history_walk();
        self.history.clear();
        self.pending_sends.clear();
        self.history_clear_version = self.history_clear_version.wrapping_add(1);
    }

    pub fn push_history(&mut self, entry: String) {
        self.history = append_compose_bar_history(&self.history, &entry, COMPOSE_BAR_HISTORY_MAX);
        self.reset_history_walk();
    }

    pub fn history_prev(&mut self) {
        let entries = self.history_walk_entries();
        let index = self.history_cursor.unwrap_or(entries.len());
        if let Some(res) = navigate_compose_bar_history(
            entries,
            index,
            &self.saved_live_draft,
            &self.draft,
            ComposeBarHistoryDirection::Up,
        ) {
            if self.history_walk.is_none() { self.history_walk = Some(self.history.clone()); }
            self.history_cursor = Some(res.index);
            self.draft = res.value;
            self.saved_live_draft = res.draft;
        }
    }

    pub fn history_next(&mut self) {
        let entries = self.history_walk_entries();
        let index = self.history_cursor.unwrap_or(entries.len());
        if let Some(res) = navigate_compose_bar_history(
            entries,
            index,
            &self.saved_live_draft,
            &self.draft,
            ComposeBarHistoryDirection::Down,
        ) {
            if res.index >= entries.len() {
                self.history_cursor = None;
                self.history_walk = None;
            } else {
                self.history_cursor = Some(res.index);
            }
            self.draft = res.value;
            self.saved_live_draft = res.draft;
        }
    }

    /// Resolve effective pinned snippets (using user's customized pins or default seed).
    pub fn resolved_pinned_snippets(&self) -> Vec<ComposeSnippet> {
        let builtins = builtin_compose_bar_snippets();
        let lookup = |id: &str| -> Option<ComposeSnippet> {
            self.available_snippets
                .iter()
                .find(|s| s.id == id)
                .or_else(|| builtins.iter().find(|b| b.id == id))
                .cloned()
        };
        let ids = self.effective_pinned_ids();
        ids.into_iter().filter_map(|id| lookup(&id)).collect()
    }

    /// Return all selectable snippets for the Manage Quick Snippets popover (vault snippets or builtins).
    pub fn manageable_snippets(&self) -> Vec<ComposeSnippet> {
        self.available_snippets.clone()
    }

    pub fn effective_pinned_ids(&self) -> Vec<String> {
        if self.pinned_customized || !self.pinned_snippet_ids.is_empty() {
            self.pinned_snippet_ids.clone()
        } else {
            resolve_compose_bar_default_seed_ids(&self.available_snippets)
        }
    }

    pub fn toggle_pin_snippet(&mut self, snippet_id: &str) {
        if !self.pinned_customized && self.pinned_snippet_ids.is_empty() {
            self.pinned_snippet_ids =
                resolve_compose_bar_default_seed_ids(&self.available_snippets);
        }
        self.pinned_customized = true;
        if let Some(pos) = self.pinned_snippet_ids.iter().position(|id| id == snippet_id) {
            self.pinned_snippet_ids.remove(pos);
        } else {
            self.pinned_snippet_ids.push(snippet_id.to_string());
        }
    }

    pub fn unpin_snippet(&mut self, snippet_id: &str) {
        if !self.pinned_customized && self.pinned_snippet_ids.is_empty() {
            self.pinned_snippet_ids =
                resolve_compose_bar_default_seed_ids(&self.available_snippets);
        }
        self.pinned_customized = true;
        self.pinned_snippet_ids.retain(|id| id != snippet_id);
    }

    pub fn reorder_pinned_snippet(&mut self, source_id: &str, target_id: &str, place_after: bool) {
        if source_id == target_id { return; }
        let mut pins = self.effective_pinned_ids();
        let Some(source) = pins.iter().position(|id| id == source_id) else { return; };
        let Some(target) = pins.iter().position(|id| id == target_id) else { return; };
        let item = pins.remove(source);
        let before = target - usize::from(source < target);
        pins.insert(before + usize::from(place_after), item);
        self.pinned_customized = true;
        self.pinned_snippet_ids = pins;
    }
}

