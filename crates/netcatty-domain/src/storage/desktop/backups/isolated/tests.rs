use super::*;
use std::sync::Arc;

mod interruption;

#[test]
#[ignore = "requires Node 22.12+ and NETCATTY_ELECTRON_REPO with both release tags"]
fn released_local_payloads_reopen_without_erasing_uncollected_data() {
    let output = std::process::Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/test-lab/backup-assembly.cjs"
        ))
        .arg(std::env::var_os("NETCATTY_ELECTRON_REPO").unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines = String::from_utf8(output.stdout).unwrap();
    assert_eq!(lines.lines().count(), 2);
    for line in lines.lines() {
        let sample: Value = serde_json::from_str(line).unwrap();
        exercise_restore(Some(&sample));
    }
}

fn fixture() -> Value {
    json!({
        "hosts":[{"id":"j","hostname":"jump.invalid","label":"Jump","password":"marker-j"},
            {"id":"h","hostname":"target.invalid","label":"Target","hostChain":{"hostIds":["j"]},"identityId":"i","proxyProfileId":"p",
             "protocols":[{"protocol":"telnet","enabled":true,"port":2323}],
             "environmentVariables":[{"name":"LANG","value":"C"}]}],
        "keys":[{"id":"k","type":"ED25519","label":"test","privateKey":"marker-k","passphrase":"marker-pass","created":1,"category":"key","source":"imported"}],
        "identities":[{"id":"i","username":"demo","label":"id","authMethod":"key","keyId":"k","password":"marker-i","created":1}],
        "proxyProfiles":[{"id":"p","label":"proxy","createdAt":1,"config":{"type":"socks5","host":"proxy.invalid","port":1080,"password":"marker-p"}}],
        "groupConfigs":[],"customGroups":[],"portForwardingRules":[],"syncedAt":1
    })
}

#[test]
fn provider_restore_requires_fresh_source_and_existing_target_authority() {
    use crate::storage::provider_fields::{
        decrypt_secret_field_with_store, CREDENTIAL_KEYRING_ACCOUNT,
    };
    let target = MemorySecretStore::default();
    let sentinel = Uuid::new_v4().to_string();
    let make = || {
        serde_json::from_value::<SyncPayload>(json!({"settings":{"ai":{
            "providers":[{"id":"one","apiKey":format!("enc:v1:{}",BASE64.encode([1]))}]
        }}}))
        .unwrap()
    };
    let source = |_: &[u8]| Ok(Zeroizing::new(sentinel.clone()));
    let mut first = make();
    providers::reprotect(&mut first, &SyncPayload::default(), &target, source).unwrap();
    let sealed = first.raw_settings_json.as_ref().unwrap()["ai"]["providers"][0]["apiKey"]
        .as_str()
        .unwrap();
    let account = target
        .get_secret(CREDENTIAL_KEYRING_ACCOUNT)
        .unwrap()
        .unwrap();
    assert!(providers::reprotect(&mut make(), &first, &target, |_| Err(invalid())).is_err());
    target.delete_secret(CREDENTIAL_KEYRING_ACCOUNT).unwrap();
    assert!(providers::reprotect(&mut make(), &first, &target, source).is_err());
    assert!(target
        .get_secret(CREDENTIAL_KEYRING_ACCOUNT)
        .unwrap()
        .is_none());
    target
        .set_secret(CREDENTIAL_KEYRING_ACCOUNT, &account)
        .unwrap();
    let mut retry = make();
    providers::reprotect(&mut retry, &first, &target, source).unwrap();
    assert!(retry.raw_settings_json == first.raw_settings_json);
    assert!(
        decrypt_secret_field_with_store(sealed, &target)
            .value
            .as_ref()
            == Some(&sentinel)
    );
    let mut foreign = make();
    foreign.raw_settings_json.as_mut().unwrap()["ai"]["webSearchConfig"] =
        json!({"credentialSlot":Uuid::new_v4()});
    assert!(providers::reprotect(&mut foreign, &first, &target, source).is_err());
}

#[test]
fn restore_keeps_only_local_file_references_and_disarms_forwarding() {
    let mut raw = fixture();
    raw["keys"][0] = json!({"id":"k","type":"ED25519","label":"local","privateKey":"",
        "filePath":"~/.ssh/local","created":1,"category":"key","source":"reference"});
    raw["portForwardingRules"] = json!([{"id":"f","label":"forward","type":"local",
        "bindAddress":"127.0.0.1","localPort":18199,"remoteHost":"db.invalid","remotePort":5432,
        "createdAt":1,"hostId":"h","autoStart":true,"autoReconnect":true}]);
    let history = History { root: PathBuf::new() };
    let decode = |current: &SyncPayload| {
        let record = serde_json::from_value(json!({"id":"one","reason":"before_restore",
            "createdAt":1234,"payloadEncoding":"safeStorage-v1","payloadData":"fixture"})).unwrap();
        history.decode(record, current, |_| Ok(Zeroizing::new(raw.to_string())))
    };
    let mut current = SyncPayload::default();
    assert!(decode(&current).is_err());
    current.keys = serde_json::from_value(raw["keys"].clone()).unwrap();
    let restored = decode(&current).unwrap();
    assert_eq!(restored.identities[0].key_id.as_deref(), Some("k"));
    assert_eq!(restored.keys[0].file_path.as_deref(), Some("~/.ssh/local"));
    let rule = &restored.port_forwarding_rules[0];
    assert_eq!(rule.host_id.as_deref(), Some("h"));
    assert_eq!(rule.auto_start, Some(false));
    assert_eq!(rule.auto_reconnect, Some(true));
    current.keys[0].file_path = Some("~/.ssh/other".into());
    assert!(decode(&current).is_err());
}

#[test]
fn rejects_incomplete_graph_and_unreviewed_fields_as_a_unit() {
    let validate = |raw: &Value| super::validate(raw, &SyncPayload::default());
    validate(&fixture()).unwrap();
    for field in [
        "hosts",
        "keys",
        "identities",
        "groupConfigs",
        "customGroups",
        "portForwardingRules",
    ] {
        let mut bad = fixture();
        bad.as_object_mut().unwrap().remove(field);
        assert!(validate(&bad).is_err(), "{field}");
    }
    for field in [
        "knownHosts",
        "aiSessions",
        "browserBookmarks",
        "settings",
        "pluginSidecars",
    ] {
        let mut bad = fixture();
        bad[field] = Value::Null;
        assert!(validate(&bad).is_err(), "{field}");
    }
    for pointer in [
        "/hosts/1/hostChain/hostIds/0",
        "/hosts/1/identityId",
        "/identities/0/keyId",
        "/hosts/1/proxyProfileId",
    ] {
        let mut bad = fixture();
        *bad.pointer_mut(pointer).unwrap() = "missing".into();
        assert!(validate(&bad).is_err(), "{pointer}");
    }
    for (key, value) in [
        ("keywordHighlightEnabled", json!("true")),
        ("keywordHighlightRules", json!({"id": "r1"})),
    ] {
        let mut bad = fixture();
        bad["hosts"][1][key] = value;
        assert!(validate(&bad).is_err(), "{key}");
    }
    let mut bad = fixture();
    bad["hosts"][1]["futureSecret"] = "unsupported".into();
    assert!(validate(&bad).is_err());
    for (field, value) in [
        ("protocols", json!([{"protocol":"local"}])),
        ("protocols", json!([{"protocol":"mosh","moshServerPath":"custom"}])),
        ("protocols", json!([{"protocol":"ssh","command":"unknown"}])),
        ("environmentVariables", json!([{"name":"A","value":"B","unknown":true}])),
    ] {
        let mut bad = fixture();
        bad["hosts"][1][field] = value;
        assert!(validate(&bad).is_err(), "{field}");
    }
    let mut bad = fixture();
    bad["futureRoot"] = json!({"opaque":true});
    assert!(validate(&bad).is_err());
    let mut bad = fixture();
    bad["browserBookmarks"] = json!([{"id":"b","title":"Example","url":"https://example.invalid","scope":"all-hosts","hostId":null,"icon":"","color":"","order":0,"createdAt":1,"updatedAt":2,"future":42}]);
    let typed: SyncPayload = serde_json::from_value(bad.clone()).unwrap();
    assert!(serde_json::to_value(typed).unwrap()["browserBookmarks"][0]
        .get("future")
        .is_none());
    assert!(validate(&bad).is_err());
    bad["browserBookmarks"][0]
        .as_object_mut()
        .unwrap()
        .remove("future");
    validate(&bad).unwrap();
    let mut bad = fixture();
    bad["keys"][0]["privateKey"] = "enc:v1:unresolved".into();
    assert!(validate(&bad).is_err());
    let mut bad = fixture();
    bad["portForwardingRules"] = json!([{"id":"f","hostId":"missing"}]);
    assert!(validate(&bad).is_err());
}

#[test]
fn original_is_read_only_even_on_interruption_clear_and_reopen() {
    exercise_restore(None);
}

fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(tree(&path));
            entries.insert(path, None);
        } else {
            entries.insert(path.clone(), Some(fs::read(path).unwrap()));
        }
    }
    entries
}

fn exercise_restore(sample: Option<&Value>) {
    let temp = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let data = History {
        root: temp.join("electron"),
    };
    let dir = data.root.join("vault-backups");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault-backup-one.json");
    let envelope = json!({"id":"one","reason":"before_restore","createdAt":1234,"preview":{"hostCount":2},"payloadEncoding":"safeStorage-gzip-v1","payloadData":BASE64.encode(b"token")});
    let envelope = sample.map_or(envelope, |s| s["record"].clone());
    let bytes = serde_json::to_vec(&envelope).unwrap();
    fs::write(&path, &bytes).unwrap();
    let mut items = vec![];
    data.add_backups(&mut items);
    assert_eq!(items.len(), 1);
    assert!(items[0].is_electron());
    assert_eq!(items[0].host_count, 2);
    let native = temp.join("native");
    let system = Arc::new(MemorySecretStore::default());
    let reopen =
        || FileVaultStore::with_device(native.clone(), Device::new(native.clone(), system.clone()));
    let store = reopen();
    let secrets = ProfileSecrets::new(store.device.clone().unwrap(), "vault");
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    serde_json::to_writer(&mut gzip, &fixture()).unwrap();
    let encoded = BASE64.encode(gzip.finish().unwrap());
    if sample.is_none() {
        let selected = Some(items[0].file_digest);
        let read = || data.read_with(&store, &path, selected, &SyncPayload::default(), |_, _| {
            Ok(Zeroizing::new(encoded.clone()))
        });
        // No secret has ever been written. Reading a valid source may proceed,
        // but must not provision a key before the protection transaction.
        fs::create_dir_all(&native).unwrap();
        assert_eq!(read().unwrap().hosts.len(), 2);
        assert_eq!(fs::read_dir(&native).unwrap().count(), 0);
        for name in ["credentials", "backups", "storage-key.lock"] {
            let evidence = native.join(name);
            fs::write(&evidence, []).unwrap();
            assert!(matches!(read(), Err(DomainError::SecretStore(_))));
            fs::remove_file(evidence).unwrap();
        }
    }
    secrets.set_secret("fixture", "synthetic").unwrap();
    let initial: VaultSnapshot = serde_json::from_value(json!({"payload":{
        "hosts":[{"id":"old","label":"old","hostname":"old.invalid","extraFixture":42}],
        "futureLocal":{"keep":42},"settings":{"theme":"dark"},"pluginSidecars":{"version":1,"entries":[]},
        "noteGroups":["local-only"],"browserBookmarks":[{"id":"existing","title":"Example","url":"https://example.invalid","scope":"all-hosts","hostId":null,"icon":"","color":"","order":0,"createdAt":1,"updatedAt":2}],
        "aiSessions":[{"id":"local"}],"knownHosts":[{"id":"local","hostname":"old.invalid","port":22,"keyType":"ssh-ed25519","publicKey":"old","discoveredAt":1}]
    }})).unwrap();
    store.save_snapshot(&initial).unwrap();
    let before = fs::read(store.vault_file_path()).unwrap();
    let key = generate_backup_key();
    let selected = Some(items[0].file_digest);
    let slot = "local-vault-backup-key";
    for existing in [None, Some(BASE64.encode(key))] {
        if let Some(value) = &existing {
            secrets.set_secret(slot, value).unwrap();
        }
        let untouched = tree(&temp);
        let denied = store.restore_from(
            || panic!("must not provision a backup key"),
            None,
            Default::default(),
            |_| panic!("must not collect preferences"),
            |_, _| panic!("must not prepare a restore"),
            |current| {
                data.read_with(&store, &path, selected, current, |_, _| {
                    Err(DomainError::SecretStore("source access revoked".into()))
                })
            },
        );
        assert!(matches!(denied, Err(DomainError::SecretStore(s)) if s == "source access revoked"));
        assert_eq!(secrets.get_secret(slot).unwrap(), existing);
        assert_eq!(tree(&temp), untouched);
    }
    let mut other = envelope.clone();
    other["payloadData"] = json!(BASE64.encode(b"other"));
    fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
    let mut refreshed = vec![];
    data.add_backups(&mut refreshed);
    assert_eq!(refreshed[0].bytes, items[0].bytes);
    assert_ne!(refreshed[0].file_digest, items[0].file_digest);
    assert!(
        matches!(data.read_with(&store, &path, selected, &initial.payload, |_, _| panic!()),
        Err(DomainError::Storage(s)) if s.contains("Backup changed"))
    );
    assert_eq!(fs::read(store.vault_file_path()).unwrap(), before);
    fs::write(&path, &bytes).unwrap();
    assert!(store
        .restore_with_backup(&path, &key, 1, Default::default(), |_, _| Ok(()))
        .is_err());
    assert!(data
        .read_with(
            &store,
            &temp.join("vault-backup-one.json"),
            selected,
            &initial.payload,
            |_, _| panic!()
        )
        .is_err());
    assert!(data
        .read_with(
            &FileVaultStore::with_dir(native.clone()),
            &path,
            selected,
            &initial.payload,
            |_, _| panic!()
        )
        .is_err());
    assert!(matches!(
        data.read_with(&store, &path, selected, &initial.payload, |_, _| Err(
            DomainError::InterruptedVaultApply
        )),
        Err(DomainError::InterruptedVaultApply)
    ));
    let encoded = sample.map_or(encoded, |s| s["encoded"].as_str().unwrap().to_owned());
    let sentinels = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()].map(|id| id.to_string());
    if sample.is_some() {
        let untouched = tree(&temp);
        let denied = data.read_with(
            &store,
            &path,
            selected,
            &initial.payload,
            |_, blob| match blob {
                b"token" => Ok(Zeroizing::new(encoded.clone())),
                [1] => Ok(Zeroizing::new(sentinels[0].clone())),
                _ => Err(invalid()),
            },
        );
        assert!(denied.is_err());
        assert!(tree(&temp) == untouched);
    }
    let restore = |abort: bool| {
        store.restore_from(
            || Ok(key),
            None,
            Default::default(),
            |_| Ok(()),
            |latest, candidate| {
                if abort {
                    return Err(invalid());
                }
                crate::storage::provider_fields::verify_local_restore(
                    latest.payload.raw_settings_json.as_ref(),
                    candidate.payload.raw_settings_json.as_ref(),
                    &ProfileSecrets::new(reopen().device.unwrap(), "ai"),
                    |_| panic!(),
                )?;
                for group in &mut candidate.payload.group_configs {
                    group.sanitize_for_vault();
                }
                for host in &mut candidate.payload.hosts {
                    host.apply_local_host_defaults();
                }
                Ok(())
            },
            |current| {
                data.read_with(&store, &path, selected, current, |root, blob| {
                    assert_eq!(root, data.root);
                    match blob {
                        b"token" => Ok(Zeroizing::new(encoded.clone())),
                        [n @ 1..=3] => Ok(Zeroizing::new(sentinels[*n as usize - 1].clone())),
                        _ => Err(invalid()),
                    }
                })
            },
        )
    };
    assert!(restore(true).is_err());
    assert_eq!(fs::read(store.vault_file_path()).unwrap(), before);
    assert_eq!(reopen().load_snapshot().unwrap().payload.hosts[0].id, "old");
    restore(false).unwrap();
    let disk = fs::read_to_string(store.vault_file_path()).unwrap();
    assert!(!disk.contains("marker-"));
    let restored = serde_json::to_value(reopen().load_snapshot().unwrap().payload).unwrap();
    assert_eq!(restored["browserBookmarks"][0]["id"], "existing");
    if sample.is_some() {
        assert_eq!(restored["noteGroups"], json!([]));
        assert_eq!(restored["knownHosts"][0]["id"], "kh");
        assert_eq!(restored["aiSessions"][0]["deviceState"]["fixture"], 42);
        assert_eq!(restored["groupConfigs"][0]["username"], "demo");
        assert_eq!(restored["customGroups"][0], "Fleet");
        assert_eq!(restored["hosts"][1]["group"], "Fleet");
        assert_eq!(restored["hosts"][1]["tags"][0], "blue");
        assert_eq!(restored["hosts"][1]["lastConnectedAt"], 123);
        assert_eq!(restored["portForwardingRules"][0]["hostId"], "h");
        assert_eq!(restored["portForwardingRules"][0]["status"], "inactive");
        let cold = ProfileSecrets::new(reopen().device.unwrap(), "ai");
        for (path, expected) in [
            "/settings/ai/providers/0/apiKey",
            "/settings/ai/providers/0/customHeaders/X-Test",
            "/settings/ai/webSearchConfig/apiKey",
        ]
        .into_iter()
        .zip(&sentinels)
        {
            let sealed = restored.pointer(path).unwrap().as_str().unwrap();
            assert!(sealed.starts_with("enc:v1:") && !disk.contains(expected));
            let result =
                crate::storage::provider_fields::decrypt_secret_field_with_store(sealed, &cold);
            assert!(result.value.as_ref() == Some(expected));
        }
    } else {
        for field in ["protocols", "environmentVariables", "hostChain", "identityId", "proxyProfileId"] {
            assert_eq!(restored["hosts"][1][field], fixture()["hosts"][1][field]);
        }
        assert_eq!(restored["noteGroups"], json!(["local-only"]));
        assert_eq!(restored["knownHosts"][0]["id"], "local");
        assert_eq!(restored["aiSessions"][0]["id"], "local");
    }
    assert_eq!(restored["futureLocal"]["keep"], 42);
    assert_eq!(restored["pluginSidecars"]["version"], 1);
    // Do not reissue an old cloud preference as a fresh local restore command.
    assert_eq!(restored.get("settings").is_some(), sample.is_some());
    for pointer in [
        "/hosts/0/password",
        "/keys/0/privateKey",
        "/keys/0/passphrase",
        "/identities/0/password",
        "/proxyProfiles/0/config/password",
        "/hosts/1/hostChain/hostIds/0",
        "/hosts/1/identityId",
        "/hosts/1/proxyProfileId",
        "/identities/0/keyId",
    ] {
        assert_eq!(
            restored.pointer(pointer).unwrap(),
            fixture().pointer(pointer).unwrap()
        );
    }
    let old = store.list_backups().unwrap();
    assert_eq!(old.len(), 1);
    let untouched = tree(&temp);
    let missing = store.restore_with_settings(
        &old[0].path,
        Some(old[0].file_digest),
        None,
        || panic!("do not replace a missing key"),
        1,
        Default::default(),
        |_| panic!(),
        |_, _| panic!(),
    );
    assert!(matches!(missing, Err(DomainError::Crypto(_))));
    assert_eq!(tree(&temp), untouched);
    assert_eq!(
        store.read_backup(&old[0].path, &key).unwrap().payload.hosts[0].extras["extraFixture"],
        42
    );
    if sample.is_some() {
        restore(false).unwrap();
        let again = reopen()
            .load_snapshot()
            .unwrap()
            .payload
            .raw_settings_json
            .unwrap();
        assert!(again == restored["settings"]);
        assert!(store.read_backup(&old[0].path, &key).is_ok());
        let mut edited = reopen().load_snapshot().unwrap();
        edited.payload.hosts[0].label = "Edited relay".into();
        store.save_snapshot(&edited).unwrap();
        restore(false).unwrap();
        let backups = store.list_backups().unwrap();
        assert!(backups.iter().any(|b| b.file_digest == old[0].file_digest));
        assert!(backups.iter().any(|b| {
            store.read_backup(&b.path, &key).unwrap().payload.hosts[0].label == "Edited relay"
        }));
    }
    let disk = fs::read_to_string(store.vault_file_path()).unwrap();
    store.clear_backups().unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let marker = fs::read_to_string(native.join("storage-key-id")).unwrap();
    let saved = system.get_secret(&marker).unwrap().unwrap();
    system
        .set_secret(&marker, &BASE64.encode(generate_backup_key()))
        .unwrap();
    assert!(data
        .read_with(&store, &path, selected, &initial.payload, |_, _| panic!())
        .is_err());
    system.delete_secret(&marker).unwrap();
    assert!(data
        .read_with(&store, &path, selected, &initial.payload, |_, _| panic!())
        .is_err());
    assert_eq!(fs::read_to_string(store.vault_file_path()).unwrap(), disk);
    system.set_secret(&marker, &saved).unwrap();
    let linked = dir.join("vault-backup-linked.json");
    fs::hard_link(&path, &linked).unwrap();
    assert!(data
        .read_with(&store, &linked, selected, &initial.payload, |_, _| panic!())
        .is_err());
    fs::remove_file(linked).unwrap();
    let mut plain = envelope;
    plain["payloadEncoding"] = "plain-json-v1".into();
    fs::write(&path, serde_json::to_vec(&plain).unwrap()).unwrap();
    assert!(data
        .read_with(&store, &path, selected, &initial.payload, |_, _| panic!())
        .is_err());
    fs::remove_dir_all(temp).unwrap();
}
