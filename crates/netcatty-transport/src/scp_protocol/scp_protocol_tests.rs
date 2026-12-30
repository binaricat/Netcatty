use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_errors_require_a_standalone_absence_marker() {
        for (stdout, stderr, code) in [
            ("", "EACCES: lstat '/private/enoent/report.txt'", 2),
            ("", "ls: /tmp/\nENOENT\n/report: Permission denied", 2),
            ("ENOENT", "channel closed", 2),
            ("", "ENOENT", 1),
            ("", "Operation not supported", 2),
        ] {
            assert!(matches!(
                parse_stat_record(stdout, stderr, Some(code)),
                Err(TransportError::Protocol(_))
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn scp_stat_distinguishes_missing_denied_loop_and_broken_link() {
        use std::os::unix::fs::symlink;
        let home = tempfile::tempdir().unwrap();
        symlink("missing", home.path().join("broken")).unwrap();
        symlink("loop", home.path().join("loop")).unwrap();
        let probe = |prefix: &str, path: &str| {
            let cmd = build_stat_command(path, "utf-8").unwrap();
            let output = std::process::Command::new("/bin/sh")
                .current_dir(home.path())
                .arg("-c")
                .arg(format!("{prefix}\n{cmd}"))
                .output()
                .unwrap();
            parse_stat_record(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
                output.status.code(),
            )
        };
        assert!(matches!(probe("", "missing"), Err(TransportError::NotFound(_))));
        assert!(matches!(probe("", "loop/child"), Err(TransportError::Protocol(_))));
        assert_eq!(probe("", "broken").unwrap().kind, crate::types::SftpEntryKind::Symlink);
        // Use a deterministic denial even for privileged test runners.
        let denied = r#"ls() { printf 'ls: %s: Permission denied\n' "$3" >&2; return 2; }"#;
        assert!(matches!(
            probe(denied, "no such file/ENOENT/report"),
            Err(TransportError::PermissionDenied(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn scp_list_size_falls_back_to_ls_without_stat() {
        let home = tempfile::tempdir().unwrap();
        let contents = b"OpenWrt file size\n";
        std::fs::write(home.path().join("non-empty"), contents).unwrap();
        std::fs::write(home.path().join("empty"), b"").unwrap();
        let cmd = build_list_command(".", "utf-8").unwrap();
        let output = std::process::Command::new("/bin/sh")
            .current_dir(home.path())
            .arg("-c")
            .arg(format!("stat() {{ return 127; }}\n{cmd}"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let records = parse_list_records(&String::from_utf8_lossy(&output.stdout), "utf-8");
        assert_eq!(records.len(), 2);
        assert_eq!(
            records.iter().find(|r| r.name == "non-empty").unwrap().size,
            contents.len() as u64,
        );
        assert_eq!(records.iter().find(|r| r.name == "empty").unwrap().size, 0);
    }

    #[cfg(unix)]
    #[test]
    fn scp_stat_size_falls_back_to_ls_without_stat() {
        let home = tempfile::tempdir().unwrap();
        let contents = b"OpenWrt file size\n";
        std::fs::write(home.path().join("non-empty"), contents).unwrap();
        let cmd = build_stat_command("non-empty", "utf-8").unwrap();
        let output = std::process::Command::new("/bin/sh")
            .current_dir(home.path())
            .arg("-c")
            .arg(format!("stat() {{ return 127; }}\n{cmd}"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let record = parse_stat_record(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            output.status.code(),
        )
        .unwrap();
        assert_eq!(record.size, Some(contents.len() as u64));
    }

    #[cfg(unix)]
    #[test]
    fn scp_size_fallback_rejects_non_numeric_ls_size() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("device"), b"").unwrap();
        let prefix = r#"stat() { return 127; }
ls() { printf 'crw-rw-rw- 1 root root 1, 3 Jan 1 00:00 device\n'; }"#;
        for (cmd, expected_size) in [
            (build_list_command(".", "utf-8").unwrap(), "0"),
            (build_stat_command("device", "utf-8").unwrap(), "?"),
        ] {
            let output = std::process::Command::new("/bin/sh")
                .current_dir(home.path())
                .arg("-c")
                .arg(format!("{prefix}\n{cmd}"))
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert_eq!(stdout.split('|').nth(2), Some(expected_size));
            if expected_size == "0" {
                let records = parse_list_records(&stdout, "utf-8");
                assert_eq!(records.len(), 1);
                assert_eq!(records[0].name, "device");
                assert_eq!(records[0].size, 0);
            } else {
                let record = parse_stat_record(
                    &stdout,
                    &String::from_utf8_lossy(&output.stderr),
                    output.status.code(),
                )
                .unwrap();
                assert_eq!(record.size, None);
                assert!(record.path.ends_with("/device"));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn scp_chmod_changes_only_the_quoted_target() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let target = "-report '2026'";
        for file in ["--", target] {
            let path = home.path().join(file);
            std::fs::write(&path, b"fixture").unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let status = std::process::Command::new("/bin/sh")
            .current_dir(home.path())
            .arg("-c")
            .arg(build_chmod_command(target, "0744", "utf-8").unwrap())
            .status()
            .unwrap();
        let mode = |name: &str| home.path().join(name).metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode("--"), 0o600);
        assert_eq!(mode(target), 0o744);
        assert!(status.success());
    }

    #[test]
    fn scp_protocol_control_lines_ack_and_stream_parser_match_official_specs() {
        // Control line build + GB18030 encoding
        let utf8_line = build_file_control_line(0o644, 128, "hello world.txt", "utf-8").unwrap();
        assert_eq!(utf8_line, b"C0644 128 hello world.txt\n");
        let gb_line = build_file_control_line(0o644, 10, "测试.txt", "gb18030").unwrap();
        assert!(gb_line.starts_with(b"C0644 10 "));
        assert!(gb_line.ends_with(b"\n"));
        assert!(build_file_control_line(0o644, 1, "../evil", "utf-8").is_err());

        // parseControlLine preserves spaces & backslashes, rejects `/`, `.`, `..`
        assert_eq!(
            parse_control_line("C0644 42 my\\weird file.txt\n").unwrap(),
            ScpControlLine::File {
                mode: 0o644,
                size: 42,
                name: "my\\weird file.txt".into()
            }
        );
        assert_eq!(parse_control_line("E\n").unwrap(), ScpControlLine::End);
        assert!(matches!(
            parse_control_line("T1700000000 0 1700000000 0").unwrap(),
            ScpControlLine::Time(_)
        ));
        assert!(parse_control_line("C0644 5 sub/file").is_err());
        assert!(parse_control_line("C0644 5 ..").is_err());
        assert!(parse_control_line("C0644 5 .").is_err());

        // consumeAck
        assert_eq!(consume_ack(&[]), ScpAckStatus::Incomplete);
        assert_eq!(consume_ack(&[0x00]), ScpAckStatus::Ok { consumed: 1 });
        assert_eq!(
            consume_ack(b"\x01permission denied\n"),
            ScpAckStatus::Error {
                message: "permission denied".into(),
                consumed: 19
            }
        );
        assert_eq!(consume_ack(b"\x01partial"), ScpAckStatus::Incomplete);
        assert_eq!(
            consume_ack(b"\x02fatal err\n"),
            ScpAckStatus::Fatal {
                message: "fatal err".into(),
                consumed: 11
            }
        );
        assert!(matches!(consume_ack(b"X"), ScpAckStatus::Fatal { .. }));

        // Incremental ScpSourceStreamParser across split chunks
        let mut parser = ScpSourceStreamParser::new("utf-8");
        let mut payload = Vec::new();
        payload.extend_from_slice(b"T1700000000 0 1700000000 0\n");
        payload.extend_from_slice(b"C0644 5 hi.txt\nhello\x00");
        let mut all_events = Vec::new();
        for piece in payload.chunks(4) {
            all_events.extend(parser.feed(piece).unwrap());
        }
        parser.finish().unwrap();
        assert!(matches!(all_events[0], ScpStreamEvent::Time(_)));
        assert_eq!(
            all_events[1],
            ScpStreamEvent::FileStart {
                mode: 0o644,
                size: 5,
                name: "hi.txt".into()
            }
        );
        let combined: Vec<u8> = all_events
            .iter()
            .filter_map(|ev| match ev {
                ScpStreamEvent::FileData(d) => Some(d.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        assert_eq!(combined, b"hello");
        assert!(matches!(
            all_events.last(),
            Some(ScpStreamEvent::FileEnd { name, .. }) if name == "hi.txt"
        ));
    }

    #[test]
    fn scp_shell_commands_and_parsers_match_official_specs() {
        assert_eq!(
            build_scp_sink_command("/tmp/my dir", "utf-8").unwrap(),
            "scp -t -- '/tmp/my dir'"
        );
        assert_eq!(
            build_scp_source_command("/tmp/a'b", "utf-8").unwrap(),
            "scp -f -- '/tmp/a'\\''b'"
        );
        assert_eq!(
            build_mkdir_command("/tmp/x", true, "utf-8").unwrap(),
            "mkdir -p -- '/tmp/x'"
        );
        assert_eq!(
            build_delete_command("/tmp/x", true, "utf-8").unwrap(),
            "rm -rf -- '/tmp/x'"
        );
        assert_eq!(
            build_unlink_command("/tmp/x", "utf-8").unwrap(),
            "rm -f -- '/tmp/x'"
        );
        assert_eq!(
            build_rename_command("/tmp/a", "/tmp/b", "utf-8").unwrap(),
            "mv -- '/tmp/a' '/tmp/b'"
        );
        assert_eq!(
            build_chmod_command("/tmp/x", "0755", "utf-8").unwrap(),
            "chmod -- 0755 '/tmp/x'"
        );
        assert!(build_chmod_command("/tmp/x", "999", "utf-8").is_err());
        assert!(build_chmod_command("/tmp/x", "755; id", "utf-8").is_err());
        assert_eq!(build_home_command(), "printf \"%s\\n\" \"$HOME\"");
        assert!(build_realpath_command("/tmp/x", "utf-8")
            .unwrap()
            .contains("readlink -f"));

        // parseListRecords with base64 basename & GB18030
        let b64_name = base64::engine::general_purpose::STANDARD.encode("my file.log");
        let list_out = format!("f|-rw-r--r--|1024|1700000000|{b64_name}|alice\n");
        let parsed = parse_list_records(&list_out, "utf-8");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "my file.log");
        assert_eq!(parsed[0].size, 1024);
        assert_eq!(parsed[0].modified_ms, 1_700_000_000_000);
        assert_eq!(parsed[0].permissions.as_deref(), Some("rw-r--r--"));
        assert_eq!(parsed[0].owner.as_deref(), Some("alice"));

        // parseStatRecord: ENOENT & unknown size `?`
        assert!(matches!(
            parse_stat_record("", "ENOENT\n", Some(2)),
            Err(TransportError::NotFound(_))
        ));
        let st = parse_stat_record("f|-rwxr-xr-x|?|1700000000|/tmp/a|42\n", "", Some(0)).unwrap();
        assert_eq!(st.size, None);
        assert_eq!(st.mode, 0o755);
        assert_eq!(st.ino.as_deref(), Some("42"));

        assert_eq!(
            normalize_file_protocol(Some("SCP")),
            FileProtocolPreference::Scp
        );
        assert_eq!(
            normalize_file_protocol(Some("sftp")),
            FileProtocolPreference::Sftp
        );
        assert_eq!(
            normalize_file_protocol(Some("unknown")),
            FileProtocolPreference::Auto
        );

        // Fallback ls -la command + parser + ACL longname owner + base64 $HOME decoder
        let ls_cmd = build_list_command_ls("/srv/app", "utf-8").unwrap();
        assert!(ls_cmd.contains("LC_ALL=C ls -la -- '/srv/app'"));
        assert_eq!(
            owner_from_sftp_longname("-rwxr-xr-x+  1 root  wheel  4096 Jan  1 00:00 app.sh")
                .as_deref(),
            Some("root")
        );
        assert_eq!(
            resolve_listing_owner(Some("?"), Some("-rw-r--r--@ 1 alice staff 12 Jan 1 00:00 a"), Some(501))
                .as_deref(),
            Some("alice")
        );
        let ls_out = "total 8\ndrwxr-xr-x+ 2 alice staff 64 Jan 1 00:00 sub dir\nlrwxrwxrwx 1 root root 5 Jan 1 00:00 link -> target\n-rw-r--r-- 1 bob staff 10 Jan 1 00:00 a -> b\n";
        let ls_parsed = parse_ls_la_output(ls_out, "/srv");
        assert_eq!(ls_parsed.len(), 3);
        assert_eq!(ls_parsed[0].name, "sub dir");
        assert_eq!(ls_parsed[0].owner.as_deref(), Some("alice"));
        assert_eq!(ls_parsed[1].name, "link");
        assert_eq!(ls_parsed[2].name, "a -> b");

        let (home_utf8, enc1) = decode_remote_path_bytes(b"/home/alice", "utf-8");
        assert_eq!((home_utf8.as_str(), enc1), ("/home/alice", "utf-8"));
        let (gb_bytes, _, _) = encoding_rs::GB18030.encode("/home/测试");
        let (home_gb, enc2) = decode_remote_path_bytes(&gb_bytes, "utf-8");
        assert_eq!((home_gb.as_str(), enc2), ("/home/测试", "gb18030"));

        // Non-GB legacy encodings (Shift_JIS, Big5, EUC-JP, EUC-KR) round-trip in SCP helpers.
        for (label, enc, name, path) in [
            ("shift_jis", encoding_rs::SHIFT_JIS, "表テスト.txt", "/作業/表テスト.txt"),
            ("big5", encoding_rs::BIG5, "繁體.txt", "/目錄/繁體.txt"),
            ("euc-jp", encoding_rs::EUC_JP, "設定.conf", "/保存/設定.conf"),
            ("euc-kr", encoding_rs::EUC_KR, "문서.txt", "/자료/문서.txt"),
        ] {
            let (raw_name, _, unmappable) = enc.encode(name);
            assert!(!unmappable);
            let b64 = base64::engine::general_purpose::STANDARD.encode(raw_name.as_ref());
            let row = format!("f|-rw-r--r--|10|1700000000|{b64}|user\n");
            let parsed = parse_list_records(&row, label);
            assert_eq!(parsed.len(), 1);
            assert_eq!(parsed[0].name, name, "{label} parse_list_records");

            let (raw_path, _, _) = enc.encode(path);
            let (decoded_path, resolved_label) = decode_remote_path_bytes(raw_path.as_ref(), label);
            assert_eq!((decoded_path.as_str(), resolved_label), (path, label));

            let quoted = shell_quote_path(path, label).unwrap();
            let path_b64 = base64::engine::general_purpose::STANDARD.encode(raw_path.as_ref());
            assert!(quoted.contains(&path_b64), "{label} shell_quote_path base64");

            let line = build_file_control_line(0o644, 10, name, label).unwrap();
            assert!(line.ends_with(&[raw_name.as_ref(), b"\n"].concat()));
        }
    }

    #[test]
    fn archive_create_and_extract_command_builders_match_official_specs() {
        // 9 compound-first archive kinds
        assert_eq!(get_archive_kind("/a/b.tar.gz"), Some(ArchiveKind::TarGz));
        assert_eq!(get_archive_kind("/a/b.tgz"), Some(ArchiveKind::TarGz));
        assert_eq!(get_archive_kind("/a/b.tar.bz2"), Some(ArchiveKind::TarBz2));
        assert_eq!(get_archive_kind("/a/b.tar.xz"), Some(ArchiveKind::TarXz));
        assert_eq!(get_archive_kind("/a/b.tar.zst"), Some(ArchiveKind::TarZst));
        assert_eq!(get_archive_kind("/a/b.tar"), Some(ArchiveKind::Tar));
        assert_eq!(get_archive_kind("/a/b.zip"), Some(ArchiveKind::Zip));
        assert_eq!(get_archive_kind("/a/b.log.gz"), Some(ArchiveKind::Gz));
        assert_eq!(get_archive_kind("/a/b.log.bz2"), Some(ArchiveKind::Bz2));
        assert_eq!(get_archive_kind("/a/b.log.xz"), Some(ArchiveKind::Xz));
        assert_eq!(get_archive_kind(".gz"), None);
        assert_eq!(get_archive_kind(".zip"), None);
        assert!(!is_extractable_archive("README.md"));

        // Create zip with overwrite=false uses umask 077, mktemp stage, zip -q -r -y -nw -MM, and atomic ln --
        let zip_cmd = build_create_archive_command(
            &ArchiveCreateOptions {
                directory: "/srv/app".into(),
                archive_name: "bundle.zip".into(),
                format: ArchiveCreateFormat::Zip,
                overwrite: false,
                paths: vec!["src".into(), "src/main.rs".into(), "README.md".into()],
            },
            "utf-8",
        )
        .unwrap();
        assert!(zip_cmd.contains("set -e"));
        assert!(zip_cmd.contains("umask 077"));
        assert!(zip_cmd.contains("mktemp -d \"./.netcatty-archive.XXXXXXXXXX\""));
        assert!(zip_cmd.contains("zip -q -r -y -nw -MM \"$stage/$name\" -- './src' './README.md'"));
        assert!(!zip_cmd.contains("'./src/main.rs'"));
        assert!(zip_cmd.contains("ln -- \"$stage/$name\" ."));
        assert!(zip_cmd.contains(ARCHIVE_RESULT_EXISTS));
        assert!(zip_cmd.contains(ARCHIVE_RESULT_OK));
        assert_eq!(
            parse_create_archive_result(&format!("noise\n{ARCHIVE_RESULT_EXISTS}\n")).unwrap(),
            ArchiveCreateResult::AlreadyExists
        );
        assert_eq!(
            parse_create_archive_result(ARCHIVE_RESULT_OK).unwrap(),
            ArchiveCreateResult::Created
        );

        // Extract commands across tar variants, zip fallback, and single-file gz
        assert_eq!(
            build_extract_command("/srv/a.tar.zst", None, "utf-8").unwrap(),
            "tar --zstd -xf '/srv/a.tar.zst' -C '/srv'"
        );
        let zip_ex = build_extract_command("/srv/a.zip", None, "utf-8").unwrap();
        assert!(zip_ex.contains("unzip -qo '/srv/a.zip' -d '/srv'"));
        assert!(zip_ex.contains("tar -xf '/srv/a.zip' -C '/srv'"));
        let gz_ex = build_extract_command("/srv/app.log.gz", None, "utf-8").unwrap();
        assert!(gz_ex.contains("gzip -dc -- \"$archive\" > \"$stage\""));
        assert!(gz_ex.contains("out='/srv/app.log'"));

        // Local extract plans (Unix vs Windows)
        assert!(matches!(
            build_local_extract_plan("/tmp/a.zip", None, false).unwrap(),
            LocalExtractPlan::Command { command, fallback: Some((fb, _)), .. }
                if command == "unzip" && fb == "tar"
        ));
        assert!(matches!(
            build_local_extract_plan("C:\\tmp\\a.zip", None, true).unwrap(),
            LocalExtractPlan::Command { command, fallback: None, .. } if command == "tar"
        ));
        assert!(matches!(
            build_local_extract_plan("/tmp/app.log.gz", None, false).unwrap(),
            LocalExtractPlan::BuiltinGunzip { stdout_file, .. } if stdout_file == "/tmp/app.log"
        ));
    }
}
