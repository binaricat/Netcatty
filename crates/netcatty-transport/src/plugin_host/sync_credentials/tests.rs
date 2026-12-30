use super::*;
use netcatty_domain::MemorySecretStore;
use std::io::Write;

const PLUGIN: &str = "org.example.cloud";
const PROVIDER: &str = "org.example.cloud.main";
const OTHER: &str = "org.example.cloud.other";
const KEY: &str = "sync-credential";
const PIN: &str = "sync-credential:pin";
const NEW: &str = "never-store-this-value-as-cleartext";

struct Fixture {
    _root: tempfile::TempDir,
    host: DefaultPluginHostService,
    item: HostProvider,
    other: HostProvider,
    data: PathBuf,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let pkg = root.path().join("cloud.ncpkg");
        let mut archive = zip::ZipWriter::new(fs::File::create(&pkg).unwrap());
        let manifest = json!({
            "manifestVersion":1,"name":"cloud","id":PLUGIN,"version":"1.0.0","publisher":"Example",
            "displayName":"Cloud","engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
            "main":{"browser":"index.js"},
            "activationEvents":[format!("onProvider:{PROVIDER}"),format!("onProvider:{OTHER}")],
            "permissions":{"required":["provider.sync"]},
            "contributes":{"providers":[{"id":PROVIDER,"kind":"sync","label":"Cloud",
                "configurationSchema":{"type":"object","properties":{
                    "bucket":{"type":"string"},"password":{"type":"string"},"pin":{"type":"string","writeOnly":true}
                },"required":["bucket","password","pin"],"additionalProperties":false}},
                {"id":OTHER,"kind":"sync","label":"Other"}]}
        });
        for (name, data) in [
            ("netcatty.plugin.json", manifest.to_string()),
            ("index.js", "export default {activate(){}}".to_owned()),
        ] {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(data.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        let device = Device::new(
            root.path().join("profile"),
            Arc::new(MemorySecretStore::default()),
        );
        let host =
            DefaultPluginHostService::new(root.path().join("plugins")).with_device(Some(device));
        host.install_ncpkg(&pkg).await.unwrap();
        host.set_enabled(PLUGIN, true).await.unwrap();
        let provider = |id| {
            host.providers("sync", "en")
                .unwrap()
                .into_iter()
                .find(|i| i.provider_id == id)
                .unwrap()
        };
        let item = provider(PROVIDER);
        let other = provider(OTHER);
        let data = host.sync_secret_root(PLUGIN, true).unwrap();
        Self {
            _root: root,
            host,
            item,
            other,
            data,
        }
    }

    fn stage(&self, secret: &str) -> StagedSyncCredentials {
        self.host
            .stage_sync_credentials(
                &self.item,
                json!({"bucket":"public","password":secret,"pin":"also-private"}),
                None,
            )
            .unwrap()
    }

    fn invoke(&self, method: &str, args: Value) -> Result<Option<Value>, &'static str> {
        secrets::invoke_pending(
            Some(&self.host.workers.sync_pending),
            &self.data,
            PLUGIN,
            self.host.workers.device.as_deref(),
            method,
            &args,
            &CancellationToken::new(),
        )
    }

    fn read(&self, key: &str) -> Option<Value> {
        self.invoke("secrets.readOwn", json!([key])).unwrap()
    }
}

#[tokio::test]
async fn scoped_before_commit_encrypted_after_commit_and_reused_on_restart() {
    let f = Fixture::new().await;
    let stage = f.stage(NEW);
    let reference = stage.credential.clone().unwrap();
    assert_eq!(stage.configuration, json!({"bucket":"public"}));
    assert_eq!(reference["key"], KEY);
    assert!(!reference.to_string().contains(NEW));
    assert_eq!(f.read(KEY), None);
    let grant = f
        .host
        .validate_sync_credential(&f.item, &reference)
        .unwrap();
    assert_eq!(f.read(KEY), None);
    grant.authorize().unwrap();
    assert_eq!(f.read(KEY), Some(json!(NEW)));
    assert_eq!(f.read(PIN), Some(json!("also-private")));
    assert_eq!(
        f.invoke("secrets.get", json!([KEY])).unwrap(),
        Some(reference.clone())
    );
    assert_eq!(
        f.invoke("resolveReference", json!([KEY, reference["id"]]))
            .unwrap(),
        Some(json!(NEW))
    );
    assert!(f.invoke("secrets.delete", json!([KEY])).is_err());
    assert!(!f.data.join("secrets.json").exists());
    f.invoke("secrets.set", json!(["unrelated", "safe"]))
        .unwrap();
    drop(grant);
    assert_eq!(f.read(KEY), None);
    stage.commit().unwrap();
    assert_eq!(f.read(KEY), Some(json!(NEW)));
    assert_eq!(f.read("unrelated"), Some(json!("safe")));
    let ciphertext = fs::read_to_string(f.data.join("secrets.json")).unwrap();
    assert!(!ciphertext.contains(NEW) && !ciphertext.contains("also-private"));
    let restarted = DefaultPluginHostService::new(f.host.plugins_root.clone())
        .with_device(f.host.workers.device.clone());
    let item = restarted
        .providers("sync", "en")
        .unwrap()
        .into_iter()
        .find(|i| i.provider_id == PROVIDER)
        .unwrap();
    let again = restarted
        .stage_sync_credentials(&item, json!({"bucket":"new"}), Some(reference.clone()))
        .unwrap();
    assert_eq!(again.credential, Some(reference));
    again.commit().unwrap();
}

#[tokio::test]
async fn cancellation_and_failed_metadata_write_leave_exact_original_ciphertext() {
    let f = Fixture::new().await;
    let path = f.data.join("secrets.json");
    assert!(f.stage(NEW).commit_with(|| false).is_err());
    assert!(!path.exists());
    let stage = f.stage("old");
    let old = stage.credential.clone().unwrap();
    stage.commit().unwrap();
    let original = fs::read(&path).unwrap();
    let device = f.host.workers.device.as_ref().unwrap();
    let baseline = Arc::strong_count(device);
    for iteration in 0..100 {
        let staged = f.stage(NEW);
        let pending = Arc::downgrade(staged.pending.as_ref().unwrap());
        let grant = f
            .host
            .validate_sync_credential(&f.item, staged.credential.as_ref().unwrap())
            .unwrap();
        grant.authorize().unwrap();
        assert_eq!(f.read(KEY), Some(json!(NEW)));
        if iteration % 2 == 0 {
            drop(staged);
        } else {
            staged.rollback().unwrap();
        }
        assert!(f.host.workers.sync_pending.0.lock().is_empty());
        assert!(pending.upgrade().is_none());
        assert_eq!(Arc::strong_count(device), baseline);
        assert_eq!(f.read(KEY), Some(json!("old")));
        drop(grant);
    }
    assert!(f
        .stage(NEW)
        .commit_with(|| {
            assert!(f.invoke("secrets.get", json!([KEY])).is_err());
            false
        })
        .is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(f.invoke("secrets.get", json!([KEY])).unwrap(), Some(old));
    assert_eq!(fs::read_dir(&f.data).unwrap().count(), 2);
}

#[tokio::test]
async fn forged_stale_cross_provider_and_concurrent_writes_are_rejected() {
    let f = Fixture::new().await;
    let mut forged = f.item.clone();
    forged.configuration_schema = None;
    assert!(f
        .host
        .stage_sync_credentials(&forged, json!({"pin":NEW}), None)
        .is_err());
    assert!(f
        .host
        .stage_sync_credentials(
            &f.item,
            json!({"bucket":"a","password":"x","pin":"p".repeat(65537)}),
            None
        )
        .is_err());
    assert_eq!(f.read(KEY), None);
    let stage = f.stage("old");
    let old = stage.credential.clone().unwrap();
    assert!(f.host.validate_sync_credential(&f.other, &old).is_err());
    assert!(f
        .host
        .stage_sync_credentials(&f.item, json!({"bucket":"b","password":"racing"}), None)
        .is_err());
    stage.commit().unwrap();
    assert!(f
        .host
        .stage_sync_credentials(&f.other, json!({}), Some(old.clone()))
        .is_err());
    assert!(f
        .host
        .stage_sync_credentials(&f.other, json!({"password":NEW}), None)
        .is_err());
    let change = f.stage(NEW);
    f.invoke("secrets.set", json!([KEY, "changed"])).unwrap();
    assert!(f
        .host
        .validate_sync_credential(&f.item, change.credential.as_ref().unwrap())
        .is_err());
    assert!(change.commit().is_err());
    assert_eq!(f.read(KEY), Some(json!("changed")));
    assert!(f
        .host
        .stage_sync_credentials(&f.item, json!({"bucket":"b"}), Some(old))
        .is_err());
    let other = f
        .invoke("secrets.set", json!(["ordinary", "unrelated"]))
        .unwrap()
        .unwrap();
    assert!(f.host.validate_sync_credential(&f.item, &other).is_err());
}

#[tokio::test]
async fn locking_or_disabling_revokes_an_active_stage_and_prevents_commit() {
    let f = Fixture::new().await;
    let staged = f.stage(NEW);
    let grant = f
        .host
        .validate_sync_credential(&f.item, staged.credential.as_ref().unwrap())
        .unwrap();
    grant.authorize().unwrap();
    f.host.set_plugins_locked(true);
    assert_eq!(f.read(KEY), None);
    drop(grant);
    assert!(staged.commit().is_err());
    assert!(!f.data.join("secrets.json").exists());
    let f = Fixture::new().await;
    let staged = f.stage(NEW);
    f.host.set_enabled(PLUGIN, false).await.unwrap();
    assert!(staged.commit().is_err());
    assert!(!f.data.join("secrets.json").exists());
}

#[tokio::test]
async fn disconnect_after_disable_or_retained_uninstall_deletes_only_bound_keys() {
    for uninstall in [false, true] {
        let f = Fixture::new().await;
        f.stage(NEW).commit().unwrap();
        f.host
            .stage_sync_credentials(&f.other, json!({"token":"other"}), None)
            .unwrap()
            .commit()
            .unwrap();
        f.invoke("secrets.set", json!(["ordinary", "safe"]))
            .unwrap();
        f.host.set_enabled(PLUGIN, false).await.unwrap();
        if uninstall {
            f.host.uninstall_package(PLUGIN, false).await.unwrap();
        }
        assert!(f.host.providers("sync", "en").unwrap().is_empty());
        f.host
            .clear_sync_credentials_for_provider(PROVIDER)
            .unwrap();
        assert_eq!(f.read(KEY), None);
        assert_eq!(f.read(PIN), None);
        assert_eq!(f.read("ordinary"), Some(json!("safe")));
        assert_eq!(f.read("sync-credential:token"), Some(json!("other")));
        f.host.clear_sync_credentials(&f.other).unwrap();
        assert_eq!(f.read("sync-credential:token"), None);
    }
}

#[tokio::test]
async fn disconnect_during_connect_revokes_the_staged_reference_and_prevents_late_commit() {
    let f = Fixture::new().await;
    f.stage("old").commit().unwrap();
    let stage = f.stage(NEW);
    let grant = f
        .host
        .validate_sync_credential(&f.item, stage.credential.as_ref().unwrap())
        .unwrap();
    grant.authorize().unwrap();
    assert_eq!(f.read(KEY), Some(json!(NEW)));
    f.host
        .clear_sync_credentials_for_provider(PROVIDER)
        .unwrap();
    assert_eq!(f.read(KEY), None);
    assert_eq!(f.read(PIN), None);
    drop(grant);
    assert!(stage.commit().is_err());
    assert!(!f.data.join("secrets.json").exists());
    assert!(f.host.workers.sync_pending.0.lock().is_empty());
}

#[tokio::test]
async fn failed_logout_restores_saved_keys_with_or_without_other_secrets() {
    for has_other in [false, true] {
        let f = Fixture::new().await;
        f.stage(NEW).commit().unwrap();
        if has_other {
            f.invoke("secrets.set", json!(["ordinary", "safe"]))
                .unwrap();
        }
        let path = f.data.join("secrets.json");
        let original = fs::read(&path).unwrap();
        f.host.uninstall_package(PLUGIN, false).await.unwrap();
        assert!(f
            .host
            .clear_sync_credentials_with(PLUGIN, PROVIDER, || {
                assert_eq!(path.exists(), has_other);
                false
            })
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(f.read(KEY), Some(json!(NEW)));
        assert_eq!(f.read(PIN), Some(json!("also-private")));
        f.host
            .clear_sync_credentials_with(PLUGIN, PROVIDER, || true)
            .unwrap();
        assert_eq!(path.exists(), has_other);
        if has_other {
            assert_eq!(f.read("ordinary"), Some(json!("safe")));
        }
    }
}
