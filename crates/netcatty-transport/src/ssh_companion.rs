//! Mosh and ET multiplex interactive traffic on their native PTY. Background
//! requests use a companion SSH connection to the same host, never the shell
//! which launched the client (`TERM-02`).
//!
//! Prefers an authenticated Russh `SshClientConnection` (supporting vault
//! passwords, in-memory PEM keys, jump hosts, proxies, and `stdin` piping for
//! `sudo -S`) serialized through a per-session FIFO mutex, keeping system
//! `ssh` as fallback only when no Russh config/connection is available.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::ssh::{HostKeyStore, InMemoryHostKeyStore, SshClientConnection};
use crate::{ExecOneShotOptions, ExecOutput, SshConnectConfig, TransportError};

pub struct RemoteShellCompanion {
    pub hostname: String,
    pub username: String,
    pub port: u16,
    pub identity_file: Option<String>,
    pub custom_client_args: bool,
    pub cancel: CancellationToken,
    ssh_config: Option<SshConnectConfig>,
    host_key_store: Option<Arc<dyn HostKeyStore>>,
    connection: Arc<tokio::sync::Mutex<Option<Arc<SshClientConnection>>>>,
    exec_queue: Arc<tokio::sync::Mutex<()>>,
}

impl RemoteShellCompanion {
    /// Construct a companion backed by an already-authenticated Russh connection
    /// (with optional `SshConnectConfig` for lazy reconnect if the connection drops).
    pub fn from_connection(
        connection: Arc<SshClientConnection>,
        ssh_config: Option<SshConnectConfig>,
        host_key_store: Option<Arc<dyn HostKeyStore>>,
        cancel: CancellationToken,
    ) -> Self {
        let hostname = ssh_config
            .as_ref()
            .map(|c| c.hostname.clone())
            .unwrap_or_default();
        let username = ssh_config
            .as_ref()
            .map(|c| c.username.clone())
            .unwrap_or_default();
        let port = ssh_config.as_ref().map(|c| c.port).unwrap_or(22);
        Self {
            hostname,
            username,
            port,
            identity_file: None,
            custom_client_args: false,
            cancel,
            ssh_config,
            host_key_store,
            connection: Arc::new(tokio::sync::Mutex::new(Some(connection))),
            exec_queue: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// Construct a companion that lazily dials a Russh `SshClientConnection`
    /// from `MoshConfig.ssh` / `EtConfig.ssh`, preserving vault passwords,
    /// in-memory PEM keys, jump hosts, and proxies.
    pub fn from_ssh_config(
        ssh_config: SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        cancel: CancellationToken,
    ) -> Self {
        let hostname = ssh_config.hostname.clone();
        let username = ssh_config.username.clone();
        let port = ssh_config.port;
        Self {
            hostname,
            username,
            port,
            identity_file: None,
            custom_client_args: false,
            cancel,
            ssh_config: Some(ssh_config),
            host_key_store: Some(host_key_store),
            connection: Arc::new(tokio::sync::Mutex::new(None)),
            exec_queue: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// Execute a command on the companion SSH channel with default options.
    pub async fn exec(&self, command: &str) -> Result<ExecOutput, TransportError> {
        self.exec_with_options(command, ExecOneShotOptions::default())
            .await
    }

    /// Execute a command on the companion SSH channel with full options (`stdin`,
    /// timeout, byte limit, cancellation), serialized per-session in FIFO order.
    pub async fn exec_with_options(
        &self,
        command: &str,
        mut options: ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let _fifo_guard = self.exec_queue.lock().await;
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }

        if let Some(conn) = self.ensure_russh_connection().await? {
            if options.cancel.is_none() {
                options.cancel = Some(self.cancel.clone());
            }
            return conn.exec_one_shot_with_options(command, options).await;
        }

        self.exec_with_system_ssh(Command::new("ssh"), command, options)
            .await
    }

    async fn ensure_russh_connection(
        &self,
    ) -> Result<Option<Arc<SshClientConnection>>, TransportError> {
        let mut guard = self.connection.lock().await;
        if let Some(conn) = guard.as_ref() {
            return Ok(Some(Arc::clone(conn)));
        }
        let Some(ref cfg) = self.ssh_config else {
            return Ok(None);
        };
        let store = self
            .host_key_store
            .clone()
            .unwrap_or_else(|| Arc::new(InMemoryHostKeyStore::new()));
        let (tx, _rx) = async_channel::bounded(32);
        let conn = Arc::new(SshClientConnection::connect(cfg, store, tx).await?);
        *guard = Some(Arc::clone(&conn));
        Ok(Some(conn))
    }

    async fn exec_with_system_ssh(
        &self,
        mut ssh: Command,
        command: &str,
        options: ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        if self.custom_client_args {
            return Err(TransportError::Unsupported("Background SSH requires the same destination as the interactive client. Custom client arguments cannot be resolved.".into()));
        }
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        ssh.args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ClearAllForwardings=yes",
            "-p",
        ])
        .arg(self.port.to_string());
        if !self.username.is_empty() {
            ssh.arg("-l").arg(&self.username);
        }
        if let Some(file) = &self.identity_file {
            ssh.arg("-i").arg(file);
        }
        let has_stdin = options.stdin.is_some();
        let mut child = ssh
            .arg("--")
            .arg(&self.hostname)
            .arg(command)
            .stdin(if has_stdin {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        if let (Some(mut child_stdin), Some(input)) = (child.stdin.take(), options.stdin) {
            tokio::spawn(async move {
                let _ = child_stdin.write_all(&input).await;
                let _ = child_stdin.shutdown().await;
            });
        }
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let max_bytes = options.max_output_bytes.unwrap_or(4 * 1024 * 1024);
        let timeout = options
            .run_timeout_ms
            .map(Duration::from_millis)
            .unwrap_or(Duration::from_secs(30));
        let collect = async {
            let (stdout, stderr, status) = tokio::try_join!(
                read_output(stdout, max_bytes),
                read_output(stderr, max_bytes),
                async { child.wait().await.map_err(TransportError::from) }
            )?;
            let exit_code = status.code().unwrap_or(-1);
            if exit_code == 255 {
                return Err(TransportError::Connect(stderr.trim().into()));
            }
            Ok(ExecOutput {
                stdout,
                stderr,
                exit_code,
            })
        };
        tokio::select! {
            _ = self.cancel.cancelled() => Err(TransportError::Cancelled),
            result = tokio::time::timeout(timeout, collect) => result.map_err(|_| TransportError::Timeout("Background SSH request".into()))?,
        }
    }
}

async fn read_output(
    stream: impl AsyncRead + Unpin,
    limit: usize,
) -> Result<String, TransportError> {
    let mut data = Vec::new();
    stream.take(limit as u64 + 1).read_to_end(&mut data).await?;
    if data.len() > limit {
        return Err(TransportError::Protocol(format!(
            "Background SSH response exceeds {limit} bytes"
        )));
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HostKeyPolicy, SshAuthMethod, SshKeyMaterial};

    #[tokio::test]
    async fn russh_companion_supports_password_in_memory_key_stdin_and_fifo_ordering() {
        use russh::keys::ssh_key::{self, LineEnding, PrivateKey, private::Ed25519Keypair};
        use russh::server::{Auth, ChannelOpenHandle, Msg, PublicKeyOffer, Server as _, Session, VerifiedPublicKey};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let client_key: PrivateKey = Ed25519Keypair::from_seed(&[71u8; 32]).into();
        let client_pub = client_key.public_key().clone();
        let client_pem = client_key.to_openssh(LineEnding::LF).unwrap().to_string();

        #[derive(Clone)]
        struct CompanionServer {
            allowed_pub: ssh_key::PublicKey,
            in_flight: Arc<AtomicUsize>,
            max_in_flight: Arc<AtomicUsize>,
        }

        struct CompanionHandler {
            allowed_pub: ssh_key::PublicKey,
            in_flight: Arc<AtomicUsize>,
            max_in_flight: Arc<AtomicUsize>,
            pending_stdin_channel: Option<russh::ChannelId>,
            stdin_buf: Vec<u8>,
        }

        impl russh::server::Server for CompanionServer {
            type Handler = CompanionHandler;
            fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
                CompanionHandler {
                    allowed_pub: self.allowed_pub.clone(),
                    in_flight: Arc::clone(&self.in_flight),
                    max_in_flight: Arc::clone(&self.max_in_flight),
                    pending_stdin_channel: None,
                    stdin_buf: Vec::new(),
                }
            }
        }

        impl russh::server::Handler for CompanionHandler {
            type Error = russh::Error;

            async fn auth_password(&mut self, _: &str, pw: &str) -> Result<Auth, Self::Error> {
                if pw == "vault-pw-123" {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }

            async fn auth_publickey_offered(
                &mut self,
                _: &str,
                offer: PublicKeyOffer<'_>,
            ) -> Result<Auth, Self::Error> {
                if offer.public_key.key_data() == self.allowed_pub.key_data() {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }

            async fn auth_publickey(
                &mut self,
                _: &str,
                key: VerifiedPublicKey<'_>,
            ) -> Result<Auth, Self::Error> {
                if key.public_key.key_data() == self.allowed_pub.key_data() {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }

            async fn channel_open_session(
                &mut self,
                _channel: russh::Channel<Msg>,
                reply: ChannelOpenHandle,
                _session: &mut Session,
            ) -> Result<(), Self::Error> {
                reply.accept().await;
                Ok(())
            }

            async fn exec_request(
                &mut self,
                channel: russh::ChannelId,
                data: &[u8],
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                let cmd = String::from_utf8_lossy(data).to_string();
                session.channel_success(channel)?;
                let cur = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                self.max_in_flight.fetch_max(cur, Ordering::SeqCst);
                if cmd == "cat-stdin" {
                    self.pending_stdin_channel = Some(channel);
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
                self.in_flight.fetch_sub(1, Ordering::SeqCst);
                let out = format!("ok:{cmd}");
                session.data(channel, bytes::Bytes::from(out))?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
                Ok(())
            }

            async fn data(
                &mut self,
                channel: russh::ChannelId,
                data: &[u8],
                _session: &mut Session,
            ) -> Result<(), Self::Error> {
                if self.pending_stdin_channel == Some(channel) {
                    self.stdin_buf.extend_from_slice(data);
                }
                Ok(())
            }

            async fn channel_eof(
                &mut self,
                channel: russh::ChannelId,
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                if self.pending_stdin_channel == Some(channel) {
                    self.pending_stdin_channel = None;
                    self.in_flight.fetch_sub(1, Ordering::SeqCst);
                    let echoed = format!("stdin={}", String::from_utf8_lossy(&self.stdin_buf));
                    self.stdin_buf.clear();
                    session.data(channel, bytes::Bytes::from(echoed))?;
                    session.exit_status_request(channel, 0)?;
                    session.eof(channel)?;
                    session.close(channel)?;
                }
                Ok(())
            }
        }

        let host_key: PrivateKey = Ed25519Keypair::from_seed(&[72u8; 32]).into();
        let mut srv_cfg = russh::server::Config::default();
        srv_cfg.keys.push(host_key);
        let srv_cfg = Arc::new(srv_cfg);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let max_c = Arc::clone(&max_in_flight);
        let srv_task = tokio::spawn(async move {
            let mut srv = CompanionServer {
                allowed_pub: client_pub,
                in_flight,
                max_in_flight: max_c,
            };
            let _ = srv.run_on_socket(srv_cfg, &listener).await;
        });

        // 1. Vault password auth + FIFO serialization + stdin piping
        let pw_cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "alice".into(),
            auth_method: SshAuthMethod::Password,
            password: Some("vault-pw-123".into()),
            host_key_policy: HostKeyPolicy::AcceptAll,
            connect_timeout_secs: 10,
            ..Default::default()
        };
        let companion_pw = RemoteShellCompanion::from_ssh_config(
            pw_cfg,
            Arc::new(InMemoryHostKeyStore::new()),
            CancellationToken::new(),
        );
        let (r1, r2) = tokio::join!(companion_pw.exec("first"), companion_pw.exec("second"));
        assert_eq!(r1.unwrap().stdout, "ok:first");
        assert_eq!(r2.unwrap().stdout, "ok:second");
        assert_eq!(
            max_in_flight.load(Ordering::SeqCst),
            1,
            "companion exec calls must serialize in FIFO order"
        );

        let stdin_out = companion_pw
            .exec_with_options(
                "cat-stdin",
                ExecOneShotOptions {
                    stdin: Some("sudo-secret\n".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(stdin_out.stdout, "stdin=sudo-secret\n");

        // 2. In-memory PEM key auth
        let key_cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "alice".into(),
            auth_method: SshAuthMethod::Key,
            use_ssh_agent: false,
            keys: vec![SshKeyMaterial {
                key_id: None,
                label: "in-memory-ed25519".into(),
                private_key_pem: Some(client_pem),
                private_key_path: None,
                certificate_openssh: None,
                passphrase: None,
            }],
            host_key_policy: HostKeyPolicy::AcceptAll,
            connect_timeout_secs: 10,
            ..Default::default()
        };
        let companion_key = RemoteShellCompanion::from_ssh_config(
            key_cfg,
            Arc::new(InMemoryHostKeyStore::new()),
            CancellationToken::new(),
        );
        let key_out = companion_key.exec("whoami").await.unwrap();
        assert_eq!(key_out.stdout, "ok:whoami");

        srv_task.abort();
    }

    #[tokio::test]
    #[ignore = "requires the project's isolated SSH server and its pinned public host key"]
    async fn companion_reads_the_verified_remote_host_and_propagates_remote_errors() {
        let config =
            std::env::var_os("NETCATTY_TEST_COMPANION_SSH_CONFIG").expect("isolated SSH config");
        let target = RemoteShellCompanion {
            hostname: "127.0.0.1".into(),
            username: "testuser".into(),
            port: 22222,
            identity_file: None,
            custom_client_args: false,
            cancel: CancellationToken::new(),
            ssh_config: None,
            host_key_store: None,
            connection: Arc::new(tokio::sync::Mutex::new(None)),
            exec_queue: Arc::new(tokio::sync::Mutex::new(())),
        };
        let client = || {
            let mut cmd = Command::new("ssh");
            cmd.arg("-F").arg(&config);
            cmd
        };
        let output = target
            .exec_with_system_ssh(
                client(),
                "id -un; printf local-test-error >&2; exit 17",
                ExecOneShotOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(output.stdout.trim(), "testuser");
        assert_eq!(output.stderr.trim(), "local-test-error");
        assert_eq!(output.exit_code, 17);
    }
}
