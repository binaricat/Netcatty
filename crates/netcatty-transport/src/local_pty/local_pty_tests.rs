use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    #[test]
    fn reader_spawn_failure_reaps_child_and_releases_writer() {
        use std::{fs, thread, time::{Duration, Instant}};

        // Isolate process-wide FD and thread counts from parallel PTY tests.
        const PROBE: &str = "NETCATTY_PTY_READER_FAILURE_PROBE";
        if std::env::var_os(PROBE).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(PROBE, "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }

        let counts = || (
            fs::read_dir("/proc/self/task").unwrap().count(),
            fs::read_dir("/proc/self/fd").unwrap().count(),
            fs::read_to_string("/proc/thread-self/children").unwrap(),
        );
        let before = counts();
        // Request a stack larger than the userspace address space only for the reader.
        let result = LocalPtyTransport::launch(
            LocalPtyConfig {
                program: Some("/bin/sleep".into()),
                args: vec!["30".into()],
                ..Default::default()
            },
            true,
            thread::Builder::new().stack_size(1 << 60),
        );
        assert!(matches!(result, Err(TransportError::Io(msg)) if msg.contains("PTY reader thread")));
        let deadline = Instant::now() + Duration::from_secs(3);
        while counts() != before && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(counts(), before);
    }

    #[cfg(unix)]
    async fn pty_output(pty: &LocalPtyTransport) -> String {
        let events = pty.events();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut bytes = Vec::new();
            loop {
                match events.recv().await.unwrap() {
                    TransportEvent::Output(chunk) => bytes.extend_from_slice(&chunk),
                    TransportEvent::Exited(status) => {
                        assert_eq!(status.code(), Some(0));
                        break;
                    }
                    _ => {}
                }
            }
            String::from_utf8(bytes).unwrap()
        })
        .await
        .expect("child PTY exited after reporting its environment")
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_pty_helpers_preserve_their_requested_terminal_environment() {
        let pty = LocalPtyTransport::spawn(LocalPtyConfig {
            program: Some("/bin/sh".into()),
            args: vec!["-c".into(), "printenv TERM; printenv COLORTERM".into()],
            term: "xterm".into(),
            env: vec![("COLORTERM".into(), "caller-color".into())],
            ..Default::default()
        }).unwrap();
        assert_eq!(pty_output(&pty).await.lines().collect::<Vec<_>>(), ["xterm", "caller-color"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_cwd_uses_accessible_directories_and_falls_back_to_the_application_home() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let tmp = tempfile::tempdir().unwrap();
        let child_home = tmp.path().join("child-home");
        std::fs::create_dir(&child_home).unwrap();
        let valid = tmp.path().join("valid");
        std::fs::create_dir(&valid).unwrap();
        let linked = tmp.path().join("link");
        symlink(&valid, &linked).unwrap();
        let regular = tmp.path().join("file");
        std::fs::write(&regular, "").unwrap();

        let launch = |cwd: Option<std::path::PathBuf>| {
            LocalPtyTransport::spawn_local_session(LocalPtyConfig {
                program: Some("/bin/sh".into()),
                args: vec![
                    "-c".into(),
                    "pwd -P; printenv HOME; printenv NETCATTY_EXPLICIT_ENV; printenv TERM; printenv COLORTERM; tty".into(),
                ],
                cwd,
                env: vec![
                    ("HOME".into(), child_home.display().to_string()),
                    ("NETCATTY_EXPLICIT_ENV".into(), "retained".into()),
                    ("TERM".into(), "requested-type".into()),
                    ("COLORTERM".into(), "requested-color".into()),
                ],
                ..Default::default()
            })
        };
        let app_home = dirs::home_dir().unwrap();
        let mut cases = vec![
            (None, app_home.clone()),
            (Some(valid.clone()), valid.clone()),
            (Some(linked), valid),
            (Some(regular), app_home.clone()),
            (Some(tmp.path().join("missing")), app_home.clone()),
        ];
        let denied = tmp.path().join("unsearchable");
        let inside = denied.join("child");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
        // A traversable parent permits stat on the denied directory itself. Propagate the
        // chdir error; only a path we cannot stat is treated as an invalid directory.
        if std::fs::metadata(&inside).is_err() {
            assert!(launch(Some(denied.clone())).is_err());
            cases.push((Some(inside), app_home));
        }
        for (cwd, expected) in cases {
            let pty = launch(cwd).unwrap();
            let output = pty_output(&pty).await;
            let lines: Vec<_> = output.lines().collect();
            assert_eq!(
                std::path::Path::new(lines[0]),
                expected.canonicalize().unwrap()
            );
            assert_eq!(std::path::Path::new(lines[1]), child_home);
            assert_eq!(lines[2], "retained");
            assert_eq!(&lines[3..5], ["xterm-256color", "truecolor"]);
            assert!(lines[5].starts_with("/dev/"), "{output}");
        }
        std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    static TEMP_DIR_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn temp_dir_size_and_clear_roundtrip() {
        let _guard = TEMP_DIR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(tmp.path().join("a.bin"), vec![1u8; 4096]).unwrap();
        std::fs::write(nested.join("b.bin"), vec![2u8; 2048]).unwrap();

        assert_eq!(dir_size_bytes(tmp.path()).unwrap(), 6144);
        let freed = clear_dir_contents(tmp.path()).unwrap();
        assert_eq!(freed, 6144);
        assert!(tmp.path().exists());
        assert_eq!(dir_size_bytes(tmp.path()).unwrap(), 0);
        assert!(netcatty_temp_dir().ends_with("temp") || std::env::var("NETCATTY_TEMP_DIR").is_ok());
    }

    #[test]
    fn temp_dir_safety_preserves_markers_rejects_symlinks_and_never_follows_external_links() {
        let tmp = tempfile::tempdir().unwrap();
        let managed = tmp.path().join("managed-temp");
        std::fs::create_dir_all(&managed).unwrap();
        let outside = tmp.path().join("outside-secret.txt");
        std::fs::write(&outside, vec![9u8; 8192]).unwrap();

        let id = assert_safe_temp_dir(&managed, None).unwrap();
        assert_eq!(assert_safe_temp_dir(&managed, Some(id)).unwrap(), id);
        assert!(assert_safe_temp_dir(
            &managed,
            Some(TempDirIdentity {
                dev: id.dev.wrapping_add(1),
                ino: id.ino.wrapping_add(1),
            })
        )
        .is_err());

        std::fs::write(managed.join(MANAGED_TEMP_MARKER), b"1").unwrap();
        std::fs::write(managed.join(TOOL_OUTPUT_SIGNING_KEY_FILE), b"key").unwrap();
        std::fs::write(managed.join("user.tmp"), vec![1u8; 512]).unwrap();
        #[cfg(unix)]
        {
            let link_to_managed = tmp.path().join("symlinked-temp");
            std::os::unix::fs::symlink(&managed, &link_to_managed).unwrap();
            assert!(assert_safe_temp_dir(&link_to_managed, None).is_err());

            std::os::unix::fs::symlink(&outside, managed.join("ext-link")).unwrap();
        }

        let info = get_temp_dir_info_for(&managed, tmp.path(), true);
        // Must skip marker & signing key, and must NOT count outside 8192-byte target
        assert!(info.total_size < 4096);
        assert!(info.file_count >= 1);

        let cleared = clear_dir_contents_detailed(&managed).unwrap();
        assert!(cleared.deleted_count >= 1);
        assert!(managed.join(MANAGED_TEMP_MARKER).exists());
        assert!(managed.join(TOOL_OUTPUT_SIGNING_KEY_FILE).exists());
        assert!(outside.exists());
        assert!(!managed.join("user.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn shell_catalog_deduplicates_aliases_and_disambiguates_two_installations(){
        let root=tempfile::tempdir().unwrap();
        let a=root.path().join("one/bash");let b=root.path().join("two/bash");let c=root.path().join("extra/fish");
        for file in [&a,&b,&c]{std::fs::create_dir_all(file.parent().unwrap()).unwrap();std::fs::write(file,"").unwrap();}
        let alias=root.path().join("alias");std::os::unix::fs::symlink(&a,&alias).unwrap();
        let listed=format!("# ignored\n{}\n{}\n{}\n",a.display(),b.display(),alias.display());
        let shells=discover_unix_shells(&listed,c.to_str());
        assert_eq!(shells.len(),3);
        assert_eq!(shells[0].id,"fish");assert!(shells[0].is_default);
        assert_ne!(shells[1].id,shells[2].id);
        assert_eq!(shells[1].args,["-l"]);assert!(shells[1].name.contains("one/bash"));
    }

    #[cfg(unix)]
    #[test]
    #[ignore="compares the local machine with a catalog emitted by the original application"]
    fn shell_catalog_matches_original_machine(){
        let path=std::env::var_os("NETCATTY_ORIGINAL_SHELL_CATALOG").expect("original shell catalog");
        let original:Vec<serde_json::Value>=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let native=discover_local_shells();
        assert_eq!(native.len(),original.len());
        for (ours,theirs) in native.iter().zip(original){
            assert_eq!(ours.id,theirs["id"]);assert_eq!(ours.name,theirs["name"]);
            assert_eq!(ours.path,theirs["command"]);assert_eq!(serde_json::json!(ours.args),theirs["args"]);
            assert_eq!(ours.is_default,theirs["isDefault"].as_bool().unwrap_or(false));
        }
    }
    #[test]
    fn shell_discovery_finds_at_least_one_shell() {
        let shells = discover_local_shells();
        assert!(!shells.is_empty());
        assert!(shells.iter().any(|s| s.is_default));
    }

    #[test]
    fn wsl_command_defaults_to_linux_home() {
        let cfg = LocalPtyConfig {
            program: Some("wsl.exe".into()),
            args: vec!["-d".into(), "Ubuntu".into()],
            ..Default::default()
        };
        let (prog, args) = resolve_shell_program(&cfg);
        assert_eq!(prog, "wsl.exe");
        assert_eq!(args.windows(2).any(|w| w == ["--cd", "~"]), cfg!(windows));
        for (input, expected) in [
            ("-d Ubuntu --exec zsh -l","-d Ubuntu --cd ~ --exec zsh -l"),
            ("--user root echo --cd","--user root --cd ~ echo --cd"),
            ("-e zsh -l","--cd ~ -e zsh -l"),
            ("--distribution-id {distro-id}", "--distribution-id {distro-id} --cd ~"),
            ("--shell-type login zsh","--shell-type login --cd ~ zsh"),
            ("--cd=/tmp -e zsh","--cd=/tmp -e zsh"),
            ("--cd /tmp -- zsh","--cd /tmp -- zsh"),
            ("~ -d Ubuntu -- zsh","~ -d Ubuntu -- zsh"),
            ("{01234567-89ab-cdef-0123-456789abcdef} -- zsh","{01234567-89ab-cdef-0123-456789abcdef} --cd ~ -- zsh"),
            ("{01234567-89ab-cdef-0123-456789abcdef} ~","{01234567-89ab-cdef-0123-456789abcdef} ~"),
        ] {
            let args: Vec<String> = input.split_whitespace().map(str::to_string).collect();
            assert_eq!(wsl_launch_args("C:/Windows/System32/wsl.exe", &args, false, true), expected.split_whitespace().collect::<Vec<_>>());
            assert_eq!(wsl_launch_args("wsl.exe", &args, true, true), args);
            assert_eq!(wsl_launch_args("notwsl.exe", &args, false, true), args);
            assert_eq!(wsl_launch_args("/usr/bin/wsl", &args, false, false), args);
        }
    }

    #[test]
    fn sanitize_probed_cwd_rejects_lsof_annotations() {
        assert_eq!(
            sanitize_probed_cwd("/Users/test/project"),
            Some("/Users/test/project".into())
        );
        assert_eq!(sanitize_probed_cwd("/tmp/foo (deleted)"), None);
        assert_eq!(sanitize_probed_cwd("can't identify protocol"), None);
        assert_eq!(parse_lsof_cwd("p42\nfcwd\ntDIR\nn/tmp/工作区  \n").as_deref(), Some("/tmp/工作区  "));
        assert_eq!(parse_lsof_cwd("p42\nfcwd\ntunknown\nn/tmp\n"), None);
        assert_eq!(parse_lsof_cwd("fcwd\ntDIR\nn/proc/42/cwd (readlink: Permission denied)\n"), None);
        assert_eq!(parse_lsof_cwd("f3\ntREG\nn/x\nfcwd\ntVDIR\nn/tmp/release (old)\n").as_deref(), Some("/tmp/release (old)"));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[tokio::test]
    async fn local_cwd_keeps_spaces_from_a_live_child_and_rejects_a_closed_child() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap().join("工作区  ");
        std::fs::create_dir(&folder).unwrap();
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "read line"])
            .current_dir(&folder)
            .stdin(std::process::Stdio::piped())
            .spawn().unwrap();
        let pid = child.id();
        let observed = probe_local_cwd(pid).await;
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(observed.as_deref(), folder.to_str());
        assert!(probe_local_cwd(pid).await.is_none());
        assert!(probe_local_cwd(0).await.is_none());
    }

    #[test]
    fn mosh_and_et_command_builders() {
        let (mbin, margs) = build_mosh_command(&MoshConfig {
            ssh:None,
            session_id: "s1".into(),
            hostname: "example.com".into(),
            port: 2222,
            username: "alice".into(),
            mosh_binary: None,
            mosh_server_path: Some("/usr/local/bin/mosh-server".into()),
            ssh_identity_file: Some("/home/a/my key".into()),
            extra_args: vec![],
            cols: 80,
            rows: 24,
        });
        assert_eq!(mbin, "mosh");
        assert!(margs.iter().any(|a| a.contains("ssh -p 2222")));
        assert!(margs.iter().any(|a| a.contains("StrictHostKeyChecking=ask")));
        assert!(margs.contains(&"--server=/usr/local/bin/mosh-server".to_string()));
        assert_eq!(margs.last().map(String::as_str), Some("alice@example.com"));

        let (ebin, eargs) = build_et_command(&EtConfig {
            jump_et_port:None,
            ssh:None,
            session_id: "s2".into(),
            hostname: "example.com".into(),
            et_port: 2022,
            ssh_port: Some(2222),
            username: "bob".into(),
            et_binary: None,
            extra_args: vec![],
            cols: 80,
            rows: 24,
        });
        assert_eq!(ebin, "et");
        assert!(eargs.contains(&"Port=2222".to_string()));
        assert!(eargs.contains(&"StrictHostKeyChecking=accept-new".to_string()));
        assert_eq!(eargs.last().map(String::as_str), Some("bob@example.com:2022"));
    }

    #[tokio::test]
    async fn local_pty_exec_one_shot_with_options_supports_stdin_limit_and_timeout() {
        let transport = LocalPtyTransport::spawn(LocalPtyConfig {
            session_id: "exec-opts-test".into(),
            #[cfg(not(windows))]
            program: Some("/bin/sh".into()),
            #[cfg(windows)]
            program: Some("cmd.exe".into()),
            ..Default::default()
        })
        .expect("spawn local pty");

        #[cfg(windows)]
        {
            let probe = transport.exec_one_shot(r#"
                $ErrorActionPreference = 'Stop'
                Add-Type -Name Probe -Namespace Win32 -MemberDefinition '[DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();'
                [Console]::Write([Win32.Probe]::GetConsoleWindow().ToInt64())
            "#).await.unwrap();
            assert_eq!(probe.stdout, "0");
        }

        let out = transport
            .exec_one_shot_with_options(
                #[cfg(not(windows))]
                "cat",
                #[cfg(windows)]
                "[Console]::Write([Console]::In.ReadToEnd())",
                crate::types::ExecOneShotOptions {
                    stdin: Some(b"piped-local-stdin".to_vec()),
                    ..Default::default()
                },
            )
            .await
            .expect("stdin exec must succeed");
        assert_eq!(out.stdout, "piped-local-stdin");
        assert_eq!(out.exit_code, 0);

        let limit_err = transport
            .exec_one_shot_with_options(
                #[cfg(not(windows))]
                "printf '0123456789abcdef0123456789abcdef'",
                #[cfg(windows)]
                "[Console]::Write('0123456789abcdef0123456789abcdef')",
                crate::types::ExecOneShotOptions {
                    max_output_bytes: Some(8),
                    ..Default::default()
                },
            )
            .await
            .expect_err("must reject output limit");
        assert!(limit_err.to_string().contains("SSH_EXEC_OUTPUT_LIMIT"));

        let timeout_err = transport
            .exec_one_shot_with_options(
                #[cfg(not(windows))]
                "sleep 5",
                #[cfg(windows)]
                "Start-Sleep -Seconds 5",
                crate::types::ExecOneShotOptions {
                    run_timeout_ms: Some(40),
                    ..Default::default()
                },
            )
            .await
            .expect_err("must time out");
        assert!(timeout_err.to_string().contains("SSH_EXEC_RUN_TIMEOUT"));

        let _ = transport.close().await;
    }

    #[test]
    fn custom_temp_dir_preference_validation_and_persistence() {
        let _lock = TEMP_DIR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        struct StateReset;
        impl Drop for StateReset {
            fn drop(&mut self) {
                let mut state = TEMP_DIR_STATE.lock();
                *state = TempDirPreferenceState::default();
            }
        }
        let _reset = StateReset;

        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let user_data = base.join("profile");
        let chosen = base.join("custom-root");
        std::fs::create_dir_all(&chosen).unwrap();

        assert_eq!(configure_temp_dir_preference(&user_data).unwrap(), None);

        // Relative paths and NUL bytes must be rejected
        assert!(set_custom_temp_dir(Path::new("relative/dir")).is_err());
        assert!(set_custom_temp_dir(Path::new("/abs/with\0nul")).is_err());

        // Non-empty directory named Netcatty without .netcatty-managed-temp must be rejected
        let unmanaged = base.join("unmanaged-parent").join("Netcatty");
        std::fs::create_dir_all(&unmanaged).unwrap();
        std::fs::write(unmanaged.join("foreign.txt"), b"keep me").unwrap();
        assert!(validate_temp_root(&unmanaged).is_err());
        assert!(unmanaged.join("foreign.txt").exists());

        #[cfg(unix)]
        {
            let link_parent = base.join("symlinked-parent");
            std::os::unix::fs::symlink(&chosen, &link_parent).unwrap();
            assert!(validate_temp_root(&link_parent).is_err());
        }

        // Valid selection creates <chosen>/Netcatty + .netcatty-managed-temp + persists pref JSON
        let configured = set_custom_temp_dir(&chosen).unwrap();
        assert_eq!(configured, chosen.join("Netcatty"));
        assert!(configured.join(MANAGED_TEMP_MARKER).is_file());
        assert_eq!(custom_temp_dir().as_ref(), Some(&configured));
        if std::env::var_os("NETCATTY_TEMP_DIR").is_none() {
            assert_eq!(netcatty_temp_dir(), configured);
            assert!(get_temp_dir_info().is_custom);
        }

        // Clearing preserves active-workspace directory belonging to current live PID
        let live_ws = configured.join(format!(
            "1_1_active-workspace-{}-0123456789abcdef0123456789abcdef-sess",
            std::process::id()
        ));
        let stale_file = configured.join("stale.tmp");
        std::fs::create_dir_all(&live_ws).unwrap();
        std::fs::write(&stale_file, b"stale").unwrap();
        let cleared = clear_dir_contents_detailed(&configured).unwrap();
        assert_eq!(cleared.deleted_count, 1);
        assert!(live_ws.exists());
        assert!(!stale_file.exists());

        // Reloading preference from disk restores custom temp dir
        {
            let mut state = TEMP_DIR_STATE.lock();
            *state = TempDirPreferenceState::default();
        }
        assert_eq!(
            configure_temp_dir_preference(&user_data).unwrap(),
            Some(configured.clone())
        );

        // Reset clears custom temp dir and persists null
        let default_path = reset_custom_temp_dir().unwrap();
        assert_eq!(custom_temp_dir(), None);
        assert_eq!(default_path, default_netcatty_temp_dir());
        assert_eq!(configure_temp_dir_preference(&user_data).unwrap(), None);
    }

    #[test]
    fn resolve_locale_defaults_falls_back_to_utf8_only_when_empty_or_posix() {
        assert!(resolve_locale_defaults(|_| None, &[]).is_some());
        assert!(resolve_locale_defaults(|_| Some("C".into()), &[]).is_some());
        assert!(resolve_locale_defaults(|_| Some("POSIX".into()), &[]).is_some());
        assert!(resolve_locale_defaults(
            |k| (k == "LANG").then(|| "ja_JP.UTF-8".into()),
            &[]
        )
        .is_none());
        assert!(resolve_locale_defaults(
            |k| (k == "LANG").then(|| "de_DE.ISO-8859-1".into()),
            &[]
        )
        .is_none());
        assert!(resolve_locale_defaults(
            |_| Some("C".into()),
            &[("LC_CTYPE".into(), "C.UTF-8".into())]
        )
        .is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_session_strips_appimage_vars_preserves_explicit_term_and_applies_utf8_locale() {
        let pty = LocalPtyTransport::spawn_local_session(LocalPtyConfig {
            program: Some("/bin/sh".into()),
            args: vec![
                "-c".into(),
                "printf 'TERM=%s\\nLANG=%s\\nARGV0=%s\\nAPPIMAGE=%s\\n' \"$TERM\" \"$LANG\" \"${ARGV0:-UNSET}\" \"${APPIMAGE:-UNSET}\"".into(),
            ],
            term: "screen-256color".into(),
            env: vec![
                ("LANG".into(), "C".into()),
                ("LC_ALL".into(), "C".into()),
                ("LC_CTYPE".into(), "C".into()),
            ],
            ..Default::default()
        })
        .unwrap();
        let output = pty_output(&pty).await;
        assert!(output.contains("TERM=screen-256color"), "output: {output}");
        assert!(output.contains("LANG=en_US.UTF-8"), "output: {output}");
        assert!(output.contains("ARGV0=UNSET"), "output: {output}");
        assert!(output.contains("APPIMAGE=UNSET"), "output: {output}");
    }

    #[cfg(unix)]
    #[test]
    fn clear_dir_contents_detailed_rejects_symlink_target_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("keep.txt"), b"important").unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(clear_dir_contents_detailed(&link).is_err());
        assert!(real.join("keep.txt").exists());
    }
}
