use super::*;
use crate::chrome::sftp::{
    global_center::progress::status_key, transfer_center::TransferControlKind,
};

fn row() -> SftpTransferItem {
    let mut item = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    item.details = Default::default();
    item.speed_bytes_per_sec = 0;
    item.total_bytes = 0;
    item.transferred_bytes = 0;
    item.error = None;
    item.status = Status::Active;
    item
}

#[::core::prelude::v1::test]
fn scanning_only_pulses_during_discovery_and_pausing_freezes_the_indicator() {
    let en = Messages::for_locale("en");
    let mut item = row();
    item.details.is_directory = true;
    item.details.phase = Some("scanning".into());
    item.status = Status::Queued;
    assert_eq!(progress(&item, en).summary.unwrap(), "Scanning");
    item.status = Status::Active;
    item.total_bytes = 8;
    item.transferred_bytes = 2;
    let scanning = progress(&item, en);
    assert_eq!(scanning.summary.unwrap(), "Scanning · 2 done · 8 found");
    assert!(scanning.pulse);
    assert_eq!(scanning.fraction, 1.);
    item.status = Status::Pausing;
    assert_eq!(status_key(&item), "sftp.transferCenter.status.pausing");
    assert!(!progress(&item, en).pulse);
    item.status = Status::Paused;
    assert_eq!(progress(&item, en).fraction, 0.25);
    item.status = Status::Active;
    item.details.phase = Some("transferring".into());
    let copy = progress(&item, en);
    assert!(!copy.pulse);
    assert_eq!(copy.fraction, 0.25);
    assert_eq!(copy.summary.unwrap(), "2 done · 8 found");
    item.status = Status::Completed;
    assert_eq!(progress(&item, en).summary.unwrap(), "8 files");
}

#[::core::prelude::v1::test]
fn packed_download_shows_both_phases_in_six_locales_and_never_stale_phases() {
    let mut item = row();
    item.details.is_directory = true;
    item.details.progress_mode = Some("bytes".into());
    item.details.control_kind = Some(TransferControlKind::PackedDownload);
    for locale in ["en", "zh-CN", "zh-TW", "ru", "ar", "es"] {
        let msg = Messages::for_locale(locale);
        for (phase, key) in [
            ("receiving", "sftp.packedDownload.receiving"),
            ("extracting", "sftp.packedDownload.extracting"),
        ] {
            item.details.phase = Some(phase.into());
            assert_eq!(status_key(&item), key);
            assert_ne!(msg.text(key), key);
            assert_eq!(progress(&item, msg).summary.unwrap(), msg.text(key));
            assert!(!calculating(&item));
        }
    }
    item.details.reconnect_required = true;
    assert_eq!(status_key(&item), "sftp.transferCenter.status.resuming");
    item.details.reconnect_required = false;
    for status in [
        Status::Failed,
        Status::Paused,
        Status::Interrupted,
        Status::Completed,
        Status::Cancelled,
    ] {
        item.status = status;
        assert!(status_key(&item).starts_with("sftp.transferCenter.status."));
    }
}

#[::core::prelude::v1::test]
fn unknown_size_preparing_and_known_empty_differ_and_live_control_errors_surface() {
    let mut item = row();
    let en = Messages::for_locale("en");
    assert!(calculating(&item));
    assert!(progress(&item, en).pulse);
    assert_eq!(progress(&item, en).summary.unwrap(), "preparing...");
    item.details.known_empty = true;
    assert!(!calculating(&item));
    assert_eq!(progress(&item, en).summary.unwrap(), "0 B / 0 B • 0%");
    assert!(!progress(&item, en).pulse);
    item.details.phase = Some("compressing".into());
    assert_eq!(status_key(&item), "sftp.transferCenter.phase.compressing");
    item.details.phase = Some("uploading".into());
    assert_eq!(status_key(&item), "sftp.transferCenter.phase.uploading");
    item.details.phase = Some("extracting".into());
    assert_eq!(status_key(&item), "sftp.transferCenter.phase.extracting");
    item.error = Some("refused".into());
    assert_eq!(error(&item), Some("refused"));
    item.status = Status::Paused;
    assert_eq!(error(&item), Some("refused"));
    item.status = Status::Completed;
    assert_eq!(error(&item), None);
}

#[::core::prelude::v1::test]
fn queue_pause_refusal_restores_checkpoint_and_reason_in_place_of_pending_status() {
    let en = Messages::for_locale("en");
    let mut item = row();
    item.status = Status::Pausing;
    item.transferred_bytes = 5;
    item.total_bytes = 10;
    assert_eq!(progress(&item, en).summary.as_deref(), Some("Pausing"));
    item.details.pause_failure = Some("temporarily refused".into());
    assert_eq!(error(&item), Some("temporarily refused"));
    assert_eq!(progress(&item, en).summary.as_deref(), Some("5 B / 10 B • 50%"));
}

#[::core::prelude::v1::test]
fn pending_files_pulse_while_directory_counts_and_paused_checkpoints_keep_their_fraction() {
    let en = Messages::for_locale("en");
    let mut item = row();
    item.status = Status::Queued;
    item.total_bytes = 8;
    item.transferred_bytes = 2;
    let pending = progress(&item, en);
    assert!(pending.pulse);
    assert_eq!(pending.fraction, 1.);
    item.details.is_directory = true;
    let folder = progress(&item, en);
    assert!(!folder.pulse);
    assert_eq!(folder.fraction, 0.25);
    assert_eq!(folder.summary.unwrap(), "2 done · 8 found");
    item.details.is_directory = false;
    item.status = Status::Paused;
    let paused = progress(&item, en);
    assert_eq!(paused.fraction, 0.25);
    assert!(!paused.pulse);
}
