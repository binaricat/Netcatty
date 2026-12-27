use super::*;
use crate::chrome::vault::keychain::{KeychainAside, is_keychain_export_disabled};

impl NetcattyShell {
    pub(super) fn export_key_to_selected_host(
        &mut self,
        key_id: &str,
        host_id: &str,
        cx: &mut Context<Self>,
    ) {
        let state = &self.vault_subpages.keychain;
        let Some(key) = state.keys.iter().find(|key| key.id == key_id) else {
            return;
        };
        let public_key = key.public_key.trim().to_owned();
        if state.export_host.as_deref() != Some(host_id)
            || is_keychain_export_disabled(
                Some(host_id),
                &state.export_location,
                &state.export_filename,
                Some(&public_key),
                state.is_exporting,
            )
        {
            return;
        }
        let custom_script = (state.export_script
            != crate::chrome::vault::keychain::DEFAULT_EXPORT_SCRIPT)
            .then(|| state.export_script.clone());
        let directory = state.export_location.clone();
        let filename = state.export_filename.clone();
        let Some(mut host) = self
            .host_by_id(host_id)
            .filter(|h| !matches!(h.protocol, HostProtocol::Serial | HostProtocol::Local | HostProtocol::Plugin))
            .cloned()
        else {
            self.vault_subpages.keychain.status_banner =
                Some("The selected host is no longer available.".into());
            cx.notify();
            return;
        };
        host.protocol = HostProtocol::Ssh;
        let session_id = format!("export-key:{host_id}:{key_id}");
        let Some(TerminalLaunchSpec::Ssh(config)) =
            self.terminal_launch_for_host(&session_id, &host, self.resolve_host_password(host_id))
        else {
            self.vault_subpages.keychain.status_banner =
                Some("Could not resolve the selected host's connection settings.".into());
            cx.notify();
            return;
        };
        let label = host.label;
        let host_id = host_id.to_owned();
        let key_id = key_id.to_owned();
        let original_identity = self.vault_runtime.as_ref().and_then(|vault| {
            vault
                .payload()
                .hosts
                .iter()
                .find(|h| h.id == host_id)
                .and_then(|h| h.identity_id.clone())
                .filter(|v| !v.is_empty())
        });
        let exported_public_key = public_key.clone();
        let host_keys = self.workspace_controller.sessions.host_key_store();
        let executor = TokioRuntime::handle(cx);
        let (events_tx, events_rx) = async_channel::unbounded();
        let (dialogs_tx, dialogs_rx) = async_channel::unbounded();
        executor.spawn(crate::runtime::sftp_runtime::forward_ssh_challenges(
            events_rx,
            dialogs_tx,
            SftpPaneSide::Left,
            host_id.clone(),
        ));
        cx.spawn(async move |this, cx| {
            while let Ok(event) = dialogs_rx.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        LiveSftpController::apply_runtime_event(shell.port_auth.state_mut(), event);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let form_rev = state.form_rev;
        self.vault_subpages.keychain.is_exporting = true;
        self.vault_subpages.keychain.status_banner = Some(
            crate::chrome::i18n::Messages::current(cx)
                .text("keychain.export.exporting")
                .to_owned(),
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move {
                    netcatty_transport::ssh::export_public_key_with_events(
                        &config, host_keys, &public_key, &directory, &filename, custom_script.as_deref(), events_tx,
                    ).await
                })
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = this.update(cx, |shell, cx| {
                let attachment = result.as_ref().ok().map(|_| {
                    let vault = shell.vault_runtime.as_mut().ok_or_else(|| "The vault is closed.".to_owned())?;
                    vault.attach_exported_key(&host_id, &key_id, &exported_public_key, original_identity.as_deref())
                        .map_err(|e| e.to_string())?;
                    if let Some(host) = vault.payload().hosts.iter().find(|h| h.id == host_id) {
                        if let Some(row) = shell.ungrouped_hosts.iter_mut().chain(
                            shell.groups.iter_mut().flat_map(|g| g.hosts.iter_mut())
                        ).find(|h| h.id == host_id) {
                            *row = crate::runtime::vault_runtime::domain_host_to_ui(host);
                        }
                    }
                    let records = vault.to_ui_subpages().keychain;
                    let page = &mut shell.vault_subpages.keychain;
                    page.keys = records.keys;
                    page.identities = records.identities;
                    page.identity_linked_key_ids = records.identity_linked_key_ids;
                    Ok::<(), String>(())
                });
                let state = &mut shell.vault_subpages.keychain;
                state.is_exporting = false;
                let messages = crate::chrome::i18n::Messages::current(cx);
                let (message, success) = match (result, attachment) {
                    (Ok(_), Some(Err(reason))) => {
                        (messages.format("keychain.export.failedMessage", &[("error", &format!("The public key is on {label}, but its login settings could not be updated: {reason}"))]), false)
                    }
                    (Ok(_), _) => {
                        if state.form_rev == form_rev
                            && matches!(state.aside, Some(KeychainAside::ExportToHost(_)))
                        {
                            state.apply(crate::chrome::vault::keychain::KeychainAction::CloseAside);
                            crate::chrome::vault::keychain::clear_keychain_form(shell.input_owner, cx);
                        }
                        (messages.format("keychain.export.successMessage", &[("host", &label)]), true)
                    }
                    (Err(error), _) => (messages.format("keychain.export.failedMessage", &[("error", &error)]), false),
                };
                if success {
                    toast_success(message.clone(), Some(messages.text("keychain.export.successTitle").into()));
                } else {
                    toast_error(message.clone(), Some(messages.text("keychain.export.failedTitle").into()));
                }
                state.status_banner = Some(message);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
mod tests {
    mod loopback;
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    #[ignore = "requires the disposable OpenSSH export fixture"]
    fn exported_key_window_writes_selected_remote_file_and_attaches_the_saved_key() {
        let fixture =
            std::path::PathBuf::from(std::env::var_os("NETCATTY_KEY_EXPORT_FIXTURE").unwrap());
        let settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture.join("settings.json")).unwrap()).unwrap();
        let port = u16::try_from(settings["port"].as_u64().unwrap()).unwrap();
        exercise_export(&fixture, Some(port));
    }

    #[::core::prelude::v1::test]
    fn export_window_to_authenticated_ssh_peer() {
        let fixture = tempfile::tempdir().unwrap();
        exercise_export(fixture.path(), None);
    }

    fn exercise_export(fixture: &std::path::Path, port: Option<u16>) {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let generated = vault
            .generate_ssh_key("Export this public key", DomainKeyType::Ed25519, None)
            .unwrap()
            .key;
        let peer = port.is_none().then(|| {
            loopback::Fixture::start(fixture, generated.public_key.as_deref().unwrap())
        });
        let port = port.unwrap_or_else(|| peer.as_ref().unwrap().port);
        let mut payload = vault.payload().clone();
        payload.keys.push(serde_json::from_value(serde_json::json!({
            "id":"bootstrap","label":"Existing login","type":"ED25519","source":"reference","category":"key",
            "filePath":fixture.join("bootstrap"),"privateKey":"","created":0
        })).unwrap());
        payload.hosts.push(serde_json::from_value(serde_json::json!({
            "id":"export-test","hostname":"127.0.0.1","label":"Isolated export server","username":"testuser",
            "port":port,"protocol":"ssh","authMethod":"key","identityFileId":"bootstrap"
        })).unwrap());
        payload.identities.push(serde_json::from_value(serde_json::json!({
            "id":"shared-login","label":"Existing identity","username":"testuser","authMethod":"key","keyId":"bootstrap","created":0
        })).unwrap());
        payload.hosts.push(serde_json::from_value(serde_json::json!({
            "id":"custom-export","hostname":"127.0.0.1","label":"Second login","username":"testuser","port":port,"protocol":"ssh","identityId":"shared-login"
        })).unwrap());
        vault.replace_payload(payload).unwrap();
        let public = std::fs::read_to_string(fixture.join("server.pub")).unwrap();
        let fingerprint = netcatty_domain::WebCryptoCompatibleCrypto::openssh_sha256_fingerprint(
            public.split_whitespace().nth(1).unwrap(),
        )
        .unwrap();
        let (app, shell, mut ui) = window(profile.path());
        let handle = ui.update(|w, _| w.window_handle());
        app.simulate_window_resize(handle, size(px(1260.), px(1050.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_nav_section = VaultNavSection::Keychain;
                let page = &mut s.vault_subpages.keychain;
                let index = page.keys.iter().position(|k| k.id == generated.id).unwrap();
                page.apply(KeychainAction::OpenAside(KeychainAside::ExportToHost(
                    index,
                )));
                page.apply(KeychainAction::SetExportLocation("Export 春".into()));
                page.apply(KeychainAction::SetExportFilename("chosen key".into()));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "keychain-export-select-host-link");
        click(&mut ui, "vault-choose-host-export-test");
        click(&mut ui, "keychain-confirm-export");
        let wait = |ui: &mut VisualTestContext, until_prompt: bool, step: &str| {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                ui.cx
                    .background_executor
                    .advance_clock(Duration::from_millis(30));
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                if ui.read(|cx| {
                    let app = shell.read(cx);
                    if until_prompt {
                        app.port_auth.visible_modal().is_some()
                    } else {
                        !app.vault_subpages.keychain.is_exporting
                    }
                }) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "export {step} did not settle; state {:?}", ui.read(|cx|{let page=&shell.read(cx).vault_subpages.keychain; (page.is_exporting, page.status_banner.clone(), page.export_host.clone())})
                );
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        let dismiss_export_notice = |ui: &mut VisualTestContext| {
            // The original bottom-right toast overlaps this form's bottom action.
            let banner=ui.read(|cx|shell.read(cx).vault_subpages.keychain.status_banner.clone()).unwrap();
            let notice=ToastHub::global().snapshot().into_iter().find(|notice|notice.message==banner).expect("export notice");
            ui.cx.background_executor.advance_clock(Duration::from_millis(250));
            ui.run_until_parked();
            ui.update(|w,cx|w.render_frame(cx));
            click(ui,Box::leak(format!("toast-close-{}",notice.id).into_boxed_str()));
            assert!(!ToastHub::global().snapshot().iter().any(|t|t.id==notice.id));
        };
        wait(&mut ui, true, "first fingerprint");
        ui.read(|cx| assert!(matches!(shell.read(cx).port_auth.visible_modal(),
            Some(SftpModalState::HostKeyVerification{fingerprint:value,progress_logs,..}) if value==&fingerprint && !progress_logs.is_empty())));
        click(&mut ui, "sftp-host-key-reject");
        wait(&mut ui, false, "rejection");
        dismiss_export_notice(&mut ui);
        assert_eq!(
            vault.reopen().unwrap().payload().hosts[0]
                .identity_file_id
                .as_deref(),
            Some("bootstrap")
        );
        click(&mut ui, "keychain-confirm-export");
        wait(&mut ui, true, "retry fingerprint");
        click(&mut ui, "sftp-host-key-save");
        wait(&mut ui, false, "accepted login");
        dismiss_export_notice(&mut ui);
        ui.read(|cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            assert!(page.aside.is_none(), "{:?}", page.status_banner);
            assert_eq!(
                page.keys
                    .iter()
                    .find(|k| k.id == generated.id)
                    .unwrap()
                    .used_by_hosts,
                1
            );
        });
        let reopened = vault.reopen().unwrap();
        let host = reopened
            .payload()
            .hosts
            .iter()
            .find(|h| h.id == "export-test")
            .unwrap();
        assert_eq!(
            host.identity_file_id.as_deref(),
            Some(generated.id.as_str())
        );
        ui.update(|w,cx| {
            shell.update(cx, |s,cx| {
                let page = &mut s.vault_subpages.keychain;
                let idx = page.keys.iter().position(|k| k.id==generated.id).unwrap();
                page.apply(KeychainAction::OpenAside(KeychainAside::ExportToHost(idx)));
                page.apply(KeychainAction::SetExportLocation("Export 春".into()));
                page.apply(KeychainAction::SetExportFilename("owner's choice".into()));
                page.apply(KeychainAction::SetExportScript("printf denied; exit 7".into()));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "keychain-export-select-host-link");
        click(&mut ui, "vault-choose-host-custom-export");
        click(&mut ui, "keychain-confirm-export");
        wait(&mut ui, false, "failed custom script");
        ui.read(|cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            assert!(page.aside.is_some());
            assert!(page.status_banner.as_deref().is_some_and(|message| message.contains("denied")));
        });
        assert_eq!(
            vault.reopen().unwrap().payload().identities.iter()
                .find(|i| i.id == "shared-login").unwrap().key_id.as_deref(),
            Some("bootstrap")
        );
        dismiss_export_notice(&mut ui);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let page = &mut s.vault_subpages.keychain;
                page.apply(KeychainAction::SetExportScript(r#"printf '%s\n' "$3" > "$HOME/$1/$2" && printf 'custom ran' > "$HOME/export-marker""#.into()));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "keychain-confirm-export");
        wait(&mut ui, false, "custom script");
        ui.read(|cx| {
            assert!(
                shell.read(cx).vault_subpages.keychain.aside.is_none(),
                "{:?}",
                shell.read(cx).vault_subpages.keychain.status_banner
            )
        });
        assert_eq!(
            vault
                .reopen()
                .unwrap()
                .payload()
                .identities
                .iter()
                .find(|i| i.id == "shared-login")
                .unwrap()
                .key_id
                .as_deref(),
            Some(generated.id.as_str())
        );
        if let Some(peer) = peer {
            peer.verify(generated.public_key.as_deref().unwrap());
        }
        std::fs::write(fixture.join("expected.pub"), generated.public_key.unwrap()).unwrap();
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn nested_keychain_host_returns_to_filtered_picker() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        for id in ["east", "west"] {
            vault.upsert_host(serde_json::from_value(serde_json::json!({
                "id":id, "label":id, "hostname":"fixture.invalid", "protocol":"ssh", "group":"Region/Inner"
            })).unwrap()).unwrap();
        }
        let (app, shell, mut ui) = window(profile.path());
        let handle = ui.update(|w, _| w.window_handle());
        app.simulate_window_resize(handle, size(px(1260.), px(1250.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_nav_section = VaultNavSection::Keychain;
                let page = &mut s.vault_subpages.keychain;
                page.keys.push(crate::chrome::vault::keychain::SshKeyEntry {
                    category: netcatty_domain::models::KeyCategory::Key,
                    id: "mock".into(), label: "fixture".into(), key_type: "fixture".into(),
                    fingerprint: String::new(), public_key: String::new(), has_passphrase: false,
                    is_fido2: false, resident: false, used_by_hosts: 0,
                });
                page.apply(KeychainAction::OpenAside(KeychainAside::ExportToHost(0)));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "keychain-export-select-host-link");
        click(&mut ui, "snippet-target-path-Region");
        click(&mut ui, "snippet-target-path-Region/Inner");
        assert!(ui.debug_bounds("vault-choose-host-west").is_some());
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.export_picker_revision;
            UiInputRegistry::focus(&format!("snippet-target-query-keychain-export-{rev}"), w, cx);
            w.input("east", cx);
        });
        ui.update(|w, cx| w.render_frame(cx));
        for save in [false, true] {
            click(&mut ui, "snippet-target-new-host");
            assert!(ui.debug_bounds("host-aside-save-footer").is_some());
            assert!(ui.debug_bounds("snippet-target-scroll").is_none());
            ui.read(|cx| assert!(shell.read(cx).aside_group.is_empty()));
            if save {
                ui.update(|w, cx| {
                    shell.read(cx).aside_hostname_input.clone().update(cx, |field, cx| {
                        field.set_value("new.invalid", w, cx)
                    });
                    w.render_frame(cx);
                });
                click(&mut ui, "host-aside-save-footer");
            } else {
                click(&mut ui, "host-details-panel-close");
            }
            assert!(ui.debug_bounds("host-aside-save-footer").is_none());
            assert!(ui.debug_bounds("snippet-target-crumb-Region/Inner").is_some());
            assert!(ui.debug_bounds("vault-choose-host-east").is_some());
            assert!(ui.debug_bounds("vault-choose-host-west").is_none());
            let saved = vault.reopen().unwrap();
            assert_eq!(saved.payload().hosts.len(), 2 + usize::from(save));
            if save {
                let host = saved.payload().hosts.iter().find(|h| h.hostname == "new.invalid").unwrap();
                assert!(host.group.as_deref().unwrap_or_default().is_empty());
            }
        }
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn key_picker_distinguishes_duplicate_names_and_keeps_form_on_connection_failure() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let first = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let chosen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        for (id, protocol, port) in [
            ("one", "ssh", first.local_addr().unwrap().port()),
            ("two", "ssh", chosen.local_addr().unwrap().port()),
            ("local", "local", 0),
            ("serial", "serial", 0),
        ] {
            vault.upsert_host(serde_json::from_value(serde_json::json!({
                "id":id,"label":"Same label","protocol":protocol,"hostname":"127.0.0.1","port":port,"username":"fixture",
                "group": (id == "two").then_some("Region/Inner"),
                "notes": (id == "two").then_some("上海机房")
            })).unwrap()).unwrap();
        }
        vault
            .generate_ssh_key("temporary local fixture", DomainKeyType::Ed25519, None)
            .unwrap();
        let (app, shell, mut ui) = window(profile.path());
        let handle = ui.update(|w, _| w.window_handle());
        app.simulate_window_resize(handle, size(px(1260.), px(1250.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_nav_section = VaultNavSection::Keychain;
                s.vault_subpages
                    .keychain
                    .apply(KeychainAction::OpenAside(KeychainAside::ExportToHost(0)));
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "keychain-export-select-host-link");
        assert!(ui.debug_bounds("vault-choose-host-one").is_some());
        assert!(ui.debug_bounds("vault-choose-host-two").is_some());
        assert!(ui.debug_bounds("vault-choose-host-local").is_none());
        assert!(ui.debug_bounds("vault-choose-host-serial").is_none());
        click(&mut ui, "snippet-target-path-Region");
        assert!(ui.debug_bounds("vault-choose-host-one").is_none());
        click(&mut ui, "snippet-target-path-Region/Inner");
        click(&mut ui, "snippet-target-new-host");
        assert!(ui.debug_bounds("host-aside-save-footer").is_some());
        assert!(ui.debug_bounds("snippet-target-scroll").is_none());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.aside_hostname_input.update(cx, |field, cx| {
                    field.set_value("nested-fixture.invalid", w, cx)
                });
            });
            w.render_frame(cx);
        });
        click(&mut ui, "host-aside-save-footer");
        assert!(ui.debug_bounds("host-aside-save-footer").is_none());
        assert!(ui.debug_bounds("vault-choose-host-two").is_some());
        assert!(ui.debug_bounds("vault-choose-host-one").is_none());
        let reopened = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let created = reopened
            .payload()
            .hosts
            .iter()
            .find(|h| h.hostname == "nested-fixture.invalid")
            .unwrap();
        assert!(created.group.as_deref().unwrap_or_default().is_empty());
        click(&mut ui, "snippet-target-root");
        ui.update(|w, cx| {
            let rev = shell
                .read(cx)
                .vault_subpages
                .keychain
                .export_picker_revision;
            UiInputRegistry::focus(
                &format!("snippet-target-query-keychain-export-{rev}"),
                w,
                cx,
            );
            w.input("shanghaijifang", cx);
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("vault-choose-host-one").is_none());
        assert!(ui.debug_bounds("vault-choose-host-two").is_some());
        click(&mut ui, "vault-choose-host-two");
        assert!(ui.debug_bounds("vault-choose-host-two").is_none());
        ui.read(|cx| {
            assert_eq!(
                shell
                    .read(cx)
                    .vault_subpages
                    .keychain
                    .export_host
                    .as_deref(),
                Some("two")
            )
        });
        chosen.set_nonblocking(true).unwrap();
        first.set_nonblocking(true).unwrap();
        click(&mut ui, "keychain-confirm-export");
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut accepted = false;
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(30));
            ui.run_until_parked();
            if let Ok((stream, _)) = chosen.accept() {
                use std::io::{BufRead, BufReader};
                // Drain the client identification so closing yields EOF rather than a TCP reset.
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut identification = String::new();
                BufReader::new(stream).read_line(&mut identification).unwrap();
                assert!(identification.starts_with("SSH-2.0-"));
                accepted = true;
            }
            assert!(
                first.accept().is_err(),
                "contacted the first same-name host"
            );
            if ui.read(|cx| !shell.read(cx).vault_subpages.keychain.is_exporting) {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(accepted, "the selected endpoint received no connection");
        ui.read(|cx| {
            let state = &shell.read(cx).vault_subpages.keychain;
            assert!(matches!(state.aside, Some(KeychainAside::ExportToHost(0))));
            assert_eq!(state.keys[0].used_by_hosts, 0);
            let expected = crate::chrome::i18n::Messages::current(cx).format(
                "keychain.export.failedMessage",
                &[("error", "connection failed: Disconnected")],
            );
            assert_eq!(state.status_banner.as_ref(), Some(&expected));
        });
        app.quit();
    }
}
