//! Real loopback peers exercise failure and the native Start over button on the same tab.
use super::ui_test_support::{click, connection_action, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod, HostChainConfig, ProxyConfig};
use netcatty_terminal::SessionStatus as Status;
use russh::{server, Channel, ChannelId, Pty};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone)]
struct Peer {
    reject_login: bool,
    forward: Option<SocketAddr>,
    ready: Arc<AtomicBool>,
}
impl server::Handler for Peer {
    type Error = russh::Error;
    async fn auth_password(&mut self, _: &str, pw: &str) -> Result<server::Auth, Self::Error> {
        Ok(
            if pw == "route-fixture" && (!self.reject_login || self.ready.load(Ordering::SeqCst)) {
                server::Auth::Accept
            } else {
                server::Auth::reject()
            },
        )
    }
    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)?;
        s.data(id, bytes::Bytes::from_static(b"ROUTE_RECOVERED\r\n"))
    }
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let Some(target) = self
            .forward
            .filter(|t| host == "127.0.0.1" && u32::from(t.port()) == port)
        else {
            return Ok(());
        };
        if !self.ready.load(Ordering::SeqCst) {
            // The gateway remains responsive but never answers this particular channel open.
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(8)).await;
                drop(reply);
            });
        } else {
            let Ok(mut socket) = TcpStream::connect(target).await else {
                return Ok(());
            };
            reply.accept().await;
            tokio::spawn(async move {
                let mut channel = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut socket, &mut channel).await;
            });
        }
        Ok(())
    }
}
async fn ssh(peer: Peer) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut cfg = server::Config::default();
    cfg.auth_rejection_time = Duration::ZERO;
    let mut seed = [0; 32];
    seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    cfg.keys
        .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed).into());
    let cfg = Arc::new(cfg);
    let handle = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let cfg = cfg.clone();
            let handler = peer.clone();
            tokio::spawn(async move {
                if let Ok(conn) = server::run_stream(cfg, socket, handler).await {
                    let _ = conn.await;
                }
            });
        }
    });
    (addr, handle)
}
mod catty_forward;

async fn http(
    target: SocketAddr,
    ready: Arc<AtomicBool>,
    failure: Failure,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let allow = ready.load(Ordering::SeqCst);
            tokio::spawn(async move {
                let mut header = Vec::new();
                while header.len() < 4096 && !header.ends_with(b"\r\n\r\n") {
                    let Ok(b) = socket.read_u8().await else {
                        return;
                    };
                    header.push(b);
                }
                assert!(header.starts_with(format!("CONNECT {target} HTTP/1.1\r\n").as_bytes()));
                if failure == Failure::InvalidSuccess {
                    assert!(!String::from_utf8_lossy(&header).contains("Proxy-Authorization:"));
                }
                if !allow {
                    if failure == Failure::SlowProxy {
                        for byte in b"HTTP/1.1 200" {
                            if socket.write_all(&[*byte]).await.is_err() {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(300)).await;
                        }
                    } else {
                        let status = if failure == Failure::InvalidSuccess {
                            "204 No Content"
                        } else {
                            "407 Proxy Authentication Required"
                        };
                        let _ = socket
                            .write_all(
                                format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    }
                    return;
                }
                let mut dest = TcpStream::connect(target).await.unwrap();
                socket
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .await
                    .unwrap();
                let _ = tokio::io::copy_bidirectional(&mut socket, &mut dest).await;
            });
        }
    });
    (addr, handle)
}
async fn socks(
    target: SocketAddr,
    ready: Arc<AtomicBool>,
    failure: Failure,
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let allow = ready.load(Ordering::SeqCst);
            tokio::spawn(async move {
                let mut greeting = [0; 3];
                socket.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                socket.write_all(&[5, 0]).await.unwrap();
                let mut request = [0; 10];
                socket.read_exact(&mut request).await.unwrap();
                assert_eq!(&request[..8], &[5, 1, 0, 1, 127, 0, 0, 1]);
                assert_eq!(&request[8..], &target.port().to_be_bytes());
                if !allow && failure == Failure::SocksPartial {
                    socket.write_all(&[5, 0, 0, 1]).await.unwrap();
                    // Leave the BND.ADDR and BND.PORT missing until the client times out.
                    let mut end = [0; 1];
                    let _ = socket.read(&mut end).await;
                    return;
                }
                let status = if allow { 0 } else { 5 };
                socket
                    .write_all(&[5, status, 0, 1, 0, 0, 0, 0, 0, 0])
                    .await
                    .unwrap();
                if allow {
                    let mut dest = TcpStream::connect(target).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut socket, &mut dest).await;
                }
            });
        }
    });
    (addr, handle)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    ProxyDenied,
    InvalidSuccess,
    SlowProxy,
    SocksPartial,
    SocksRefused,
    Forwarding,
    GatewayAuth,
    TargetProxyForGateway,
    OwnProxyForGateway,
}
fn check_route(failure: Failure) {
    let proxy_and_jump = matches!(
        failure,
        Failure::TargetProxyForGateway | Failure::OwnProxyForGateway
    );
    let jump = proxy_and_jump || matches!(failure, Failure::Forwarding | Failure::GatewayAuth);
    let socks_proxy = matches!(failure, Failure::SocksPartial | Failure::SocksRefused);
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    let ready = Arc::new(AtomicBool::new(false));
    let (target, server) = rt.block_on(ssh(Peer {
        forward: None,
        reject_login: false,
        ready: ready.clone(),
    }));
    let (gateway, service) = if jump {
        rt.block_on(ssh(Peer {
            forward: Some(target),
            reject_login: failure == Failure::GatewayAuth,
            ready: ready.clone(),
        }))
    } else if socks_proxy {
        rt.block_on(socks(target, ready.clone(), failure))
    } else {
        rt.block_on(http(target, ready.clone(), failure))
    };
    let host = |id: &str, label: &str, address: SocketAddr| Host {
        id: id.into(),
        label: label.into(),
        hostname: address.ip().to_string(),
        port: Some(address.port()),
        username: "tester".into(),
        password: Some("route-fixture".into()),
        auth_method: Some(HostAuthMethod::Password),
        ssh_tcp_connect_timeout_seconds: Some(1),
        ..Default::default()
    };
    let mut dest = host("destination", "Database", target);
    let mut hosts = vec![];
    let mut extra_service = None;
    let proxy = |kind: &str, port: u16| {
        serde_json::from_value::<ProxyConfig>(
            serde_json::json!({"type":kind,"host":"127.0.0.1","port":port}),
        )
        .unwrap()
    };
    if jump {
        let mut hop = host("bastion", "Operations gateway", gateway);
        if proxy_and_jump {
            let (address, http_service) =
                rt.block_on(http(gateway, ready.clone(), Failure::ProxyDenied));
            extra_service = Some(http_service);
            if failure == Failure::OwnProxyForGateway {
                // The saved target has a different proxy that cannot accept any requests.
                dest.proxy_config = Some(proxy("http", 0));
                hop.proxy_config = Some(proxy("http", address.port()));
            } else {
                dest.proxy_config = Some(proxy("http", address.port()));
            }
        }
        dest.host_chain = Some(HostChainConfig {
            host_ids: vec![hop.id.clone()],
            ..Default::default()
        });
        hosts.push(hop);
    } else {
        let kind = if socks_proxy { "socks5" } else { "http" };
        let mut config = proxy(kind, gateway.port());
        if failure == Failure::InvalidSuccess {
            config.username = Some("unpaired-proxy-user".into());
        }
        dest.proxy_config = Some(config);
    }
    hosts.push(dest);
    let session = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for host in hosts {
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
            }
            s.handle_vault_action(VaultAction::ActivateHost("destination".into()), w, cx);
            let id = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            s.workspace_controller.sessions.get_session(&id).unwrap()
        })
    });
    let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let wait = |ui: &mut VisualTestContext, status: Status| {
        let start = Instant::now();
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds(add).is_some() {
                click(ui, add);
            }
            if ui.read(|cx| {
                let s = session.read(cx);
                s.status == status
                    && (status != Status::Connected
                        || s.screen_snapshot_text(200).contains("ROUTE_RECOVERED"))
            }) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "route did not reach {status:?}: {:?}",
                ui.read(|cx| session.read(cx).connection_logs.clone())
            );
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    wait(&mut ui, Status::Error);
    let logs = ui.read(|cx| session.read(cx).connection_logs.clone());
    let rows = logs.join("\n");
    assert_eq!(
        logs.iter().filter(|line| line.contains("Error:")).count(),
        1,
        "{rows}"
    );
    assert!(ui.read(|cx| session.read(cx).chain_progress.is_none()));
    assert!(!rows.contains("Error: connection failed:"), "{rows}");
    assert!(!rows.contains("Error: timeout:"), "{rows}");
    match failure {
        Failure::Forwarding => {
            assert!(
                rows.contains("[1/2] Operations gateway - Forwarding..."),
                "{rows}"
            );
            assert!(
                rows.contains(&format!(
                    "Connection timeout from Operations gateway to {target}"
                )),
                "{rows}"
            );
        }
        Failure::GatewayAuth => {
            assert!(rows.contains("[1/2] Operations gateway - ✗"), "{rows}");
            assert!(
                ui.read(|cx| session
                    .read(cx)
                    .last_error
                    .as_deref()
                    .is_some_and(|e| e
                        .contains("Jump host authentication failed for \"Operations gateway\"")))
            );
            assert!(ui.debug_bounds("connection-password-input").is_none());
        }
        Failure::ProxyDenied | Failure::TargetProxyForGateway | Failure::OwnProxyForGateway => {
            assert!(
                rows.contains("HTTP proxy error: HTTP/1.1 407 Proxy Authentication Required"),
                "{rows}"
            )
        }
        Failure::InvalidSuccess => assert!(
            rows.contains("HTTP proxy error: HTTP/1.1 204 No Content"),
            "{rows}"
        ),
        Failure::SocksRefused => {
            assert!(rows.contains("SOCKS5 error: Connection refused"), "{rows}")
        }
        Failure::SlowProxy | Failure::SocksPartial => assert!(
            rows.contains(&format!("Proxy connection timeout to {target}")),
            "{rows}"
        ),
    }
    if jump {
        assert!(!rows.contains("[2/2] Connecting to Database"));
    } else {
        assert!(!rows.contains("TCP connected"), "{rows}");
    }
    ready.store(true, Ordering::SeqCst);
    click(&mut ui, "connection-action-Reconnect");
    wait(&mut ui, Status::Connected);
    ui.read(|cx| {
        let s = session.read(cx);
        assert!(s.last_error.is_none());
        if jump {
            assert!(s
                .connection_logs
                .iter()
                .any(|l| l.contains("[2/2] Database - Connected")));
        }
    });
    app.quit();
    if let Some(extra) = extra_service {
        extra.abort();
    }
    service.abort();
    server.abort();
}
#[::core::prelude::v1::test]
fn proxy_denial_shows_remote_status_and_manual_retry_reaches_the_real_shell() {
    check_route(Failure::ProxyDenied)
}
#[::core::prelude::v1::test]
fn stalled_forward_reports_its_gateway_before_manual_retry_reaches_the_target() {
    check_route(Failure::Forwarding)
}

#[::core::prelude::v1::test]
fn proxy_partial_http_header_respects_one_connect_deadline() {
    check_route(Failure::SlowProxy)
}
#[::core::prelude::v1::test]
fn proxy_204_does_not_start_an_ssh_handshake() {
    check_route(Failure::InvalidSuccess)
}
#[::core::prelude::v1::test]
fn rejected_bastion_password_names_the_hop_and_does_not_prompt_for_target_credentials() {
    check_route(Failure::GatewayAuth)
}

#[::core::prelude::v1::test]
fn socks5_incomplete_bound_address_expires_before_manual_retry() {
    check_route(Failure::SocksPartial)
}
#[::core::prelude::v1::test]
fn socks5_target_refusal_shows_its_reason_before_manual_retry() {
    check_route(Failure::SocksRefused)
}

#[::core::prelude::v1::test]
fn first_gateway_uses_the_saved_targets_proxy_until_it_can_reach_the_gateway() {
    check_route(Failure::TargetProxyForGateway)
}
#[::core::prelude::v1::test]
fn first_gateways_own_proxy_takes_precedence_over_the_targets_proxy() {
    check_route(Failure::OwnProxyForGateway)
}

/// Both authenticated TCP sockets stay open. Only the SSH replies stop.
#[::core::prelude::v1::test]
fn ssh_host_keepalive_override_survives_a_silent_peer_while_global_policy_expires() {
    use netcatty_transport::ssh::{InMemoryHostKeyStore, SshClientConnection};
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    let rt = ui.read(TokioRuntime::handle);
    let (target, server) = rt.block_on(ssh(Peer {
        reject_login: false,
        forward: None,
        ready: Arc::new(AtomicBool::new(true)),
    }));
    let (freeze, frozen) = tokio::sync::watch::channel(false);
    let listener = rt
        .block_on(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let relay = rt.spawn(async move {
        let mut peers = tokio::task::JoinSet::new();
        while let Ok((mut client, _)) = listener.accept().await {
            let mut frozen = frozen.clone();
            peers.spawn(async move {
                let mut upstream = TcpStream::connect(target).await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut client, &mut upstream) => {},
                    _ = frozen.changed() => { std::future::pending::<()>().await; },
                }
            });
        }
    });
    let configs = ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|settings| {
                    settings.terminal_settings.keepalive_interval = 1;
                    settings.terminal_settings.keepalive_count_max = 1;
                })
                .unwrap();
            [false, true].map(|local| {
                let id = format!("keepalive-{local}");
                let host = Host {
                    id: id.clone(),
                    label: id.clone(),
                    hostname: "127.0.0.1".into(),
                    port: Some(port),
                    username: "fixture".into(),
                    password: Some("route-fixture".into()),
                    auth_method: Some(HostAuthMethod::Password),
                    keepalive_override: Some(local),
                    keepalive_interval: Some(0),
                    ..Default::default()
                };
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                s.refresh_named_rows();
                let entry = s.find_host_with_group(&id).unwrap().0;
                let Some(TerminalLaunchSpec::Ssh(mut config)) =
                    s.terminal_launch_for_host("", entry, Some("route-fixture".into()))
                else {
                    panic!("expected SSH")
                };
                config.host_key_policy = netcatty_transport::types::HostKeyPolicy::AcceptNew;
                config
            })
        })
    });
    rt.block_on(async {
        let store = Arc::new(InMemoryHostKeyStore::new());
        let (tx, _rx) = async_channel::unbounded();
        let global = SshClientConnection::connect(&configs[0], store.clone(), tx.clone())
            .await
            .unwrap();
        let local = SshClientConnection::connect(&configs[1], store, tx)
            .await
            .unwrap();
        freeze.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(9), async {
            while !global.is_disconnected() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("global keepalives must detect the silent SSH peer");
        assert!(
            !local.is_disconnected(),
            "the host with a zero interval must remain connected"
        );
    });
    relay.abort();
    server.abort();
    app.quit();
}
