use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt as _;
use std::time::{Duration, Instant};

#[::core::prelude::v1::test]
fn global_hotkey_refocuses_main_from_another_window() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut main) = window(profile.path());
    let handle = main.update(|w, _| w.window_handle());
    app.update(|cx| install(handle, shell, cx));
    app.add_empty_window().update(|w, _| w.activate_window());
    main.run_until_parked();
    app.update(|cx| {
        assert_ne!(cx.active_window(), Some(handle));
        toggle_window_visibility(cx);
    });
    main.run_until_parked();
    app.update(|cx| assert_eq!(cx.active_window(), Some(handle)));
}

fn open(app: &mut TestAppContext) -> VisualTestContext {
    let handle = app.update(|cx| {
        toggle(
            Location {
                bounds: Bounds::new(point(px(250.), px(30.)), size(px(360.), px(520.))),
                display: None,
            },
            cx,
        );
        cx.global::<Tray>().panel.unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, app);
    ui.update(|w, cx| w.render_frame(cx));
    ui
}

fn selector(prefix: &str, id: &str) -> &'static str {
    Box::leak(format!("tray-{prefix}-{id}").into_boxed_str())
}

#[::core::prelude::v1::test]
fn tray_lists_live_panes_and_can_focus_or_close_each_one() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut main) = window(profile.path());
    let handle = main.update(|w, _| w.window_handle());
    app.update(|cx| install(handle, shell.clone(), cx));
    let mut tray = open(&mut app);
    assert!(tray.debug_bounds("tray-empty").is_some());
    click(&mut tray, "tray-close");
    let (tab, ids) = main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(
                Some(netcatty_transport::LocalShellInfo {
                    id: "sh".into(),
                    name: "Shell".into(),
                    path: "/bin/sh".into(),
                    args: vec!["-i".into()],
                    is_default: false,
                }),
                cx,
            );
            s.on_split_action(true, cx);
            let tab = s.active_tab_id.clone();
            let ws = s.workspace_controller.get_workspace(&tab).unwrap();
            let ids = ws.read(cx).root.collect_session_ids();
            (tab, ids)
        })
    });
    assert_eq!(ids.len(), 2);
    let timeout = Instant::now() + Duration::from_secs(10);
    loop {
        main.run_until_parked();
        if main.update(|_, cx| {
            ids.iter().all(|id| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session(id)
                    .is_some_and(|s| {
                        s.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
        }) {
            break;
        }
        assert!(Instant::now() < timeout, "both local terminals must start");
        std::thread::sleep(Duration::from_millis(15));
    }
    let group = selector("group", &tab);
    let first = selector("session", &ids[0]);
    let second = selector("session", &ids[1]);
    let mut tray = open(&mut app);
    assert!(tray.debug_bounds(first).is_some() && tray.debug_bounds(second).is_some());
    click(&mut tray, group);
    assert!(tray.debug_bounds(first).is_none() && tray.debug_bounds(second).is_none());
    click(&mut tray, group);
    click(&mut tray, first);
    main.update(|_, cx| {
        assert_eq!(
            shell
                .read(cx)
                .workspace_controller
                .focused_session_id(&tab, cx)
                .as_deref(),
            Some(ids[0].as_str())
        )
    });
    let mut tray = open(&mut app);
    click(&mut tray, selector("end", &ids[1]));
    assert!(tray.debug_bounds(second).is_none() && tray.debug_bounds(first).is_some());
    click(&mut tray, selector("end", &ids[0]));
    assert!(tray.debug_bounds("tray-empty").is_some());
    main.update(|_, cx| {
        let shell = shell.read(cx);
        assert!(shell.tabs.iter().any(|item| item.id == tab));
        let workspace = shell.workspace_controller.get_workspace(&tab).unwrap();
        assert!(workspace.read(cx).root.collect_session_ids().is_empty());
        assert!(ids.iter().all(|id| shell.workspace_controller.sessions.get_session(id).is_none()));
    });

    click(&mut tray, "tray-close");
    let (standalone, session_id) = main.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.start_local_tab(None, cx);
            let tab = shell.active_tab_id.clone();
            let session = shell.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, session)
        })
    });
    let mut tray = open(&mut app);
    click(&mut tray, selector("end", &session_id));
    assert!(tray.debug_bounds("tray-empty").is_some());
    main.update(|_, cx| {
        let shell = shell.read(cx);
        assert!(shell.tabs.iter().any(|item| item.id == tab));
        assert!(!shell.tabs.iter().any(|item| item.id == standalone));
        assert!(shell.workspace_controller.sessions.get_session(&session_id).is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn tray_host_verification_fits_and_each_choice_reaches_only_its_request() {
    use netcatty_transport::types::HostKeyDecision;
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut main) = window(profile.path());
    let main_handle = main.update(|w, _| w.window_handle());
    app.update(|cx| install(main_handle, shell.clone(), cx));
    let mut tray = open(&mut app);
    let cases = [
        ("tray-verify-close", None, HostKeyDecision::Reject),
        ("tray-verify-once", None, HostKeyDecision::AcceptOnce),
        (
            "tray-verify-save",
            Some("SHA256:previous host key".to_owned()),
            HostKeyDecision::AcceptAndSave,
        ),
    ];
    let mut receivers = Vec::new();
    for (_, previous, _) in &cases {
        let (tx, rx) = async_channel::bounded(1);
        main.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.port_auth.state_mut().request_host_key(
                    SftpModalState::HostKeyVerification {
                        request: uuid::Uuid::new_v4(),
                        side: SftpPaneSide::Left,
                        host_id: "fixture".into(),
                        hostname: "isolated-test.invalid".into(),
                        port: 2222,
                        key_type: "ssh-ed25519".into(),
                        fingerprint: "SHA256:abcdefg123456789abcdefg123456789abcdefg1234".into(),
                        previous_fingerprint: previous.clone(),
                        disputed: false,
                        progress_logs: vec![],
                    },
                    tx,
                );
                cx.notify();
            })
        });
        receivers.push(rx);
    }
    for (i, (selector, _, decision)) in cases.iter().enumerate() {
        tray.update(|w, cx| w.render_frame(cx));
        let banner = tray.debug_bounds("tray-verify-host").unwrap();
        let root = tray.debug_bounds("tray-panel-root").unwrap();
        assert!(banner.size.width <= root.size.width && banner.bottom() < root.center().y);
        for id in ["tray-verify-close", "tray-verify-once", "tray-verify-save"] {
            let b = tray.debug_bounds(id).unwrap();
            assert!(
                b.left() >= banner.left()
                    && b.right() <= banner.right()
                    && b.bottom() <= banner.bottom(),
                "{id}: {b:?}, {banner:?}"
            );
        }
        click(&mut tray, selector);
        assert_eq!(receivers[i].try_recv(), Ok(*decision));
        for rx in &receivers[i + 1..] {
            assert!(rx.is_empty());
        }
    }
    tray.update(|w, cx| w.render_frame(cx));
    assert!(tray.debug_bounds("tray-verify-host").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn tray_forward_requests_keep_the_last_intent_per_rule_until_unlock() {
    use crate::chrome::vault::port_forwarding::{ForwardRuleType, PortForwardRuleItem};
    let profile = tempfile::tempdir().unwrap();
    let (_app,shell,mut ui) = window(profile.path());
    ui.update(|_,cx| shell.update(cx,|owner,cx|{
        let rules = &mut owner.vault_subpages.port_forwarding.rules;
        for id in ["first", "second"] {
            rules.push(PortForwardRuleItem {
                id:id.into(), label:id.into(), rule_type:ForwardRuleType::Local, host_label:String::new(),
                host_id:None, bind_addr:"127.0.0.1".into(), local_port:0, created_at:0,
                remote_target:None, active:false, auto_start:false,
            });
        }
        owner.app_locked = true;
        owner.request_tray_forward("first".into(),true,cx);
        owner.request_tray_forward("second".into(),true,cx);
        owner.request_tray_forward("first".into(),false,cx);
        owner.request_tray_forward("absent".into(),true,cx);
        owner.apply_deferred_tray_forwards(cx);
        assert_eq!(owner.pending_tray_forwards, [("second".to_string(),true),("first".to_string(),false)]);
        assert!(!owner.vault_subpages.port_forwarding.live.contains_key("second"));
        owner.app_locked = false;
        owner.apply_deferred_tray_forwards(cx);
        assert!(owner.pending_tray_forwards.is_empty());
        assert!(!owner.vault_subpages.port_forwarding.live.contains_key("first"));
        assert_eq!(owner.vault_subpages.port_forwarding.live["second"].status,netcatty_transport::types::PortForwardStatus::Error);

        // Stale start intent must never toggle an already-active tunnel off (`shell-465`)
        owner.vault_subpages.port_forwarding.live.insert(
            "first".into(),
            netcatty_transport::types::PortForwardRuntimeState {
                rule_id: "first".into(),
                generation: 1,
                status: netcatty_transport::types::PortForwardStatus::Active,
                bound_port: Some(12345),
                active_connections: 0,
                bytes_sent: 0,
                bytes_received: 0,
                error: None,
            },
        );
        owner.request_tray_forward("first".into(), true, cx);
        assert_eq!(
            owner.vault_subpages.port_forwarding.live["first"].status,
            netcatty_transport::types::PortForwardStatus::Active
        );
    }));
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn reopen_after_close_rebinds_the_shell_once_and_relocks_a_fresh_session() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let first = ui.update(|w, _| w.window_handle());
    app.update(|cx| install(first, shell.clone(), cx));
    ui.update(|w, cx| {
        set_close_to_tray(false, cx);
        assert!(should_close_main(w, cx));
        w.remove_window();
    });
    // A retained entity is not a window. An auxiliary window isn't a main either.
    let _aux = app.add_empty_window();
    let mut tray = open(&mut app);
    assert!(tray.debug_bounds("tray-empty").is_some());
    assert!(tray.debug_bounds("tray-open-main").is_some());
    click(&mut tray, "tray-close");
    let mut settings = SettingsRuntime::open_in_dir(profile.path().to_owned()).unwrap();
    settings.set_app_lock_password_with_iterations("test-only-password", 1000).unwrap();
    let vault = VaultRuntime::open_in_dir(profile.path().to_owned(), true).unwrap();
    app.update(|cx| {
        assert!(primary_shell(cx).is_none());
        toggle_window_visibility(cx);
        assert!(reopen::live_main(cx).is_none());
        let second = reopen::ensure_main(cx, |appearance, cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx))
            })
        }).unwrap();
        assert_ne!(second, first);
        let owner = primary_shell(cx).unwrap();
        assert_ne!(owner.entity_id(), shell.entity_id());
        assert!(owner.read(cx).app_locked);
        assert_eq!(cx.global::<MainWindowRegistry>().entries.len(), 1);
        for _ in 0..3 {
            assert_eq!(reopen::ensure_main(cx, |_, _| panic!("duplicate main")), Some(second));
        }
        second.update(cx, |_, w, cx| assert!(!should_close_main(w, cx))).unwrap();
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn reopen_uses_last_focused_shell_and_cancels_pending_fullscreen_hide() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let main = ui.update(|w, _| w.window_handle());
    app.update(|cx| install(main, shell.clone(), cx));
    let peer = app.add_empty_window().update(|w, _| w.window_handle());
    app.update(|cx| {
        register_main_window(peer, shell.downgrade(), ShellWindowRole::SessionPeer, cx);
        assert_eq!(reopen::live_main(cx).unwrap().0, peer);
        focus_main_window(main, cx);
        let pending = cx.spawn(async |_: &mut AsyncApp| std::future::pending::<()>().await);
        cx.global_mut::<Tray>().pending_hide = Some(pending);
        show_main(cx);
        assert!(cx.global::<Tray>().pending_hide.is_none());
        assert_eq!(reopen::live_main(cx).unwrap().0, main);
        main.update(cx, |_, w, _| w.remove_window()).unwrap();
        assert_eq!(reopen::ensure_main(cx, |_, _| panic!("peer is open")), Some(peer));
    });
}

#[::core::prelude::v1::test]
fn silent_external_terminal_stays_in_tray_until_ended() {
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};
    use crate::shell::ui_test_support::offline_window;
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut main) = offline_window(profile.path());
    let handle = main.update(|w, _| w.window_handle());
    app.update(|cx| install(handle, shell.clone(), cx));
    let (active,id) = main.update(|_,cx| shell.update(cx,|s,cx| {
        s.settings_runtime.as_mut().unwrap().set_mcp_silent(true).unwrap();
        let active = s.active_tab_id.clone();
        let vault = s.vault_runtime.as_mut().unwrap();
        vault.upsert_host(Host{
            id:"fixture".into(), label:"Local".into(),
            protocol:Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)), ..Default::default()
        }).unwrap();
        s.ungrouped_hosts=vault.to_ui_host_groups().into_iter().find(|g|g.path.is_empty()).unwrap().hosts;
        let result=s.open_host_for_chat(&serde_json::json!({"hostId":"fixture"}),true,cx);
        assert_eq!(result["silent"],true,"{result}");
        assert_eq!(s.active_tab_id,active);
        assert!(s.presented_terminal_tabs(cx).is_empty());
        assert!(s.ordered_work_tab_ids().is_empty());
        s.persist_session_tabs(cx);
        let saved=s.settings_runtime.as_ref().unwrap().load_session_restore().unwrap();
        assert!(saved.tabs.is_empty() && saved.workspaces.is_empty());
        (active,result["sessionId"].as_str().unwrap().to_owned())
    }));
    main.run_until_parked();
    let mut tray = open(&mut app);
    click(&mut tray,selector("session",&id));
    main.update(|_,cx|{
        let s=shell.read(cx);
        assert_eq!(s.active_tab_id,active);
        assert!(s.terminal_popups.get_by_attach_session(&id).is_some());
    });
    let mut tray=open(&mut app);
    click(&mut tray,selector("end",&id));
    main.update(|_,cx|{
        let s=shell.read(cx);
        assert_eq!(s.active_tab_id,active);
        assert!(s.tabs.is_empty());
        assert!(s.terminal_popups.get_by_attach_session(&id).is_none());
    });
}

#[::core::prelude::v1::test]
fn idle_expiration_preserves_user_pane_without_a_running_server() {
    let profile=tempfile::tempdir().unwrap();
    let (_app,shell,mut main)=crate::shell::ui_test_support::offline_window(profile.path());
    main.update(|_,cx|shell.update(cx,|s,cx|{
        s.start_local_tab(Some(netcatty_transport::LocalShellInfo{
            id:"cat".into(),name:"cat".into(),path:"/bin/cat".into(),args:vec![],is_default:false
        }),cx);
        s.on_split_action(true,cx);
        let tab=s.active_tab_id.clone();
        let ws=s.workspace_controller.get_workspace(&tab).unwrap();
        let ids=ws.read(cx).root.collect_session_ids();
        assert_eq!(ids.len(),2);
        s.track_ai_session(&ids[0],cx);
        let future=Instant::now()+Duration::from_secs(120);
        s.sweep_ai_sessions(future,cx);
        assert_eq!(ws.read(cx).root.collect_session_ids(),ids);
        s.settings_runtime.as_mut().unwrap().set_ai_session_idle_minutes(1).unwrap();
        s.sweep_ai_sessions(future,cx);
        assert_eq!(ws.read(cx).root.collect_session_ids(),vec![ids[1].clone()]);
        assert!(s.tabs.iter().any(|t|t.id==tab));
    }));
}
