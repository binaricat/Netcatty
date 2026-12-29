use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        GroupConfig, Host, HostTotpConfig, Identity, IdentityAuthMethod, KeyCategory, KeySource,
        KeyType, ProxyConfig, ProxyProfile, ProxyType, SshKey, SyncPayload,
    };
    use std::collections::BTreeMap;

    fn sample_enc_v10() -> String {
        let mut blob = [0u8; 19];
        blob[0..3].copy_from_slice(b"v10");
        format!("enc:v1:{}", BASE64.encode(blob))
    }

    fn sample_payload() -> SyncPayload {
        let enc = sample_enc_v10();
        SyncPayload {
            hosts: vec![Host {
                id: "h1".into(),
                label: "prod".into(),
                hostname: "prod.example".into(),
                username: "root".into(),
                password: Some(enc.clone()),
                port: Some(22),
                ..Host::default()
            }],
            keys: vec![SshKey {
                id: "k1".into(),
                label: "key".into(),
                key_type: KeyType::Ed25519,
                key_size: None,
                private_key: enc,
                public_key: None,
                certificate: None,
                passphrase: None,
                save_passphrase: None,
                source: KeySource::Imported,
                category: KeyCategory::Key,
                created: 1,
                file_path: None,
                order: None,
                extras: BTreeMap::new(),
            }],
            synced_at: 1,
            ..SyncPayload::default()
        }
    }

    #[test]
    fn detects_complete_v10_and_v11_and_dpapi_and_rejects_short_or_intermediate() {
        let enc = sample_enc_v10();
        assert!(is_encrypted_credential_placeholder(Some(&enc)));
        assert_eq!(sanitize_credential_value(Some(&enc)), None);
        assert_eq!(
            sanitize_credential_value(Some("hunter2")).as_deref(),
            Some("hunter2")
        );

        // Intermediate v10 length (24 bytes: neither CBC 19/35 nor GCM >= 31) -> rejected
        let mut intermediate = [0u8; 24];
        intermediate[0..3].copy_from_slice(b"v10");
        assert!(!is_encrypted_credential_placeholder(Some(&format!(
            "enc:v1:{}",
            BASE64.encode(intermediate)
        ))));

        // GCM v11 length (31 bytes) -> accepted
        let mut gcm = [0u8; 31];
        gcm[0..3].copy_from_slice(b"v11");
        assert!(is_encrypted_credential_placeholder(Some(&format!(
            "enc:v1:{}",
            BASE64.encode(gcm)
        ))));

        // Windows DPAPI prefix + 1 byte -> accepted
        let mut dpapi = DPAPI_BLOB_PREFIX.to_vec();
        dpapi.push(0xaa);
        let dpapi_b64 = BASE64.encode(&dpapi);
        assert!(dpapi_b64.starts_with("AQAAANCMnd8"));
        assert!(is_encrypted_credential_placeholder(Some(&format!(
            "enc:v1:{dpapi_b64}"
        ))));

        // Header-only enc:v1:djEw -> rejected
        assert!(!is_encrypted_credential_placeholder(Some("enc:v1:djEw")));
    }

    #[test]
    fn vault_stored_key_hydration_matches_official_rules() {
        let enc = sample_enc_v10();
        assert!(is_vault_stored_key_source(Some(KeySource::Imported)));
        assert!(is_vault_stored_key_source(Some(KeySource::Generated)));
        assert!(!is_vault_stored_key_source(Some(KeySource::Reference)));

        assert!(needs_vault_stored_key_hydration(
            Some(KeySource::Imported),
            Some(&enc)
        ));
        assert!(needs_vault_stored_key_hydration(
            Some(KeySource::Generated),
            Some("")
        ));
        assert!(!needs_vault_stored_key_hydration(
            Some(KeySource::Imported),
            Some("-----BEGIN OPENSSH PRIVATE KEY-----")
        ));
        assert!(!needs_vault_stored_key_hydration(
            Some(KeySource::Reference),
            Some(&enc)
        ));
    }

    #[test]
    fn find_and_strip_cover_all_11_secret_fields() {
        let enc = sample_enc_v10();
        let mut p = sample_payload();
        p.hosts[0].telnet_password = Some(enc.clone());
        p.hosts[0].proxy_config = Some(ProxyConfig {
            kind: ProxyType::Http,
            host: "p.local".into(),
            port: 3128,
            username: Some("u".into()),
            password: Some(enc.clone()),
            identity_id: None,
            command: None,
            extras: BTreeMap::new(),
        });
        p.hosts[0].totp = Some(HostTotpConfig {
            uri: enc.clone(),
            auto_submit: Some(true),
            prompt_pattern: None,
            extras: BTreeMap::new(),
        });
        p.keys[0].passphrase = Some(enc.clone());
        p.identities.push(Identity {
            id: "id-1".into(),
            label: "I".into(),
            username: "u".into(),
            domain: None,
            auth_method: IdentityAuthMethod::Password,
            password: Some(enc.clone()),
            key_id: None,
            created: 1,
            order: None,
            extras: BTreeMap::new(),
        });
        p.proxy_profiles.push(ProxyProfile {
            id: "pp-1".into(),
            label: "P".into(),
            config: ProxyConfig {
                kind: ProxyType::Socks5,
                host: "s.local".into(),
                port: 1080,
                username: None,
                password: Some(enc.clone()),
                identity_id: None,
                command: None,
                extras: BTreeMap::new(),
            },
            order: None,
            created_at: 1,
            updated_at: None,
            extras: BTreeMap::new(),
        });
        p.group_configs.push(GroupConfig {
            path: "prod".into(),
            password: Some(enc.clone()),
            telnet_password: Some(enc.clone()),
            proxy_config: Some(ProxyConfig {
                kind: ProxyType::Http,
                host: "gp.local".into(),
                port: 8080,
                username: None,
                password: Some(enc),
                identity_id: None,
                command: None,
                extras: BTreeMap::new(),
            }),
            ..GroupConfig::default()
        });

        let paths = find_sync_payload_encrypted_credential_paths(&p);
        assert_eq!(
            paths,
            vec![
                "hosts[0].password",
                "hosts[0].telnetPassword",
                "hosts[0].proxyConfig.password",
                "hosts[0].totp.uri",
                "keys[0].privateKey",
                "keys[0].passphrase",
                "identities[0].password",
                "proxyProfiles[0].config.password",
                "groupConfigs[0].password",
                "groupConfigs[0].telnetPassword",
                "groupConfigs[0].proxyConfig.password",
            ]
        );

        let stripped = strip_sync_payload_encrypted_credentials(&p);
        assert_eq!(stripped.hosts[0].password, None);
        assert_eq!(stripped.hosts[0].totp, None);
        assert_eq!(stripped.keys[0].private_key, "");
        assert_eq!(stripped.keys[0].passphrase, None);
        assert!(find_sync_payload_encrypted_credential_paths(&stripped).is_empty());
    }

    #[test]
    fn heal_poisoned_secrets_prefers_preferred_then_fallback_and_respects_explicit_deletions() {
        let poisoned = sample_payload();
        let mut preferred = sample_payload();
        preferred.hosts[0].password = Some("preferred-secret".into());
        preferred.keys[0].private_key = "PREFERRED_PRIVATE_KEY".into();
        let mut fallback = sample_payload();
        fallback.hosts[0].password = Some("base-secret".into());
        fallback.keys[0].private_key = "BASE_PRIVATE_KEY".into();

        let healed = heal_poisoned_secrets_for_merge(&poisoned, &preferred, Some(&fallback));
        assert_eq!(healed.hosts[0].password.as_deref(), Some("preferred-secret"));
        assert_eq!(healed.keys[0].private_key, "PREFERRED_PRIVATE_KEY");

        // When preferred key is also poisoned, fall back to base
        let mut pref_poisoned_key = preferred.clone();
        pref_poisoned_key.keys[0].private_key = sample_enc_v10();
        let healed_fb =
            heal_poisoned_secrets_for_merge(&poisoned, &pref_poisoned_key, Some(&fallback));
        assert_eq!(healed_fb.hosts[0].password.as_deref(), Some("preferred-secret"));
        assert_eq!(healed_fb.keys[0].private_key, "BASE_PRIVATE_KEY");

        // Explicit preferred deletion (present entity, password = None) MUST win over fallback
        let mut pref_deleted = sample_payload();
        pref_deleted.hosts[0].label = "renamed-on-poisoned-device".into();
        pref_deleted.hosts[0].password = None;
        let mut poisoned_renamed = sample_payload();
        poisoned_renamed.hosts[0].label = "renamed-on-poisoned-device".into();
        let healed_del =
            heal_poisoned_secrets_for_merge(&poisoned_renamed, &pref_deleted, Some(&fallback));
        assert_eq!(healed_del.hosts[0].password, None);
        assert_eq!(healed_del.hosts[0].label, "renamed-on-poisoned-device");
    }

    fn push_ssh_str(buf: &mut Vec<u8>, bytes: &[u8]) {
        buf.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        buf.extend_from_slice(bytes);
    }

    fn build_fake_openssh_private_key(alg: &str, comment_hint: &str) -> String {
        let mut pub_blob = Vec::new();
        push_ssh_str(&mut pub_blob, alg.as_bytes());
        push_ssh_str(&mut pub_blob, &[0x42; 32]);

        let mut blob = Vec::new();
        blob.extend_from_slice(b"openssh-key-v1\0");
        push_ssh_str(&mut blob, b"none");
        push_ssh_str(&mut blob, b"none");
        push_ssh_str(&mut blob, b"");
        blob.extend_from_slice(&1u32.to_be_bytes());
        push_ssh_str(&mut blob, &pub_blob);
        push_ssh_str(&mut blob, comment_hint.as_bytes());
        format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----",
            BASE64.encode(blob)
        )
    }

    #[test]
    fn key_type_detection_decodes_openssh_body_and_honors_private_precedence() {
        let ecdsa384 = build_fake_openssh_private_key("ecdsa-sha2-nistp384", "fake-rsa-comment");
        assert_eq!(
            detect_ssh_key_type(Some(&ecdsa384), Some("ssh-ed25519 AAAA")),
            SshKeyTypeInfo {
                key_type: KeyType::Ecdsa,
                key_size: Some(384),
            }
        );

        let rsa = build_fake_openssh_private_key("ssh-rsa", "ed25519");
        assert_eq!(
            detect_ssh_key_type(Some(&rsa), None),
            SshKeyTypeInfo {
                key_type: KeyType::Rsa,
                key_size: None,
            }
        );

        let sk = build_fake_openssh_private_key("sk-ssh-ed25519@openssh.com", "");
        assert_eq!(
            detect_ssh_key_type(Some(&sk), None),
            SshKeyTypeInfo {
                key_type: KeyType::Ed25519Sk,
                key_size: None,
            }
        );

        // Fallback to public key when private key absent; default ED25519 when unrecognizable
        assert_eq!(
            detect_ssh_key_type(None, Some("ecdsa-sha2-nistp521 AAAA comment")),
            SshKeyTypeInfo {
                key_type: KeyType::Ecdsa,
                key_size: Some(521),
            }
        );
        assert_eq!(
            detect_ssh_key_type(None, Some("unrecognized")),
            SshKeyTypeInfo {
                key_type: KeyType::Ed25519,
                key_size: None,
            }
        );
    }

    #[test]
    fn known_hosts_upsert_cert_fingerprint_and_creation_match_official() {
        // Build a synthetic v01 ed25519 host certificate and verify fingerprint matches inner pubkey
        let raw_ed25519_key = [0x11u8; 32];
        let mut inner_pub = Vec::new();
        push_ssh_str(&mut inner_pub, b"ssh-ed25519");
        push_ssh_str(&mut inner_pub, &raw_ed25519_key);
        let expected_fp = sha256_unpadded_base64(&inner_pub);

        let mut cert = Vec::new();
        push_ssh_str(&mut cert, b"ssh-ed25519-cert-v01@openssh.com");
        push_ssh_str(&mut cert, b"nonce-bytes");
        push_ssh_str(&mut cert, &raw_ed25519_key);
        cert.extend_from_slice(&1u64.to_be_bytes()); // serial
        cert.extend_from_slice(&2u32.to_be_bytes()); // host cert
        push_ssh_str(&mut cert, b"host-cert-1");
        push_ssh_str(&mut cert, b"");
        cert.extend_from_slice(&0u64.to_be_bytes());
        cert.extend_from_slice(&u64::MAX.to_be_bytes());
        push_ssh_str(&mut cert, b"");
        push_ssh_str(&mut cert, b"");
        push_ssh_str(&mut cert, b"");
        push_ssh_str(&mut cert, b"ca-key");
        push_ssh_str(&mut cert, b"ca-sig");

        assert_eq!(extract_certificate_public_key(&cert).as_deref(), Some(inner_pub.as_slice()));
        let cert_line = format!("ssh-ed25519-cert-v01@openssh.com {} root@host", BASE64.encode(&cert));
        assert_eq!(fingerprint_from_public_key(Some(&cert_line)), expected_fp);
        assert_eq!(
            fingerprint_from_public_key(Some(&format!("SHA256:{expected_fp}=="))),
            expected_fp
        );

        // Malformed truncated cert falls back to full blob hash
        let truncated = &cert[..cert.len() - 4];
        assert!(extract_certificate_public_key(truncated).is_none());
        let bad_line = format!("ssh-ed25519-cert-v01@openssh.com {}", BASE64.encode(truncated));
        assert_eq!(
            fingerprint_from_public_key(Some(&bad_line)),
            sha256_unpadded_base64(truncated)
        );

        // create_known_host_from_host_key_info + upsert_known_host
        let info = HostKeyInfoLike {
            hostname: "Prod.Example.Com".into(),
            port: None,
            key_type: "ssh-ed25519".into(),
            fingerprint: expected_fp.clone(),
            public_key: None,
            known_host_id: None,
        };
        let mut kh = create_known_host_from_host_key_info(&info, Some(2222), 1000, Some("abc"));
        assert_eq!(kh.id, "kh-1000-abc");
        assert_eq!(kh.port, 2222);
        assert_eq!(kh.public_key, format!("SHA256:{expected_fp}"));
        kh.converted_to_host_id = Some("host-1".into());

        // Case-insensitive selector match preserves id, discovered_at, converted_to_host_id
        let incoming = crate::models::KnownHost {
            id: "kh-new".into(),
            hostname: "  prod.example.com  ".into(),
            port: 2222,
            key_type: "ssh-ed25519".into(),
            public_key: format!("ssh-ed25519 {}", BASE64.encode(&inner_pub)),
            fingerprint: Some(expected_fp.clone()),
            discovered_at: 2000,
            last_seen: Some(2500),
            converted_to_host_id: None,
            order: None,
            extras: BTreeMap::new(),
        };
        let mut history = kh.clone();
        history.id = "history".into();
        history.hostname = "[prod.example.com]".into();
        history.key_type = "SSH-ED25519".into();
        history.public_key = "different".into();
        history.fingerprint = None;
        let mut unrelated = history.clone();
        unrelated.id = "other-port".into();
        unrelated.port = 22;
        let merged = upsert_known_host(&[kh, history, unrelated], incoming.clone());
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[1].id, "history");
        assert_eq!(merged[1].public_key, incoming.public_key);
        assert_eq!(merged[1].fingerprint, incoming.fingerprint);
        assert_eq!(merged[2].public_key, "different");
        assert_eq!(merged[0].id, "kh-1000-abc");
        assert_eq!(merged[0].discovered_at, 1000);
        assert_eq!(merged[0].converted_to_host_id.as_deref(), Some("host-1"));
        assert_eq!(merged[0].last_seen, Some(2500));
    }

    #[test]
    fn port_forwarding_persistence_and_proxy_profiles_helpers_match_official() {
        use crate::models::{PortForwardRule, PortForwardStatus, PortForwardType};
        let active = PortForwardRule {
            id: "pf-1".into(),
            label: "Web".into(),
            order: Some(1),
            kind: PortForwardType::Local,
            local_port: 8080,
            bind_address: "127.0.0.1".into(),
            remote_host: Some("10.0.0.1".into()),
            remote_port: Some(80),
            host_id: Some("h1".into()),
            auto_start: Some(true),
            auto_reconnect: Some(true),
            status: PortForwardStatus::Active,
            error: Some("stale".into()),
            created_at: 100,
            last_used_at: Some(200),
            extras: BTreeMap::new(),
        };
        let errored = PortForwardRule {
            id: "pf-2".into(),
            status: PortForwardStatus::Error,
            error: Some("port in use".into()),
            ..active.clone()
        };
        let persisted = to_persisted_port_forwarding_rules(&[active.clone(), errored.clone()]);
        assert_eq!(persisted[0].status, PortForwardStatus::Inactive);
        assert_eq!(persisted[0].error, None);
        assert_eq!(persisted[1].status, PortForwardStatus::Inactive);
        assert_eq!(persisted[1].error, None);

        let migrated = migrate_port_forwarding_rules_from_storage(&[active, errored]);
        assert_eq!(migrated[0].status, PortForwardStatus::Inactive);
        assert_eq!(migrated[0].error, None);
        assert_eq!(migrated[1].status, PortForwardStatus::Error);
        assert_eq!(migrated[1].error.as_deref(), Some("port in use"));

        // Proxy profile normalization, materialization, and reference cleanup
        assert_eq!(
            normalize_manual_proxy_config(Some(&ProxyConfig {
                kind: ProxyType::Http,
                host: "  ".into(),
                port: 8080,
                username: None,
                password: None,
                identity_id: None,
                command: None,
                extras: BTreeMap::new(),
            })),
            None
        );
        let cmd_norm = normalize_manual_proxy_config(Some(&ProxyConfig {
            kind: ProxyType::Command,
            host: "ignored.local".into(),
            port: 1080,
            username: Some("u".into()),
            password: Some("p".into()),
            identity_id: Some("id-1".into()),
            command: Some("  nc -X connect %h %p ".into()),
            extras: BTreeMap::new(),
        }))
        .unwrap();
        assert_eq!(cmd_norm.host, "");
        assert_eq!(cmd_norm.port, 0);
        assert!(cmd_norm.username.is_none() && cmd_norm.password.is_none() && cmd_norm.identity_id.is_none());
        assert_eq!(cmd_norm.command.as_deref(), Some("nc -X connect %h %p"));

        let id_norm = normalize_manual_proxy_config(Some(&ProxyConfig {
            kind: ProxyType::Socks5,
            host: " proxy.local ".into(),
            port: 1080,
            username: Some("manual".into()),
            password: Some("secret".into()),
            identity_id: Some("ident-1".into()),
            command: Some("stale".into()),
            extras: BTreeMap::new(),
        }))
        .unwrap();
        assert_eq!(id_norm.host, "proxy.local");
        assert_eq!(id_norm.identity_id.as_deref(), Some("ident-1"));
        assert!(id_norm.username.is_none() && id_norm.password.is_none() && id_norm.command.is_none());

        let profile = ProxyProfile {
            id: "prof-1".into(),
            label: "Corp".into(),
            config: id_norm.clone(),
            created_at: 1,
            updated_at: None,
            order: None,
            extras: BTreeMap::new(),
        };
        let mut hosts = vec![Host {
            id: "h1".into(),
            proxy_profile_id: Some("prof-1".into()),
            ..Default::default()
        }];
        let mat = materialize_host_proxy_profile(&hosts[0], &[profile]);
        assert_eq!(mat.proxy_config, Some(id_norm));

        let mut gcs = vec![GroupConfig {
            path: "Prod".into(),
            proxy_profile_id: Some("prof-1".into()),
            ..Default::default()
        }];
        assert!(remove_proxy_profile_references("prof-1", &mut hosts, &mut gcs));
        assert!(hosts[0].proxy_profile_id.is_none());
        assert!(gcs[0].proxy_profile_id.is_none());
    }
}
