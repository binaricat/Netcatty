use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod};
use std::time::{Duration, Instant};

#[::core::prelude::v1::test]
fn only_consistent_history_populates_ssh_trust() {
    let store = TrustedHostKeys {
        records: Default::default(),
        saved: async_channel::unbounded().0,
    };
    let pin = |id: &str, hostname: &str, public_key: &str| KnownHost {
        id: id.into(), hostname: hostname.into(), port: 2222, key_type: "ssh-ed25519".into(),
        public_key: public_key.into(), fingerprint: None, discovered_at: 1,
        last_seen: None, converted_to_host_id: None, order: None, extras: Default::default(),
    };
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
    let other = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    let first = pin("1", "Host", key);
    let second = pin("2", "host", key);
    let conflict = pin("3", "[HOST]", other);
    store.load(&[first.clone(), second.clone(), pin("4", "(hashed)", other)]);
    assert_eq!(store.records_for_reuse().len(), 1);
    assert_eq!(store.lookup("host", 2222, "ssh-ed25519").unwrap().public_key_openssh, key);
    let mut digest = pin("5", "host", "");
    let fp = netcatty_domain::credentials::fingerprint_from_public_key(Some(key));
    digest.fingerprint = Some(format!("SHA256:{fp}="));
    for rows in [[&first, &digest], [&digest, &first]] {
        store.load(&rows.map(Clone::clone));
        assert_eq!(store.lookup("host", 2222, "ssh-ed25519").unwrap().public_key_openssh, key);
    }
    digest.fingerprint = Some("SHA256:bad".into());
    store.load(&[digest]);
    assert!(store.has_conflict("host", 2222, "ssh-ed25519"));
    for rows in [[&first, &conflict, &second], [&conflict, &second, &first]] {
        store.load(&rows.map(Clone::clone));
        assert!(store.lookup_by_host_port("host", 2222).is_empty());
        assert!(store.has_conflict("host", 2222, "ssh-ed25519"));
        assert!(!store.has_conflict("host", 22, "ssh-ed25519"));
    }
    let mut inconsistent = conflict;
    inconsistent.fingerprint = Some(netcatty_domain::credentials::fingerprint_from_public_key(Some(key)));
    store.load(&[inconsistent]);
    assert!(store.records_for_reuse().is_empty());
    assert!(store.has_conflict("host", 2222, "ssh-ed25519"));
}

fn wait(
    ui: &mut VisualTestContext,
    desc: &str,
    mut ready: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = Instant::now();
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(15));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ready(ui) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(12), "{desc}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[::core::prelude::v1::test]
fn known_host_import_button_uses_the_selected_file_and_preserves_existing_trust() {
    let dir = tempfile::tempdir().unwrap();
    let selected = dir.path().join("office_known_hosts");
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
    std::fs::write(&selected, format!("office.test {key}\n@revoked retired.test {key}\n@cert-authority *.test {key}\ngithub.com {key}")).unwrap();
    let source = std::fs::read_to_string(&selected).unwrap();
    let encoded = [0xff, 0xfe].into_iter().chain(source.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<_>>();
    std::fs::write(&selected, encoded).unwrap();
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_nav_section = VaultNavSection::KnownHosts;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "kh-import-btn");
    app.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        None
    });
    ui.run_until_parked();
    assert!(ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().payload().known_hosts.is_empty()));
    let notices = ui.read(|cx| {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        [
            messages.format("knownHosts.toast.scanImported", &[("count", "1")]),
            messages.text("knownHosts.toast.scanNoNew").to_string(),
        ]
    });
    for expected in notices {
        let previous = ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.notice.clone());
        click(&mut ui, "kh-import-btn");
        app.simulate_path_prompt_response(|_| Some(vec![selected.clone()]));
        wait(&mut ui, "known hosts import", |ui| ui.read(|cx| {
            let notice = &shell.read(cx).vault_subpages.known_hosts.notice;
            notice.is_some() && notice != &previous
        }));
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_subpages.known_hosts.notice.as_ref(), Some(&expected));
            assert_eq!(s.vault_subpages.known_hosts.ssh_hosts.len(), 1);
            assert!(s.trusted_host_keys.lookup("office.test", 22, "ssh-ed25519").is_some());
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn known_host_window_terminal_and_sftp_verify_changed_key_and_share_saved_key_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let client = crate::shell::ssh_startup_tests::recorder_config();
    let identity = &client.keys[0];
    let path = root.join("id_ed25519");
    let pem = identity.to_openssh(russh::keys::ssh_key::LineEnding::LF).unwrap();
    std::fs::write(&path, pem.as_bytes()).unwrap();
    let key = serde_json::from_value(serde_json::json!({
        "id":"lab-key", "label":"Lab key", "type":"ED25519", "privateKey":"",
        "filePath":path, "created":0, "source":"reference", "category":"key"
    })).unwrap();
    let host = Host {
        id: "relay".into(),
        label: "Relay".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "testuser".into(),
        auth_method: Some(HostAuthMethod::Key),
        identity_file_id: Some("lab-key".into()),
        ..Default::default()
    };
    let mut data = vault.payload().clone();
    data.hosts.push(host);
    data.keys.push(key);
    vault.replace_payload(data).unwrap();
    let wrong = identity.public_key().to_openssh().unwrap();
    let old_fp = netcatty_domain::WebCryptoCompatibleCrypto::openssh_sha256_fingerprint(
        wrong.split_whitespace().nth(1).unwrap(),
    )
    .unwrap();
    vault
        .remember_ssh_host_key(&KnownHostRecord {
            hostname: "127.0.0.1".into(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: old_fp.clone(),
            public_key_openssh: wrong,
        })
        .unwrap();
    drop(vault);
    let (_app, shell, mut ui) = window(&root);
    let server = ui.read(TokioRuntime::handle).spawn(
        crate::shell::sidebar_files::tests::ssh_follow::serve_trust_fixture(listener, identity.public_key().clone()),
    );
    let connect_terminal = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        ui.update(|w, cx| {
            cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
            shell.update(cx, |s, cx| s.activate_vault_host("relay".into(), w, cx))
        });
    };
    let connect_sftp = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_dual_pane_sftp("relay", w, cx));
        });
    };
    connect_terminal(&mut ui, &shell);
    wait(&mut ui, "native terminal changed-key dialog", |ui| {
        ui.debug_bounds("connection-action-Update and continue")
            .is_some()
    });
    click(&mut ui, "connection-action-Close");
    wait(&mut ui, "terminal rejection closes the challenge", |ui| {
        ui.debug_bounds("connection-action-Update and continue")
            .is_none()
    });
    connect_sftp(&mut ui, &shell);
    let changed = |ui: &mut VisualTestContext| {
        ui.update(|_,cx|matches!(shell.read(cx).sftp_state.visible_modal(),Some(SftpModalState::HostKeyVerification{previous_fingerprint:Some(previous),..}) if previous==&old_fp))
    };
    wait(&mut ui, "SFTP changed-key warning", changed);
    click(&mut ui, "sftp-host-key-reject");
    wait(&mut ui, "rejected SFTP connection", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .sftp_state
                .status_banner
                .as_deref()
                .is_some_and(|b| b.contains("failed"))
        })
    });
    connect_sftp(&mut ui, &shell);
    wait(&mut ui, "SFTP asks again", changed);
    click(&mut ui, "sftp-host-key-once");
    wait(&mut ui, "one-time SFTP session", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .sftp_state
                .status_banner
                .as_deref()
                .is_some_and(|b| b.starts_with("Connected SFTP"))
        })
    });
    let disk = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    assert_eq!(
        disk.payload().known_hosts[0].fingerprint.as_deref(),
        old_fp.strip_prefix("SHA256:")
    );
    drop(disk);
    let (_app2, shell2, mut ui2) = window(&root);
    connect_terminal(&mut ui2, &shell2);
    wait(&mut ui2, "terminal still requires new trust", |ui| {
        ui.debug_bounds("connection-action-Update and continue")
            .is_some()
    });
    click(&mut ui2, "connection-action-Update and continue");
    wait(&mut ui2, "new key saved and shell connected", |ui| {
        ui.update(|_, cx| {
            let s = shell2.read(cx);
            let focused = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx);
            s.vault_runtime.as_ref().unwrap().payload().known_hosts[0]
                .fingerprint
                .as_deref()
                != old_fp.strip_prefix("SHA256:")
                && focused.is_some_and(|id| {
                    s.workspace_controller
                        .sessions
                        .get_ssh_connection(&id)
                        .is_some()
                })
        })
    });
    // Some imported Electron profiles keep just a prefixed, padded fingerprint.
    let mut disk = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let mut data = disk.payload().clone();
    let saved = &mut data.known_hosts[0];
    let fp = saved.fingerprint.as_deref().unwrap().to_owned();
    assert!(!fp.starts_with("SHA256:"));
    saved.fingerprint = Some(format!("SHA256:{fp}="));
    saved.public_key.clear();
    disk.replace_payload(data).unwrap();
    drop(disk);
    let (_app3, shell3, mut ui3) = window(&root);
    connect_sftp(&mut ui3, &shell3);
    wait(
        &mut ui3,
        "SFTP trusts the terminal's saved key after restart",
        |ui| {
            ui.update(|_, cx| {
                let state = &shell3.read(cx).sftp_state;
                assert!(state.visible_modal().is_none(), "unexpected modal: {:?}", state.visible_modal());
                assert!(!state.status_banner.as_deref().is_some_and(|b| b.contains("failed")), "{:?}", state.status_banner);
                state
                    .status_banner
                    .as_deref()
                    .is_some_and(|b| b.starts_with("Connected SFTP"))
            })
        },
    );
    assert!(ui3.update(|_, cx| shell3.read(cx).sftp_state.visible_modal().is_none()));
    server.abort();
}

#[::core::prelude::v1::test]
fn known_host_delete_and_rd_cert_confirm_dialogs_persist_across_reopen() {
    use crate::chrome::remote_desktop_pane::known_certs::{CertProtocol, KnownRemoteDesktopCertStore};
    use std::collections::BTreeMap;

    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.known_hosts.push(KnownHost {
        id: "kh-ui-1".into(),
        hostname: "bastion.example.com".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl".into(),
        fingerprint: Some("+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU".into()),
        discovered_at: 1000,
        last_seen: Some(1000),
        converted_to_host_id: None,
        order: None,
        extras: BTreeMap::new(),
    });
    let mut certs = KnownRemoteDesktopCertStore::for_profile(dir.path());
    let rdp_fp = ["AA"; 32].join(":");
    let vnc_fp = ["11"; 32].join(":");
    certs.trust(CertProtocol::Rdp, "win-prod.local", 3389, &rdp_fp,
        Some("CN=win-prod.local".into()), None, None, None, 2000).unwrap();
    certs.trust(CertProtocol::Vnc, "::1", 5900, &vnc_fp,
        Some("CN=vnc.local".into()), None, None, None, 3000).unwrap();
    drop(certs);
    vault.replace_payload(payload).unwrap();
    drop(vault);

    let (app, shell, mut ui) = window(dir.path());
    app.update(|cx| cx.set_global(netcatty_ui::i18n::Messages::for_locale("en")));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_nav_section = VaultNavSection::KnownHosts;
            cx.notify();
        });
        w.render_frame(cx);
    });

    // 1. SSH host delete confirmation: Cancel retains, Confirm deletes & persists.
    click(&mut ui, "kh-del-kh-ui-1");
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.ssh_hosts.len()), 1);

    click(&mut ui, "vault-delete-confirm-cancel");
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_none());
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.ssh_hosts.len()), 1);

    click(&mut ui, "kh-del-kh-ui-1");
    click(&mut ui, "vault-delete-confirm-submit");
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_none());
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.ssh_hosts.is_empty()));
    assert!(VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap().payload().known_hosts.is_empty());

    // 2. Switch to RD Certs tab & test single revoke confirm + Clear All confirm.
    click(&mut ui, "kh-tab-switcher-rdp");
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.active_tab),
        crate::chrome::vault::known_hosts::KnownHostsTab::RemoteDesktopCerts
    );

    // The manual certificate view is newest first. Opening a dropdown alone never changes the setting.
    let first = "rdc-item-rdp:win-prod.local:3389";
    let newer = "rdc-item-vnc:::1:5900";
    assert!(ui.debug_bounds(newer).unwrap().center().x < ui.debug_bounds(first).unwrap().center().x);
    click(&mut ui, "kh-mode-toggle");
    assert!(!ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.list_mode));
    click(&mut ui, "kh-mode-toggle-list");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.list_mode));
    assert!(ui.debug_bounds(newer).unwrap().center().y < ui.debug_bounds(first).unwrap().center().y);
    let reopened = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert_eq!(reopened.settings().extras["netcatty_known_hosts_view_mode_v1"], "list");
    click(&mut ui, "kh-sort-toggle");
    click(&mut ui, "kh-sort-toggle-oldest");
    assert!(ui.debug_bounds(first).unwrap().center().y < ui.debug_bounds(newer).unwrap().center().y);
    click(&mut ui, "kh-sort-toggle");
    click(&mut ui, "kh-sort-toggle-newest");
    assert!(ui.debug_bounds(newer).unwrap().center().y < ui.debug_bounds(first).unwrap().center().y);

    click(&mut ui, "rdc-copy-rdp:win-prod.local:3389");
    assert_eq!(ui.update(|_,cx|cx.read_from_clipboard().and_then(|i|i.text())).as_deref(),Some(rdp_fp.as_str()));
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.inspecting.is_none()));
    let position = ui.debug_bounds(newer).unwrap().center();
    ui.simulate_event(MouseDownEvent { position, button: MouseButton::Right, click_count: 1, ..Default::default() });
    ui.simulate_event(MouseUpEvent { position, button: MouseButton::Right, click_count: 1, ..Default::default() });
    ui.update(|w,cx|w.render_frame(cx));
    click(&mut ui, "rdc-ctx-copy");
    assert_eq!(ui.update(|_,cx|cx.read_from_clipboard().and_then(|i|i.text())).as_deref(),Some(vnc_fp.as_str()));
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.cert_menu.is_none()));
    click(&mut ui, first);
    click(&mut ui, "rdc-copy");
    assert_eq!(ui.update(|_,cx|cx.read_from_clipboard().and_then(|i|i.text())).as_deref(),Some(rdp_fp.as_str()));
    click(&mut ui, "rdc-close");
    click(&mut ui, "rdc-del-rdp:win-prod.local:3389");
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
    click(&mut ui, "vault-delete-confirm-cancel");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.rd_certs.len()), 2);

    click(&mut ui, "rdc-del-rdp:win-prod.local:3389");
    click(&mut ui, "vault-delete-confirm-submit");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.rd_certs.len()), 1);
    let disk = KnownRemoteDesktopCertStore::for_profile(dir.path()).list();
    assert_eq!(disk.len(), 1);
    assert_eq!(disk[0].key, "vnc:::1:5900");
    assert!(VaultRuntime::open_in_dir(dir.path().into(), true).unwrap()
        .payload().remote_desktop_certs.is_empty(), "device pins stay outside the vault");
    assert!(ToastHub::global().snapshot().iter().any(|t| t.message == "Certificate trust revoked"));

    click(&mut ui, "kh-clear-certs-btn");
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
    click(&mut ui, "vault-delete-confirm-cancel");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.rd_certs.len()), 1);

    click(&mut ui, "kh-clear-certs-btn");
    click(&mut ui, "vault-delete-confirm-submit");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.rd_certs.is_empty()));
    assert!(KnownRemoteDesktopCertStore::for_profile(dir.path()).list().is_empty());
    assert!(ToastHub::global().snapshot().iter().any(|t| t.message == "Cleared 1 remote desktop certificates"));
    app.quit();
}

#[::core::prelude::v1::test]
fn known_host_convert_to_host_persists_uuid_and_hides_convert_until_host_deleted() {
    use std::collections::BTreeMap;

    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.known_hosts.push(KnownHost {
        id: "kh-conv-ui".into(),
        hostname: "app.internal".into(),
        port: 2222,
        key_type: "ssh-ed25519".into(),
        public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl".into(),
        fingerprint: Some("+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU".into()),
        discovered_at: 1000,
        last_seen: Some(1000),
        converted_to_host_id: None,
        order: None,
        extras: BTreeMap::new(),
    });
    vault.replace_payload(payload).unwrap();
    drop(vault);

    let (app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_nav_section = VaultNavSection::KnownHosts;
            cx.notify();
        });
        w.render_frame(cx);
    });

    assert!(ui.debug_bounds("kh-conv-kh-conv-ui").is_some());
    click(&mut ui, "kh-conv-kh-conv-ui");
    assert!(ui.debug_bounds("kh-conv-kh-conv-ui").is_none());

    let created_id = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.ungrouped_hosts.len(), 1);
        let h = &s.ungrouped_hosts[0];
        assert!(!h.id.starts_with("host-kh-"));
        let parsed = uuid::Uuid::parse_str(&h.id).expect("real UUID");
        assert_eq!(parsed.get_version(), Some(uuid::Version::Random));
        assert_eq!(h.hostname, "app.internal");
        assert_eq!(h.port, 2222);
        h.id.clone()
    });

    let disk = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    assert_eq!(disk.payload().hosts.len(), 1);
    assert_eq!(disk.payload().hosts[0].id, created_id);
    assert_eq!(disk.payload().hosts[0].ssh_input_compatibility, Some(false));
    assert_eq!(
        disk.payload().known_hosts[0].converted_to_host_id.as_deref(),
        Some(created_id.as_str())
    );
    drop(disk);

    // Deleting the converted host re-enables conversion on the KnownHost card.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.delete_hosts_by_id(&[created_id]).unwrap();
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Hosts), w, cx);
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::KnownHosts), w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("kh-conv-kh-conv-ui").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn known_host_scan_system_sets_scanning_state_and_emits_parity_toasts() {
    use crate::shell::ui_test_support::offline_window as window;
    let dir = tempfile::tempdir().unwrap();
    let sys_kh = dir.path().join("system_known_hosts");
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    app.update(|cx| {
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        cx.set_global(FixtureSystemKnownHostsPaths(vec![sys_kh.clone()]));
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_nav_section = VaultNavSection::KnownHosts;
            cx.notify();
        });
        w.render_frame(cx);
    });

    // 0. While is_scanning is true, Scan System renders disabled and ignores clicks.
    let toasts_before = ToastHub::global().snapshot().len();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.known_hosts.is_scanning = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "kh-scan-btn");
    assert_eq!(ToastHub::global().snapshot().len(), toasts_before);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.known_hosts.is_scanning = false;
            s.scan_system_known_hosts(cx);
            assert!(s.vault_subpages.known_hosts.is_scanning);
            // Re-entrant scan while already scanning is a no-op.
            s.scan_system_known_hosts(cx);
            assert!(s.vault_subpages.known_hosts.is_scanning);
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "scanNoFile finished", |ui| {
        ui.read(|cx| !shell.read(cx).vault_subpages.known_hosts.is_scanning)
    });
    assert!(ToastHub::global().snapshot().iter().any(|t| {
        t.kind == crate::chrome::overlays::ToastKind::Info
            && t.message == "No system known_hosts file found."
    }));

    // 1. Missing file via button click -> scanNoFile info toast
    let before_missing = ToastHub::global().snapshot().len();
    click(&mut ui, "kh-scan-btn");
    wait(&mut ui, "button scanNoFile finished", |ui| {
        ui.read(|cx| !shell.read(cx).vault_subpages.known_hosts.is_scanning)
            && ToastHub::global().snapshot().len() > before_missing
    });
    assert!(ToastHub::global().snapshot()[before_missing..].iter().any(|t| {
        t.kind == crate::chrome::overlays::ToastKind::Info
            && t.message == "No system known_hosts file found."
    }));

    // 2. Comments / directives only -> scanNoEntries info toast
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
    std::fs::write(&sys_kh, format!("# comment\n@revoked old.test {key}\n")).unwrap();
    let before_entries = ToastHub::global().snapshot().len();
    click(&mut ui, "kh-scan-btn");
    wait(&mut ui, "scanNoEntries finished", |ui| {
        ui.read(|cx| !shell.read(cx).vault_subpages.known_hosts.is_scanning)
            && ToastHub::global().snapshot().len() > before_entries
    });
    assert!(ToastHub::global().snapshot()[before_entries..].iter().any(|t| {
        t.kind == crate::chrome::overlays::ToastKind::Info
            && t.message == "No usable entries found in known_hosts."
    }));

    // 3. Valid host + filtered public host -> scanImported success toast
    let mut bytes = format!("\u{feff}prod.internal {key} legacy-").into_bytes();
    bytes.push(0xff);
    bytes.extend_from_slice(format!("\ngithub.com {key}\n").as_bytes());
    std::fs::write(&sys_kh, bytes).unwrap();
    let before_import = ToastHub::global().snapshot().len();
    click(&mut ui, "kh-scan-btn");
    wait(&mut ui, "scanImported finished", |ui| {
        ui.read(|cx| !shell.read(cx).vault_subpages.known_hosts.is_scanning)
            && ToastHub::global().snapshot().len() > before_import
    });
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.ssh_hosts.len()), 1);
    assert!(ToastHub::global().snapshot()[before_import..].iter().any(|t| {
        t.kind == crate::chrome::overlays::ToastKind::Success
            && t.message == "Imported 1 new hosts."
    }));

    assert!(ToastHub::global().snapshot()[before_import..].iter().any(|t| {
        t.kind == crate::chrome::overlays::ToastKind::Info
            && t.message == "Public service entries skipped: 1."
    }));

    // 4. Re-scan same file -> scanNoNew info toast
    let before_dupe = ToastHub::global().snapshot().len();
    click(&mut ui, "kh-scan-btn");
    wait(&mut ui, "scanNoNew finished", |ui| {
        ui.read(|cx| !shell.read(cx).vault_subpages.known_hosts.is_scanning)
            && ToastHub::global().snapshot().len() > before_dupe
    });
    assert!(ToastHub::global().snapshot()[before_dupe..].iter().any(|t| {
        t.kind == crate::chrome::overlays::ToastKind::Info
            && t.message == "No new hosts found."
    }));
    app.quit();
}

#[core::prelude::v1::test]
fn rdp_cert_revocation_in_known_hosts_revokes_runtime_cert_store() {
    use crate::chrome::remote_desktop_pane::known_certs::{
        app_known_certs, CertProtocol, FixtureCertificateStore, KnownRemoteDesktopCertStore,
        RemoteDesktopCertVerificationResult,
    };
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(dir.path());

    let fp = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
    ui.update(|_, cx| {
        cx.set_global(FixtureCertificateStore(parking_lot::RwLock::new(
            KnownRemoteDesktopCertStore::in_memory(),
        )));
        app_known_certs(cx)
            .write()
            .trust(CertProtocol::Rdp, "rdp.example.test", 3389, fp, None, None, None, None, 100);
        assert!(matches!(
            app_known_certs(cx).read().verify(CertProtocol::Rdp, "rdp.example.test", 3389, fp),
            RemoteDesktopCertVerificationResult::Trusted { .. }
        ));
        app_known_certs(cx).write()
            .trust(CertProtocol::Vnc, "rdp.example.test", 3389, fp, None, None, None, None, 101).unwrap();
        shell.update(cx, |s, cx| {
            s.refresh_desktop_certificates(cx);
            assert_eq!(s.vault_subpages.known_hosts.rd_certs.len(), 2);
            assert!(s.apply_known_hosts_action(
                &KnownHostsAction::DeleteRdCert("rdp:rdp.example.test:3389".into()),
                cx,
            ));
        });
        assert!(
            matches!(
                app_known_certs(cx).read().verify(CertProtocol::Rdp, "rdp.example.test", 3389, fp),
                RemoteDesktopCertVerificationResult::FirstSeen
            ),
            "revoking in Known Hosts must immediately revoke runtime RDP trust"
        );
        assert!(matches!(
            app_known_certs(cx).read().verify(CertProtocol::Vnc, "rdp.example.test", 3389, fp),
            RemoteDesktopCertVerificationResult::Trusted { .. }
        ), "a different protocol at the same endpoint remains trusted");
    });
    app.quit();
}

#[core::prelude::v1::test]
fn known_hosts_silent_auto_import_on_first_mount_respects_setting() {
    use crate::shell::ui_test_support::offline_window as window;
    let dir = tempfile::tempdir().unwrap();
    let kh_file = dir.path().join("system_known_hosts");
    std::fs::write(
        &kh_file,
        "autoimport.example.test ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    )
    .unwrap();

    // 1) Enabled by default -> visiting KnownHosts silently imports system known_hosts once
    let (app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        cx.set_global(FixtureSystemKnownHostsPaths(vec![kh_file.clone()]));
        shell.update(cx, |s, cx| {
            assert!(s.vault_subpages.known_hosts.ssh_hosts.is_empty());
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::KnownHosts),
                w,
                cx,
            );
        });
        w.render_frame(cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.ssh_hosts.is_empty()) {
        ui.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out waiting for silent known_hosts auto-import"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.known_hosts_auto_imported);
        assert!(s
            .vault_subpages
            .known_hosts
            .ssh_hosts
            .iter()
            .any(|h| h.hostname == "autoimport.example.test"));
        assert!(s
            .trusted_host_keys
            .lookup("autoimport.example.test", 22, "ssh-ed25519")
            .is_some());
    });
    app.quit();

    // 2) Disabled via autoImportKnownHosts = false -> visiting KnownHosts skips auto-import
    let dir2 = tempfile::tempdir().unwrap();
    {
        let mut sr = SettingsRuntime::open_in_dir(dir2.path().to_path_buf()).unwrap();
        sr.update_settings(|cfg| {
            cfg.extras.insert(
                "appearancePrefs".into(),
                serde_json::json!({ "autoImportKnownHosts": false }),
            );
        })
        .unwrap();
    }
    let (app2, shell2, mut ui2) = window(dir2.path());
    ui2.update(|w, cx| {
        cx.set_global(FixtureSystemKnownHostsPaths(vec![kh_file.clone()]));
        shell2.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::KnownHosts),
                w,
                cx,
            );
        });
        w.render_frame(cx);
    });
    ui2.run_until_parked();
    ui2.read(|cx| {
        let s = shell2.read(cx);
        assert!(!s.known_hosts_auto_imported);
        assert!(s.vault_subpages.known_hosts.ssh_hosts.is_empty());
    });
    app2.quit();
}

fn known_hosts_toggle(root: &std::path::Path, enabled: bool) {
    SettingsRuntime::open_in_dir(root.to_owned())
        .unwrap()
        .update_settings(|settings| {
            settings.extras.insert(
                "appearancePrefs".into(),
                serde_json::json!({"autoImportKnownHosts":enabled}),
            );
        })
        .unwrap();
}

const SYNTHETIC_KNOWN_HOST: &str = "fixture.invalid ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f\n";

#[::core::prelude::v1::test]
fn known_hosts_silent_auto_import_after_first_visit_and_cross_window_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test_hosts");
    std::fs::write(&path, SYNTHETIC_KNOWN_HOST).unwrap();
    known_hosts_toggle(dir.path(), false);
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(dir.path());
    ui.update(|w, cx| {
        assert!(system_known_hosts_paths(cx).is_empty());
        cx.set_global(FixtureSystemKnownHostsPaths(vec![path.clone()]));
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::KnownHosts),
                w,
                cx,
            );
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Hosts), w, cx);
            assert!(!s.known_hosts_auto_imported);
        });
    });
    known_hosts_toggle(dir.path(), true);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.last_settings_mtime = None;
            s.sync_settings_from_disk(cx);
            assert!(s.known_hosts_auto_imported);
        })
    });
    wait(&mut ui, "deferred known_hosts", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .trusted_host_keys
                .lookup("fixture.invalid", 22, "ssh-ed25519")
                .is_some()
        })
    });
    std::fs::write(&path, SYNTHETIC_KNOWN_HOST.replace("fixture", "second")).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::KnownHosts),
                w,
                cx,
            );
        })
    });
    ui.run_until_parked();
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .payload()
            .known_hosts
            .len()),
        1
    );
}

#[::core::prelude::v1::test]
fn known_hosts_silent_auto_import_rechecks_disabled_locked_and_stale_profiles() {
    let dir = tempfile::tempdir().unwrap();
    known_hosts_toggle(dir.path(), true);
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(dir.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let epoch = s.app_lock_runtime.read(cx).version();
            assert!(s.auto_import_known_hosts_enabled());
            s.finish_auto_known_hosts_scan(
                &dir.path().join("other"),
                epoch,
                SYNTHETIC_KNOWN_HOST,
                cx,
            );
            s.finish_auto_known_hosts_scan(dir.path(), epoch + 1, SYNTHETIC_KNOWN_HOST, cx);
            s.app_locked = true;
            s.finish_auto_known_hosts_scan(dir.path(), epoch, SYNTHETIC_KNOWN_HOST, cx);
            s.app_locked = false;
            known_hosts_toggle(dir.path(), false);
            assert!(!s.auto_import_known_hosts_enabled());
            s.finish_auto_known_hosts_scan(dir.path(), epoch, SYNTHETIC_KNOWN_HOST, cx);
            assert!(s
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .known_hosts
                .is_empty());
            assert!(s
                .trusted_host_keys
                .lookup("fixture.invalid", 22, "ssh-ed25519")
                .is_none());
            std::fs::write(dir.path().join("settings.json"), b"{").unwrap();
            assert!(!s.auto_import_known_hosts_enabled());
        })
    });
}

#[::core::prelude::v1::test]
fn known_hosts_silent_auto_import_opt_out_still_allows_manual_scan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture");
    std::fs::write(&path, SYNTHETIC_KNOWN_HOST).unwrap();
    known_hosts_toggle(dir.path(), false);
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(dir.path());
    ui.update(|w, cx| {
        cx.set_global(FixtureSystemKnownHostsPaths(vec![path]));
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::KnownHosts),
                w,
                cx,
            );
            assert!(!s.known_hosts_auto_imported);
            s.scan_system_known_hosts(cx);
        });
    });
    wait(&mut ui, "manual known_hosts", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .trusted_host_keys
                .lookup("fixture.invalid", 22, "ssh-ed25519")
                .is_some()
        })
    });
    assert!(!ui.read(|cx| shell.read(cx).known_hosts_auto_imported));
}

#[::core::prelude::v1::test]
fn known_hosts_silent_auto_import_stays_local_while_explicit_proxy_clear_exports() {
    let dir = tempfile::tempdir().unwrap();
    known_hosts_toggle(dir.path(), false);
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings
        .update_local_ui("explicitCloudPreferences", |set: &mut Vec<String>| {
            set.push("defaultProxyProfileId".into())
        })
        .unwrap();
    let mut wire = netcatty_domain::models::SyncPayload::default();
    wire.raw_settings_json = Some(serde_json::json!({"defaultProxyProfileId":"previous"}));
    settings.export_cloud_preferences(&mut wire).unwrap();
    let prefs = wire.raw_settings_json.unwrap();
    assert_eq!(prefs["defaultProxyProfileId"], "");
    assert!(prefs.get("appearancePrefs").is_none());
    assert!(prefs.get("autoImportSystemKnownHosts").is_none());
}

#[core::prelude::v1::test]
fn desktop_pin_rotation_invalidates_open_revoke_and_failed_write_keeps_trust() {
    use crate::chrome::remote_desktop_pane::known_certs::{
        app_known_certs, CertProtocol::Vnc, RemoteDesktopCertVerificationResult::Trusted,
    };
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let pin = |cx: &App, fingerprint: &str| {
        app_known_certs(cx).write().trust(
            Vnc, "::1", 3389, fingerprint, Some("CN=Lab".into()), Some("Issuer".into()),
            None, Some("2030-01-01".into()), 50,
        ).unwrap();
    };
    ui.update(|w, cx| {
        pin(cx, &"aabb".repeat(16));
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_nav_section = VaultNavSection::KnownHosts;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "kh-tab-switcher-rdp");
    click(&mut ui, "rdc-del-vnc:::1:3389");
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_some());
    ui.update(|w, cx| {
        pin(cx, &"ccdd".repeat(16));
        cx.refresh_windows();
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-delete-confirm-dialog").is_none());
    let file = root.path().join("known_remote_desktop_certs.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    for trigger in ["rdc-del-vnc:::1:3389", "kh-clear-certs-btn"] {
        click(&mut ui, trigger);
        click(&mut ui, "vault-delete-confirm-submit");
        ui.read(|cx| {
            let rows = &shell.read(cx).vault_subpages.known_hosts.rd_certs;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].sha256, ["CC:DD"; 16].join(":"));
            assert!(matches!(app_known_certs(cx).read().verify(Vnc, "::1", 3389, &"CCDD".repeat(16)), Trusted { .. }));
        });
    }
    app.quit();
}
