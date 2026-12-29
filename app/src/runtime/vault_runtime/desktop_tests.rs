use super::*;
use std::time::Instant;

pub(crate) fn run(root: &Path, mode: &str, count: usize) {
    let exe = std::env::var_os("NETCATTY_TEST_ELECTRON").expect("Set NETCATTY_TEST_ELECTRON");
    let status = Command::new(exe)
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/runtime/electron/credentials.cjs"
        ))
        .arg("--use-mock-keychain")
        .arg(root)
        .arg(mode)
        .arg(count.to_string())
        .status()
        .unwrap();
    assert!(status.success());
}
pub(crate) fn open(root: &Path, local: &Path) -> VaultRuntime {
    let store = FileVaultStore::desktop_fixture(root, local.into(), true).unwrap();
    let secrets = store.vault_secrets(Arc::new(MemorySecretStore::default()));
    VaultRuntime::open_with_store(store, secrets).unwrap()
}
fn bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .unwrap()
        .map(|file| {
            let file = file.unwrap();
            if file.file_type().unwrap().is_dir() {
                bytes(&file.path())
            } else {
                file.metadata().unwrap().len()
            }
        })
        .sum()
}
fn compare_native(mut payload: SyncPayload) {
    use netcatty_domain::storage::{Device, ProfileSecrets};
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path();
    let system = Arc::new(MemorySecretStore::default());
    let start = || {
        let dev = Device::new(local.into(), system.clone());
        let store = FileVaultStore::with_device(local.into(), dev.clone());
        VaultRuntime::open_with_store(store, Arc::new(ProfileSecrets::new(dev, "vault"))).unwrap()
    };
    let count = payload.hosts.len();
    payload.snippets.clear();
    let mut vault = start();
    vault.replace_payload(payload).unwrap();
    drop(vault);
    let now = Instant::now();
    let mut vault = start();
    let elapsed = now.elapsed();
    let now = Instant::now();
    for _ in 0..5 {
        assert_eq!(
            vault.store.load_snapshot().unwrap().payload.hosts.len(),
            count
        );
    }
    let reload = now.elapsed() / 5;
    let mut host = vault.payload().hosts[0].clone();
    host.label = "更新后的主机名称 🐈".into();
    let now = Instant::now();
    vault.save_edited_host(host, None).unwrap();
    let rename = now.elapsed();
    let now = Instant::now();
    let exported = vault.cloud_payload().unwrap();
    let sync = now.elapsed();
    assert_eq!(exported.hosts[0].password.as_deref(), Some("demo-口令-1"));
    eprintln!("independent count={count} open={elapsed:?} reload={reload:?} rename={rename:?} sync_projection={sync:?} bytes={}",bytes(local));
}

fn assert_hosts_visible_without_credentials(root: &Path, local: &Path, count: usize) {
    let store = FileVaultStore::desktop_fixture(root, local.into(), false).unwrap();
    let payload = store.load_snapshot().unwrap().payload;
    assert_eq!(payload.hosts.len(), count);
    assert!(payload.hosts.iter().all(|host| host.password.is_none()));
    assert!(payload.keys.is_empty());
    let secrets = store.vault_secrets(Arc::new(MemorySecretStore::default()));
    assert!(matches!(
        secrets.get_secret("host:password:h0"),
        Err(DomainError::SecretStore(_))
    ));
}

fn exercise(count: usize) {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().canonicalize().unwrap();
    let root = path.as_path();
    let local = root;
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    run(root, "seed", count);
    let folder = root.join("Local Storage/leveldb");
    let before = bytes(&folder);
    assert_hosts_visible_without_credentials(root, local, count);
    assert!(!local.join("desktop-state.json").exists());
    let now = Instant::now();
    let mut vault = open(root, local);
    let elapsed = now.elapsed();
    assert_eq!(vault.payload().hosts.len(), count);
    assert_eq!(
        vault.load_secret("host:password:h0").unwrap().as_deref(),
        Some("demo-口令-1")
    );
    assert_eq!(vault.payload().keys[0].private_key, "synthetic-private-key");
    assert_eq!(
        vault.load_secret("key:k:passphrase").unwrap().as_deref(),
        Some("test-passphrase")
    );
    let now = Instant::now();
    for _ in 0..5 {
        assert_eq!(
            vault.store.load_snapshot().unwrap().payload.hosts.len(),
            count
        );
    }
    let reload = now.elapsed() / 5;
    let baseline = vault.portable_payload().unwrap();
    let mut host = vault.payload().hosts[0].clone();
    host.label = "更新后的主机名称 🐈".into();
    let now = Instant::now();
    vault.save_edited_host(host.clone(), None).unwrap();
    let rename = now.elapsed();
    assert_eq!(
        vault.portable_payload().unwrap().hosts[0]
            .password
            .as_deref(),
        Some("demo-口令-1")
    );
    vault
        .save_host_form_with_password(host, Some("修改的密码-2".into()))
        .unwrap();
    let now = Instant::now();
    let mut payload = vault.cloud_payload().unwrap();
    let sync = now.elapsed();
    assert_eq!(payload.hosts[0].password.as_deref(), Some("修改的密码-2"));
    assert_eq!(
        payload.keys[0].passphrase.as_deref(),
        Some("test-passphrase")
    );
    payload.keys[0].passphrase = Some("updated-test-passphrase".into());
    payload.keys[0].private_key = "changed-private-key".into();
    let uri = "otpauth://totp/fixture?secret=JBSWY3DPEHPK3PXP";
    payload.hosts[0].totp = Some(serde_json::from_value(serde_json::json!({"uri": uri})).unwrap());
    if count == 1 {
        use netcatty_domain::crypto::EncryptMeta;
        let crypto = WebCryptoCompatibleCrypto;
        let file = crypto
            .encrypt_payload_with_password(
                &payload,
                "test-cloud",
                EncryptMeta {
                    version: 1,
                    updated_at: 1700000000000,
                    device_id: "fixture".into(),
                    device_name: None,
                    app_version: "test".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap();
        assert!(!serde_json::to_string(&file)
            .unwrap()
            .contains("changed-private-key"));
        payload = crypto.decrypt_cloud_payload(&file, "test-cloud").unwrap();
    }
    if count == 1 {
        let mut removed = payload.clone();
        removed.keys.clear();
        vault.replace_payload(removed).unwrap();
        assert!(vault.load_secret("key:k:passphrase").unwrap().is_none());
    }
    vault.replace_payload(payload).unwrap();
    assert_eq!(
        vault.load_secret("key:k:passphrase").unwrap().as_deref(),
        Some("updated-test-passphrase")
    );
    if count == 1 {
        let mut extra = vault.payload().hosts[0].clone();
        extra.id = "extra".into();
        extra.label = "临时".into();
        vault
            .save_host_form_with_password(extra, Some("only-temporary".into()))
            .unwrap();
        assert_eq!(vault.store.load_snapshot().unwrap().payload.hosts.len(), 2);
        assert!(vault.delete_host("extra").unwrap());
        assert!(vault.load_secret("host:password:extra").unwrap().is_none());
    }
    drop(vault);
    let after = bytes(&folder);
    assert!(!local.join("desktop-state.json").exists());
    assert!(!local.join("desktop-state.pending").exists());
    let reopened = open(root, local);
    assert_eq!(reopened.payload().keys[0].private_key, "changed-private-key");
    assert_eq!(reopened.payload().hosts[0].totp.as_ref().unwrap().uri, uri);
    assert_eq!(reopened.payload().hosts[0].ssh_input_compatibility, None);
    assert_eq!(
        reopened.load_secret("key:k:passphrase").unwrap().as_deref(),
        Some("updated-test-passphrase")
    );
    assert_eq!(
        reopened.portable_payload().unwrap().hosts[0]
            .password
            .as_deref(),
        Some("修改的密码-2")
    );
    drop(reopened);
    run(root, "check", count);
    let returned = open(root, local);
    assert_eq!(
        returned.load_secret("host:password:h0").unwrap().as_deref(),
        Some("back-from-electron")
    );
    compare_native(baseline);
    eprintln!("desktop count={count} open={elapsed:?} reload={reload:?} rename={rename:?} sync_projection={sync:?} leveldb={before}->{after}");
}
#[test]
#[ignore = "requires the real Electron test runtime with its fake Keychain"]
fn encrypted_desktop_round_trip() {
    exercise(1);
    exercise(1000);
}

#[test]
#[ignore = "requires an active disposable Electron window"]
fn desktop_refuses_active_electron() {
    let profile = tempfile::tempdir().unwrap();
    let dir = profile.path();
    fs::write(dir.join("fixture-only"), "Netcatty").unwrap();
    let mut child = Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/runtime/electron/credentials.cjs"
        ))
        .arg("--use-mock-keychain")
        .arg(dir)
        .args(["hold", "1"])
        .spawn()
        .unwrap();
    for _ in 0..80 {
        if dir.join("running").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(dir.join("running").exists());
    let state = tempfile::tempdir().unwrap();
    let refused = FileVaultStore::desktop_fixture(dir, state.path().into(), true).is_err();
    fs::write(dir.join("release"), "").unwrap();
    assert!(child.wait().unwrap().success());
    assert!(refused);
    let reopened = open(dir, state.path());
    assert_eq!(reopened.payload().hosts.len(), 1);
}

/// Compare both engines to the actual TypeScript sources and open each other's
/// encrypted files. Test values stay on process pipes, never in the workspace.
fn exchange_cloud_files(input: SyncPayload) {
    use netcatty_domain::{
        convergent_sync::{
            envelope, legacy, mutations::apply_mutations, state::merge_convergent_sync_states,
        },
        crypto::EncryptMeta,
        models::SyncedFile,
        sync::merge_sync_payloads,
    };
    use serde_json::{json, Value};
    use std::{io::Write, process::Stdio};
    let crypto = WebCryptoCompatibleCrypto;
    let password = "fixture-cloud-only";
    let base = serde_json::to_value(&input).unwrap();
    let mut left = base.clone();
    let mut right = base.clone();
    left["settings"]["ai"]["providers"][0]["apiKey"] = json!("fixture-rotated");
    right["hosts"][0]["label"] = json!("other device");
    let ordinary = merge_sync_payloads(
        Some(&input),
        &serde_json::from_value(left.clone()).unwrap(),
        &serde_json::from_value(right.clone()).unwrap(),
        Default::default(),
    )
    .payload;
    let start = legacy::create_from_payload(&base, "source", 100).unwrap();
    let edit = |name, change: &Value, time| {
        apply_mutations(
            &start,
            name,
            &legacy::diff_legacy(&base, change).unwrap(),
            time,
        )
        .unwrap()
    };
    let merged =
        merge_convergent_sync_states(&edit("left", &left, 200), &edit("right", &right, 300))
            .unwrap();
    let mut multi = envelope::materialized_payload(&merged, &base, 400).unwrap();
    multi["convergentSync"] = envelope::encode(&merged, &multi).unwrap();
    let expected = [serde_json::to_value(ordinary).unwrap(), multi];
    let files: Vec<_> = expected
        .iter()
        .enumerate()
        .map(|(index, doc)| {
            let meta = EncryptMeta {
                version: 1,
                updated_at: 400,
                device_id: "gpui".into(),
                device_name: None,
                app_version: "test".into(),
                sync_schema_version: (index == 1).then_some(2),
            };
            crypto
                .encrypt_cloud_document_with_password(doc, password, meta)
                .unwrap()
        })
        .collect();
    let root = std::env::var_os("NETCATTY_TEST_ELECTRON_SOURCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let exe = PathBuf::from(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap());
            exe.ancestors().nth(3).unwrap().to_owned()
        });
    let mut child = Command::new("node")
        .current_dir(root)
        .args([
            "--import",
            "tsx",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/runtime/electron/sync-parity.mjs"
            ),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = json!({"base":base,"left":left,"right":right,"files":files});
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let sent: [SyncedFile; 2] = serde_json::from_slice(&output.stdout).unwrap();
    for (index, file) in sent.iter().enumerate() {
        assert!(!serde_json::to_string(file)
            .unwrap()
            .contains("fixture-rotated"));
        let doc = crypto.decrypt_cloud_document(file, password).unwrap();
        assert_eq!(doc["settings"], expected[index]["settings"]);
        assert_eq!(doc["hosts"][0]["label"], "other device");
        assert_eq!(doc["hosts"][0]["sshInputCompatibility"], false);
        assert_eq!(doc["hosts"][0]["fontFamily"], "pingfang-sc");
        assert_eq!(doc["hosts"][0]["singleChannelSsh"], false);
        assert_eq!(
            doc["settings"]["ai"]["providers"][0]["apiKey"],
            "fixture-rotated"
        );
        if index == 1 {
            assert_eq!(envelope::hydrate(&doc).unwrap(), merged);
        }
    }
}

#[test]
#[ignore = "requires Electron, Node and the Electron checkout with tsx"]
fn shared_ai_keys_and_both_sync_algorithms() {
    use crate::runtime::{settings_runtime::SettingsRuntime, web_search};
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().canonicalize().unwrap();
    let root = path.as_path();
    let local = root;
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    run(root, "seed-ai", 1);
    let mut vault = open(root, local);
    let mut prefs = SettingsRuntime::open_in_dir(local.into()).unwrap();
    assert_eq!(prefs.panel_position().unwrap().as_deref(), Some("right"));
    prefs.set_panel_position("bottom").unwrap();
    let ai = &prefs.settings().ai;
    assert_eq!(ai.active_provider_id.as_deref(), Some("primary"));
    assert_eq!(ai.active_model_id.as_deref(), Some("fixture-model-id"));
    assert!(ai.providers[0]["apiKey"]
        .as_str()
        .unwrap()
        .starts_with("enc:v1:"));
    let before = vault.cloud_payload().unwrap();
    let info = &before.raw_settings_json.as_ref().unwrap()["ai"];
    assert_eq!(info["providers"][0]["apiKey"], "fixture-model");
    assert_eq!(
        info["providers"][0]["customHeaders"]["X-Auth"],
        "fixture-header"
    );
    assert_eq!(info["webSearchConfig"]["apiKey"], "fixture-search");
    let key = vault.seal_ai_credential("fixture-new-model").unwrap();
    let header = vault.seal_ai_credential("fixture-new-header").unwrap();
    prefs
        .update_settings(|s| {
            s.ai.providers[0]["apiKey"] = json!(key);
            s.ai.providers[0]["customHeaders"]["X-Auth"] = json!(header);
            s.ai.active_model_id = Some("updated-model".into());
            s.ai.global_permission_mode = "auto".into();
            s.ai.command_blocklist = Some(vec![]);
            s.ai.tool_integration_mode = "mcp".into();
            s.ai.command_timeout = 74;
        })
        .unwrap();
    let config = web_search::config(prefs.settings());
    let config = web_search::update(
        &mut prefs,
        &vault,
        &config,
        web_search::Edit::Key("fixture-new-search".into()),
    )
    .unwrap();
    assert_eq!(
        web_search::key(&vault, &config).unwrap().as_deref(),
        Some("fixture-new-search")
    );
    assert!(prefs
        .update_settings(|s| s.ai.providers[0]["apiKey"] = json!("cleartext-rejected"))
        .is_err());
    let mut incoming = vault.cloud_payload().unwrap();
    let settings = &mut incoming.raw_settings_json.as_mut().unwrap()["ai"];
    assert_eq!(settings["providers"][0]["apiKey"], "fixture-new-model");
    settings["providers"][0]["apiKey"] = json!("fixture-from-cloud");
    settings["providers"][0]
        .as_object_mut()
        .unwrap()
        .remove("customHeaders");
    settings["webSearchConfig"]
        .as_object_mut()
        .unwrap()
        .remove("apiKey");
    vault.replace_payload(incoming).unwrap();
    let mut host = vault.payload().hosts[0].clone();
    host.label = "unrelated".into();
    vault.save_edited_host(host, None).unwrap();
    let after = vault.cloud_payload().unwrap();
    let info = &after.raw_settings_json.as_ref().unwrap()["ai"];
    assert_eq!(info["providers"][0]["apiKey"], "fixture-from-cloud");
    assert_eq!(
        info["providers"][0]["customHeaders"]["X-Auth"],
        "fixture-new-header"
    );
    assert_eq!(info["webSearchConfig"]["apiKey"], "fixture-new-search");
    for file in ["settings.json", "desktop-state.json"] {
        assert!(!local.join(file).exists());
    }
    drop(vault);
    run(root, "check-ai", 1);
    let mut returned = open(root, local);
    let payload = returned.cloud_payload().unwrap();
    let ai = &payload.raw_settings_json.as_ref().unwrap()["ai"];
    assert_eq!(ai["commandTimeout"], 74);
    for key in ["globalPermissionMode", "commandBlocklist", "toolIntegrationMode"] {
        assert!(ai.get(key).is_none(), "exported {key}");
    }
    assert_eq!(SettingsRuntime::open_in_dir(local.into()).unwrap().settings().ai.global_permission_mode, "auto");
    assert_eq!(
        payload.raw_settings_json.as_ref().unwrap()["ai"]["providers"][0]["apiKey"],
        "fixture-from-electron"
    );
    exchange_cloud_files(payload.clone());
    let mut partial = payload;
    partial.raw_settings_json =
        Some(json!({"ai":{"providers":null, "webSearchConfig":{"providerId":"tavily"}}}));
    returned.replace_payload(partial.clone()).unwrap();
    let fresh = returned.cloud_payload().unwrap().raw_settings_json.unwrap();
    assert_eq!(
        fresh["ai"]["providers"][0]["apiKey"],
        "fixture-from-electron"
    );
    assert!(fresh["ai"]["webSearchConfig"].get("apiKey").is_none());
    partial.raw_settings_json = Some(json!({"ai":{"providers":[], "webSearchConfig":null}}));
    returned.replace_payload(partial).unwrap();
    drop(returned);
    let reopened = open(root, local);
    let cleared = reopened.cloud_payload().unwrap().raw_settings_json.unwrap();
    assert_eq!(cleared["ai"]["providers"], json!([]));
    assert!(cleared["ai"].get("webSearchConfig").is_none());
}

#[test]
#[ignore = "requires disposable Electron with its fake Keychain"]
fn desktop_system_preferences_round_trip_with_electron() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    use netcatty_domain::session_log::live::LogFormat;
    let profile = tempfile::tempdir().unwrap();
    let canonical = profile.path().canonicalize().unwrap();
    let root = canonical.as_path();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    run(root, "seed-system", 0);
    {
        let vault = open(root, root);
        use crate::chrome::remote_desktop_pane::AuditLogStore;
        let audit_path = root.join("remote_desktop_audit_log.json");
        let mut audit = AuditLogStore::from_disk(audit_path.clone());
        let rows = audit.list(Some("lab"));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "new");
        assert_eq!(rows[0].high_risk_chords, ["Win+R"]);
        let saved = AuditLogStore::from_disk(audit_path.clone());
        assert_eq!(saved.list(None), rows);
        assert_eq!(rows[0].actions.len(), 1);
        assert_eq!(rows[0].capture_id.as_deref(), Some("cap"));
        assert_eq!(rows[0].chat_session_id.as_deref(), Some("chat"));
        audit.clear(None);
        assert!(AuditLogStore::from_disk(audit_path).list(None).is_empty());
        let backups = vault.local_backups_dir();
        assert_eq!(backups, root.join("vault-backups"));
        let source = vault.create_local_backup("before_restore").unwrap().unwrap();
        let mut item: serde_json::Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
        for index in 0..32 {
            item["id"] = uuid::Uuid::new_v4().to_string().into();
            fs::write(backups.join(format!("vault-backup-fixture-{index}.json")), item.to_string()).unwrap();
        }
        assert_eq!(vault.local_backup_retention(), 31);
        assert_eq!(vault.list_local_backups().unwrap().len(), 33);
        assert_eq!(vault.set_local_backup_retention(41).unwrap(), 41);
        assert_eq!(vault.local_backup_retention(), 41);
        let load = || SettingsRuntime::open_in_dir(root.into()).unwrap();
        let mut initial = load();
        assert!(!initial.automatic_updates());
        assert!(initial.dismissed_release("1.8.4"));
        let checked = 1_710_000_000_123;
        assert_eq!(initial.last_release_check(), Some(checked));
        let (release, fresh) = initial.cached_release(checked + 1).unwrap();
        assert!(fresh);
        assert_eq!(release.version, "1.8.4");
        assert_eq!(release.html_url, netcatty_domain::release_check::release_url(Some("1.8.4")));
        assert!(netcatty_domain::release_check::select_update_asset(&release, "macos", "aarch64").is_none());
        let vars = "netcatty_snippet_var_values_v1";
        assert_eq!(initial.settings().extras[vars],
            serde_json::json!({"deploy":{"env":"本机测试","branch":"","target":"  lab  "}}));
        let mut portable = SyncPayload::default();
        initial.export_cloud_preferences(&mut portable).unwrap();
        let raw = portable.raw_settings_json.unwrap().to_string();
        for forbidden in [vars, "本机测试", "autoUpdateEnabled", "netcatty_update_", "file:///fixture-only", "externalMcpEnabled", "netcatty_ai_external_mcp_"] {
            assert!(!raw.contains(forbidden), "device preference leaked: {forbidden}");
        }
        assert!(initial.ssh_debug_enabled());
        let editor = initial.osc7337_config().unwrap();
        assert_eq!(editor["defaultEditor"], "custom");
        assert_eq!(editor["connectionMode"], "direct");
        assert_eq!(editor["editors"]["custom"]["executablePath"], "/Applications/Editor Lab.app");
        assert_eq!(editor["editors"]["custom"]["customArgs"], serde_json::json!(["--open", "{sshUri}"]));
        assert_eq!(editor["editors"]["vscode"]["executablePath"], "/Applications/Test Code.app");
        assert_eq!(editor["autoSetupShellIntegration"], false);
        assert_eq!(editor["terminalRequestsEnabled"], false);
        assert_eq!(editor["defaultTrustPolicy"], "deny");
        assert_eq!(editor["trustedHosts"], serde_json::json!({"host:lab":"ask","host:other":"allow"}));
        use crate::runtime::settings_runtime::osc7337::{policy, Policy};
        assert_eq!(policy(&editor, "host:other"), Policy::Deny);
        assert!(!initial.restore_previous_session());
        assert!(initial.restore_terminal_cwd());
        assert_eq!(initial.startup_landing(), "local-terminal");
        let logs = initial.session_log_preferences();
        let canonical = root.canonicalize().unwrap();
        assert_eq!(logs.auto_directory(), Some(canonical.join("记录").as_path()));
        let settings = initial.settings();
        assert_eq!(netcatty_domain::appearance::window_opacity::preferred(settings), 0.62);
        assert_eq!(initial.local_ui::<String>("netcatty_vault_notes_editor_mode_v1").as_deref(), Some("source"));
        assert_eq!(initial.local_ui::<f32>("netcatty_vault_notes_tree_width_v1"), Some(337.));
        assert_eq!(settings.extras["networkProxy"], serde_json::json!({
            "mode":"custom","url":"http://proxy.invalid:8877","bypass":"localhost,*.invalid"
        }));
        let ai = &settings.ai;
        assert_eq!(ai.extras["defaultAgentId"], "discovered_codex");
        assert_eq!(ai.default_agent_id(), "discovered_codex");
        assert_eq!(initial.local_ui::<serde_json::Value>("electronAgentPathDrafts").unwrap(), serde_json::json!({"claude":"/fixture/claude"}));
        let agents = ai.extras["externalAgents"].as_array().unwrap();
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[1]["command"], "");
        assert_eq!(agents[1]["available"], false);
        assert_eq!(agents[0]["codexRuntime"], "app-server");
        assert_eq!(agents[0]["command"], "codex");
        assert_eq!(agents[0]["allowNativeUserQuestions"], true);
        assert_eq!(agents[0]["available"], false);
        assert!(agents[0].get("env").is_none());
        assert_eq!(ai.global_permission_mode, "observer");
        assert_eq!(ai.tool_integration_mode, "skills");
        assert_eq!(ai.command_blocklist.as_ref().unwrap(), &["fixture-only"]);
        assert_eq!(ai.command_timeout, 43);
        assert_eq!(ai.max_iterations, 17);
        assert_eq!(ai.session_message_cap(), 376);
        assert_eq!(ai.response_idle_seconds(), 136);
        assert!(!ai.show_terminal_selection_action);
        assert_eq!(ai.extras["toolOutputMaxChars"], 12000);
        assert_eq!(ai.extras["agentModelMap"]["catty"], "offline-model");
        assert_eq!(ai.extras["quickMessages"][0]["slug"], "test-1");
        assert_eq!(initial.local_ui::<f32>("netcatty_port_forwarding_panel_width_v1"), Some(456.));
        assert_eq!(initial.local_ui::<f32>("netcatty_vault_host_panel_width_v1"), Some(555.));
        assert_eq!(initial.local_ui::<f32>("netcatty_side_panel_width"), Some(625.));
        assert_eq!(initial.local_ui::<f32>("netcatty_side_panel_height"), None);
        assert_eq!(initial.local_ui::<f32>("netcatty_terminal_host_tree_width_v1"), Some(360.));
        assert_eq!(initial.local_ui::<bool>("netcatty_terminal_host_tree_collapsed_v1"), Some(false));
        let toolbar = initial.local_ui::<serde_json::Value>("netcatty_terminal_host_tree_toolbar_layout_v1").unwrap();
        assert_eq!(toolbar["order"][0], "search");
        assert_eq!(toolbar["placement"]["tags"], "collapse");
        assert_eq!(initial.local_ui::<bool>("netcatty_terminal_compose_bar_open_v1"), Some(true));
        assert_eq!(initial.local_ui::<bool>("netcatty_terminal_search_open_v1"), Some(true));
        assert_eq!(settings.extras["netcatty_compose_bar_height_v1"].as_f64(), Some(163.));
        assert_eq!(settings.extras["netcatty_compose_bar_pinned_snippets_v1"], serde_json::json!(["p2","p1"]));
        let naming = "netcatty_ai_title_naming_preference_v1";
        assert_eq!(initial.local_ui::<String>(naming), Some("题".repeat(477)));
        assert!(!ai.extras.contains_key(naming));
        assert_eq!(initial.ai_session_idle_minutes(), 1440);
        assert!(initial.mcp_silent());
        assert!(!initial.mcp_focus());
        assert_eq!(initial.mcp_alert(), "always");
        let mcp = initial.external_mcp_config();
        assert_eq!(mcp.idle_timeout_ms, 21 * 60_000);
        assert_eq!(mcp.mode, netcatty_transport::external_mcp_loopback::ExternalMcpMode::Persistent);
        assert!(settings.external_mcp_enabled);
        let http = initial.http_preferences();
        assert_eq!(http.port, 29402);
        assert!(!http.enabled && http.allow_custom_bind);
        assert!(http.address().unwrap().ip().is_unspecified());
        assert!(initial.saved_ai_privacy().unwrap().unwrap().redact_private_ips);
        let nav = initial.local_ui::<serde_json::Value>("netcatty_vault_nav_config_v1").unwrap();
        assert_eq!(nav["order"][0], "notes");
        assert_eq!(nav["hidden"][0], "logs");
        assert_eq!(settings.note_code_font_size, Some(17.));
        assert_eq!(settings.extras["appearancePrefs"]["removeTopTabsDragArea"], true);
        assert_eq!(settings.extras["netcatty_pf_view_mode_v1"], "list");
        assert!(settings.window_background_blur);
        assert!(!settings.show_sftp_tab);
        assert!(!settings.sftp_use_compressed_upload);
        assert_eq!(settings.folder_transfer_concurrency(), 12);
        assert_eq!(settings.extras["sftpExtras"]["idleTtl"], "Never");
        assert_eq!(settings.extras["lastDownloadDir"], canonical.join("下载").to_str().unwrap());
        assert_eq!(settings.sftp_default_view_mode, "tree");
        let display = initial.local_ui::<serde_json::Value>("netcatty_sftp_host_view_modes_v1").unwrap();
        assert_eq!(display, serde_json::json!({"local":"list"}));
        assert_eq!(initial.local_ui::<String>("netcatty_sftp_list_density_v1").as_deref(), Some("compact"));
        assert_eq!(logs.format, LogFormat::Html);
        assert!(logs.timestamps);
        let prefs = &initial.settings().extras["systemPrefs"];
        assert_eq!(prefs["sshDeepLinkEnabled"], false);
        assert_eq!(prefs["jmsDeepLinkEnabled"], true);
        assert_eq!(prefs["jumpServerRdpLaunchMode"], "system");
        assert_eq!(prefs["closeToTray"], false);
        assert_eq!(prefs["showTrayIcon"], true);
        assert_eq!(prefs["globalHotkeyEnabled"], false);
        assert_eq!(prefs["globalHotkey"], "⌃ + F8");
        let mut next = http.clone();
        next.enabled = true;
        next.allow_custom_bind = false;
        let rt = tokio::runtime::Runtime::new().unwrap();
        let id = uuid::Uuid::new_v4();
        assert_eq!(initial.client_profile(), None);
        initial.enable_client_profile(id, rt.handle()).unwrap();
        assert_eq!(load().client_profile(), Some(id));
        load().start_external_mcp(rt.handle()).unwrap();
        let socket = std::path::PathBuf::from(format!("/tmp/netcatty-mcp-{}/{id}", unsafe { libc::geteuid() }));
        std::os::unix::net::UnixStream::connect(&socket).unwrap();
        netcatty_transport::external_mcp_loopback::shared().stop();
        fs::remove_file(socket.with_extension("lock")).unwrap();
        let mut portable = SyncPayload::default();
        load().export_cloud_preferences(&mut portable).unwrap();
        assert!(!portable.raw_settings_json.unwrap().to_string().contains(&id.to_string()));
        initial.apply_mcp_http(&http, &next, rt.handle()).unwrap();
        assert_eq!(load().http_preferences(), next);
        initial.update_settings(|s| {
            s.external_mcp_enabled = false;
            s.window_opacity = 0.79;
            s.extras.get_mut("systemPrefs").unwrap()["autoUpdateEnabled"] = true.into();
            s.extras.get_mut(vars).unwrap()["deploy"]["env"] = "new local".into();
            let editor = s.extras.get_mut("externalEditor").unwrap();
            editor["defaultEditor"] = "vscode".into();
            editor["terminalRequestsEnabled"] = true.into();
            s.ai.command_timeout = 68;
            s.extras.get_mut("systemPrefs").unwrap()["sshDebugLogsEnabled"] = false.into();
        }).unwrap();
        initial.update_local_ui("netcatty_vault_notes_editor_mode_v1", |s: &mut String| *s = "preview".into()).unwrap();
        assert_eq!(load().local_ui::<String>("netcatty_vault_notes_editor_mode_v1").as_deref(), Some("preview"));
        assert_eq!(load().settings().window_opacity, 0.79);
        assert!(load().automatic_updates());
        assert_eq!(load().settings().extras[vars]["deploy"]["env"], "new local");
        initial.dismiss_release("1.9.0").unwrap();
        assert!(load().dismissed_release("1.9.0"));
        let editor = load().osc7337_config().unwrap();
        assert_eq!(editor["defaultEditor"], "vscode");
        assert_eq!(policy(&editor, "host:lab"), Policy::Ask);
        assert_eq!(policy(&editor, "host:other"), Policy::Allow);
        assert_eq!(policy(&editor, "host:unknown"), Policy::Deny);
        assert_eq!(load().settings().ai.command_timeout, 68);
        assert_eq!(load().settings().ai.global_permission_mode, "observer");
        assert!(load().saved_ai_privacy().unwrap().unwrap().redact_private_ips);
        assert!(!load().ssh_debug_enabled());
        assert!(load().session_log_preferences().enabled);
    }
    run(root, "check-system", 0);
}

#[test]
#[ignore = "requires disposable Electron with its fake Keychain"]
fn desktop_certificate_pins_round_trip_and_respect_revocation() {
    use crate::chrome::remote_desktop_pane::known_certs::{
        CertProtocol::{Rdp, Vnc}, KnownRemoteDesktopCertStore as Certs,
        RemoteDesktopCertVerificationResult::{Changed, Trusted},
    };
    let electron = tempfile::tempdir().unwrap();
    let native = tempfile::tempdir().unwrap();
    let root = electron.path();
    let local = native.path();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    run(root, "seed-certs", 0);
    {
        let _profile = FileVaultStore::desktop_fixture(root, local.into(), true).unwrap();
        let mut pins = Certs::for_profile(local);
        let mut stale = Certs::for_profile(local);
        assert_eq!(pins.list().len(), 2);
        assert_eq!(pins.get(Rdp, "::1", 3389).unwrap().subject.as_deref(), Some("CN=测试"));
        assert!(matches!(pins.verify(Rdp, "::1", 3389, &"ab".repeat(32)), Trusted { .. }));
        assert!(matches!(pins.verify(Vnc, "::1", 3389, &"ab".repeat(32)), Changed { .. }));
        assert!(pins.remove(Rdp, "::1", 3389));
        assert_eq!(stale.clear_all(), 0, "reject changes based on an outdated read");
        assert_eq!(stale.list().len(), 2, "failed save rolled back");
        pins.trust(Rdp, "Lab.Test", 3390, &"ef".repeat(32), Some("CN=实验".into()),
                   None, None, None, 300).unwrap();
        assert_eq!(Certs::for_profile(local).list(), pins.list());
        assert!(!local.join("known_remote_desktop_certs.json").exists());
    }
    run(root, "check-certs", 0);
    // Pins deleted in Electron must not be restored from a separate native file.
    let mut native_only = Certs::for_profile(local);
    native_only.trust(Rdp, "Lab.Test", 3390, &"ef".repeat(32), None,
                      None, None, None, 300).unwrap();
    assert!(local.join("known_remote_desktop_certs.json").exists());
    let _profile = FileVaultStore::desktop_fixture(root, local.into(), true).unwrap();
    assert!(Certs::for_profile(local).list().is_empty());
}

#[test]
#[ignore = "requires disposable Electron with mock keychain"]
fn desktop_session_only_profile_shares_changes_and_respects_clear_and_disable() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    for mode in ["existing", "disabled"] {
        run(root, "seed-session", 0);
        let local = tempfile::tempdir().unwrap();
        let settings = || SettingsRuntime::open_in_dir(local.path().into()).unwrap();
        if mode == "existing" {
            settings().save_session_restore(Some("vault"), &[]).unwrap();
        }
        let _vault = open(root, local.path());
        if mode == "disabled" {
            settings().update_settings(|s| {
                s.extras.insert("systemPrefs".into(), serde_json::json!({"restorePreviousSession":false}));
            }).unwrap();
        }
        let first = settings().load_session_restore().unwrap();
        if mode == "existing" {
            assert_eq!(first.tabs.len(), 5);
            assert_eq!(first.active_tab_id.as_deref(), Some("grid"));
            assert_eq!(first.workspaces["grid"].focused_session_id, "b");
            assert_eq!(first, settings().load_session_restore().unwrap());
            settings().save_session_restore(Some("vault"), &[]).unwrap();
            assert!(settings().load_session_restore().unwrap().tabs.is_empty());
            assert!(FileVaultStore::desktop_session_restore(local.path()).unwrap().is_none());
        } else {
            assert!(first.tabs.is_empty());
            settings().update_settings(|s| {
                s.extras.insert("systemPrefs".into(), serde_json::json!({"restorePreviousSession":true}));
            }).unwrap();
        }
        assert!(settings().load_session_restore().unwrap().tabs.is_empty());
    }
    run(root, "check-session", 0);
}

#[test]
#[ignore = "requires disposable Electron with mock keychain"]
fn desktop_preferences_only_edits_use_the_shared_profile() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    let profile = tempfile::tempdir().unwrap();
    let local = &profile;
    let unrelated = tempfile::tempdir().unwrap();
    fs::write(profile.path().join("fixture-only"), "Netcatty").unwrap();
    run(profile.path(), "seed-preferences-only", 0);
    let store = FileVaultStore::desktop_fixture(profile.path(), profile.path().into(), true).unwrap();
    assert!(FileVaultStore::desktop_profile_attached(local.path()));
    let mut other = netcatty_domain::SettingsDiskEnvelope::default();
    other.settings.ui_language = "fr".into();
    FileVaultStore::seed_desktop_preferences(unrelated.path(), &mut other).unwrap();
    assert_eq!(other.settings.ui_language, "fr");

    let open = || SettingsRuntime::open_in_dir(local.path().into()).unwrap();
    let mut settings = open();
    assert_eq!(settings.settings().theme, "dark");
    assert_eq!(settings.settings().ui_language, "ar");
    assert_eq!(settings.settings().terminal_font_size, 19.);
    assert_eq!(settings.panel_position().unwrap().as_deref(), Some("bottom"));
    assert_eq!(settings.panel_preset().unwrap().unwrap().focused_pane_id, "b");
    let mut vault = VaultRuntime::open_with_store(store, Arc::new(MemorySecretStore::default())).unwrap();
    assert_eq!(settings.settings().ai.providers.len(), 1);
    assert_eq!(settings.settings().default_proxy_profile_id.as_deref(), Some("proxy-one"));
    vault.set_default_proxy_profile_id(settings.settings().default_proxy_profile_id.clone()).unwrap();
    assert_eq!(open().settings().theme, "dark");
    assert_eq!(open().settings().terminal_font_size, 19.);
    assert_eq!(open().settings().ai.providers.len(), 1);
    let mut exported = SyncPayload::default();
    open().export_cloud_preferences(&mut exported).unwrap();
    let wire = exported.raw_settings_json.unwrap();
    assert_eq!(wire["customTerminalThemes"], serde_json::json!([]));
    assert_eq!(wire["customCSS"], "");
    assert_eq!(wire["terminalSettings"]["rendererType"], "auto");
    assert_eq!(wire["terminalSettings"]["scrollback"], 10000);
    assert!(wire["terminalSettings"].get("cursorBlink").is_none());
    assert!(wire.get("customKeyBindings").is_none());
    assert_eq!(vault.local_backup_retention(), 32);
    settings.set_panel_position("right").unwrap();
    settings.save_panel_preset(None).unwrap();
    settings.update_settings(|s| s.ui_language = "en".into()).unwrap();
    drop(settings);
    assert_eq!(open().settings().ui_language, "en");
    assert_eq!(open().panel_position().unwrap().as_deref(), Some("right"));
    assert!(open().panel_preset().unwrap().is_none());
    assert_eq!(vault.local_backup_retention(), 32);
    vault.set_local_backup_retention(41).unwrap();
    assert_eq!(vault.local_backup_retention(), 41);
    assert!(!local.path().join("desktop-state.json").exists());
    drop(vault);
    run(profile.path(), "check-preferences-only", 0);
}

#[test]
#[ignore = "Requires NETCATTY_TEST_ELECTRON and NETCATTY_TEST_ELECTRON_SOURCE"]
fn electron_backup_history_restores_secrets_and_preserves_source() {
    let profile = tempfile::tempdir().unwrap();
    // The IndexedDB lock rejects symlink ancestors, including macOS /var.
    let root = &profile.path().canonicalize().unwrap();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    run(root, "seed-backup", 1);
    let mut vault = open(root, root);
    let settings = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.clone()).unwrap();
    settings().update_settings(|s| {
        s.ai.global_permission_mode = "observer".into();
        s.ai.command_blocklist = Some(vec!["local-rule".into()]);
        s.ai.tool_integration_mode = "disabled".into();
    }).unwrap();
    let initial = settings().settings().clone();
    assert_eq!(initial.ai.global_permission_mode, "observer");
    assert!(vault.payload().known_hosts.is_empty());
    let mut exported = SyncPayload::default();
    settings().export_cloud_preferences(&mut exported).unwrap();
    assert!(exported.raw_settings_json.as_ref().is_none_or(|s| s["ai"].get("providers").is_none()));
    let entries = vault.store.backup_history().unwrap();
    assert_eq!(entries.len(), 1);
    let source = &entries[0];
    assert!(source.is_electron());
    assert_eq!(source.versions.sync_data_version, Some(9));
    assert_eq!((source.host_count, source.key_count, source.note_count), (1, 1, 1));
    let original = fs::read(&source.path).unwrap();
    assert!(!String::from_utf8_lossy(&original).contains("fixture-restored"));
    assert!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
    let check = |vault: &VaultRuntime, password: &str, phrase: &str| {
        assert_eq!(vault.load_secret("host:password:h0").unwrap().as_deref(), Some(password));
        assert_eq!(vault.load_secret("key:k:passphrase").unwrap().as_deref(), Some(phrase));
        assert!(vault.payload().hosts[0].password.is_none());
        assert!(vault.payload().keys[0].passphrase.is_none());
    };
    let mut broken: serde_json::Value = serde_json::from_slice(&original).unwrap();
    broken["payloadData"] = "not_base64".into();
    let bad = source.path.with_file_name("vault-backup-invalid.json");
    fs::write(&bad, broken.to_string()).unwrap();
    assert!(vault.restore_local_backup(&bad).is_err());
    fs::remove_file(bad).unwrap();
    check(&vault, "demo-口令-1", "test-passphrase");
    assert_eq!(vault.store.list_backups().unwrap(), entries);
    vault.restore_local_backup(&source.path).unwrap();
    check(&vault, "fixture-restored", "restored-phrase");
    assert_eq!(settings().client_profile(), None);
    assert_eq!(settings().settings().ai.global_permission_mode, "observer");
    assert_eq!(settings().settings().ai.command_blocklist, Some(vec!["local-rule".into()]));
    assert_eq!(settings().settings().ai.tool_integration_mode, "disabled");
    assert!(!settings().settings().external_mcp_enabled);
    assert!(!settings().http_preferences().enabled);
    assert!(!settings().http_preferences().allow_custom_bind);
    assert!(!crate::runtime::cloud_connections::list(&settings()).contains_key("webdav"));
    assert_eq!(vault.payload().known_hosts.len(), 1);
    assert_eq!(settings().settings().terminal_font_size, 22.);
    assert_eq!(settings().settings().theme, "light");
    assert_eq!(settings().settings().default_proxy_profile_id.as_deref(), Some("restored-proxy"));
    assert_eq!(settings().settings().ai.providers[0]["id"], "restored");
    assert_eq!(vault.payload().browser_bookmarks.as_ref().unwrap()[0].id, "page");
    assert_eq!(vault.payload().notes[0].content, "🐈");
    let protective = &vault.store.list_backups().unwrap()[0].path;
    let protected = fs::read(protective).unwrap();
    assert!(!String::from_utf8_lossy(&protected).contains("demo-口令-1"));
    assert!(vault.load_secret(LOCAL_BACKUP_KEY_SECRET).unwrap().is_none());
    assert_eq!(protective.parent(), source.path.parent());
    drop(vault);
    run(root, "check-protective-backup", 0);
    run(root, "snapshot-before-denial", 0);

    // Drop cached desktop keys. Denying access must not consume a backup.
    for _ in 0..2 {
        assert_hosts_visible_without_credentials(root, root, 1);
    }
    run(root, "check-after-denial", 0);
    let mut vault = open(root, root);
    assert_eq!(vault.store.list_backups().unwrap().len(), 2);
    assert_eq!(fs::read(protective).unwrap(), protected);
    assert_eq!(fs::read(&source.path).unwrap(), original);
    check(&vault, "fixture-restored", "restored-phrase");
    vault.restore_local_backup(protective).unwrap();
    check(&vault, "demo-口令-1", "test-passphrase");
    assert!(vault.payload().notes.is_empty());
    drop(vault);
    let mut vault = open(root, root);
    assert!(vault.payload().known_hosts.is_empty());
    assert_eq!(settings().settings().theme, initial.theme);
    assert_eq!(settings().settings().terminal_font_size, initial.terminal_font_size);
    assert!(settings().settings().default_proxy_profile_id.is_none());
    assert!(settings().settings().ai.providers.is_empty());
    assert!(vault.payload().browser_bookmarks.as_ref().unwrap().is_empty());
    vault.restore_local_backup(&source.path).unwrap();
    vault.clear_local_backups().unwrap();
    assert!(vault.store.backup_history().unwrap().is_empty());
    assert!(!source.path.exists() && !protective.exists());
    drop(vault);
    run(root, "check-restored-backup", 0);
}

/// Run only from the disposable direct-update harness, once per process.
#[test]
#[ignore = "scripts/smoke-macos-update.cjs --direct with disposable Electron data"]
fn direct_update_probe() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    let tmp = std::env::temp_dir().canonicalize().unwrap();
    assert!(tmp.file_name().unwrap().to_str().unwrap().starts_with("netcatty-update-"));
    assert_eq!(tmp, std::env::current_dir().unwrap().canonicalize().unwrap());
    let root = tmp.join("netcatty");
    let local = tmp.join("netcatty-gpui");
    for dir in [&root, &local] {
        assert_eq!(dir.canonicalize().unwrap(), *dir);
    }
    let mode = std::env::var("NC_PROBE").unwrap();
    if mode == "denied" {
        assert_hosts_visible_without_credentials(&root, &local, 30);
        assert!(!local.join("desktop-state.json").exists());
        return;
    }
    let mut vault = open(&root, &local);
    let prefs = SettingsRuntime::open_in_dir(local).unwrap();
    assert_eq!(prefs.panel_position().unwrap().as_deref(), Some("right"));
    assert_eq!(prefs.settings().ai.active_model_id.as_deref(), Some("fixture-model-id"));
    assert!(!prefs.automatic_updates());
    assert!(prefs.dismissed_release("1.8.4"));
    assert_eq!(vault.payload().hosts.len(), 30);
    assert_eq!(vault.payload().keys[0].private_key, "synthetic-private-key");
    assert_eq!(vault.load_secret("key:k:passphrase").unwrap().as_deref(), Some("test-passphrase"));
    let payload = vault.cloud_payload().unwrap();
    let ai = &payload.raw_settings_json.as_ref().unwrap()["ai"];
    assert_eq!(ai["providers"][0]["apiKey"], "fixture-model");
    assert_eq!(ai["providers"][0]["customHeaders"]["X-Auth"], "fixture-header");
    assert_eq!(ai["webSearchConfig"]["apiKey"], "fixture-search");
    let changed = mode == "reopen";
    for (i, host) in payload.hosts.iter().enumerate() {
        let rotated = changed && i == 0;
        assert_eq!(host.label, if rotated { "GPUI 已保存" } else { "旧版" });
        assert_eq!(host.password.as_deref(), Some(if rotated { "fixture-rotated" } else { "demo-口令-1" }));
    }
    if mode == "write" {
        let mut host = vault.payload().hosts[0].clone();
        host.label = "GPUI 已保存".into();
        vault.save_host_form_with_password(host, Some("fixture-rotated".into())).unwrap();
    } else {
        assert!(changed || mode == "read");
    }
}
