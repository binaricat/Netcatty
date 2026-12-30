use super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_transport::AuthPrompt;

#[::core::prelude::v1::test]
fn sftp_authentication_fields_send_entered_answers_and_cancel_the_next_round() {
    let root = std::env::temp_dir().join(format!("netcatty-sftp-auth-ui-{}", uuid::Uuid::new_v4()));
    let (_app, shell, mut ui) = window(&root);
    ui.update(|_, cx| bind_global_keybindings(cx));
    let (tx, rx) = async_channel::bounded(1);
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.active_tab_id = "sftp".into();
            s.sftp_state.request_credentials(
                SftpPaneSide::Right,
                "fixture".into(),
                AuthPrompt::KeyboardInteractive {
                    allow_login_password: true,
                    totp_suggestion: None,
                    name: "Sign in".into(),
                    instructions: "Enter both responses".into(),
                    prompts: vec![
                        ("Account".into(), true),
                        ("Verification code".into(), false),
                    ],
                    respond: tx,
                },
            );
            cx.notify();
        });
        window.render_frame(cx);
    });
    assert!(ui.debug_bounds("sftp-auth-submit").is_some());
    ui.simulate_keystrokes("escape");
    assert!(rx.try_recv().is_err());
    assert!(ui.debug_bounds("sftp-auth-submit").is_some());
    ui.simulate_input("fixture");
    click(&mut ui, "sftp-auth-field-1");
    ui.simulate_input("123456");
    click(&mut ui, "sftp-auth-submit");
    assert_eq!(rx.try_recv().unwrap().unwrap(), vec!["fixture", "123456"]);
    let generator =
        netcatty_domain::totp::ManualTotp::from_input("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap();
    let (tx, rx) = async_channel::bounded(1);
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.request_credentials(
                SftpPaneSide::Right,
                "fixture".into(),
                AuthPrompt::KeyboardInteractive {
                    name: "Second factor".into(),
                    instructions: String::new(),
                    prompts: vec![("Verification code:".into(), false)],
                    allow_login_password: false,
                    totp_suggestion: Some(generator.clone()),
                    respond: tx,
                },
            );
            cx.notify();
        });
        window.render_frame(cx);
    });
    let before = generator.current().unwrap();
    click(&mut ui, "sftp-auth-totp-0");
    click(&mut ui, "sftp-auth-submit");
    let answers = rx.try_recv().unwrap().unwrap();
    assert_eq!(answers.len(), 1);
    assert!([before, generator.current().unwrap()].contains(&answers[0]));
    let (tx, rx) = async_channel::bounded(1);
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.request_credentials(
                SftpPaneSide::Right,
                "fixture".into(),
                AuthPrompt::Passphrase {
                    key_label: "Fixture key".into(),
                    respond: tx,
                },
            );
            cx.notify();
        });
        window.render_frame(cx);
    });
    ui.simulate_keystrokes("escape");
    assert!(rx.try_recv().unwrap().is_none());
    assert!(ui.debug_bounds("sftp-auth-submit").is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn sftp_connection_uses_the_saved_identity_and_jumps_through_the_saved_host() {
    use crate::runtime::vault_runtime::domain_host_to_ui;
    use netcatty_domain::models::{
        Host, HostAuthMethod, HostChainConfig, Identity, IdentityAuthMethod,
    };
    use netcatty_transport::{types::HostKeyPolicy, SshAuthMethod};
    let root = std::env::temp_dir().join(format!("netcatty-sftp-jump-ui-{}", uuid::Uuid::new_v4()));
    let (_app, shell, mut ui) = window(&root);
    let (mut cfg,ctrl)=ui.update(|_,cx| shell.update(cx,|s,_|{
        let identity=Identity{id:"test-login".into(),label:"Fixture login".into(),username:"testuser".into(),
            domain:None,auth_method:IdentityAuthMethod::Key,password:None,key_id:Some("fixture-key".into()),created:0,order:None,extras:Default::default()};
        let keyfile=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../evidence/test-lab/id_ed25519");
        let key:netcatty_domain::models::SshKey=serde_json::from_value(serde_json::json!({
            "id":"fixture-key","label":"Fixture key","type":"ED25519","privateKey":"","filePath":keyfile,"created":0,"source":"reference","category":"key"
        })).unwrap();
        let jump=Host{id:"jump".into(),label:"Jump".into(),hostname:"127.0.0.1".into(),port:Some(22222),
            identity_id:Some(identity.id.clone()),auth_method:Some(HostAuthMethod::Key),..Default::default()};
        let target=Host{id:"inside".into(),label:"Inside".into(),hostname:"127.0.0.1".into(),port:Some(22),
            identity_id:Some(identity.id.clone()),host_chain:Some(HostChainConfig{host_ids:vec![jump.id.clone()],..Default::default()}),..Default::default()};
        let target_ui=domain_host_to_ui(&target);
        s.insert_host_in_group(domain_host_to_ui(&jump),"");
        s.insert_host_in_group(target_ui.clone(),"");
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut payload=vault.payload().clone();payload.hosts.extend([jump,target]);payload.keys.push(key);payload.identities.push(identity);
        vault.replace_payload(payload).unwrap();
        let TerminalLaunchSpec::Ssh(cfg)=s.terminal_launch_for_host("",&target_ui,s.quick_session_password("",&target_ui.id)).unwrap() else{panic!("expected SSH")};
        (cfg,s.sftp_controller.clone())
    }));
    assert_eq!(cfg.username, "testuser");
    assert_eq!(cfg.auth_method, SshAuthMethod::Key);
    assert_eq!(cfg.keys.len(), 1);
    assert_eq!(cfg.jump_chain.len(), 1);
    assert_eq!(cfg.jump_chain[0].port, 22222);
    assert_eq!(cfg.jump_chain[0].username, "testuser");
    cfg.host_key_policy = HostKeyPolicy::AcceptAll;
    cfg.jump_chain[0].host_key_policy = HostKeyPolicy::AcceptAll;
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let path = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            ctrl.connect_ssh_host(
                SftpPaneSide::Right,
                "host:inside",
                &cfg,
                crate::chrome::sftp::SftpEncoding::Utf8,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!ctrl
            .list_dir("host:inside", &path)
            .await
            .unwrap()
            .is_empty());
    });
    let session_id = "split-pane-auth-fixture";
    ui.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.workspace_controller.open_workspace_session(
                "authenticated-workspace", session_id, "inside", "127.0.0.1",
                TerminalLaunchSpec::Ssh(cfg.clone()), None, TerminalConfig::default(), cx,
            );
            let entity = shell.workspace_controller.sessions.get_session(session_id).unwrap();
            entity.update(cx, |s, _| s.host_id = Some("inside".into()));
        })
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let reuse = loop {
        if let Some(pair) = ui.update(|_, cx| {
            let sessions = &shell.read(cx).workspace_controller.sessions;
            let exact = sessions.get_ssh_connection(session_id)?;
            let reused = sessions.reusable_sftp_connection("inside", &cfg, cx)?;
            assert!(Arc::ptr_eq(&exact, &reused));
            let mut different = cfg.clone();
            different.jump_chain.clear();
            assert!(sessions
                .reusable_sftp_connection("inside", &different, cx)
                .is_none());
            let mut changed_keepalive = cfg.clone();
            changed_keepalive.keepalive_interval_secs += 11;
            assert!(sessions.reusable_sftp_connection("inside", &changed_keepalive, cx).is_none());
            let mut changed_algorithm = cfg.clone();
            changed_algorithm.algorithms = Some(netcatty_transport::HostAlgorithmOverrides {
                cipher: Some(vec!["aes128-ctr".into()]), ..Default::default()
            });
            assert!(sessions.reusable_sftp_connection("inside", &changed_algorithm, cx).is_none());
            let mut changed_hop = cfg.clone();
            changed_hop.jump_chain[0].keepalive_count_max += 1;
            assert!(sessions.reusable_sftp_connection("inside", &changed_hop, cx).is_none());
            let mut changed_totp = cfg.clone();
            changed_totp.totp_auto_submit = Some(false);
            assert!(sessions.reusable_sftp_connection("inside", &changed_totp, cx).is_none());
            let mut single = cfg.clone();
            single.single_channel_ssh = true;
            assert!(sessions.reusable_sftp_connection("inside", &single, cx).is_none());
            let mut sudo = cfg.clone();
            sudo.sftp_sudo = true;
            assert!(sessions.reusable_sftp_connection("inside", &sudo, cx).is_some());
            assert!(!exact.can_reuse_for(&sudo, &sessions.host_key_store().records_for_reuse(), netcatty_transport::ssh::pool::ReuseKind::Shell));
            Some(reused)
        }) {
            break pair;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "terminal login timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    rt.block_on(async {
        let path = ctrl
            .attach_ssh_connection(
                "host:split-pane",
                reuse.clone(),
                crate::chrome::sftp::SftpEncoding::Utf8,
            )
            .await
            .unwrap();
        assert!(!ctrl
            .list_dir("host:split-pane", &path)
            .await
            .unwrap()
            .is_empty());
    });
    rt.block_on(async {
        let mut edited = cfg.clone();
        edited.keepalive_interval_secs += 11;
        edited.algorithms = Some(netcatty_transport::HostAlgorithmOverrides {
            cipher: Some(vec!["aes128-ctr".into()]), ..Default::default()
        });
        let path = ctrl.connect_ssh_host(SftpPaneSide::Right,"edited-files",&edited,
            crate::chrome::sftp::SftpEncoding::Utf8).await.unwrap();
        let conn = ctrl.session("edited-files").unwrap().ssh_connection().unwrap();
        assert!(!Arc::ptr_eq(&conn,&reuse));
        assert!(!ctrl.list_dir("edited-files",&path).await.unwrap().is_empty());
    });
    let mut previous = reuse;
    let mut next = cfg;
    for (id, same) in [("split-unchanged",true),("split-keepalive",false),("split-algorithms",false),("split-forwarded",false)] {
        match id {
            "split-keepalive" => next.keepalive_interval_secs += 11,
            "split-algorithms" => next.algorithms = Some(netcatty_transport::HostAlgorithmOverrides {
                cipher: Some(vec!["aes128-ctr".into()]), ..Default::default()
            }),
            "split-forwarded" => next.agent_forwarding = true,
            _ => {}
        }
        ui.update(|_,cx| shell.update(cx,|s,cx| {
            s.workspace_controller.split_focused_pane("authenticated-workspace",id,"inside","127.0.0.1",
                TerminalLaunchSpec::Ssh(next.clone()),netcatty_terminal::SplitDirection::Vertical,None,TerminalConfig::default(),cx).unwrap();
        }));
        let until=std::time::Instant::now()+std::time::Duration::from_secs(8);
        let current=loop {
            ui.run_until_parked();
            if let Some(conn)=ui.update(|_,cx|shell.read(cx).workspace_controller.sessions.get_ssh_connection(id)) {break conn}
            assert!(std::time::Instant::now()<until,"new split did not connect: {id}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(Arc::ptr_eq(&previous,&current),same,"{id}");
        previous=current;
    }
    let mut request = next;
    request.agent_forwarding=false;
    let store=ui.update(|_,cx|shell.read(cx).workspace_controller.sessions.host_key_store());
    let known=store.records_for_reuse();
    use netcatty_transport::ssh::pool::ReuseKind;
    assert!(previous.can_reuse_for(&request,&known,ReuseKind::Channel));
    assert!(!previous.can_reuse_for(&request,&known,ReuseKind::Shell));
    ui.update(|_,cx|shell.update(cx,|s,cx|s.workspace_controller.close_workspace("authenticated-workspace",cx)));
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated SSH lab at loopback port 22222"]
fn saved_proxy_password_reaches_the_authenticated_tunnel_for_sftp() {
    use crate::runtime::vault_runtime::domain_host_to_ui;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use netcatty_domain::models::{Host, HostAuthMethod, ProxyProfile};
    use netcatty_transport::types::HostKeyPolicy;
    use std::io::{BufRead, Write};
    use std::net::{TcpListener, TcpStream};
    let proxy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = proxy.local_addr().unwrap().port();
    let password = uuid::Uuid::new_v4().to_string();
    let expected = STANDARD.encode(format!("fixture-proxy:{password}"));
    let (tx, rx) = std::sync::mpsc::channel();
    let proxy_thread = std::thread::spawn(move || {
        let (mut client, _) = proxy.accept().unwrap();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut reader = std::io::BufReader::new(client.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), "CONNECT 127.0.0.1:22222 HTTP/1.1");
        let mut authenticated = false;
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            if let Some(token) = line.trim_end().strip_prefix("Proxy-Authorization: Basic ") {
                authenticated = token == expected;
            }
        }
        assert!(authenticated, "proxy received incorrect test credentials");
        let mut server = TcpStream::connect(("127.0.0.1", 22222)).unwrap();
        client
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .unwrap();
        tx.send(()).unwrap();
        let mut server_writer = server.try_clone().unwrap();
        let upload = std::thread::spawn(move || {
            let _ = std::io::copy(&mut reader, &mut server_writer);
            let _ = server_writer.shutdown(std::net::Shutdown::Write);
        });
        let _ = std::io::copy(&mut server, &mut client);
        let _ = client.shutdown(std::net::Shutdown::Both);
        upload.join().unwrap();
    });
    let root = std::env::temp_dir().join(format!("netcatty-sftp-proxy-{}", uuid::Uuid::new_v4()));
    let (_app, shell, mut ui) = window(&root);
    let (mut cfg,ctrl)=ui.update(|_,cx| shell.update(cx,|s,_| {
        let host=Host{id:"through-proxy".into(),label:"Through proxy".into(),hostname:"127.0.0.1".into(),port:Some(22222),username:"testuser".into(),auth_method:Some(HostAuthMethod::Key),identity_file_id:Some("test-lab-key".into()),proxy_profile_id:Some("test-proxy".into()),..Default::default()};
        let keyfile=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../evidence/test-lab/id_ed25519");
        let key=serde_json::from_value(serde_json::json!({"id":"test-lab-key","label":"Fixture key","type":"ED25519","privateKey":"","filePath":keyfile,"created":0,"source":"reference","category":"key"})).unwrap();
        let profile:ProxyProfile=serde_json::from_value(serde_json::json!({"id":"test-proxy","label":"Proxy","createdAt":1,"config":{"type":"http","host":"127.0.0.1","port":port,"username":"fixture-proxy","password":password}})).unwrap();
        let entry=domain_host_to_ui(&host);
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut payload=vault.payload().clone();
        payload.hosts.push(host);
        payload.keys.push(key);
        payload.proxy_profiles.push(profile);
        vault.replace_payload(payload).unwrap();
        let mut state=vault.to_ui_subpages();
        state.notes.groups.push("unrelated edit".into());
        vault.sync_from_ui_subpages(&state).unwrap();
        assert!(vault.payload().proxy_profiles[0].config.password.is_none());
        let TerminalLaunchSpec::Ssh(config)=s.terminal_launch_for_host("",&entry,None).unwrap() else { panic!("expected SSH") };
        (config,s.sftp_controller.clone())
    }));
    cfg.host_key_policy = HostKeyPolicy::AcceptAll;
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let cwd = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            ctrl.connect_ssh_host(
                SftpPaneSide::Right,
                "host:proxy",
                &cfg,
                crate::chrome::sftp::SftpEncoding::Utf8,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!ctrl.list_dir("host:proxy", &cwd).await.unwrap().is_empty());
        rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
    });
    drop(ctrl);
    drop(shell);
    drop(ui);
    drop(_app);
    proxy_thread.join().unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
