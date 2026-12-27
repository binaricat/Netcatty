use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sftp_status_omits_separator_only_for_blank_details() {
        for (code, detail, expected) in [
            (StatusCode::Failure, "", "Failure"),
            (StatusCode::Failure, " \t", "Failure"),
            (StatusCode::Failure, " B ", "Failure:  B "),
            (StatusCode::ConnectionLost, "", "SFTP connection lost"),
        ] {
            let error = map_sftp_err(SftpError::Status(russh_sftp::protocol::Status {
                id: 1,
                status_code: code,
                error_message: detail.into(),
                language_tag: String::new(),
            }));
            assert_eq!(error.server_message(), expected);
        }
    }

    #[test]
    fn filename_encoding_preserves_bytes_and_rejects_lossy_names() {
        let raw = b"\xc3\xa9";
        for (mode, expected) in [
            (SftpFilenameEncoding::Auto, "é"),
            (SftpFilenameEncoding::Gb18030, "茅"),
            (SftpFilenameEncoding::Auto, "é"),
        ] {
            let codec = FilenameEncodingDetector::new(mode);
            let name = codec.checked_name(raw, codec.resolve_for_listing(&[raw])).unwrap();
            assert_eq!(name, expected);
            assert_eq!(codec.encode_path(&format!("/dir/{name}")).as_bytes(), b"/dir/\xc3\xa9");
        }
        let forced = FilenameEncodingDetector::new(SftpFilenameEncoding::Utf8);
        let gb = b"\xb2\xe2\xca\xd4";
        assert!(forced.checked_name(gb, forced.resolve_for_listing(&[gb])).is_err());
        let auto = FilenameEncodingDetector::new(SftpFilenameEncoding::Auto);
        assert_eq!(auto.encode_path("/é").as_bytes(), b"/\xc3\xa9");
        assert_eq!(auto.checked_name(gb, auto.resolve_for_listing(&[gb])).unwrap(), "测试");
        assert_eq!(auto.encode_path("/é/测试").as_bytes(), b"/\xc3\xa9/\xb2\xe2\xca\xd4");
    }

    #[test]
    fn filename_encoding_auto_inherits_ambiguous_names_only_on_the_same_channel() {
        let gb = FilenameEncodingDetector::new(SftpFilenameEncoding::Gb18030);
        let auto = FilenameEncodingDetector::new(SftpFilenameEncoding::Auto);
        let forced_utf8 = FilenameEncodingDetector::new(SftpFilenameEncoding::Utf8);
        let independent = FilenameEncodingDetector::new(SftpFilenameEncoding::Auto);
        let raw = b"\xc3\xa9";
        let decode = |d: &FilenameEncodingDetector| d.checked_name(raw, d.resolve_for_listing(&[raw])).unwrap();
        auto.inherit_auto_resolution(&gb);
        forced_utf8.inherit_auto_resolution(&gb);
        assert_eq!(decode(&auto), "茅");
        assert_eq!(decode(&forced_utf8), "é");
        assert_eq!(decode(&independent), "é");
        assert_eq!(auto.decode_directory(b"/\xc3\xa9").unwrap(), "/茅");
        assert_eq!(auto.resolve_for_listing(&["照片".as_bytes()]), ResolvedCharset::Utf8);
        assert_eq!(decode(&auto), "é");
        assert_eq!(auto.encode_path("/茅/é").as_bytes(), b"/\xc3\xa9/\xc3\xa9");
        assert_eq!(decode(&gb), "茅");
        let resumed = FilenameEncodingDetector::new(SftpFilenameEncoding::Auto);
        resumed.restore_parked_directory(auto.park_directory("/茅/é").unwrap());
        assert_eq!(resumed.encode_path("/茅/é").as_bytes(), b"/\xc3\xa9/\xc3\xa9");
        assert_eq!(decode(&resumed), "é");
        assert!(gb.park_directory("/茅").is_none());
    }

    #[test]
    fn sticky_gb18030_demotes_on_valid_utf8_listing() {
        let detector = FilenameEncodingDetector::new(SftpFilenameEncoding::Auto);
        assert_eq!(detector.current(), ResolvedCharset::Utf8);

        // First listing has GB18030 bytes for "测试.txt" (invalid UTF-8)
        let (gb_bytes, _, _) = encoding_rs::GB18030.encode("测试.txt");
        let cs1 = detector.resolve_for_listing(&[gb_bytes.as_ref()]);
        assert_eq!(cs1, ResolvedCharset::Gb18030);
        assert_eq!(detector.decode_name(gb_bytes.as_ref(), cs1), "测试.txt");

        // 2-byte GB18030/UTF-8 collision (`0xC3 0xAB` = "毛.txt" in GB18030 / "ë.txt" in UTF-8)
        // and ASCII-only listings must preserve sticky GB18030 (`11c1-020`, `11c1-022`).
        let cs_ascii = detector.resolve_for_listing(&[b"readme.txt"]);
        assert_eq!(cs_ascii, ResolvedCharset::Gb18030);
        let cs_2byte = detector.resolve_for_listing(&[b"\xc3\xab.txt"]);
        assert_eq!(cs_2byte, ResolvedCharset::Gb18030);
        assert_eq!(detector.decode_name(b"\xc3\xab.txt", cs_2byte), "毛.txt");

        // Next directory has valid 3/4-byte UTF-8 names -> must demote back to UTF-8!
        let utf8_name = "日本語🚀.md".as_bytes();
        let cs2 = detector.resolve_for_listing(&[b"readme.txt", utf8_name]);
        assert_eq!(cs2, ResolvedCharset::Utf8);
        assert_eq!(detector.current(), ResolvedCharset::Utf8);
        assert_eq!(detector.decode_name(utf8_name, cs2), "日本語🚀.md");
    }

    #[test]
    fn named_encodings_round_trip_filenames_and_reject_lossy_bytes() {
        let cases = [
            ("shift_jis", encoding_rs::SHIFT_JIS, "日本語表.txt", "/作業/日本語表.txt"),
            ("big5", encoding_rs::BIG5, "繁體測試.txt", "/目錄/繁體測試.txt"),
            ("euc-jp", encoding_rs::EUC_JP, "日本語ファイル.log", "/設定/日本語ファイル.log"),
            ("euc-kr", encoding_rs::EUC_KR, "한국어파일.txt", "/문서/한국어파일.txt"),
            ("gbk", encoding_rs::GBK, "中文测试.txt", "/目录/中文测试.txt"),
            ("windows-1252", encoding_rs::WINDOWS_1252, "café-€10.txt", "/résumé/café-€10.txt"),
            ("koi8-r", encoding_rs::KOI8_R, "привет.txt", "/папка/привет.txt"),
        ];

        for (label, expected_enc, filename, full_path) in cases {
            let mode = SftpFilenameEncoding::from_label(label).expect(label);
            assert_eq!(mode.as_str(), label);
            let detector = FilenameEncodingDetector::new(mode);
            assert_eq!(detector.current(), ResolvedCharset::Named(expected_enc));
            assert_eq!(detector.current().as_str(), label);

            let (raw_name, _, unmappable) = expected_enc.encode(filename);
            assert!(!unmappable, "{label} should encode {filename}");
            let resolved = detector.resolve_for_listing(&[raw_name.as_ref()]);
            assert_eq!(resolved, ResolvedCharset::Named(expected_enc));
            let decoded = detector.checked_name(raw_name.as_ref(), resolved).unwrap();
            assert_eq!(decoded, filename, "{label} filename round-trip");

            let (raw_dir, _, unmappable_dir) = expected_enc.encode(full_path);
            assert!(!unmappable_dir, "{label} should encode {full_path}");
            assert_eq!(
                detector.decode_directory(raw_dir.as_ref()).unwrap(),
                full_path,
                "{label} directory decode"
            );
            assert_eq!(
                detector.encode_path(full_path).as_bytes(),
                raw_dir.as_ref(),
                "{label} path encode"
            );
        }

        // Invalid Shift_JIS lead byte (0x81 without trail) must fail lossless check.
        let sjis = FilenameEncodingDetector::new(
            SftpFilenameEncoding::from_label("shift_jis").unwrap(),
        );
        assert!(sjis
            .checked_name(&[0x81], ResolvedCharset::Named(encoding_rs::SHIFT_JIS))
            .is_err());
    }

    #[test]
    fn resume_checkpoint_rejects_endpoint_or_size_mismatch() {
        let cp = TransferCheckpoint {
            endpoint_fingerprint: "alice@host-a:22".into(),
            source_path: "/big.bin".into(),
            dest_path: "/tmp/big.bin".into(),
            offset: 65_536,
            expected_size: Some(1_048_576),
            modified_ms: None,
        };
        assert_eq!(
            validate_resume_checkpoint(&cp, "alice@host-a:22", Some(1_048_576)).unwrap(),
            65_536
        );
        assert!(validate_resume_checkpoint(&cp, "alice@host-b:22", Some(1_048_576)).is_err());
        assert!(validate_resume_checkpoint(&cp, "alice@host-a:22", Some(2_000_000)).is_err());
    }

    #[tokio::test]
    async fn single_upload_last_ack_at_window_limit_proceeds_to_close() {
        let control = TransferController::new();
        let (tx, rx) = async_channel::bounded(1);
        tx.send(Bytes::from_static(b"tail")).await.unwrap();
        drop(tx);
        let (_connection, disconnect) = watch::channel(false);
        let mut report = |offset, state| assert_eq!((offset, state), (11, TransferState::Running));
        let upload = ControlledUpload { control: &control, progress: &mut report };
        let written = write_window(7, None, rx, control.cancel_token(), disconnect, 1, Some(upload),
            |pos, data| {
                assert_eq!(pos, 7);
                assert_eq!(data, b"tail");
                control.pause();
                Ok(std::future::ready(Ok(())))
            },
        ).await.unwrap();
        assert_eq!(written, 4);
    }

    #[tokio::test]
    async fn folder_upload_drains_only_sent_packets_and_resumes_at_the_confirmed_offset() {
        let parent = TransferController::new();
        let child = parent.file_in_folder(false);
        let (tx, rx) = async_channel::bounded(3);
        for value in 1..=3 {
            tx.send(Bytes::from(vec![value; 4])).await.unwrap();
        }
        drop(tx);
        let (_connection, disconnect) = watch::channel(false);
        let (sent, mut writes) = tokio::sync::mpsc::unbounded_channel();
        let (events, mut progress) = tokio::sync::mpsc::unbounded_channel();
        let mut report = |pos, state| events.send((pos, state)).unwrap();
        let upload = ControlledUpload {
            control: &child,
            progress: &mut report,
        };
        let copy = write_window(
            16,
            None,
            rx,
            child.cancel_token(),
            disconnect,
            2,
            Some(upload),
            |pos, data| {
                let (ack, wait) = tokio::sync::oneshot::channel();
                sent.send((pos, data[0], ack)).unwrap();
                Ok(wait.map(|r| r.unwrap()))
            },
        );
        let control = async {
            let (pos, n, first) = writes.recv().await.unwrap();
            assert_eq!((pos, n), (16, 1));
            let (pos, n, second) = writes.recv().await.unwrap();
            assert_eq!((pos, n), (20, 2));
            parent.pause();
            second.send(Ok(())).unwrap();
            assert!(progress.try_recv().is_err());
            first.send(Ok(())).unwrap();
            assert_eq!(progress.recv().await.unwrap(), (20, TransferState::Running));
            assert_eq!(progress.recv().await.unwrap(), (24, TransferState::Running));
            assert_eq!(progress.recv().await.unwrap(), (24, TransferState::Paused));
            assert!(writes.try_recv().is_err());
            parent.resume();
            let (pos, n, third) = writes.recv().await.unwrap();
            assert_eq!((pos, n), (24, 3));
            third.send(Ok(())).unwrap();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(copy, control)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap(), 12);
    }

    #[tokio::test]
    async fn folder_upload_quick_resume_keeps_inflight_data_and_rejected_writes_out_of_the_checkpoint(
    ) {
        let parent = TransferController::new();
        let child = parent.file_in_folder(false);
        let (tx, rx) = async_channel::bounded(2);
        tx.send(Bytes::from_static(b"first")).await.unwrap();
        tx.send(Bytes::from_static(b"second")).await.unwrap();
        drop(tx);
        let (_connection, disconnect) = watch::channel(false);
        let mut events = Vec::new();
        let mut report = |pos, state| events.push((pos, state));
        let upload = ControlledUpload {
            control: &child,
            progress: &mut report,
        };
        let result = write_window(
            7,
            None,
            rx,
            child.cancel_token(),
            disconnect,
            1,
            Some(upload),
            |pos, data| {
                if pos == 7 {
                    assert_eq!(data, b"first");
                    parent.pause();
                } else {
                    assert_eq!(pos, 12);
                    assert_eq!(data, b"second");
                }
                Ok(std::future::poll_fn(|_| {
                    std::task::Poll::Ready(if parent.is_paused() {
                        parent.resume();
                        Ok(())
                    } else {
                        Err(TransportError::Io("write rejected".into()))
                    })
                }))
            },
        )
        .await;
        assert!(matches!(result, Err(TransportError::Io(_))));
        assert_eq!(events, [(12, TransferState::Running)]);
    }

    #[tokio::test]
    async fn paused_transfer_checkpoint_reports_the_gate_offset_before_resume() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("input");
        let dst = tmp.path().join("output");
        std::fs::write(&src, b"prefix plus suffix").unwrap();
        std::fs::write(&dst, b"prefix").unwrap();
        let fs = Arc::new(LocalFsSession::new(None));
        let src = src.to_str().unwrap();
        let dst = dst.to_str().unwrap();
        let checkpoint = TransferCheckpoint {
            endpoint_fingerprint: "local".into(),
            source_path: src.into(),
            dest_path: dst.into(),
            offset: 6,
            expected_size: Some(18),
            modified_ms: Some(fs.stat(src).await.unwrap().modified_ms),
        };
        let parent = TransferController::new();
        let controller = parent.file_in_folder(false);
        parent.pause();
        let (tx, rx) = async_channel::unbounded();
        let copy = transfer_file_with_progress(
            "paused".into(), TransferDirection::LocalToLocal, fs.clone(), fs, src, dst,
            "local", Some(&checkpoint), controller, Some(tx),
        );
        let (result, ()) = tokio::join!(copy, async {
            let paused = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap().unwrap();
            assert_eq!(paused.state, TransferState::Paused);
            assert_eq!(paused.bytes_transferred, 6);
            assert_eq!(paused.checkpoint.unwrap().offset, 6);
            assert_eq!(std::fs::read(dst).unwrap(), b"prefix");
            parent.resume();
        });
        assert_eq!(result.unwrap().state, TransferState::Completed);
        assert_eq!(std::fs::read(dst).unwrap(), b"prefix plus suffix");
    }

    #[tokio::test]
    async fn paused_resume_rejects_rewritten_local_source_before_appending() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("input");
        let dst = tmp.path().join("output");
        std::fs::write(&src, b"AAAABBBB").unwrap();
        std::fs::write(&dst, b"AAAA").unwrap();
        let fs = Arc::new(LocalFsSession::new(None));
        let src = src.to_str().unwrap();
        let dst = dst.to_str().unwrap();
        let checkpoint = TransferCheckpoint {
            endpoint_fingerprint: "local".into(),
            source_path: src.into(),
            dest_path: dst.into(),
            offset: 4,
            expected_size: Some(8),
            modified_ms: Some(fs.stat(src).await.unwrap().modified_ms),
        };
        let parent = TransferController::new();
        let controller = parent.file_in_folder(false);
        parent.pause();
        let (tx, rx) = async_channel::unbounded();
        let copy = transfer_file_with_progress(
            "paused-rewrite".into(), TransferDirection::LocalToLocal, fs.clone(), fs,
            src, dst, "local", Some(&checkpoint), controller, Some(tx),
        );
        let (result, ()) = tokio::join!(copy, async {
            let paused = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap().unwrap();
            assert_eq!(paused.state, TransferState::Paused);
            assert_eq!(paused.checkpoint.unwrap().offset, 4);
            assert_eq!(std::fs::read(dst).unwrap(), b"AAAA");
            std::fs::write(src, b"CCCCDDDD").unwrap();
            parent.resume();
        });
        assert!(result.is_err(), "rewritten source must not append stale bytes");
        assert_eq!(std::fs::read(dst).unwrap(), b"AAAA");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn nonregular_source_checkpoint_rejects_before_opening_the_fifo() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("stream");
        let dest = temp.path().join("output");
        assert!(std::process::Command::new("mkfifo").arg(&source).status().unwrap().success());
        let fs = Arc::new(LocalFsSession::new(None));
        let src = source.to_str().unwrap();
        let dst = dest.to_str().unwrap();
        let cp = TransferCheckpoint {
            endpoint_fingerprint: "local".into(),
            source_path: src.into(),
            dest_path: dst.into(),
            offset: 0,
            expected_size: None,
            modified_ms: Some(fs.stat(src).await.unwrap().modified_ms),
        };
        let result = tokio::time::timeout(Duration::from_secs(2), transfer_file_with_progress(
            "fifo-checkpoint".into(), TransferDirection::LocalToLocal, fs.clone(), fs,
            src, dst, "local", Some(&cp), TransferController::new(), None,
        )).await.expect("must not hang trying to open or hash a FIFO");
        assert!(result.unwrap_err().to_string().contains("non-regular local source"));
        assert!(!dest.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn nonregular_destination_checkpoint_rejects_before_opening_the_fifo() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let dest = temp.path().join("stream");
        std::fs::write(&source, b"file contents").unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&dest).status().unwrap().success());
        let fs = Arc::new(LocalFsSession::new(None));
        let src = source.to_str().unwrap();
        let dst = dest.to_str().unwrap();
        let cp = TransferCheckpoint {
            endpoint_fingerprint: "local".into(), source_path: src.into(), dest_path: dst.into(),
            offset: 0, expected_size: Some(13), modified_ms: Some(fs.stat(src).await.unwrap().modified_ms),
        };
        let result = tokio::time::timeout(Duration::from_secs(2), transfer_file_with_progress(
            "fifo-destination-checkpoint".into(), TransferDirection::LocalToLocal, fs.clone(), fs,
            src, dst, "local", Some(&cp), TransferController::new(), None,
        )).await.expect("must not hang trying to open a FIFO destination");
        assert!(result.is_err());
        use std::os::unix::fs::FileTypeExt;
        assert!(std::fs::symlink_metadata(dest).unwrap().file_type().is_fifo());
    }

    #[tokio::test]
    async fn interrupted_copy_validates_both_files_before_opening_the_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source");
        let dst = tmp.path().join("destination");
        let src = src.to_str().unwrap();
        let dst = dst.to_str().unwrap();
        let fs = Arc::new(LocalFsSession::new(None));
        let copy = |checkpoint: Option<TransferCheckpoint>| {
            let fs = fs.clone();
            async move {
                transfer_file_with_progress(
                    "item".into(),
                    TransferDirection::LocalToLocal,
                    fs.clone(),
                    fs,
                    src,
                    dst,
                    "local",
                    checkpoint.as_ref(),
                    TransferController::new(),
                    None,
                )
                .await
            }
        };
        std::fs::write(dst, b"keep").unwrap();
        assert!(copy(None).await.is_err());
        assert_eq!(std::fs::read(dst).unwrap(), b"keep");
        std::fs::write(src, b"keep going").unwrap();
        let alias=tmp.path().join("hardlink");
        std::fs::hard_link(src,&alias).unwrap();
        let same_file=transfer_file_with_progress("alias".into(),TransferDirection::LocalToLocal,fs.clone(),fs.clone(),src,alias.to_str().unwrap(),"local",None,TransferController::new(),None).await;
        assert!(same_file.is_err());
        assert_eq!(std::fs::read(src).unwrap(),b"keep going");
        let checkpoint = TransferCheckpoint {
            endpoint_fingerprint: "local".into(),
            source_path: src.into(),
            dest_path: dst.into(),
            offset: 4,
            expected_size: Some(10),
            modified_ms: Some(fs.stat(src).await.unwrap().modified_ms),
        };
        let mut changed_source = checkpoint.clone();
        changed_source.modified_ms = Some(checkpoint.modified_ms.unwrap() - 1000);
        assert!(copy(Some(changed_source)).await.is_err());
        assert_eq!(std::fs::read(dst).unwrap(), b"keep");
        std::fs::write(dst, b"ke").unwrap();
        assert!(copy(Some(checkpoint.clone())).await.is_err());
        assert_eq!(std::fs::read(dst).unwrap(), b"ke");
        std::fs::write(dst, b"keep").unwrap();
        #[cfg(unix)]
        {
            let original = tmp.path().join("saved-partial");
            std::fs::rename(dst, &original).unwrap();
            std::os::unix::fs::symlink(&original, dst).unwrap();
            assert!(copy(Some(checkpoint.clone())).await.is_err());
            assert_eq!(std::fs::read(&original).unwrap(), b"keep");
            std::fs::remove_file(dst).unwrap();
            std::fs::rename(original, dst).unwrap();
        }
        copy(Some(checkpoint)).await.unwrap();
        assert_eq!(std::fs::read(dst).unwrap(), b"keep going");
        std::fs::write(src, []).unwrap();
        copy(None).await.unwrap();
        assert!(std::fs::read(dst).unwrap().is_empty());
        std::fs::write(src, vec![7u8; 4 * 1024 * 1024]).unwrap();
        std::fs::remove_file(dst).unwrap();
        std::fs::create_dir(dst).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(5), copy(None))
                .await
                .expect("reader remained blocked after writer stopped")
                .is_err()
        );
    }

    #[tokio::test]
    async fn empty_transfer_reports_known_zero_without_claiming_a_write() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("empty");
        let dst = tmp.path().join("copy");
        std::fs::write(&src, b"").unwrap();
        let fs = Arc::new(LocalFsSession::new(None));
        let (tx, rx) = async_channel::unbounded();
        transfer_file_with_progress(
            "zero".into(), TransferDirection::Upload, fs.clone(), fs,
            src.to_str().unwrap(), dst.to_str().unwrap(), "local", None,
            TransferController::new(), Some(tx),
        ).await.unwrap();
        let active = rx.try_recv().unwrap();
        assert_eq!(active.state, TransferState::Running);
        assert_eq!((active.bytes_transferred, active.total_bytes), (0, Some(0)));
        assert!(active.checkpoint.is_none());
        assert_eq!(rx.try_recv().unwrap().state, TransferState::Completed);
        assert_eq!(std::fs::metadata(dst).unwrap().len(), 0);
    }

    #[tokio::test]
    async fn local_fs_session_archive_and_transfer_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let src_file = tmp.path().join("hello.txt");
        let dst_file = tmp.path().join("hello_copy.txt");
        let archive = tmp.path().join("bundle.tar.gz");
        let extract_dir = tmp.path().join("extracted");

        let payload = vec![0x5Au8; 100_000]; // > 3 chunks of 32 KiB
        tokio::fs::write(&src_file, &payload).await.unwrap();

        let fs = Arc::new(LocalFsSession::new(Some(tmp.path().to_path_buf())));
        let res = transfer_file_with_progress(
            "t1".into(),
            TransferDirection::LocalToLocal,
            fs.clone(),
            fs.clone(),
            src_file.to_str().unwrap(),
            dst_file.to_str().unwrap(),
            "local",
            None,
            TransferController::new(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(res.state, TransferState::Completed);
        assert_eq!(tokio::fs::read(&dst_file).await.unwrap(), payload);

        fs.create_archive(
            &[src_file.to_string_lossy().into_owned()],
            archive.to_str().unwrap(),
        )
        .await
        .unwrap();
        fs.extract_archive(archive.to_str().unwrap(), extract_dir.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(
            tokio::fs::read(extract_dir.join("hello.txt")).await.unwrap(),
            payload
        );

        // Zip create + extract roundtrip
        let zip_archive = tmp.path().join("bundle.zip");
        let zip_extract_dir = tmp.path().join("zip_extracted");
        fs.create_archive(
            &[src_file.to_string_lossy().into_owned()],
            zip_archive.to_str().unwrap(),
        )
        .await
        .unwrap();
        fs.extract_archive(
            zip_archive.to_str().unwrap(),
            zip_extract_dir.to_str().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            tokio::fs::read(zip_extract_dir.join("hello.txt"))
                .await
                .unwrap(),
            payload
        );
    }

    #[test]
    fn sftp_transfer_session_leases_soft_close_and_hard_close_tokens_match_official_specs() {
        let store = SftpTransferSessionLeaseStore::new();
        assert!(!store.is_held("sftp-1"));
        assert!(!store.mark_soft_closed("sftp-1"));

        assert!(store.acquire("sftp-1", "tx-1"));
        assert!(store.acquire("sftp-1", "tx-2"));
        assert_eq!(store.lease_count("sftp-1"), 2);
        assert!(store.mark_soft_closed("sftp-1"));
        assert!(store.is_soft_closed("sftp-1"));

        // Releasing first lease does not hard-close yet
        let r1 = store.release("sftp-1", "tx-1");
        assert!(r1.released);
        assert!(!r1.should_hard_close);
        assert_eq!(r1.remaining, 1);

        // Releasing last lease triggers pending hard-close token
        let r2 = store.release("sftp-1", "tx-2");
        assert!(r2.released);
        assert!(r2.should_hard_close);
        let token = store.pending_hard_close_token("sftp-1").unwrap();

        // New child transfer before commit cancels deferred close and keeps soft-close sticky
        assert!(store.acquire("sftp-1", "tx-3"));
        assert!(store.is_soft_closed("sftp-1"));
        assert!(!store.commit_hard_close("sftp-1", token));

        // Final release + commit prevents further leases
        let r3 = store.release("sftp-1", "tx-3");
        assert!(r3.should_hard_close);
        let token2 = store.pending_hard_close_token("sftp-1").unwrap();
        assert!(store.commit_hard_close("sftp-1", token2));
        assert!(store.is_hard_close_committed("sftp-1"));
        assert!(!store.acquire("sftp-1", "tx-4"));
        assert!(!store.acquire_all(&["sftp-1".into(), "sftp-2".into()], "tx-5"));
        assert!(!store.is_held("sftp-2"));
        assert_eq!(channel_alias_lease_id("a1"), "sftp-channel-alias:a1");
    }

    #[test]
    fn publish_local_file_exclusive_never_overwrites_existing_target() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("staged.tmp");
        let dst = tmp.path().join("final.txt");
        std::fs::write(&src, b"new content").unwrap();

        let id = publish_local_file_exclusive(&src, &dst, PublishLocalFileOptions::default(), None)
            .unwrap();
        assert_eq!(id.size, 11);
        assert_eq!(std::fs::read(&dst).unwrap(), b"new content");

        // Second exclusive publish against existing destination must fail without overwriting
        let src2 = tmp.path().join("staged2.tmp");
        std::fs::write(&src2, b"different").unwrap();
        assert!(publish_local_file_exclusive(&src2, &dst, PublishLocalFileOptions::default(), None).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"new content");

        // Copy-only fallback path also works exclusively
        let dst_copy = tmp.path().join("final_copy.txt");
        let id2 = publish_local_file_exclusive(
            &src2,
            &dst_copy,
            PublishLocalFileOptions {
                copy_only: true,
                preserve_mode: true,
            },
            None,
        )
        .unwrap();
        assert_eq!(id2.size, 9);
        assert_eq!(std::fs::read(&dst_copy).unwrap(), b"different");
    }

    #[tokio::test]
    async fn local_fs_list_survives_broken_symlinks_and_tree_traversal_guards_cycles_and_budgets() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("upload_root");
        let empty_sub = root.join("empty_dir");
        std::fs::create_dir_all(&empty_sub).unwrap();
        std::fs::write(root.join("a.txt"), b"hello").unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("missing_target"), root.join("broken_link"))
                .unwrap();
            // Create a cyclic symlink pointing back to root
            std::os::unix::fs::symlink(&root, empty_sub.join("loop_to_root")).unwrap();
        }

        // LocalFsSession::list must not fail on broken symlinks
        let fs = LocalFsSession::new(Some(tmp.path().to_path_buf()));
        let listed = fs.list(root.to_str().unwrap()).await.unwrap();
        assert!(listed.iter().any(|e| e.name == "a.txt"));
        #[cfg(unix)]
        {
            let broken = listed.iter().find(|e| e.name == "broken_link").unwrap();
            assert_eq!(broken.kind, SftpEntryKind::Symlink);
            assert_eq!(broken.link_target, None);
        }

        // collect_local_tree_entries preserves empty dirs and suppresses cyclic symlinks
        let tree = collect_local_tree_entries(
            &root,
            LocalTreeTraversalBudget::default(),
            None,
        )
        .unwrap();
        assert!(tree.iter().any(|e| e.relative_path == "upload_root" && e.is_dir));
        assert!(tree
            .iter()
            .any(|e| e.relative_path == "upload_root/empty_dir" && e.is_dir));
        assert!(tree
            .iter()
            .any(|e| e.relative_path == "upload_root/a.txt" && !e.is_dir && e.size == 5));
        assert!(!tree
            .iter()
            .any(|e| e.relative_path.contains("loop_to_root")));

        // Budget enforcement rejects excessive directories or entries
        assert!(collect_local_tree_entries(
            &root,
            LocalTreeTraversalBudget::with_limits(1, 100),
            None,
        )
        .is_err());
        assert!(collect_local_tree_entries(
            &root,
            LocalTreeTraversalBudget::with_limits(100, 1),
            None,
        )
        .is_err());
    }

    #[test]
    fn transfer_limits_and_term_sshd_concurrency_clamp_match_official_specs() {
        assert_eq!(MAX_SFTP_PACKET_BYTES, 32 * 1024);
        assert_eq!(UPLOAD_TRANSFER_CONCURRENCY, 64);
        assert_eq!(DOWNLOAD_TRANSFER_CONCURRENCY, 64);
        assert_eq!(SFTP_OPEN_TIMEOUT_MS, 15_000);
        assert_eq!(SFTP_REQUEST_TIMEOUT_MS, 30_000);
        assert_eq!(FAST_DOWNLOAD_CHANNELS_PER_SESSION, 1);
        assert_eq!(SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES, 2 * 1024 * 1024);
        assert_eq!(SMALL_UPLOAD_SHARED_MAX_BYTES, 2 * 1024 * 1024);

        assert_eq!(
            get_sftp_transfer_concurrency(Some("SSH-2.0-TERM-SSHD"), UPLOAD_TRANSFER_CONCURRENCY),
            1
        );
        assert_eq!(
            get_sftp_transfer_concurrency(Some("SSH-2.0-term-sshd-1.0"), DOWNLOAD_TRANSFER_CONCURRENCY),
            1
        );
        assert_eq!(
            get_sftp_transfer_concurrency(Some("SSH-2.0-OpenSSH_9.6"), UPLOAD_TRANSFER_CONCURRENCY),
            64
        );
        assert_eq!(get_sftp_transfer_concurrency(None, 16), 16);
    }

    #[test]
    fn remote_transfer_attributes_keep_unknown_lengths_and_normalize_seconds() {
        let mut attrs = FileAttributes::empty();
        for seconds in [None, Some(0), Some(2_678_400), Some(946_684_800), Some(u32::MAX)] {
            attrs.mtime = seconds;
            for size in [None, Some(0), Some(42)] {
                attrs.size = size;
                let (entry, length) = RusshSftpSession::transfer_entry("/dir/a", &attrs, None);
                assert_eq!(length, size);
                assert_eq!(entry.size, size.unwrap_or(0));
                assert_eq!(entry.modified_ms, i64::from(seconds.unwrap_or(0)) * 1000);
            }
        }
    }

    fn owner_test_attrs(uid: Option<u32>) -> FileAttributes {
        let mut attrs = FileAttributes::empty();
        attrs.uid = uid;
        attrs
    }

    #[test]
    fn remote_listing_owner_prefers_longname_user_over_uid() {
        let attrs = owner_test_attrs(Some(501));
        let longname = "-rw-r--r--    1 alice    staff          12 Dec  8 16:00 a.txt";
        let entry = RusshSftpSession::attrs_to_entry(
            "a.txt".into(),
            &attrs,
            None,
            Some(longname),
        );
        assert_eq!(entry.owner.as_deref(), Some("alice"));
    }

    #[test]
    fn remote_listing_owner_accepts_acl_suffix_in_longname() {
        let attrs = owner_test_attrs(Some(501));
        let longname = "drwxr-xr-x+   3 bob      users           4096 Dec  8 16:00 dir";
        let entry = RusshSftpSession::attrs_to_entry("dir".into(), &attrs, None, Some(longname));
        assert_eq!(entry.owner.as_deref(), Some("bob"));
    }

    #[test]
    fn remote_listing_owner_falls_back_to_uid_when_longname_has_no_user() {
        let attrs = owner_test_attrs(Some(501));
        let entry = RusshSftpSession::attrs_to_entry(
            "a.txt".into(),
            &attrs,
            None,
            Some("not a longname"),
        );
        assert_eq!(entry.owner.as_deref(), Some("501"));
    }

    #[test]
    fn remote_stat_owner_without_longname_uses_uid() {
        let attrs = owner_test_attrs(Some(0));
        let entry = RusshSftpSession::attrs_to_entry("a.txt".into(), &attrs, None, None);
        assert_eq!(entry.owner.as_deref(), Some("0"));
    }

    #[test]
    fn remote_listing_owner_absent_when_neither_longname_nor_uid() {
        let attrs = owner_test_attrs(None);
        let entry = RusshSftpSession::attrs_to_entry("a.txt".into(), &attrs, None, None);
        assert_eq!(entry.owner, None);
    }

    #[cfg(unix)]
    #[test]
    fn local_owner_is_name_only_for_the_current_user() {
        assert_eq!(owner_for_uid(501, 501, || Some("alice".into())), "alice");
        assert_eq!(owner_for_uid(0, 501, || Some("root".into())), "0");
        assert_eq!(owner_for_uid(501, 501, || None), "501");
        assert_eq!(owner_for_uid(501, 501, || Some(String::new())), "501");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_listing_reports_owner_for_each_entry() {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), b"x").unwrap();
        std::fs::create_dir(tmp.path().join("dir")).unwrap();
        let fs = LocalFsSession::new(None);
        let entries = fs.list(tmp.path().to_str().unwrap()).await.unwrap();
        assert_eq!(entries.len(), 2);
        let euid = rustix::process::geteuid().as_raw();
        for entry in entries {
            let meta = std::fs::metadata(tmp.path().join(&entry.name)).unwrap();
            let expected = owner_for_uid(meta.uid(), euid, || passwd_name(euid));
            assert_eq!(entry.owner.as_deref(), Some(expected.as_str()));
            assert_ne!(entry.owner.as_deref(), Some(""));
        }
    }

    struct ShortReadSession;
    #[async_trait::async_trait]
    impl SftpSession for ShortReadSession {
        async fn home_dir(&self) -> Result<String, TransportError> {
            Ok("/".into())
        }
        async fn realpath(&self, path: &str) -> Result<String, TransportError> {
            Ok(path.to_string())
        }
        async fn list(&self, _path: &str) -> Result<Vec<SftpEntry>, TransportError> {
            Ok(Vec::new())
        }
        async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
            let kind = match path {
                "/missing" => return Err(TransportError::NotFound(path.to_owned())),
                "/dir" => SftpEntryKind::Directory,
                "/broken" | "/alias" | "/dir-link" => SftpEntryKind::Symlink,
                _ => SftpEntryKind::File,
            };
            Ok(SftpEntry {
                name: path.to_string(),
                kind,
                size: 4096,
                modified_ms: 0,
                permissions: "-rw-r--r--".into(),
                mode: 0o644,
                owner: None,
                group: None,
                link_target: match path {
                    "/alias" => Some(SftpEntryKind::File),
                    "/dir-link" => Some(SftpEntryKind::Directory),
                    _ => None,
                },
                hidden: false,
            })
        }
        async fn download_stat(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
            let mut entry = self.stat(path).await?;
            if path == "/unknown" {
                entry.size = 0;
                return Ok((entry, None));
            }
            let size = entry.size;
            Ok((entry, Some(size)))
        }
        async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
            self.stat(path).await
        }
        async fn create_empty_file(
            &self,
            _path: &str,
            _overwrite: bool,
        ) -> Result<(), TransportError> {
            Ok(())
        }
        async fn mkdir(&self, _path: &str) -> Result<(), TransportError> {
            Ok(())
        }
        async fn rename(&self, _from: &str, _to: &str) -> Result<(), TransportError> {
            Ok(())
        }
        async fn delete(&self, _path: &str, _recursive: bool) -> Result<(), TransportError> {
            Ok(())
        }
        async fn chmod(&self, _path: &str, _mode: u32) -> Result<(), TransportError> {
            Ok(())
        }
        async fn create_archive_checked(
            &self,
            _options: &crate::scp_protocol::ArchiveCreateOptions,
        ) -> Result<crate::scp_protocol::ArchiveCreateResult, TransportError> {
            Err(TransportError::Unsupported("mock".into()))
        }
        async fn extract_archive(
            &self,
            _archive_path: &str,
            _dest_dir: &str,
        ) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("mock".into()))
        }
        async fn close(&self) -> Result<(), TransportError> {
            Ok(())
        }
        async fn read_stream(
            &self,
            _path: &str,
            _offset: u64,
            tx: async_channel::Sender<Bytes>,
            _cancel: CancellationToken,
        ) -> Result<u64, TransportError> {
            let _ = tx.send(Bytes::from(vec![b'x'; 1024])).await;
            Ok(1024)
        }
        async fn write_stream(
            &self,
            _path: &str,
            _offset: u64,
            rx: async_channel::Receiver<Bytes>,
            _cancel: CancellationToken,
        ) -> Result<u64, TransportError> {
            let mut total = 0u64;
            while let Ok(chunk) = rx.recv().await {
                total += chunk.len() as u64;
            }
            Ok(total)
        }
    }

    #[tokio::test]
    async fn resume_download_keeps_the_original_snapshot_and_verifies_the_entire_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("log");
        let dst = dir.path().join("partial");
        let session = || Arc::new(LocalFsSession::new(None));
        let bytes: Vec<_> = (0..150_000).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &bytes).unwrap();
        let copy = async |planned: u64, prefix: &[u8], direction: TransferDirection, modified_ms: i64| {
            std::fs::write(&dst, prefix).unwrap();
            let cp = TransferCheckpoint {
                endpoint_fingerprint: "mock".into(),
                source_path: src.to_str().unwrap().into(),
                dest_path: dst.to_str().unwrap().into(),
                offset: prefix.len() as u64,
                expected_size: Some(planned),
                modified_ms: Some(modified_ms),
            };
            transfer_file_with_progress(
                "snapshot".into(), direction, session(), session(), &cp.source_path, &cp.dest_path,
                "mock", Some(&cp), TransferController::new(), None,
            ).await
        };
        use TransferDirection::{Download, Upload};
        for (planned, prefix) in [(0, 0), (17, 17), (85_133, 13), (85_133, 75_000)] {
            let done = copy(planned, &bytes[..prefix], Download, 1).await.unwrap();
            assert_eq!(done.total_bytes, Some(planned));
            assert_eq!(done.bytes_transferred, planned);
            assert_eq!(std::fs::read(&dst).unwrap(), &bytes[..planned as usize]);
        }
        for (planned, prefix, direction) in [
            (80, b"bad".as_slice(), Download),
            (2, &bytes[..3], Download),
            (80, &bytes[..3], Upload),
            (150_001, &bytes[..3], Download),
            (150_000, &bytes[..3], Download),
        ] {
            assert!(copy(planned, prefix, direction, 1).await.is_err());
            assert_eq!(std::fs::read(&dst).unwrap(), prefix);
        }
        copy(150_000, &bytes[..3], Download, 0).await.unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), bytes);
    }

    #[tokio::test]
    async fn remote_relay_rechecks_both_endpoints_and_reuses_only_matching_prefixes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("live.log");
        let target = dir.path().join("copy.log");
        let data: Vec<_> = (0..160_000).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        let mut cp = TransferCheckpoint {
            endpoint_fingerprint: "source->target".into(),
            source_path: source.to_str().unwrap().into(),
            dest_path: target.to_str().unwrap().into(),
            offset: 70_000,
            expected_size: Some(100_003),
            modified_ms: Some(1),
        };
        let copy = async |saved: &TransferCheckpoint, endpoint: &str| {
            transfer_file_with_progress(
                "relay".into(), TransferDirection::RemoteToRemote,
                Arc::new(LocalFsSession::new(None)), Arc::new(LocalFsSession::new(None)),
                source.to_str().unwrap(), target.to_str().unwrap(),
                endpoint, Some(saved), TransferController::new(), None,
            ).await
        };
        let prefix = &data[..cp.offset as usize];
        std::fs::write(&target, prefix).unwrap();
        for endpoint in ["new->target", "source->new"] {
            assert!(copy(&cp, endpoint).await.is_err());
            assert_eq!(std::fs::read(&target).unwrap(), prefix);
        }
        for pos in [0, 32_768, prefix.len() - 1] {
            let mut damaged = prefix.to_vec();
            damaged[pos] ^= 1;
            std::fs::write(&target, &damaged).unwrap();
            assert!(copy(&cp, &cp.endpoint_fingerprint).await.is_err());
            assert_eq!(std::fs::read(&target).unwrap(), damaged);
        }
        for (offset, end) in [(70_000, 100_003), (70_000, 70_000), (0, 0)] {
            cp.offset = offset;
            cp.expected_size = Some(end);
            std::fs::write(&target, &data[..offset as usize]).unwrap();
            let done = copy(&cp, &cp.endpoint_fingerprint).await.unwrap();
            assert_eq!(done.bytes_transferred, end);
            assert_eq!(done.total_bytes, Some(end));
            assert_eq!(std::fs::read(&target).unwrap(), &data[..end as usize]);
        }
    }

    #[tokio::test]
    async fn resume_download_unknown_size_uses_verified_prefix_and_wire_length() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("partial");
        let cp = TransferCheckpoint {
            endpoint_fingerprint: "mock".into(),
            source_path: "/unknown".into(),
            dest_path: target.to_str().unwrap().into(),
            offset: 3,
            expected_size: Some(1024),
            modified_ms: Some(1),
        };
        for direction in [TransferDirection::Download, TransferDirection::RemoteToRemote] {
            std::fs::write(&target, b"xxx").unwrap();
            let done = transfer_file_with_progress(
                "unknown".into(), direction, Arc::new(ShortReadSession),
                Arc::new(LocalFsSession::new(None)), &cp.source_path, &cp.dest_path,
                "mock", Some(&cp), TransferController::new(), None,
            ).await.unwrap();
            assert_eq!(done.total_bytes, Some(1024));
            assert_eq!(std::fs::read(&target).unwrap(), vec![b'x'; 1024]);
        }
    }

    #[tokio::test]
    async fn download_stat_is_rechecked_before_streams_and_unknown_sizes_use_wire_length() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("result");
        let transfer = async |path: &str| {
            transfer_file_with_progress(
                "snapshot".into(), TransferDirection::Download, Arc::new(ShortReadSession),
                Arc::new(LocalFsSession::new(None)), path, target.to_str().unwrap(),
                "mock", None, TransferController::new(), None,
            ).await
        };
        for path in ["/missing", "/dir", "/broken", "/dir-link"] {
            std::fs::write(&target, b"keep").unwrap();
            assert!(transfer(path).await.is_err(), "{path}");
            assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        }
        for path in ["/alias", "/unknown"] {
            std::fs::remove_file(&target).unwrap();
            let done = transfer(path).await.unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), vec![b'x'; 1024]);
            assert_eq!(done.total_bytes, Some(1024));
            assert_eq!(done.checkpoint.unwrap().expected_size, Some(1024));
        }
    }

    #[tokio::test]
    async fn sftp06_transfer_file_with_progress_detects_premature_eof_all_directions() {
        let src: Arc<dyn SftpSession> = Arc::new(ShortReadSession);
        let dst: Arc<dyn SftpSession> = Arc::new(ShortReadSession);

        for direction in [
            TransferDirection::Download,
            TransferDirection::Upload,
            TransferDirection::LocalToLocal,
            TransferDirection::RemoteToRemote,
        ] {
            let controller = TransferController::new();
            let err = transfer_file_with_progress(
                "sftp06-eof".into(),
                direction,
                Arc::clone(&src),
                Arc::clone(&dst),
                "/src.bin",
                "/dst.bin",
                "mock-ep",
                None,
                controller,
                None,
            )
            .await
            .unwrap_err();
            assert!(
                matches!(err, TransportError::Io(ref msg) if msg.contains("ended before the expected size")),
                "direction {direction:?} must fail on premature EOF, got {err:?}"
            );
        }
    }
}
