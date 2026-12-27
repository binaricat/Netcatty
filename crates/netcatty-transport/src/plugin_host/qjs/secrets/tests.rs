use super::*;
use crate::plugin_host::{DefaultPluginHostService, HostViewSession};
use netcatty_domain::{DomainError, MemorySecretStore, SecretStore};

const OWN: &str = "com.example.writer";
const OTHER: &str = "com.example.reader";
const KEY: &str = "private-token-field";
const VALUE: &str = "never-persist-this-in-clear";

fn call(dir: &Path, device: &Device, method: &str, args: Json) -> rpc::Outcome {
    invoke(
        dir,
        OWN,
        Some(device),
        method,
        &args,
        &CancellationToken::new(),
    )
}

#[test]
fn conditional_secret_creation_never_overwrites_or_rotates_an_existing_reference() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let device = Device::new(data.join("profile"), Arc::new(MemorySecretStore::default()));
    let create = |value| call(data, &device, "secrets.setIfAbsent", json!([KEY, value]));
    assert_eq!(create(VALUE), Ok(Some(json!(true))));
    let path = data.join("secrets.json");
    let before = fs::read(&path).unwrap();
    assert_eq!(create("late"), Ok(Some(json!(false))));
    assert!(before == fs::read(path).unwrap());
    assert_eq!(call(data, &device, "secrets.readOwn", json!([KEY])), Ok(Some(json!(VALUE))));
}

#[test]
fn encrypted_records_survive_restart_with_opaque_rotating_references() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let system = Arc::new(MemorySecretStore::default());
    let profile = data.join("profile");
    let first = Device::new(profile.clone(), system.clone());
    let reference = call(data, &first, "secrets.set", json!([KEY, VALUE]))
        .unwrap()
        .unwrap();
    assert_eq!(reference["kind"], "secret");
    assert_eq!(reference["key"], KEY);
    assert!(reference["id"].as_str().unwrap().len() >= 16);
    assert!(!reference.to_string().contains(VALUE));
    drop(first);

    let path = data.join("secrets.json");
    let written = fs::read_to_string(&path).unwrap();
    for marker in [KEY, VALUE, reference["id"].as_str().unwrap()] {
        assert!(!written.contains(marker));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let next = Device::new(profile, system);
    assert_eq!(
        call(data, &next, "secrets.get", json!([KEY])),
        Ok(Some(reference.clone()))
    );
    for method in ["secrets.getPlaintext", "secrets.readOwn"] {
        assert_eq!(
            call(data, &next, method, json!([KEY])),
            Ok(Some(json!(VALUE)))
        );
    }
    let replaced = call(data, &next, "secrets.set", json!([KEY, "replacement"]))
        .unwrap()
        .unwrap();
    assert_ne!(replaced["id"], reference["id"]);
    assert_eq!(call(data, &next, "secrets.delete", json!([KEY])), Ok(None));
    assert_eq!(call(data, &next, "secrets.readOwn", json!([KEY])), Ok(None));
    assert!(!path.exists());
}

#[test]
fn copied_tampered_plaintext_and_wrong_key_files_are_never_read_or_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let device = Device::new(data.join("profile"), Arc::new(MemorySecretStore::default()));
    let other = Device::new(
        data.join("other-profile"),
        Arc::new(MemorySecretStore::default()),
    );
    call(data, &device, "secrets.set", json!([KEY, VALUE])).unwrap();
    other.protect_private_data("other", b"warmup").unwrap();
    assert_eq!(call(data, &other, "secrets.set", json!([KEY, "changed"])), Err(IO));
    let path = data.join("secrets.json");
    let original = fs::read(&path).unwrap();
    let mut damaged = original.clone();
    let i = damaged.len() / 2;
    damaged[i] = if damaged[i] == b'A' { b'B' } else { b'A' };
    for (plugin, bytes) in [
        (OTHER, original),
        (OWN, damaged),
        (OWN, serde_json::to_vec(&json!({(KEY): VALUE})).unwrap()),
    ] {
        fs::write(&path, &bytes).unwrap();
        for method in [
            "secrets.readOwn",
            "secrets.get",
            "secrets.delete",
            "secrets.set",
        ] {
            assert_eq!(
                invoke(
                    data,
                    plugin,
                    Some(&device),
                    method,
                    &json!([KEY, VALUE, {"pluginId":OWN}]),
                    &CancellationToken::new()
                ),
                Err(IO)
            );
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

struct Unavailable;
impl SecretStore for Unavailable {
    fn get_secret(&self, _: &str) -> std::result::Result<Option<String>, DomainError> {
        Err(DomainError::SecretStore("sensitive provider error".into()))
    }
    fn set_secret(&self, _: &str, _: &str) -> std::result::Result<(), DomainError> {
        Err(DomainError::SecretStore("sensitive provider error".into()))
    }
    fn delete_secret(&self, _: &str) -> std::result::Result<(), DomainError> {
        unreachable!()
    }
}

#[test]
fn missing_or_denied_protection_fails_closed_without_mutation_or_error_details() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let profile = data.join("profile");
    let device = Device::new(profile.clone(), Arc::new(Unavailable));
    let path = data.join("secrets.json");
    let args = json!([KEY, VALUE]);
    assert_eq!(
        invoke(
            data,
            OWN,
            None,
            "secrets.set",
            &args,
            &CancellationToken::new()
        ),
        Err(IO)
    );
    assert_eq!(call(data, &device, "secrets.set", args.clone()), Err(IO));
    assert!(!path.exists());
    assert!(!profile.join("storage-key-id").exists());
    let working = Device::new(profile, Arc::new(MemorySecretStore::default()));
    call(data, &working, "secrets.set", args.clone()).unwrap();
    let encrypted = fs::read(&path).unwrap();
    for method in ["secrets.getPlaintext", "secrets.set", "secrets.delete"] {
        assert_eq!(call(data, &device, method, args.clone()), Err(IO));
    }
    assert_eq!(fs::read(path).unwrap(), encrypted);
}

#[test]
fn repeated_maximum_values_respect_quotas_and_release_file_locks_and_device() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let device = Device::new(data.join("profile"), Arc::new(MemorySecretStore::default()));
    let weak = Arc::downgrade(&device);
    let key = "猫".repeat(256);
    let secret = "a".repeat(MAX_SECRET_BYTES);
    for _ in 0..32 {
        call(data, &device, "secrets.set", json!([key, secret])).unwrap();
        assert_eq!(
            call(data, &device, "secrets.readOwn", json!([key])),
            Ok(Some(json!(secret)))
        );
        call(data, &device, "secrets.delete", json!([key])).unwrap();
    }
    assert_eq!(
        call(
            data,
            &device,
            "secrets.set",
            json!([format!("{key}a"), secret])
        ),
        Err(BAD)
    );
    assert_eq!(
        call(
            data,
            &device,
            "secrets.set",
            json!([key, format!("{secret}a")])
        ),
        Err(BAD)
    );
    for index in 0..15 {
        call(
            data,
            &device,
            "secrets.set",
            json!([index.to_string(), secret]),
        )
        .unwrap();
    }
    let path = data.join("secrets.json");
    let encrypted = fs::read(&path).unwrap();
    assert_eq!(
        call(data, &device, "secrets.set", json!(["16", secret])),
        Err("Plugin secrets quota exceeded")
    );
    assert_eq!(fs::read(&path).unwrap(), encrypted);
    drop(device);
    assert!(weak.upgrade().is_none());
}

#[tokio::test]
async fn approval_is_redacted_denied_and_revoked_writes_never_reach_disk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let data = root.join("data").join(OWN);
    fs::create_dir_all(&data).unwrap();
    let entry = root.join("entry.js");
    fs::write(
        &entry,
        r#"
import { definePlugin } from "@netcatty/plugin-sdk";
export default definePlugin({ async activate(ctx) {
    let denied = false;
    try { await ctx.secrets.set("first", "confidential"); } catch { denied = true; }
    if (!denied) throw Error();
    denied = false;
    try { await ctx.secrets.setIfAbsent("first", "confidential"); } catch { denied = true; }
    if (!denied) throw Error();
    await ctx.secrets.set("second", "confidential");
}});
"#,
    )
    .unwrap();
    let device = Device::new(root.join("profile"), Arc::new(MemorySecretStore::default()));
    let host = DefaultPluginHostService::new(root.to_owned()).with_device(Some(device));
    host.restore_permission_modes(BTreeMap::from([(format!("{OWN}:secrets"), "ask".into())]));
    let mut requests = host.plugin_requests();
    let view = format!("{OWN}.page");
    let session = HostViewSession::semantic(
        &host.workers,
        OWN,
        HostViewLaunch {
            root: root.into(),
            entry,
            storage_dir: data.clone(),
            view_id: view.clone(),
            instance_id: "main".into(),
            params: Json::Null,
        },
        json!({
            "id": OWN, "version": "1",
            "permissions": {"required":["views","secrets"]},
            "contributes": {"views":[{"id": view}]}
        }),
    )
    .unwrap();
    for i in 0..3 {
        let req = tokio::time::timeout(Duration::from_secs(3), requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(req.plugin_id, OWN);
        assert_eq!(req.method, if i == 1 { "secrets.setIfAbsent" } else { "secrets.set" });
        assert!(req.ask && req.args.is_null() && req.payload_bytes.is_none());
        if i < 2 {
            req.deny();
        } else {
            host.set_plugins_locked(true);
            req.respond(Ok(None));
        }
    }
    assert!(
        tokio::time::timeout(Duration::from_secs(3), session.updates().recv())
            .await
            .unwrap()
            .is_err()
    );
    assert!(!data.join("secrets.json").exists());
}

#[tokio::test]
async fn uninstall_clear_removes_only_own_ciphertext() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let device = Device::new(root.join("profile"), Arc::new(MemorySecretStore::default()));
    let host = DefaultPluginHostService::new(root.into()).with_device(Some(device.clone()));
    let data = root.join("data").join(OWN);
    let other = root.join("data").join(OTHER);
    for (id, folder) in [(OWN, &data), (OTHER, &other)] {
        fs::create_dir_all(folder).unwrap();
        invoke(
            folder,
            id,
            Some(&device),
            "secrets.set",
            &json!([KEY, VALUE]),
            &CancellationToken::new(),
        )
        .unwrap();
    }
    host.uninstall_package(OWN, false).await.unwrap();
    assert_eq!(
        call(&data, &device, "secrets.readOwn", json!([KEY])),
        Ok(Some(json!(VALUE)))
    );
    host.uninstall_package(OWN, true).await.unwrap();
    assert!(!data.exists());
    assert_eq!(
        invoke(
            &other,
            OTHER,
            Some(&device),
            "secrets.readOwn",
            &json!([KEY]),
            &CancellationToken::new()
        ),
        Ok(Some(json!(VALUE)))
    );
}
