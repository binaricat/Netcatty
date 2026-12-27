//! SFTP path, directory-following and transfer rules without UI or transport dependencies.

pub mod archive;
pub mod bytes;
pub mod follow_cwd;
pub mod path;
pub mod transfer_center;

/// Returns the i18n label key for the SFTP context-menu "Upload Files" action (`sftp-803`).
pub const fn get_sftp_upload_files_label_key(is_folder_or_empty: bool) -> &'static str {
    if is_folder_or_empty {
        "sftp.context.uploadFilesHere"
    } else {
        "sftp.context.uploadFiles"
    }
}

/// Returns the i18n label key for the SFTP context-menu "Upload Folder" action (`sftp-803`).
pub const fn get_sftp_upload_folder_label_key(is_folder_or_empty: bool) -> &'static str {
    if is_folder_or_empty {
        "sftp.context.uploadFolderHere"
    } else {
        "sftp.context.uploadFolder"
    }
}

#[cfg(test)]
mod upload_menu_tests {
    use super::*;

    #[test]
    fn sftp803_upload_menu_label_keys_switch_for_folder_and_empty_targets() {
        assert_eq!(get_sftp_upload_files_label_key(true), "sftp.context.uploadFilesHere");
        assert_eq!(get_sftp_upload_files_label_key(false), "sftp.context.uploadFiles");
        assert_eq!(get_sftp_upload_folder_label_key(true), "sftp.context.uploadFolderHere");
        assert_eq!(get_sftp_upload_folder_label_key(false), "sftp.context.uploadFolder");
    }
}
