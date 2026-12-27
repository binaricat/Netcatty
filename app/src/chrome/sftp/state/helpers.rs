use super::*;

/// Match JS String.trim for typed and pasted paths only. A programmatic
/// navigation can target a real folder whose name ends in whitespace.
pub(crate) fn trim_path_input(value: &str) -> &str {
    value.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

/// Convert a 9-bit Unix mode (`0o755`) into a 3-digit octal string (`"755"`).
pub fn chmod_mode_to_octal(mode: u16) -> String {
    let masked = mode & 0o777;
    format!("{masked:03o}")
}

/// Convert a 9-bit Unix mode (`0o755`) into symbolic `rwxr-xr-x`.
pub fn chmod_mode_to_symbolic(mode: u16) -> String {
    let m = mode & 0o777;
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let mut out = String::with_capacity(9);
    for (mask, ch) in bits {
        out.push(if (m & mask) != 0 { ch } else { '-' });
    }
    out
}

/// Parse an octal (`"755"`, `"0644"`) or symbolic (`"rwxr-xr-x"`, `"-rw-r--r--"`)
/// permission string into a 9-bit mode.
pub fn parse_permissions_to_mode(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if (trimmed.len() == 3 || trimmed.len() == 4)
        && trimmed.chars().all(|c| ('0'..='7').contains(&c))
    {
        return u16::from_str_radix(trimmed, 8).ok().map(|v| v & 0o777);
    }
    let sym = if trimmed.len() == 10 {
        &trimmed[1..]
    } else {
        trimmed
    };
    if sym.len() != 9 {
        return None;
    }
    let bytes = sym.as_bytes();
    let mut mode: u16 = 0;
    let masks: [(usize, u8, u16); 9] = [
        (0, b'r', 0o400),
        (1, b'w', 0o200),
        (2, b'x', 0o100),
        (3, b'r', 0o040),
        (4, b'w', 0o020),
        (5, b'x', 0o010),
        (6, b'r', 0o004),
        (7, b'w', 0o002),
        (8, b'x', 0o001),
    ];
    for (idx, expect, mask) in masks {
        let ch = bytes[idx];
        if ch == expect || (expect == b'x' && (ch == b's' || ch == b't')) {
            mode |= mask;
        } else if ch != b'-' && ch != b'S' && ch != b'T' {
            return None;
        }
    }
    Some(mode)
}

/// Toggle a single permission bit inside a 9-bit mode.
pub const fn toggle_chmod_bit(mode: u16, bit: u16) -> u16 {
    (mode ^ bit) & 0o777
}

pub(super) fn sort_extension_key(entry: &SftpFileEntry) -> String {
    if entry.is_navigable_dir() {
        return "folder".to_string();
    }
    entry
        .name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// Sort SFTP file entries with optional directories-first grouping.
pub fn sort_entries<T: std::borrow::Borrow<SftpFileEntry>>(
    entries: &mut [T],
    field: SftpSortField,
    order: SftpSortOrder,
    directories_first: bool,
) {
    entries.sort_by(|a, b| {
        let (a, b) = (a.borrow(), b.borrow());
        if directories_first {
            let a_dir = a.is_navigable_dir();
            let b_dir = b.is_navigable_dir();
            if a_dir != b_dir {
                return b_dir.cmp(&a_dir);
            }
        }
        // Electron uses localeCompare and stable Array.sort. Equal keys stay
        // in listing order, including in descending order and within folders.
        use netcatty_domain::collation::compare;
        let cmp = match field {
            SftpSortField::Name => compare(&a.name, &b.name),
            SftpSortField::Modified => a.modified_ts.cmp(&b.modified_ts),
            SftpSortField::Size => a.size.cmp(&b.size),
            SftpSortField::Kind => compare(&sort_extension_key(a), &sort_extension_key(b)),
            SftpSortField::Permissions => a.mode.cmp(&b.mode),
            SftpSortField::Owner => compare(&a.owner, &b.owner),
        };
        match order {
            SftpSortOrder::Asc => cmp,
            SftpSortOrder::Desc => cmp.reverse(),
        }
    });
}

pub use netcatty_sftp_core::bytes::{
    format_byte_size, format_bytes, format_file_size, format_transfer_bytes,
};

pub(super) fn capitalize_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at_word_start = true;
    for ch in text.chars() {
        if at_word_start {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        at_word_start = !ch.is_alphanumeric();
    }
    out
}

/// Electron's conflict rows use `new Date(ms).toLocaleString()` (en-US, with seconds).
pub fn format_conflict_modified(ts: u64) -> String {
    if ts == 0 {
        return "--".to_string();
    }
    chrono::DateTime::from_timestamp_millis(ts as i64)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%-m/%-d/%Y, %-I:%M:%S %p").to_string())
        .unwrap_or_else(|| "--".to_string())
}

pub(in crate::chrome::sftp) enum FileNameIssue {
    Invalid(char),
    Reserved,
}

pub(in crate::chrome::sftp) fn file_name_issue(name: &str) -> Option<FileNameIssue> {
    let name = trim_path_input(name);
    if let Some(ch) = name.chars().find(|ch| r#"/\:*?"<>|"#.contains(*ch)) {
        return Some(FileNameIssue::Invalid(ch));
    }
    let base = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && matches!(base.as_bytes()[3], b'1'..=b'9'));
    reserved.then_some(FileNameIssue::Reserved)
}

pub(super) fn validate_new_file_name(name: &str, is_folder: bool) -> Result<(), String> {
    if is_folder {
        return Ok(());
    }
    match file_name_issue(name) {
        Some(FileNameIssue::Invalid(ch)) => Err(format!("File name cannot contain '{ch}'.")),
        Some(FileNameIssue::Reserved) => Err("This name is reserved by the operating system.".into()),
        None => Ok(()),
    }
}

pub(super) fn validate_name_in_directory(directory: &str, name: &str) -> Result<(), String> {
    validate_entry_name(name)?;
    if netcatty_sftp_core::path::windows_path(directory) {
        validate_new_file_name(name, false)?;
        if name.ends_with('.') {
            return Err("A Windows file name cannot end with a period.".into());
        }
    }
    Ok(())
}

fn validate_entry_name(name: &str) -> Result<(), String> {
    let trimmed = trim_path_input(name);
    if trimmed.is_empty() {
        return Err("Name cannot be empty.".into());
    }
    if trimmed == "." || trimmed == ".." || trimmed.contains('/') {
        return Err("Name cannot contain '/' or be '.' or '..'.".into());
    }
    Ok(())
}

pub(crate) fn next_untitled_file_name(existing: &[SftpFileEntry]) -> String {
    let names: std::collections::HashSet<_> =
        existing.iter().map(|entry| entry.name.to_lowercase()).collect();
    if !names.contains("untitled.txt") {
        return "untitled.txt".into();
    }
    for suffix in 1..1000 {
        let candidate = format!("untitled ({suffix}).txt");
        if !names.contains(&candidate) {
            return candidate;
        }
    }
    format!("untitled_{}.txt", chrono::Utc::now().timestamp_millis())
}

pub(crate) fn make_tab(
    id: &str,
    label: &str,
    is_local: bool,
    host_id: Option<String>,
    fs_key: &str,
    start_path: &str,
    show_hidden: bool,
) -> SftpTabState {
    let normalized = absolute_sftp_path(start_path);
    SftpTabState {
        clipboard_connection: uuid::Uuid::new_v4(),
        browse_source: None,
        source_session_id: None,
        connect_cancel: None,
        connect_request: None,
        listing_request: None,
        before_navigation: None,
        connection_status: if is_local { ConnectionStatus::Connected } else { ConnectionStatus::Idle },
        id: id.to_string(),
        label: label.to_string(),
        is_local,
        host_id,
        fs_key: fs_key.to_string(),
        home_path: normalized.clone(),
        current_path: normalized.clone(),
        history: vec![normalized.clone()],
        history_index: 0,
        selected_names: indexmap::IndexSet::new(),
        last_selected_name: None,
        list_mouse_anchor: None,
        list_file_draft: String::new(),
        list_folder_draft: String::new(),
        tree_cache: HashMap::new(),
        tree_requests: HashMap::new(),
        tree_last_click: None,
        expanded_tree_paths: HashSet::new(),
        loading_tree_paths: HashSet::new(),
        error_tree_paths: HashSet::new(),
        selected_tree_paths: indexmap::IndexSet::new(),
        last_selected_tree_path: None,
        keyboard_focus: None,
        keyboard_range: (0, 0),
        scroll: Default::default(),
        short_scroll: Default::default(),
        drop_hint: Default::default(),
        tree_reveal: Default::default(),
        show_hidden,
        view_mode: SftpViewMode::List,
        density: SftpListDensity::Comfortable,
        encoding: SftpEncoding::Auto,
        text_encoding: "UTF-8",
        filter_focus: None,
        filter_query: String::new(),
        path_edit: None,
        path_suggestion: None,
        path_input: normalized,
        bookmark_focus: Default::default(),
        tab_focus: Default::default(),
        column_widths: Default::default(),
        sort_field: SftpSortField::Name,
        sort_order: SftpSortOrder::Asc,
        loading: false,
        reconnecting: false,
        error: None,
        connection_logs: Vec::new(),
        show_error_logs: false,
    }
}

/// Map an `SftpFileEntry` to its `SftpConflictExistingType` (`domain/sftpConflict.ts`).
pub fn entry_to_conflict_existing_type(entry: &SftpFileEntry) -> SftpConflictExistingType {
    match entry.kind {
        SftpEntryKind::Directory => SftpConflictExistingType::Directory,
        SftpEntryKind::Symlink => SftpConflictExistingType::Symlink,
        SftpEntryKind::File => SftpConflictExistingType::File,
    }
}

/// Official `getSelectedTransferSources` (`SftpPaneFileList.tsx:304-319`):
/// if `entry_name` is already in `tab.selected_names`, return all selected entries
/// (excluding `".."`), otherwise return `[entry_name]`.
pub fn get_selected_transfer_sources(tab: &SftpTabState, entry_name: &str) -> Vec<String> {
    if entry_name == ".." {
        return Vec::new();
    }
    if tab.view_mode == SftpViewMode::List
        && tab.selected_names.contains(entry_name)
        && tab.selected_names.len() > 1
    {
        tab.selected_names
            .iter()
            .filter(|n| n.as_str() != "..")
            .cloned()
            .collect()
    } else {
        vec![entry_name.to_string()]
    }
}


/// Parse an octal permission string such as `"755"` or `"0755"` into `0..=0o777`.
pub fn parse_chmod_octal(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 4 {
        return None;
    }
    if !trimmed.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return None;
    }
    // Require 3 octal digits (or 4 with a leading zero like "0755") so typing "7" mid-edit
    // does not unexpectedly overwrite the full permission mode before the user finishes.
    if trimmed.len() < 3 {
        return None;
    }
    let val = u16::from_str_radix(trimmed, 8).ok()?;
    (val <= 0o777).then_some(val)
}

