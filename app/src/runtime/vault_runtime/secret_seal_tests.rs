use super::super::*;
use super::*;

#[test]
fn ssh_key_private_key_is_sealed_in_secret_store_and_scrubbed_from_vault_json() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nSECRET_BODY_MATERIAL_LINE\n-----END OPENSSH PRIVATE KEY-----\n";
    let key = vault
        .import_ssh_key("prod-key", pem, Some("ssh-ed25519 AAAA prod".into()), None)
        .unwrap();

    // On-disk vault.json must NOT contain plaintext private key material.
    let disk_raw = fs::read_to_string(dir.path().join("vault.json")).unwrap();
    assert!(
        !disk_raw.contains("SECRET_BODY_MATERIAL_LINE"),
        "vault.json must not contain plaintext SshKey.private_key"
    );
    let disk: Value = serde_json::from_str(&disk_raw).unwrap();
    assert_eq!(disk["payload"]["keys"][0]["privateKey"], "");
    assert_eq!(disk["payload"]["keys"][0][KEY_PRIVATE_KEY_MARKER], true);

    // Reopen hydrates private_key transparently from SecretStore.
    let mut reopened = vault.reopen().unwrap();
    assert_eq!(reopened.payload().keys[0].private_key, pem.trim());

    // Export payload also hydrates private_key and strips internal marker.
    let exported = reopened.payload_for_export_locked(false).unwrap();
    assert_eq!(exported.keys[0].private_key, pem.trim());
    assert!(!exported.keys[0].extras.contains_key(KEY_PRIVATE_KEY_MARKER));

    // Delete removes key:{id}:private-key from SecretStore.
    assert!(reopened.delete_ssh_key(&key.id).unwrap());
    assert!(reopened
        .load_secret(&key_private_key_slot(&key.id))
        .unwrap()
        .is_none());
}

#[test]
fn host_totp_uri_is_sealed_in_secret_store_and_deleted_with_host() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let secret_uri = "otpauth://totp/Netcatty:alice@prod?secret=JBSWY3DPEHPK3PXP&issuer=Netcatty";
    let host = Host {
        id: "host-totp-1".into(),
        label: "Prod MFA".into(),
        hostname: "prod.example.com".into(),
        username: "alice".into(),
        os: "linux".into(),
        totp: Some(netcatty_domain::models::HostTotpConfig {
            uri: secret_uri.into(),
            auto_submit: Some(true),
            prompt_pattern: None,
            extras: Default::default(),
        }),
        ..Host::default()
    };
    vault.save_edited_host(host, None).unwrap();

    let disk_raw = fs::read_to_string(dir.path().join("vault.json")).unwrap();
    assert!(
        !disk_raw.contains("JBSWY3DPEHPK3PXP"),
        "vault.json must not contain plaintext Host.totp.uri"
    );
    let disk: Value = serde_json::from_str(&disk_raw).unwrap();
    assert_eq!(disk["payload"]["hosts"][0]["totp"]["uri"], "");
    assert_eq!(disk["payload"]["hosts"][0][HOST_TOTP_URI_MARKER], true);

    // Reopen hydrates totp.uri transparently.
    let mut reopened = vault.reopen().unwrap();
    let loaded = reopened.find_domain_host("host-totp-1").unwrap();
    assert_eq!(loaded.totp.as_ref().unwrap().uri, secret_uri);
    assert_eq!(
        reopened.host_totp_uri(loaded).unwrap().as_deref(),
        Some(secret_uri)
    );

    // Deleting host deletes host:totp-uri:{id} from SecretStore.
    assert!(reopened.delete_host("host-totp-1").unwrap());
    assert!(reopened
        .load_secret(&host_totp_uri_slot("host-totp-1"))
        .unwrap()
        .is_none());
}

#[test]
fn unreadable_enc_v1_private_key_and_totp_survive_non_secret_edits() {
    let dir = tempfile::tempdir().unwrap();
    let enc_totp = format!(
        "enc:v1:{}",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            [b"v10".as_slice(), &[0x41u8; 32]].concat(),
        )
    );
    let enc_key = format!(
        "enc:v1:{}",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            [b"v10".as_slice(), &[0x42u8; 32]].concat(),
        )
    );
    let raw_vault = serde_json::json!({
        "schemaVersion": 1,
        "payload": {
            "hosts": [{
                "id": "h-enc",
                "label": "Enc Host",
                "hostname": "enc.example.com",
                "username": "root",
                "os": "linux",
                "totp": { "uri": enc_totp, "autoSubmit": false }
            }],
            "keys": [{
                "id": "k-enc",
                "label": "Enc Key",
                "type": "ED25519",
                "privateKey": enc_key,
                "source": "imported",
                "category": "key",
                "created": 1
            }],
            "snippets": [],
            "syncedAt": 1
        }
    });
    fs::write(dir.path().join("vault.json"), raw_vault.to_string()).unwrap();

    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    // Non-secret label edit on unreadable enc:v1 key must NOT wipe ciphertext.
    vault
        .update_ssh_key("k-enc", "Renamed Enc Key", "", "", "", "", false)
        .unwrap();
    // Non-secret edit on host with unreadable enc:v1 TOTP must NOT wipe ciphertext.
    let mut host = vault.find_domain_host("h-enc").unwrap().clone();
    host.label = "Renamed Enc Host".into();
    vault.save_edited_host(host, None).unwrap();

    let disk: Value =
        serde_json::from_slice(&fs::read(dir.path().join("vault.json")).unwrap()).unwrap();
    assert_eq!(disk["payload"]["keys"][0]["label"], "Renamed Enc Key");
    assert_eq!(disk["payload"]["keys"][0]["privateKey"], enc_key);
    assert_eq!(disk["payload"]["hosts"][0]["totp"]["uri"], enc_totp);
}

#[test]
fn boot_quarantines_legacy_biometric_and_webauthn_keys_into_legacy_keys_json() {
    let dir = tempfile::tempdir().unwrap();
    let raw_vault = serde_json::json!({
        "schemaVersion": 1,
        "payload": {
            "hosts": [],
            "keys": [
                {
                    "id": "legacy-bio",
                    "label": "Old Biometric",
                    "type": "ECDSA",
                    "privateKey": "",
                    "source": "biometric",
                    "category": "key",
                    "created": 1
                },
                {
                    "id": "legacy-webauthn",
                    "label": "Old WebAuthn",
                    "type": "ECDSA",
                    "privateKey": "",
                    "source": "imported",
                    "credentialId": "cred-123",
                    "rpId": "example.com",
                    "category": "key",
                    "created": 2
                },
                {
                    "id": "valid-ed25519",
                    "label": "Valid Key",
                    "type": "ED25519",
                    "privateKey": "-----BEGIN OPENSSH PRIVATE KEY-----\nVALID\n-----END OPENSSH PRIVATE KEY-----\n",
                    "source": "imported",
                    "category": "key",
                    "created": 3
                }
            ],
            "snippets": [],
            "syncedAt": 1
        }
    });
    fs::write(dir.path().join("vault.json"), raw_vault.to_string()).unwrap();

    let vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    assert_eq!(vault.payload().keys.len(), 1);
    assert_eq!(vault.payload().keys[0].id, "valid-ed25519");

    let quarantined: Vec<Value> =
        serde_json::from_slice(&fs::read(dir.path().join(LEGACY_KEYS_FILE)).unwrap()).unwrap();
    assert_eq!(quarantined.len(), 2);
    assert!(quarantined.iter().any(|k| k["id"] == "legacy-bio"));
    assert!(quarantined.iter().any(|k| k["id"] == "legacy-webauthn"));
}

#[cfg(unix)]
#[test]
fn fido_sk_keygen_wires_ssh_askpass_and_handles_pin_prompt_without_python3() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let mock_keygen = tmp.path().join("mock-ssh-keygen");
    // Build a valid OpenSSH binary key blob with `sk-ssh-ed25519@openssh.com` pubkey algorithm.
    fn push_ssh_str(buf: &mut Vec<u8>, data: &[u8]) {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        buf.extend_from_slice(data);
    }
    let mut pub_blob = Vec::new();
    push_ssh_str(&mut pub_blob, b"sk-ssh-ed25519@openssh.com");
    push_ssh_str(&mut pub_blob, &[0x11u8; 32]);
    push_ssh_str(&mut pub_blob, b"ssh:");
    let mut key_blob = Vec::new();
    key_blob.extend_from_slice(b"openssh-key-v1\0");
    push_ssh_str(&mut key_blob, b"none");
    push_ssh_str(&mut key_blob, b"none");
    push_ssh_str(&mut key_blob, b"");
    key_blob.extend_from_slice(&1u32.to_be_bytes());
    push_ssh_str(&mut key_blob, &pub_blob);
    push_ssh_str(&mut key_blob, &[]);
    let sk_b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &key_blob);
    let pub_b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &pub_blob);
    let script = format!(
        r#"#!/bin/sh
set -eu
if [ "${{SSH_ASKPASS_REQUIRE:-}}" != "force" ]; then
  echo "missing SSH_ASKPASS_REQUIRE=force" >&2
  exit 2
fi
PIN=$("$SSH_ASKPASS" "Enter PIN for ED25519-SK key:")
if [ "$PIN" != "4321" ]; then
  echo "unexpected pin: $PIN" >&2
  exit 3
fi
OUT=""
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-f" ]; then
    OUT="$2"
    shift 2
  else
    shift 1
  fi
done
printf '%s\n' '-----BEGIN OPENSSH PRIVATE KEY-----' '{sk_b64}' '-----END OPENSSH PRIVATE KEY-----' > "$OUT"
printf '%s\n' 'sk-ssh-ed25519@openssh.com {pub_b64} test@netcatty' > "$OUT.pub"
"#
    );
    fs::write(&mock_keygen, script).unwrap();
    fs::set_permissions(&mock_keygen, fs::Permissions::from_mode(0o755)).unwrap();

    let (events_tx, events_rx) = async_channel::bounded(16);
    let responder = std::thread::spawn(move || {
        let ev = events_rx.recv_blocking().expect("receive PIN prompt");
        match ev {
            netcatty_transport::types::TransportEvent::Prompt(
                netcatty_transport::types::AuthPrompt::FidoPrompt { kind, respond, .. },
            ) => {
                assert_eq!(kind, netcatty_transport::types::FidoPromptKind::Pin);
                let _ = respond.send_blocking(Some("4321".into()));
            }
            other => panic!("expected FidoPrompt, got {other:?}"),
        }
    });

    // Guard NETCATTY_SSH_KEYGEN_PATH via mutex-free unique env check (restored on drop).
    let prev = std::env::var_os("NETCATTY_SSH_KEYGEN_PATH");
    unsafe { std::env::set_var("NETCATTY_SSH_KEYGEN_PATH", &mock_keygen) };
    let res = VaultRuntime::prepare_generated_key_with_events(
        "yubikey-test",
        KeyType::Ed25519Sk,
        None,
        SshKeyGenerationOptions::default(),
        Some(events_tx),
    );
    match prev {
        Some(v) => unsafe { std::env::set_var("NETCATTY_SSH_KEYGEN_PATH", v) },
        None => unsafe { std::env::remove_var("NETCATTY_SSH_KEYGEN_PATH") },
    }
    responder.join().unwrap();

    let generated = res.expect("FIDO2 SK keygen with askpass must succeed");
    assert_eq!(generated.key.key_type, KeyType::Ed25519Sk);
}
