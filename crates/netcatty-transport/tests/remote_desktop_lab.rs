use netcatty_transport::{
    remote_desktop::{RdpSession, VncSession},
    traits::RemoteDesktopSession,
    types::{RdpConfig, RdpSecurityMode, RemoteDesktopEvent, VncConfig},
};
use std::{process::Command, time::Duration};
use tokio::time::{sleep, timeout};

/// These helpers inspect the isolated X server's own selections, pointer and keyboard recipient.
struct DesktopLab {
    container: &'static str,
    display: &'static str,
    user: &'static str,
}
impl DesktopLab {
    fn shell(&self, command: &str) -> String {
        let output = Command::new("docker")
            .args([
                "exec",
                "--user",
                self.user,
                "-e",
                self.display,
                self.container,
                "sh",
                "-ec",
                command,
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
    async fn verify(&self, session: &dyn RemoteDesktopSession, vnc: bool) {
        let wire_events = session.events();
        let (notify, events) = async_channel::unbounded();
        tokio::spawn(async move {
            let mut has_pixels = false;
            while let Ok(event) = wire_events.recv().await {
                if let RemoteDesktopEvent::Frame(f) = &event {
                    if has_pixels || !f.pixels.chunks_exact(4).any(|px| px[..3] != [0, 0, 0]) {
                        continue;
                    }
                    has_pixels = true;
                }
                if notify.send(event).await.is_err() {
                    break;
                }
            }
        });
        timeout(Duration::from_secs(40), async {
            loop {
                match events.recv().await.unwrap() {
                    RemoteDesktopEvent::Error(e) => panic!("{e}"),
                    RemoteDesktopEvent::Frame(f)
                        if f.pixels.chunks_exact(4).any(|p| p[..3] != [0, 0, 0]) =>
                    {
                        break
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("colored framebuffer");
        timeout(Duration::from_secs(20), async {
            loop {
                if self
                    .shell("xdotool getdisplaygeometry 2>/dev/null || true")
                    .trim()
                    .len()
                    > 1
                {
                    break;
                }
                sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("X display login");
        self.shell("rm -f /tmp/nct-desktop-input; xterm -title nct-desktop-input -e sh -c 'read line; printf %s \"$line\" > /tmp/nct-desktop-input' </dev/null >/dev/null 2>&1 &");
        timeout(Duration::from_secs(8), async {
            loop {
                if self
                    .shell("xdotool search --name '^nct-desktop-input$' 2>/dev/null || true")
                    .trim()
                    .len()
                    > 1
                {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("keyboard target opened");
        self.shell("xdotool windowfocus $(xdotool search --name '^nct-desktop-input$' | tail -1)");
        for key in if vnc { [0x61, 0xff0d] } else { [0x1e, 0x1c] } {
            session.send_key(key, true, None).await.unwrap();
            session.send_key(key, false, None).await.unwrap();
        }
        timeout(Duration::from_secs(7), async {
            while self.shell("cat /tmp/nct-desktop-input 2>/dev/null || true") != "a" {
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("remote xterm received the key and Return");
        session.send_pointer(91, 113, 0, 0).await.unwrap();
        timeout(Duration::from_secs(7), async {
            while !self
                .shell("xdotool getmouselocation")
                .contains("x:91 y:113")
            {
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("X pointer moved");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let outgoing = format!("outbound-{stamp}");
        let incoming = format!("inbound-{stamp}");
        session.send_clipboard(outgoing.clone()).await.unwrap();
        timeout(Duration::from_secs(12), async {
            while self.shell("timeout 1 xclip -selection clipboard -o 2>/dev/null || true")
                != outgoing
            {
                sleep(Duration::from_millis(150)).await;
            }
        })
        .await
        .expect("desktop received local clipboard");
        self.shell(&format!(
            "printf {incoming} | xclip -selection clipboard -i >/dev/null 2>&1"
        ));
        timeout(Duration::from_secs(12), async {
            loop {
                if let RemoteDesktopEvent::ClipboardText(text) = events.recv().await.unwrap() {
                    if text == incoming {
                        break;
                    }
                }
            }
        })
        .await
        .expect("local session received desktop clipboard");
        let previous = self.shell("xdotool getdisplaygeometry");
        let (w, h) = if previous.trim() == "960 720" {
            (1024, 768)
        } else {
            (960, 720)
        };
        session.request_resize(w, h).await.unwrap();
        timeout(Duration::from_secs(18), async {
            loop {
                if self.shell("xdotool getdisplaygeometry").trim() == format!("{w} {h}") {
                    break;
                }
                sleep(Duration::from_millis(150)).await;
            }
        })
        .await
        .expect("remote X server resized");
        timeout(Duration::from_secs(18), async {
            loop {
                match events.recv().await.unwrap() {
                    RemoteDesktopEvent::Resized { width, height } if (width, height) == (w, h) => {
                        break
                    }
                    RemoteDesktopEvent::Error(e) => panic!("{e}"),
                    _ => {}
                }
            }
        })
        .await
        .expect("client processed new screen size");
        let mut dims = previous
            .split_whitespace()
            .map(|v| v.parse::<u32>().unwrap());
        session
            .request_resize(dims.next().unwrap(), dims.next().unwrap())
            .await
            .unwrap();
        timeout(Duration::from_secs(18), async {
            while self.shell("xdotool getdisplaygeometry") != previous {
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("restore previous X screen size");
        session.close().await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires an isolated xrdp server with TLS, xterm, xclip, xdotool and an X login"]
async fn rdp_tls_activation_displays_an_actual_desktop() {
    let cfg = RdpConfig {
        hostname: "127.0.0.1".into(),
        port: std::env::var("NETCATTY_RDP_TEST_PORT")
            .unwrap_or_else(|_| "13389".into())
            .parse()
            .unwrap(),
        username: std::env::var("NETCATTY_RDP_TEST_USER").unwrap_or_else(|_| "rdpfixture".into()),
        password: Some(std::env::var("NETCATTY_RDP_TEST_PASSWORD").expect("fixture password")),
        security: RdpSecurityMode::Tls,
        width: 800,
        height: 600,
        ..Default::default()
    };
    let (handshake, prompts) = async_channel::bounded(16);
    let login = tokio::spawn(RdpSession::connect_with_handshake_events(cfg, handshake));
    timeout(Duration::from_secs(15), async {
        while let Ok(prompt) = prompts.recv().await {
            if let RemoteDesktopEvent::CertificatePrompt {
                respond,
                fingerprint_sha256,
                ..
            } = prompt
            {
                assert!(fingerprint_sha256.starts_with("SHA256:"));
                respond.send(true).await.unwrap();
                return;
            }
        }
        panic!("server closed before certificate verification");
    })
    .await
    .unwrap();
    let session = timeout(Duration::from_secs(20), login)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    DesktopLab {
        container: "netcatty-rdp-recheck",
        display: "DISPLAY=:10",
        user: "rdpfixture",
    }
    .verify(&session, false)
    .await;
}

#[tokio::test]
#[ignore = "requires isolated TigerVNC with xterm, xclip and xdotool"]
async fn vnc_authenticated_desktop_input_clipboard_and_resize() {
    let session = VncSession::connect(VncConfig {
        hostname: "127.0.0.1".into(),
        port: 15900,
        password: Some(std::env::var("NETCATTY_VNC_TEST_PASSWORD").expect("fixture password")),
        ..Default::default()
    })
    .await
    .unwrap();
    DesktopLab {
        container: "netcatty-vnc-test",
        display: "DISPLAY=:1",
        user: "root",
    }
    .verify(&session, true)
    .await;
}

#[tokio::test]
#[ignore = "requires the isolated SSH host and TigerVNC on the same Docker network"]
async fn vnc_through_ssh_companion_route() {
    use netcatty_transport::{
        remote_desktop::DesktopRoute,
        ssh::{InMemoryHostKeyStore, SshClientConnection},
        types::{HostKeyPolicy, SshConnectConfig},
    };
    use std::sync::Arc;
    let address = Command::new("docker")
        .args([
            "inspect",
            "netcatty-vnc-test",
            "--format",
            "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}",
        ])
        .output()
        .unwrap();
    assert!(address.status.success());
    let address = String::from_utf8(address.stdout)
        .unwrap()
        .trim()
        .to_string();
    let ssh = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: 22222,
        username: "testuser".into(),
        password: Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap()),
        host_key_policy: HostKeyPolicy::AcceptNew,
        use_ssh_agent: false,
        ..Default::default()
    };
    let (progress, _progress) = async_channel::unbounded();
    let connection = Arc::new(
        SshClientConnection::connect(&ssh, Arc::new(InMemoryHostKeyStore::new()), progress)
            .await
            .unwrap(),
    );
    let cfg = VncConfig {
        hostname: address,
        port: 5900,
        password: Some(std::env::var("NETCATTY_VNC_TEST_PASSWORD").unwrap()),
        ..Default::default()
    };
    let session = VncSession::connect_over(cfg, None, DesktopRoute::Ssh(connection.clone()))
        .await
        .unwrap();
    let events = session.events();
    timeout(Duration::from_secs(8), async {
        loop {
            if let RemoteDesktopEvent::Frame(f) = events.recv().await.unwrap() {
                if f.pixels.chunks_exact(4).any(|p| p[..3] != [0, 0, 0]) {
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    session.close().await.unwrap();
    assert_eq!(
        connection
            .exec_one_shot("printf alive")
            .await
            .unwrap()
            .stdout,
        "alive"
    );
    connection.disconnect().await.unwrap();
}

#[tokio::test]
#[ignore="requires isolated netcatty-rdp-recheck xrdp server and fixture credentials"]
async fn xrdp_sound_channel_supplies_the_remote_440hz_tone(){
    let cfg=RdpConfig{hostname:"127.0.0.1".into(),port:std::env::var("NETCATTY_RDP_TEST_PORT").unwrap_or_else(|_|"13389".into()).parse().unwrap(),username:std::env::var("NETCATTY_RDP_TEST_USER").unwrap_or_else(|_|"rdpfixture".into()),password:Some(std::env::var("NETCATTY_RDP_TEST_PASSWORD").expect("fixture password")),security:RdpSecurityMode::Tls,width:800,height:600,audio_enabled:true,..Default::default()};
    let (tx,rx)=async_channel::unbounded();
    let login=tokio::spawn(RdpSession::connect_with_handshake_events(cfg,tx));
    timeout(Duration::from_secs(15),async{while let Ok(ev)=rx.recv().await{if let RemoteDesktopEvent::CertificatePrompt{respond,..}=ev{respond.send(true).await.unwrap();return;}}panic!("missing fixture TLS certificate");}).await.unwrap();
    let session=timeout(Duration::from_secs(25),login).await.unwrap().unwrap().unwrap();
    // Feed the local input of the isolated xrdp sound server, the same socket
    // used by its PulseAudio output module. Audio travels back over RDPSND.
    let feeder=tokio::task::spawn_blocking(||{
        Command::new("docker").args(["exec","--user","rdpfixture","netcatty-rdp-recheck","python3","-c",include_str!("../../../scripts/test-lab/xrdp_sound.py")]).output().unwrap()
    });
    let events=session.events();
    let audio=timeout(Duration::from_secs(15),async{
        let mut samples=Vec::new();
        while samples.len()<4800{match events.recv().await.unwrap(){RemoteDesktopEvent::Audio(p)=>{samples.extend(p.chunks_exact(4).map(|s|i16::from_le_bytes([s[0],s[1]]) as f64));},RemoteDesktopEvent::Error(e)=>panic!("{e}"),_=>{}}}
        samples
    }).await;
    let feed=feeder.await.unwrap();
    session.close().await.unwrap();
    assert!(feed.status.success(),"{}",String::from_utf8_lossy(&feed.stderr));
    let samples=audio.expect("the remote tone must arrive over the negotiated sound channel");
    let magnitude=|hz:f64|{let (mut x,mut y)=(0.,0.);for (i,s) in samples.iter().enumerate(){let theta=std::f64::consts::TAU*hz*i as f64/48000.;x+=s*theta.sin();y+=s*theta.cos();} x.hypot(y)};
    assert!(magnitude(440.)>10.*magnitude(1000.));
}
