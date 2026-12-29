//! Read-only lookup for imported log entries. Quota, cleanup and deletion
//! always operate in the native recordings directory.
use super::*;
use crate::AppLockVerifier;

#[cfg(any(target_os = "linux", windows))]
fn authorized(record: &Value, unlocked: Option<&AppLockVerifier>) -> bool {
    record["enabled"] == false
        || unlocked
            .is_some_and(|v| FileVaultStore::import_verifier(record).as_ref().ok() == Some(v))
}

impl FileVaultStore {
    pub fn desktop_recording(
        local: &Path,
        log: &str,
        id: &str,
        poster: bool,
        _unlocked: Option<&AppLockVerifier>,
    ) -> Option<PathBuf> {
        if crate::profile_directory::profile_directory().as_deref() != Some(local) {
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            let data = active(local)?;
            lookup(&data.db, &data.root, log, id, poster)
        }
        #[cfg(any(target_os = "linux", windows))]
        {
            let root = first_run::electron_root()?;
            let record = browser::lock_record(&root).ok()?;
            if !authorized(&record, _unlocked) {
                return None;
            }
            let db = Db::open(&root).ok()?;
            let path = lookup(&db, &root, log, id, poster)?;
            (browser::lock_record(&root).ok()? == record).then_some(path)
        }
    }
}

fn lookup(db: &Db, root: &Path, log: &str, id: &str, poster: bool) -> Option<PathBuf> {
    if !Uuid::parse_str(id)
        .ok()?
        .hyphenated()
        .to_string()
        .eq_ignore_ascii_case(id)
    {
        return None;
    }
    check_vault_apply(db.read(APPLY_IN_PROGRESS).ok()?).ok()?;
    let rows: Vec<Value> =
        serde_json::from_str(&db.read("netcatty_connection_logs_v1").ok()??).ok()?;
    let row = rows.iter().find(|row| row["id"] == log)?;
    if row["recordingId"] != id
        && !row["recordings"]
            .as_array()
            .is_some_and(|clips| clips.iter().any(|c| c["id"] == id))
        && !(poster && row["remoteDesktopMeta"]["thumbnailId"] == id)
    {
        return None;
    }
    let extension = if poster { "jpg" } else { "webm" };
    let path = root.join("recordings").join(format!("{id}.{extension}"));
    indexed_db::open(&path).ok()?;
    Some(path)
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[test]
fn locked_recording_requires_the_same_unlocked_verifier() {
    let verifier = crate::WebCryptoCompatibleCrypto
        .create_app_lock_verifier("fixture", 100_000)
        .unwrap();
    let record = json!({"enabled":true,"passwordVerifier":verifier,"timeoutMinutes":5,
        "systemUnlockEnabled":false,"systemUnlockAutoPromptEnabled":false});
    assert!(!authorized(&record, None));
    assert!(authorized(&record, Some(&verifier)));
    let mut other = verifier;
    other.iterations += 1;
    assert!(!authorized(&record, Some(&other)));
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[test]
fn only_finalized_recordings_for_the_same_log_are_readable() {
    use super::db::{ensure_private_dir, install_fixture, write_private_file};
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    let id = Uuid::new_v4().to_string();
    let rows =
        json!([{"id":"a","recordings":[{"id":id}]},{"id":"b"},{"id":"legacy","recordingId":id}]);
    install_fixture(&root, &[("netcatty_connection_logs_v1", &rows.to_string())]);
    let dir = root.join("recordings");
    ensure_private_dir(&dir);
    let path = dir.join(format!("{id}.webm"));
    let part = path.with_extension("webm.part");
    write_private_file(&part, b"fixture");
    let db = Db::open(&root).unwrap();
    assert!(lookup(&db, &root, "a", &id, false).is_none());
    fs::rename(part, &path).unwrap();
    for key in ["a", "legacy"] {
        assert_eq!(lookup(&db, &root, key, &id, false).as_ref(), Some(&path));
    }
    assert!(lookup(&db, &root, "b", &id, false).is_none());
    assert!(lookup(&db, &root, "a", &id, true).is_none());
    assert_eq!(fs::read(&path).unwrap(), b"fixture");
    drop(db);
    fs::remove_dir_all(root).unwrap();
}
