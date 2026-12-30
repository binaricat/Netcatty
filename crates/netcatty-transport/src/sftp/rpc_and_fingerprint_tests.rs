//! Unit tests for `rpc_guard`, `fingerprint`, staged checkpoint clamping,
//! and streaming local tree traversal (`#4739`, `#4815`, `11c1-184`, `11c1-206`,
//! `11c2-111`, `11c2-120`, `11c2-180`, `11c3-113`, `10d2-011`).

use super::*;
use std::time::Duration;

#[tokio::test]
async fn bounded_sftp_rpc_fails_immediately_on_channel_death() {
    let (tx, rx) = watch::channel(false);
    let handle = tokio::spawn(async move {
        rpc_guard::run_bounded_sftp_rpc::<(), _>(
            "stat",
            &rx,
            Duration::from_secs(10),
            std::future::pending(),
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(15)).await;
    tx.send_replace(true);
    let err = handle.await.unwrap().expect_err("must fail on channel death");
    assert!(
        err.to_string().contains("SFTP channel closed during stat"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn bounded_sftp_rpc_times_out_when_channel_hangs() {
    let (_tx, rx) = watch::channel(false);
    let err = rpc_guard::run_bounded_sftp_rpc::<(), _>(
        "lstat",
        &rx,
        Duration::from_millis(30),
        std::future::pending(),
    )
    .await
    .expect_err("must time out");
    assert!(
        matches!(err, TransportError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
}

#[tokio::test]
async fn bounded_sftp_rpc_rejects_already_disconnected_channel() {
    let (_tx, rx) = watch::channel(true);
    let err = rpc_guard::run_bounded_sftp_rpc::<(), _>(
        "setstat",
        &rx,
        Duration::from_secs(5),
        async { Ok(()) },
    )
    .await
    .expect_err("already disconnected must reject immediately");
    assert!(err.to_string().contains("SFTP channel closed before setstat"));
}

#[test]
fn read_stream_empty_packet_rejects_closed_channel() {
    assert!(check_read_stream_empty_packet(false).is_ok());
    let err = check_read_stream_empty_packet(true).expect_err("closed channel must error");
    assert!(err.to_string().contains("SFTP channel closed during read"));
}

#[tokio::test]
async fn broken_symlink_disambiguation_handles_link_missing_and_ambiguous() {
    let link = distinguish_missing_target_from_broken_symlink(|| async {
        Ok("/missing/target".to_string())
    })
    .await
    .unwrap();
    assert_eq!(
        link,
        MissingTargetProbe::Symlink {
            target: "/missing/target".to_string()
        }
    );

    let missing = distinguish_missing_target_from_broken_symlink(|| async {
        Err(TransportError::NotFound("/no/such".into()))
    })
    .await
    .unwrap();
    assert_eq!(missing, MissingTargetProbe::Missing);

    for err in [
        TransportError::PermissionDenied("lstat: /private/no such file/report".into()),
        TransportError::Io("channel not found".into()),
        TransportError::Unsupported("not found in server extensions".into()),
    ] {
        distinguish_missing_target_from_broken_symlink(|| async move { Err(err) })
            .await
            .expect_err("a diagnostic cannot prove absence");
    }

    let err = distinguish_missing_target_from_broken_symlink(|| async {
        Err(TransportError::Protocol("OP_UNSUPPORTED".into()))
    })
    .await
    .expect_err("ambiguous readlink failure must fail closed");
    assert!(err.to_string().contains("unsafeUploadTarget"));
}

#[test]
fn source_fingerprint_formatting_parsing_and_matching() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("payload.bin");
    std::fs::write(&file, vec![b'A'; 4096]).unwrap();

    let cancel = CancellationToken::new();
    let full = compute_local_source_fingerprint(&file, None, &cancel).unwrap();
    let prefix = compute_local_source_fingerprint(&file, Some(1024), &cancel).unwrap();

    assert!(full.starts_with("sha256:") && !full.starts_with("sha256:p"));
    assert!(prefix.starts_with("sha256:p1024:"));
    assert!(source_fingerprints_match(&full, &full));
    assert!(source_fingerprints_match(&prefix, &prefix));
    assert!(!source_fingerprints_match(&full, &prefix));
    assert!(!source_fingerprints_match("meta:123:456", "meta:123:456"));
    assert!(is_legacy_meta_fingerprint("meta:123:456"));
}

#[tokio::test]
async fn session_prefix_fingerprint_bounds_and_cancels_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("big.bin");
    let mut data = vec![b'X'; 65_536];
    data.extend_from_slice(&vec![b'Y'; 65_536]);
    std::fs::write(&file, &data).unwrap();

    let fs = LocalFsSession::new(None);
    let cancel = CancellationToken::new();
    let fp_session =
        compute_session_prefix_fingerprint(&fs, file.to_str().unwrap(), 65_536, &cancel)
            .await
            .unwrap();
    let fp_local = compute_local_source_fingerprint(&file, Some(65_536), &cancel).unwrap();
    assert_eq!(fp_session, fp_local);
    assert!(fp_session.starts_with("sha256:p65536:"));
}

#[tokio::test]
async fn staged_part_resume_clamps_claimed_offset_to_actual_stage_size() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source.bin");
    let stage = dir.path().join(".netcatty-upload-abc12345-source.bin.part");
    let mut full = Vec::with_capacity(4096);
    for i in 0..4096u32 {
        full.push((i % 251) as u8);
    }
    std::fs::write(&src, &full).unwrap();
    // Only first 1024 bytes actually durable on disk even though checkpoint claims 2048.
    std::fs::write(&stage, &full[..1024]).unwrap();

    assert!(is_reusable_stage_path(stage.to_str().unwrap()));
    assert_eq!(clamp_resume_stage_offset(2048, Some(1024)), 1024);
    assert_eq!(clamp_resume_stage_offset(2048, None), 0);

    let fs = Arc::new(LocalFsSession::new(None));
    let cp = TransferCheckpoint {
        endpoint_fingerprint: "local".into(),
        source_path: src.to_str().unwrap().into(),
        dest_path: stage.to_str().unwrap().into(),
        offset: 2048,
        expected_size: Some(4096),
        modified_ms: None,
    };
    let done = transfer_file_with_progress(
        "t-clamp".into(),
        TransferDirection::LocalToLocal,
        fs.clone(),
        fs,
        src.to_str().unwrap(),
        stage.to_str().unwrap(),
        "local",
        Some(&cp),
        TransferController::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(done.bytes_transferred, 4096);
    assert_eq!(std::fs::read(&stage).unwrap(), full);
}

#[test]
fn directory_resume_manifest_v2_is_order_independent_and_detects_drift() {
    let a = vec![
        ("b/two.txt".into(), 20, 1000),
        ("a/one.txt".into(), 10, 2000),
    ];
    let b = vec![
        ("a/one.txt".into(), 10, 2000),
        ("b/two.txt".into(), 20, 1000),
    ];
    let h1 = compute_directory_resume_manifest_v2(&a);
    let h2 = compute_directory_resume_manifest_v2(&b);
    assert_eq!(h1, h2);
    assert!(validate_directory_resume_manifest_v2(&h1, &b));

    let mut modified = b;
    modified[0].1 = 11;
    assert!(!validate_directory_resume_manifest_v2(&h1, &modified));
    assert!(!validate_directory_resume_manifest_v2("v1:legacy", &a));
}

#[test]
fn streaming_local_tree_emits_batches_and_honors_mid_scan_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("bundle");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    for i in 0..6 {
        std::fs::write(root.join(format!("f{i}.txt")), b"hi").unwrap();
    }
    std::fs::write(root.join("sub/nested.txt"), b"ok").unwrap();

    let mut batches = 0usize;
    let mut collected = Vec::new();
    let prog = collect_local_tree_entries_streaming(
        &root,
        LocalTreeTraversalBudget::default(),
        2,
        None,
        |batch, p| {
            batches += 1;
            assert!(p.scanned_entries >= batch.len());
            collected.extend(batch);
        },
    )
    .unwrap();
    assert!(batches >= 4, "expected incremental batches, got {batches}");
    assert_eq!(prog.scanned_dirs, 2);
    assert_eq!(prog.scanned_entries, 9);
    assert_eq!(collected.len(), 9);

    let cancel = CancellationToken::new();
    let cancel_clone = cancel.clone();
    let err = collect_local_tree_entries_streaming(
        &root,
        LocalTreeTraversalBudget::default(),
        1,
        Some(&cancel),
        |_batch, _| {
            cancel_clone.cancel();
        },
    )
    .expect_err("mid-scan cancel must abort");
    assert!(matches!(err, TransportError::Cancelled));
}

#[tokio::test]
async fn write_window_advances_contiguous_frontier_and_aborts_on_channel_death() {
    let (tx, rx) = async_channel::bounded::<Bytes>(4);
    tx.send(Bytes::from(vec![b'A'; 1024])).await.unwrap();
    tx.send(Bytes::from(vec![b'B'; 2048])).await.unwrap();
    drop(tx);

    let (_disc_tx, disc_rx) = watch::channel(false);
    let ctrl = TransferController::new();
    let mut reported = Vec::new();
    let mut on_progress = |offset: u64, state: TransferState| {
        reported.push((offset, state));
    };
    let written = russh_session::write_window(
        512,
        None,
        rx,
        ctrl.cancel_token(),
        disc_rx,
        4,
        Some(russh_session::ControlledUpload {
            control: &ctrl,
            progress: &mut on_progress,
        }),
        |_pos, _slice| Ok(Box::pin(async { Ok(()) })),
    )
    .await
    .unwrap();
    assert_eq!(written, 3072);
    assert_eq!(
        reported,
        vec![
            (1536, TransferState::Running),
            (3584, TransferState::Running),
        ]
    );

    // Channel death during in-flight write ACK must fail fast (11c2-097).
    let (tx2, rx2) = async_channel::bounded::<Bytes>(2);
    tx2.send(Bytes::from(vec![b'C'; 512])).await.unwrap();
    let (disc_tx2, disc_rx2) = watch::channel(false);
    let handle = tokio::spawn(async move {
        russh_session::write_window(
            0,
            None,
            rx2,
            CancellationToken::new(),
            disc_rx2,
            2,
            None,
            |_pos, _slice| Ok(std::future::pending::<Result<(), TransportError>>()),
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(15)).await;
    disc_tx2.send_replace(true);
    let err = handle
        .await
        .unwrap()
        .expect_err("write_window must fail immediately on channel death");
    assert!(
        err.to_string().contains("dropped") || err.to_string().contains("closed"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn transfer_progress_uses_200ms_throttle_and_delivers_terminal_events_reliably() {
    assert_eq!(TRANSFER_PROGRESS_THROTTLE, Duration::from_millis(200));

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src.bin");
    let dst = dir.path().join("dst.bin");
    std::fs::write(&src, vec![b'K'; 65_536]).unwrap();

    // Bounded capacity-1 channel pre-filled with a stale event: reliable `send().await`
    // must deliver the terminal `Completed` event instead of dropping it via `try_send`.
    let (ptx, prx) = async_channel::bounded::<TransferProgress>(1);
    ptx.send(TransferProgress {
        transfer_id: "filler".into(),
        direction: TransferDirection::LocalToLocal,
        state: TransferState::Running,
        source_path: String::new(),
        dest_path: String::new(),
        bytes_transferred: 0,
        total_bytes: None,
        bytes_per_sec: 0,
        error: None,
        checkpoint: None,
    })
    .await
    .unwrap();

    let fs = Arc::new(LocalFsSession::new(None));
    let src_s = src.to_str().unwrap().to_string();
    let dst_s = dst.to_str().unwrap().to_string();
    let transfer = tokio::spawn(async move {
        transfer_file_with_progress(
            "t-reliable".into(),
            TransferDirection::LocalToLocal,
            fs.clone(),
            fs,
            &src_s,
            &dst_s,
            "local",
            None,
            TransferController::new(),
            Some(ptx),
        )
        .await
    });

    // Drain the channel after a small delay to simulate backpressure.
    tokio::time::sleep(Duration::from_millis(25)).await;
    let mut saw_completed = false;
    while let Ok(ev) = prx.recv().await {
        if ev.transfer_id == "t-reliable" && ev.state == TransferState::Completed {
            saw_completed = true;
            break;
        }
    }
    let done = transfer.await.unwrap().unwrap();
    assert_eq!(done.state, TransferState::Completed);
    assert!(
        saw_completed,
        "terminal Completed event must never be dropped under bounded channel backpressure (11c2-076)"
    );
}


