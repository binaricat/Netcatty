use super::{UploadSource, UploadSummary};
use crate::chrome::overlays::{toast_error, toast_info, toast_success, toast_warning};
use netcatty_sftp_core::path::path_leaf;
use netcatty_ui::i18n::Messages;

/// Electron reportSftpUploadResults. Keep the directory that the user
/// approved, even if the terminal changes directory during the upload.
pub(super) struct UploadNotice {
    folder: Option<String>,
    target: Option<String>,
}

impl UploadNotice {
    pub(super) fn new(via: UploadSource, directory: &str, paths: &[String]) -> Self {
        Self {
            folder: match (via, paths) {
                (UploadSource::Folder, [path]) => Some(
                    path.rsplit(['/', '\\'])
                        .find(|part| !part.is_empty())
                        .unwrap_or(path)
                        .to_owned(),
                ),
                _ => None,
            },
            target: (matches!(via, UploadSource::TerminalDrop) && !directory.is_empty())
                .then(|| directory.to_owned()),
        }
    }

    pub(super) fn notify(
        self,
        result: UploadSummary,
        errors: &mut Vec<(String, String)>,
        m: Messages,
    ) {
        let title = || Some("SFTP".to_owned());
        let with_target = |message: String| match &self.target {
            Some(dir) => format!("{message} ({dir})"),
            None => message,
        };
        for warning in result.warnings.into_iter().filter(|w| !w.is_empty()) {
            let prefix = crate::chrome::sftp::RETAINED_STAGE;
            let message = warning
                .strip_prefix(prefix)
                .and_then(|suffix| suffix.strip_prefix(':'))
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
                .map(|id| {
                    m.format(
                        prefix,
                        &[(
                            "stage",
                            &format!(".netcatty-compress-{}.stage", id.simple()),
                        )],
                    )
                })
                .unwrap_or(warning);
            toast_warning(message, title());
        }
        if result.cancelled {
            // The caller also uses these errors for the sidebar and status banner.
            // A cancelled batch must report only cleanup warnings and cancellation.
            errors.clear();
            toast_info(m.text("sftp.upload.cancelled"), title());
            return;
        }
        if !errors.is_empty() {
            for (path, error) in errors.iter() {
                let name = path_leaf(path)
                    .filter(|leaf| !leaf.is_empty())
                    .unwrap_or_else(|| m.text("sftp.upload"));
                let reason = if error.is_empty() { "" } else { " - " };
                toast_error(
                    format!(
                        "{}: {name}{reason}{error}",
                        m.text("sftp.error.uploadFailed")
                    ),
                    title(),
                );
            }
            if result.completed > 0 {
                toast_info(
                    with_target(m.format(
                        "sftp.upload.partialSuccess",
                        &[
                            ("success", &result.completed.to_string()),
                            ("failed", &errors.len().to_string()),
                        ],
                    )),
                    title(),
                );
            }
            return;
        }
        let message = match (result.completed, self.folder) {
            (0, _) => {
                toast_info(m.text("sftp.upload.noFiles"), title());
                return;
            }
            (_, Some(folder)) => format!("{}: {folder}", m.text("sftp.uploadFolder")),
            (1, _) => format!(
                "{}: {}",
                m.text("sftp.upload"),
                result.name.unwrap_or_default()
            ),
            (n, _) => format!("{}: {n}", m.text("sftp.uploadFiles")),
        };
        toast_success(with_target(message), title());
    }
}

#[cfg(test)]
#[test]
fn external_upload_notices_distinguish_terminal_destination_partial_cancel_and_empty() {
    use crate::chrome::overlays::{ToastHub, ToastKind::*};
    let hub = ToastHub::global();
    let report =
        |via, completed, cancelled, warnings, errors: &[(String, String)], locale: &str| {
            let notice = UploadNotice::new(via, "/srv/uploads", &["/local/docs".into()]);
            let mut pending = errors.to_vec();
            notice.notify(
                UploadSummary {
                    completed,
                    cancelled,
                    warnings,
                    name: Some("file".into()),
                },
                &mut pending,
                Messages::for_locale(locale),
            );
            assert_eq!(pending.as_slice(), if cancelled { &[] } else { errors });
            hub.snapshot()
                .into_iter()
                .map(|item| {
                    hub.dismiss(&item.id);
                    assert_eq!(item.title.as_deref(), Some("SFTP"));
                    (item.kind, item.message)
                })
                .collect::<Vec<_>>()
        };
    let failure = [("/local/fail".into(), "Denied".into())];
    assert_eq!(
        report(UploadSource::TerminalDrop, 1, false, vec![], &failure, "en"),
        [
            (Error, "Upload failed: fail - Denied".into()),
            (Info, "Uploaded 1 file(s); 1 failed (/srv/uploads)".into())
        ]
    );
    assert_eq!(
        report(
            UploadSource::TerminalDrop,
            1,
            false,
            vec!["Cleanup".into()],
            &[],
            "en"
        ),
        [
            (Warning, "Cleanup".into()),
            (Success, "Upload: file (/srv/uploads)".into())
        ]
    );
    assert_eq!(
        report(UploadSource::Files, 2, false, vec![], &[], "en"),
        [(Success, "Upload files: 2".into())]
    );
    assert_eq!(
        report(UploadSource::Folder, 2, false, vec![], &[], "zh-CN"),
        [(Success, "上传文件夹: docs".into())]
    );
    assert_eq!(
        report(UploadSource::Folder, 0, false, vec![], &[], "en"),
        [(Info, "No files to upload".into())]
    );
    assert_eq!(
        report(
            UploadSource::Files,
            1,
            true,
            vec![String::new(), "Cleanup".into()],
            &failure,
            "en"
        ),
        [
            (Warning, "Cleanup".into()),
            (Info, "Upload cancelled".into())
        ]
    );
}

#[cfg(test)]
#[test]
fn external_upload_notices_keep_failure_order_and_skip_empty_target() {
    use crate::chrome::overlays::{ToastHub, ToastKind::*};
    let hub = ToastHub::global();
    let notice = UploadNotice::new(UploadSource::TerminalDrop, "", &[]);
    let mut errors = vec![
        ("/tmp/b".into(), "Denied".into()),
        (String::new(), String::new()),
    ];
    notice.notify(
        UploadSummary {
            completed: 2,
            warnings: vec!["Cleanup".into()],
            ..Default::default()
        },
        &mut errors,
        Messages::for_locale("en"),
    );
    let items = hub.snapshot();
    assert_eq!(
        items
            .iter()
            .map(|item| (item.kind, item.message.as_str()))
            .collect::<Vec<_>>(),
        [
            (Warning, "Cleanup"),
            (Error, "Upload failed: b - Denied"),
            (Error, "Upload failed: Upload"),
            (Info, "Uploaded 2 file(s); 2 failed"),
        ]
    );
}

#[cfg(test)]
#[test]
fn external_upload_notices_use_picker_folder_name_even_for_roots() {
    for (path, name) in [
        ("/docs/", "docs"),
        (r"C:\docs\\", "docs"),
        ("/", "/"),
        (r"C:\", "C:"),
    ] {
        let notice = UploadNotice::new(UploadSource::Folder, "/remote", &[path.into()]);
        assert_eq!(notice.folder.as_deref(), Some(name));
        assert!(notice.target.is_none());
    }
}
