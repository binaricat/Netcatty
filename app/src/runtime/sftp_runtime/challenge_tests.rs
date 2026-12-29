use super::*;
use crate::chrome::sftp::{
    credentials::Answers,
    state::{ConnectionStatus, SftpAction, SftpModalState, SftpSwitchTarget},
};
use netcatty_transport::types::{
    AuthPrompt, HostKeyDecision, HostKeyPolicy, SshAuthMethod, TransportEvent,
};
use uuid::Uuid;
use SftpPaneSide::{Left, Right};

fn begin(state: &mut SftpWorkspaceState) -> (String, Uuid, CancellationToken) {
    state.apply(SftpAction::OpenLocalTab(Right));
    let tab = state.right.active_tab_mut().unwrap();
    let request = Uuid::new_v4();
    let cancel = CancellationToken::new();
    tab.is_local = false;
    tab.host_id = Some("lab".into());
    tab.fs_key = "host:lab".into();
    tab.connection_status = ConnectionStatus::Connecting;
    tab.connect_request = Some(request);
    tab.connect_cancel = Some(cancel.clone());
    (tab.id.clone(), request, cancel)
}
fn moved(state: &mut SftpWorkspaceState, side: SftpPaneSide, id: &str) {
    state.apply(SftpAction::MoveTabToOtherSide {
        side,
        tab_id: id.to_owned(),
    });
}
async fn forward(state: &mut SftpWorkspaceState, request: Uuid, prompt: AuthPrompt) {
    let (transport, incoming) = async_channel::bounded(1);
    let (outgoing, events) = async_channel::bounded(1);
    transport.try_send(TransportEvent::Prompt(prompt)).unwrap();
    drop(transport);
    forward_connection_challenges(
        incoming,
        outgoing,
        Right,
        "lab".into(),
        Some(request),
        |_| {},
    )
    .await;
    LiveSftpController::apply_runtime_event(state, events.try_recv().unwrap());
}
async fn key(state: &mut SftpWorkspaceState, id: Uuid) -> async_channel::Receiver<HostKeyDecision> {
    let (respond, rx) = async_channel::bounded(1);
    forward(
        state,
        id,
        AuthPrompt::HostKeyVerify {
            hostname: "example.invalid".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: "synthetic".into(),
            disputed: false,
            previous_fingerprint: None,
            respond,
        },
    )
    .await;
    rx
}
async fn answer(
    state: &mut SftpWorkspaceState,
    id: Uuid,
) -> async_channel::Receiver<Option<Vec<String>>> {
    let (respond, rx) = async_channel::bounded(1);
    forward(
        state,
        id,
        AuthPrompt::KeyboardInteractive {
            name: "Synthetic".into(),
            instructions: String::new(),
            prompts: vec![("Code".into(), false)],
            allow_login_password: false,
            totp_suggestion: None,
            respond,
        },
    )
    .await;
    rx
}

#[tokio::test]
async fn moving_pending_prompts_and_closing_a_sibling_only_cancels_its_own_handshake() {
    let mut state = SftpWorkspaceState::default();
    let (id, a, keep) = begin(&mut state);
    let (other, b, stop) = begin(&mut state);
    let first = key(&mut state, a).await;
    let second = key(&mut state, b).await;
    let other_input = answer(&mut state, b).await;
    moved(&mut state, Right, &id);
    let Some(SftpModalState::HostKeyVerification {
        side: Left,
        request,
        ..
    }) = state.visible_modal()
    else {
        panic!("key did not follow tab")
    };
    let request = *request;
    state.apply(SftpAction::CloseTab {
        side: Right,
        tab_id: other,
    });
    assert!(stop.is_cancelled() && !keep.is_cancelled());
    assert!(matches!(second.try_recv(), Ok(HostKeyDecision::Reject)));
    assert!(other_input.try_recv().unwrap().is_none());
    assert!(first.is_empty());
    state.apply(SftpAction::ResolveHostKeyVerification {
        request,
        accept: true,
        save: false,
    });
    assert!(matches!(first.try_recv(), Ok(HostKeyDecision::AcceptOnce)));
    let reply = answer(&mut state, a).await;
    assert!(matches!(
        state.visible_modal(),
        Some(SftpModalState::Credentials { side: Left, .. })
    ));
    moved(&mut state, Left, &id);
    let Some(SftpModalState::Credentials {
        side: Right,
        request,
        ..
    }) = state.visible_modal()
    else {
        panic!("password did not follow tab")
    };
    state.apply(SftpAction::AnswerCredentials {
        request: *request,
        values: Answers(Some(vec!["test".into()])),
    });
    assert_eq!(reply.try_recv().unwrap().unwrap(), ["test"]);
}

#[tokio::test]
async fn disconnect_switch_and_close_reject_owned_and_late_prompts_after_a_move() {
    for action in 0..3 {
        let mut state = SftpWorkspaceState::default();
        let (id, a, cancel) = begin(&mut state);
        let (_, b, keep) = begin(&mut state);
        moved(&mut state, Right, &id);
        let host_key = key(&mut state, a).await;
        let pending = answer(&mut state, a).await;
        let sibling = key(&mut state, b).await;
        state.apply(match action {
            0 => SftpAction::DisconnectTab {
                side: Left,
                tab_id: id,
            },
            1 => SftpAction::SwitchTabTarget {
                side: Left,
                tab_id: id,
                target: SftpSwitchTarget::Local,
            },
            _ => SftpAction::CloseTab {
                side: Left,
                tab_id: id,
            },
        });
        assert!(cancel.is_cancelled() && !keep.is_cancelled());
        assert!(matches!(host_key.try_recv(), Ok(HostKeyDecision::Reject)));
        assert!(pending.try_recv().unwrap().is_none());
        assert!(matches!(
            key(&mut state, a).await.try_recv(),
            Ok(HostKeyDecision::Reject)
        ));
        assert!(answer(&mut state, a).await.try_recv().unwrap().is_none());
        assert!(sibling.is_empty());
        assert!(matches!(
            state.visible_modal(),
            Some(SftpModalState::HostKeyVerification { side: Right, .. })
        ));
    }
}

#[tokio::test]
async fn superseded_connection_cannot_save_a_key_or_answer_a_new_prompt() {
    let mut state = SftpWorkspaceState::default();
    let (_, a, _) = begin(&mut state);
    let key_rx = key(&mut state, a).await;
    let Some(SftpModalState::HostKeyVerification { request, .. }) = state.visible_modal() else {
        panic!()
    };
    let old = *request;
    let b = Uuid::new_v4();
    state.right.active_tab_mut().unwrap().connect_request = Some(b);
    state.apply(SftpAction::ResolveHostKeyVerification {
        request: old,
        accept: true,
        save: true,
    });
    assert!(matches!(key_rx.try_recv(), Ok(HostKeyDecision::Reject)));
    let input = answer(&mut state, b).await;
    let Some(SftpModalState::Credentials { request, .. }) = state.visible_modal() else {
        panic!()
    };
    let stale = *request;
    let c = Uuid::new_v4();
    state.right.active_tab_mut().unwrap().connect_request = Some(c);
    let next = answer(&mut state, c).await;
    state.apply(SftpAction::AnswerCredentials {
        request: stale,
        values: Answers(Some(vec!["discard".into()])),
    });
    assert!(input.try_recv().unwrap().is_none());
    assert!(next.is_empty());
    state.apply(SftpAction::CloseModal);
    assert!(next.try_recv().unwrap().is_none());
}

#[tokio::test]
#[ignore = "requires the disposable local Linux SSH/SFTP test lab"]
async fn moving_a_connecting_tab_keeps_real_sftp_host_key_and_password_challenges() {
    let port = std::env::var("NETCATTY_SSH_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let expected = std::env::var("NETCATTY_LAB_SERVER_FP").unwrap();
    let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
    let mut state = SftpWorkspaceState::default();
    let (id, request, _) = begin(&mut state);
    let controller = Arc::new(LiveSftpController::new(Arc::new(
        InMemoryHostKeyStore::new(),
    )));
    let events = controller.runtime_events();
    let c = controller.clone();
    let connect = tokio::spawn(async move {
        let cfg = SshConnectConfig {
            session_id: "sftp-tab-move".into(),
            hostname: "127.0.0.1".into(),
            port,
            username: "testuser".into(),
            auth_method: SshAuthMethod::Password,
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::Prompt,
            ..Default::default()
        };
        c.connect_ssh_host_preferring(
            Right,
            "host:lab",
            &cfg,
            SftpOpenOptions::default(),
            None,
            true,
            ConnectionLog::default(),
            Some(request),
        )
        .await
    });
    let limit = std::time::Duration::from_secs(10);
    let next_challenge = async |state: &mut SftpWorkspaceState| {
        loop {
            let event = events.recv().await.unwrap();
            let progress = matches!(event, SftpRuntimeEvent::ConnectionProgress { .. });
            if let SftpRuntimeEvent::ConnectionProgress { connection, .. } = &event {
                assert_eq!(*connection, Some(request));
            }
            LiveSftpController::apply_runtime_event(state, event);
            if !progress {
                break;
            }
        }
    };
    moved(&mut state, Right, &id);
    tokio::time::timeout(limit, next_challenge(&mut state)).await.unwrap();
    let Some(SftpModalState::HostKeyVerification {
        side: Left,
        request,
        fingerprint,
        ..
    }) = state.visible_modal()
    else {
        panic!("missing host key")
    };
    assert_eq!(*fingerprint, expected);
    state.apply(SftpAction::ResolveHostKeyVerification {
        request: *request,
        accept: true,
        save: false,
    });
    tokio::time::timeout(limit, next_challenge(&mut state)).await.unwrap();
    moved(&mut state, Left, &id);
    let Some(SftpModalState::Credentials {
        side: Right,
        request,
        ..
    }) = state.visible_modal()
    else {
        panic!("missing password")
    };
    state.apply(SftpAction::AnswerCredentials {
        request: *request,
        values: Answers(Some(vec![password])),
    });
    let home = tokio::time::timeout(limit, connect)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let rows = controller.list_dir("host:lab", &home).await.unwrap();
    assert!(rows.iter().any(|entry| entry.name == "sftp-fixtures"));
    controller.disconnect_session("host:lab").await.unwrap();
}
