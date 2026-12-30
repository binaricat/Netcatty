//! Unit tests for Wave 4B SFTP runtime features:
//! - `staged_resume` (`10d2-032`, `10d2-120`, `11c1-190`, `11c2-089`, `11c2-106`, `11c2-114`)
//! - `background_events` (`11c1-179`, `10d2-101`, `10d2-122`)
//! - `ConnectionProgress` live `tab.connection_logs` streaming (`sftp-403`, `sftp-438`, `11c1-116`)
//! - `StandaloneIdleTransportRegistry` (`11c1-131`)

use super::background_events::{
    BackgroundTransferEvent, BackgroundTransferEventKind, BackgroundTransferIngestor,
    TransferOrigin,
};
use super::staged_resume::{
    build_local_transfer_stage_path, build_remote_transfer_stage_path, can_retry_from_checkpoint,
    run_staged_local_download, run_staged_remote_upload,
};
use super::transfer_channel::StandaloneIdleTransportRegistry;
use super::*;
use crate::chrome::sftp::state::{ConnectionStatus, SftpPaneSide};
use netcatty_transport::sftp::is_reusable_stage_path;
use netcatty_transport::types::{ConnectionProgressEvent, ConnectionStage, TransportEvent};

#[::core::prelude::v1::test]
fn retry_from_checkpoint_distinguishes_panel_channel_drop_from_agent_and_dirs() {
    assert!(can_retry_from_checkpoint(
        "SFTP channel closed during upload",
        65_536,
        false,
        false
    ));
    assert!(can_retry_from_checkpoint(
        "ECONNABORTED: socket hang up",
        1024,
        false,
        false
    ));
    // Zero checkpoint, directories, background-agent tasks, or non-channel errors must NOT use checkpoint retry.
    assert!(!can_retry_from_checkpoint("SFTP channel closed", 0, false, false));
    assert!(!can_retry_from_checkpoint("SFTP channel closed", 4096, true, false));
    assert!(!can_retry_from_checkpoint("SFTP channel closed", 4096, false, true));
    assert!(!can_retry_from_checkpoint("Permission denied", 4096, false, false));
}

#[::core::prelude::v1::test]
fn staged_transfer_paths_are_reusable_deterministic_and_within_name_max() {
    let long_name = format!("{}.bin", "x".repeat(300));
    let target = format!("/var/data/{long_name}");
    let p1 = build_remote_transfer_stage_path(&target, "tx-42");
    let p2 = build_remote_transfer_stage_path(&target, "tx-42");
    assert_eq!(p1, p2);
    assert!(is_reusable_stage_path(&p1));
    let leaf = p1.rsplit('/').next().unwrap();
    assert!(leaf.len() <= 255, "leaf len {} exceeded NAME_MAX", leaf.len());

    let local = build_local_transfer_stage_path(Path::new(&target), "tx-42");
    assert!(is_reusable_stage_path(&local.to_string_lossy()));
    assert!(local.file_name().unwrap().to_string_lossy().len() <= 255);
}

#[tokio::test]
async fn staged_remote_upload_and_local_download_emit_verifying_and_resume_from_part() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("archive.bin");
    let final_remote = dir.path().join("remote-final.bin");
    let final_local = dir.path().join("local-final.bin");
    let payload: Vec<u8> = (0..16_384u32).map(|i| ((i * 7) % 251) as u8).collect();
    std::fs::write(&src, &payload).unwrap();

    // Seed an existing partial `.part` stage file (first 4096 bytes durable) to simulate channel-drop resume.
    let stage_remote = build_remote_transfer_stage_path(final_remote.to_str().unwrap(), "tx-up-1");
    std::fs::write(&stage_remote, &payload[..4096]).unwrap();

    let fs: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(None));
    let cp = TransferCheckpoint {
        endpoint_fingerprint: "local".into(),
        source_path: src.to_str().unwrap().into(),
        dest_path: final_remote.to_str().unwrap().into(),
        offset: 8192, // claimed 8192 > actual 4096 -> must clamp to 4096 & verify prefix!
        expected_size: Some(payload.len() as u64),
        modified_ms: None,
    };
    let mut phases = Vec::new();
    let up = run_staged_remote_upload(
        "tx-up-1".into(),
        fs.clone(),
        fs.clone(),
        src.to_str().unwrap(),
        final_remote.to_str().unwrap(),
        "local",
        Some(ActiveFileProtocol::Sftp),
        Some(&cp),
        TransferController::new(),
        None,
        |ph| phases.push(ph.map(str::to_string)),
    )
    .await
    .unwrap();
    assert_eq!(up.state, TransferState::Completed);
    assert_eq!(phases[0].as_deref(), Some("verifying"));
    assert!(phases.iter().any(|p| p.as_deref() == Some("publishing")));
    assert_eq!(std::fs::read(&final_remote).unwrap(), payload);
    assert!(!Path::new(&stage_remote).exists(), "stage file must be promoted");

    // Staged local download with verifying phase from pre-existing partial `.part`.
    let stage_local = build_local_transfer_stage_path(&final_local, "tx-dl-1");
    std::fs::write(&stage_local, &payload[..2048]).unwrap();
    let dl_cp = TransferCheckpoint {
        endpoint_fingerprint: "local".into(),
        source_path: final_remote.to_str().unwrap().into(),
        dest_path: final_local.to_str().unwrap().into(),
        offset: 2048,
        expected_size: Some(payload.len() as u64),
        modified_ms: None,
    };
    let mut dl_phases = Vec::new();
    let dl = run_staged_local_download(
        "tx-dl-1".into(),
        fs.clone(),
        fs,
        final_remote.to_str().unwrap(),
        &final_local,
        "local",
        Some(&dl_cp),
        TransferController::new(),
        None,
        |ph| dl_phases.push(ph.map(str::to_string)),
    )
    .await
    .unwrap();
    assert_eq!(dl.state, TransferState::Completed);
    assert_eq!(dl_phases[0].as_deref(), Some("verifying"));
    assert_eq!(std::fs::read(&final_local).unwrap(), payload);
    assert!(!stage_local.exists());
}

#[::core::prelude::v1::test]
fn background_ingestor_enforces_monotonic_epoch_and_mirrors_live_to_peer_windows() {
    let ingestor = BackgroundTransferIngestor::new();
    let win_a = ingestor.subscribe_mirror();
    let win_b = ingestor.subscribe_mirror();
    assert_eq!(ingestor.mirror_count(), 2);

    let make = |epoch: u64, kind: BackgroundTransferEventKind, bytes: u64| BackgroundTransferEvent {
        transfer_id: "agent-tx-1".into(),
        parent_id: None,
        lifecycle_epoch: epoch,
        origin: TransferOrigin::Agent,
        kind,
        direction: SftpTransferDirection::Upload,
        source_path: "/tmp/a.txt".into(),
        dest_path: "/srv/a.txt".into(),
        bytes_transferred: bytes,
        total_bytes: Some(1000),
        bytes_per_sec: 500,
        phase: None,
        error: None,
        checkpoint_bytes: Some(bytes),
    };

    assert!(ingestor.ingest(make(1, BackgroundTransferEventKind::Started, 0)));
    assert!(ingestor.ingest(make(1, BackgroundTransferEventKind::Cancelled, 200)));
    // Late progress from same or older epoch must NOT reopen cancelled transfer.
    assert!(!ingestor.ingest(make(1, BackgroundTransferEventKind::Progress, 600)));
    assert!(!ingestor.ingest(make(0, BackgroundTransferEventKind::Progress, 700)));
    assert_eq!(
        ingestor.latest("agent-tx-1").unwrap().kind,
        BackgroundTransferEventKind::Cancelled
    );

    // Strictly higher epoch (retry) re-arms and mirrors to both windows!
    assert!(ingestor.ingest(make(2, BackgroundTransferEventKind::Started, 0)));
    assert!(ingestor.ingest(make(2, BackgroundTransferEventKind::Completed, 1000)));
    assert_eq!(win_a.len(), 4);
    assert_eq!(win_b.len(), 4);
    assert!(win_a.try_recv().unwrap().origin.is_background_agent());
}

#[tokio::test]
async fn live_connection_progress_streams_into_matching_sftp_tab_logs() {
    let (tx_ev, rx_ev) = async_channel::unbounded();
    let (tx_rt, rx_rt) = async_channel::unbounded();
    let task = tokio::spawn(forward_connection_challenges(
        rx_ev,
        tx_rt,
        SftpPaneSide::Right,
        "host-99".into(),
        None,
        |_| {},
    ));
    tx_ev
        .send(TransportEvent::ConnectionProgress(ConnectionProgressEvent {
            hop: 1,
            total_hops: 1,
            label: "Prod".into(),
            address: "10.0.0.5:22".into(),
            stage: ConnectionStage::Connecting,
            detail: None,
            log_line: "Connecting to 10.0.0.5:22".into(),
            progress_percent: 25,
        }))
        .await
        .unwrap();
    tx_ev
        .send(TransportEvent::ConnectionProgress(ConnectionProgressEvent {
            hop: 1,
            total_hops: 1,
            label: "Prod".into(),
            address: "10.0.0.5:22".into(),
            stage: ConnectionStage::Authenticating,
            detail: None,
            log_line: "10.0.0.5:22 - Authenticated".into(),
            progress_percent: 75,
        }))
        .await
        .unwrap();
    drop(tx_ev);
    task.await.unwrap();

    let mut ws = SftpWorkspaceState::seeded_for_test();
    let mut tab = ws.right.tabs[0].clone();
    tab.id = "tab-r".into();
    tab.host_id = Some("host-99".into());
    tab.fs_key = "host:host-99".into();
    tab.connection_status = ConnectionStatus::Connecting;
    tab.connection_logs.clear();
    ws.right.tabs = vec![tab];
    ws.right.active_tab_id = "tab-r".into();

    while let Ok(ev) = rx_rt.try_recv() {
        LiveSftpController::apply_runtime_event(&mut ws, ev);
    }
    assert_eq!(
        ws.right.tabs[0].connection_logs,
        vec![
            "Connecting to 10.0.0.5:22".to_string(),
            "10.0.0.5:22 - Connected".to_string()
        ]
    );
    assert_eq!(StandaloneIdleTransportRegistry::new().len(), 0);
}

#[tokio::test]
async fn live_transfer_file_staged_promotes_atomically_and_fans_out_to_mirror() {
    let dir = tempfile::tempdir().unwrap();
    let local_src = dir.path().join("hello.bin");
    let remote_dir = dir.path().join("remote");
    let local_dl = dir.path().join("downloaded.bin");
    std::fs::create_dir_all(&remote_dir).unwrap();
    let payload = vec![b'Z'; 12_345];
    std::fs::write(&local_src, &payload).unwrap();

    let ctrl = LiveSftpController::with_local_home(dir.path().to_path_buf());
    ctrl.register_session(
        "host:prod",
        "fp:prod",
        Arc::new(LocalFsSession::new(Some(remote_dir.clone()))),
    );
    let mirror_rx = ctrl.subscribe_transfer_mirror();

    let remote_target = remote_dir.join("hello.bin");
    let up = ctrl
        .transfer_file_staged(
            "tx-live-up".into(),
            LOCAL_FS_KEY,
            "host:prod",
            local_src.to_str().unwrap(),
            remote_target.to_str().unwrap(),
            "Local",
            "Prod",
            None,
        )
        .await
        .unwrap();
    assert_eq!(up.state, TransferState::Completed);
    assert_eq!(std::fs::read(&remote_target).unwrap(), payload);
    assert!(
        std::fs::read_dir(&remote_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .all(|e| !e.file_name().to_string_lossy().ends_with(".part")),
        "no stray .part files may remain after staged upload"
    );

    // BackgroundTransferIngestor and live peer mirror must have received the completion event.
    let latest = ctrl
        .background_ingestor()
        .latest("tx-live-up")
        .expect("live upload must be ingested into BackgroundTransferIngestor");
    assert_eq!(latest.kind, BackgroundTransferEventKind::Completed);
    let mut saw_completed = false;
    while let Ok(ev) = mirror_rx.try_recv() {
        if ev.transfer_id == "tx-live-up" && ev.kind == BackgroundTransferEventKind::Completed {
            saw_completed = true;
        }
    }
    assert!(saw_completed, "peer mirror must receive live completion event");

    // Staged local download must also stage via .part and promote atomically.
    let dl = ctrl
        .transfer_file_staged(
            "tx-live-dl".into(),
            "host:prod",
            LOCAL_FS_KEY,
            remote_target.to_str().unwrap(),
            local_dl.to_str().unwrap(),
            "Prod",
            "Local",
            None,
        )
        .await
        .unwrap();
    assert_eq!(dl.state, TransferState::Completed);
    assert_eq!(std::fs::read(&local_dl).unwrap(), payload);
    assert_eq!(
        ctrl.background_ingestor()
            .latest("tx-live-dl")
            .map(|e| e.kind),
        Some(BackgroundTransferEventKind::Completed)
    );
    assert_eq!(ctrl.idle_transport_count(), 0);
}

#[tokio::test]
async fn live_s2s_transfer_uses_two_stage_temp_and_resumes_upload_on_retry() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = dir.path().join("src-host");
    let dst_dir = dir.path().join("dst-host");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();
    let src_file = src_dir.join("archive.dat");
    let payload = vec![b'M'; 8192];
    std::fs::write(&src_file, &payload).unwrap();

    let ctrl = LiveSftpController::with_local_home(dir.path().to_path_buf());
    ctrl.register_session(
        "host:src-a",
        "fp:src-a",
        Arc::new(LocalFsSession::new(Some(src_dir.clone()))),
    );
    // Point destination at a missing parent so Stage 1 downloads cleanly into temp
    // and Stage 2 upload fails, preserving the S2sTransferResume entry.
    let missing_parent = dst_dir.join("not-yet-created");
    let dst_file = missing_parent.join("archive.dat");
    ctrl.register_session(
        "host:dst-b",
        "fp:dst-b",
        Arc::new(LocalFsSession::new(Some(dst_dir.clone()))),
    );

    let first = ctrl
        .transfer_file(
            "tx-live-s2s".into(),
            "host:src-a",
            "host:dst-b",
            src_file.to_str().unwrap(),
            dst_file.to_str().unwrap(),
            "SrcA",
            "DstB",
            None,
        )
        .await;
    assert!(first.is_err(), "upload to missing parent must fail stage 2");
    assert!(
        ctrl.s2s_resumes.read().contains_key("tx-live-s2s"),
        "failed S2S stage 2 must persist S2sTransferResume for upload-only retry"
    );

    // Fix destination directory, remove source file to prove Stage 1 is skipped on retry!
    std::fs::create_dir_all(&missing_parent).unwrap();
    std::fs::remove_file(&src_file).unwrap();
    ctrl.retry_transfer("tx-live-s2s").await.unwrap();
    assert_eq!(std::fs::read(&dst_file).unwrap(), payload);
    assert!(!ctrl.s2s_resumes.read().contains_key("tx-live-s2s"));
}

#[test]
fn sftp_skip_unchanged_defaults_to_true_matching_electron_10d2_035() {
    let defaults = netcatty_domain::models::AppSettings::default();
    assert!(
        defaults.sftp_skip_unchanged,
        "DEFAULT_SFTP_SKIP_UNCHANGED must default to true (10d2-035)"
    );
}

