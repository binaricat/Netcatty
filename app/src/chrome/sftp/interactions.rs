//! SFTP bookmarks persistence, tree-path reducer,
//! same-pane paste guard, SFTP keyboard shortcut resolver, archive selection
//! validation, and upload menu helpers.
//!
//! 1:1 Rust port of official Netcatty modules:
//! - `components/sftp/hooks/useGlobalSftpBookmarks.ts` + `useSftpBookmarks.ts`
//! - `components/sftp/sftpTreePathsReducer.ts` + `useSftpPaneTreeContextMenu.tsx` (`downloadRoots`)
//! - `components/sftp/copyToOtherPane.ts` + `samePanePaste.ts`
//! - `components/sftp/hooks/useSftpKeyboardShortcuts.ts`
//! - `components/sftp/sftpUploadMenu.ts`
//! - `domain/sftpArchiveCreation.ts`

#![allow(dead_code)]

use std::collections::HashSet;

use crate::chrome::sftp::state::{
    SftpArchiveFormat, SftpBookmark, SftpEntryKind, SftpFileEntry, SftpPaneSide, join_posix_path,
    absolute_sftp_path, parent_posix_path,
};

// ---------------------------------------------------------------------------
// 1. Persistent Global & Per-Host SFTP Bookmarks (`useGlobalSftpBookmarks.ts`, `useSftpBookmarks.ts`)
// ---------------------------------------------------------------------------

fn bookmark_text(text: &str) -> &str {
    text.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

pub fn new_bookmark_id(global: bool) -> String {
    let prefix = if global { "gbm" } else { "bm" };
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let nonce = uuid::Uuid::new_v4().as_u128();
    let suffix: String = (0..4)
        .map(|i| char::from_digit(((nonce >> (i * 16)) % 36u128) as u32, 36).unwrap())
        .collect();
    format!("{prefix}-{timestamp}-{suffix}")
}

// The label follows Electron's getSftpBookmarkLabel. Trimming the saved
// path itself would break navigation to names ending in whitespace.
fn bookmark_label(path: &str) -> &str {
    let path = bookmark_text(path);
    if matches!(path.as_bytes(), [drive, b':'] | [drive, b':', b'/' | b'\\'] if drive.is_ascii_alphabetic()) {
        return path;
    }
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path)
}

pub fn create_sftp_bookmark(id: String, path: &str, global: bool) -> SftpBookmark {
    SftpBookmark {
        id,
        label: bookmark_label(path).to_owned(),
        path: absolute_sftp_path(path),
        global,
    }
}

pub fn rename_sftp_bookmark(bookmarks: &mut [SftpBookmark], id: &str, label: &str) {
    let trimmed = bookmark_text(label);
    if trimmed.is_empty() {
        return;
    }
    for bm in bookmarks.iter_mut().filter(|b| b.id == id) {
        bm.label = trimmed.to_string();
    }
}

pub fn move_sftp_bookmark(bookmarks: &mut Vec<SftpBookmark>, from_id: &str, to_id: &str) {
    if from_id == to_id {
        return;
    }
    let Some(from_idx) = bookmarks.iter().position(|b| b.id == from_id) else {
        return;
    };
    let Some(to_idx) = bookmarks.iter().position(|b| b.id == to_id) else {
        return;
    };
    let item = bookmarks.remove(from_idx);
    bookmarks.insert(to_idx, item);
}

// ---------------------------------------------------------------------------
// 3. Tree Paths Reducer & Multi-Select Download Roots (`sftpTreePathsReducer.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreePathsState {
    pub expanded_paths: HashSet<String>,
    pub loading_paths: HashSet<String>,
    pub error_paths: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreePathsAction {
    StartLoading(String),
    FinishLoading(String),
    LoadError(String),
    Expand(String),
    Collapse(String),
    Reset,
}

impl TreePathsState {
    pub fn apply(&mut self, action: TreePathsAction) {
        match action {
            TreePathsAction::StartLoading(path) => {
                let p = absolute_sftp_path(&path);
                self.loading_paths.insert(p.clone());
                self.error_paths.remove(&p);
            }
            TreePathsAction::FinishLoading(path) => {
                let p = absolute_sftp_path(&path);
                self.loading_paths.remove(&p);
            }
            TreePathsAction::LoadError(path) => {
                let p = absolute_sftp_path(&path);
                self.loading_paths.remove(&p);
                self.error_paths.insert(p);
            }
            TreePathsAction::Expand(path) => {
                let p = absolute_sftp_path(&path);
                self.expanded_paths.insert(p);
            }
            TreePathsAction::Collapse(path) => {
                let p = absolute_sftp_path(&path);
                self.expanded_paths.remove(&p);
            }
            TreePathsAction::Reset => {
                self.expanded_paths.clear();
                self.loading_paths.clear();
                self.error_paths.clear();
            }
        }
    }
}

/// Keep local files even when a selected parent will be rejected as a
/// directory. Never pass synthetic navigation entries to a save dialog.
pub(crate) fn download_entries(paths: &[String]) -> indexmap::IndexSet<String> {
    paths.iter()
        .filter(|p| matches!(netcatty_sftp_core::path::path_leaf(p), Some(name) if !name.is_empty() && name != "." && name != ".."))
        .map(|p| absolute_sftp_path(p))
        .collect()
}

/// Official `downloadRoots` (`useSftpPaneTreeContextMenu.tsx:18-34`):
/// filters out `".."` and removes descendants whose ancestor directory is already
/// in the selection so folders aren't downloaded twice.
pub fn filter_tree_download_roots(paths: &[String]) -> Vec<String> {
    let set = download_entries(paths);
    let mut out = Vec::new();
    for path in &set {
        let mut cursor = path.clone();
        let mut covered_by_ancestor = false;
        loop {
            let parent = parent_posix_path(&cursor);
            if parent == cursor {
                break;
            }
            if set.contains(parent.as_str()) {
                covered_by_ancestor = true;
                break;
            }
            cursor = parent;
        }
        if !covered_by_ancestor {
            out.push(path.clone());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 4. Same-Pane Paste Guard & Copy-to-Other-Pane (`copyToOtherPane.ts`, `samePanePaste.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpClipboardOp {
    Copy,
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpClipboardEntry {
    pub name: String,
    pub full_path: String,
    pub is_directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpClipboardState {
    pub(crate) source_connection: uuid::Uuid,
    pub op: SftpClipboardOp,
    pub source_side: SftpPaneSide,
    pub source_fs_key: String,
    pub source_dir: String,
    pub entries: Vec<SftpClipboardEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamePanePasteResolution {
    Allow,
    BlockIntoSource,
    BlockSameFolder,
}

/// Official `resolveSamePanePasteAction` (`copyToOtherPane.test.ts:67-151`):
/// - Blocks cutting into the exact same source folder (`BlockSameFolder`).
/// - Blocks copying or cutting a directory into itself or any descendant (`BlockIntoSource`).
/// - Allows copying files into their own folder (duplicate) and copying/cutting
///   directories into siblings (e.g. `/a/docs` -> `/a/docsx`).
pub fn resolve_same_pane_paste_action(
    op: SftpClipboardOp,
    source_path: &str,
    target_path: &str,
    entries: &[SftpClipboardEntry],
) -> SamePanePasteResolution {
    let norm_src = absolute_sftp_path(source_path);
    let norm_dst = absolute_sftp_path(target_path);

    for entry in entries {
        if entry.is_directory {
            let dir_path = if entry.full_path.is_empty() {
                join_posix_path(&norm_src, &entry.name)
            } else {
                absolute_sftp_path(&entry.full_path)
            };
            let separator = netcatty_sftp_core::path::path_separator(&dir_path);
            let prefix = format!("{}{separator}", dir_path.trim_end_matches(separator));
            // Parent components can traverse a symlink. The runtime compares physical
            // locations before modifying any entries when containment is ambiguous.
            let ambiguous = [&dir_path, &norm_dst].iter().any(|path| path.split(separator).any(|part| part == ".."));
            if norm_dst == dir_path || (!ambiguous && norm_dst.starts_with(&prefix)) {
                return SamePanePasteResolution::BlockIntoSource;
            }
        }
    }

    if op == SftpClipboardOp::Cut && norm_src == norm_dst {
        return SamePanePasteResolution::BlockSameFolder;
    }

    SamePanePasteResolution::Allow
}

// ---------------------------------------------------------------------------
// 5. SFTP Keyboard Shortcut Resolver (`useSftpKeyboardShortcuts.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpShortcutCommand {
    MoveSelectionUp { extend: bool },
    MoveSelectionDown { extend: bool },
    SelectAll,
    Open,
    GoParent,
    EnterSelectedDirectory,
    Copy,
    Cut,
    Paste,
    Rename,
    Delete,
    NewFolder,
    Refresh,
    FocusFilter,
    DismissOverlay,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SftpKeyModifiers {
    pub primary: bool, // Cmd on macOS, Ctrl on Win/Linux
    pub shift: bool,
    pub alt: bool,
}

/// Resolve a keyboard event inside the SFTP workspace (`useSftpKeyboardShortcuts.ts`):
/// - Essential navigation keys (`Enter` -> Open, `Backspace` -> GoParent) stay active
///   even when `hotkeys_disabled == true` (`sftp-645`).
/// - Suppressed while editing text inputs (except `Escape`), or while a modal is open.
pub fn resolve_sftp_shortcut(
    key: &str,
    mods: SftpKeyModifiers,
    has_modal: bool,
    has_popover: bool,
    is_editing_input: bool,
    hotkeys_disabled: bool,
) -> Option<SftpShortcutCommand> {
    if key == "escape" {
        if has_popover || has_modal {
            return Some(SftpShortcutCommand::DismissOverlay);
        }
        return None;
    }

    if has_modal || has_popover || is_editing_input {
        return None;
    }

    // Essential navigation keys stay active even when hotkeyScheme === "disabled"
    if !mods.primary && !mods.alt {
        match key {
            "enter" => return Some(SftpShortcutCommand::Open),
            "backspace" => return Some(SftpShortcutCommand::GoParent),
            "up" => {
                return Some(SftpShortcutCommand::MoveSelectionUp {
                    extend: mods.shift,
                });
            }
            "down" => {
                return Some(SftpShortcutCommand::MoveSelectionDown {
                    extend: mods.shift,
                });
            }
            _ => {}
        }
    }

    if hotkeys_disabled {
        return None;
    }

    if mods.primary && !mods.alt {
        match key {
            "a" => return Some(SftpShortcutCommand::SelectAll),
            "c" => return Some(SftpShortcutCommand::Copy),
            "x" => return Some(SftpShortcutCommand::Cut),
            "v" => return Some(SftpShortcutCommand::Paste),
            "f" => return Some(SftpShortcutCommand::FocusFilter),
            "r" => return Some(SftpShortcutCommand::Refresh),
            "n" if mods.shift => return Some(SftpShortcutCommand::NewFolder),
            "backspace" => return Some(SftpShortcutCommand::Delete),
            _ => {}
        }
    }

    if !mods.primary && !mods.alt && !mods.shift {
        match key {
            "f2" => return Some(SftpShortcutCommand::Rename),
            "delete" => return Some(SftpShortcutCommand::Delete),
            "f5" => return Some(SftpShortcutCommand::Refresh),
            _ => {}
        }
    }

    None
}

// ---------------------------------------------------------------------------
// 6. Archive Selection & Name Validation (`domain/sftpArchiveCreation.ts`)
// ---------------------------------------------------------------------------

pub use netcatty_sftp_core::archive::prepare_sftp_archive_selection;
#[cfg(test)]
use netcatty_sftp_core::archive::normalize_archive_source_path;

pub fn validate_sftp_archive_name(name: &str, format: SftpArchiveFormat) -> Option<&'static str> {
    if super::state::trim_path_input(name).is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains('\r')
        || name.contains('\n')
    {
        return Some("sftp.archive.invalidName");
    }
    let suffix = format.extension();
    if !name.to_ascii_lowercase().ends_with(suffix) || name.len() <= suffix.len() {
        return Some("sftp.archive.invalidExtension");
    }
    None
}

// ---------------------------------------------------------------------------
// 7. Upload Context Menu Helpers (`components/sftp/sftpUploadMenu.ts`)
// ---------------------------------------------------------------------------

pub(super) struct UploadMenu {
    pub target_dir: String,
    pub files_label: &'static str,
    pub folder_label: &'static str,
    pub alternative: Option<netcatty_sftp_core::UploadDestination>,
}

/// Both native pickers are always available on a remote pane. A file row in
/// a tree may belong to a different directory than the current pane root.
pub(super) fn upload_menu(
    tab: &super::state::SftpTabState,
    entry: Option<&SftpFileEntry>,
    entry_path: &str,
) -> Option<UploadMenu> {
    if tab.is_local {
        return None;
    }
    let entry = entry.filter(|e| !e.name.is_empty() && e.name != "..");
    let current_dir = tab.toolbar_display_path();
    let alternative = entry.and_then(|entry| {
        let tree = tab.view_mode == super::state::SftpViewMode::Tree;
        let entry_path = if tree { entry_path.to_owned() } else { join_posix_path(current_dir, &entry.name) };
        netcatty_sftp_core::upload_destination(current_dir, &entry_path, entry.is_navigable_dir(), tree)
    });
    Some(UploadMenu {
        target_dir: current_dir.to_owned(),
        files_label: netcatty_sftp_core::get_sftp_upload_files_label_key(alternative.is_some()),
        folder_label: netcatty_sftp_core::get_sftp_upload_folder_label_key(alternative.is_some()),
        alternative,
    })
}

pub fn entry_kind_is_dir_or_symlink_dir(kind: SftpEntryKind, symlink_is_dir: bool) -> bool {
    kind == SftpEntryKind::Directory || (kind == SftpEntryKind::Symlink && symlink_is_dir)
}

// ---------------------------------------------------------------------------
// Ported Official Unit Tests (`*.test.ts` parity)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmark_labels_preserve_roots_and_trim_only_display_text() {
        for (path, expected) in [("/", "/"), (r"C:\", r"C:\"), ("C:/", "C:/"),
            (r"\\server\share\logs", "logs"), ("/srv/test ", "test")] {
            let bookmark = create_sftp_bookmark("id".into(), path, false);
            assert_eq!(bookmark.label, expected);
            assert_eq!(bookmark.path, absolute_sftp_path(path));
        }
        assert_eq!(bookmark_label("/logs\u{feff}"), "logs");
        assert_eq!(bookmark_label("/logs\u{85}"), "logs\u{85}");
    }

    #[test]
    fn bookmarks_rename_and_reorder_ignore_missing_ids_and_blank_labels() {
        let mut entries = vec![
            create_sftp_bookmark("g1".into(), "/var/log", true),
            create_sftp_bookmark("g2".into(), "/etc/nginx", true),
        ];
        let original = entries.clone();
        move_sftp_bookmark(&mut entries, "missing", "g1");
        move_sftp_bookmark(&mut entries, "g1", "missing");
        move_sftp_bookmark(&mut entries, "g1", "g1");
        rename_sftp_bookmark(&mut entries, "g2", " \u{feff} ");
        assert_eq!(entries, original);
        rename_sftp_bookmark(&mut entries, "g2", "\u{feff} Nginx Configs ");
        move_sftp_bookmark(&mut entries, "g2", "g1");
        assert_eq!(entries[0].label, "Nginx Configs");
        assert_eq!(entries[1].label, "log");
    }

    #[test]
    fn upload_menu_defaults_to_current_directory_and_names_other_targets() {
        use crate::chrome::sftp::state::{SftpViewMode, SftpWorkspaceState};

        let mut state = SftpWorkspaceState::seeded_for_test();
        let local = state.left.active_tab().unwrap();
        let mut entry = state.raw_entries(&local.fs_key, &local.current_path)[0].clone();
        assert!(upload_menu(local, Some(&entry), "/local").is_none());
        assert!(upload_menu(local, None, "").is_none());

        let tab = state.right.active_tab_mut().unwrap();
        tab.current_path = "/srv".into();
        for view in [SftpViewMode::List, SftpViewMode::Tree] {
            tab.view_mode = view;
            let root = if view == SftpViewMode::Tree { "/srv/sub" } else { "/srv" };
            let background = upload_menu(tab, None, "").unwrap();
            assert_eq!(background.target_dir, "/srv");
            assert_eq!(background.files_label, "sftp.context.uploadFiles");
            assert_eq!(background.folder_label, "sftp.context.uploadFolder");
            for (kind, link_dir, name, here) in [
                (SftpEntryKind::Directory, false, "..", false),
                (SftpEntryKind::Directory, false, "docs", true),
                (SftpEntryKind::File, false, "readme", false),
                (SftpEntryKind::Symlink, true, "dir-link", true),
                (SftpEntryKind::Symlink, false, "file-link", false),
            ] {
                entry.name = name.into();
                entry.kind = kind;
                entry.symlink_is_dir = link_dir;
                let path = format!("{root}/{name}");
                let menu = upload_menu(tab, Some(&entry), &path).unwrap();
                let expected = if name == ".." { "/srv" } else if here { &path } else { root };
                assert_eq!(menu.target_dir, "/srv");
                assert_eq!(menu.alternative.as_ref().map(|d| d.path.as_str()), (expected != "/srv").then_some(expected));
                assert_eq!(menu.files_label.ends_with("CurrentDir"), expected != "/srv");
                assert_eq!(menu.folder_label.ends_with("CurrentDir"), expected != "/srv");
            }
        }
    }

    #[test]
    fn tree_paths_reducer_transitions_and_download_roots_dedup() {
        let mut st = TreePathsState::default();
        st.apply(TreePathsAction::StartLoading("/srv/app".into()));
        assert!(st.loading_paths.contains("/srv/app"));
        st.apply(TreePathsAction::LoadError("/srv/app".into()));
        assert!(!st.loading_paths.contains("/srv/app"));
        assert!(st.error_paths.contains("/srv/app"));
        st.apply(TreePathsAction::StartLoading("/srv/app".into()));
        assert!(!st.error_paths.contains("/srv/app"));
        st.apply(TreePathsAction::FinishLoading("/srv/app".into()));
        st.apply(TreePathsAction::Expand("/srv/app".into()));
        assert!(st.expanded_paths.contains("/srv/app"));
        st.apply(TreePathsAction::Collapse("/srv/app".into()));
        assert!(!st.expanded_paths.contains("/srv/app"));

        let roots = filter_tree_download_roots(&[
            "/srv/app".into(),
            "/srv/app/nested/file.txt".into(),
            "/srv/other.txt".into(),
            "/srv/..".into(),
        ]);
        assert_eq!(roots, vec!["/srv/app", "/srv/other.txt"]);
    }

    #[test]
    fn same_pane_paste_action_blocks_dir_into_self_or_descendant_and_cut_same_folder() {
        let dir_entries = vec![SftpClipboardEntry {
            name: "docs".into(),
            full_path: "/a/docs".into(),
            is_directory: true,
        }];
        assert_eq!(
            resolve_same_pane_paste_action(SftpClipboardOp::Copy, "/a", "/a/docs", &dir_entries),
            SamePanePasteResolution::BlockIntoSource
        );
        assert_eq!(
            resolve_same_pane_paste_action(SftpClipboardOp::Copy, "/a", "/a/docs/sub/deep", &dir_entries),
            SamePanePasteResolution::BlockIntoSource
        );
        assert_eq!(
            resolve_same_pane_paste_action(SftpClipboardOp::Cut, "/a", "/a/docs/sub", &dir_entries),
            SamePanePasteResolution::BlockIntoSource
        );
        assert_eq!(
            resolve_same_pane_paste_action(SftpClipboardOp::Copy, "/a", "/a/docsx", &dir_entries),
            SamePanePasteResolution::Allow
        );

        let file_entries = vec![SftpClipboardEntry {
            name: "report.txt".into(),
            full_path: "/home/user/report.txt".into(),
            is_directory: false,
        }];
        assert_eq!(
            resolve_same_pane_paste_action(
                SftpClipboardOp::Copy,
                "/home/user",
                "/home/user",
                &file_entries
            ),
            SamePanePasteResolution::Allow
        );
        assert_eq!(
            resolve_same_pane_paste_action(
                SftpClipboardOp::Cut,
                "/home/user",
                "/home/user/",
                &file_entries
            ),
            SamePanePasteResolution::BlockSameFolder
        );
    }

    #[test]
    fn sftp_keyboard_shortcuts_keep_enter_backspace_when_hotkeys_disabled() {
        assert_eq!(
            resolve_sftp_shortcut("enter", SftpKeyModifiers::default(), false, false, false, true),
            Some(SftpShortcutCommand::Open)
        );
        assert_eq!(
            resolve_sftp_shortcut("backspace", SftpKeyModifiers::default(), false, false, false, true),
            Some(SftpShortcutCommand::GoParent)
        );
        assert_eq!(
            resolve_sftp_shortcut(
                "c",
                SftpKeyModifiers { primary: true, ..Default::default() },
                false,
                false,
                false,
                true,
            ),
            None
        );
        assert_eq!(
            resolve_sftp_shortcut(
                "f",
                SftpKeyModifiers { primary: true, ..Default::default() },
                false,
                false,
                false,
                false,
            ),
            Some(SftpShortcutCommand::FocusFilter)
        );
        assert_eq!(
            resolve_sftp_shortcut(
                "down",
                SftpKeyModifiers { shift: true, ..Default::default() },
                false,
                false,
                false,
                false,
            ),
            Some(SftpShortcutCommand::MoveSelectionDown { extend: true })
        );
        assert_eq!(
            resolve_sftp_shortcut("escape", SftpKeyModifiers::default(), false, true, true, false),
            Some(SftpShortcutCommand::DismissOverlay)
        );
    }

    #[test]
    fn archive_source_path_validation_rejects_traversal_and_control_chars() {
        assert_eq!(
            prepare_sftp_archive_selection(&[]),
            Err("sftp.archive.invalidSelection")
        );
        for bad in [
            "relative/path",
            "/",
            "/a/../b",
            "/a/./b",
            "/a\\b",
            "C:\\data",
            "/a\0b",
            "/a\nb",
            "/a\rb",
        ] {
            assert_eq!(
                normalize_archive_source_path(bad),
                Err("sftp.archive.invalidSelection"),
                "must reject {bad:?}"
            );
            assert_eq!(
                prepare_sftp_archive_selection(&[bad.to_string()]),
                Err("sftp.archive.invalidSelection"),
                "selection must reject {bad:?}"
            );
        }
        assert_eq!(normalize_archive_source_path("/srv//app/").unwrap(), "/srv/app");

        let prepared = prepare_sftp_archive_selection(&[
            "/srv/app/release.tar.gz".into(),
        ])
        .unwrap();
        assert_eq!(prepared.directory, "/srv/app");
        assert_eq!(prepared.paths, vec!["release.tar.gz"]);
        assert_eq!(prepared.default_name, "release.tar.gz-archive");

        assert_eq!(validate_sftp_archive_name(" \u{feff}", SftpArchiveFormat::Zip), Some("sftp.archive.invalidName"));
        assert_eq!(validate_sftp_archive_name("\u{85}", SftpArchiveFormat::Zip), Some("sftp.archive.invalidExtension"));
        assert!(validate_sftp_archive_name("bundle.zip", SftpArchiveFormat::Zip).is_none());
        assert!(validate_sftp_archive_name(".zip", SftpArchiveFormat::Zip).is_some());
        assert!(validate_sftp_archive_name("a/b.zip", SftpArchiveFormat::Zip).is_some());
    }
}
