use super::*;

impl SyncRuntime {
    /// Replacing a connection may change the remote dataset even if its display
    /// label is unchanged. Preserve other providers and the shared local replica.
    pub(crate) fn publish_plugin_binding(
        &mut self,
        id: &str,
        same_binding: bool,
        same_destination: bool,
        publish: impl FnOnce() -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        if same_binding {
            return publish();
        }
        let (key, _) = self
            .unlocked_credentials()
            .ok_or_else(|| blocked("Vault locked"))?;
        let _lock = self.state_lock()?;
        let mut records = self.read_replica_store(&key)?;
        let observed = records.providers.remove(id).is_some();
        let next = if observed {
            let raw = serde_json::to_vec(&records).map_err(storage)?;
            Some(WebCryptoCompatibleCrypto::encrypt_gzip_blob(
                &raw,
                &key.raw_key,
            )?)
        } else {
            None
        };
        let anchor = self.remote_anchors.remove(id);
        // Re-entering a password changes its credential reference but must not
        // lose the pending upload encrypted with the new vault key.
        let pending = if same_destination {
            None
        } else {
            self.pending_key_updates.remove(id)
        };
        let prior = next.map(|blob| self.encrypted_replica_store.replace(blob));
        let changed = observed || anchor.is_some() || pending.is_some();
        let saved = if changed {
            self.persist_state_locked()
        } else {
            Ok(())
        };
        let restore_disk = changed && saved.is_ok();
        if let Err(error) = saved.and_then(|_| publish()) {
            if let Some(value) = anchor {
                self.remote_anchors.insert(id.to_owned(), value);
            }
            if let Some(value) = pending {
                self.pending_key_updates.insert(id.to_owned(), value);
            }
            if let Some(value) = prior {
                self.encrypted_replica_store = value;
            }
            if restore_disk {
                self.persist_state_locked()?;
            }
            return Err(error);
        }
        self.review_snapshot = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replacing_a_binding_rolls_back_and_never_erases_another_provider() {
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = SyncRuntime::new(dir.path().to_owned());
        let key = runtime
            .unlock_master_key("offline fixture passphrase")
            .unwrap();
        let mut records = Records {
            local_snapshot: Some(json!({"a":1})),
            ..Default::default()
        };
        let id = "example.cloud";
        for name in [id, "webdav"] {
            records.providers.insert(
                name.into(),
                Observation {
                    payload: json!({"source":name}),
                    state: None,
                },
            );
            runtime.remote_anchors.insert(
                name.into(),
                RemoteAnchor {
                    signature: Some(name.into()),
                    resource_id: None,
                },
            );
            runtime.pending_key_updates.insert(name.into(),serde_json::from_value(json!({
                "original_digest":"test",
                "replacement":{"payload":"test","meta":{"version":1,"updatedAt":1,
                    "deviceId":"fixture","appVersion":"1","iv":"","salt":"","algorithm":"AES-256-GCM","kdf":"PBKDF2"}}
            })).unwrap());
        }
        runtime.write_replica_store(&records, &key).unwrap();
        let before = runtime.encrypted_replica_store.clone();
        assert!(runtime
            .publish_plugin_binding(id, false, false, || Err(blocked("save failed")))
            .is_err());
        let restored = SyncRuntime::new(dir.path().to_owned());
        for rt in [&runtime, &restored] {
            assert!(rt.remote_anchors.contains_key(id));
            assert!(rt.pending_key_updates.contains_key(id));
            assert_eq!(
                serde_json::to_value(&rt.encrypted_replica_store).unwrap(),
                serde_json::to_value(&before).unwrap()
            );
        }
        runtime
            .publish_plugin_binding(id, false, true, || Ok(()))
            .unwrap();
        assert!(runtime.pending_key_updates.contains_key(id));
        assert!(!runtime.remote_anchors.contains_key(id));
        runtime
            .publish_plugin_binding(id, false, false, || Ok(()))
            .unwrap();
        assert!(!runtime.pending_key_updates.contains_key(id));
        assert!(runtime.pending_key_updates.contains_key("webdav"));
        assert!(runtime.remote_anchors.contains_key("webdav"));
        let remaining = runtime.read_replica_store(&key).unwrap();
        assert_eq!(records.local_snapshot, remaining.local_snapshot);
        assert_eq!(remaining.providers.len(), 1);
        assert_eq!(
            remaining.providers["webdav"].payload,
            records.providers["webdav"].payload
        );
    }
}
