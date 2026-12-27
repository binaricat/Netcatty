//! Native upgrade smoke. Only a fresh child with disposable HOME may enter GPUI.
use crate::runtime::settings_runtime::SettingsRuntime;
use crate::*;
use gpui_kit::test::TestWindowExt;
use std::sync::OnceLock;
use std::{env, fs, io::Write, os::unix::fs::PermissionsExt, process, time::Duration};
static BASE: OnceLock<std::path::PathBuf> = OnceLock::new();
static COMMITTED: OnceLock<std::time::Instant> = OnceLock::new();

#[cfg(feature = "signed-update-probe")]
pub(crate) mod signed;

fn signed_run() -> bool {
    cfg!(feature = "signed-update-probe") && env::var_os("NC_PROBE_SIGNED").is_some()
}

fn interrupted_run() -> bool {
    signed_run() && env::var("NC_PROBE_SIGNED").as_deref() == Ok("interrupt")
}

fn control(w: &mut Window, cx: &mut App, id: &'static str, system: bool) {
    if !system {
        return w.click(id, cx);
    }
    w.render_frame(cx);
    let element = w.find(id);
    assert!(element.visible());
    let p = w.bounds().origin + element.bounds().center();
    println!("AX {} {id} {} {}", process::id(), f32::from(p.x), f32::from(p.y));
}

pub(crate) fn active() -> bool {
    BASE.get().is_some()
}

pub(crate) fn endpoint(url: String) -> String {
    if !active() {
        return url;
    }
    assert_eq!(url, netcatty_domain::release_check::ELECTRON_RELEASE_API);
    let elapsed = COMMITTED.get().expect("HTTP before commit").elapsed();
    println!("HTTP dispatch {} ms after commit", elapsed.as_millis());
    let port: u16 = env::var("PROBE_PORT").unwrap().parse().unwrap();
    format!("http://127.0.0.1:{port}/releases/latest")
}

fn serve(listener: &std::net::TcpListener, state: &std::path::Path, count: &mut usize) {
    use std::io::{BufRead, BufReader, ErrorKind};
    loop {
        let mut socket = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return,
            Err(e) => panic!("{e}"),
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut lines = BufReader::new(&socket).lines().map(Result::unwrap);
        let request = lines.next().unwrap();
        assert_eq!(request, "GET /releases/latest HTTP/1.1");
        let headers: Vec<_> = lines.take_while(|s| !s.is_empty()).collect();
        assert!(headers
            .iter()
            .any(|s| s.eq_ignore_ascii_case("User-Agent: netcatty")));
        assert!(headers
            .iter()
            .any(|s| s.eq_ignore_ascii_case("Accept: application/vnd.github.v3+json")));
        assert!(state.join("healthy").is_dir());
        *count += 1;
        println!("{request} healthy=true count={count}");
        let body = r#"{"tag_name":"v1.0.0","assets":[]}"#;
        let body = if signed_run() { r#"{"tag_name":"v2.0.0"}"# } else { body };
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }
}

pub(crate) fn event(name: &str) -> bool {
    let Some(base) = BASE.get() else {
        return false;
    };
    let healthy = base.join(".netcatty-upgrade/healthy").is_dir();
    if name == "committed" {
        assert!(healthy && !super::pending());
        COMMITTED.set(std::time::Instant::now()).unwrap();
    }
    let mut out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(base.join("events"))
        .unwrap();
    writeln!(out, "{name} {healthy} {}", super::pending()).unwrap();
    true
}

fn run_worker(
    cmd: &mut process::Command,
    listener: &std::net::TcpListener,
    state: &std::path::Path,
    timeout: u64,
    check_group: bool,
) -> (process::ExitStatus, usize) {
    let mut count = 0;
    let mut worker = cmd.spawn().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(timeout);
    let status = loop {
        serve(listener, state, &mut count);
        if let Some(status) = worker.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            worker.kill().unwrap();
            break worker.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    if check_group {
        // Signal zero only checks for remaining members of this fixture's process group.
        assert_eq!(unsafe { libc::kill(-(worker.id() as i32), 0) }, -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
    }
    serve(listener, state, &mut count);
    (status, count)
}

pub(crate) fn run() {
    if let Some(case) = env::args().nth(2) {
        return child(case);
    }
    let system = env::var_os("NC_PROBE_SYSTEM_INPUT").is_some();
    let cases = ["manual", "exit", "success", "open", "crash", "timeout", "commit", "disable"];
    let cases = if signed_run() { assert!(system); &cases[..1] } else if system { &cases[..3] } else { &cases[..] };
    for &case in cases {
        let tmp = tempfile::Builder::new()
            .prefix("nc-window-")
            .tempdir()
            .unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let base = home.join("Library/Application Support");
        let state = base.join(".netcatty-upgrade");
        for name in ["netcatty", "netcatty-gpui"] {
            for prefix in ["", ".netcatty-upgrade/prepared"] {
                let dir = base.join(prefix).join(name);
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join("sentinel"), name).unwrap();
                fs::write(dir.join("latest"), format!("before-swap:{name}")).unwrap();
            }
        }
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut cmd = process::Command::new(env::current_exe().unwrap());
        fs::create_dir(home.join("tmp")).unwrap();
        cmd.env_clear()
            .env(
                "PROBE_PORT",
                listener.local_addr().unwrap().port().to_string(),
            )
            .env("PATH", "/usr/bin:/bin")
            .env("NO_PROXY", "*")
            .current_dir(&home)
            .env("HOME", &home)
            .env("TMPDIR", home.join("tmp"))
            .env("NETCATTY_UI_TEST_PROFILE", base.join("netcatty-gpui"))
            .args(["--upgrade-window-probe", case]);
        use std::os::unix::process::CommandExt;
        if system {
            cmd.env("NC_PROBE_SYSTEM_INPUT", "1");
        }
        if signed_run() {
            cmd.env("NC_PROBE_SIGNED", if interrupted_run() { "interrupt" } else { "1" });
        }
        cmd.process_group(0);
        let interactive = system || matches!(case, "exit" | "manual");
        let timeout = if case == "timeout" { 5 } else { 35 };
        let (status, count) = run_worker(&mut cmd, &listener, &state, timeout, interactive);
        if interactive {
            let disk = SettingsRuntime::open_in_dir(base.join("netcatty-gpui")).unwrap();
            println!(
                "{case}: automatic={} checked={}",
                disk.automatic_updates(),
                disk.last_release_check().is_some()
            );
            assert_eq!(disk.automatic_updates(), case != "manual");
            assert_eq!(disk.last_release_check().is_some(), case != "exit");
        }
        println!("{case}: HTTP requests={count}");
        assert_eq!(count, usize::from(matches!(case, "success" | "manual")) + usize::from(signed_run()));
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        let events = fs::read_to_string(base.join("events")).unwrap();
        println!("{case} {status}: {events:?}");
        let success = matches!(case, "success" | "disable" | "exit" | "manual");
        assert_eq!(
            status.code(),
            match case {
                _ if success => Some(0),
                "crash" => Some(13),
                "timeout" => None,
                _ => Some(1),
            }
        );
        if success {
            if interrupted_run() {
                for name in ["bad-signature", "verified-signature", "interrupted", "corrupt", "intact", "cache-rejected", "quit-click"] {
                    assert_eq!(events.matches(&format!("{name} true false\n")).count(), 1, "{name}");
                }
                assert!(!events.contains("prepare true") && !events.contains("authorize true"));
            } else if signed_run() {
                for name in ["bad-signature", "verified-signature", "corrupt", "intact", "prepare", "authorize"] {
                    assert_eq!(events.matches(&format!("{name} true false\n")).count(), 1, "{name}");
                }
                assert!(!events.contains("quit-click"));
            } else if system || matches!(case, "manual" | "exit") {
                assert!(events.contains("quit-click true false\n"));
            }
            assert!(events.starts_with("restore false true\nopened false true\nusable false true\ncommitted true false\nservices true false\nschedule true false\nforwards true false\nsession true false\nsync true false\n"));
            assert_eq!(
                events.matches("request true false\n").count(),
                usize::from(case == "success")
            );
            assert_eq!(
                events.matches("manual true false\n").count(),
                usize::from(case == "manual") + usize::from(signed_run())
            );
        } else if case == "open" {
            assert_eq!(events, "open-error false true\n");
        } else {
            assert_eq!(
                events,
                "restore false true\nopened false true\nusable false true\n"
            );
            if case == "timeout" {
                assert!(base.join("stalled").exists());
            }
        }
        // Lose the supervisor as well: the next candidate must recover before opening.
        if case == "timeout" {
            assert_eq!(cmd.status().unwrap().code(), Some(1));
            assert!(state.join("failed").is_dir());
        }
        let mut rollback = false;
        upgrade_macos::after_exit(&base, || {
            rollback = true;
            Ok(())
        })
        .unwrap();
        assert_eq!(rollback, !success);
        if !success {
            assert_eq!(cmd.status().unwrap().code(), Some(1));
            assert_eq!(fs::read_to_string(base.join("events")).unwrap(), events);
        } else {
            cmd.arg("reopen");
            if interrupted_run() {
                cmd.env("NC_PROBE_RETRY", "1");
                let (status, count) = run_worker(&mut cmd, &listener, &state, 35, true);
                assert!(status.success());
                assert_eq!(count, 1);
                cmd.env_remove("NC_PROBE_RETRY");
            }
            let (status, count) = run_worker(&mut cmd, &listener, &state, 35, interactive);
            assert_eq!(count, 0);
            assert!(status.success());
            if interrupted_run() {
                let events = fs::read_to_string(base.join("events")).unwrap();
                for name in ["prepare", "authorize"] {
                    assert_eq!(events.matches(&format!("{name} true false\n")).count(), 1);
                }
                assert_eq!(events.matches("reopened true false\n").count(), 2);
                println!("cold retry and final reopen: prepare=1 authorize=1");
            }
            assert!(fs::read_to_string(base.join("events"))
                .unwrap()
                .contains("reopened true false\n"));
            if system || matches!(case, "manual" | "exit") {
                let disk = SettingsRuntime::open_in_dir(base.join("netcatty-gpui")).unwrap();
                assert_eq!(disk.automatic_updates(), case != "manual");
                assert_eq!(disk.last_release_check().is_some(), case != "exit");
            }
            println!("{case}: cold reopen verified");
        }
        for name in ["netcatty", "netcatty-gpui"] {
            let live = base.join(name);
            assert_eq!(
                fs::read_to_string(live.join("latest")).unwrap(),
                format!("before-swap:{name}")
            );
            let candidate = if success {
                live.clone()
            } else {
                assert!(!live.join("candidate-only").exists());
                state.join(format!("failed/{name}.rejected"))
            };
            assert_eq!(
                fs::read_to_string(candidate.join("candidate-only")).unwrap(),
                format!("pending:{name}")
            );
            assert_eq!(
                fs::read_to_string(base.join(name).join("sentinel")).unwrap(),
                if success { "new" } else { name }
            );
        }
    }
}

fn child(case: String) {
    let home = env::current_dir().unwrap();
    assert_eq!(home.join("tmp"), env::temp_dir().canonicalize().unwrap());
    assert!(home
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("nc-window-"));
    let base = home.join("Library/Application Support");
    assert_eq!(dirs::data_dir().unwrap(), base);
    assert_eq!(
        env::var_os("NETCATTY_UI_TEST_PROFILE").unwrap(),
        base.join("netcatty-gpui")
    );
    BASE.set(base.clone()).unwrap();
    super::begin_or_exit(
        || upgrade_macos::recover_before_open().map_err(|reason| format!("{reason:?}")),
        upgrade_macos::is_pending,
        upgrade_failed,
    );
    let reopen = env::args().nth(3).as_deref() == Some("reopen");
    assert_eq!(super::pending(), !reopen);
    for name in ["netcatty", "netcatty-gpui"] {
        let live = base.join(name);
        assert_eq!(
            fs::read_to_string(live.join("latest")).unwrap(),
            format!("before-swap:{name}")
        );
        if reopen {
            assert_eq!(fs::read_to_string(live.join("sentinel")).unwrap(), "new");
        } else {
            fs::write(live.join("sentinel"), "pending").unwrap();
            fs::write(live.join("candidate-only"), format!("pending:{name}")).unwrap();
        }
    }
    let system = env::var_os("NC_PROBE_SYSTEM_INPUT").is_some();
    let retry = reopen && interrupted_run() && env::var_os("NC_PROBE_RETRY").is_some();
    let visible = retry || (!reopen && (system || matches!(case.as_str(), "manual" | "exit")));
    #[cfg(feature = "signed-update-probe")]
    if signed_run() && visible {
        assert!(visible && case == "manual");
        signed::register();
    }
    if visible && !reopen {
        SettingsRuntime::open_in_dir(base.join("netcatty-gpui")).unwrap().update_settings(|cfg| {
            cfg.extras.insert("systemPrefs".into(), serde_json::json!({"globalHotkeyEnabled":false,"showTrayIcon":system,"autoUpdateEnabled":true}));
        }).unwrap();
    }
    netcatty_transport::init_tls_crypto_provider();
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
            UiInputRegistry::init(cx);
            ResizeLayoutGlobal::init(cx);
            bind_global_keybindings(cx);
            chrome::settings::bind_settings_keybindings(cx);
            TokioRuntime::init(cx);
            cx.set_global(assets::MacFallbackFonts::default());
            register_startup_fonts(cx);
            let appearance = init_appearance(cx);
            let result = if case == "open" {
                Err(anyhow::anyhow!("injected open failure"))
            } else {
                open_main_window(appearance, !visible, cx)
            };
            let (main, shell) = result.unwrap_or_else(|_| {
                event("open-error");
                upgrade_failed()
            });
            event("opened");
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(if case == "success" {
                        9000
                    } else {
                        800
                    }))
                    .await;
                main.update(cx, |_, window, cx| {
                    assert!(window.bounds().size.width > px(0.));
                    shell.update(cx, |shell, cx| {
                        event("usable");
                        if reopen {
                            event("reopened");
                            if retry {
                                assert!(base.join(".netcatty-upgrade/healthy").is_dir());
                                COMMITTED.set(std::time::Instant::now()).unwrap();
                                return;
                            }
                            process::exit(0);
                        }
                        match case.as_str() {
                            "crash" => process::exit(13),
                            "timeout" => {
                                fs::write(base.join("stalled"), "").unwrap();
                                loop {
                                    std::thread::park();
                                }
                            }
                            "commit" => fs::set_permissions(
                                base.join(".netcatty-upgrade"),
                                fs::Permissions::from_mode(0o500),
                            )
                            .unwrap(),
                            _ => (),
                        }
                        shell.finish_upgrade(window, cx);
                        for name in ["netcatty", "netcatty-gpui"] {
                            fs::write(base.join(name).join("sentinel"), "new").unwrap();
                        }
                    });
                })
                .unwrap();
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if visible {
                    cx.update(|cx| crate::shell::tray::install(main, shell.clone(), cx));
                    if case == "manual" {
                        let settings = shell.update(cx, |s, cx| s.probe_settings(cx));
                        cx.background_executor()
                            .timer(Duration::from_millis(800))
                            .await;
                        if retry {
                            #[cfg(feature = "signed-update-probe")]
                            signed::cold(settings, cx);
                        } else {
                            settings.update(cx, |_, w, cx| {
                                assert!(w.is_visible());
                                control(w, cx, "sys-auto-update", system);
                            }).unwrap();
                        }
                        cx.background_executor().timer(Duration::from_secs(8)).await;
                        let disk =
                            SettingsRuntime::open_in_dir(base.join("netcatty-gpui")).unwrap();
                        assert!(!disk.automatic_updates());
                        assert_eq!(disk.last_release_check().is_some(), retry);
                        settings
                            .update(cx, |_, w, cx| {
                                assert!(w.is_visible());
                                control(w, cx, "sys-check-update", system);
                            })
                            .unwrap();
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        #[cfg(feature = "signed-update-probe")]
                        if signed_run() {
                            signed::retry(settings, cx).await;
                            if !interrupted_run() || retry { return; }
                        }
                    }
                    if system {
                        if case == "success" {
                            cx.background_executor().timer(Duration::from_secs(9)).await;
                        }
                        println!("AX {} tray", process::id());
                        cx.background_executor().timer(Duration::from_millis(1200)).await;
                        let panel = cx.update(crate::shell::tray::observed_panel);
                        panel.update(cx, |_, w, _| {
                            assert!(w.is_visible());
                            let b = w.bounds();
                            let p = b.origin + point(b.size.width / 2., b.size.height - px(22.));
                            println!("AX {} quit {} {}", process::id(), f32::from(p.x), f32::from(p.y));
                        }).unwrap();
                        return;
                    }
                    let panel = cx.update(crate::shell::tray::probe_panel);
                    cx.background_executor()
                        .timer(Duration::from_millis(800))
                        .await;
                    panel
                        .update(cx, |_, w, cx| {
                            assert!(w.is_visible());
                            let position = point(
                                w.viewport_size().width / 2.,
                                w.viewport_size().height - px(22.),
                            );
                            w.dispatch_event(
                                MouseMoveEvent {
                                    position,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            w.dispatch_event(
                                MouseDownEvent {
                                    position,
                                    button: MouseButton::Left,
                                    click_count: 1,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                            w.dispatch_event(
                                MouseUpEvent {
                                    position,
                                    button: MouseButton::Left,
                                    click_count: 1,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                        })
                        .unwrap();
                    return;
                }
                if case == "disable" {
                    let mut disk = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(
                        base.join("netcatty-gpui"),
                    )
                    .unwrap();
                    disk.update_settings(|cfg| {
                        cfg.extras.insert(
                            "systemPrefs".into(),
                            serde_json::json!({"autoUpdateEnabled":false}),
                        );
                    })
                    .unwrap();
                    event("disabled");
                }
                cx.background_executor().timer(Duration::from_secs(8)).await;
                let disk = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(
                    base.join("netcatty-gpui"),
                )
                .unwrap();
                assert_eq!(disk.last_release_check().is_some(), case != "disable");
                process::exit(0);
            })
            .detach();
        });
}
