//! One actual SSH transport, one shell and two independent plugin owners.
//! No command is executed. The loopback server accepts just one connection.
use super::*;
use crate::{
    plugin_host::HostBindings,
    ssh::{bounded_channel::BoundedChannelOpenOptions, InMemoryHostKeyStore},
    types::{HostKeyPolicy, SshAuthMethod},
};
use bytes::Bytes;
use russh::{server, Channel, ChannelId, ChannelMsg};
use tokio::{net::TcpListener, sync::mpsc};

struct Fixture {
    events: mpsc::UnboundedSender<&'static str>,
    shell: Option<ChannelId>,
    first: Option<ChannelId>,
    second: Option<ChannelId>,
}

impl server::Handler for Fixture {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        Ok(if user == "fixture" && password == "fixture" {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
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

    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert!(self.shell.replace(id).is_none());
        session.channel_success(id)
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(self.shell, Some(id));
        session.data(id, Bytes::copy_from_slice(data))?;
        if data == b"after" {
            let other = self.second.take().unwrap();
            session.data(other, Bytes::from_static(b"survived"))?;
            session.exit_status_request(other, 0)?;
            session.eof(other)?;
            session.close(other)?;
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let name = match command {
            b"first" if self.first.is_none() => {
                self.first = Some(id);
                "first"
            }
            b"second" if self.second.is_none() => {
                self.second = Some(id);
                "second"
            }
            _ => return session.channel_failure(id),
        };
        session.channel_success(id)?;
        self.events.send(name).unwrap();
        Ok(())
    }

    async fn channel_close(
        &mut self,
        id: ChannelId,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.first == Some(id) {
            self.events.send("closed first").unwrap();
        }
        Ok(())
    }
}

#[tokio::test]
async fn revoke_one_owner_keeps_shell_and_other_command_on_same_connection() {
    tokio::time::timeout(Duration::from_secs(12), exercise(false))
        .await
        .expect("shared SSH channels stalled");
}

#[tokio::test]
async fn external_revoke_keeps_shell_and_other_command_on_same_connection() {
    tokio::time::timeout(Duration::from_secs(12), exercise(true))
        .await
        .expect("external revocation did not interrupt the command");
}

async fn exercise(external: bool) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (events, mut observed) = mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        drop(listener);
        let config = server::Config {
            // The app treats the default russh banner as a single-channel device.
            // This fixture explicitly implements concurrent shell and exec channels.
            server_id: russh::SshId::Standard("SSH-2.0-NetcattyMultiChannelFixture".into()),
            keys: vec![russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[39; 32]).into()],
            ..Default::default()
        };
        let handler = Fixture {
            events,
            shell: None,
            first: None,
            second: None,
        };
        server::run_stream(Arc::new(config), socket, handler)
            .await
            .unwrap()
            .await
    });
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "fixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        use_ssh_agent: false,
        ..Default::default()
    };
    let keys = Arc::new(InMemoryHostKeyStore::new());
    let (tx, _rx) = async_channel::bounded(16);
    let (connection, shell_lease) = SshClientConnection::connect_or_reuse_leased(
        &cfg,
        keys.clone(),
        &[],
        tx,
        false,
        LeaseKind::Shell,
        "shared-shell",
        None,
    )
    .await
    .unwrap();
    assert!(!connection.is_single_channel());
    let mut shell = connection
        .open_session_channel_bounded(BoundedChannelOpenOptions::shell())
        .await
        .unwrap();
    shell.request_shell(true).await.unwrap();
    assert!(matches!(shell.wait().await, Some(ChannelMsg::Success)));
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = Arc::new(HostBindings::load(a.path(), "external-fixture", CancellationToken::new()));
    if external {
        first.observe_revocations(&tokio::runtime::Handle::current());
    }
    let second = HostBindings::load(b.path(), "second", CancellationToken::new());
    let select = |owner: &HostBindings| {
        owner
            .select(&[("id".into(), format!("127.0.0.1:{port}"))], true)
            .unwrap()[0]
            .2
            .clone()
            .unwrap()
    };
    let token_a = select(&first);
    let token_b = select(&second);
    let args_a = json!({"command":"first","hostBindingToken":token_a, "timeoutMs": 30000});
    let args_b = json!({"command":"second","hostBindingToken":token_b, "timeoutMs": 30000});
    let stop = CancellationToken::new();
    assert_eq!(
        second
            .execute_host(cfg.clone(), keys.clone(), &args_a, &stop)
            .await,
        Err("Host binding revoked")
    );
    eprintln!("shell ready, issuing both commands");
    tokio::join!(
        async {
            assert_eq!(
                first
                    .execute_host(cfg.clone(), keys.clone(), &args_a, &stop)
                    .await,
                Err("Host binding revoked")
            );
        },
        async {
            let result = second
                .execute_host(cfg.clone(), keys.clone(), &args_b, &stop)
                .await
                .unwrap();
            assert_eq!(result["stdout"], "survived");
        },
        async {
            let mut pending = [
                observed.recv().await.unwrap(),
                observed.recv().await.unwrap(),
            ];
            pending.sort();
            assert_eq!(pending, ["first", "second"]);
            eprintln!("both commands held");
            for input in ["before", "after"] {
                if input == "after" {
                    if external {
                        crate::plugin_host::bindings::revoke_in_child(a.path(), &token_a);
                    } else {
                        assert_eq!(first.revoke(&token_a), Ok(true));
                    }
                    assert_eq!(observed.recv().await, Some("closed first"));
                }
                eprintln!("echo {input}");
                shell.data(input.as_bytes()).await.unwrap();
                assert!(
                    matches!(shell.wait().await,Some(ChannelMsg::Data {data}) if data.as_ref()==input.as_bytes())
                );
            }
        }
    );
    assert!(!stop.is_cancelled());
    assert_eq!(second.resolve(&token_b, true).as_deref(), Some("id"));
    assert_eq!(
        first.execute_host(cfg, keys, &args_a, &stop).await,
        Err("Host binding revoked")
    );
    shell.close().await.unwrap();
    drop(shell_lease);
    connection.disconnect().await.unwrap();
    eprintln!("waiting for server disconnect");
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn configured_single_channel_and_cancelled_commands_never_dial() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let ops = MonitorOperations::default();
    for single in [true, false] {
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            username: "fixture".into(),
            single_channel_ssh: single,
            ..Default::default()
        };
        let stop = CancellationToken::new();
        if !single {
            stop.cancel();
        }
        let args = json!({"command":"sample"});
        let result = tokio::select! {
            biased;
            _ = listener.accept() => panic!("unexpected plugin SSH connection"),
            result = ops.execute(cfg, Arc::new(InMemoryHostKeyStore::new()), &args, stop) => result,
        };
        assert_eq!(
            result,
            Err(if single {
                "SSH channel unavailable"
            } else {
                "Cancelled"
            })
        );
    }
}
