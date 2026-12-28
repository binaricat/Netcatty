use super::*;
use base64::Engine as _;
use netcatty_domain::deep_link::parse_jms_deep_link;
use std::time::{Duration, Instant};

fn link() -> String {
    let payload = serde_json::json!({
        "protocol": "rdp",
        "token": {"id":"tok","value":"example-token"},
        "file": {
            "name": "../../example-token.rdp",
            "content": concat!(
                "full address:s:[::1]:33890\r\nusername:s:LAB\\alice|uuid\r\n",
                "loadbalanceinfo:s:tsv://MS Terminal Services Plugin.1.Desktop\r\n",
                "password 51:b:example-token\r\nprompt for credentials:i:0\r\n",
                "redirectdrives:i:1\r\ngatewayhostname:s:other.invalid\r\n",
                "authentication level:i:0\r\nalternate shell:s:example\r\n",
                "desktopwidth:i:1920\r\nredirectclipboard:i:0\r\n"
            )
        }
    });
    format!(
        "jms://{}",
        base64::engine::general_purpose::STANDARD.encode(payload.to_string())
    )
}

#[::core::prelude::v1::test]
fn jms_system_requires_explicit_mode_and_embedded_rdp() {
    let clients = SystemDesktopClients::default();
    let mut target = parse_jms_deep_link(&link()).unwrap();
    for mode in [None, Some("builtin"), Some("unknown")] {
        assert!(!clients.should_open_jms(mode, &target));
    }
    assert!(clients.should_open_jms(Some("system"), &target));
    target.protocol = "vnc".into();
    assert!(!clients.should_open_jms(Some("system"), &target));
    target.protocol = "rdp".into();
    target.raw_rdp_file_content = None;
    assert!(!clients.should_open_jms(Some("system"), &target));
}

#[::core::prelude::v1::test]
fn jms_system_rejects_invalid_addresses_and_cleans_failed_handoff() {
    let root = tempfile::tempdir().unwrap();
    let parsed = parse_jms_deep_link(&link()).unwrap();
    let opener: Opener = Arc::new(|_| panic!("invalid target must not open"));
    for addr in ["../file", "foo@bar", "host\r\n", "-argument", "host:port"] {
        let mut target = parsed.clone();
        target.hostname = addr.into();
        assert!(handoff(target, root.path(), &opener, CancellationToken::new()).is_err());
    }
    let mut leaked = parsed.clone();
    leaked.username.push_str(&parsed.password);
    assert!(handoff(leaked, root.path(), &opener, CancellationToken::new()).is_err());
    let opener: Opener = Arc::new(|path| {
        assert!(Path::new(path).is_file());
        Err(io::Error::other("mock failure"))
    });
    assert!(
        handoff(parsed, root.path(), &opener, CancellationToken::new())
            .unwrap_err()
            .to_string()
            .contains("mock failure")
    );
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
}

#[::core::prelude::v1::test]
fn jms_system_dispatch_waits_for_unlock_and_releases_private_files() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    let (tx, rx) = std::sync::mpsc::channel();
    let (stop, before) = ui.update(|window, cx| shell.update(cx, |s,cx| {
        s.system_desktop.temp_dir = root.path().to_owned();
        s.system_desktop.opener = Arc::new(move |p| {
            tx.send(PathBuf::from(p)).unwrap();
            Ok(())
        });
        let before = (s.tabs.len(), s.transient_hosts.len());
        let prefs = |enabled:bool| serde_json::json!({"jmsDeepLinkEnabled":enabled,"jumpServerRdpLaunchMode":"system"});
        s.settings_runtime.as_mut().unwrap().settings_mut().extras.insert("systemPrefs".into(),prefs(false));
        s.dispatch_deep_link_url(&link(),window,cx);
        s.settings_runtime.as_mut().unwrap().settings_mut().extras.insert("systemPrefs".into(),prefs(true));
        s.app_locked = true;
        s.dispatch_deep_link_url(&link(),window,cx);
        assert_eq!(s.pending_deep_links.len(),1);
        assert!(rx.try_recv().is_err());
        s.app_locked = false;
        s.schedule_pending_deep_links(window,cx);
        assert_eq!((s.tabs.len(), s.transient_hosts.len()),before);
        (s.system_desktop.closing.clone(),before)
    }));
    ui.run_until_parked();
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.pending_deep_links.is_empty());
        assert_eq!((s.tabs.len(), s.transient_hosts.len()), before);
    });
    let path = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(path.starts_with(root.path()));
    assert!(!path.to_string_lossy().contains("example-token"));
    assert_eq!(path.extension().unwrap(), "rdp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in [path.as_path(), path.parent().unwrap()] {
            assert_eq!(p.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
    let data = std::fs::read_to_string(&path).unwrap();
    for field in [
        "full address:s:[::1]:33890",
        r"username:s:LAB\alice|uuid",
        "prompt for credentials:i:1",
        "desktopwidth:i:1920",
        "loadbalanceinfo:s:tsv://MS Terminal Services Plugin.1.Desktop",
        "redirectclipboard:i:0",
    ] {
        assert!(data.lines().any(|l| l == field), "{field}");
    }
    for key in [
        "password",
        "example-token",
        "gatewayhostname",
        "redirectdrives",
        "alternate shell",
        "authentication level",
    ] {
        assert!(!data.contains(key), "{key}");
    }
    stop.cancel();
    let start = Instant::now();
    while path.parent().unwrap().exists() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rx.try_recv().is_err());
}

#[::core::prelude::v1::test]
fn jms_system_handoff_preserves_remote_app_fields_and_keeps_exclusions() {
    let payload = serde_json::json!({
        "protocol": "rdp",
        "token": {"id": "tok-app", "value": "example-token"},
        "file": {
            "name": "remoteapp.rdp",
            "content": concat!(
                "full address:s:jms.example.com:33890\r\n",
                "username:s:alice|tok-app\r\n",
                "password 51:b:example-token\r\n",
                "redirectdrives:i:1\r\n",
                "gatewayhostname:s:other.invalid\r\n",
                "authentication level:i:0\r\n",
                "alternate shell:s:example\r\n",
                "remoteapplicationmode:i:1\r\n",
                "remoteapplicationprogram:s:||chrome\r\n",
                "remoteapplicationcmdline:s:--app-token=abc123\r\n",
                "remoteapplicationname:s:Chrome\r\n",
                "remoteapplicationfile:s:C:\\Apps\\chrome.exe\r\n",
                "remoteapplicationicon:s:C:\\Apps\\chrome.ico\r\n",
                "remoteapplicationexpandcmdline:i:1\r\n",
                "remoteapplicationexpandworkingdir:i:0\r\n",
                "disableremoteappcapscheck:i:1\r\n",
            )
        }
    });
    let url = format!(
        "jms://{}",
        base64::engine::general_purpose::STANDARD.encode(payload.to_string())
    );
    let target = parse_jms_deep_link(&url).unwrap();
    let root = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let opener: Opener = Arc::new(move |p| {
        tx.send(std::fs::read_to_string(p)?).unwrap();
        Ok(())
    });
    let _dir = handoff(target, root.path(), &opener, CancellationToken::new()).unwrap();
    let data = rx.recv().unwrap();
    for field in [
        "remoteapplicationmode:i:1",
        "remoteapplicationprogram:s:||chrome",
        "remoteapplicationcmdline:s:--app-token=abc123",
        "remoteapplicationname:s:Chrome",
        r"remoteapplicationfile:s:C:\Apps\chrome.exe",
        r"remoteapplicationicon:s:C:\Apps\chrome.ico",
        "remoteapplicationexpandcmdline:i:1",
        "remoteapplicationexpandworkingdir:i:0",
        "disableremoteappcapscheck:i:1",
    ] {
        assert!(data.lines().any(|l| l == field), "missing {field}");
    }
    for key in [
        "password",
        "example-token",
        "gatewayhostname",
        "redirectdrives",
        "alternate shell",
        "authentication level",
    ] {
        assert!(!data.contains(key), "unexpected {key}");
    }
}
