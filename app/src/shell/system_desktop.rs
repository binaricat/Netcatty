//! Owner of external desktop hand-offs and their window-lifetime SSH forwards.
mod jms;
use super::remote_desktop_launch::DesktopEndpoint;
#[cfg(windows)]
mod windows_credentials;
use super::*;
use netcatty_domain::models::RdpConfig;
use netcatty_transport::remote_desktop::DesktopRoute;
use std::{
    ffi::OsStr,
    io::{self, Write},
    path::Path,
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

type Opener = Arc<dyn Fn(&OsStr) -> io::Result<()> + Send + Sync>;
pub(super) struct SystemDesktopClients {
    closing: CancellationToken,
    opener: Opener,
    temp_dir: PathBuf,
}
impl Default for SystemDesktopClients {
    fn default() -> Self {
        Self {
            closing: CancellationToken::new(),
            opener: Arc::new(|value| open::that(value)),
            temp_dir: netcatty_transport::local_pty::netcatty_temp_dir(),
        }
    }
}
impl Drop for SystemDesktopClients {
    fn drop(&mut self) {
        self.closing.cancel();
    }
}

fn rdp_settings(endpoint: &DesktopEndpoint, config: &RdpConfig) -> String {
    use netcatty_domain::remote_desktop::{generate_rdp_file_content, GenerateRdpFileSpec};
    generate_rdp_file_content(&GenerateRdpFileSpec {
        hostname: endpoint.host.clone(),
        port: Some(endpoint.port),
        username: Some(endpoint.username.clone()),
        domain: endpoint.domain.clone(),
        width: config.width,
        height: config.height,
        color_depth: config.color_depth,
        resolution_mode: config.resolution_mode,
        clipboard_sync: config.clipboard_sync,
        audio_enabled: config.audio_enabled,
        security_mode: config.security_mode,
        ignore_cert_errors: config.ignore_cert_errors,
        load_balance_info: config.load_balance_info.clone(),
        alternate_shell: config.alternate_shell.clone(),
        shell_working_dir: config.shell_working_dir.clone(),
        remote_application_mode: config.remote_application_mode,
        remote_application_program: config.remote_application_program.clone(),
        remote_application_cmdline: config.remote_application_cmdline.clone(),
        remote_application_name: config.remote_application_name.clone(),
        remote_application_file: config.remote_application_file.clone(),
        remote_application_icon: config.remote_application_icon.clone(),
        remote_application_expand_cmdline: config.remote_application_expand_cmdline,
        remote_application_expand_working_dir: config.remote_application_expand_working_dir,
        disable_remote_app_caps_check: config.disable_remote_app_caps_check,
    })
}

fn system_client_password(kind: WorkTabKind, password: Option<String>) -> Option<String> {
    password.filter(|value| {
        kind == WorkTabKind::Rdp
            && !value.is_empty()
            && !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(value))
    })
}

fn launch(
    endpoint: &DesktopEndpoint,
    rdp: Option<&RdpConfig>,
    label: &str,
    temp_dir: &Path,
    opener: &Opener,
    _stop: CancellationToken,
) -> anyhow::Result<()> {
    let host = endpoint.host.trim();
    anyhow::ensure!(
        !host.is_empty()
            && !host
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '?' | '#' | '@' | '\\')),
        "Invalid remote desktop address"
    );
    if let Some(cfg) = rdp {
        std::fs::create_dir_all(temp_dir)?;
        let slug: String = label
            .chars()
            .take(64)
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut file = tempfile::Builder::new()
            .prefix(&format!("{slug}-"))
            .suffix(".rdp")
            .tempfile_in(temp_dir)?;
        let settings = rdp_settings(endpoint, cfg);
        #[cfg(windows)]
        if let Some(credential) = endpoint.password.as_deref().and_then(|password| {
            windows_credentials::Credential::create(
                host,
                endpoint.port,
                &endpoint.username,
                endpoint.domain.as_deref(),
                password,
            )
        }) {
            use std::io::{Seek, SeekFrom};
            file.write_all(
                settings
                    .replace("prompt for credentials:i:1", "prompt for credentials:i:0")
                    .as_bytes(),
            )?;
            file.flush()?;
            let binary = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .map(|dir| dir.join("System32").join("mstsc.exe"))
                .unwrap_or_else(|| "mstsc.exe".into());
            if let Ok(mut child) = tokio::process::Command::new(binary)
                .arg(file.path())
                .spawn()
            {
                tokio::spawn(async move {
                    tokio::select! {_=child.wait()=>{},_=_stop.cancelled()=>{}}
                    drop(credential);
                });
                file.keep()?;
                return Ok(());
            }
            drop(credential);
            file.as_file_mut().set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
        }
        file.write_all(settings.as_bytes())?;
        file.flush()?;
        opener(file.path().as_os_str())?;
        file.keep()?;
    } else {
        let mut url = url::Url::parse("vnc://localhost")?;
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.into()
        };
        url.set_host(Some(&host))?;
        url.set_port(Some(endpoint.port))
            .map_err(|_| anyhow::anyhow!("Invalid VNC port"))?;
        // Electron uses encodeURIComponent on the username before constructing vnc://.
        let mut encoded = String::new();
        for byte in endpoint.username.trim().bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                encoded.push(byte as char);
            } else {
                use std::fmt::Write;
                write!(&mut encoded, "%{byte:02X}").expect("write to String");
            }
        }
        url.set_username(&encoded)
            .map_err(|_| anyhow::anyhow!("Invalid VNC username"))?;
        opener(OsStr::new(url.as_str()))?;
    }
    Ok(())
}

async fn forward(
    route: DesktopRoute,
    endpoint: &mut DesktopEndpoint,
    stop: CancellationToken,
) -> anyhow::Result<()> {
    let DesktopRoute::Ssh(ssh) = route else {
        return Ok(());
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = endpoint.port;
    let host = std::mem::replace(&mut endpoint.host, "127.0.0.1".into());
    endpoint.port = listener.local_addr()?.port();
    tokio::spawn(async move {
        loop {
            let peer = tokio::select! {_ =stop.cancelled()=>break,peer=listener.accept()=>peer};
            let Ok((mut socket, origin)) = peer else {
                break;
            };
            let ssh = ssh.clone();
            let host = host.clone();
            let stop = stop.clone();
            tokio::spawn(async move {
                tokio::select! {_=stop.cancelled()=>{},_=async{
                    if let Ok(ch)=ssh.open_direct_tcpip(&host,port,"127.0.0.1",origin.port()).await{
                        let _=tokio::io::copy_bidirectional(&mut socket,&mut ch.into_stream()).await;
                    }
                }=>{}}
            });
        }
    });
    Ok(())
}

impl NetcattyShell {
    pub(super) fn launch_system_desktop(
        &mut self,
        tab: &str,
        host_id: &str,
        kind: WorkTabKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.host_execution_error(tab, host_id) {
            toast_error(reason, None);
            return;
        }
        let Some(host) = self.resolved_session_host(tab, host_id) else {
            toast_error("Remote desktop host is unavailable".to_string(), None);
            return;
        };
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let ids = self
            .vault_runtime
            .as_ref()
            .map(|v| v.payload().identities.as_slice())
            .unwrap_or_default();
        let runtime = crate::chrome::remote_desktop_pane::peek_runtime_credentials(tab);
        // Only MSTSC can consume a desktop password. A transport tunnel still
        // resolves its own credentials independently in desktop_route.
        let use_saved_password = cfg!(windows)
            && kind == WorkTabKind::Rdp
            && runtime.as_ref().is_none_or(|creds| creds.password.is_empty());
        let mut endpoint = super::remote_desktop_launch::endpoint(
            kind,
            &entry,
            Some(&host),
            ids,
            |i| use_saved_password.then(|| self.read_identity_password(i)).flatten(),
            || use_saved_password.then(|| self.quick_session_password(tab, host_id)).flatten(),
        );
        if let Some(creds) = runtime {
            let (user, domain) = if kind == WorkTabKind::Rdp {
                crate::chrome::remote_desktop_pane::split_windows_user_domain(
                    &creds.username,
                    Some(&creds.domain),
                )
            } else {
                (creds.username, String::new())
            };
            endpoint.username = user;
            endpoint.domain = (!domain.is_empty()).then_some(domain);
            if !creds.password.is_empty() {
                endpoint.password = Some(creds.password);
            }
        }
        endpoint.password = if cfg!(windows) {
            system_client_password(kind, endpoint.password)
        } else {
            None
        };
        let route = self.system_desktop_route(tab, &entry, endpoint.tunnel, cx);
        // Generate files from the same normalized settings as the editor.
        // Keep the separate, restricted JMS handoff on its explicit allowlist.
        let config = (kind == WorkTabKind::Rdp).then(|| {
            netcatty_domain::remote_desktop::normalize_rdp_config(host.rdp_config.as_ref())
        });
        let stop = self.system_desktop.closing.child_token();
        let opener = self.system_desktop.opener.clone();
        let directory = self.system_desktop.temp_dir.clone();
        let task = TokioRuntime::handle(cx).spawn(async move {
            let cleanup = stop.clone().drop_guard();
            let route = tokio::select! {_=stop.cancelled()=>return Ok(()),route=route=>route?};
            forward(route, &mut endpoint, stop.clone()).await?;
            tokio::task::spawn_blocking(move || {
                launch(
                    &endpoint,
                    config.as_ref(),
                    &host.label,
                    &directory,
                    &opener,
                    stop,
                )
            })
            .await??;
            cleanup.disarm();
            Ok::<(), anyhow::Error>(())
        });
        cx.spawn(async move |_, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            if let Err(e) = result {
                let _ = cx.update(|_| toast_error(e.to_string(), None));
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{
        BuiltInHostProtocol as BuiltIn, Host, HostChainConfig, HostProtocol as Protocol, VncConfig,
    };
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    fn hosts(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, entries: Vec<Host>) {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut data = vault.payload().clone();
                data.hosts = entries.clone();
                vault.replace_payload(data).unwrap();
                s.ungrouped_hosts = entries
                    .iter()
                    .map(crate::runtime::vault_runtime::domain_host_to_ui)
                    .collect();
                s.select_tab(VAULT_TAB_ID.to_string(), w, cx);
                cx.notify();
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    fn open_menu(ui: &mut VisualTestContext, id: &'static str) {
        let position = ui.debug_bounds(id).unwrap().center();
        ui.simulate_event(MouseMoveEvent {
            position,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    fn wait<T>(ui: &mut VisualTestContext, rx: &mpsc::Receiver<T>) -> T {
        let start = Instant::now();
        loop {
            ui.run_until_parked();
            if let Ok(data) = rx.try_recv() {
                return data;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "system client did not receive a target"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[::core::prelude::v1::test]
    fn invalid_address_and_system_client_failure_leave_no_connection_files() {
        let root = tempfile::tempdir().unwrap();
        let mut endpoint = DesktopEndpoint {
            host: "10.0.0.5\r\nfull address:s:other".into(),
            port: 3389,
            username: "user".into(),
            domain: None,
            password: None,
            tunnel: false,
        };
        let opener: Opener =
            Arc::new(|_| Err(io::Error::new(io::ErrorKind::NotFound, "No application")));
        assert!(launch(
            &endpoint,
            Some(&RdpConfig::default()),
            "",
            root.path(),
            &opener,
            CancellationToken::new()
        )
        .unwrap_err()
        .to_string()
        .contains("Invalid remote desktop address"));
        endpoint.host = "host.invalid".into();
        assert!(launch(
            &endpoint,
            Some(&RdpConfig::default()),
            "",
            root.path(),
            &opener,
            CancellationToken::new()
        )
        .unwrap_err()
        .to_string()
        .contains("No application"));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
    #[::core::prelude::v1::test]
    fn system_rdp_defaults_match_electron_without_exposing_passwords() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        let (tx, rx) = mpsc::channel();
        ui.update(|_, cx| shell.update(cx, |s, _| {
            s.system_desktop.temp_dir = root.path().join("rdp");
            s.system_desktop.opener = Arc::new(move |file| {
                tx.send(std::fs::read_to_string(file)?).unwrap();
                Ok(())
            });
        }));
        let marker = "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==";
        hosts(&shell, &mut ui, vec![Host {
            id: "default-rdp".into(),
            label: "Desktop".into(),
            hostname: "desktop.invalid".into(),
            port: Some(13389),
            username: r"LAB\alice".into(),
            password: Some(marker.into()),
            protocol: Some(Protocol::BuiltIn(BuiltIn::Rdp)),
            ..Default::default()
        }]);
        open_menu(&mut ui, "vault-host-card-default-rdp");
        click(&mut ui, "host-ctx-system-rdp");
        let body = wait(&mut ui, &rx);
        assert!(!body.contains(marker));
        assert_eq!(body, [
            "full address:s:desktop.invalid:13389", "server port:i:13389",
            "prompt for credentials:i:1", "use redirection server name:i:1",
            "screen mode id:i:2", r"username:s:LAB\alice", "domain:s:LAB",
            "desktopwidth:i:1920", "desktopheight:i:1080", "session bpp:i:32",
            "dynamic resolution:i:1", "smart sizing:i:0", "redirectclipboard:i:1",
            "audiomode:i:0", "enablecredsspsupport:i:1", "authentication level:i:2", "",
        ].join("\r\n"));
        assert!(system_client_password(WorkTabKind::Rdp, Some(marker.into())).is_none());
        assert!(system_client_password(WorkTabKind::Vnc, Some("fixture".into())).is_none());
        assert!(system_client_password(WorkTabKind::Rdp, Some(" literal ".into())).as_deref() == Some(" literal "));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn system_rdp_settings_preserve_remote_app_properties() {
        let endpoint = DesktopEndpoint {
            host: "jms.example.com".into(),
            port: 33890,
            username: "alice|token-id".into(),
            domain: None,
            password: None,
            tunnel: false,
        };
        let config = netcatty_domain::remote_desktop::normalize_rdp_config(Some(&RdpConfig {
            remote_application_mode: Some(true),
            remote_application_program: Some("||chrome".into()),
            remote_application_cmdline: Some("--app=https://intranet.example".into()),
            remote_application_name: Some("Chrome".into()),
            remote_application_file: Some(r"C:\Apps\chrome.exe".into()),
            remote_application_icon: Some(r"C:\Apps\chrome.ico".into()),
            remote_application_expand_cmdline: Some(true),
            remote_application_expand_working_dir: Some(false),
            disable_remote_app_caps_check: Some(true),
            ..Default::default()
        }));
        let body = rdp_settings(&endpoint, &config);
        for line in [
            "remoteapplicationmode:i:1",
            "remoteapplicationprogram:s:||chrome",
            "remoteapplicationcmdline:s:--app=https://intranet.example",
            "remoteapplicationname:s:Chrome",
            r"remoteapplicationfile:s:C:\Apps\chrome.exe",
            r"remoteapplicationicon:s:C:\Apps\chrome.ico",
            "remoteapplicationexpandcmdline:i:1",
            "remoteapplicationexpandworkingdir:i:0",
            "disableremoteappcapscheck:i:1",
        ] {
            assert!(body.split("\r\n").any(|s| s == line), "missing {line}");
        }
    }

    #[::core::prelude::v1::test]
    fn host_menu_and_disconnected_pane_open_configured_system_clients() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let (tx, rx) = mpsc::channel();
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.system_desktop.temp_dir = root.path().join("managed");
                s.system_desktop.opener = Arc::new(move |os| {
                    tx.send(os.to_owned()).unwrap();
                    Ok(())
                });
            })
        });
        hosts(
            &shell,
            &mut ui,
            vec![
                Host {
                    id: "desk".into(),
                    label: "Desktop".into(),
                    hostname: "::1".into(),
                    username: r"LAB\alice".into(),
                    protocol: Some(Protocol::BuiltIn(BuiltIn::Rdp)),
                    rdp_config: Some(RdpConfig {
                        width: Some(1920),
                        height: Some(1200),
                        color_depth: Some(24),
                        audio_enabled: Some(false),
                        clipboard_sync: Some(false),
                        alternate_shell: Some("calc\r\n".into()),
                        ignore_cert_errors: Some(false),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                Host {
                    id: "screen".into(),
                    label: "Screen".into(),
                    hostname: "127.0.0.1".into(),
                    username: "a&b@c".into(),
                    port: Some(1),
                    protocol: Some(Protocol::BuiltIn(BuiltIn::Vnc)),
                    ..Default::default()
                },
            ],
        );
        open_menu(&mut ui, "vault-host-card-desk");
        assert!(ui.debug_bounds("host-ctx-system-vnc").is_none());
        click(&mut ui, "host-ctx-system-rdp");
        let path = PathBuf::from(wait(&mut ui, &rx));
        assert_eq!(path.parent(), Some(root.path().join("managed").as_path()));
        let data = std::fs::read_to_string(&path).unwrap();
        for line in [
            "full address:s:[::1]",
            "server port:i:3389",
            r"username:s:LAB\alice",
            "domain:s:LAB",
            "desktopwidth:i:1920",
            "desktopheight:i:1200",
            "session bpp:i:24",
            "redirectclipboard:i:0",
            "audiomode:i:2",
            "alternate shell:s:calc",
            "authentication level:i:2",
        ] {
            assert!(data.split("\r\n").any(|s| s == line), "{line}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        open_menu(&mut ui, "vault-host-card-screen");
        assert!(ui.debug_bounds("host-ctx-system-rdp").is_none());
        click(&mut ui, "host-ctx-system-vnc");
        assert_eq!(wait(&mut ui, &rx), "vnc://a%26b%40c@127.0.0.1:1");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::ActivateHost("screen".into()), w, cx)
            })
        });
        let start = Instant::now();
        while ui.debug_bounds("rd-disc-system-client-btn").is_none() {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut ui, "rd-disc-system-client-btn");
        assert_eq!(wait(&mut ui, &rx), "vnc://a%26b%40c@127.0.0.1:1");
        app.quit();
    }

    #[::core::prelude::v1::test]
    #[ignore = "requires isolated SSH and TigerVNC fixtures"]
    fn system_desktop_forwards_to_real_vnc_for_companion_and_standalone_jump() {
        use std::io::Read;
        let secret = std::env::var("NETCATTY_SSH_TEST_PASSWORD").expect("fixture");
        let dst = std::env::var("NETCATTY_VNC_TUNNEL_PROBE_TARGET").unwrap_or_else(|_| {
            let docker = std::process::Command::new("docker")
                .args([
                    "inspect",
                    "netcatty-vnc-test",
                    "--format",
                    "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}",
                ])
                .output()
                .unwrap();
            assert!(docker.status.success());
            String::from_utf8(docker.stdout).unwrap().trim().to_owned()
        });
        assert!(!dst.is_empty());
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let (tx, rx) = mpsc::channel();
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.system_desktop.opener = Arc::new(move |target| {
                    let url = url::Url::parse(target.to_str().unwrap()).unwrap();
                    assert_eq!(url.host_str(), Some("127.0.0.1"));
                    let port = url.port().unwrap();
                    let mut client = std::net::TcpStream::connect(("127.0.0.1", port))?;
                    client.set_read_timeout(Some(Duration::from_secs(5)))?;
                    let mut banner = [0u8; 12];
                    client.read_exact(&mut banner)?;
                    tx.send((port, banner)).unwrap();
                    Ok(())
                });
            })
        });
        hosts(
            &shell,
            &mut ui,
            vec![
                Host {
                    id: "jump".into(),
                    label: "Gateway".into(),
                    hostname: "127.0.0.1".into(),
                    port: Some(22222),
                    username: "testuser".into(),
                    password: Some(secret),
                    protocol: Some(Protocol::BuiltIn(BuiltIn::Ssh)),
                    vnc_config: Some(VncConfig {
                        enabled: Some(true),
                        tunnel_via_host_ssh: Some(true),
                        tunnel_target_host: Some(dst.clone()),
                        port: Some(5900),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                Host {
                    id: "private".into(),
                    label: "Private Screen".into(),
                    hostname: dst,
                    port: Some(5900),
                    protocol: Some(Protocol::BuiltIn(BuiltIn::Vnc)),
                    host_chain: Some(HostChainConfig {
                        host_ids: vec!["jump".into()],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ],
        );
        let trust = |ui: &mut VisualTestContext, action: &'static str| {
            let start = Instant::now();
            while ui.debug_bounds(action).is_none() {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "SSH host-key challenge"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            click(ui, action);
        };
        open_menu(&mut ui, "vault-host-card-jump");
        click(&mut ui, "host-ctx-system-vnc");
        trust(&mut ui, "sftp-host-key-reject");
        assert!(rx.try_recv().is_err());
        let mut ports = Vec::new();
        for id in ["vault-host-card-jump", "vault-host-card-private"] {
            open_menu(&mut ui, id);
            click(&mut ui, "host-ctx-system-vnc");
            if ports.is_empty() {
                trust(&mut ui, "sftp-host-key-save");
            }
            let (port, banner) = wait(&mut ui, &rx);
            assert!(matches!(&banner,b"RFB 003.003\n" | b"RFB 003.007\n" | b"RFB 003.008\n"),"unexpected RFB greeting: {banner:?}");
            ports.push(port);
        }
        assert_ne!(ports[0], ports[1]);
        ui.update(|_, cx| shell.update(cx, |s, _| s.system_desktop.closing.cancel()));
        for port in ports {
            let start = Instant::now();
            while std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                assert!(start.elapsed() < Duration::from_secs(3));
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        app.quit();
    }
}
