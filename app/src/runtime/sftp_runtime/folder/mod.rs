use super::*;
use crate::runtime::settings_runtime::SettingsRuntime;
use futures::stream::{FuturesUnordered, StreamExt};
use netcatty_domain::models::AppSettings;
use netcatty_transport::local_pty::safe_netcatty_temp_dir;
use netcatty_transport::sftp::compressed_upload::{
    build_remote_archive_path, compress_folder_to_tar_gz, extract_compressed_upload_atomic,
    probe_remote_tar_available, same_host_copy_directory, ExtractionOutcome,
};
use netcatty_transport::sftp::packed_download::{
    build_remote_packed_tar_command, extract_packed_archive_staged,
    probe_remote_packed_download, publish_packed_archive, PackedDownloadProbe,
    PackedPublishOutcome, PackedStageOutcome, PACKED_IDLE_TIMEOUT, PACKED_OPEN_TIMEOUT,
};
use std::sync::LazyLock;
use tokio::sync::watch;


mod packed;
mod recursive_copy;
mod restore_manifest;

pub use packed::PackedDownloadOutcome;
pub(super) use packed::{FolderStart, park_child, transfer_direction};
#[allow(unused_imports)]
use self::packed::*;

#[cfg(test)]
#[path = "folder_tests.rs"]
mod folder_tests;
