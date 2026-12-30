use super::*;
use gpui_kit::TestAppContext;
use netcatty_transport::ai::tool_executors::ExecutorSessionMeta;

#[track_caller]
fn wait(cx: &mut TestAppContext, mut check: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        cx.run_until_parked();
        if cx.update(|app| check(app)) {
            return;
        }
        assert!(Instant::now() < deadline, "terminal job timeout");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn request<'a>(scope: Scope<'a>, session: &'a str, command: &'a str) -> Start<'a> {
    Start {
        scope,
        session,
        generation: 0,
        command,
        mode: AiPermissionMode::Confirm,
        approved: true,
        blocklist: &[],
        cancel: CancellationToken::new(),
    }
}

fn bridge(ssh: bool) {
    let mut config = test_scheduler::TestSchedulerConfig::with_seed(0);
    config.randomize_order = false;
    let scheduler = Arc::new(test_scheduler::TestScheduler::new(config));
    let dispatcher = gpui_kit::TestDispatcher::from_scheduler(scheduler);
    let mut test = TestAppContext::build(dispatcher, None);
    let mut manager = TerminalSessionManager::default();
    let root = tempfile::tempdir().unwrap();
    let local = TerminalLaunchSpec::Local(LocalPtyConfig {
        program: Some("/bin/bash".into()),
        args: vec!["--noprofile".into(), "--norc".into(), "-i".into()],
        cwd: Some(root.path().into()),
        env: vec![
            ("HOME".into(), root.path().display().to_string()),
            ("HISTFILE".into(), "/dev/null".into()),
            #[cfg(target_os = "macos")]
            ("LC_ALL".into(), "en_US.UTF-8".into()),
            ("PS1".into(), "job-test$ ".into()),
        ],
        ..Default::default()
    });
    let primary = if ssh {
        let port = std::env::var("NC_JOB_TEST_PORT").unwrap().parse().unwrap();
        manager
            .host_key_store()
            .save(netcatty_transport::types::KnownHostRecord {
                hostname: "127.0.0.1".into(),
                port,
                key_type: "ssh-ed25519".into(),
                fingerprint_sha256: std::env::var("NC_JOB_TEST_FP").unwrap(),
                public_key_openssh: std::env::var("NC_JOB_TEST_PUB").unwrap(),
            });
        TerminalLaunchSpec::Ssh(SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "lab".into(),
            password: Some(std::env::var("NC_JOB_TEST_PASSWORD").unwrap()),
            auth_method: netcatty_transport::types::SshAuthMethod::Password,
            use_ssh_agent: false,
            ..Default::default()
        })
    } else {
        local.clone()
    };
    test.update(|cx| {
        gpui_kit::init(cx);
        TokioRuntime::init(cx);
        for (id, launch) in [("left", primary), ("right", local)] {
            manager.spawn_session(
                id,
                id,
                "localhost",
                launch,
                None,
                TerminalConfig::default(),
                TerminalRuntimeCallbacks {
                    on_connection_log: Some(Arc::new(|_| {})),
                    ..Default::default()
                },
                cx,
            );
        }
    });
    let context = ExecutorContext {
        workspace_id: Some("workspace".into()),
        sessions: ["left", "right"]
            .map(|id| ExecutorSessionMeta {
                session_id: id.into(),
                connected: true,
                ..Default::default()
            })
            .into(),
        ..Default::default()
    };
    let scope = Scope {
        chat: "chat",
        context: &context,
    };
    let ready = |m: &TerminalSessionManager, cx: &App| {
        m.sessions
            .values()
            .all(|s| s.entity.read(cx).ready_for_context_command())
    };
    wait(&mut test, |cx| ready(&manager, cx));
    let start = |test: &mut TestAppContext, m: &mut TerminalSessionManager, mut req: Start<'_>| {
        req.generation = m.session_generation(req.session).unwrap();
        test.update(|cx| m.start_visible_job(req, cx))
            .map(|v| v["jobId"].as_str().unwrap().to_owned())
    };
    let mut blocked = request(scope, "left", "echo NOT_ALLOWED");
    blocked.approved = false;
    assert!(start(&mut test, &mut manager, blocked).is_err());
    let mut blocked = request(scope, "left", "echo NOT_ALLOWED");
    blocked.mode = AiPermissionMode::Observer;
    assert!(start(&mut test, &mut manager, blocked).is_err());
    let blocked_rules = ["NOT_ALLOWED".to_owned()];
    let mut blocked = request(scope, "left", "echo NOT_ALLOWED");
    blocked.blocklist = &blocked_rules;
    assert!(start(&mut test, &mut manager, blocked).is_err());

    let id = start(
        &mut test,
        &mut manager,
        request(
            scope,
            "left",
            "printf 'READY🌱\\n'; sleep 20; echo UNREACHED",
        ),
    )
    .unwrap();
    let foreign = Scope {
        chat: "other",
        ..scope
    };
    assert!(manager.poll_visible_job(foreign, &id, 0).is_err());
    assert!(manager.stop_visible_job(foreign, &id).is_err());
    let mut other = context.clone();
    other.workspace_id = Some("other".into());
    assert!(manager
        .poll_visible_job(
            Scope {
                chat: "chat",
                context: &other
            },
            &id,
            0
        )
        .is_err());
    assert!(start(&mut test, &mut manager, request(scope, "left", "echo BUSY")).is_err());
    assert!(test
        .update(|cx| manager.run_visible_command("left", "echo BUSY", cx))
        .is_err());
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &id, 0).unwrap()["nextOffset"] == 8
    });
    let snap = manager.poll_visible_job(scope, &id, 0).unwrap();
    assert_eq!(snap["output"], "READY🌱\n");
    assert!(!snap["completed"].as_bool().unwrap());
    let second = start(
        &mut test,
        &mut manager,
        request(scope, "right", "echo OTHER; false"),
    )
    .unwrap();
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &second, 0).unwrap()["completed"] == true
    });
    let result = manager.poll_visible_job(scope, &second, 0).unwrap();
    assert_eq!(result["output"], "OTHER\n");
    assert_eq!(result["exitCode"], 1);
    assert_eq!(result["status"], "failed");
    let (_, right) = manager.poll_with_card(scope, &second, 0).unwrap();
    let (_, left) = manager.poll_with_card(scope, &id, 0).unwrap();
    let (text, expiry) = right.text().unwrap();
    assert_eq!(text, "OTHER\n");
    manager.close_session("right");
    assert!(expiry.is_cancelled());
    assert!(right.text().is_none());
    assert!(manager.poll_visible_job(scope, &second, 0).is_err());
    assert_eq!(left.text().unwrap().0, "READY🌱\n");
    let stop = manager.stop_visible_job(scope, &id).unwrap();
    assert_eq!(stop["status"], "stopping");
    assert_eq!(stop["completed"], false);
    wait(&mut test, |cx| {
        manager.poll_visible_job(scope, &id, 0).unwrap()["completed"] == true && ready(&manager, cx)
    });
    let stopped = manager.stop_visible_job(scope, &id).unwrap();
    assert_eq!(stopped["status"], "cancelled");
    assert_eq!(stopped["exitCode"], 130);
    assert_eq!(stopped, manager.stop_visible_job(scope, &id).unwrap());
    assert!(!stopped["output"].as_str().unwrap().contains("UNREACHED"));
    let rx = test
        .update(|cx| manager.run_visible_command("left", "echo RECOVERED", cx))
        .unwrap();
    wait(&mut test, |_| !rx.is_empty());
    assert_eq!(rx.try_recv().unwrap().unwrap().stdout, "RECOVERED");
    wait(&mut test, |cx| ready(&manager, cx));
    let clean = start(
        &mut test,
        &mut manager,
        request(scope, "left", "printf 'READY🌱\\n'; sleep .3; echo DONE"),
    )
    .unwrap();
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &clean, 0).unwrap()["completed"] == true
    });
    let done = manager.poll_visible_job(scope, &clean, 8).unwrap();
    assert_eq!(done["output"], "DONE\n");
    assert_eq!(done["status"], "completed");
    assert_eq!(done["nextOffset"], 13);
    manager
        .scoped_job(scope, &clean)
        .unwrap()
        .state
        .lock()
        .finished = Some(Instant::now() - RETAIN);
    assert!(manager.poll_visible_job(scope, &clean, 0).is_err());
    assert!(manager.stop_visible_job(scope, &clean).is_err());
    let seen = manager.sessions["left"].adapter.recording.finish_history();
    assert!(seen.contains("sleep 20; echo UNREACHED"));
    assert!(seen.contains("RECOVERED"));
    assert!(!seen.contains("BUSY") && !seen.contains("NOT_ALLOWED") && !seen.contains("_nc="));
    wait(&mut test, |cx| ready(&manager, cx));
    let req = request(scope, "left", "echo ACTIVE; sleep 20");
    let cancel = req.cancel.clone();
    let cancelled = start(&mut test, &mut manager, req).unwrap();
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &cancelled, 0).unwrap()["output"] == "ACTIVE\n"
    });
    cancel.cancel();
    wait(&mut test, |cx| {
        manager.poll_visible_job(scope, &cancelled, 0).unwrap()["status"] == "cancelled"
            && ready(&manager, cx)
    });
    let partial = start(
        &mut test,
        &mut manager,
        request(
            scope,
            "left",
            "printf 'sk-%010d' 0; sleep .4; printf '%020d\\n' 0",
        ),
    )
    .unwrap();
    wait(&mut test, |_| {
        let snapshot = manager.poll_visible_job(scope, &partial, 0).unwrap();
        assert!(!snapshot["output"].as_str().unwrap().contains("0000"));
        snapshot["completed"] == true
    });
    let (masked, card) = manager.poll_with_card(scope, &partial, 0).unwrap();
    assert_eq!(masked["nextOffset"], 34);
    assert_eq!(masked["output"], "[REDACTED]\n");
    let (text, expiry) = card.text().unwrap();
    assert!(card.is_live());
    assert_eq!(text, format!("sk-{}\n", "0".repeat(30)));
    assert!(!expiry.is_cancelled());
    assert_eq!(
        manager.poll_visible_job(scope, &partial, 13).unwrap()["output"],
        "[REDACTED]"
    );
    manager.scoped_job(scope, &partial).unwrap().cancel.cancel();
    assert!(expiry.is_cancelled());
    assert!(!card.is_live());
    assert!(card.text().is_none());

    if !ssh {
        wait(&mut test, |cx| ready(&manager, cx));
        let tail = start(
            &mut test,
            &mut manager,
            request(
                scope,
                "left",
                "yes 0123456789 | head -n 25000; echo RETAINED",
            ),
        )
        .unwrap();
        wait(&mut test, |_| {
            manager.poll_visible_job(scope, &tail, 275000).unwrap()["completed"] == true
        });
        let snapshot = manager.poll_visible_job(scope, &tail, 275000).unwrap();
        assert_eq!(snapshot["output"], "RETAINED\n");
        assert_eq!(snapshot["outputBaseOffset"], 12865);
        assert_eq!(snapshot["outputTruncated"], true);
        assert_eq!(snapshot["nextOffset"], 275009);
        wait(&mut test, |cx| ready(&manager, cx));
        let input = start(
            &mut test,
            &mut manager,
            request(
                scope,
                "left",
                "echo READING; read -r reply; echo \"$reply\"",
            ),
        )
        .unwrap();
        wait(&mut test, |_| {
            manager.poll_visible_job(scope, &input, 0).unwrap()["output"] == "READING\n"
        });
        manager.sessions["left"]
            .adapter
            .send_user_input(Bytes::from_static(b"synthetic-input\r"), false);
        wait(&mut test, |_| {
            manager.poll_visible_job(scope, &input, 0).unwrap()["completed"] == true
        });
        let withheld = manager.poll_visible_job(scope, &input, 0).unwrap();
        assert_eq!(withheld["status"], "failed");
        assert_eq!(withheld["output"], "");
        wait(&mut test, |cx| ready(&manager, cx));
        test.update(|cx| {
            manager.sessions["left"].entity.update(cx, |s, cx| {
                s.send_input(Bytes::from_static(b"echo MY_DRAFT"), cx)
            })
        });
        wait(&mut test, |cx| {
            manager.sessions["left"]
                .entity
                .read(cx)
                .engine
                .current_cursor_line_text()
                .contains("MY_DRAFT")
        });
        assert!(start(
            &mut test,
            &mut manager,
            request(scope, "left", "echo NOT_ALLOWED")
        )
        .is_err());
        test.update(|cx| {
            manager.sessions["left"]
                .entity
                .update(cx, |s, cx| s.send_interrupt(cx))
        });
        wait(&mut test, |cx| ready(&manager, cx));
        let running = start(
            &mut test,
            &mut manager,
            request(scope, "left", "echo HAND; sleep 20"),
        )
        .unwrap();
        wait(&mut test, |_| {
            manager.poll_visible_job(scope, &running, 0).unwrap()["output"] == "HAND\n"
        });
        test.update(|cx| {
            manager.sessions["left"]
                .entity
                .update(cx, |s, cx| s.send_interrupt(cx))
        });
        wait(&mut test, |_| {
            manager.poll_visible_job(scope, &running, 0).unwrap()["status"] == "cancelled"
        });
    }
    wait(&mut test, |cx| ready(&manager, cx));
    let stale = start(
        &mut test,
        &mut manager,
        request(scope, "left", "echo OLD; sleep 20"),
    )
    .unwrap();
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &stale, 0).unwrap()["output"] == "OLD\n"
    });
    let old_generation = manager.session_generation("left").unwrap();
    test.update(|cx| manager.disconnect_session("left", cx));
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &stale, 0).unwrap()["status"] == "failed"
    });
    assert!(test.update(|cx| manager.reconnect_session("left", cx)));
    wait(&mut test, |cx| ready(&manager, cx));
    let mut stale_req = request(scope, "left", "echo NOT_ALLOWED");
    stale_req.generation = old_generation;
    assert!(test
        .update(|cx| manager.start_visible_job(stale_req, cx))
        .is_err());
    let next = start(
        &mut test,
        &mut manager,
        request(scope, "left", "echo NEW; sleep .4; echo SAFE"),
    )
    .unwrap();
    assert!(manager.stop_visible_job(scope, &stale).is_err());
    assert!(manager.poll_visible_job(scope, &stale, 0).is_err());
    wait(&mut test, |_| {
        manager.poll_visible_job(scope, &next, 0).unwrap()["completed"] == true
    });
    assert_eq!(
        manager.poll_visible_job(scope, &next, 0).unwrap()["output"],
        "NEW\nSAFE\n"
    );
    manager.close_all();
    assert!(manager.poll_visible_job(scope, &next, 0).is_err());
    test.run_until_parked();
}

#[test]
fn visible_jobs_local_pty() {
    bridge(false);
}

#[test]
#[ignore = "requires the isolated loopback SSH fixture that rejects exec"]
fn visible_jobs_loopback_ssh() {
    bridge(true);
}
