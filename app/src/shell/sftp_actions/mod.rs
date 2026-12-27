use super::*;
use crate::runtime::sftp_runtime::ClipboardSources;
mod display;
pub(super) use display::load_display;
use crate::chrome::sftp::interactions::{
    filter_tree_download_roots, SftpClipboardOp, SftpClipboardState,
};
use crate::chrome::sftp::state::{join_posix_path, parent_posix_path, LOCAL_FS_KEY};

fn clipboard_image_path(image: &gpui_kit::Image) -> std::io::Result<String> {
    let temp_dir = netcatty_transport::local_pty::safe_netcatty_temp_dir()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let ext = match image.format.mime_type() {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "png",
    };
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    temp_dir
        .join(format!("netcatty-paste-{stamp}-{}.{ext}", &suffix[..8]))
        .into_os_string()
        .into_string()
        .map_err(|_| std::io::Error::other("Invalid clipboard image path"))
}

// Release unsubmitted sources if staging fails, the endpoint changes, or the
// window closes before the queue can accept the batch.
#[derive(Default)]
struct PendingImages(Vec<String>);

impl Drop for PendingImages {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn stage_clipboard_images(
    paths: Vec<String>,
    images: Vec<std::sync::Arc<gpui_kit::Image>>,
) -> std::io::Result<(Vec<String>, ClipboardSources)> {
    use std::io::Write;
    let mut pending = PendingImages::default();
    for (path, image) in paths.into_iter().zip(images) {
        let mut file = std::fs::File::create_new(&path)?;
        pending.0.push(path);
        file.write_all(&image.bytes)?;
    }
    let sources = ClipboardSources::staged(&pending.0)?;
    Ok((std::mem::take(&mut pending.0), sources))
}

#[derive(Clone, Copy)]
pub(super) enum UploadSource {
    Files,
    Folder,
    TerminalDrop,
}

#[derive(Clone)]
pub(super) enum FileTransferOrigin {
    Selection,
    Download,
    Duplicate,
    Drag {
        target: SftpPaneSide,
        moving: bool,
    },
    MoveToParent,
    ExternalUpload(SftpPaneSide, UploadSource),
    Sidebar(
        String,
        std::sync::Weak<netcatty_transport::script_runner::ScriptOutputBuffer>,
        Option<UploadSource>,
    ),
    Clipboard(SftpClipboardState),
    ClipboardUpload(SftpPaneSide, Option<std::sync::Arc<ClipboardSources>>),
    MoveCopyDialog {
        request: uuid::Uuid,
        is_copy: bool,
    },
}


mod browse_reconnect;
mod downloads;
mod file_ops;
mod transfers;
mod transfer_refresh;

#[cfg(test)]
#[path = "sftp_actions_tests.rs"]
mod sftp_actions_tests;

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod capture_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod display_tests;

#[cfg(test)]
#[::core::prelude::v1::test]
fn paste_native_clipboard_image_staging_rolls_back_without_overwriting() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first.png");
    let existing = root.path().join("existing.png");
    std::fs::write(&existing, b"keep").unwrap();
    let image = std::sync::Arc::new(gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Png,
        vec![1, 2, 3],
    ));
    let result = stage_clipboard_images(
        vec![first.display().to_string(), existing.display().to_string()],
        vec![image.clone(), image],
    );
    assert!(result.is_err());
    assert!(!first.exists());
    assert_eq!(std::fs::read(existing).unwrap(), b"keep");
}
