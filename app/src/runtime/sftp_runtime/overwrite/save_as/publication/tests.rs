use super::*;
use std::{cell::Cell, fs, process::Command};

thread_local! {
    static FAULT:Cell<&'static str>=const{Cell::new("")};
}

pub(super) fn interrupt(save: &SaveAs, target: &Path, swapped: bool) {
    match (FAULT.get(), swapped) {
        ("before", false) | ("after", true) => std::process::exit(83),
        (kind @ ("backup" | "late"), false) => {
            let backup = target.with_file_name(format!(".netcatty-backup-{}.bak", save.nonce));
            fs::rename(target, backup).unwrap();
            if kind == "late" {
                fs::write(target, b"concurrent").unwrap();
            }
            std::process::exit(83)
        }
        ("swapped-again", true) => {
            fs::rename(target, target.with_file_name("elsewhere")).unwrap();
            fs::write(target, b"concurrent").unwrap();
            std::process::exit(83)
        }
        ("racing", false) | ("racing-after", true) => {
            fs::rename(target, target.with_file_name("elsewhere")).unwrap();
            fs::write(target, b"concurrent").unwrap();
        }
        _ => {}
    }
}

async fn publish(profile: &Path, kind: &'static str) -> Result<TransferProgress, TransportError> {
    let source = profile.join("source");
    let target = profile.join("chosen");
    fs::write(&source, b"complete").unwrap();
    File::open(&source)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_694_600_000))
        .unwrap();
    fs::write(&target, b"original").unwrap();
    let ctrl =
        LiveSftpController::with_local_home(profile.into()).with_transfer_history(Some(profile));
    FAULT.set(kind);
    let result = ctrl
        .save_as_download(
            LOCAL_FS_KEY,
            source.to_str().unwrap(),
            target.to_str().unwrap(),
            "Local",
            None,
        )
        .await;
    FAULT.set("");
    result
}

#[tokio::test]
async fn crash_during_local_publication() {
    const VAR: &str = "NC_TEST_STOP_LOCAL_PUBLISH";
    if let Some(stop) = std::env::var_os(VAR) {
        let kind = match stop.to_str().unwrap() {
            "before" => "before",
            "after" => "after",
            "backup" => "backup",
            "late" => "late",
            "swapped-again" => "swapped-again",
            _ => panic!("unexpected case"),
        };
        let dir = tempfile::Builder::new()
            .prefix("save-as-interrupt-")
            .tempdir()
            .unwrap();
        let result = publish(dir.path(), kind).await;
        panic!("test hook did not stop publication: {result:?}");
    }
    let mut scenarios = vec!["before", "backup", "late"];
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        scenarios.extend(["after", "swapped-again"]);
    }
    for kind in scenarios {
        let dir = tempfile::tempdir().unwrap();
        eprintln!("Testing child stop at {kind}");
        let status=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","runtime::sftp_runtime::overwrite::save_as::publication::tests::crash_during_local_publication","--nocapture"])
            .env_clear().env("HOME",dir.path()).env("TMPDIR",dir.path()).env("TMP",dir.path()).env("TEMP",dir.path()).env(VAR,kind)
            .status().unwrap();
        assert_eq!(status.code(), Some(83), "{kind}");
        let profile = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("save-as-interrupt-")
            })
            .unwrap()
            .path();
        let target = profile.join("chosen");
        let history = history::TransferHistory::new(&profile);
        let data = fs::read_to_string(profile.join("sftp-transfer-center.json")).unwrap();
        let task = deserialize_sftp_transfer_center(Some(&data), false, None)
            .tasks
            .remove(0);
        assert!(task.save_as_receipt.is_some(), "{kind}");
        let lock = history.acquire_task(&task.id).unwrap();
        history.items().unwrap();
        assert_eq!(
            history.snapshot(&task.id).unwrap().unwrap().status,
            Status::Transferring
        );
        drop(lock);
        if kind == "backup" {
            assert!(!target.exists());
        }
        if kind == "after" {
            assert_eq!(fs::read(&target).unwrap(), b"complete");
        }
        history.items().unwrap();
        let row = history.snapshot(&task.id).unwrap().unwrap();
        assert!(row.save_as_receipt.is_none(), "{kind}: {row:?}");
        let (expected, bytes) = match kind {
            "before" => (Status::Interrupted, "original"),
            "after" => (Status::Completed, "complete"),
            "backup" => (Status::Failed, "original"),
            "late" | "swapped-again" => (Status::Failed, "concurrent"),
            _ => unreachable!(),
        };
        assert_eq!(row.status, expected, "{kind} {row:?}");
        assert_eq!(fs::read(&target).unwrap(), bytes.as_bytes(), "{kind}");
        assert!(expected != Status::Failed || row.retryable == Some(false));
        history.items().unwrap();
        assert_eq!(history.snapshot(&task.id).unwrap().unwrap(), row);
        if kind == "before" {
            let cold = LiveSftpController::with_local_home(profile.clone())
                .with_transfer_history(Some(&profile));
            cold.retry_transfer(&task.id).await.unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"complete");
            assert_eq!(
                history.snapshot(&task.id).unwrap().unwrap().status,
                Status::Completed
            );
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test]
async fn concurrent_arrivals_survive_the_exchange() {
    for kind in ["racing", "racing-after"] {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("chosen");
        let err = publish(dir.path(), kind).await.unwrap_err();
        assert_eq!(fs::read(&target).unwrap(), b"concurrent", "{kind}: {err}");
        let stage = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .unwrap()
            .path();
        let stage = fs::read(stage).unwrap();
        let other = fs::read(dir.path().join("elsewhere")).unwrap();
        assert!(
            stage == b"original" && other == b"complete"
                || stage == b"complete" && other == b"original"
        );
    }
}
