use super::*;
use crate::traits::PluginHostService;
use netcatty_domain::{
    convergent_sync::{envelope, state::create_convergent_sync_state},
    crypto::{CryptoService, EncryptMeta, WebCryptoCompatibleCrypto},
};
use std::io::Write;

const ID: &str = "org.example.opaque";
const PROVIDER: &str = "org.example.opaque.store";

// No fake Rust transport. Install the same browser package shape used by
// third parties. Only its remote account and object store are simulated.
const JS: &str = include_str!("tests/store.js");

struct Fixture {
    host: Arc<DefaultPluginHostService>,
    item: HostProvider,
    _root: tempfile::TempDir,
}

impl Fixture {
    async fn install() -> Self {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("store.ncpkg");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&package).unwrap());
        let manifest = json!({
            "manifestVersion":1,"name":"opaque","id":ID,"version":"1.0.0","publisher":"Example",
            "displayName":"Opaque","engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
            "main":{"browser":"index.js"},"activationEvents":[format!("onProvider:{PROVIDER}")],
            "permissions":{"required":["provider.sync","storage"]},
            "contributes":{"providers":[{"id":PROVIDER,"label":"Store","kind":"sync"}]}
        });
        for (name, contents) in [
            ("netcatty.plugin.json", manifest.to_string()),
            ("index.js", JS.to_owned()),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(contents.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let host = Arc::new(DefaultPluginHostService::new(root.path().join("plugins")));
        host.install_ncpkg(&package).await.unwrap();
        host.set_enabled(ID, true).await.unwrap();
        for name in ["provider.sync", "storage"] {
            let revision = host
                .permission_snapshot(ID, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(ID, name, "allow", &revision)
                .unwrap();
        }
        let item = host.providers("sync", "en").unwrap().pop().unwrap();
        Self {
            host,
            item,
            _root: root,
        }
    }
    fn service(&self, configuration: Value) -> PluginSyncProvider {
        PluginSyncProvider::new(self.host.clone(), self.item.clone(), configuration, None).unwrap()
    }
}

fn encrypted(convergent: bool, size: usize) -> (SyncedFile, Value) {
    let crypto = WebCryptoCompatibleCrypto;
    let key = crypto.derive_key("test-only", &[7; 32], 100).unwrap();
    let mut document = json!({"private":"local secret".repeat(size)});
    if convergent {
        document["convergentSync"] =
            envelope::encode(&create_convergent_sync_state(), &document).unwrap();
    }
    let file = crypto
        .encrypt_cloud_document(
            &document,
            &key,
            EncryptMeta {
                version: 1,
                updated_at: 1_700_000_000_000,
                device_id: "unit".into(),
                device_name: Some("示例".into()),
                app_version: "1".into(),
                sync_schema_version: convergent.then_some(2),
            },
        )
        .unwrap();
    (
        serde_json::from_value(serde_json::to_value(file).unwrap()).unwrap(),
        document,
    )
}

#[tokio::test]
async fn installed_provider_round_trips_encrypted_single_and_streamed_replica() {
    let fixture = Fixture::install().await;
    let adapter = fixture.service(json!({}));
    assert_eq!(adapter.provider(), CloudProviderKind::Plugin);
    assert_eq!(adapter.plugin_provider_id(), Some(PROVIDER));
    assert_eq!(
        adapter
            .test_connection()
            .await
            .unwrap()
            .account_name
            .as_deref(),
        Some("Demo")
    );
    adapter.disconnect().await.unwrap();
    assert_eq!(adapter.connect().await.unwrap()["id"], "one");
    for (convergent, size) in [(false, 1), (true, 30_000)] {
        let (file, plain) = encrypted(convergent, size);
        let (_, condition) = adapter.pull_for_write().await.unwrap();
        assert_eq!(
            adapter
                .push_checked(&file, condition.as_ref())
                .await
                .unwrap(),
            KEY
        );
        let wire = serde_json::to_vec(&file).unwrap();
        assert!(!String::from_utf8_lossy(&wire).contains("local secret"));
        let fresh = fixture.service(json!({}));
        let read = fresh.pull_verified().await.unwrap().unwrap();
        assert_eq!(serde_json::to_vec(&read).unwrap(), wire);
        let domain = serde_json::from_value(serde_json::to_value(read).unwrap()).unwrap();
        assert_eq!(
            WebCryptoCompatibleCrypto
                .decrypt_cloud_document(&domain, "test-only")
                .unwrap(),
            plain
        );
        let list = fresh.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].size, Some(wire.len() as u64));
        assert_eq!(list[0].id, KEY);
    }
    assert!(adapter.delete("elsewhere").await.is_err());
    adapter.delete(KEY).await.unwrap();
    assert!(adapter.pull().await.unwrap().is_none());
}

#[tokio::test]
async fn stale_reads_and_account_changes_never_replace_the_newer_object() {
    let fixture = Fixture::install().await;
    for plain in [false, true] {
        let a = fixture.service(json!({"plain":plain}));
        let b = fixture.service(json!({"plain":plain}));
        let (old, _) = encrypted(false, 2);
        let (new, _) = encrypted(true, 2);
        let (_, absent) = a.pull_for_write().await.unwrap();
        b.push(&old).await.unwrap();
        assert!(matches!(
            a.push_checked(&new, absent.as_ref()).await,
            Err(TransportError::CloudConflict(412))
        ));
        let (_, stale) = a.pull_for_write().await.unwrap();
        let changed = fixture.service(json!({"plain":plain,"user":"different"}));
        assert!(matches!(
            changed.push_checked(&new, stale.as_ref()).await,
            Err(TransportError::CloudConflict(412))
        ));
        b.push(&new).await.unwrap();
        assert!(matches!(
            a.delete(KEY).await,
            Err(TransportError::CloudConflict(412))
        ));
        assert!(matches!(
            a.push(&old).await,
            Err(TransportError::CloudConflict(412))
        ));
        assert_eq!(a.pull().await.unwrap().unwrap().payload, new.payload);
        assert!(matches!(
            a.push_checked(&old, stale.as_ref()).await,
            Err(TransportError::CloudConflict(412))
        ));
        b.delete(KEY).await.unwrap();
    }
}

#[tokio::test]
async fn rejects_plaintext_oversize_corruption_and_disabled_provider() {
    let fixture = Fixture::install().await;
    let adapter = fixture.service(json!({}));
    let (file, _) = encrypted(false, 1);
    let mut bad = file.clone();
    bad.payload = r#"{"password":"local secret"}"#.into();
    assert!(adapter.push(&bad).await.is_err());
    assert!(fixture
        .service(json!({"small":true}))
        .push(&file)
        .await
        .is_err());
    assert!(fixture
        .service(json!({"switched":true}))
        .test_connection()
        .await
        .is_err());
    assert!(adapter.pull().await.unwrap().is_none());
    let error = fixture
        .service(json!({"corrupt":true}))
        .push(&file)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("verification failed"), "{error}");
    assert!(adapter.pull().await.is_err());
    fixture.host.set_enabled(ID, false).await.unwrap();
    assert!(adapter.connect().await.is_err());
    assert!(adapter.push(&file).await.is_err());
}

#[tokio::test]
async fn fresh_adapters_release_the_host_after_one_hundred_cycles() {
    let fixture = Fixture::install().await;
    let host = Arc::downgrade(&fixture.host);
    let (mut file, _) = encrypted(false, 1);
    for n in 1..=100 {
        let service = fixture.service(json!({}));
        let (previous, condition) = service.pull_for_write().await.unwrap();
        assert_eq!(previous.map_or(0, |f| f.meta.version), n - 1);
        file.meta.version = n;
        service
            .push_checked(&file, condition.as_ref())
            .await
            .unwrap();
        service.disconnect().await.unwrap();
        drop(service);
        assert_eq!(host.strong_count(), 1);
    }
    drop(fixture);
    assert!(host.upgrade().is_none());
}

#[tokio::test]
async fn preserves_the_exact_electron_vault_bytes_and_decrypts_after_restart() {
    // Captured from Electron's EncryptionService.encryptPayload and
    // encryptedObjectStorageAsCloudAdapter.upload with synthetic inputs.
    let electron = r#"{"meta":{"version":1,"updatedAt":1797764917599,"deviceId":"unit","deviceName":"示例","appVersion":"1","iv":"lUU1543v+Y+tGfOE","salt":"mQum5XzuW8ElqNMJIkpCIZ1gfIeueWSG2cwSxC9GqTM=","algorithm":"AES-256-GCM","kdf":"PBKDF2","kdfIterations":600000},"payload":"1yCFQ7hSK4h0CHIPupLLGqO1t7iFFR2gglR2wVdk97HWOIWFXGlEWEmoiCh8QrfSWVQ0m52y0GIaob681BDBgVxMLq3xdqFu2vyqgpYLi4AQ"}"#;
    let fixture = Fixture::install().await;
    let file: SyncedFile = serde_json::from_str(electron).unwrap();
    fixture.service(json!({})).push(&file).await.unwrap();
    let fresh = fixture.service(json!({}));
    let read = fresh.pull().await.unwrap().unwrap();
    let bytes = serde_json::to_vec(&read).unwrap();
    assert_eq!(bytes, electron.as_bytes());
    let wire = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        WebCryptoCompatibleCrypto
            .decrypt_cloud_document(&wire, "test-only")
            .unwrap(),
        json!({"hosts": [], "keys": [], "snippets": [], "settings": {"mode": "compat"}}),
    );
}

#[tokio::test]
async fn saved_account_is_checked_before_any_object_operation() {
    let fixture = Fixture::install().await;
    let (file, _) = encrypted(false, 1);
    let saved = fixture
        .service(json!({}))
        .with_expected_account("one".into());
    saved.push(&file).await.unwrap();
    let (_, condition) = saved.pull_for_write().await.unwrap();
    let changed = fixture
        .service(json!({"user":"different"}))
        .with_expected_account("one".into());
    assert!(matches!(
        changed.connect().await,
        Err(TransportError::Auth(_))
    ));
    assert!(matches!(
        changed.test_connection().await,
        Err(TransportError::Auth(_))
    ));
    assert!(matches!(changed.pull().await, Err(TransportError::Auth(_))));
    assert!(matches!(changed.list().await, Err(TransportError::Auth(_))));
    assert!(matches!(
        changed.push(&file).await,
        Err(TransportError::Auth(_))
    ));
    assert!(matches!(
        changed.push_checked(&file, condition.as_ref()).await,
        Err(TransportError::Auth(_))
    ));
    assert!(matches!(
        changed.delete(KEY).await,
        Err(TransportError::Auth(_))
    ));
    assert_eq!(saved.list().await.unwrap()[0].etag.as_deref(), Some("1"));
}
