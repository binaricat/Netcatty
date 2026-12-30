//! Non-privileged SSH peer for the key export window. Only the three literal
//! commands used by this test may run, with a disposable home and an empty env.
use crate::shell::ssh_startup_tests::recorder_config;
use russh::{
    keys::ssh_key::{LineEnding, PublicKey},
    server, Channel, ChannelId,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

struct Peer {
    home: PathBuf,
    login: PublicKey,
    allowed: Arc<[String; 3]>,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        Ok(if user == "testuser" && key.public_key == &self.login {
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

    async fn exec_request(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let Some(command) = self
            .allowed
            .iter()
            .find(|expected| expected.as_bytes() == data)
        else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        let output = std::process::Command::new("/bin/sh")
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&self.home)
            .args(["-c", command])
            .output()
            .unwrap();
        if !output.stdout.is_empty() {
            session.data(id, output.stdout)?;
        }
        if !output.stderr.is_empty() {
            session.extended_data(id, 1, output.stderr)?;
        }
        session.exit_status_request(id, output.status.code().unwrap_or(1) as u32)?;
        session.eof(id)?;
        session.close(id)
    }
}

pub(super) struct Fixture {
    _runtime: tokio::runtime::Runtime,
    pub(super) port: u16,
    home: PathBuf,
    original: String,
}

impl Fixture {
    pub(super) fn start(root: &Path, public: &str) -> Self {
        let home = root.join("remote-home");
        fs::create_dir_all(home.join(".ssh")).unwrap();
        let client = recorder_config();
        let login = client.keys[0].public_key().clone();
        let original = login.to_openssh().unwrap();
        fs::write(home.join(".ssh/authorized_keys"), &original).unwrap();
        let path = root.join("bootstrap");
        fs::write(
            &path,
            client.keys[0]
                .to_openssh(LineEnding::LF)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        let config = recorder_config();
        fs::write(
            root.join("server.pub"),
            config.keys[0].public_key().to_openssh().unwrap(),
        )
        .unwrap();
        let key = public.trim();
        assert!(!key.contains(['\'', '\n', '\r']));
        let allowed = Arc::new([
            format!(
                r#"umask 077 && DIR="$HOME/"'Export 春' && mkdir -p "$DIR" && AK="$DIR/"'chosen key' && touch "$AK" && chmod 600 "$AK" && if grep -qxF '{key}' "$AK"; then printf 'ALREADY_PRESENT\n%s\n' "$AK"; else printf '%s\n' '{key}' >> "$AK" && chmod 600 "$AK" && printf 'ADDED\n%s\n' "$AK"; fi"#
            ),
            format!(
                r#"sh -c 'printf '\''%s\n'\'' "$3" > "$HOME/$1/$2" && printf '\''custom ran'\'' > "$HOME/export-marker"' netcatty-export 'Export 春' 'owner'\''s choice' '{key}'"#
            ),
            format!(
                r#"sh -c 'printf denied; exit 7' netcatty-export 'Export 春' 'owner'\''s choice' '{key}'"#
            ),
        ]);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let socket = runtime
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        let root = home.clone();
        runtime.spawn(async move {
            while let Ok((stream, _)) = socket.accept().await {
                let peer = Peer {
                    home: root.clone(),
                    login: login.clone(),
                    allowed: allowed.clone(),
                };
                let server = config.clone();
                tokio::spawn(tokio::time::timeout(Duration::from_secs(30), async move {
                    if let Ok(session) = server::run_stream(server, stream, peer).await {
                        let _ = session.await;
                    }
                }));
            }
        });
        Self {
            _runtime: runtime,
            port,
            home,
            original,
        }
    }
    pub(super) fn verify(&self, public: &str) {
        let expected = format!("{}\n", public.trim());
        let folder = self.home.join("Export 春");
        for filename in ["chosen key", "owner's choice"] {
            assert_eq!(fs::read_to_string(folder.join(filename)).unwrap(), expected);
        }
        assert_eq!(
            fs::metadata(folder.join("chosen key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::read(self.home.join("export-marker")).unwrap(),
            b"custom ran"
        );
        assert_eq!(
            fs::read_to_string(self.home.join(".ssh/authorized_keys")).unwrap(),
            self.original
        );
    }
}
