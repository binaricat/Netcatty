use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use netcatty_domain::storage::DesktopSync;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Replica {
    schema_version: u8,
    pub(super) updated_at: i64,
    pub(super) state: ConvergentSyncStateV2,
}

pub(super) fn read(
    sync: &DesktopSync,
    key: &DerivedMasterKey,
) -> Result<Option<Replica>, DomainError> {
    let Some(copies) = sync.replica()? else {
        return Ok(None);
    };
    // IndexedDB is last and wins ties, as in Electron.
    copies
        .iter()
        .filter_map(|encoded| {
            let blob = STANDARD.decode(encoded).ok()?;
            let (iv, ciphertext) = blob.split_at_checked(12)?;
            let raw = zeroize::Zeroizing::new(
                WebCryptoCompatibleCrypto::decrypt_raw(
                    ciphertext,
                    &key.raw_key,
                    iv.try_into().ok()?,
                )
                .ok()?,
            );
            let record: Replica = serde_json::from_slice(&raw).ok()?;
            if record.schema_version != 2 {
                return None;
            }
            netcatty_domain::convergent_sync::serialization::assert_valid_convergent_sync_state(
                &record.state,
            )
            .ok()?;
            Some(record)
        })
        .max_by_key(|r| r.updated_at)
        .map(Some)
        .ok_or(DomainError::DecryptionFailed)
}

pub(super) fn encode(
    state: &ConvergentSyncStateV2,
    key: &DerivedMasterKey,
    previous: Option<i64>,
) -> Result<String, DomainError> {
    let updated = stamp().max(previous.unwrap_or_default().saturating_add(1));
    let raw = zeroize::Zeroizing::new(
        serde_json::to_vec(
            &serde_json::json!({"schemaVersion":2,"state":state,"updatedAt":updated}),
        )
        .map_err(storage)?,
    );
    let iv = WebCryptoCompatibleCrypto::random_iv();
    let mut bytes = iv.to_vec();
    bytes.extend(WebCryptoCompatibleCrypto::encrypt_raw_with_iv(
        &raw,
        &key.raw_key,
        &iv,
    )?);
    Ok(STANDARD.encode(bytes))
}

impl SyncRuntime {
    pub(in crate::runtime::sync_runtime) fn rekey_desktop_replica(
        &self,
        old: &DerivedMasterKey,
        next: &DerivedMasterKey,
    ) -> Result<(), DomainError> {
        let Some(sync) = self.desktop() else {
            return Ok(());
        };
        if let Some(record) = read(&sync, old)? {
            let encoded = encode(&record.state, next, Some(record.updated_at))?;
            sync.save_replica(Some(&encoded), self.replica_paused)?;
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn shared_replica_pause_rotation_and_restart() {
    use netcatty_domain::storage::FileVaultStore;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    let _store = FileVaultStore::desktop_fixture(&root, root.clone(), true).unwrap();
    let path = root.join("checkpoints");
    let mut rt = SyncRuntime::new(path.clone());
    let key = rt.unlock_master_key("fixture-one").unwrap();
    let sync = rt.desktop().unwrap();
    let state = netcatty_domain::convergent_sync::state::create_convergent_sync_state();
    rt.write_replica_store(
        &Records {
            replica: Some(state),
            ..Default::default()
        },
        &key,
    )
    .unwrap();
    rt.pause_replica(&key, true).unwrap();
    assert_eq!(sync.state().unwrap()["paused"], true);
    rt.rotate_master_key("fixture-one", "fixture-two").unwrap();
    drop(rt);
    let mut reopened = SyncRuntime::new(path);
    let key = reopened.unlock_master_key("fixture-two").unwrap();
    assert_eq!(reopened.replica_status(&key).unwrap(), (true, false));
    reopened.pause_replica(&key, false).unwrap();
    assert_eq!(sync.state().unwrap()["paused"], false);
}
