use super::{Host, HostAuthMethod, NetcattyShell, TerminalLaunchSpec};
use crate::shell::ui_test_support::offline_window;
use netcatty_transport::types::SshConnectConfig;
use serde_json::json;

fn host(id: &str) -> Host {
    Host {
        id: id.into(),
        label: id.into(),
        hostname: format!("{id}.invalid"),
        username: "ops".into(),
        ..Default::default()
    }
}

fn ssh(s: &NetcattyShell, id: &str) -> Option<SshConnectConfig> {
    let spec = s.terminal_launch_for_host("", s.host_by_id(id).unwrap(), None)?;
    let TerminalLaunchSpec::Ssh(config) = spec else {
        panic!("expected saved SSH host")
    };
    Some(config)
}

#[test]
fn blocked_desktop_profiles_never_launch_or_reuse_a_pinned_jump() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = ["bad", "via", "good"].map(host).to_vec();
            data.hosts[0].hostname = "localhost".into();
            data.hosts[0].extras.insert("gpuiUnverifiedHost".into(), json!(true));
            data.hosts[1].host_chain = Some(serde_json::from_value(json!({"hostIds":["bad"]})).unwrap());
            let reason = data.hosts[0].desktop_execution_error().unwrap();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.transient_hosts.insert("override".into(), host("bad"));
            assert_eq!(s.host_execution_error("override", "bad"), Some(reason));
            for id in ["bad", "via"] {
                let entry = s.host_by_id(id).unwrap();
                assert!(launch(s, id).is_none());
                assert!(s.sftp_ssh_config(entry, "").is_none());
                assert_eq!(s.sftp_resume_config(&s.sftp_endpoint_key(entry)).err(), s.host_execution_error("", id));
                assert!(s.forward_host_config(entry).is_none());
                assert!(s.direct_desktop_proxy("", id).is_err());
                assert!(s.sftp_ssh_source_for_exact_session(entry, "", "stale", true, true, cx)
                    .is_err_and(|message| message == s.host_execution_error("", id).unwrap()));
            }
            let mut config = ssh(s, "good").unwrap();
            assert_eq!(s.ssh_execution_error(&config), None);
            config.jump_chain.push(SshConnectConfig {
                vault_host_id: Some("bad".into()), ..Default::default()
            });
            assert_eq!(s.ssh_execution_error(&config), Some(reason));
        });
    });
}

#[test]
fn explicit_key_ids_exclude_unrelated_files_on_target_and_jump() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let stale = root.path().join("unrelated");
    let selected = root.path().join("reference");
    ui.update(|_, cx| {
        shell.update(cx, |s, _cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.keys = serde_json::from_value(json!([
                {"id":"copy","label":"Copy","type":"ED25519","privateKey":"synthetic",
                 "source":"imported","category":"key","filePath":stale,"created":1},
                {"id":"ref","label":"Reference","type":"ED25519","privateKey":"",
                 "source":"reference","category":"key","filePath":selected,"created":2}
            ])).unwrap();
            data.identities = serde_json::from_value(json!([
                {"id":"ops","label":"Operator","username":"jump-user","authMethod":"key","keyId":"copy","created":1}
            ])).unwrap();
            data.hosts = ["target", "hop", "ref", "missing", "paths", "password"].map(host).to_vec();
            for h in &mut data.hosts {
                h.auth_method = Some(HostAuthMethod::Key);
                h.identity_file_paths = Some(vec![stale.display().to_string()]);
            }
            data.hosts[0].identity_file_id = Some("copy".into());
            data.hosts[0].host_chain = Some(serde_json::from_value(json!({"hostIds":["hop","ref"]})).unwrap());
            data.hosts[1].identity_id = Some("ops".into());
            data.hosts[2].identity_file_id = Some("ref".into());
            data.hosts[3].identity_file_id = Some("deleted".into());
            // A legacy password default with a path is migrated to key auth.
            // Version 1 records a deliberate password-only selection.
            data.hosts[4].auth_method = Some(HostAuthMethod::Password);
            data.hosts[5].auth_method = Some(HostAuthMethod::Password);
            data.hosts[5].auth_policy_version = Some(1);
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();

            let config = ssh(s, "target").unwrap();
            assert_eq!(config.jump_chain.len(), 2);
            assert_eq!(config.jump_chain[0].username, "jump-user");
            for endpoint in [&config, &config.jump_chain[0]] {
                assert_eq!(endpoint.keys.len(), 1);
                assert_eq!(endpoint.keys[0].key_id.as_deref(), Some("copy"));
                assert!(endpoint.keys[0].private_key_path.is_none());
                assert!(endpoint.keys[0].private_key_pem.is_some());
            }
            let reference = &config.jump_chain[1].keys;
            assert_eq!(reference.len(), 1);
            assert_eq!(reference[0].private_key_path.as_deref(), Some(selected.as_path()));
            assert!(reference[0].private_key_pem.is_none());
            assert!(ssh(s, "missing").unwrap().keys.is_empty());
            assert!(ssh(s, "password").unwrap().keys.is_empty());
            let paths = ssh(s, "paths").unwrap().keys;
            assert_eq!(paths.len(), 1);
            assert_eq!(paths[0].private_key_path.as_deref(), Some(stale.as_path()));
        })
    });
}

#[test]
fn jump_proxy_uses_trimmed_identity_or_manual_username_and_keeps_password_verbatim() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.identities = serde_json::from_value(json!([
                {"id":"proxy-id","label":"Proxy","username":"  proxy-user  ","authMethod":"password",
                 "password":" synthetic ","created":1}
            ])).unwrap();
            data.proxy_profiles = serde_json::from_value(json!([
                {"id":"profile","label":"Socks","createdAt":1,"config":{"type":"socks5",
                 "host":"proxy.invalid","port":1080,"identityId":"proxy-id"}}
            ])).unwrap();
            data.hosts = ["target", "jump", "manual", "broken", "anonymous", "broken-via-jump", "invalid-direct"].map(host).to_vec();
            data.hosts[0].host_chain = Some(serde_json::from_value(json!({"hostIds":["jump"]})).unwrap());
            data.hosts[1].proxy_profile_id = Some("profile".into());
            data.hosts[0].proxy_config = Some(serde_json::from_value(json!({
                "type":"http","host":"unused.invalid","port":0
            })).unwrap());
            data.hosts[5].host_chain = data.hosts[0].host_chain.clone();
            data.hosts[6].proxy_config = data.hosts[0].proxy_config.clone();
            for (h, identity, user) in [
                (2, "", "  manual-user  "),
                (3, "deleted", "unused"),
                (4, "", "   "),
                (5, "deleted", "unused"),
            ] {
                data.hosts[h].proxy_config = Some(serde_json::from_value(json!({
                    "type":"http","host":"manual.invalid","port":3128,"identityId":identity,
                    "username":user
                })).unwrap());
            }
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            let config = ssh(s, "target").unwrap();
            assert!(config.proxy.is_none());
            let proxy = config.jump_chain[0].proxy.as_ref().unwrap();
            assert_eq!(proxy.host, "proxy.invalid");
            assert_eq!(proxy.username.as_deref(), Some("proxy-user"));
            assert!(proxy.password.as_deref() == Some(" synthetic "));
            assert_eq!(ssh(s, "manual").unwrap().proxy.unwrap().username.as_deref(), Some("manual-user"));
            assert!(ssh(s, "anonymous").unwrap().proxy.unwrap().username.is_none());
            assert!(ssh(s, "invalid-direct").is_none(), "direct route needs a valid proxy");
            assert!(ssh(s, "broken-via-jump").is_none(), "gateway must not hide a missing identity");
            assert!(ssh(s, "broken").is_none(), "missing identity cannot use manual credentials");
        })
    });
}

fn launch(s: &NetcattyShell, id: &str) -> Option<TerminalLaunchSpec> {
    let entry = s.host_by_id(id).unwrap();
    let resolved = s.resolved_session_host("", id).unwrap();
    s.terminal_destination_launch("", entry, Some(&resolved))
}

#[test]
fn roaming_launch_rejects_proxy_routes_before_bootstrap_but_not_plain_ssh() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.group_configs = serde_json::from_value(json!([
                {"path":"routed","proxyProfileId":"proxy"}
            ]))
            .unwrap();
            data.proxy_profiles = serde_json::from_value(json!([
                {"id":"proxy","label":"Socks","createdAt":1,"config":{"type":"socks5",
                 "host":"proxy.invalid","port":1080}}
            ]))
            .unwrap();
            data.hosts = ["mosh", "et", "via", "jump", "direct", "missing", "ssh"]
                .map(host)
                .to_vec();
            for h in &mut data.hosts {
                if h.id != "via" {
                    h.group = Some("routed".into());
                }
                match h.id.as_str() {
                    "mosh" | "direct" | "missing" => h.set_mosh_enabled(true),
                    "et" | "via" => h.set_et_enabled(true),
                    _ => {}
                }
            }
            data.hosts[2].host_chain =
                Some(serde_json::from_value(json!({"hostIds":["jump"]})).unwrap());
            data.hosts[4].direct_proxy = Some(true);
            data.hosts[5].group = None;
            data.hosts[5].proxy_profile_id = Some("deleted".into());
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            for id in ["mosh", "et", "via", "missing"] {
                assert!(
                    launch(s, id).is_none(),
                    "{id} must not start a network session"
                );
            }
            let Some(TerminalLaunchSpec::Mosh(direct)) = launch(s, "direct") else {
                panic!("direct override should disable inherited proxy")
            };
            assert!(direct.ssh.unwrap().proxy.is_none());
            assert_eq!(ssh(s, "ssh").unwrap().proxy.unwrap().host, "proxy.invalid");
        });
    });
}

#[test]
fn roaming_launch_tracks_identity_and_distinct_ssh_and_et_ports() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.identities = serde_json::from_value(json!([
                {"id":"ops","label":"Operator","username":"remote-user","authMethod":"key","keyId":"copy","created":1}
            ])).unwrap();
            data.keys = serde_json::from_value(json!([
                {"id":"copy","label":"Copy","type":"ED25519","privateKey":"synthetic",
                 "source":"imported","category":"key","filePath":root.path().join("old"),"created":1}
            ])).unwrap();
            data.hosts = ["mosh","et","hop"].map(host).to_vec();
            for h in &mut data.hosts[..2] {
                h.identity_id = Some("ops".into());
                h.port = Some(2233);
            }
            data.hosts[0].set_mosh_enabled(true);
            data.hosts[1].set_et_enabled(true);
            data.hosts[1].et_port = Some(3022);
            data.hosts[1].host_chain = Some(serde_json::from_value(json!({"hostIds":["hop"]})).unwrap());
            data.hosts[2].port = Some(2244);
            data.hosts[2].et_port = Some(4022);
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            let Some(TerminalLaunchSpec::Mosh(mosh)) = launch(s, "mosh") else { panic!("expected Mosh") };
            assert_eq!(mosh.username,"remote-user");
            assert_eq!(mosh.port,2233);
            assert!(mosh.ssh_identity_file.is_none());
            assert!(mosh.ssh.unwrap().keys[0].private_key_pem.is_some());
            let Some(TerminalLaunchSpec::EternalTerminal(et)) = launch(s, "et") else { panic!("expected ET") };
            assert_eq!(et.username,"remote-user");
            assert_eq!(et.ssh_port,Some(2233));
            assert_eq!(et.et_port,3022);
            assert_eq!(et.jump_et_port,Some(4022));
            assert_eq!(et.ssh.unwrap().jump_chain[0].port,2244);
        });
    });
}

#[test]
fn saved_ssh_agent_directives_select_login_and_forwarding_independently() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = ["target", "hop", "forward", "opt-in"].map(host).to_vec();
            for row in &mut data.hosts {
                row.auth_policy_version = Some(1);
                row.auth_method = Some(HostAuthMethod::Auto);
                row.use_ssh_agent = None;
                row.add_keys_to_agent = Some("YES".into());
                row.use_keychain = Some(true);
                row.identity_agent = Some("/tmp/fixture agent".into());
            }
            data.hosts[3].use_ssh_agent = Some(true);
            data.hosts[0].host_chain =
                Some(serde_json::from_value(json!({"hostIds":["hop"]})).unwrap());
            data.hosts[1].identity_agent = Some(" 'NoNe' ".into());
            data.hosts[1].agent_forwarding = Some(true);
            data.hosts[2].auth_method = Some(HostAuthMethod::Password);
            data.hosts[2].agent_forwarding = Some(true);
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();

            let target = ssh(s, "target").unwrap();
            assert!(target.use_ssh_agent);
            assert_eq!((target.add_keys_to_agent, target.use_keychain), (None, None));
            let explicit = ssh(s, "opt-in").unwrap();
            assert_eq!((explicit.add_keys_to_agent, explicit.use_keychain), (Some(true), Some(true)));
            assert_eq!(target.identity_agent.as_deref(), Some("/tmp/fixture agent"));
            let hop = &target.jump_chain[0];
            assert!(!hop.use_ssh_agent && hop.agent_forwarding);
            assert!(hop.identity_agent.is_none());
            let forward = ssh(s, "forward").unwrap();
            assert!(!forward.use_ssh_agent && forward.agent_forwarding);
            assert_eq!(forward.identity_agent.as_deref(), Some("/tmp/fixture agent"));
        })
    });
}

#[test]
fn missing_saved_proxy_on_target_or_jump_must_not_dial_directly() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.group_configs = serde_json::from_value(json!([
                {"path":"prod","proxyConfig":{"type":"http","host":"parent.invalid","port":3128}},
                {"path":"prod/web","proxyProfileId":"deleted"}
            ])).unwrap();
            data.proxy_profiles = serde_json::from_value(json!([
                {"id":"live","label":"Default","createdAt":1,
                 "config":{"type":"socks5","host":"live.invalid","port":1080}}
            ])).unwrap();
            data.hosts = ["manual", "inherited", "jump", "target", "direct", "override", "global"]
                .map(host).to_vec();
            for h in &mut data.hosts {
                if matches!(h.id.as_str(), "inherited" | "jump" | "direct" | "override") {
                    h.group = Some("prod/web".into());
                }
                match h.id.as_str() {
                    "manual" => h.proxy_profile_id = Some("deleted".into()),
                    "target" => h.host_chain = Some(serde_json::from_value(json!({"hostIds":["jump"]})).unwrap()),
                    "direct" => h.direct_proxy = Some(true),
                    "override" => h.proxy_profile_id = Some("live".into()),
                    _ => {}
                }
            }
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.settings_runtime.as_mut().unwrap()
                .update_settings(|settings| settings.default_proxy_profile_id = Some("live".into()))
                .unwrap();
            for id in ["manual", "inherited", "target"] {
                assert!(ssh(s, id).is_none(), "{id} must not bypass its saved proxy");
            }
            assert!(ssh(s, "direct").unwrap().proxy.is_none());
            for id in ["override", "global"] {
                assert_eq!(ssh(s, id).unwrap().proxy.unwrap().host, "live.invalid");
            }
            s.settings_runtime.as_mut().unwrap()
                .update_settings(|settings| settings.default_proxy_profile_id = Some("deleted".into()))
                .unwrap();
            assert!(ssh(s, "global").unwrap().proxy.is_none());
            assert!(ssh(s, "inherited").is_none());
        });
    });
}
