//! SFTP path, directory-following and transfer rules without UI or transport dependencies.

pub mod archive;
pub mod bytes;
pub mod follow_cwd;
pub mod path;
pub mod transfer_center;

/// Returns the i18n label key for the SFTP context-menu "Upload Files" action (`sftp-803`).
pub const fn get_sftp_upload_files_label_key(has_alternative: bool) -> &'static str {
    if has_alternative {
        "sftp.context.uploadFilesToCurrentDir"
    } else {
        "sftp.context.uploadFiles"
    }
}

/// Returns the i18n label key for the SFTP context-menu "Upload Folder" action (`sftp-803`).
pub const fn get_sftp_upload_folder_label_key(has_alternative: bool) -> &'static str {
    if has_alternative {
        "sftp.context.uploadFolderToCurrentDir"
    } else {
        "sftp.context.uploadFolder"
    }
}

/// Explicit alternative to the current-directory upload actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadDestination {
    pub path: String,
    pub display_name: String,
}

pub fn upload_destination(
    current_dir: &str,
    entry_path: &str,
    is_directory: bool,
    tree: bool,
) -> Option<UploadDestination> {
    let path = if is_directory {
        entry_path.to_owned()
    } else if tree {
        path::parent_posix_path(entry_path)
    } else {
        return None;
    };
    if path == current_dir {
        return None;
    }
    let name = path::path_leaf(&path).unwrap_or(&path);
    Some(UploadDestination {
        display_name: upload_target_name(name),
        path,
    })
}

pub fn upload_target_name(name: &str) -> String {
    const LIMIT: usize = 28;
    if name.chars().count() <= LIMIT {
        return name.to_owned();
    }
    let mut label: String = name.chars().take(LIMIT - 1).collect();
    label.push('…');
    label
}

#[cfg(test)]
mod upload_menu_tests {
    use super::*;

    #[test]
    fn upload_menu_labels_distinguish_current_directory_when_alternative_exists() {
        assert_eq!(get_sftp_upload_files_label_key(true), "sftp.context.uploadFilesToCurrentDir");
        assert_eq!(get_sftp_upload_files_label_key(false), "sftp.context.uploadFiles");
        assert_eq!(get_sftp_upload_folder_label_key(true), "sftp.context.uploadFolderToCurrentDir");
        assert_eq!(get_sftp_upload_folder_label_key(false), "sftp.context.uploadFolder");
    }
    #[test]
    fn explicit_upload_target_keeps_full_path_and_bounds_only_label() {
        let root = upload_destination("/", "/var", true, false).unwrap();
        assert_eq!(root.path, "/var");
        assert_eq!(root.display_name, "var");
        assert_eq!(upload_destination("/", "/readme", false, false), None);
        assert_eq!(upload_destination("/var", "/var/a.txt", false, true), None);
        assert_eq!(upload_destination("/", "/var/a.txt", false, true).unwrap(), root);
        let name = "📦".repeat(40);
        let full = format!("/{name}");
        let long = upload_destination("/", &full, true, true).unwrap();
        assert_eq!(long.path, full);
        assert_eq!(long.display_name.chars().count(), 28);
        assert!(long.display_name.ends_with('…'));
    }
}
