//! Local-only sharing inside the existing encrypted replica transaction.
//! Rebuilding the groups on write drops unreferenced content atomically.
//! Cloud documents, checkpoint formats and provider anchors are unchanged.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shared<S, P, O> {
    baseline_format: u8,
    replica: Option<S>,
    local_snapshot: Option<P>,
    // The array deliberately fails to decode as the old inline map. An older
    // reader must stop, never mistake a shared store for an empty one.
    providers: Vec<Group<O>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group<O> {
    owner: String,
    observation: O,
    // Only the upload time may differ. Never conflate a missing field with null.
    retries: BTreeMap<String, serde_json::Number>,
}

fn same_content(a: &Observation, b: &Observation) -> bool {
    let (Some(left), Some(right)) = (a.payload.as_object(), b.payload.as_object()) else {
        return false;
    };
    left.len() == right.len()
        && left.get("syncedAt").is_some_and(Value::is_number)
        && left
            .iter()
            .all(|(k, v)| k == "syncedAt" || right.get(k) == Some(v))
        && a.state.is_some()
        && a.state == b.state
}

pub(super) fn encode(records: &Records) -> Result<Vec<u8>, DomainError> {
    let mut groups: Vec<Group<&Observation>> = Vec::new();
    for (id, row) in &records.providers {
        if let Value::Number(time) = &row.payload["syncedAt"] {
            if let Some(group) = groups.iter_mut().find(|g| same_content(g.observation, row)) {
                group.retries.insert(id.clone(), time.clone());
                continue;
            }
        }
        groups.push(Group {
            owner: id.clone(),
            observation: row,
            retries: BTreeMap::new(),
        });
    }
    if groups.len() == records.providers.len() {
        return serde_json::to_vec(records).map_err(storage);
    }
    serde_json::to_vec(&Shared {
        baseline_format: 1,
        replica: records.replica.as_ref(),
        local_snapshot: records.local_snapshot.as_ref(),
        providers: groups,
    })
    .map_err(storage)
}

pub(super) fn decode(raw: &[u8]) -> Result<Records, DomainError> {
    if let Ok(records) = serde_json::from_slice::<Records>(raw) {
        return Ok(records);
    }
    let shared: Shared<ConvergentSyncStateV2, Value, Observation> =
        serde_json::from_slice(raw).map_err(storage)?;
    if shared.baseline_format != 1 || shared.providers.is_empty() {
        return Err(blocked("Invalid local provider baseline format"));
    }
    let mut providers = BTreeMap::new();
    let mut add = |id, row| {
        if providers.insert(id, row).is_some() {
            return Err(blocked("Duplicate local provider baseline"));
        }
        Ok(())
    };
    for group in shared.providers {
        for (id, time) in group.retries {
            if group.observation.state.is_none()
                || !group.observation.payload["syncedAt"].is_number()
            {
                return Err(blocked("Invalid shared provider baseline"));
            }
            let mut row = group.observation.clone();
            row.payload["syncedAt"] = Value::Number(time);
            add(id, row)?;
        }
        add(group.owner, group.observation)?;
    }
    Ok(Records {
        replica: shared.replica,
        local_snapshot: shared.local_snapshot,
        providers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::convergent_sync::state::create_convergent_sync_state;
    use serde_json::json;

    fn fixture() -> Records {
        let mut rows = Records::default();
        for (id, t) in [("gist", 11), ("plugin:drive", 22), ("webdav", 33)] {
            rows.providers.insert(
                id.into(),
                Observation {
                    state: Some(create_convergent_sync_state()),
                    payload: json!({"syncedAt":t,"hosts":[{"label":"fixture-provider-content"}]}),
                },
            );
        }
        rows
    }

    #[test]
    fn shared_baselines_round_trip_retries_divergence_and_legacy_inline_rows() {
        let mut records = fixture();
        let inline = serde_json::to_vec(&records).unwrap();
        let bytes = encode(&decode(&inline).unwrap()).unwrap();
        assert!(bytes.len() < inline.len());
        assert_eq!(
            std::str::from_utf8(&bytes)
                .unwrap()
                .matches("fixture-provider-content")
                .count(),
            1
        );
        assert_eq!(
            serde_json::to_vec(&decode(&bytes).unwrap()).unwrap(),
            inline
        );
        assert!(serde_json::from_slice::<Records>(&bytes).is_err());
        let mut damaged: Value = serde_json::from_slice(&bytes).unwrap();
        damaged["providers"][0]["retries"]["gist"] = json!(99);
        assert!(decode(&serde_json::to_vec(&damaged).unwrap()).is_err());

        records.providers.get_mut("gist").unwrap().payload["hosts"] = json!([]);
        let bytes = encode(&records).unwrap();
        assert_eq!(
            serde_json::to_vec(&decode(&bytes).unwrap()).unwrap(),
            serde_json::to_vec(&records).unwrap()
        );
        records.providers.get_mut("webdav").unwrap().state = None;
        assert_eq!(
            encode(&records).unwrap(),
            serde_json::to_vec(&records).unwrap()
        );
        records.providers.retain(|id, _| id == "gist");
        assert!(!String::from_utf8(encode(&records).unwrap())
            .unwrap()
            .contains("fixture-provider-content"));
    }

    #[test]
    fn shared_baselines_reduce_encrypted_storage_beyond_the_gzip_window() {
        let mut rows = fixture();
        let labels: Vec<_> = (0..2500)
            .map(|_| uuid::Uuid::new_v4().to_string())
            .collect();
        for row in rows.providers.values_mut() {
            row.payload["labels"] = json!(labels);
        }
        let measure = |bytes: &[u8]| {
            WebCryptoCompatibleCrypto::encrypt_gzip_blob(bytes, &[7; 32])
                .unwrap()
                .len()
        };
        let inline = measure(&serde_json::to_vec(&rows).unwrap());
        let grouped = measure(&encode(&rows).unwrap());
        eprintln!(
            "BASELINE 3 providers, 2500 synthetic labels, encrypted bytes {inline} -> {grouped}"
        );
        assert!(grouped * 2 < inline);
    }

    #[test]
    fn shared_baselines_survive_rotation_and_reject_stale_windows() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = SyncRuntime::new(dir.path().into());
        let old = rt.unlock_master_key("fixture old password").unwrap();
        let rows = fixture();
        rt.write_replica_store(&rows, &old).unwrap();
        let mut stale = SyncRuntime::new(dir.path().into());
        let stale_key = stale.unlock_master_key("fixture old password").unwrap();
        rt.rotate_master_key("fixture old password", "fixture new password")
            .unwrap();
        assert!(stale
            .write_replica_store(&Records::default(), &stale_key)
            .is_err());
        let mut fresh = SyncRuntime::new(dir.path().into());
        let key = fresh.unlock_master_key("fixture new password").unwrap();
        assert_eq!(
            encode(&fresh.read_replica_store(&key).unwrap()).unwrap(),
            encode(&rows).unwrap()
        );
    }
}
