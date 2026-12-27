use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;

    #[test]
    fn packed_archive_validation_enforces_trailer_safety_and_symlink_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let archive_path = tmp.path().join("valid.tar.gz");
        {
            let f = File::create(&archive_path).unwrap();
            let enc = GzEncoder::new(f, Compression::default());
            let mut b = tar::Builder::new(enc);
            let mut d = tar::Header::new_gnu();
            d.set_entry_type(tar::EntryType::Directory);
            d.set_mode(0o755);
            d.set_size(0);
            b.append_data(&mut d, "bundle", std::io::empty()).unwrap();

            let mut f_hdr = tar::Header::new_gnu();
            f_hdr.set_entry_type(tar::EntryType::Regular);
            f_hdr.set_mode(0o644);
            f_hdr.set_size(5);
            b.append_data(&mut f_hdr, "bundle/a.txt", &b"hello"[..])
                .unwrap();
            let enc = b.into_inner().unwrap();
            enc.finish().unwrap();
        }

        let stage = tmp.path().join("stage");
        std::fs::create_dir_all(&stage).unwrap();
        let names = vec!["bundle".to_string()];
        let (outcome, _) = extract_packed_archive_sync(
            &archive_path,
            &stage,
            PackedArchiveFormat::Gzip,
            &names,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(outcome, PackedStageOutcome::Staged);
        assert_eq!(std::fs::read(stage.join("bundle/a.txt")).unwrap(), b"hello");

        let dest = tmp.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let pub_res = publish_packed_archive_sync(
            &stage,
            &dest,
            &names,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(pub_res, PackedPublishOutcome::Completed);
        assert_eq!(std::fs::read(dest.join("bundle/a.txt")).unwrap(), b"hello");

        // Publishing again with existing target detects Conflict cleanly
        let stage2 = tmp.path().join("stage2");
        std::fs::create_dir_all(stage2.join("bundle")).unwrap();
        std::fs::write(stage2.join("bundle/a.txt"), b"hello").unwrap();
        let conflict = publish_packed_archive_sync(
            &stage2,
            &dest,
            &names,
            None,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(conflict, PackedPublishOutcome::Conflict);
    }

    #[test]
    fn packed_archive_rejects_truncated_and_escaping_symlink_and_falls_back_on_root_symlink() {
        let tmp = tempfile::tempdir().unwrap();

        // 1. Truncated archive (missing terminal zero blocks) must fail
        let trunc = tmp.path().join("trunc.tar");
        {
            let mut b = tar::Builder::new(Vec::new());
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Regular);
            h.set_size(2);
            b.append_data(&mut h, "x", &b"hi"[..]).unwrap();
            let mut bytes = b.into_inner().unwrap();
            bytes.truncate(1024); // strip zero blocks
            std::fs::write(&trunc, bytes).unwrap();
        }
        let s1 = tmp.path().join("s1");
        std::fs::create_dir_all(&s1).unwrap();
        assert!(extract_packed_archive_sync(
            &trunc,
            &s1,
            PackedArchiveFormat::Tar,
            &["x".into()],
            &CancellationToken::new(),
        )
        .is_err());

        // 2. Escaping absolute symlink inside directory must hard-fail
        let bad_sym = tmp.path().join("bad_sym.tar");
        {
            let f = File::create(&bad_sym).unwrap();
            let mut b = tar::Builder::new(f);
            let mut d = tar::Header::new_gnu();
            d.set_entry_type(tar::EntryType::Directory);
            d.set_size(0);
            b.append_data(&mut d, "dir", std::io::empty()).unwrap();
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            b.append_link(&mut l, "dir/leak", "/etc/passwd").unwrap();
            b.finish().unwrap();
        }
        let s2 = tmp.path().join("s2");
        std::fs::create_dir_all(&s2).unwrap();
        assert!(extract_packed_archive_sync(
            &bad_sym,
            &s2,
            PackedArchiveFormat::Tar,
            &["dir".into()],
            &CancellationToken::new(),
        )
        .is_err());

        // 3. Root-level symlink falls back to Unsupported cleanly without creating local symlink
        let root_sym = tmp.path().join("root_sym.tar");
        {
            let f = File::create(&root_sym).unwrap();
            let mut b = tar::Builder::new(f);
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            b.append_link(&mut l, "linkroot", "/opt/target").unwrap();
            b.finish().unwrap();
        }
        let s3 = tmp.path().join("s3");
        std::fs::create_dir_all(&s3).unwrap();
        let (outcome, _) = extract_packed_archive_sync(
            &root_sym,
            &s3,
            PackedArchiveFormat::Tar,
            &["linkroot".into()],
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(outcome, PackedStageOutcome::Unsupported);
        assert!(!s3.join("linkroot").exists());
    }
}

#[cfg(unix)]
#[test]
fn packed_publication_preserves_epoch_and_file_times_on_both_paths() {
    for cross_disk in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("input.tar");
        let stage = tmp.path().join("stage");
        let dest = tmp.path().join("dest");
        std::fs::create_dir(&stage).unwrap();
        std::fs::create_dir(&dest).unwrap();
        let mut builder = tar::Builder::new(File::create(&archive).unwrap());
        let files = [("epoch", 0), ("file", 1_600_000_000)];
        for (name, seconds) in files {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(4);
            header.set_mtime(seconds);
            header.set_mode(0o600);
            builder.append_data(&mut header, name, &b"test"[..]).unwrap();
        }
        builder.finish().unwrap();
        let names = files.map(|(name, _)| name.to_string());
        let cancel = CancellationToken::new();
        let (outcome, manifest) = extract_packed_archive_sync(
            &archive, &stage, PackedArchiveFormat::Tar, &names, &cancel,
        ).unwrap();
        assert_eq!(outcome, PackedStageOutcome::Staged);
        let result = if cross_disk {
            publish_across_filesystems_sync(&stage, &dest, &names, &cancel)
        } else {
            publish_packed_archive_sync(&stage, &dest, &names, manifest, &cancel)
        };
        assert_eq!(result.unwrap(), PackedPublishOutcome::Completed);
        for (name, seconds) in files {
            let metadata = std::fs::metadata(dest.join(name)).unwrap();
            let expected = UNIX_EPOCH + Duration::from_secs(seconds);
            assert_eq!(metadata.modified().unwrap(), expected);
            assert_eq!(metadata.accessed().unwrap(), expected);
        }
    }
}

#[cfg(unix)]
#[test]
fn packed_short_write_rolls_back_only_the_unmodified_prefix() {
    struct ShortWrite(File, bool);
    impl Write for ShortWrite {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.1 {
                return Err(std::io::Error::other("no further space"));
            }
            self.1 = true;
            self.0.write(&buf[..2])
        }
        fn flush(&mut self) -> std::io::Result<()> { self.0.flush() }
    }
    for edited in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let stage = tmp.path().join("stage");
        let dest = tmp.path().join("dest");
        std::fs::create_dir(&stage).unwrap();
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(stage.join("file"), b"payload").unwrap();
        let target = dest.join("file");
        let mut file = ShortWrite(File::create(&target).unwrap(), false);
        let mut size = 0;
        let result = write_tracked_chunk(&mut file, b"payload", &mut size, &CancellationToken::new());
        assert!(result.is_err());
        assert_eq!(size, 2);
        if edited {
            std::fs::write(&target, b"XX").unwrap();
        }
        let id = FileIdentity::from_meta(&file.0.metadata().unwrap());
        drop(file);
        undo_promotion(
            &dest, "file", &[("file".into(), id)],
            Some(&HashMap::from([("file".into(), size)])), Some(&stage),
        );
        assert_eq!(target.exists(), edited);
        if edited {
            assert_eq!(std::fs::read(target).unwrap(), b"XX");
        }
    }
}
